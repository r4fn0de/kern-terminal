//! The mirror side of persistent sessions: how a local [`Session`] delegates its pty to a
//! session host and mirrors the authoritative terminal. The host side reuses the same
//! helpers to build snapshots. Nothing here talks to the UI; `State` wiring is separate.

use std::io;
use std::time::Instant;

use ghostty_vt::terminal::{Point, PointCoordinate};
use rune::Waker;

use super::{CommandBlock, Session, TrackedBlock, sync_tracked_block};
use crate::persistence::client::{self, Connection};
use crate::persistence::{AttachMeta, ClientCommand, GridSize, Launch, Limits, valid_id};
use crate::terminal::resume::ResumeRecord;

/// One command frame toward the host writer thread: header plus already-chunked payload.
pub(crate) struct ClientFrame {
    pub header: ClientCommand,
    pub payload: Vec<u8>,
}

/// One host event already reassembled by the reader thread.
pub(crate) enum ServerFrame {
    /// The connected session's id differs from the requested one: a saved id was missing
    /// and a fresh host started instead. Arrives before the snapshot.
    Started(String),
    Snapshot(Vec<u8>, Box<AttachMeta>),
    Output(Vec<u8>),
    Foreground {
        busy: bool,
        command: Option<String>,
    },
    Resume(Option<ResumeRecord>),
    Exited,
    Error(String),
    /// The stream broke or the host went away without a clean Exited.
    Disconnected,
}

/// The live link to a session host. Dropping it only detaches: the host and the shell keep
/// running. `cmd_tx` closing is the writer thread's cue to flush and shutdown the stream.
pub(crate) struct RemoteLink {
    pub id: String,
    pub connection: Connection,
    pub foreground_busy: Option<bool>,
    pub exited: bool,
    pub failed: Option<String>,
    /// Set once the authoritative snapshot has been applied; before that the mirror holds
    /// no valid terminal state.
    pub snapshot_seen: bool,
}

impl RemoteLink {
    pub(crate) fn send(&mut self, header: ClientCommand) {
        if self
            .connection
            .cmd_tx
            .try_send(ClientFrame {
                header,
                payload: Vec::new(),
            })
            .is_err()
        {
            // A full or closed command queue is never retried silently: the link is broken.
            self.failed = Some(String::from("session host command queue is not draining"));
        }
    }

    pub(crate) fn send_input(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(crate::persistence::IO_CHUNK) {
            if self
                .connection
                .cmd_tx
                .try_send(ClientFrame {
                    header: ClientCommand::Input(chunk.len() as u32),
                    payload: chunk.to_vec(),
                })
                .is_err()
            {
                self.failed = Some(String::from("session host input queue is not draining"));
                return;
            }
        }
    }
}

impl Session {
    /// Enables persistence for this terminal: the next `start_shell` attaches to the saved
    /// session when its id is valid and alive, and otherwise spawns a fresh host. The saved
    /// id survives the deferred-start dance untouched.
    pub(crate) fn enable_persistence(&mut self, saved_id: Option<&str>) {
        self.persist_enabled = true;
        self.persist_saved_id = saved_id.filter(|id| valid_id(id)).map(str::to_string);
    }

    /// The persistent session id this terminal mirrors or will start as, if any. A genuine
    /// shell exit drops the id entirely; a lost connection keeps it so the workspace does
    /// not lose the reference.
    pub(crate) fn persistent_id(&self) -> Option<&str> {
        if let Some(link) = &self.remote {
            return Some(link.id.as_str());
        }
        self.persist_saved_id.as_deref()
    }

    /// Takes the foreground dirty bit set by metadata frames: the poll loop repaints
    /// icons and busy state the very frame they change, not just on output.
    pub(crate) fn take_foreground_changed(&mut self) -> bool {
        std::mem::take(&mut self.foreground_changed)
    }

    /// The persistent backing is not fully live yet: either the deferred start/attach
    /// dance has not begun or the link is established but its snapshot is still pending.
    /// Failed and replaced connections are done, not pending.
    pub(crate) fn awaiting_snapshot(&self) -> bool {
        self.persist_enabled || self.persistent_connecting()
    }

    /// The host connection is established but its snapshot has not been applied yet.
    pub(crate) fn persistent_connecting(&self) -> bool {
        self.remote
            .as_ref()
            .is_some_and(|link| !link.snapshot_seen && link.failed.is_none())
            && self.remote_error.is_none()
    }

    /// The authoritative snapshot has been applied: the mirror shows real state.
    pub(crate) fn persistent_connected(&self) -> bool {
        self.remote.as_ref().is_some_and(|link| link.snapshot_seen)
    }

    /// Consumes the link failure once, so the caller can surface it in the pane.
    pub(crate) fn take_persistent_error(&mut self) -> Option<String> {
        self.remote_error.take()
    }

    /// An id is preserved but no live link exists: input must not go anywhere.
    pub(crate) fn persistent_disconnected(&self) -> bool {
        self.remote.is_none() && self.persist_saved_id.is_some() && !self.persist_enabled
    }

    /// Attaches to an existing host by id. No fallback: a missing or busy host is an error
    /// the caller surfaces in the pane, and nothing is spawned.
    pub(crate) fn attach_persistent(&mut self, id: &str, waker: Waker) -> io::Result<()> {
        if !valid_id(id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid session id",
            ));
        }
        if self.remote.is_some() || self.writer.is_some() || self.child.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "session already active",
            ));
        }
        // An explicit attach is the whole future of this pane: no deferred shell may ever
        // start underneath it, no fallback spawn may replace a missing host, and a previous
        // failure must not shadow the retry.
        self.pending_shell = None;
        self.persist_enabled = false;
        self.persist_saved_id = None;
        self.remote_error = None;
        let connection = client::connect_async(id.to_string(), None, waker);
        self.install_link(id.to_string(), connection);
        Ok(())
    }

    pub(crate) fn install_link(&mut self, id: String, connection: Connection) {
        let mut link = RemoteLink {
            id,
            connection,
            foreground_busy: None,
            exited: false,
            failed: None,
            snapshot_seen: false,
        };
        // Geometry goes first so anything typed before the host's first resize lands on a
        // correctly sized terminal.
        link.send(ClientCommand::Resize(GridSize {
            cols: self.cols,
            rows: self.rows,
            cell_w: self.cell_w,
            cell_h: self.cell_h,
        }));
        self.remote = Some(link);
    }

    /// Starts the shell or program through a session host when persistence is enabled.
    /// Returns `Ok(true)` when the call was delegated and nothing local should spawn.
    pub(crate) fn start_persistent_if_enabled(
        &mut self,
        waker: &Waker,
        argv: &[String],
        shell: bool,
        pane: Option<usize>,
        cwd: Option<&std::path::Path>,
        integration: bool,
    ) -> io::Result<bool> {
        if !self.persist_enabled {
            return Ok(false);
        }
        self.persist_enabled = false;
        // Everything — attach, fallback decision, spawn, handshake — happens on the
        // connection worker thread; this thread only records the intent. The saved id is
        // kept so a failed restore does not silently lose the reference.
        let saved = self.persist_saved_id.take();
        // Unlimited scrollback limits pass through verbatim; only a session that never
        // configured any limit gets the default byte cap.
        let (bytes, lines) = match self.last_limits {
            Some((bytes, lines)) => (bytes, lines),
            None => (Some(crate::terminal::DEFAULT_SCROLLBACK_BYTES), None),
        };
        let fresh = crate::persistence::new_id()?;
        let launch = Launch {
            id: fresh.clone(),
            argv: argv.to_vec(),
            shell,
            pane,
            cwd: cwd.map(std::path::Path::to_path_buf),
            integration,
            agents_as_chat: self.agents_as_chat,
            size: GridSize {
                cols: self.cols,
                rows: self.rows,
                cell_w: self.cell_w,
                cell_h: self.cell_h,
            },
            limits: Limits { bytes, lines },
            theme: self.last_theme.clone(),
            resume: self.resume().cloned(),
        };
        // A saved id means a workspace restore: reattach when the host outlived us, with a
        // fresh-shell fallback inside the worker only for missing or refused sockets.
        let id = saved.clone().unwrap_or(fresh);
        self.persist_saved_id = saved;
        let connection = client::connect_async(id.clone(), Some(launch), waker.clone());
        self.install_link(id, connection);
        Ok(true)
    }

    /// Explicitly closes the persistent session: kills the shell or program inside. This
    /// never happens on ordinary drop. The close signal reaches the writer thread even
    /// when the command queue is full. A pending saved id that never attached is simply
    /// dropped — attaching to a possibly foreign session just to kill it is never safe.
    pub(crate) fn terminate_persistent(&mut self) {
        if let Some(link) = self.remote.take() {
            link.connection.signal_close();
        }
        self.persist_saved_id = None;
    }

    /// Drops the host link without a Close frame: the writer flushes and shuts the stream
    /// down, so the host and its shell keep running detached for a later reattach.
    pub(crate) fn detach_persistent(&mut self) {
        self.remote.take();
        self.persist_saved_id = None;
    }

    /// The mirror side of [`Session::drain`]: host events drive the terminal. Output feeds
    /// the mirror exactly as local bytes would, one snapshot installs the authoritative
    /// state once, and metadata events refresh foreground and resume state.
    pub(crate) fn drain_remote(&mut self) -> bool {
        let mut frames = Vec::new();
        let broken;
        {
            let Some(link) = &mut self.remote else {
                self.drain_capped = false;
                return false;
            };
            while frames.len() < Self::DRAIN_CHUNK_CAP {
                match link.connection.events.try_recv() {
                    Ok(frame) => frames.push(frame),
                    Err(_) => break,
                }
            }
            // A full drain means more frames are waiting behind these: report the cap so
            // the owner arranges another pass instead of stalling the mirror.
            self.drain_capped = frames.len() >= Self::DRAIN_CHUNK_CAP;
            broken = link.failed.take();
        }
        if let Some(error) = broken {
            self.remote_error = Some(error);
            self.disconnect_broken_link();
            return true;
        }
        let mut got = false;
        let mut any = false;
        for frame in frames {
            any = true;
            match frame {
                ServerFrame::Started(id) => {
                    // The saved id was dead and a fresh host took over: rebind.
                    if let Some(link) = &mut self.remote {
                        link.id = id;
                    }
                }
                ServerFrame::Output(bytes) => {
                    got = true;
                    self.consume_output(&bytes);
                }
                ServerFrame::Snapshot(bytes, meta) => {
                    got = true;
                    match self.restore_snapshot(&bytes, &meta) {
                        Ok(()) => {
                            if let Some(link) = &mut self.remote {
                                link.snapshot_seen = true;
                            }
                        }
                        Err(err) => {
                            // A corrupt or undecodable stream must not be fed further input
                            // or output: drop the link, keep the id for the workspace, and
                            // discard anything buffered behind the bad frame.
                            self.remote_error =
                                Some(format!("could not restore the session: {err}"));
                            self.disconnect_broken_link();
                            break;
                        }
                    }
                }
                ServerFrame::Foreground { busy, command } => {
                    if let Some(link) = &mut self.remote {
                        self.foreground_changed |= link.foreground_busy != Some(busy);
                        link.foreground_busy = Some(busy);
                    }
                    self.foreground_changed |= self.fg_command != command;
                    self.fg_command = command;
                }
                ServerFrame::Resume(record) => {
                    // The host verified this record against its private token already; the
                    // mirror never re-verifies and never sees the token.
                    self.resume = record;
                }
                ServerFrame::Exited => {
                    if let Some(link) = &mut self.remote {
                        link.exited = true;
                    }
                    // Exited is the last frame a host ever sends: clear the link and the
                    // id right away instead of waiting for the socket to close.
                    self.disconnect_broken_link();
                }
                ServerFrame::Error(error) => {
                    // Terminal stream failure: never send input to the wrong session.
                    self.remote_error = Some(error);
                    self.disconnect_broken_link();
                }
                ServerFrame::Disconnected => {
                    if self.remote.as_ref().is_some_and(|link| !link.exited) {
                        self.remote_error =
                            Some(String::from("the connection to the session host was lost"));
                    }
                    self.disconnect_broken_link();
                }
            }
        }
        // Metadata events never count as fresh output: a reconnecting mirror must not
        // light up unread badges or plugin notifications for state it already had.
        if any {
            self.handle_events();
            self.sync_blocks_after_output();
        }
        got
    }

    /// Drops a dead or corrupt link while keeping the id referenced: a genuine exit drops
    /// the id entirely, anything else preserves it so the workspace does not lose track of
    /// the session.
    fn disconnect_broken_link(&mut self) {
        let Some(link) = self.remote.take() else {
            return;
        };
        // Events the dead stream left inside the mirror terminal are stale artifacts:
        // answering their queries now would duplicate replies the host already sent, and
        // there is no live peer left to answer anyway.
        for _ in self.term.events() {}
        self.drain_capped = false;
        if link.exited {
            self.persist_saved_id = None;
        } else {
            self.persist_saved_id = Some(link.id.clone());
        }
    }

    /// Host side, before the first byte is written: snapshot encoding of a terminal mid
    /// escape needs continuation tracking, and only hosts ever encode. Transient sessions
    /// stay free of the overhead.
    pub(crate) fn enable_snapshot_encoding(&mut self) {
        let _ = self.term.set_continuation_max_bytes(16 * 1024 * 1024);
    }

    /// Encodes the authoritative terminal plus the metadata the bytes cannot carry. Host
    /// side. Block pins cannot cross processes, so blocks travel as plain coordinates and
    /// are re-pinned against the restored grid on the other side.
    pub(crate) fn encode_snapshot(&mut self) -> io::Result<(ghostty_vt::alloc::Bytes, AttachMeta)> {
        self.sync_blocks();
        let encoded = ghostty_vt::snapshot::encode(&self.term)
            .map_err(|err| io::Error::other(format!("snapshot encode: {err:?}")))?;
        if encoded.len() > crate::persistence::MAX_SNAPSHOT as usize {
            return Err(io::Error::other(format!(
                "terminal snapshot too large ({} bytes)",
                encoded.len()
            )));
        }
        let alt = self.alt_screen();
        let finished: Vec<CommandBlock> = if alt {
            Vec::new()
        } else {
            self.blocks.iter().map(|block| block.data.clone()).collect()
        };
        let current = if alt {
            None
        } else {
            self.current_block.as_ref().map(|block| block.data.clone())
        };
        let current_elapsed = if self.current_block.as_ref().is_some_and(|b| b.data.started) {
            self.command_started_at.map(|started| started.elapsed())
        } else {
            None
        };
        let meta = AttachMeta {
            cwd: self.cwd.clone(),
            title: self.title.clone(),
            block_seq: self.block_seq,
            blocks: finished,
            current,
            current_elapsed,
            clear_command: self.clear_command,
            resume: self.resume.clone(),
            program_status: self.program_status.records_list(),
            osc_scanner: self.osc_scanner.clone(),
            foreground_busy: self.foreground_job(),
            foreground_command: self.fg_command.clone(),
        };
        Ok((encoded, meta))
    }

    /// Replaces the mirror terminal with the authoritative snapshot. Tracked refs into the
    /// old terminal are invalidated before it is dropped, blocks are re-pinned against the
    /// restored grid, and local theme, limits and cursor preferences are re-applied.
    fn restore_snapshot(&mut self, bytes: &[u8], meta: &AttachMeta) -> io::Result<()> {
        if bytes.len() > crate::persistence::MAX_SNAPSHOT as usize {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "snapshot exceeds the size cap",
            ));
        }
        // Invalidate every reference into the old terminal before replacing it.
        self.blocks.clear();
        self.current_block = None;
        self.command_started_at = None;
        self.last_screen = None;
        self.image_cache.clear();
        let terminal = ghostty_vt::snapshot::Decoder::new(std::io::Cursor::new(bytes))
            .and_then(|decoder| decoder.decode())
            .map_err(|err| io::Error::other(format!("snapshot decode: {err:?}")))?;
        self.term = terminal;

        self.cwd.clone_from(&meta.cwd);
        self.title.clone_from(&meta.title);
        self.block_seq = meta.block_seq;
        self.clear_command = meta.clear_command;
        self.resume = meta.resume.clone();
        self.program_status =
            crate::terminal::program_status::ProgramStatusStore::from_records_list(
                meta.program_status.clone(),
            );
        self.osc_scanner = meta.osc_scanner.clone();
        self.fg_command.clone_from(&meta.foreground_command);
        if let Some(link) = &mut self.remote {
            link.foreground_busy = Some(meta.foreground_busy);
        }

        // Re-pin blocks against the restored grid. Rows outside the grid or out of order
        // expire the block instead of fabricating incorrect refs. On the alternate screen
        // no blocks are restored at all.
        let alt = self.alt_screen();
        for data in &meta.blocks {
            if alt {
                break;
            }
            if let Some(block) = self.repin_block(data.clone()) {
                self.blocks.push_back(block);
            }
        }
        if !alt
            && let Some(data) = &meta.current
            && let Some(block) = self.repin_block(data.clone())
        {
            if data.started
                && let Some(elapsed) = meta.current_elapsed
            {
                // A future elapsed can only mean a clock jump: keep the command
                // running but restart its clock rather than panicking.
                self.command_started_at = Some(
                    Instant::now()
                        .checked_sub(elapsed)
                        .unwrap_or_else(Instant::now),
                );
            }
            self.current_block = Some(block);
        }

        // The decoded terminal carries the host's geometry and colors; re-apply everything
        // local before the next frame.
        let (cols, rows, cell_w, cell_h) = (self.cols, self.rows, self.cell_w, self.cell_h);
        let _ = self.term.resize(cols, rows, cell_w, cell_h);
        if let Some(theme) = self.last_theme.clone() {
            self.apply_theme(theme.dark, theme.fg, theme.bg, theme.cursor, theme.ansi);
        }
        if let Some((bytes_limit, lines_limit)) = self.last_limits {
            self.apply_scrollback(bytes_limit, lines_limit);
        }
        if let Some((style, blink)) = self.last_cursor_prefs {
            self.apply_cursor_prefs(style, blink);
        }
        self.sync_blocks();
        self.history_revision = self.history_revision.wrapping_add(1);
        Ok(())
    }

    /// Rebuilds one tracked block from serialized coordinates, validating ordering and
    /// resolving rows on the restored grid before accepting it.
    fn repin_block(&mut self, data: CommandBlock) -> Option<TrackedBlock> {
        let pin = |row: usize| {
            self.term
                .track_grid_ref(Point::Screen(PointCoordinate {
                    x: 0,
                    y: u32::try_from(row).ok()?,
                }))
                .ok()
        };
        if data.prompt > data.start || data.end.is_some_and(|end| data.start > end) {
            return None;
        }
        let prompt = pin(data.prompt)?;
        let start = data.started.then(|| pin(data.start)).flatten();
        let end = data.end.and_then(pin);
        let mut block = TrackedBlock {
            data,
            prompt,
            start,
            end,
        };
        // The pins must resolve to rows matching the serialized data before the block is
        // trusted; otherwise the snapshot shifted and the block is dropped.
        if !sync_tracked_block(&mut block) {
            return None;
        }
        Some(block)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::client;
    use crate::persistence::testkit::{HostCleanup, spawn_test_host, test_dir};

    fn lines(session: &mut Session) -> String {
        session
            .snapshot()
            .lines
            .iter()
            .map(|line| line.text.clone())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn snapshot_roundtrip_preserves_grid_metadata_and_continuation() {
        let mut host = Session::new(80, 24).expect("host session");
        host.enable_snapshot_encoding();
        // A couple of plain lines, a block in progress, and a title.
        host.feed(b"alpha-line\r\nbeta-line\r\n");
        host.feed(b"\x1b]133;A\x1b\\");
        host.flush_events_for_test();
        host.feed(b"\x1b]0;roundtrip-title\x07");
        host.flush_events_for_test();
        // The VT parser sits mid-sequence when the snapshot is taken.
        host.feed(b"partial\x1b[3");
        host.sync_blocks();
        assert!(
            host.block_seq > 0,
            "a prompt block exists before the snapshot"
        );

        let (bytes, meta) = host.encode_snapshot().expect("encode");
        assert!(!bytes.is_empty());
        assert!(meta.block_seq > 0);
        assert!(meta.current.is_some(), "the running block serializes");

        let mut mirror = Session::new(80, 24).expect("mirror session");
        mirror.restore_snapshot(&bytes, &meta).expect("restore");
        let text = lines(&mut mirror);
        assert!(text.contains("alpha-line"), "grid text survives: {text:?}");
        assert!(text.contains("beta-line"));
        assert!(text.contains("partial"));
        assert_eq!(mirror.title, "roundtrip-title");
        assert_eq!(mirror.block_seq, meta.block_seq);
        assert!(
            mirror.current_block.is_some(),
            "the running block is re-pinned"
        );

        // The escape interrupted mid-sequence continues exactly where it stopped: feeding
        // the rest of the CSI renders instead of printing garbage.
        mirror.feed(b"1mcontinued\x1b[0m\r\n");
        let text = lines(&mut mirror);
        assert!(
            text.contains("continued"),
            "continued input parses after the snapshot boundary: {text:?}"
        );
        assert!(
            !text.contains("[31mcontinued"),
            "no raw sequence bytes leak into the grid: {text:?}"
        );

        // No side effects replay: no clipboard, notification, or query answer is re-fired.
        assert!(mirror.take_clipboard().is_none());
        assert!(mirror.take_notify().is_none());
        assert!(
            mirror.written.is_empty(),
            "no query replies fire on restore"
        );
    }

    #[test]
    fn snapshot_on_alternate_screen_omits_blocks() {
        let mut host = Session::new(80, 24).expect("host session");
        host.feed(b"primary-line\r\n");
        host.feed(b"\x1b]133;A\x1b\\");
        host.flush_events_for_test();
        host.feed(b"\x1b[?1049h"); // alternate screen
        host.feed(b"alt-screen-text");
        host.sync_blocks();

        let (bytes, meta) = host.encode_snapshot().expect("encode");
        assert!(meta.blocks.is_empty(), "no block refs on the alt screen");
        assert!(meta.current.is_none());

        let mut mirror = Session::new(80, 24).expect("mirror");
        mirror.restore_snapshot(&bytes, &meta).expect("restore");
        assert!(mirror.alt_screen(), "the alternate screen itself restores");
        let text = lines(&mut mirror);
        assert!(
            text.contains("alt-screen-text"),
            "alt grid content survives"
        );
    }

    #[test]
    fn mirror_restores_offline_output_and_tracks_geometry() {
        let xdg = tempfile::TempDir::new().expect("temp xdg");
        let (id, mut initial, child) =
            spawn_test_host(xdg.path(), &[String::from("/bin/sh")], true).expect("spawn host");
        let _cleanup = HostCleanup::new(child);
        let dir = test_dir(xdg.path()).expect("dir");

        // On the initial attachment: markers bracketing an offline window. The shell's pid
        // is known out-of-band, so assertions can use the real values.
        let _reply: crate::persistence::Reply =
            crate::persistence::read_json(&mut initial).expect("ready");
        let pid = crate::persistence::client::query_info_in(&dir, &id)
            .expect("info")
            .pid;
        assert!(pid > 0);
        crate::persistence::testkit::send_input(
            &mut initial,
            b"printf 'PRE_%s\\n' $$; sleep 0.3; printf 'OFFLINE_%s\\n' $$\n".as_slice(),
        )
        .expect("input");
        let mut text = String::new();
        assert!(
            crate::persistence::testkit::read_until(
                &mut initial,
                &mut text,
                &format!("PRE_{pid}"),
                4000
            ),
            "PRE marker before detach: {text:?}"
        );

        // Detach and wait out the offline window: the output is produced with no client.
        drop(initial);
        assert!(
            crate::persistence::testkit::wait_for(
                || client::query_info_in(&dir, &id).is_ok_and(|info| !info.attached),
                3000
            ),
            "host detached after EOF"
        );
        std::thread::sleep(std::time::Duration::from_millis(450));

        // Attach a mirror with a different grid size; the snapshot must already contain
        // the offline output before any further input.
        let waker: rune::Waker = std::sync::Arc::new(|| {});
        let connection = client::attach_in(&dir, &id, waker).expect("attach");
        let mut session = Session::new(100, 30).expect("mirror session");
        session.install_link(id.clone(), connection);

        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(5000);
        while !lines(&mut session).contains(&format!("OFFLINE_{pid}")) {
            assert!(
                std::time::Instant::now() < deadline,
                "snapshot restores offline output: {:?}",
                lines(&mut session)
            );
            assert!(
                session.remote_error.is_none(),
                "no link error: {:?}",
                session.remote_error
            );
            session.drain();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }

        // The host took the mirror's geometry: stty reports the new grid, and the shell is
        // the same one that printed PRE.
        session.write(b"printf 'LIVE_%s\\n' $$; stty size\n");
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(5000);
        loop {
            session.drain();
            let text = lines(&mut session);
            if text.contains(&format!("LIVE_{pid}")) && text.contains("30 100") {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "live echo and new grid size: {text:?}"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }

        // A natural exit clears the id entirely: the session is genuinely gone.
        session.write(b"exit\n");
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(5000);
        while session.persistent_id().is_some() {
            session.drain();
            assert!(
                std::time::Instant::now() < deadline,
                "exit clears the persistent id"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}
