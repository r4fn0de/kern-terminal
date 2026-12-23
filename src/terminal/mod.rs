//! The shell on a pty and the VT terminal that interprets what it prints.
//!
//! The pty reader thread is the only code off the UI thread: it reads the master and hands
//! chunks to [`Session::drain`] through a channel, waking the app with the [`Waker`]. The
//! [`Terminal`] itself is not `Send` and stays on the UI thread.

use std::io::{Read, Write};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::{Duration, Instant};

use ghostty_vt::Terminal;
use ghostty_vt::fmt::{Formatter, FormatterOptions};
use ghostty_vt::mouse;
use ghostty_vt::render::{
    CellIterator, CursorVisualStyle, ImageIterator, ImageLayer, ImagePlacement, RenderState,
    RowIterator,
};
use ghostty_vt::screen::{CellWide, TrackedGridRef};
use ghostty_vt::selection::Selection as VtSelection;
use ghostty_vt::terminal::{
    CompressionActivity, CompressionMode, CompressionResult, Event, Mode, Options as TermOptions,
    Point, PointCoordinate, PointSpace, ProgressState, ScrollViewport,
};
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use rune::Waker;

use crate::config::{CursorShape, DEFAULT_SCROLLBACK_BYTES};
use crate::terminal::program_status::{
    OscAction, OscScanner, ProgramState, ProgramStatusStore, ProgramSummary, percent_decode,
};
use crate::terminal::screen::{Caret, Line, RowStyle, Run, Screen, ScreenImage, UnderlineStyle};

pub(crate) mod history;
pub(crate) mod persistent;
pub(crate) mod program_status;
pub(crate) mod resume;
pub(crate) mod screen;
pub(crate) mod shell_integration;

/// How many finished command blocks a session keeps.
const MAX_BLOCKS: usize = 128;
/// Physical rows read by one non-mutating output-formatting pass.
const TEXT_CHUNK_ROWS: usize = 256;
/// How long synchronized output (mode 2026) may hold the frame before we release it.
const RENDER_HOLD_TIMEOUT: Duration = Duration::from_secs(1);

/// One shell command, delimited by OSC 133 marks: where its output starts and ends and
/// what it exited with. Rows are absolute history rows, so they survive scrolling.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CommandBlock {
    pub id: usize,
    pub cwd: Option<String>,
    pub prompt: usize,
    pub start: usize,
    pub started: bool,
    pub end: Option<usize>,
    pub exit_code: Option<i32>,
    pub command: Option<String>,
    pub elapsed: Option<Duration>,
}

struct TrackedBlock {
    data: CommandBlock,
    prompt: TrackedGridRef,
    start: Option<TrackedGridRef>,
    end: Option<TrackedGridRef>,
}

fn tracked_row(pin: &TrackedGridRef) -> Option<usize> {
    pin.point(PointSpace::Screen)
        .ok()
        .flatten()
        .map(|point| point.y as usize)
}

fn sync_tracked_block(block: &mut TrackedBlock) -> bool {
    let Some(prompt) = tracked_row(&block.prompt) else {
        return false;
    };
    block.data.prompt = prompt;
    if block.data.started {
        let Some(start) = block.start.as_ref().and_then(tracked_row) else {
            return false;
        };
        block.data.start = start;
    } else {
        block.data.start = prompt;
    }
    if let Some(end_pin) = &block.end {
        let Some(end) = tracked_row(end_pin) else {
            return false;
        };
        block.data.end = Some(end);
    } else if block.data.end.is_some() {
        return false;
    }
    block.data.prompt <= block.data.start
        && block.data.end.is_none_or(|end| block.data.start <= end)
}

struct PendingShell {
    waker: Waker,
    shell: String,
    index: usize,
    cwd: Option<String>,
    integration: bool,
}

pub struct Session {
    term: Terminal,
    render: RenderState,
    row_iter: RowIterator,
    mouse: mouse::Encoder,
    cells: CellIterator,

    master: Option<Box<dyn MasterPty + Send>>,
    writer: Option<Box<dyn Write + Send>>,
    /// Hosts route every PTY write through a bounded pump thread so a large paste can never
    /// deadlock the loop against unread output. A full pump is a failure, not a drop.
    write_pump: Option<std::sync::mpsc::SyncSender<Vec<u8>>>,
    write_pump_failed: bool,
    /// The pty reader hit EOF and its channel closed: no more output will ever arrive.
    pty_eof: bool,
    child: Option<Box<dyn Child + Send + Sync>>,
    rx: Option<Receiver<Vec<u8>>>,
    pending_shell: Option<PendingShell>,
    integration_dir: Option<tempfile::TempDir>,
    /// Shells get `KERN_AGENTS_AS_CHAT=1`, so their shims route agents into the chat.
    pub(crate) agents_as_chat: bool,

    pub cols: u16,
    pub rows: u16,
    cell_w: u32,
    cell_h: u32,
    last_mouse_cell: Option<(u16, u16)>,
    pub title: String,
    /// Set by a bell (BEL) until the app takes it.
    bell: bool,
    /// An OSC 52 clipboard write, waiting for the app to put it on the clipboard.
    clipboard: Option<String>,
    /// A desktop notification the program asked for.
    notify: Option<(String, String)>,
    osc_scanner: OscScanner,
    program_status: ProgramStatusStore,
    pending_status_notify: Option<ProgramSummary>,
    /// The last command line the shell reported at its output start, until taken.
    pending_command: Option<String>,
    last_fg_pgid: i32,
    fg_command: Option<String>,
    /// Set when a host foreground frame changed the busy state or command: metadata
    /// frames produce no output, so without this bit the repaint would never happen.
    foreground_changed: bool,
    /// The shell's working directory, from OSC 7.
    cwd: Option<String>,
    /// Custom private-range OSC payloads (7502+) waiting for plugin dispatch.
    custom_osc: std::collections::VecDeque<(u32, String)>,
    /// Set by OSC 133;A until the app takes it.
    prompt_started: bool,
    /// The token OSC 7577 reports must prove they know.
    resume_token: crate::terminal::resume::ResumeToken,
    /// The last accepted resume report, if any.
    resume: Option<crate::terminal::resume::ResumeRecord>,
    /// Finished command blocks, oldest first.
    blocks: std::collections::VecDeque<TrackedBlock>,
    /// The command block being filled by the current prompt.
    current_block: Option<TrackedBlock>,
    block_seq: usize,
    command_started_at: Option<Instant>,
    /// Whether the running command is exactly `clear`, making its ED2 erase the scrollback too.
    clear_command: bool,
    /// Set when primary history was erased until the app clears row-dependent UI state.
    history_cleared: bool,
    completed_long_command: Option<(Duration, i32)>,
    /// When plugins subscribe to `output`, pty bytes accumulate here per drain cycle.
    pub capture_plugin_output: bool,
    plugin_output: Vec<u8>,
    /// Set while synchronized output (mode 2026) holds the last frame.
    render_hold: bool,
    hold_deadline: Option<Instant>,
    last_screen: Option<Screen>,
    /// The current input line as typed at the prompt, tracked for inline completion.
    typed: String,
    /// OSC 9;4 progress, `None` once removed.
    osc_progress: Option<(ProgressState, Option<u8>)>,
    /// Compression work the idle scheduler has lined up, keyed by ghostty's activity token.
    compression_token: Option<CompressionActivity>,
    compression_due: Option<Instant>,
    /// Bumped whenever the grid's contents or shape change, so scans can tell stale rows.
    pub(crate) history_revision: u64,
    image_iter: ImageIterator,
    /// Decoded Kitty image pixels keyed by image id, generation and source rect.
    image_cache: std::collections::HashMap<(u32, u64, u32, u32, u32, u32), rune::Pixels>,
    kitty_start: Instant,
    /// The stable persistent-session id exported to the shell as KERN_SESSION_ID. Only
    /// session hosts set this; direct GUI shells never inherit one.
    pub(crate) session_env_id: Option<String>,
    /// The live persistent-session mirror link, when this terminal mirrors a session host.
    pub(crate) remote: Option<persistent::RemoteLink>,
    /// Set when the last drain hit the chunk cap with more output likely queued.
    drain_capped: bool,
    /// Persistence is armed for the next shell/program start; consumed by the first spawn.
    pub(crate) persist_enabled: bool,
    /// The saved session id a restore wants to reattach to, valid hex only.
    pub(crate) persist_saved_id: Option<String>,
    /// The last theme applied, re-applied to a restored snapshot and sent to new hosts.
    pub(crate) last_theme: Option<crate::persistence::Theme>,
    /// The last scrollback limits applied, same reasoning.
    pub(crate) last_limits: Option<(Option<usize>, Option<usize>)>,
    /// The last cursor preferences applied, same reasoning.
    pub(crate) last_cursor_prefs: Option<(CursorShape, bool)>,
    /// Error text when a persistent link or snapshot failed, shown instead of a shell.
    pub(crate) remote_error: Option<String>,
    #[cfg(test)]
    pub written: Vec<Vec<u8>>,
}

impl Session {
    pub fn new(cols: u16, rows: u16) -> Result<Self, Box<dyn std::error::Error>> {
        let _ = ghostty_vt::kitty::graphics::set_png_decoder(Some(Box::new(
            ghostty_vt::kitty::graphics::RustPngDecoder::new(),
        )));
        let mut term = Terminal::new(TermOptions {
            cols,
            rows,
            max_scrollback: DEFAULT_SCROLLBACK_BYTES,
        })?;
        // Kitty placements size themselves from the cell pixels, so give the terminal the
        // same default cell size the session starts with.
        let _ = term.resize(cols, rows, 8, 17);
        Ok(Session {
            term,
            render: RenderState::new()?,
            row_iter: RowIterator::new()?,
            mouse: mouse::Encoder::new()?,
            cells: CellIterator::new()?,
            master: None,
            writer: None,
            write_pump: None,
            write_pump_failed: false,
            pty_eof: false,
            child: None,
            rx: None,
            pending_shell: None,
            integration_dir: None,
            agents_as_chat: true,
            cols,
            rows,
            cell_w: 8,
            cell_h: 17,
            last_mouse_cell: None,
            title: String::from("kern"),
            bell: false,
            clipboard: None,
            notify: None,
            osc_scanner: OscScanner::default(),
            program_status: ProgramStatusStore::default(),
            pending_status_notify: None,
            pending_command: None,
            last_fg_pgid: 0,
            fg_command: None,
            foreground_changed: false,
            cwd: None,
            custom_osc: std::collections::VecDeque::new(),
            prompt_started: false,
            resume_token: crate::terminal::resume::ResumeToken::generate(),
            resume: None,
            blocks: std::collections::VecDeque::new(),
            current_block: None,
            block_seq: 0,
            command_started_at: None,
            clear_command: false,
            history_cleared: false,
            completed_long_command: None,
            capture_plugin_output: false,
            plugin_output: Vec::new(),
            render_hold: false,
            hold_deadline: None,
            last_screen: None,
            typed: String::new(),
            osc_progress: None,
            compression_token: None,
            compression_due: None,
            history_revision: 0,
            image_iter: ImageIterator::new()?,
            image_cache: std::collections::HashMap::new(),
            kitty_start: Instant::now(),
            session_env_id: None,
            remote: None,
            drain_capped: false,
            persist_enabled: false,
            persist_saved_id: None,
            last_theme: None,
            last_limits: None,
            last_cursor_prefs: None,
            remote_error: None,
            #[cfg(test)]
            written: Vec::new(),
        })
    }

    /// Spawns `$SHELL` on a pty and starts the reader thread. Called once, from `setup`.
    pub fn start_shell(
        &mut self,
        waker: Waker,
        shell: &str,
        pane: Option<usize>,
        cwd: Option<&std::path::Path>,
        integration: bool,
    ) -> std::io::Result<()> {
        self.pending_shell = None;
        if self.persist_enabled
            && self.start_persistent_if_enabled(
                &waker,
                &[shell.to_string()],
                true,
                pane,
                cwd,
                integration,
            )?
        {
            return Ok(());
        }
        let mut cmd = CommandBuilder::new(shell);
        cmd.arg("-l");
        self.integration_dir = if integration {
            crate::terminal::shell_integration::configure(&mut cmd, shell)
        } else {
            None
        };
        self.prepare_env(&mut cmd, pane, cwd);
        self.spawn(cmd, waker)
    }

    /// Runs `argv` as the pane's first process, for a resumed program.
    pub fn start_program(
        &mut self,
        waker: Waker,
        argv: &[String],
        cwd: Option<&std::path::Path>,
    ) -> std::io::Result<()> {
        self.pending_shell = None;
        self.integration_dir = None;
        if self.persist_enabled
            && self.start_persistent_if_enabled(&waker, argv, false, None, cwd, false)?
        {
            return Ok(());
        }
        let Some(first) = argv.first() else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "empty command",
            ));
        };
        let mut cmd = CommandBuilder::new(first);
        for arg in &argv[1..] {
            cmd.arg(arg);
        }
        self.prepare_env(&mut cmd, None, cwd);
        self.spawn(cmd, waker)
    }

    fn prepare_env(
        &self,
        cmd: &mut CommandBuilder,
        pane: Option<usize>,
        cwd: Option<&std::path::Path>,
    ) {
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("TERM_PROGRAM", "kern-terminal");
        if let Ok(exe) = std::env::current_exe() {
            cmd.env("KERN_EXE", exe);
        }
        if self.agents_as_chat {
            cmd.env("KERN_AGENTS_AS_CHAT", "1");
        } else {
            cmd.env_remove("KERN_AGENTS_AS_CHAT");
        }
        // pi only auto-detects known terminals; kern speaks kitty graphics and OSC 8.
        cmd.env("PI_IMAGE_PROTOCOL", "kitty");
        cmd.env("PI_HYPERLINKS", "1");
        cmd.env("OSC7577_TOKEN", self.resume_token.as_str());
        if let Some(pane) = pane {
            cmd.env("KERN_PANE", pane.to_string());
        }
        if let Some(id) = &self.session_env_id {
            cmd.env("KERN_SESSION_ID", id);
        } else {
            // A GUI-spawned shell must never inherit the id of the host its terminal
            // emulator happens to run inside.
            cmd.env_remove("KERN_SESSION_ID");
        }
        if let Some(socket) = crate::ipc::socket_path() {
            cmd.env("KERN_SOCKET", socket);
        }
        match cwd {
            Some(cwd) if cwd.is_dir() => cmd.cwd(cwd),
            _ => {
                if let Ok(cwd) = std::env::current_dir() {
                    cmd.cwd(cwd);
                }
            }
        }
    }

    fn spawn(&mut self, cmd: CommandBuilder, waker: Waker) -> std::io::Result<()> {
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: self.rows,
                cols: self.cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(std::io::Error::other)?;

        let child = pair
            .slave
            .spawn_command(cmd)
            .map_err(std::io::Error::other)?;
        drop(pair.slave);
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(std::io::Error::other)?;
        let writer = pair.master.take_writer().map_err(std::io::Error::other)?;
        // Bounded so a fast program cannot queue unbounded chunks while the terminal is
        // busy; the reader thread blocks as natural backpressure.
        let (tx, rx): (SyncSender<Vec<u8>>, Receiver<Vec<u8>>) = sync_channel(64);

        std::thread::spawn(move || {
            let mut buf = [0u8; 16 * 1024];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if tx.send(buf[..n].to_vec()).is_err() {
                            break;
                        }
                        waker();
                    }
                }
            }
            // EOF matters too: the consumer must observe the channel closing rather than
            // parking forever on a dead pty.
            drop(tx);
            waker();
        });

        self.master = Some(pair.master);
        self.writer = Some(writer);
        self.child = Some(child);
        self.rx = Some(rx);
        Ok(())
    }

    /// One output chunk on its way into the terminal: plugin capture, then the VT feed.
    /// Session hosts tap every chunk here to forward the identical byte stream.
    fn consume_output(&mut self, chunk: &[u8]) {
        if self.capture_plugin_output {
            const MAX_PLUGIN_OUTPUT: usize = 64 * 1024;
            if self.plugin_output.len() < MAX_PLUGIN_OUTPUT {
                let room = MAX_PLUGIN_OUTPUT - self.plugin_output.len();
                self.plugin_output
                    .extend_from_slice(&chunk[..chunk.len().min(room)]);
            }
        }
        self.ingest(chunk);
    }

    /// How many chunks one drain pass processes before yielding, so a flooding program
    /// cannot starve the rest of the loop; the caller arranges another pass.
    pub(crate) const DRAIN_CHUNK_CAP: usize = 64;

    /// Drains available output like [`Session::drain`], tapping every chunk in order before
    /// it is consumed. Used by the session host, which forwards the identical byte stream.
    /// Returns whether anything arrived. Remote-mirroring sessions drain their link instead.
    pub(crate) fn drain_host(&mut self, mut output: impl FnMut(&[u8])) -> bool {
        let mut chunks = Vec::new();
        {
            let Some(rx) = &self.rx else { return false };
            while chunks.len() < Self::DRAIN_CHUNK_CAP {
                match rx.try_recv() {
                    Ok(chunk) => chunks.push(chunk),
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        self.pty_eof = true;
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                }
            }
        }
        let got = !chunks.is_empty();
        // A full cap means more chunks are likely waiting; the caller re-drains immediately.
        self.drain_capped = chunks.len() >= Self::DRAIN_CHUNK_CAP;
        for chunk in chunks {
            output(&chunk);
            self.consume_output(&chunk);
        }
        if got {
            self.handle_events();
            self.sync_blocks_after_output();
        }
        got
    }

    /// Whether the last drain hit the chunk cap, so more output is likely already queued
    /// and the caller should arrange another pass immediately.
    pub(crate) fn output_pending(&self) -> bool {
        self.drain_capped
    }

    /// The pty reader reached EOF: nothing more will arrive, so exit handling can stop
    /// waiting for trailing bytes.
    pub(crate) fn pty_eof(&self) -> bool {
        self.pty_eof
    }

    /// Takes every chunk the reader thread has produced and feeds it to the terminal,
    /// answering the terminal's own events. Returns whether anything arrived.
    pub fn drain(&mut self) -> bool {
        if self.remote.is_some() {
            return self.drain_remote();
        }
        self.drain_host(|_| {})
    }

    /// Feeds terminal bytes and applies scanner actions at their exact positions, so row
    /// marks and same-chunk OSC 7 reports describe the terminal state they arrived with.
    fn ingest(&mut self, bytes: &[u8]) {
        if !bytes.is_empty() {
            self.history_revision = self.history_revision.wrapping_add(1);
        }
        let actions = self.osc_scanner.scan_at(bytes);
        let mut written = 0;
        for (end, action) in actions {
            if end > written {
                self.term.vt_write(&bytes[written..end]);
                written = end;
                // An OSC 7 immediately before a prompt mark must already be in `cwd` when
                // the mark starts its block. Other events are safe to answer here too.
                self.handle_events();
            }
            self.apply_action(action);
        }
        if written < bytes.len() {
            self.term.vt_write(&bytes[written..]);
        }
    }

    fn apply_action(&mut self, action: OscAction) {
        // Marks printed by a full-screen program must not touch primary command blocks.
        if self.alt_screen()
            && matches!(
                &action,
                OscAction::PromptStart | OscAction::OutputStart(_) | OscAction::CommandDone(_)
            )
        {
            return;
        }
        let before = self.program_status.summary().map(|summary| summary.state);
        match action {
            OscAction::Query7501 => {
                if self.remote.is_none() {
                    self.write(ProgramStatusStore::FEATURE_REPLY);
                }
            }
            OscAction::Report7501(body) => self.program_status.apply(&body),
            OscAction::PromptStart => {
                self.typed.clear();
                self.program_status.on_prompt_start();
                self.prompt_started = true;
                self.clear_command = false;
                self.start_block();
            }
            OscAction::OutputStart(command) => {
                self.typed.clear();
                self.clear_command = command.as_deref().is_some_and(|command| {
                    matches!(command.trim(), "clear" | "command clear" | "/usr/bin/clear")
                });
                if let Some(command) = &command {
                    self.pending_command = Some(command.clone());
                }
                if let Some(mut block) = self.current_block.take() {
                    let mut keep = true;
                    if !block.data.started {
                        if let Some(start_pin) = self.track_cursor_row()
                            && let Some(row) = tracked_row(&start_pin)
                        {
                            block.start = Some(start_pin);
                            block.data.start = row;
                            block.data.started = true;
                            self.command_started_at = Some(Instant::now());
                        } else {
                            keep = false;
                        }
                    }
                    if block.data.started
                        && let Some(command) = command
                    {
                        block.data.command = Some(command);
                    }
                    if keep {
                        self.current_block = Some(block);
                    }
                }
            }
            OscAction::CommandDone(exit) => {
                self.clear_command = false;
                self.finish_block(exit);
            }
            OscAction::EraseDisplay(mode) => {
                if !self.alt_screen() {
                    if mode == 3 {
                        self.clear_history_metadata();
                    } else if mode == 2 && self.clear_command {
                        // ED2 alone leaves scrollback intact, and ghostty can move the rows it
                        // erases there, so exact `clear` commands receive an explicit ED3.
                        self.term.vt_write(b"\x1b[3J");
                        self.clear_history_metadata();
                    }
                }
            }
            OscAction::ClearScreenAndHistory => {
                if !self.alt_screen() {
                    // The leading ED3 already ran, but ghostty's ED2 can move the rows it
                    // erases back into scrollback; finish the contiguous clear sequence here.
                    self.term.vt_write(b"\x1b[3J");
                    self.clear_history_metadata();
                }
            }
            OscAction::FullReset => {
                self.program_status.on_full_reset();
                self.clear_history_metadata();
                self.clear_command = false;
            }
            OscAction::CustomOsc { code, body } => {
                // The host is the only verifier of resume reports; a mirror never checks
                // them again and never sees the token.
                if code == 7577 && self.remote.is_none() {
                    crate::terminal::resume::handle_report(
                        &body,
                        self.resume_token.as_str(),
                        crate::terminal::resume::now(),
                        &mut self.resume,
                    );
                }
                const MAX_CUSTOM_OSC_QUEUE: usize = 32;
                if self.custom_osc.len() < MAX_CUSTOM_OSC_QUEUE {
                    self.custom_osc.push_back((code, body));
                }
            }
        }
        let after = self.program_status.summary();
        if let Some(summary) = after
            && before != Some(summary.state)
            && matches!(
                summary.state,
                crate::terminal::program_status::ProgramState::Blocked
                    | crate::terminal::program_status::ProgramState::Done
                    | crate::terminal::program_status::ProgramState::Error
            )
        {
            self.pending_status_notify = Some(summary);
        }
    }

    fn handle_events(&mut self) {
        let events: Vec<Event> = self.term.events().collect();
        for event in events {
            match event {
                // A mirror never answers terminal queries: the host already did, and
                // duplicating replies would corrupt the shell's input stream.
                Event::PtyWrite(bytes) => {
                    if self.remote.is_none() {
                        self.write(&bytes);
                    }
                }
                Event::Bell => self.bell = true,
                Event::ClipboardWrite(write) => {
                    // The first text representation wins; the app puts it on the clipboard.
                    for content in &write.contents {
                        if content.mime.starts_with("text/plain") {
                            self.clipboard =
                                Some(String::from_utf8_lossy(&content.data).into_owned());
                            break;
                        }
                    }
                }
                Event::DesktopNotification { title, body } => self.notify = Some((title, body)),
                Event::TitleChanged(title) => self.title = title,
                Event::PwdChanged(pwd) => {
                    if let Some(path) = path_from_osc7(&pwd) {
                        self.cwd = Some(path);
                    }
                }
                Event::ProgressReport { state, progress } => {
                    self.osc_progress = match state {
                        ProgressState::Remove => None,
                        _ => Some((state, progress)),
                    };
                }
                Event::RenderHold(held) => {
                    self.render_hold = held;
                    self.hold_deadline = held.then(|| Instant::now() + RENDER_HOLD_TIMEOUT);
                }
            }
        }
    }

    pub fn terminal(&self) -> &Terminal {
        &self.term
    }

    /// Applies the app's terminal colors to ghostty, so default colors, the first sixteen
    /// palette entries, the cursor, and DEC 2031 all describe the active light or dark theme.
    pub fn apply_theme(
        &mut self,
        dark: bool,
        fg: [u8; 3],
        bg: [u8; 3],
        cursor: [u8; 3],
        ansi: [[u8; 3]; 16],
    ) {
        let rgb = |[r, g, b]: [u8; 3]| ghostty_vt::style::RgbColor { r, g, b };
        let _ = self.term.set_default_fg_color(Some(rgb(fg)));
        let _ = self.term.set_default_bg_color(Some(rgb(bg)));
        let _ = self.term.set_default_cursor_color(Some(rgb(cursor)));
        if let Ok(mut palette) = self.term.default_color_palette() {
            for (index, color) in ansi.iter().enumerate() {
                palette.0[index] = rgb(*color);
            }
            let _ = self.term.set_default_color_palette(Some(palette));
        }
        let scheme = if dark {
            ghostty_vt::terminal::ColorScheme::Dark
        } else {
            ghostty_vt::terminal::ColorScheme::Light
        };
        self.term.set_color_scheme(Some(scheme));
        let theme = crate::persistence::Theme {
            dark,
            fg,
            bg,
            cursor,
            ansi,
        };
        // set_color_scheme only answers queries. Only the PTY owner reports changes, and only
        // when the application subscribed with DEC mode 2031; a palette change inside the same
        // light/dark bucket still reports, an identical reapply does not.
        if self.remote.is_none()
            && self.last_theme.as_ref() != Some(&theme)
            && self.term.mode(Mode::COLOR_SCHEME_REPORT).unwrap_or(false)
        {
            let mut report = [0; 16];
            if let Ok(len) = scheme.encode_report(&mut report) {
                self.write(&report[..len]);
            }
        }
        self.last_theme = Some(theme.clone());
        if let Some(link) = &mut self.remote {
            link.send(crate::persistence::ClientCommand::Theme(theme));
        }
    }

    /// Applies the app's cursor preference as the terminal's reset cursor style.
    pub fn apply_cursor_prefs(&mut self, style: CursorShape, blink: bool) {
        let shape = style;
        let style = match style {
            CursorShape::Block => ghostty_vt::terminal::CursorStyle::Block,
            CursorShape::Bar => ghostty_vt::terminal::CursorStyle::Bar,
            CursorShape::Underline => ghostty_vt::terminal::CursorStyle::Underline,
        };
        let _ = self.term.set_default_cursor_style(Some(style));
        let _ = self.term.set_default_cursor_blink(Some(blink));
        self.last_cursor_prefs = Some((shape, blink));
    }

    /// Writes keyboard input and tracks the typed line for inline history completion.
    pub fn type_input(&mut self, bytes: &[u8]) {
        self.track_typed(bytes);
        self.write(bytes);
    }

    fn track_typed(&mut self, bytes: &[u8]) {
        let mut i = 0;
        while i < bytes.len() {
            let byte = bytes[i];
            match byte {
                // Escape sequences (arrows, function keys) move the shell cursor out of sync
                // with our append-only shadow, so stop suggesting until the prompt is fresh.
                0x1b => {
                    self.typed.clear();
                    return;
                }
                b'\r' | b'\n' | 0x03 | 0x0c | 0x15 | 0x17 => self.typed.clear(),
                0x7f | 0x08 => {
                    self.typed.pop();
                }
                0x20..=0x7e => self.typed.push(byte as char),
                0x80..=0xff => {
                    if let Ok(text) = std::str::from_utf8(&bytes[i..])
                        && let Some(ch) = text.chars().next()
                    {
                        self.typed.push(ch);
                        i += ch.len_utf8();
                        continue;
                    }
                    self.typed.clear();
                }
                _ => {}
            }
            i += 1;
        }
        if self.typed.len() > 4096 {
            self.typed.clear();
        }
    }

    /// The command line the user has typed at the current prompt.
    pub fn typed_line(&self) -> &str {
        &self.typed
    }

    /// Writes bytes as if the shell had printed them, without a shell.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.ingest(bytes);
        self.sync_blocks_after_output();
    }

    #[cfg(test)]
    pub(crate) fn flush_events_for_test(&mut self) {
        self.handle_events();
    }

    /// Applies the configured scrollback limits, returning whether either one changed.
    /// Pruning and reflow can expire block rows, so metadata is re-synced and any
    /// in-flight history scan is invalidated.
    pub(crate) fn apply_scrollback(&mut self, bytes: Option<usize>, lines: Option<usize>) -> bool {
        let mut changed = false;
        if self.term.scrollback_max_bytes().ok().flatten() != bytes {
            match self.term.set_scrollback_max_bytes(bytes) {
                Ok(_) => changed = true,
                Err(err) => eprintln!("kern: could not set the scrollback byte limit: {err}"),
            }
        }
        if self.term.scrollback_max_lines().ok().flatten() != lines {
            match self.term.set_scrollback_max_lines(lines) {
                Ok(_) => changed = true,
                Err(err) => eprintln!("kern: could not set the scrollback line limit: {err}"),
            }
        }
        self.last_limits = Some((bytes, lines));
        if let Some(link) = &mut self.remote {
            link.send(crate::persistence::ClientCommand::Limits(
                crate::persistence::Limits { bytes, lines },
            ));
        }
        if changed {
            self.history_revision = self.history_revision.wrapping_add(1);
            self.sync_blocks();
        }
        changed
    }

    #[cfg(test)]
    pub(crate) fn scrollback_limits(&self) -> (Option<usize>, Option<usize>) {
        (
            self.term.scrollback_max_bytes().unwrap(),
            self.term.scrollback_max_lines().unwrap(),
        )
    }

    /// One step of idle scrollback compression. Returns how long the app may wait before
    /// calling again, or `None` when there is nothing to schedule. Compression starts a
    /// second after the last activity and continues in 16ms slices; `budget` allows one
    /// slice per poll cycle across all panes.
    pub(crate) fn poll_compression(
        &mut self,
        enabled: bool,
        now: Instant,
        budget: &mut bool,
    ) -> Option<Duration> {
        if !enabled || self.history_rows() == 0 {
            self.compression_token = None;
            self.compression_due = None;
            return None;
        }
        let token = self.term.compression_activity().ok()?;
        if self.compression_token != Some(token) {
            self.compression_token = Some(token);
            self.compression_due = Some(now + Duration::from_secs(1));
        }
        let due = self.compression_due?;
        if due > now {
            return Some(due - now);
        }
        if !*budget {
            return Some(Duration::from_millis(16));
        }
        *budget = false;
        self.compression_due = match self.term.compress(CompressionMode::Incremental) {
            Ok(CompressionResult::Pending) => Some(now + Duration::from_millis(16)),
            _ => None,
        };
        if let Ok(token) = self.term.compression_activity() {
            self.compression_token = Some(token);
        }
        self.compression_due.map(|at| at - now)
    }

    /// Fills the screen with a sample session, for headless scenes and snapshots.
    pub fn feed_demo(&mut self) {
        self.history_revision = self.history_revision.wrapping_add(1);
        self.term.vt_write(
            b"\x1b[1;32mkern\x1b[0m \x1b[2mterminal\x1b[0m \xc2\xb7 rune + libghostty-vt\r\n\
              $ ls --color\r\n\
              \x1b[1;34msrc\x1b[0m   \x1b[1;34mtarget\x1b[0m   Cargo.toml   README.md\r\n\
              $ echo 'hello, world'\r\n\
              hello, world\r\n\
              $ \x1b[1;31mexit\x1b[0m\r\n",
        );
    }

    pub(crate) fn defer_shell(
        &mut self,
        waker: Waker,
        shell: String,
        index: usize,
        cwd: Option<String>,
        integration: bool,
    ) {
        self.cwd.clone_from(&cwd);
        self.pending_shell = Some(PendingShell {
            waker,
            shell,
            index,
            cwd,
            integration,
        });
    }

    pub(crate) fn shell_pending(&self) -> bool {
        self.pending_shell.is_some()
    }

    pub(crate) fn set_pending_index(&mut self, index: usize) {
        if let Some(pending) = &mut self.pending_shell {
            pending.index = index;
        }
    }

    pub(crate) fn start_pending(&mut self) {
        if let Some(pending) = self.pending_shell.take()
            && let Err(err) = self.start_shell(
                pending.waker,
                &pending.shell,
                Some(pending.index),
                pending.cwd.as_deref().map(std::path::Path::new),
                pending.integration,
            )
        {
            eprintln!("kern: could not start the shell: {err}");
        }
    }

    pub fn write(&mut self, bytes: &[u8]) {
        self.start_pending();
        #[cfg(test)]
        self.written.push(bytes.to_vec());
        if let Some(link) = &mut self.remote {
            // The host owns the pty: input travels as commands, never silently dropped
            // when the queue cannot accept them.
            link.send_input(bytes);
            return;
        }
        if let Some(pump) = &self.write_pump {
            // Fail-closed: a saturated pump must never silently corrupt a paste, and once
            // it trips the rest of the batch stops queuing immediately.
            if self.write_pump_failed {
                return;
            }
            if pump.try_send(bytes.to_vec()).is_err() {
                self.write_pump_failed = true;
            }
            return;
        }
        if let Some(writer) = &mut self.writer {
            let _ = writer.write_all(bytes);
            let _ = writer.flush();
        }
    }

    /// Whether the bounded write pump overflowed: the host turns this into a detach with
    /// an error instead of continuing on a corrupted input stream.
    pub(crate) fn write_pump_failed(&mut self) -> bool {
        std::mem::take(&mut self.write_pump_failed)
    }

    /// Host side: moves the PTY writer onto a bounded pump thread. Ordering is preserved —
    /// terminal answers and user input share the one queue.
    pub(crate) fn install_write_pump(&mut self) {
        let Some(mut writer) = self.writer.take() else {
            return;
        };
        let (tx, rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(128);
        std::thread::spawn(move || {
            while let Ok(bytes) = rx.recv() {
                if writer.write_all(&bytes).is_err() {
                    break;
                }
                let _ = writer.flush();
            }
        });
        self.write_pump = Some(tx);
    }

    pub fn resize(&mut self, cols: u16, rows: u16, cell_w: u32, cell_h: u32) {
        if cols == 0 || rows == 0 {
            return;
        }
        let (cell_w, cell_h) = (cell_w.max(1), cell_h.max(1));
        if cols == self.cols && rows == self.rows && cell_w == self.cell_w && cell_h == self.cell_h
        {
            return;
        }
        let grid_changed = cols != self.cols || rows != self.rows;
        self.cell_w = cell_w;
        self.cell_h = cell_h;
        self.cols = cols;
        self.rows = rows;
        let _ = self.term.resize(cols, rows, cell_w, cell_h);
        if let Some(link) = &mut self.remote {
            // The host resizes its authoritative terminal for every change, pixel-only
            // ones included: glyph metrics drive reflow-independent behavior there too.
            link.send(crate::persistence::ClientCommand::Resize(
                crate::persistence::GridSize {
                    cols,
                    rows,
                    cell_w,
                    cell_h,
                },
            ));
        }
        if !grid_changed {
            return;
        }
        self.history_revision = self.history_revision.wrapping_add(1);
        self.sync_blocks();
        if self.remote.is_some() {
            return;
        }
        if let Some(master) = &self.master {
            let _ = master.resize(PtySize {
                rows,
                cols,
                pixel_width: cols.saturating_mul(cell_w as u16),
                pixel_height: rows.saturating_mul(cell_h as u16),
            });
        }
    }

    pub fn scroll(&mut self, delta: isize) {
        self.term.scroll_viewport(ScrollViewport::Delta(delta));
    }

    pub fn scroll_to(&mut self, row: usize) {
        self.term.scroll_viewport(ScrollViewport::Row(row));
    }

    pub fn scrolled_back(&self) -> usize {
        self.term
            .scrollbar()
            .map(|s| (s.total.saturating_sub(s.len)).saturating_sub(s.offset) as usize)
            .unwrap_or(0)
    }

    pub fn history_rows(&self) -> usize {
        self.term.scrollback_rows().unwrap_or(0)
    }

    /// Reads the scrollback and the viewport in one pass. `top` is the history row of the
    /// first line, so line `i` sits at history row `top + i`. Test-only: production search
    /// reads bounded chunks through `text_between` instead.
    #[cfg(test)]
    pub fn history_snapshot(&mut self) -> (Screen, usize) {
        const SCAN_ROWS: usize = 10_000;
        let history = self.history_rows();
        if history == 0 {
            return (self.snapshot(), 0);
        }
        let back = self.scrolled_back();
        // Scan from the bottom so the newest history is always included.
        self.scroll_to(usize::MAX);
        let above = history.min(SCAN_ROWS).min(u16::MAX as usize) as u16;
        let _ = self
            .render
            .set_overscan(ghostty_vt::render::Overscan { above, below: 0 });
        let screen = self.snapshot();
        let _ = self
            .render
            .set_overscan(ghostty_vt::render::Overscan::default());
        self.scroll_to(history.saturating_sub(back));
        (screen, history - above as usize)
    }

    /// Whether a command is running in the foreground of this shell (not just the prompt):
    /// the pty's foreground process group is not the shell's own.
    pub fn foreground_job(&mut self) -> bool {
        // A persistent session not even started yet is conservatively busy: closing it
        // must never silently drop a shell the user expects to keep running.
        if self.persist_enabled {
            return true;
        }
        if let Some(link) = &self.remote {
            // The host is authoritative; until its first answer arrives, assume work.
            return link.foreground_busy.unwrap_or(true) && !link.exited;
        }
        if let Some(child) = &mut self.child
            && !matches!(child.try_wait(), Ok(None))
        {
            // The shell exited; there is no work left to protect.
            return false;
        }
        #[cfg(unix)]
        {
            let Some(master) = &self.master else {
                return false;
            };
            let Some(fd) = master.as_raw_fd() else {
                return false;
            };
            // The shell is the pty's session leader, so its pid is its process group.
            let Some(shell) = self
                .child
                .as_ref()
                .and_then(|child| child.process_id())
                .map(|pid| pid as libc::pid_t)
            else {
                return false;
            };
            let mut foreground: libc::pid_t = 0;
            // SAFETY: TIOCGPGRP reads the live pty's foreground group into `foreground`.
            let ok = unsafe { libc::ioctl(fd, libc::TIOCGPGRP as _, &mut foreground) } == 0;
            ok && foreground > 0 && foreground != shell
        }
        #[cfg(not(unix))]
        {
            false
        }
    }

    /// Ends the foreground job, so a native chat can take over the pane.
    pub fn terminate_foreground(&mut self) -> bool {
        if let Some(link) = &mut self.remote {
            link.send(crate::persistence::ClientCommand::TerminateForeground);
            return true;
        }
        #[cfg(unix)]
        {
            let Some(master) = &self.master else {
                return false;
            };
            let Some(fd) = master.as_raw_fd() else {
                return false;
            };
            let shell = self
                .child
                .as_ref()
                .and_then(|child| child.process_id())
                .map(|pid| pid as libc::pid_t);
            let mut pgid: libc::pid_t = 0;
            // SAFETY: TIOCGPGRP reads the live pty's foreground group into `pgid`.
            let ok = unsafe { libc::ioctl(fd, libc::TIOCGPGRP as _, &mut pgid) } == 0;
            if !ok || pgid <= 0 || Some(pgid) == shell {
                return false;
            }
            // SAFETY: pgid is a live foreground process group of our pty.
            let sent = unsafe { libc::kill(-pgid, libc::SIGTERM) } == 0;
            if sent {
                self.last_fg_pgid = 0;
            }
            sent
        }
        #[cfg(not(unix))]
        {
            false
        }
    }

    /// Refreshes the command name of the pty's foreground process group.
    pub fn refresh_foreground_command(&mut self) -> bool {
        if self.remote.is_some() {
            // The host reports foreground changes as events; there is no local pty.
            return false;
        }
        #[cfg(unix)]
        {
            let Some(master) = &self.master else {
                return false;
            };
            let Some(fd) = master.as_raw_fd() else {
                return false;
            };
            let mut pgid: libc::pid_t = 0;
            // SAFETY: TIOCGPGRP reads the live pty's foreground process group into `pgid`.
            if unsafe { libc::ioctl(fd, libc::TIOCGPGRP as _, &mut pgid) } != 0 {
                return false;
            }
            if pgid == self.last_fg_pgid {
                return false;
            }
            self.last_fg_pgid = pgid;
            let shell = self
                .child
                .as_ref()
                .and_then(|child| child.process_id())
                .map(|pid| pid as libc::pid_t);
            let next = if pgid <= 0 || Some(pgid) == shell {
                None
            } else {
                crate::platform::process_command(pgid)
            };
            if self.fg_command == next {
                return false;
            }
            self.fg_command = next;
            true
        }
        #[cfg(not(unix))]
        {
            false
        }
    }

    pub fn foreground_command(&self) -> Option<&str> {
        self.fg_command.as_deref()
    }

    /// The command line of the block running right now, as the shell reported it at its
    /// output start (OSC 133;C). It names the program the user launched even when the
    /// foreground process hides behind a wrapper, so app identity can trust it.
    pub(crate) fn running_command(&self) -> Option<&str> {
        self.current_block
            .as_ref()?
            .data
            .command
            .as_deref()
            .filter(|command| !command.trim().is_empty())
    }

    pub(crate) fn set_demo_foreground_command(&mut self, command: Option<&str>) {
        self.fg_command = command.map(str::to_string);
    }

    /// The shell or program pid inside the pty, for host session listings.
    pub(crate) fn child_pid(&self) -> Option<u32> {
        self.child.as_ref().and_then(|child| child.process_id())
    }

    /// Whether the shell or program has exited, reaping its status.
    pub(crate) fn child_finished(&mut self) -> bool {
        match self.child.as_mut().map(|child| child.try_wait()) {
            Some(Ok(None)) => false,
            Some(Ok(Some(_))) => true,
            _ => false,
        }
    }

    /// Takes the child out for an explicit kill-and-reap close.
    pub(crate) fn take_child(&mut self) -> Option<Box<dyn Child + Send + Sync>> {
        self.child.take()
    }

    /// Takes the bell flag, if a BEL arrived.
    pub fn take_bell(&mut self) -> bool {
        std::mem::take(&mut self.bell)
    }

    /// The shell's working directory, when it reports OSC 7.
    pub fn cwd(&self) -> Option<&str> {
        self.cwd.as_deref()
    }

    /// Records the directory a pane was launched in before the shell's first OSC 7.
    pub(crate) fn seed_cwd(&mut self, cwd: Option<&str>) {
        if let Some(cwd) = cwd {
            self.cwd = Some(cwd.to_string());
        }
    }

    /// Prompt rows in absolute history rows, oldest first.
    pub fn prompt_rows(&self) -> Vec<usize> {
        self.iter_blocks().map(|block| block.prompt).collect()
    }

    /// The last accepted OSC 7577 resume record.
    pub fn resume(&self) -> Option<&crate::terminal::resume::ResumeRecord> {
        self.resume.as_ref()
    }

    /// Puts a saved resume record back, for a pane restored from disk.
    pub fn set_resume(&mut self, record: Option<crate::terminal::resume::ResumeRecord>) {
        self.resume = record;
    }

    /// Drains custom private-range OSC payloads for plugin `osc_custom` events.
    pub fn take_custom_osc(&mut self) -> Vec<(u32, String)> {
        self.custom_osc.drain(..).collect()
    }

    pub fn prompt_started(&self) -> bool {
        self.prompt_started
    }

    /// Takes the prompt-start flag set by OSC 133;A.
    pub fn take_prompt_started(&mut self) -> bool {
        std::mem::take(&mut self.prompt_started)
    }

    /// Takes the history-cleared flag set by an explicit scrollback erase or full reset.
    pub(crate) fn take_history_cleared(&mut self) -> bool {
        std::mem::take(&mut self.history_cleared)
    }

    /// The viewport's top row in absolute history rows.
    pub fn viewport_top(&self) -> usize {
        self.history_rows().saturating_sub(self.scrolled_back())
    }

    fn absolute_row(&self) -> usize {
        self.history_rows() + self.term.cursor_y().unwrap_or(0) as usize
    }

    fn clear_history_metadata(&mut self) {
        self.blocks.clear();
        self.current_block = None;
        self.command_started_at = None;
        self.history_cleared = true;
    }

    fn track_cursor_row(&self) -> Option<TrackedGridRef> {
        let y = self.term.cursor_y().ok()?;
        self.term
            .track_grid_ref(Point::Active(PointCoordinate { x: 0, y: y.into() }))
            .ok()
    }

    fn start_block(&mut self) {
        if self
            .current_block
            .as_ref()
            .is_some_and(|block| block.data.started)
        {
            self.finish_block(None);
        }
        self.current_block = None;
        self.command_started_at = None;
        self.block_seq += 1;
        let Some(prompt_pin) = self.track_cursor_row() else {
            return;
        };
        let Some(row) = tracked_row(&prompt_pin) else {
            return;
        };
        self.current_block = Some(TrackedBlock {
            data: CommandBlock {
                id: self.block_seq,
                cwd: self.cwd.clone(),
                prompt: row,
                start: row,
                started: false,
                end: None,
                exit_code: None,
                command: None,
                elapsed: None,
            },
            prompt: prompt_pin,
            start: None,
            end: None,
        });
    }

    fn finish_command_clock(&mut self, exit: Option<i32>) -> Option<Duration> {
        let elapsed = self
            .command_started_at
            .take()
            .map(|started| started.elapsed());
        if let (Some(duration), Some(code)) = (elapsed, exit)
            && duration >= Duration::from_secs(10)
        {
            self.completed_long_command = Some((duration, code));
        }
        elapsed
    }

    fn finish_block(&mut self, exit: Option<i32>) {
        let elapsed = self.finish_command_clock(exit);
        let Some(mut block) = self.current_block.take() else {
            return;
        };
        let Some(end_pin) = self.track_cursor_row() else {
            return;
        };
        block.end = Some(end_pin);
        block.data.exit_code = exit;
        block.data.elapsed = elapsed;
        if !sync_tracked_block(&mut block) {
            return;
        }
        self.blocks.push_back(block);
        while self.blocks.len() > MAX_BLOCKS {
            self.blocks.pop_front();
        }
    }

    /// Synchronizes public block rows with their tracked terminal rows and drops expired blocks.
    pub(crate) fn sync_blocks(&mut self) {
        self.blocks.retain_mut(sync_tracked_block);
        if let Some(mut block) = self.current_block.take()
            && sync_tracked_block(&mut block)
        {
            self.current_block = Some(block);
        }
    }

    fn sync_blocks_after_output(&mut self) {
        if let Some(oldest) = self.blocks.front().or(self.current_block.as_ref())
            && tracked_row(&oldest.prompt) == Some(oldest.data.prompt)
        {
            return;
        }
        self.sync_blocks();
    }

    /// Takes the newest long command completion waiting for a background notification.
    pub fn take_long_command(&mut self) -> Option<(Duration, i32)> {
        self.completed_long_command.take()
    }

    #[cfg(test)]
    pub(crate) fn completed_long_command_pending_for_test(&self) -> bool {
        self.completed_long_command.is_some()
    }

    /// Moves the running command clock backwards for deterministic scenes and tests.
    pub fn backdate_command_start_for_scene(&mut self, duration: Duration) {
        if self
            .current_block
            .as_ref()
            .is_some_and(|block| block.data.started)
        {
            self.command_started_at = Some(Instant::now() - duration);
        }
    }

    /// Finished blocks plus the running one, oldest first.
    pub fn blocks(&self) -> Vec<CommandBlock> {
        self.iter_blocks().cloned().collect()
    }

    /// Finished blocks plus the running one by reference, oldest first.
    pub fn iter_blocks(&self) -> impl DoubleEndedIterator<Item = &CommandBlock> {
        self.blocks
            .iter()
            .map(|block| &block.data)
            .chain(self.current_block.iter().map(|block| &block.data))
    }

    #[cfg(test)]
    pub fn block(&self, id: usize) -> Option<CommandBlock> {
        self.iter_blocks().find(|block| block.id == id).cloned()
    }

    /// The text a block's output range covers, resolved live from its tracked rows and
    /// read without moving the viewport. Missing pins or reordered rows expire the block.
    pub fn block_text(&self, id: usize) -> Option<String> {
        if self.alt_screen() {
            return None;
        }
        let block = self
            .blocks
            .iter()
            .chain(self.current_block.iter())
            .find(|block| block.data.id == id)?;
        let prompt = tracked_row(&block.prompt)?;
        let start = if block.data.started {
            block.start.as_ref().and_then(tracked_row)?
        } else {
            prompt
        };
        let end = match &block.end {
            Some(pin) => tracked_row(pin)?,
            None => self.absolute_row(),
        };
        if prompt > start || start > end {
            return None;
        }
        self.text_between(start, end)
    }

    /// Physical rows `start..end` as newline-terminated text, read in bounded chunks
    /// without moving the viewport. Works on whichever screen is live.
    pub(crate) fn text_between(&self, start: usize, end: usize) -> Option<String> {
        if start == end {
            return Some(String::new());
        }
        if start > end {
            return None;
        }
        let total = self.term.total_rows().ok()?;
        if start >= total || end > total {
            return None;
        }
        let mut out = String::new();
        let mut row = start;
        while row < end {
            let chunk_end = end.min(row + TEXT_CHUNK_ROWS);
            let first = self
                .term
                .grid_ref(Point::Screen(PointCoordinate {
                    x: 0,
                    y: u32::try_from(row).ok()?,
                }))
                .ok()?;
            let last = self
                .term
                .grid_ref(Point::Screen(PointCoordinate {
                    x: self.cols.saturating_sub(1),
                    y: u32::try_from(chunk_end - 1).ok()?,
                }))
                .ok()?;
            let selection = VtSelection::new(first, last, false);
            let mut formatter = Formatter::new(
                &self.term,
                FormatterOptions::new()
                    .with_selection(&selection)
                    .with_trim(true),
            )
            .ok()?;
            let mut bytes = Vec::new();
            formatter.format_to(&mut bytes).ok()?;
            let text = String::from_utf8(bytes).ok()?;
            let chunk_rows = chunk_end - row;
            let mut emitted = 0;
            for line in text.split('\n').take(chunk_rows) {
                out.push_str(line.trim_end());
                out.push('\n');
                emitted += 1;
            }
            while emitted < chunk_rows {
                out.push('\n');
                emitted += 1;
            }
            row = chunk_end;
        }
        Some(out)
    }

    /// Takes the pty output captured for plugins since the last take. Only accumulates
    /// while `capture_plugin_output` is enabled.
    pub fn take_plugin_output(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.plugin_output)
    }

    /// Takes an OSC 52 clipboard write, if one arrived.
    pub fn take_clipboard(&mut self) -> Option<String> {
        self.clipboard.take()
    }

    /// Takes a desktop notification the program asked for.
    pub fn take_notify(&mut self) -> Option<(String, String)> {
        self.notify.take()
    }

    /// The highest-priority OSC 7501 program status reported in this session.
    pub fn program_status(&self) -> Option<ProgramSummary> {
        self.program_status.summary()
    }

    /// A title usable for icon detection: when the remote host explicitly reports an
    /// idle foreground, a stale program title is history rather than a running command.
    pub(crate) fn icon_title<'a>(&self, title: &'a str) -> &'a str {
        if self
            .remote
            .as_ref()
            .is_some_and(|link| link.foreground_busy == Some(false))
        {
            ""
        } else {
            title
        }
    }

    /// The OSC 7501 app identity of a program still running: finished and errored
    /// statuses are history, not proof of what is in the foreground now.
    pub(crate) fn current_app(&self) -> Option<String> {
        self.program_status()
            .filter(|status| {
                !matches!(
                    status.state,
                    crate::terminal::program_status::ProgramState::Done
                        | crate::terminal::program_status::ProgramState::Error
                )
            })
            .and_then(|status| status.app)
    }

    /// Clears finished statuses the user has now seen or interacted with.
    pub fn acknowledge_program_status(&mut self) {
        self.program_status.acknowledge_finished();
        if let Some(link) = &mut self.remote {
            link.send(crate::persistence::ClientCommand::Acknowledge);
        }
    }

    /// The tab chrome's activity signal: explicit OSC 7501 program status first — with
    /// an OSC 9;4 percentage filling in working progress — then OSC 9;4 on its own when
    /// no program status exists. An explicit idle report is a real signal: it suppresses
    /// every fallback instead of producing heuristic dots.
    pub(crate) fn tab_activity(&self) -> Option<crate::terminal::program_status::TabActivity> {
        use crate::terminal::program_status::TabActivity;
        let status = self.program_status.state_and_progress();
        if let Some((state, progress)) = status {
            match state {
                ProgramState::Blocked => return Some(TabActivity::Blocked),
                ProgramState::Error => return Some(TabActivity::Error),
                ProgramState::Working => {
                    let percent = progress.or(match self.osc_progress {
                        Some((ProgressState::Set, percent)) => percent,
                        _ => None,
                    });
                    return Some(TabActivity::Working(percent));
                }
                ProgramState::Done => return Some(TabActivity::Done),
                ProgramState::Idle => {}
            }
        }
        match self.osc_progress {
            Some((ProgressState::Error, _)) => Some(TabActivity::Error),
            Some((ProgressState::Pause, _)) => Some(TabActivity::Paused),
            Some((ProgressState::Set, percent)) => Some(TabActivity::Working(percent)),
            Some((ProgressState::Indeterminate, _)) => Some(TabActivity::Working(None)),
            _ => status.map(|_| TabActivity::Idle),
        }
    }

    /// Takes a status transition waiting to become a desktop notification.
    pub fn take_status_notify(&mut self) -> Option<ProgramSummary> {
        self.pending_status_notify.take()
    }

    /// The command line the shell reported when the running block started, once.
    pub(crate) fn take_command_start(&mut self) -> Option<String> {
        self.pending_command.take()
    }

    /// Pastes text the way the running program asked: bracketed when it enabled DEC 2004,
    /// otherwise with newlines as carriage returns.
    pub fn paste(&mut self, text: &str) {
        self.typed.clear();
        if self
            .term
            .mode(ghostty_vt::terminal::Mode::BRACKETED_PASTE)
            .unwrap_or(false)
        {
            let mut out = b"\x1b[200~".to_vec();
            out.extend_from_slice(text.as_bytes());
            out.extend_from_slice(b"\x1b[201~");
            self.write(&out);
        } else {
            self.write(text.replace('\n', "\r").as_bytes());
        }
    }

    /// Whether the program is on the alternate screen (vim, less, htop): it has no scrollback.
    pub fn alt_screen(&self) -> bool {
        matches!(
            self.term.active_screen(),
            Ok(ghostty_vt::screen::Screen::Alternate)
        )
    }

    /// Whether the running program asked for mouse events.
    pub fn mouse_tracking(&self) -> bool {
        self.term.is_mouse_tracking().unwrap_or(false)
    }

    pub fn cell_px(&self) -> (u32, u32) {
        (self.cell_w, self.cell_h)
    }

    fn mouse_cell(&self, pos: (f32, f32)) -> (u16, u16) {
        let col = (pos.0.max(0.0) / self.cell_w.max(1) as f32).floor() as u16;
        let row = (pos.1.max(0.0) / self.cell_h.max(1) as f32).floor() as u16;
        (
            col.min(self.cols.saturating_sub(1)),
            row.min(self.rows.saturating_sub(1)),
        )
    }

    fn mouse_encoder_size(&self) -> mouse::EncoderSize {
        mouse::EncoderSize {
            screen_width: u32::from(self.cols).saturating_mul(self.cell_w).max(1),
            screen_height: u32::from(self.rows).saturating_mul(self.cell_h).max(1),
            cell_width: self.cell_w.max(1),
            cell_height: self.cell_h.max(1),
            padding_top: 0,
            padding_bottom: 0,
            padding_right: 0,
            padding_left: 0,
        }
    }

    /// Encodes a mouse event in the terminal's surface-pixel space, if it wants one.
    pub fn encode_mouse(
        &mut self,
        action: mouse::Action,
        button: Option<mouse::Button>,
        pos: (f32, f32),
        any_button_pressed: bool,
        mods: ghostty_vt::key::Mods,
    ) -> Vec<u8> {
        if !self.mouse_tracking() {
            return Vec::new();
        }
        let Ok(mut event) = mouse::Event::new() else {
            return Vec::new();
        };
        event.set_action(action);
        event.set_button(button);
        event.set_position(mouse::Position { x: pos.0, y: pos.1 });
        event.set_mods(mods);
        let cell = self.mouse_cell(pos);
        if action == mouse::Action::Motion && self.last_mouse_cell == Some(cell) {
            return Vec::new();
        }
        let size = self.mouse_encoder_size();
        self.mouse
            .set_options_from_terminal(&self.term)
            .set_size(size)
            .set_any_button_pressed(any_button_pressed)
            .set_track_last_cell(true);
        let mut out = Vec::new();
        let _ = self.mouse.encode_to_vec(&event, &mut out);
        self.last_mouse_cell = Some(cell);
        out
    }

    /// Encodes a mouse event for the running program and writes it to the pty.
    pub fn send_mouse(
        &mut self,
        action: mouse::Action,
        button: Option<mouse::Button>,
        pos: (f32, f32),
        any_button_pressed: bool,
        mods: ghostty_vt::key::Mods,
    ) {
        let out = self.encode_mouse(action, button, pos, any_button_pressed, mods);
        if !out.is_empty() {
            self.write(&out);
        }
    }

    /// Reports window focus to programs that asked for it with DEC mode 1004.
    pub fn send_focus(&mut self, focused: bool) {
        if self
            .term
            .mode(ghostty_vt::terminal::Mode::FOCUS_EVENT)
            .unwrap_or(false)
        {
            self.write(if focused { b"\x1b[I" } else { b"\x1b[O" });
        }
    }

    /// Reads the terminal's current viewport into owned rows.
    pub fn snapshot(&mut self) -> Screen {
        if self.render_hold
            && let Some(held) = &self.last_screen
        {
            return held.clone();
        }
        let mut out = Screen::default();
        let snap = match self.render.update(&self.term) {
            Ok(snap) => snap,
            Err(_) => return out,
        };
        let colors = match snap.colors() {
            Ok(colors) => colors,
            Err(_) => return out,
        };
        out.default_fg = [
            colors.foreground.r,
            colors.foreground.g,
            colors.foreground.b,
        ];
        out.default_bg = [
            colors.background.r,
            colors.background.g,
            colors.background.b,
        ];
        let cursor = snap.cursor().ok();
        out.cursor_color = colors
            .cursor
            .map(|c| [c.r, c.g, c.b])
            .unwrap_or(out.default_fg);
        if let Some(cursor) = &cursor {
            out.caret = match cursor.visual_style {
                CursorVisualStyle::Bar => Caret::Bar,
                CursorVisualStyle::Underline => Caret::Underline,
                CursorVisualStyle::Block | CursorVisualStyle::BlockHollow => Caret::Block,
                _ => Caret::Block,
            };
            if cursor.visible {
                out.cursor = cursor.viewport.map(|v| (v.x, v.y));
            }
        }

        let Self {
            row_iter,
            cells,
            image_iter,
            ..
        } = self;
        let mut row_iter = match row_iter.update(&snap) {
            Ok(it) => it,
            Err(_) => return out,
        };
        while let Some(row) = row_iter.next() {
            let mut line = Line::default();
            line.offsets.push(0);
            line.col_starts.push(0);
            let mut visual_col = 0u16;
            let viewport_y = row.viewport_y().ok().filter(|y| *y >= 0).map(|y| y as u32);
            let mut cell_x = 0u16;
            let mut cell_iter = match cells.update(row) {
                Ok(it) => it,
                Err(_) => break,
            };
            while let Some(cell) = cell_iter.next() {
                let x = cell_x;
                cell_x = cell_x.saturating_add(1);
                let raw = cell.raw_cell().ok();
                if raw.and_then(|c| c.has_hyperlink().ok()).unwrap_or(false)
                    && let Some(y) = viewport_y
                    && let Ok(grid) = self
                        .term
                        .grid_ref(Point::Viewport(PointCoordinate { x, y }))
                {
                    let mut buf = [0u8; 2048];
                    if let Ok(len) = grid.hyperlink_uri(&mut buf)
                        && len > 0
                        && let Ok(uri) = std::str::from_utf8(&buf[..len])
                    {
                        match line.links.last_mut() {
                            Some((_, to, prev)) if prev == uri && *to == x => *to = x + 1,
                            _ => line.links.push((x, x + 1, uri.to_string())),
                        }
                    }
                }
                let wide = raw.and_then(|c| c.wide().ok()).unwrap_or(CellWide::Narrow);
                if matches!(wide, CellWide::SpacerTail | CellWide::SpacerHead) {
                    // The second half of a wide glyph draws nothing; the glyph covers both cells.
                    continue;
                }
                let mut text = String::new();
                let _ = cell.graphemes_utf8(&mut text);
                // Kitty unicode placeholders (U+10EEEE) mark cells covered by an image; the
                // image element draws the pixels, so never render the placeholder as a glyph.
                if text.is_empty() || text.starts_with('\u{10EEEE}') {
                    text.clear();
                    text.push(' ');
                }
                let style = Self::style_of(cell, &colors.palette);
                line.text.push_str(&text);
                let end = line.text.len() as u32;
                line.offsets.push(end);
                visual_col = visual_col.saturating_add(if wide == CellWide::Wide { 2 } else { 1 });
                line.col_starts.push(visual_col);

                match line.runs.last_mut() {
                    Some(run) if run.style == style => run.end = end,
                    _ => line.runs.push(Run { style, end }),
                }
            }
            out.lines.push(line);
        }
        let mut placements = Vec::new();
        if let Ok(mut iter) = image_iter.update(&snap) {
            while let Some(placement) = iter.next() {
                if let Ok(placement) = placement {
                    placements.push(placement);
                }
            }
        }
        let _ = snap.clean();
        self.collect_images(&mut out, placements);
        self.last_screen = Some(out.clone());
        out
    }

    fn style_of(
        cell: &ghostty_vt::render::CellIteration<'_>,
        palette: &[ghostty_vt::style::RgbColor; 256],
    ) -> RowStyle {
        use ghostty_vt::style::{StyleColor, Underline};
        let style = cell.style().unwrap_or_default();
        let fg = cell.fg_color().ok().flatten().map(|c| [c.r, c.g, c.b]);
        let bg = cell.bg_color().ok().flatten().map(|c| [c.r, c.g, c.b]);
        let underline = match style.underline {
            Underline::Single => UnderlineStyle::Single,
            Underline::Double => UnderlineStyle::Double,
            Underline::Curly => UnderlineStyle::Curly,
            Underline::Dotted => UnderlineStyle::Dotted,
            Underline::Dashed => UnderlineStyle::Dashed,
            _ => UnderlineStyle::None,
        };
        let underline_color = match style.underline_color {
            StyleColor::Rgb(c) => Some([c.r, c.g, c.b]),
            StyleColor::Palette(index) => {
                let c = palette[index.0 as usize];
                Some([c.r, c.g, c.b])
            }
            StyleColor::None => None,
        };
        RowStyle {
            fg,
            bg,
            bold: style.bold,
            italic: style.italic,
            faint: style.faint,
            underline,
            underline_color,
            strike: style.strikethrough,
            inverse: style.inverse,
            invisible: style.invisible,
        }
    }

    /// Turns this frame's Kitty placements into cell-space images with decoded pixels.
    fn collect_images(&mut self, out: &mut Screen, mut placements: Vec<ImagePlacement>) {
        placements.sort_by_key(|p| (p.layer, p.z));
        let cw = self.cell_w as f32;
        let ch = self.cell_h as f32;
        let mut live = std::collections::HashSet::new();
        for placement in placements {
            let key = (
                placement.image_id,
                placement.image_generation,
                placement.source_x,
                placement.source_y,
                placement.source_width,
                placement.source_height,
            );
            live.insert(key);
            let pixels = match self.image_cache.get(&key) {
                Some(pixels) => pixels.clone(),
                None => {
                    let Some(pixels) = self.decode_image(&placement) else {
                        continue;
                    };
                    self.image_cache.insert(key, pixels.clone());
                    pixels
                }
            };
            out.images.push(ScreenImage {
                above_text: matches!(placement.layer, ImageLayer::AboveText),
                x: placement.viewport_col as f32 + placement.cell_offset_x as f32 / cw,
                y: placement.viewport_row as f32 + placement.cell_offset_y as f32 / ch,
                w: placement.pixel_width as f32 / cw,
                h: placement.pixel_height as f32 / ch,
                pixels,
            });
        }
        self.image_cache.retain(|key, _| live.contains(key));
    }

    /// Decodes one placement's source rect into RGBA8 pixels, or `None` when the image has
    /// not arrived or its format is not one we can read.
    fn decode_image(&self, placement: &ImagePlacement) -> Option<rune::Pixels> {
        use ghostty_vt::kitty::graphics::ImageFormat;
        let graphics = self.term.kitty_graphics().ok()?;
        let image = graphics.image(placement.image_id)?;
        let (width, height) = (image.width().ok()?, image.height().ok()?);
        let format = image.format().ok()?;
        let data = image.data().ok()?;
        let channels: u64 = match format {
            ImageFormat::Rgb => 3,
            ImageFormat::Rgba => 4,
            ImageFormat::GrayAlpha => 2,
            ImageFormat::Gray => 1,
            _ => return None,
        };
        let needed = u64::from(width)
            .checked_mul(u64::from(height))
            .and_then(|pixels| pixels.checked_mul(channels))?;
        if width == 0 || height == 0 || needed > data.len() as u64 {
            return None;
        }
        let (sx, sy) = (
            placement.source_x.min(width),
            placement.source_y.min(height),
        );
        let sw = placement.source_width.min(width - sx);
        let sh = placement.source_height.min(height - sy);
        if sw == 0 || sh == 0 {
            return None;
        }
        let capacity = (sw as usize)
            .checked_mul(sh as usize)
            .and_then(|pixels| pixels.checked_mul(4))?;
        let mut rgba = Vec::with_capacity(capacity);
        let channels = channels as usize;
        for y in sy..sy + sh {
            for x in sx..sx + sw {
                let pixel = u64::from(y) * u64::from(width) + u64::from(x);
                let offset = usize::try_from(pixel).ok()?.checked_mul(channels)?;
                match format {
                    ImageFormat::Rgb => rgba.extend_from_slice(&[
                        data[offset],
                        data[offset + 1],
                        data[offset + 2],
                        255,
                    ]),
                    ImageFormat::Rgba => rgba.extend_from_slice(&data[offset..offset + 4]),
                    ImageFormat::GrayAlpha => {
                        let (gray, alpha) = (data[offset], data[offset + 1]);
                        rgba.extend_from_slice(&[gray, gray, gray, alpha]);
                    }
                    ImageFormat::Gray => {
                        let gray = data[offset];
                        rgba.extend_from_slice(&[gray, gray, gray, 255]);
                    }
                    _ => return None,
                }
            }
        }
        Some(rune::Pixels::from_rgba(sw, sh, rgba))
    }

    /// OSC 9;4 progress from the active program, `None` when removed.
    pub fn osc_progress(&self) -> Option<(ProgressState, Option<u8>)> {
        self.osc_progress
    }

    /// When a synchronized-output hold must be released, if one is active.
    pub fn render_hold_deadline(&self) -> Option<Instant> {
        self.render_hold.then_some(self.hold_deadline).flatten()
    }

    /// Releases a synchronized-output hold that outlived its timeout.
    pub fn expire_render_hold(&mut self) {
        if self.render_hold && self.hold_deadline.is_some_and(|d| Instant::now() >= d) {
            self.render_hold = false;
            self.hold_deadline = None;
            let _ = self.term.set_mode(Mode::SYNC_OUTPUT, false);
        }
    }

    /// Advances Kitty graphics animations and returns how long until the next frame is due.
    pub fn tick_kitty_animations(&mut self) -> Option<Duration> {
        let now = self.kitty_start.elapsed().as_millis() as u64;
        let next = self.term.tick_kitty_animations(now).ok().flatten()?;
        Some(Duration::from_millis(next.saturating_sub(now)))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
        }
        self.writer = None;
        self.master = None;
    }
}

/// Converts the local-machine forms of OSC 7 into a filesystem path. Remote hosts and
/// malformed percent encoding are rejected instead of being treated as launch directories.
fn path_from_osc7(raw: &str) -> Option<String> {
    if raw.starts_with('/') {
        return Some(raw.to_string());
    }
    let rest = raw.strip_prefix("file://")?;
    let slash = rest.find('/')?;
    let host = &rest[..slash];
    let encoded_path = &rest[slash..];
    let local = local_hostname();
    let host_matches = host.is_empty()
        || host.eq_ignore_ascii_case("localhost")
        || local.as_deref().is_some_and(|local| {
            host.eq_ignore_ascii_case(local)
                || local
                    .split('.')
                    .next()
                    .is_some_and(|first| host.eq_ignore_ascii_case(first))
        });
    if !host_matches {
        return None;
    }
    let path = percent_decode(encoded_path)?;
    path.starts_with('/').then_some(path)
}

fn local_hostname() -> Option<String> {
    let mut buf = [0 as libc::c_char; 256];
    // SAFETY: `buf` is valid writable storage of the length passed to gethostname.
    if unsafe { libc::gethostname(buf.as_mut_ptr(), buf.len()) } != 0 {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    // SAFETY: the bytes up to the first NUL (or the full buffer) were initialized by the
    // successful gethostname call above.
    let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, len) };
    String::from_utf8(bytes.to_vec()).ok()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::*;

    /// The pty path end to end: a real shell on a real pty, its prompt arriving through the
    /// reader thread, and a command's output coming back.
    #[test]
    fn shell_round_trip() {
        let waker: Waker = Arc::new(|| {});
        let mut s = Session::new(80, 24).unwrap();
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
        s.start_shell(waker, &shell, None, None, false).unwrap();

        let text = |s: &mut Session| -> String {
            s.drain();
            s.snapshot()
                .lines
                .iter()
                .map(|l| l.text.trim_end().to_string())
                .collect::<Vec<_>>()
                .join("\n")
        };
        let wait = |s: &mut Session, secs: u64, f: &dyn Fn(&str) -> bool| -> bool {
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(secs) {
                if f(&text(s)) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            false
        };

        assert!(
            wait(&mut s, 10, &|t| !t.trim().is_empty()),
            "the shell printed no prompt"
        );
        s.write(b"echo $((40+2))\n");
        assert!(
            wait(&mut s, 10, &|t| t.lines().any(|l| l.trim() == "42")),
            "the shell's answer never arrived:\n{}",
            text(&mut s)
        );
    }

    #[test]
    fn scroll_directions_and_scrollbar() {
        let mut s = Session::new(80, 10).unwrap();
        let mut bytes = Vec::new();
        for n in 0..50 {
            bytes.extend_from_slice(format!("line {n:03}\r\n").as_bytes());
        }
        s.feed(&bytes);

        let text = |s: &mut Session| -> Vec<String> {
            s.snapshot()
                .lines
                .iter()
                .map(|line| line.text.trim_end().to_string())
                .collect()
        };

        assert!(s.history_rows() > 0);
        assert_eq!(s.scrolled_back(), 0);
        let bottom = text(&mut s);

        s.scroll(-5);
        assert_eq!(s.scrolled_back(), 5);
        let up = text(&mut s);
        assert_ne!(up[0], bottom[0]);
        assert!(up[0] < bottom[0]);

        s.scroll(5);
        assert_eq!(s.scrolled_back(), 0);
        assert_eq!(text(&mut s), bottom);

        s.scroll_to(0);
        assert_eq!(s.scrolled_back(), s.history_rows());
    }

    #[test]
    fn history_snapshot_reads_the_scrollback_above_the_viewport() {
        let mut s = Session::new(20, 4).unwrap();
        for n in 0..40 {
            s.feed(format!("linha {n:03}\r\n").as_bytes());
        }
        let history = s.history_rows();
        assert!(history > 0);
        s.scroll(-3);
        let back = s.scrolled_back();

        let (screen, top) = s.history_snapshot();
        assert_eq!(top, history.saturating_sub(10_000));
        assert!(screen.lines.len() >= history);
        assert!(screen.lines[0].text.starts_with("linha"));
        assert!(
            screen
                .lines
                .iter()
                .any(|line| line.text.contains("linha 039")),
            "the newest history must be scanned too"
        );

        // The overscan is reset for the next viewport snapshot, and the scroll position kept.
        assert_eq!(s.snapshot().lines.len(), 4);
        assert_eq!(s.scrolled_back(), back);
    }

    #[test]
    fn foreground_job_is_false_without_a_shell() {
        // No pty opened yet: nothing is running, so closing need not ask.
        let mut s = Session::new(20, 4).unwrap();
        assert!(!s.foreground_job());
    }

    #[test]
    fn foreground_job_sees_a_running_command() {
        let waker: Waker = Arc::new(|| {});
        let mut s = Session::new(80, 24).unwrap();
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
        s.start_shell(waker, &shell, None, None, false).unwrap();

        let wait = |s: &mut Session, secs: u64, f: &dyn Fn(&mut Session) -> bool| -> bool {
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(secs) {
                s.drain();
                if f(s) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            false
        };
        assert!(
            wait(&mut s, 10, &|s| {
                s.snapshot()
                    .lines
                    .iter()
                    .any(|line| !line.text.trim().is_empty())
            }),
            "the shell printed no prompt"
        );
        assert!(!s.foreground_job(), "at the prompt only the shell runs");

        s.write(b"sleep 5\n");
        assert!(
            wait(&mut s, 5, &|s| s.foreground_job()),
            "the running command was not seen"
        );
        assert!(
            wait(&mut s, 5, &|s| {
                s.refresh_foreground_command();
                s.foreground_command()
                    .is_some_and(|command| command.contains("sleep"))
            }),
            "the foreground command was not read: {:?}",
            s.foreground_command()
        );
        s.write(&[0x03]);
        assert!(
            wait(&mut s, 5, &|s| !s.foreground_job()),
            "the shell did not come back to the foreground"
        );
        assert!(
            wait(&mut s, 5, &|s| {
                s.refresh_foreground_command();
                s.foreground_command().is_none()
            }),
            "the foreground command did not clear"
        );
    }

    #[test]
    fn mouse_sgr_click_drag_hover_and_wheel() {
        let mods = ghostty_vt::key::Mods::empty();
        let mut s = Session::new(80, 24).unwrap();
        s.feed(b"\x1b[?1000h\x1b[?1006h");
        assert_eq!(
            s.encode_mouse(
                mouse::Action::Press,
                Some(mouse::Button::Left),
                (12.0, 20.0),
                true,
                mods,
            ),
            b"\x1b[<0;2;2M"
        );
        assert_eq!(
            s.encode_mouse(
                mouse::Action::Release,
                Some(mouse::Button::Left),
                (12.0, 20.0),
                false,
                mods,
            ),
            b"\x1b[<0;2;2m"
        );
        assert_eq!(
            s.encode_mouse(
                mouse::Action::Press,
                Some(mouse::Button::Four),
                (12.0, 20.0),
                false,
                mods,
            ),
            b"\x1b[<64;2;2M"
        );
        assert_eq!(
            s.encode_mouse(
                mouse::Action::Press,
                Some(mouse::Button::Five),
                (12.0, 20.0),
                false,
                mods,
            ),
            b"\x1b[<65;2;2M"
        );

        let mut s = Session::new(80, 24).unwrap();
        s.feed(b"\x1b[?1002h\x1b[?1006h");
        assert_eq!(
            s.encode_mouse(
                mouse::Action::Motion,
                Some(mouse::Button::Left),
                (20.0, 40.0),
                true,
                mods,
            ),
            b"\x1b[<32;3;3M"
        );

        let mut s = Session::new(80, 24).unwrap();
        s.feed(b"\x1b[?1003h\x1b[?1006h");
        assert_eq!(
            s.encode_mouse(mouse::Action::Motion, None, (28.0, 60.0), false, mods,),
            b"\x1b[<35;4;4M"
        );
    }

    #[test]
    fn inverse_and_background_runs() {
        let first = |bytes: &[u8]| {
            let mut s = Session::new(80, 24).unwrap();
            s.feed(bytes);
            s.snapshot().lines.remove(0)
        };

        let line = first(b"\x1b[7mhello\x1b[0m");
        let style = line.runs[0].style;
        assert!(style.inverse);
        assert_eq!(style.fg, None);
        assert_eq!(style.bg, None);

        let line = first(b"\x1b[31;7merr\x1b[0m");
        let style = line.runs[0].style;
        assert!(style.inverse);
        assert!(style.fg.is_some());
        assert_eq!(style.bg, None);

        let line = first(b"\x1b[48;2;30;40;50m   \x1b[0m");
        assert!(line.text.starts_with("   "));
        assert_eq!(line.runs[0].style.bg, Some([30, 40, 50]));
    }

    #[test]
    fn wide_glyph_col_starts() {
        let mut s = Session::new(80, 24).unwrap();
        s.feed("a\u{4e2d}b".as_bytes());
        let line = &s.snapshot().lines[0];
        assert_eq!(&line.col_starts[..4], &[0, 1, 3, 4]);
    }

    #[test]
    fn pi_mouse_mode_suppresses_same_cell_click_jitter() {
        let mods = ghostty_vt::key::Mods::empty();
        let mut s = Session::new(80, 24).unwrap();
        s.feed(b"\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1004h\x1b[?1006h");
        assert_eq!(
            s.encode_mouse(
                mouse::Action::Press,
                Some(mouse::Button::Left),
                (12.0, 20.0),
                true,
                mods,
            ),
            b"\x1b[<0;2;2M"
        );
        assert_eq!(
            s.encode_mouse(
                mouse::Action::Motion,
                Some(mouse::Button::Left),
                (15.0, 30.0),
                true,
                mods,
            ),
            b""
        );
        assert_eq!(
            s.encode_mouse(
                mouse::Action::Motion,
                Some(mouse::Button::Left),
                (20.0, 20.0),
                true,
                mods,
            ),
            b"\x1b[<32;3;2M"
        );
        assert_eq!(
            s.encode_mouse(
                mouse::Action::Release,
                Some(mouse::Button::Left),
                (20.0, 20.0),
                false,
                mods,
            ),
            b"\x1b[<0;3;2m"
        );
    }
    #[test]
    fn osc_133_marks_become_command_blocks() {
        let mut session = Session::new(80, 24).unwrap();
        session.feed(
            b"\x1b]133;A\x1b\\$ echo hi\r\n\x1b]133;C;cmdline_url=echo%20hi\x07hi\r\n\x1b]133;D;0\x07\x1b]133;A\x07",
        );
        let blocks = session.blocks();
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].prompt, 0);
        assert_eq!(blocks[0].start, 1);
        assert_eq!(blocks[0].end, Some(2));
        assert_eq!(blocks[0].exit_code, Some(0));
        assert_eq!(blocks[0].command.as_deref(), Some("echo hi"));
        let text = session.block_text(blocks[0].id).unwrap();
        assert_eq!(text, "hi\n");
    }

    #[test]
    fn running_command_tracks_the_shells_running_block() {
        let mut session = Session::new(80, 24).unwrap();
        session.feed(b"\x1b]133;A\x07$ pi\r\n\x1b]133;C;cmdline_url=pi\x07");
        assert_eq!(session.running_command(), Some("pi"));
        assert_eq!(
            session.take_command_start().as_deref(),
            Some("pi"),
            "the app takes the started command once"
        );
        assert_eq!(session.take_command_start(), None);
        session.feed(b"\x1b]133;D;0\x07\x1b]133;A\x07");
        assert_eq!(
            session.running_command(),
            None,
            "a finished block is history"
        );
    }

    #[test]
    fn osc7_file_uris_decode_only_local_paths() {
        assert_eq!(
            path_from_osc7("file:///tmp/a%20b/%C3%A9").as_deref(),
            Some("/tmp/a b/é")
        );
        assert_eq!(
            path_from_osc7("file://localhost/tmp").as_deref(),
            Some("/tmp")
        );
        assert_eq!(path_from_osc7("file://some-other-host.example/tmp"), None);
        assert_eq!(path_from_osc7("/tmp").as_deref(), Some("/tmp"));
        assert_eq!(path_from_osc7("nonsense"), None);
        assert_eq!(path_from_osc7("file:///tmp/%ZZ"), None);

        let mut session = Session::new(80, 24).unwrap();
        session.feed(b"\x1b]7;file:///tmp\x07");
        session.flush_events_for_test();
        assert_eq!(session.cwd(), Some("/tmp"));
    }

    #[test]
    fn osc_7501_query_replies_with_supported_features() {
        let mut session = Session::new(80, 24).unwrap();
        session.feed(b"\x1b]7501;?\x07");
        assert_eq!(
            session.written,
            vec![ProgramStatusStore::FEATURE_REPLY.to_vec()]
        );
    }

    #[test]
    fn osc_7501_reset_and_notification_transition_are_integrated() {
        let mut session = Session::new(80, 24).unwrap();
        session.feed(b"\x1b]7501;state=done\x1b\\");
        assert_eq!(
            session.take_status_notify().map(|summary| summary.state),
            Some(crate::terminal::program_status::ProgramState::Done)
        );
        session.feed(b"\x1b]7501;state=working\x1b\\");
        assert!(session.program_status().is_some());
        session.feed(b"\x1bc");
        assert!(session.program_status().is_none());

        session.feed(b"\x1b]7501;state=done\x1b\\");
        let _ = session.take_status_notify();
        session.feed(b"\x1b]7501;state=working:id=worker\x1b\\");
        session.feed(b"\x1b]133;A\x1b\\");
        assert_eq!(
            session.take_status_notify().map(|summary| summary.state),
            Some(crate::terminal::program_status::ProgramState::Done),
            "a done record unmasked by the next prompt should become observable"
        );
    }

    #[test]
    fn command_elapsed_and_long_completion_are_consume_once() {
        let mut session = Session::new(80, 24).unwrap();
        session.feed(b"\x1b]133;A\x07$ short\r\n\x1b]133;C\x07");
        session.backdate_command_start_for_scene(std::time::Duration::from_secs(2));
        session.feed(b"ok\r\n\x1b]133;D;0\x07");
        assert_eq!(session.take_long_command(), None);

        session.feed(b"\x1b]133;A\x07$ long\r\n\x1b]133;C\x07");
        session.backdate_command_start_for_scene(std::time::Duration::from_secs(10));
        session.feed(b"done\r\n\x1b]133;D;1\x07");
        let block = session
            .iter_blocks()
            .rev()
            .find(|block| block.end.is_some())
            .unwrap();
        assert!(block.elapsed.is_some_and(|elapsed| elapsed.as_secs() >= 10));
        let (duration, code) = session.take_long_command().expect("long command queued");
        assert!(duration.as_secs() >= 10);
        assert_eq!(code, 1);
        assert_eq!(
            session.take_long_command(),
            None,
            "the notification is consume-once"
        );
    }

    fn feed_lines(session: &mut Session, prefix: &str, count: usize) {
        for n in 0..count {
            session.feed(format!("{prefix}{n}\r\n").as_bytes());
        }
    }

    fn feed_numbered_block(session: &mut Session, command: &str, lines: usize) -> usize {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(
            format!("\x1b]133;A\x07$ {command}\r\n\x1b]133;C;cmdline_url={command}\x07").as_bytes(),
        );
        for n in 0..lines {
            bytes.extend_from_slice(format!("{command}-{n}\r\n").as_bytes());
        }
        bytes.extend_from_slice(b"\x1b]133;D;0\x07");
        session.feed(&bytes);
        session
            .iter_blocks()
            .rev()
            .find(|block| block.end.is_some())
            .expect("finished command block")
            .id
    }

    fn numbered_output(command: &str, lines: usize) -> String {
        (0..lines).map(|n| format!("{command}-{n}\n")).collect()
    }

    fn screen_text(session: &mut Session) -> String {
        session
            .snapshot()
            .lines
            .iter()
            .map(|line| line.text.trim_end())
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn history_text(session: &mut Session) -> String {
        session
            .history_snapshot()
            .0
            .lines
            .iter()
            .map(|line| line.text.trim_end())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn blocks_expire_and_surviving_rows_rebase_when_pages_prune() {
        let mut session = Session::new(80, 50).unwrap();
        session.apply_scrollback(None, Some(80));
        let expired = feed_numbered_block(&mut session, "expired", 8);
        assert_eq!(
            session.block_text(expired).as_deref(),
            Some(numbered_output("expired", 8).as_str())
        );

        let mut candidates = Vec::new();
        let mut previous = session.history_rows();
        let mut pruned = false;
        for round in 0..90usize {
            let command = format!("survivor{round}");
            let id = feed_numbered_block(&mut session, &command, 2);
            let prompt = session.block(id).map(|block| block.prompt);
            candidates.push((id, prompt, command));
            for n in 0..6 {
                session.feed(format!("boundary-{round}-{n}\r\n").as_bytes());
                let rows = session.history_rows();
                if rows < previous {
                    pruned = true;
                    break;
                }
                previous = rows;
            }
            if pruned {
                break;
            }
        }
        assert!(pruned, "the block filler should cross a page prune");

        assert!(
            session.block(expired).is_none(),
            "the old block should expire with its pruned prompt row"
        );
        assert!(session.block_text(expired).is_none());

        let survivors = candidates
            .iter()
            .filter(|(id, prompt, _)| {
                let (Some(before), Some(after)) = (prompt, session.block(*id)) else {
                    return false;
                };
                after.prompt < *before
            })
            .collect::<Vec<_>>();
        assert!(
            !survivors.is_empty(),
            "some pre-prune blocks should survive and rebase: {:?}",
            candidates
                .iter()
                .map(|(id, prompt, _)| (*id, prompt, session.block(*id).map(|b| b.prompt)))
                .collect::<Vec<_>>()
        );
        for (id, _, command) in survivors {
            assert_eq!(
                session.block_text(*id).as_deref(),
                Some(numbered_output(command, 2).as_str()),
                "a rebased block must read exactly its own surviving rows"
            );
        }
    }

    #[test]
    fn oversized_running_block_expires_instead_of_returning_a_tail() {
        let mut session = Session::new(80, 5).unwrap();
        session.apply_scrollback(None, Some(80));
        session.feed(b"\x1b]133;A\x07$ huge\r\n\x1b]133;C;cmdline_url=huge\x07");
        let id = session.iter_blocks().next_back().expect("running block").id;
        session.backdate_command_start_for_scene(Duration::from_secs(10));

        let mut bytes = Vec::new();
        for n in 0..700 {
            bytes.extend_from_slice(format!("huge-{n}\r\n").as_bytes());
        }
        session.feed(&bytes);

        assert!(session.block(id).is_none());
        assert!(session.block_text(id).is_none());
        session.feed(b"\x1b]133;D;1\x07");
        let (duration, code) = session
            .take_long_command()
            .expect("expired running command still reports completion");
        assert!(duration.as_secs() >= 10);
        assert_eq!(code, 1);
    }

    #[test]
    fn block_output_survives_resize_reflow() {
        let mut session = Session::new(80, 5).unwrap();
        for n in 0..24 {
            session.feed(format!("{:0<52}-wide-{n}\r\n", "").as_bytes());
        }
        let id = feed_numbered_block(&mut session, "resize", 7);
        let before = session.block(id).expect("block before resize");
        let before_prompt = before.prompt;
        session.resize(40, 5, 8, 17);

        let after = session
            .block(id)
            .expect("block should survive resize reflow");
        assert_ne!(
            after.prompt, before_prompt,
            "narrower reflow should move the command block rows"
        );
        assert_eq!(
            session.block_text(id).as_deref(),
            Some(numbered_output("resize", 7).as_str())
        );
    }

    #[test]
    fn alternate_screen_preserves_primary_blocks_without_reading_them() {
        let mut session = Session::new(80, 5).unwrap();
        let id = feed_numbered_block(&mut session, "primary", 6);
        let expected = numbered_output("primary", 6);
        assert_eq!(session.block_text(id).as_deref(), Some(expected.as_str()));

        session.feed(b"\x1b[?1049h");
        let primary_before: Vec<CommandBlock> = session.blocks();
        session.feed(
            b"\x1b]133;A\x07alt-prompt\r\n\x1b]133;C;cmdline_url=alt\x07alt-output\r\n\x1b]133;D;0\x07",
        );
        assert_eq!(
            session.blocks(),
            primary_before,
            "OSC 133 marks on the alternate screen must not touch primary blocks"
        );
        assert!(
            session.block(id).is_some(),
            "primary metadata survives alternate screen"
        );
        assert!(
            session.block_text(id).is_none(),
            "primary rows must not be read through the alternate screen formatter"
        );
        session.feed(b"alt-screen-text\r\n");
        session.feed(b"\x1b[?1049l");
        assert_eq!(session.block_text(id).as_deref(), Some(expected.as_str()));
    }

    #[test]
    fn block_output_reads_600_rows_in_chunks_without_moving_viewport() {
        let mut session = Session::new(80, 10).unwrap();
        let blanks = [1, 255, 256, 511, 599];
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"\x1b]133;A\x07$ chunks\r\n\x1b]133;C;cmdline_url=chunks\x07");
        let mut expected = String::new();
        for n in 0..620 {
            if blanks.contains(&n) {
                bytes.extend_from_slice(b"\r\n");
            } else {
                bytes.extend_from_slice(format!("row-{n:03}-é🙂\r\n").as_bytes());
                expected.push_str(&format!("row-{n:03}-é🙂"));
            }
            expected.push('\n');
        }
        bytes.extend_from_slice(b"\x1b]133;D;0\x07");
        session.feed(&bytes);
        let id = session
            .iter_blocks()
            .rev()
            .find(|block| block.end.is_some())
            .expect("chunked block")
            .id;

        session.scroll_to(7);
        let before_back = session.scrolled_back();
        let before_top = session.viewport_top();
        let text = session.block_text(id).expect("chunked output");
        assert_eq!(text, expected);
        assert_eq!(text.matches('\n').count(), 620);
        assert_eq!(session.scrolled_back(), before_back);
        assert_eq!(session.viewport_top(), before_top);
    }

    #[test]
    fn scrollback_retains_five_thousand_lines_at_wide_width() {
        let mut session = Session::new(240, 50).unwrap();
        for n in 1..=5000 {
            session.feed(format!("{n}\r\n").as_bytes());
        }

        session.scroll_to(0);
        assert_eq!(session.snapshot().lines[0].text.trim_end(), "1");

        let (screen, _) = session.history_snapshot();
        assert!(
            screen.lines.iter().any(|line| line.text.trim_end() == "1"),
            "oldest line missing from history scan"
        );
        assert!(
            screen
                .lines
                .iter()
                .any(|line| line.text.trim_end() == "5000"),
            "newest line missing from history scan"
        );
        assert!(
            screen.lines.len() > session.rows as usize,
            "the scan should include scrollback and the live viewport"
        );
    }

    #[test]
    fn macos_clear_sequence_split_across_reads_purges_history_and_stale_blocks() {
        let mut session = Session::new(80, 10).unwrap();
        session.feed(
            b"\x1b]133;A\x07$ echo old\r\n\x1b]133;C;cmdline_url=echo%20old\x07old\r\n\x1b]133;D;0\x07",
        );
        feed_lines(&mut session, "old-", 30);
        let old_max_id = session.blocks().iter().map(|block| block.id).max().unwrap();
        let old_block_id = session.blocks()[0].id;
        assert!(session.history_rows() > 0);

        session.feed(b"\x1b]133;A\x07$ clear\r\n\x1b]133;C;cmdline_url=clear\x07");
        session.feed(b"\x1b[3");
        session.feed(
            b"J\x1b[H\x1b[2J\x1b]133;D;0\x07\x1b]133;A\x07$ echo new\r\n\x1b]133;C;cmdline_url=echo%20new\x07new\r\n",
        );

        assert!(session.take_history_cleared());
        assert!(!session.take_history_cleared());
        assert_eq!(session.history_rows(), 0);
        assert!(!history_text(&mut session).contains("old-0"));
        assert!(!screen_text(&mut session).contains("old-0"));
        assert!(screen_text(&mut session).contains("new"));
        assert!(session.block_text(old_block_id).is_none());
        let blocks = session.blocks();
        assert!(!blocks.is_empty());
        assert!(
            blocks.iter().all(|block| block.id > old_max_id),
            "block ids must remain monotonic after the purge: {blocks:?}"
        );
        assert!(
            blocks
                .iter()
                .any(|block| block.command.as_deref() == Some("echo new")),
            "the post-clear command should still be marked: {blocks:?}"
        );
        assert!(
            blocks
                .iter()
                .all(|block| block.command.as_deref() != Some("echo old")),
            "stale pre-clear metadata survived: {blocks:?}"
        );
    }

    #[test]
    fn macos_clear_sequence_erases_history_without_command_metadata() {
        let mut session = Session::new(80, 10).unwrap();
        feed_lines(&mut session, "unmarked-clear-", 30);
        session.feed(b"\x1b]133;A\x07$ cls\r\n\x1b]133;C\x07");
        assert!(session.history_rows() > 0);

        for byte in b"\x1b[3J\x1b[H\x1b[2J" {
            session.feed(&[*byte]);
        }

        assert_eq!(session.history_rows(), 0);
        assert!(session.take_history_cleared());
    }

    #[test]
    fn intervening_output_breaks_the_contiguous_clear_sequence() {
        let mut session = Session::new(80, 10).unwrap();
        feed_lines(&mut session, "before-ed3-", 30);
        session.feed(b"\x1b[3J");
        assert!(session.take_history_cleared());

        feed_lines(&mut session, "new-output-", 30);
        session.feed(b"\x1b[H\x1b[2J");

        assert!(history_text(&mut session).contains("new-output-0"));
        assert!(
            !session.take_history_cleared(),
            "generic HOME+ED2 after intervening output must not erase history"
        );
    }

    #[test]
    fn exact_marked_clear_ed2_erases_scrollback_across_split_reads() {
        for encoded in ["clear", "command%20clear", "%2Fusr%2Fbin%2Fclear"] {
            let mut session = Session::new(80, 10).unwrap();
            feed_lines(&mut session, "line-", 30);
            assert!(session.history_rows() > 0);
            let mark = format!("\x1b]133;A\x07$ clear\r\n\x1b]133;C;cmdline_url={encoded}\x07");
            session.feed(mark.as_bytes());
            session.feed(b"\x1b[");
            session.feed(b"2");
            assert!(session.history_rows() > 0);
            session.feed(b"J");

            assert_eq!(
                session.history_rows(),
                0,
                "marked {encoded} ED2 should receive ED3"
            );
            assert!(
                session.take_history_cleared(),
                "no purge flag for {encoded}"
            );
        }
    }

    #[test]
    fn unmarked_ed2_clear_x_and_alt_screen_erases_do_not_purge_primary_history() {
        let mut session = Session::new(80, 10).unwrap();
        feed_lines(&mut session, "plain-", 30);
        session.feed(b"\x1b[2J");
        assert!(history_text(&mut session).contains("plain-0"));
        assert!(!session.take_history_cleared());

        let mut session = Session::new(80, 10).unwrap();
        feed_lines(&mut session, "keep-x-", 30);
        session.feed(b"\x1b]133;A\x07$ clear -x\r\n\x1b]133;C;cmdline_url=clear%20-x\x07");
        session.feed(b"\x1b[2J");
        assert!(history_text(&mut session).contains("keep-x-0"));
        assert!(!session.take_history_cleared());

        let mut session = Session::new(80, 10).unwrap();
        feed_lines(&mut session, "alt-", 30);
        session.feed(b"\x1b[?1049h\x1b[3J\x1b[2J");
        assert!(!session.take_history_cleared());
        session.feed(b"\x1b[?1049l");
        assert!(history_text(&mut session).contains("alt-0"));
    }

    #[test]
    fn ed2_echoed_before_output_start_does_not_count_as_clear() {
        let mut session = Session::new(80, 10).unwrap();
        feed_lines(&mut session, "echoed-", 30);
        session.feed(b"\x1b]133;A\x07$ clear \x1b[2J\r\n\x1b]133;C;cmdline_url=clear\x07");
        assert!(history_text(&mut session).contains("echoed-0"));
        assert!(!session.take_history_cleared());
    }

    #[test]
    fn explicit_ed3_purges_even_without_a_command_mark() {
        let mut session = Session::new(80, 10).unwrap();
        feed_lines(&mut session, "erase-me-", 30);
        assert!(session.history_rows() > 0);
        session.feed(b"\x1b[3J");
        assert_eq!(session.history_rows(), 0);
        assert!(session.take_history_cleared());
    }

    #[test]
    fn full_reset_purges_block_metadata_without_reusing_ids() {
        let mut session = Session::new(80, 10).unwrap();
        session.feed(
            b"\x1b]133;A\x07$ echo hi\r\n\x1b]133;C;cmdline_url=echo%20hi\x07hi\r\n\x1b]133;D;0\x07",
        );
        let old_max_id = session.blocks().iter().map(|block| block.id).max().unwrap();
        session.feed(b"\x1bc");
        assert!(session.take_history_cleared());
        assert!(session.blocks().is_empty());
        session.feed(b"\x1b]133;A\x07$ next\r\n");
        let next_id = session.blocks().iter().map(|block| block.id).max().unwrap();
        assert!(next_id > old_max_id);
    }

    #[test]
    fn actual_user_bin_clear_erases_history() {
        let Ok(output) = std::process::Command::new("/usr/bin/clear")
            .env("TERM", "xterm-256color")
            .output()
        else {
            return;
        };
        if !output.status.success() || output.stdout.is_empty() {
            return;
        }

        let mut session = Session::new(80, 10).unwrap();
        feed_lines(&mut session, "system-clear-", 30);
        assert!(session.history_rows() > 0);
        session.feed(b"\x1b]133;A\x07$ clear\r\n\x1b]133;C;cmdline_url=clear\x07");
        session.feed(&output.stdout);
        assert_eq!(
            session.history_rows(),
            0,
            "actual /usr/bin/clear output {:?} did not erase history",
            output.stdout
        );
        let (screen, _) = session.history_snapshot();
        let text = screen
            .lines
            .iter()
            .map(|line| line.text.trim_end())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!text.contains("system-clear-0"));
        assert!(session.take_history_cleared());
    }

    #[test]
    fn unstarted_command_has_no_elapsed() {
        let mut session = Session::new(80, 24).unwrap();
        session.feed(b"\x1b]133;A\x07$ prompt");
        assert!(session.iter_blocks().next_back().unwrap().elapsed.is_none());
    }

    #[test]
    fn underline_styles_and_colors_come_from_sgr() {
        let mut session = Session::new(40, 4).unwrap();
        session.feed(b"\x1b[4:3;58:2::255:0:0mcurly\x1b[0m \x1b[4:2mdouble\x1b[0m");
        let screen = session.snapshot();
        let line = &screen.lines[0];
        let curly = crate::ui::terminal::style_at(line, 0);
        assert_eq!(curly.underline, UnderlineStyle::Curly);
        assert_eq!(curly.underline_color, Some([255, 0, 0]));
        let double = crate::ui::terminal::style_at(line, 6);
        assert_eq!(double.underline, UnderlineStyle::Double);
        assert_eq!(double.underline_color, None);
    }

    #[test]
    fn synchronized_output_holds_the_last_frame_until_released_or_timed_out() {
        let mut session = Session::new(40, 4).unwrap();
        session.feed(b"before");
        let before = session.snapshot();
        assert!(before.lines[0].text.starts_with("before"));

        session.feed(b"\x1b[?2026h");
        session.feed(b"\r\nafter");
        session.flush_events_for_test();
        let held = session.snapshot();
        assert!(
            held.lines[0].text.starts_with("before"),
            "the frame stayed held: {:?}",
            held.lines[0].text
        );
        assert!(session.render_hold_deadline().is_some());

        session.feed(b"\x1b[?2026l");
        session.flush_events_for_test();
        assert!(session.render_hold_deadline().is_none());
        let released = session.snapshot();
        assert!(released.lines[1].text.starts_with("after"));

        // A hold that never ends is released by the timeout.
        session.feed(b"\x1b[?2026h");
        session.flush_events_for_test();
        assert!(session.render_hold_deadline().is_some());
        session.hold_deadline = Some(Instant::now() - Duration::from_millis(1));
        session.expire_render_hold();
        assert!(session.render_hold_deadline().is_none());
    }

    #[test]
    fn osc_9_4_progress_reaches_the_session() {
        let mut session = Session::new(40, 4).unwrap();
        session.feed(b"\x1b]9;4;1;42\x07");
        session.flush_events_for_test();
        assert_eq!(session.osc_progress(), Some((ProgressState::Set, Some(42))));
        session.feed(b"\x1b]9;4;3\x07");
        session.flush_events_for_test();
        assert_eq!(
            session.osc_progress(),
            Some((ProgressState::Indeterminate, None))
        );
        session.feed(b"\x1b]9;4;0\x07");
        session.flush_events_for_test();
        assert_eq!(session.osc_progress(), None);
    }

    #[test]
    fn kitty_graphics_placements_become_screen_images() {
        use base64::Engine;
        let mut session = Session::new(40, 4).unwrap();
        let pixels = [255u8, 0, 0, 0, 255, 0];
        let payload = base64::engine::general_purpose::STANDARD.encode(pixels);
        let escape = format!("\x1b_Ga=T,f=24,s=2,v=1,i=7;{payload}\x1b\\");
        session.feed(escape.as_bytes());
        let screen = session.snapshot();
        assert_eq!(screen.images.len(), 1, "one placement expected");
        let image = &screen.images[0];
        assert!(image.above_text);
        assert!((image.w - 0.25).abs() < 1e-4, "w {}", image.w);
        assert!((image.h - 1.0 / 17.0).abs() < 1e-4, "h {}", image.h);
        // Re-snapshotting reuses the cached pixels and keeps the placement.
        let again = session.snapshot();
        assert_eq!(again.images.len(), 1);
    }
    #[test]
    fn kitty_unicode_placeholder_cells_render_blank() {
        use base64::Engine;
        let mut session = Session::new(10, 2).unwrap();
        let payload = base64::engine::general_purpose::STANDARD.encode([255u8, 0, 0]);
        let escape = format!("\x1b_Ga=T,U=1,f=24,s=1,v=1,i=5,c=2,r=1;{payload}\x1b\\");
        session.feed(escape.as_bytes());
        session.feed("\x1b[38;5;5m\u{10EEEE}\u{0305}\u{0305}\u{10EEEE}\x1b[39m".as_bytes());
        let screen = session.snapshot();
        assert!(
            screen
                .lines
                .iter()
                .all(|line| !line.text.contains('\u{10EEEE}')),
            "placeholder cells must not render as glyphs"
        );
        assert!(screen.lines[0].text.starts_with("  "));
    }
    #[test]
    fn byte_limit_prunes_history_and_expires_old_blocks() {
        let mut session = Session::new(210, 50).unwrap();
        assert!(session.apply_scrollback(None, None), "unlimited applies");
        let first = feed_numbered_block(&mut session, "keeper", 4);
        assert_eq!(
            session.block_text(first).as_deref(),
            Some(numbered_output("keeper", 4).as_str())
        );

        let mut bytes = Vec::new();
        for n in 0..5000 {
            bytes.extend_from_slice(format!("filler-{n}\r\n").as_bytes());
        }
        session.feed(&bytes);
        let before = session.history_rows();
        assert!(before > 4900, "unlimited retains the filler: {before}");

        assert!(
            session.apply_scrollback(Some(1024 * 1024), None),
            "lowering the byte limit reports a change"
        );
        assert_eq!(
            session.scrollback_limits(),
            (Some(1024 * 1024), None),
            "the byte limit is applied with no line limit"
        );
        assert!(
            !session.apply_scrollback(Some(1024 * 1024), None),
            "reapplying unchanged limits reports no change"
        );
        let after = session.history_rows();
        assert!(after < before, "history shrinks: {before} -> {after}");
        assert!(session.block(first).is_none(), "the old block expires");
        assert!(session.block_text(first).is_none());

        let total = session.term.total_rows().unwrap();
        let text = session.text_between(0, total).expect("rows readable");
        assert!(
            text.contains("filler-4999\n"),
            "the newest output survives the prune"
        );
    }

    #[test]
    fn compression_schedules_after_idle_preserves_text_and_stops() {
        let mut session = Session::new(80, 24).unwrap();
        let start = Instant::now();
        let mut budget = true;
        assert_eq!(
            session.poll_compression(true, start, &mut budget),
            None,
            "without history there is nothing to compress"
        );
        assert!(budget);

        let mut bytes = Vec::new();
        for n in 0..2000 {
            bytes.extend_from_slice(format!("compress-me-{n}\r\n").as_bytes());
        }
        session.feed(&bytes);
        assert!(session.history_rows() > 0);

        assert_eq!(
            session.poll_compression(false, start, &mut budget),
            None,
            "disabled compression never schedules"
        );

        let wait = session
            .poll_compression(true, start, &mut budget)
            .expect("activity schedules the idle delay");
        assert_eq!(wait, Duration::from_secs(1));
        assert!(budget, "no slice runs before the idle delay");

        let mid = session
            .poll_compression(true, start + Duration::from_millis(400), &mut budget)
            .unwrap();
        assert_eq!(mid, Duration::from_millis(600));
        assert!(budget);

        let at_due = start + Duration::from_secs(1);
        let mut step_budget = true;
        let first = session.poll_compression(true, at_due, &mut step_budget);
        assert!(
            !step_budget,
            "a due compression slice consumes the shared budget"
        );
        if first == Some(Duration::from_millis(16)) {
            let mut other_pane_budget = false;
            assert_eq!(
                session.poll_compression(true, at_due, &mut other_pane_budget),
                Some(Duration::from_millis(16)),
                "without budget the slice defers one frame"
            );
        }

        let mut now = at_due;
        let mut steps = 0;
        loop {
            let mut step_budget = true;
            match session.poll_compression(true, now, &mut step_budget) {
                None => break,
                Some(wait) => now += wait.max(Duration::from_millis(1)),
            }
            steps += 1;
            assert!(steps < 100_000, "incremental compression eventually stops");
        }

        let total = session.term.total_rows().unwrap();
        let text = session.text_between(0, total).expect("rows readable");
        assert!(
            text.contains("compress-me-0\n"),
            "oldest rows survive compression"
        );
        assert!(
            text.contains("compress-me-1999\n"),
            "newest rows survive compression"
        );

        session.feed(b"fresh output after compression\r\n");
        assert!(
            session.poll_compression(true, now, &mut budget).is_some(),
            "new activity re-arms the idle compression delay"
        );
    }

    #[test]
    fn compression_does_not_start_early_and_clears_when_disabled() {
        let mut session = Session::new(80, 24).unwrap();
        session.feed("row\r\n".repeat(40).as_bytes());
        let start = Instant::now();
        let mut budget = true;
        assert_eq!(
            session.poll_compression(true, start, &mut budget),
            Some(Duration::from_secs(1))
        );
        // Activity during the idle second re-arms the delay from that activity.
        session.feed(b"late activity\r\n");
        assert_eq!(
            session.poll_compression(true, start + Duration::from_millis(500), &mut budget),
            Some(Duration::from_secs(1)),
            "new activity restarts the one-second idle delay"
        );
        assert!(budget, "no compression slice runs at the original deadline");
        assert_eq!(
            session.poll_compression(true, start + Duration::from_secs(1), &mut budget),
            Some(Duration::from_millis(500)),
            "the original deadline no longer compresses"
        );
        assert!(budget);
        // Disabling clears the pending schedule entirely.
        assert_eq!(
            session.poll_compression(false, start + Duration::from_secs(2), &mut budget),
            None
        );
        assert!(budget);
        // Re-enabling starts the idle delay over rather than compressing immediately.
        assert_eq!(
            session.poll_compression(true, start + Duration::from_secs(2), &mut budget),
            Some(Duration::from_secs(1))
        );
    }

    #[test]
    fn mode_2031_color_scheme_reports() {
        let mut s = Session::new(80, 24).unwrap();
        let apply = |s: &mut Session, dark: bool, seed: u8| {
            s.apply_theme(
                dark,
                [seed; 3],
                [seed, seed, seed + 1],
                [seed; 3],
                [[seed; 3]; 16],
            );
        };

        // Light applied before the subscription: no report, ordinary output only.
        apply(&mut s, false, 10);
        s.flush_events_for_test();
        assert!(
            !s.written
                .iter()
                .any(|chunk| chunk.contains(&0x9b) || chunk.starts_with(b"\x1b[?997")),
            "no report before subscribing: {:?}",
            s.written
        );
        s.written.clear();

        // An unsubscribed terminal never gets unsolicited reports.
        apply(&mut s, true, 10);
        assert!(
            s.written.is_empty(),
            "unsubscribed change reported: {:?}",
            s.written
        );

        // Subscribe, then Light -> Dark reports exactly once.
        s.feed(b"\x1b[?2031h");
        s.flush_events_for_test();
        s.written.clear();
        apply(&mut s, true, 11);
        let reports: Vec<_> = s
            .written
            .iter()
            .filter(|chunk| chunk.as_slice() == b"\x1b[?997;1n")
            .collect();
        assert_eq!(
            reports.len(),
            1,
            "dark report missing or repeated: {:?}",
            s.written
        );
        s.written.clear();

        // An identical reapply says nothing.
        apply(&mut s, true, 11);
        assert!(
            s.written.is_empty(),
            "identical theme re-reported: {:?}",
            s.written
        );

        // A palette change inside the dark bucket (Midnight) still reports once.
        apply(&mut s, true, 99);
        let reports: Vec<_> = s
            .written
            .iter()
            .filter(|chunk| chunk.as_slice() == b"\x1b[?997;1n")
            .collect();
        assert_eq!(
            reports.len(),
            1,
            "midnight palette change not reported: {:?}",
            s.written
        );
        s.written.clear();

        // Back to light.
        apply(&mut s, false, 10);
        let reports: Vec<_> = s
            .written
            .iter()
            .filter(|chunk| chunk.as_slice() == b"\x1b[?997;2n")
            .collect();
        assert_eq!(reports.len(), 1, "light report missing: {:?}", s.written);
        s.written.clear();

        // Unsubscribing stops the reports.
        s.feed(b"\x1b[?2031l");
        s.flush_events_for_test();
        s.written.clear();
        apply(&mut s, true, 12);
        assert!(
            s.written.is_empty(),
            "report after unsubscribe: {:?}",
            s.written
        );

        // The explicit query keeps answering regardless.
        s.feed(b"\x1b[?996n");
        s.flush_events_for_test();
        assert!(
            s.written
                .iter()
                .any(|chunk| chunk.as_slice() == b"\x1b[?997;1n"),
            "explicit query unanswered: {:?}",
            s.written
        );
    }
}
