//! The session host: a detached subprocess that owns one persistent pty and the
//! authoritative terminal. Everything terminal-related happens on this single thread —
//! [`Session`] is not `Send` — while a listener thread and one command-reader thread per
//! attachment feed a bounded control queue. EOF or disconnect never kills the shell; only
//! an explicit Close from the owning attachment does, and the host exits with its child.

use std::io::{self, Read};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::io::AsFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::time::{Duration, Instant};

use super::{
    ClientCommand, HANDSHAKE_TIMEOUT, Info, Launch, Reply, Request, ServerEvent, read_json,
    read_magic, session_dir, socket_path, valid_id, write_frame, write_json,
};
use crate::terminal::Session;

/// Foreground and resume state refresh cadence, attached or not — advancing the clock on
/// every tick keeps continuous output from starving metadata and detached idle hosts from
/// spinning.
const POLL: Duration = Duration::from_millis(200);
/// How many control messages one loop iteration processes before yielding to pty output.
const CONTROL_BATCH: usize = 64;
/// Write deadline for attached output: a client that cannot keep up is dropped rather
/// than allowed to stall the authoritative terminal.
const WRITE_TIMEOUT: Duration = Duration::from_secs(2);

/// Control messages reaching the host loop, tagged with the monotonic attachment
/// generation so stale readers can never inject input after a detach.
enum Control {
    /// A freshly accepted socket whose handshake has already been read with a timeout.
    Connection(UnixStream, Request),
    /// One command from the attachment of that generation, with any input payload.
    Command(u64, ClientCommand, Vec<u8>),
    /// The command reader of that generation hit EOF or an error.
    Disconnect(u64),
}

struct Attachment {
    generation: u64,
    writer: UnixStream,
    /// The last foreground state and resume record this client was told about.
    foreground: Option<(bool, Option<String>)>,
    resume: Option<crate::terminal::resume::ResumeRecord>,
}

impl Drop for Attachment {
    fn drop(&mut self) {
        // A stale reader thread can hold its own clone of this stream; without an explicit
        // shutdown the peer would never observe the detach.
        let _ = self.writer.shutdown(std::net::Shutdown::Both);
    }
}

/// Removes the host's own socket file when the loop ends.
struct SocketGuard(Option<std::path::PathBuf>);

impl Drop for SocketGuard {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Removes the persisted launch spec when the host ends (shell exit or explicit close).
struct SpecGuard(String);

impl Drop for SpecGuard {
    fn drop(&mut self) {
        super::remove_spec(&self.0);
    }
}

/// The host entry point: reads the private launch handshake from stdin — the inherited
/// socketpair end — then serves the session until the shell exits or the owning client
/// closes it.
pub(crate) fn run_host() -> io::Result<()> {
    // Detach from the parent's session so the host keeps no controlling terminal and is
    // never hit by terminal-generated signals aimed at the GUI's process group.
    // SAFETY: single-threaded at this point, no threads or fds depend on the old session.
    if unsafe { libc::setsid() } < 0 {
        return Err(io::Error::last_os_error());
    }

    let fd = std::io::stdin().as_fd().try_clone_to_owned()?;
    let mut initial = UnixStream::from(fd);
    read_magic(&mut initial)?;
    let launch: Launch = read_json(&mut initial)?;
    if !valid_id(&launch.id) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid id"));
    }
    if launch.argv.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "empty argv"));
    }

    let dir = session_dir()?;
    let path = socket_path(&dir, &launch.id)?;
    if path.exists() {
        // Never unlink or reuse a live socket: a second host for one id is refused.
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "session id already bound",
        ));
    }
    let listener = UnixListener::bind(&path)?;
    let _guard = SocketGuard(Some(path.clone()));
    // Only shell sessions are reboot-recoverable: a directly spawned program is never
    // restarted behind the user's back. The spec lives until the host ends.
    let _spec_guard = if launch.shell {
        super::save_spec(&launch)
            .ok()
            .map(|()| SpecGuard(launch.id.clone()))
    } else {
        super::remove_spec(&launch.id);
        None
    };
    // Only this user may even open the control socket.
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;

    // Resolve the shell's cwd before the host drops to the root directory: an absent or
    // invalid one falls back to the directory the host itself was launched in, never `/`.
    let cwd = launch
        .cwd
        .as_deref()
        .filter(|p| p.is_dir())
        .and_then(|p| std::path::absolute(p).ok())
        .or_else(|| std::env::current_dir().ok());
    std::env::set_current_dir("/").ok();

    let mut session = Session::new(launch.size.cols, launch.size.rows)
        .map_err(|err| io::Error::other(format!("terminal setup: {err}")))?;
    session.enable_snapshot_encoding();
    session.session_env_id = Some(launch.id.clone());
    session.seed_cwd(cwd.as_deref().and_then(std::path::Path::to_str));
    session.resize(
        launch.size.cols,
        launch.size.rows,
        launch.size.cell_w,
        launch.size.cell_h,
    );
    if let Some(theme) = &launch.theme {
        session.apply_theme(theme.dark, theme.fg, theme.bg, theme.cursor, theme.ansi);
    }
    // (None, None) is a deliberate unlimited configuration, not an absent one: the GUI
    // serializes its resolved limits either way.
    session.apply_scrollback(launch.limits.bytes, launch.limits.lines);
    // A resume record preserved across a restore seeds the fresh host; it is never
    // executed, just carried.
    if launch.resume.is_some() {
        session.set_resume(launch.resume.clone());
    }

    // The pty reader's waker unparks this loop; control senders do the same, so output and
    // commands coalesce without a polling spin.
    let main_thread = std::thread::current();
    let unpark = {
        let thread = main_thread.clone();
        move || thread.unpark()
    };
    let waker: rune::Waker = std::sync::Arc::new(unpark);
    session.agents_as_chat = launch.agents_as_chat;
    let started = if launch.shell {
        session.start_shell(
            waker,
            &launch.argv[0],
            launch.pane,
            cwd.as_deref(),
            launch.integration,
        )
    } else {
        session.start_program(waker, &launch.argv, cwd.as_deref())
    };
    if let Err(err) = started {
        let _ = write_json(&mut initial, &Reply::Error(format!("spawn failed: {err}")));
        return Err(err);
    }
    // Input and terminal answers travel through a bounded pump: a paste can never deadlock
    // the loop against output the shell will not read until its own output is consumed.
    session.install_write_pump();

    let (control_tx, control_rx) = sync_channel::<Control>(256);
    spawn_listener(listener, control_tx.clone(), main_thread.clone());

    // The inherited connection is the first attached client; fd0 duplicates it, so both
    // halves are shut down explicitly when it detaches.
    let mut generation = 1u64;
    // The launcher vanishing before even attaching is fine: the session lives on detached.
    let _ = write_json(&mut initial, &Reply::Ready { generation });
    // Write timeouts are best-effort: macOS refuses SO_SNDTIMEO with EINVAL once the peer
    // is already gone, and the first write to such a peer errors out the attachment anyway.
    initial.set_write_timeout(Some(WRITE_TIMEOUT)).ok();
    // EOF or a broken pipe while attaching never kills the session: the host simply
    // starts detached and waits for a client.
    let mut attached = accept_attachment(
        &initial,
        generation,
        &control_tx,
        &main_thread,
        &mut session,
        launch.shell,
    )
    .ok();

    let mut next_poll = Instant::now();
    let compression = crate::config::Config::load().scrollback_compression;

    loop {
        // 1. Control messages: new connections, client commands, disconnects. Capped per
        // iteration so a flooding client cannot starve pty output; a full batch re-loops.
        let mut batch = 0;
        while batch < CONTROL_BATCH {
            let Ok(control) = control_rx.try_recv() else {
                break;
            };
            batch += 1;
            match control {
                Control::Connection(mut stream, request) => match request {
                    Request::Info => {
                        let info = host_info(&launch, &mut session, attached.is_some());
                        let _ = write_json(&mut stream, &Reply::Info(info));
                        let _ = stream.shutdown(std::net::Shutdown::Both);
                    }
                    Request::Attach => {
                        if attached.is_some() {
                            // Busy is reported without touching the owning attachment.
                            let _ = write_json(&mut stream, &Reply::Busy);
                            let _ = stream.shutdown(std::net::Shutdown::Both);
                        } else {
                            generation += 1;
                            let next = generation;
                            stream.set_write_timeout(Some(WRITE_TIMEOUT)).ok();
                            // Ready leads the stream, then the snapshot, then live output.
                            let ready = write_json(&mut stream, &Reply::Ready { generation: next });
                            match ready.and_then(|()| {
                                accept_attachment(
                                    &stream,
                                    next,
                                    &control_tx,
                                    &main_thread,
                                    &mut session,
                                    launch.shell,
                                )
                            }) {
                                Ok(attachment) => {
                                    attached = Some(attachment);
                                }
                                Err(err) => {
                                    let _ = write_json(
                                        &mut stream,
                                        &Reply::Error(format!("attach failed: {err}")),
                                    );
                                    let _ = stream.shutdown(std::net::Shutdown::Both);
                                }
                            }
                        }
                    }
                },
                Control::Command(cmd_gen, command, payload) => {
                    let owning = attached.as_ref().is_some_and(|a| a.generation == cmd_gen);
                    if owning {
                        match command {
                            ClientCommand::Input(len) => {
                                let len = len as usize;
                                if len <= super::IO_CHUNK && payload.len() == len {
                                    session.write(&payload);
                                }
                            }
                            ClientCommand::Resize(size) => {
                                session.resize(size.cols, size.rows, size.cell_w, size.cell_h);
                            }
                            ClientCommand::Theme(theme) => {
                                session.apply_theme(
                                    theme.dark,
                                    theme.fg,
                                    theme.bg,
                                    theme.cursor,
                                    theme.ansi,
                                );
                            }
                            ClientCommand::Limits(limits) => {
                                session.apply_scrollback(limits.bytes, limits.lines);
                            }
                            ClientCommand::Acknowledge => {
                                session.acknowledge_program_status();
                            }
                            ClientCommand::Close => {
                                terminate(&mut session);
                                return Ok(());
                            }
                            ClientCommand::TerminateForeground => {
                                session.terminate_foreground();
                            }
                        }
                    }
                }
                Control::Disconnect(dis_gen) => {
                    if attached.as_ref().is_some_and(|a| a.generation == dis_gen) {
                        attached = None;
                    }
                }
            }
        }

        // A saturated write pump means input was dropped mid-stream: the attachment gets a
        // readable error and is dropped rather than typing into a corrupted stream.
        if session.write_pump_failed() {
            if let Some(attachment) = &mut attached {
                let _ = write_json(
                    &mut attachment.writer,
                    &ServerEvent::Error(String::from("input could not keep up")),
                );
            }
            attached = None;
        }

        // 2. Pty output: parse everything locally, forward the identical bytes attached.
        let mut drop_attachment = false;
        session.drain_host(|chunk| {
            if drop_attachment {
                return;
            }
            if let Some(attachment) = &mut attached
                && write_frame(
                    &mut attachment.writer,
                    &ServerEvent::Output(chunk.len() as u32),
                    Some(chunk),
                )
                .is_err()
            {
                drop_attachment = true;
            }
        });
        if drop_attachment {
            attached = None;
        }

        // 3. Exit watch: the host's life ends with the shell, detached or not. The final
        // bytes are drained until the reader reports genuine EOF — or a brief deadline —
        // before anything announces the exit.
        if session.child_finished() {
            let deadline = Instant::now() + Duration::from_millis(500);
            while !session.pty_eof() && Instant::now() < deadline {
                session.drain_host(|chunk| {
                    if let Some(attachment) = &mut attached {
                        let _ = write_frame(
                            &mut attachment.writer,
                            &ServerEvent::Output(chunk.len() as u32),
                            Some(chunk),
                        );
                    }
                });
                if session.pty_eof() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            if let Some(attachment) = &mut attached {
                let _ = write_json(&mut attachment.writer, &ServerEvent::Exited);
            }
            // Reap and drop the child so the zombie does not outlive the host.
            if let Some(mut child) = session.take_child() {
                let _ = child.wait();
            }
            return Ok(());
        }

        // 4. Metadata on the fixed cadence — advancing the clock every tick even while
        // detached, so continuous output cannot starve it and idle detached hosts sleep.
        let now = Instant::now();
        if now >= next_poll {
            next_poll = now + POLL;
            session.refresh_foreground_command();
            // A directly spawned program counts as busy for its whole lifetime.
            let busy = !launch.shell || session.foreground_job();
            let command = session.foreground_command().map(str::to_string);
            if let Some(attachment) = &mut attached {
                let current = (busy, command.clone());
                if attachment.foreground.as_ref() != Some(&current) {
                    attachment.foreground = Some(current);
                    if write_json(
                        &mut attachment.writer,
                        &ServerEvent::Foreground { busy, command },
                    )
                    .is_err()
                    {
                        attached = None;
                    }
                }
                if let Some(attachment) = &mut attached
                    && attachment.resume.as_ref() != session.resume()
                {
                    let record = session.resume().cloned();
                    attachment.resume = record.clone();
                    if write_json(&mut attachment.writer, &ServerEvent::Resume(record)).is_err() {
                        attached = None;
                    }
                }
            }
        }

        // 5. Idle compression in small slices and render-hold expiry, then park until the
        // nearest deadline — output or control wakes arrive earlier through unpark.
        let mut budget = true;
        let compress_in = session.poll_compression(compression, Instant::now(), &mut budget);
        session.expire_render_hold();

        if session.output_pending() || batch >= CONTROL_BATCH {
            continue;
        }
        // Park until the nearest deadline — foreground poll, compression slice, render-hold
        // expiry — so an idle detached host sleeps instead of spinning.
        let mut park = next_poll.saturating_duration_since(Instant::now());
        if let Some(hold) = session
            .render_hold_deadline()
            .map(|d| d.saturating_duration_since(Instant::now()))
        {
            park = park.min(hold);
        }
        if let Some(delay) = compress_in {
            park = park.min(delay);
        }
        std::thread::park_timeout(park.max(Duration::from_millis(5)));
    }
}

/// Kills and reaps the shell or program on an explicit close, then lets Session drop.
fn terminate(session: &mut Session) {
    if let Some(mut child) = session.take_child() {
        let _ = child.kill();
        let _ = child.wait();
    }
}

fn host_info(launch: &Launch, session: &mut Session, attached: bool) -> Info {
    // A wrapper may not identify its app. A title can outlive the job, so only
    // use it while the PTY is busy, just like the attached mirror.
    session.refresh_foreground_command();
    let busy = !launch.shell || session.foreground_job();
    let kind = crate::ui::terminal::app_icon::detect_app(
        session.current_app().as_deref(),
        session.foreground_command(),
        if busy { &session.title } else { "" },
    );
    Info {
        id: launch.id.clone(),
        pid: session.child_pid().unwrap_or(0),
        attached,
        cwd: session.cwd().map(str::to_string),
        title: session.title.clone(),
        icon: Some(kind.key().to_owned()),
        activity: session.tab_activity(),
    }
}

/// Sets up one accepted attachment: snapshot first, then the live stream. The command
/// reader thread is generation-tagged so a stale reader can never act after a detach.
fn accept_attachment(
    stream: &UnixStream,
    generation: u64,
    control_tx: &SyncSender<Control>,
    main_thread: &std::thread::Thread,
    session: &mut Session,
    shell: bool,
) -> io::Result<Attachment> {
    let mut writer = stream.try_clone()?;
    writer.set_write_timeout(Some(WRITE_TIMEOUT)).ok();

    // The authoritative snapshot leads the stream; everything after it is raw new output.
    let (bytes, mut meta) = session.encode_snapshot()?;
    // A directly spawned program counts as busy for its whole lifetime, even before the
    // first foreground probe comes back.
    meta.foreground_busy = !shell || session.foreground_job();
    write_frame(
        &mut writer,
        &ServerEvent::Snapshot {
            len: bytes.len() as u32,
            meta: Box::new(meta),
        },
        Some(&bytes),
    )?;

    let mut reader = stream.try_clone()?;
    reader.set_read_timeout(None)?;
    let tx = control_tx.clone();
    let thread = main_thread.clone();
    std::thread::spawn(move || {
        loop {
            let result = read_json::<ClientCommand>(&mut reader).and_then(|command| {
                let payload = if let ClientCommand::Input(len) = command {
                    if len as usize > super::IO_CHUNK {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "input too large",
                        ));
                    }
                    let mut buf = vec![0u8; len as usize];
                    reader.read_exact(&mut buf)?;
                    buf
                } else {
                    Vec::new()
                };
                Ok((command, payload))
            });
            match result {
                Ok((command, payload)) => {
                    if tx
                        .send(Control::Command(generation, command, payload))
                        .is_err()
                    {
                        break;
                    }
                    thread.unpark();
                }
                Err(_) => {
                    let _ = tx.send(Control::Disconnect(generation));
                    thread.unpark();
                    break;
                }
            }
        }
    });

    Ok(Attachment {
        generation,
        writer,
        foreground: None,
        resume: session.resume().cloned(),
    })
}

/// Accepts sockets forever; each handshake is read on its own short-lived thread with a
/// bounded timeout so a stalled or hostile peer can never block the loop or other clients.
fn spawn_listener(
    listener: UnixListener,
    control_tx: SyncSender<Control>,
    main_thread: std::thread::Thread,
) {
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let tx = control_tx.clone();
            let thread = main_thread.clone();
            std::thread::spawn(move || {
                stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT)).ok();
                let ok = read_magic(&mut stream).and_then(|()| read_json::<Request>(&mut stream));
                stream.set_read_timeout(None).ok();
                if let Ok(request) = ok
                    && tx.send(Control::Connection(stream, request)).is_ok()
                {
                    thread.unpark();
                }
            });
        }
    });
}
