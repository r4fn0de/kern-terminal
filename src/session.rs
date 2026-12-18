//! The shell on a pty and the VT terminal that interprets what it prints.
//!
//! The pty reader thread is the only code off the UI thread: it reads the master and hands
//! chunks to [`Session::drain`] through a channel, waking the app with the [`Waker`]. The
//! [`Terminal`] itself is not `Send` and stays on the UI thread.

use std::io::{Read, Write};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use ghostty_vt::Terminal;
use ghostty_vt::mouse;
use ghostty_vt::render::{CellIterator, CursorVisualStyle, Overscan, RenderState, RowIterator};
use ghostty_vt::screen::CellWide;
use ghostty_vt::terminal::{Event, Options as TermOptions, ScrollViewport};
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use rune::Waker;

use crate::config::CursorShape;
use crate::program_status::{
    OscAction, OscScanner, ProgramStatusStore, ProgramSummary, percent_decode,
};
use crate::screen::{Caret, Line, RowStyle, Run, Screen};

/// Rows of scrollback kept by the terminal, in bytes of line storage.
const SCROLLBACK_BYTES: usize = 8 * 1024 * 1024;
/// How many scrollback rows a single search may read, to keep Enter responsive.
const SCAN_ROWS: usize = 4000;
/// How many finished command blocks a session keeps.
const MAX_BLOCKS: usize = 128;

/// One shell command, delimited by OSC 133 marks: where its output starts and ends and
/// what it exited with. Rows are absolute history rows, so they survive scrolling.
#[derive(Clone, Debug, PartialEq)]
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
    child: Option<Box<dyn Child + Send + Sync>>,
    rx: Option<Receiver<Vec<u8>>>,
    pending_shell: Option<PendingShell>,
    integration_dir: Option<tempfile::TempDir>,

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
    last_fg_pgid: i32,
    fg_command: Option<String>,
    /// The shell's working directory, from OSC 7.
    cwd: Option<String>,
    /// Custom private-range OSC payloads (7502+) waiting for plugin dispatch.
    custom_osc: std::collections::VecDeque<(u32, String)>,
    /// Set by OSC 133;A until the app takes it.
    prompt_started: bool,
    /// The token OSC 7577 reports must prove they know.
    resume_token: crate::resume::ResumeToken,
    /// The last accepted resume report, if any.
    resume: Option<crate::resume::ResumeRecord>,
    /// Finished command blocks, oldest first.
    blocks: std::collections::VecDeque<CommandBlock>,
    /// The command block being filled by the current prompt.
    current_block: Option<CommandBlock>,
    block_seq: usize,
    command_started_at: Option<Instant>,
    completed_long_command: Option<(Duration, i32)>,
    /// When plugins subscribe to `output`, pty bytes accumulate here per drain cycle.
    pub capture_plugin_output: bool,
    plugin_output: Vec<u8>,
    #[cfg(test)]
    pub written: Vec<Vec<u8>>,
}

impl Session {
    pub fn new(cols: u16, rows: u16) -> Result<Self, Box<dyn std::error::Error>> {
        let term = Terminal::new(TermOptions {
            cols,
            rows,
            max_scrollback: SCROLLBACK_BYTES,
        })?;
        Ok(Session {
            term,
            render: RenderState::new()?,
            row_iter: RowIterator::new()?,
            mouse: mouse::Encoder::new()?,
            cells: CellIterator::new()?,
            master: None,
            writer: None,
            child: None,
            rx: None,
            pending_shell: None,
            integration_dir: None,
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
            last_fg_pgid: 0,
            fg_command: None,
            cwd: None,
            custom_osc: std::collections::VecDeque::new(),
            prompt_started: false,
            resume_token: crate::resume::ResumeToken::generate(),
            resume: None,
            blocks: std::collections::VecDeque::new(),
            current_block: None,
            block_seq: 0,
            command_started_at: None,
            completed_long_command: None,
            capture_plugin_output: false,
            plugin_output: Vec::new(),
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
        let mut cmd = CommandBuilder::new(shell);
        cmd.arg("-l");
        self.integration_dir = if integration {
            crate::shell_integration::configure(&mut cmd, shell)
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
        cmd.env("OSC7577_TOKEN", self.resume_token.as_str());
        if let Some(pane) = pane {
            cmd.env("KERN_PANE", pane.to_string());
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
        let (tx, rx): (Sender<Vec<u8>>, Receiver<Vec<u8>>) = channel();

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
        });

        self.master = Some(pair.master);
        self.writer = Some(writer);
        self.child = Some(child);
        self.rx = Some(rx);
        Ok(())
    }

    /// Takes every chunk the reader thread has produced and feeds it to the terminal,
    /// answering the terminal's own events. Returns whether anything arrived.
    pub fn drain(&mut self) -> bool {
        let mut chunks = Vec::new();
        {
            let Some(rx) = &self.rx else { return false };
            while let Ok(chunk) = rx.try_recv() {
                chunks.push(chunk);
            }
        }
        let got = !chunks.is_empty();
        for chunk in chunks {
            if self.capture_plugin_output {
                const MAX_PLUGIN_OUTPUT: usize = 64 * 1024;
                if self.plugin_output.len() < MAX_PLUGIN_OUTPUT {
                    let room = MAX_PLUGIN_OUTPUT - self.plugin_output.len();
                    self.plugin_output
                        .extend_from_slice(&chunk[..chunk.len().min(room)]);
                }
            }
            self.ingest(&chunk);
        }
        if got {
            self.handle_events();
        }
        got
    }

    /// Feeds terminal bytes and applies scanner actions at their exact positions, so row
    /// marks and same-chunk OSC 7 reports describe the terminal state they arrived with.
    fn ingest(&mut self, bytes: &[u8]) {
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
        let before = self.program_status.summary().map(|summary| summary.state);
        match action {
            OscAction::Query7501 => self.write(ProgramStatusStore::FEATURE_REPLY),
            OscAction::Report7501(body) => self.program_status.apply(&body),
            OscAction::PromptStart => {
                self.program_status.on_prompt_start();
                self.prompt_started = true;
                self.start_block();
            }
            OscAction::OutputStart(command) => {
                let row = self.absolute_row();
                if let Some(block) = &mut self.current_block {
                    block.start = row;
                    if !block.started {
                        self.command_started_at = Some(Instant::now());
                    }
                    block.started = true;
                    if let Some(command) = command {
                        block.command = Some(command);
                    }
                }
            }
            OscAction::CommandDone(exit) => self.finish_block(exit),
            OscAction::FullReset => self.program_status.on_full_reset(),
            OscAction::CustomOsc { code, body } => {
                if code == 7577 {
                    crate::resume::handle_report(
                        &body,
                        self.resume_token.as_str(),
                        crate::resume::now(),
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
                crate::program_status::ProgramState::Blocked
                    | crate::program_status::ProgramState::Done
                    | crate::program_status::ProgramState::Error
            )
        {
            self.pending_status_notify = Some(summary);
        }
    }

    fn handle_events(&mut self) {
        let events: Vec<Event> = self.term.events().collect();
        for event in events {
            match event {
                Event::PtyWrite(bytes) => self.write(&bytes),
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
                Event::ProgressReport { .. } | Event::RenderHold(_) => {}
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
        self.term.set_color_scheme(Some(if dark {
            ghostty_vt::terminal::ColorScheme::Dark
        } else {
            ghostty_vt::terminal::ColorScheme::Light
        }));
    }

    /// Applies the app's cursor preference as the terminal's reset cursor style.
    pub fn apply_cursor_prefs(&mut self, style: CursorShape, blink: bool) {
        let style = match style {
            CursorShape::Block => ghostty_vt::terminal::CursorStyle::Block,
            CursorShape::Bar => ghostty_vt::terminal::CursorStyle::Bar,
            CursorShape::Underline => ghostty_vt::terminal::CursorStyle::Underline,
        };
        let _ = self.term.set_default_cursor_style(Some(style));
        let _ = self.term.set_default_cursor_blink(Some(blink));
    }

    /// Writes bytes as if the shell had printed them, without a shell.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.ingest(bytes);
    }

    #[cfg(test)]
    pub(crate) fn flush_events_for_test(&mut self) {
        self.handle_events();
    }

    /// Fills the screen with a sample session, for headless scenes and snapshots.
    pub fn feed_demo(&mut self) {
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
        if let Some(writer) = &mut self.writer {
            let _ = writer.write_all(bytes);
            let _ = writer.flush();
        }
    }

    pub fn resize(&mut self, cols: u16, rows: u16, cell_w: u32, cell_h: u32) {
        if cols == 0 || rows == 0 {
            return;
        }
        self.cell_w = cell_w.max(1);
        self.cell_h = cell_h.max(1);
        if cols == self.cols && rows == self.rows {
            return;
        }
        self.cols = cols;
        self.rows = rows;
        let _ = self.term.resize(cols, rows, cell_w, cell_h);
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

    /// Reads the scrollback and the viewport in one pass, for searching history. `top` is the
    /// history row of the first line, so line `i` sits at history row `top + i`.
    /// shortcut: scans the newest `SCAN_ROWS` rows, raise it when older history matters.
    pub fn history_snapshot(&mut self) -> (Screen, usize) {
        let history = self.history_rows();
        if history == 0 {
            return (self.snapshot(), 0);
        }
        let back = self.scrolled_back();
        // Scan from the bottom so the newest history is always included.
        self.scroll_to(usize::MAX);
        let above = history.min(SCAN_ROWS).min(u16::MAX as usize) as u16;
        let _ = self.render.set_overscan(Overscan { above, below: 0 });
        let screen = self.snapshot();
        let _ = self.render.set_overscan(Overscan::default());
        self.scroll_to(history.saturating_sub(back));
        (screen, history - above as usize)
    }

    /// Whether a command is running in the foreground of this shell (not just the prompt):
    /// the pty's foreground process group is not the shell's own.
    pub fn foreground_job(&mut self) -> bool {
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

    /// Refreshes the command name of the pty's foreground process group.
    pub fn refresh_foreground_command(&mut self) -> bool {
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

    #[cfg(test)]
    pub(crate) fn set_foreground_command_for_test(&mut self, command: Option<&str>) {
        self.fg_command = command.map(str::to_string);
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
    pub fn resume(&self) -> Option<&crate::resume::ResumeRecord> {
        self.resume.as_ref()
    }

    /// Puts a saved resume record back, for a pane restored from disk.
    pub fn set_resume(&mut self, record: Option<crate::resume::ResumeRecord>) {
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

    /// The viewport's top row in absolute history rows.
    pub fn viewport_top(&self) -> usize {
        self.history_rows().saturating_sub(self.scrolled_back())
    }

    fn absolute_row(&self) -> usize {
        self.history_rows() + self.term.cursor_y().unwrap_or(0) as usize
    }

    fn start_block(&mut self) {
        if self.current_block.as_ref().is_some_and(|b| b.started) {
            self.finish_block(None);
        }
        self.command_started_at = None;
        self.block_seq += 1;
        let row = self.absolute_row();
        self.current_block = Some(CommandBlock {
            id: self.block_seq,
            cwd: self.cwd.clone(),
            prompt: row,
            start: row,
            started: false,
            end: None,
            exit_code: None,
            command: None,
            elapsed: None,
        });
    }

    fn finish_block(&mut self, exit: Option<i32>) {
        if let Some(mut block) = self.current_block.take() {
            block.end = Some(self.absolute_row());
            block.exit_code = exit;
            if block.started {
                block.elapsed = self
                    .command_started_at
                    .take()
                    .map(|started| started.elapsed());
            }
            if let (Some(duration), Some(code)) = (block.elapsed, exit)
                && duration >= Duration::from_secs(10)
            {
                self.completed_long_command = Some((duration, code));
            }
            self.blocks.push_back(block);
            while self.blocks.len() > MAX_BLOCKS {
                self.blocks.pop_front();
            }
        }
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
            .is_some_and(|block| block.started)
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
        self.blocks.iter().chain(self.current_block.iter())
    }

    pub fn block(&self, id: usize) -> Option<CommandBlock> {
        self.iter_blocks().find(|block| block.id == id).cloned()
    }

    /// The text a block's output range covers, read from the scrollback.
    pub fn block_text(&mut self, id: usize) -> Option<String> {
        let block = self.block(id)?;
        let end = block.end.unwrap_or_else(|| self.absolute_row());
        Some(self.text_between(block.start, end))
    }

    fn text_between(&mut self, start: usize, end: usize) -> String {
        if start >= end {
            return String::new();
        }
        let back = self.scrolled_back();
        let rows = self.rows as usize;
        let mut out = String::new();
        let mut row = start;
        while row < end {
            self.scroll_to(row);
            let screen = self.snapshot();
            let skip = row.saturating_sub(self.viewport_top());
            let mut taken = 0;
            for line in screen.lines.iter().skip(skip).take((end - row).min(rows)) {
                out.push_str(line.text.trim_end());
                out.push('\n');
                taken += 1;
            }
            if taken == 0 {
                break;
            }
            row += taken;
        }
        self.scroll_to(self.history_rows().saturating_sub(back));
        out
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

    /// Clears finished statuses the user has now seen or interacted with.
    pub fn acknowledge_program_status(&mut self) {
        self.program_status.acknowledge_finished();
    }

    /// Takes a status transition waiting to become a desktop notification.
    pub fn take_status_notify(&mut self) -> Option<ProgramSummary> {
        self.pending_status_notify.take()
    }

    /// Pastes text the way the running program asked: bracketed when it enabled DEC 2004,
    /// otherwise with newlines as carriage returns.
    pub fn paste(&mut self, text: &str) {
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
            row_iter, cells, ..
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
            let mut cell_iter = match cells.update(row) {
                Ok(it) => it,
                Err(_) => break,
            };
            while let Some(cell) = cell_iter.next() {
                let wide = cell
                    .raw_cell()
                    .and_then(|c| c.wide())
                    .unwrap_or(CellWide::Narrow);
                if matches!(wide, CellWide::SpacerTail | CellWide::SpacerHead) {
                    // The second half of a wide glyph draws nothing; the glyph covers both cells.
                    continue;
                }
                let mut text = String::new();
                let _ = cell.graphemes_utf8(&mut text);
                if text.is_empty() {
                    text.push(' ');
                }
                let style = Self::style_of(cell);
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
        let _ = snap.clean();
        out
    }

    fn style_of(cell: &ghostty_vt::render::CellIteration<'_>) -> RowStyle {
        let style = cell.style().unwrap_or_default();
        let fg = cell.fg_color().ok().flatten().map(|c| [c.r, c.g, c.b]);
        let bg = cell.bg_color().ok().flatten().map(|c| [c.r, c.g, c.b]);
        RowStyle {
            fg,
            bg,
            bold: style.bold,
            italic: style.italic,
            faint: style.faint,
            underline: !matches!(style.underline, ghostty_vt::style::Underline::None),
            strike: style.strikethrough,
            inverse: style.inverse,
            invisible: style.invisible,
        }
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
        assert_eq!(top, history.saturating_sub(SCAN_ROWS));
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
            Some(crate::program_status::ProgramState::Done)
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
            Some(crate::program_status::ProgramState::Done),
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

    #[test]
    fn unstarted_command_has_no_elapsed() {
        let mut session = Session::new(80, 24).unwrap();
        session.feed(b"\x1b]133;A\x07$ prompt");
        assert!(session.iter_blocks().next_back().unwrap().elapsed.is_none());
    }
}
