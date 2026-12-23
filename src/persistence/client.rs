//! The client half of a session-host connection. All handshakes happen on worker threads —
//! never the UI thread: [`connect_async`] returns immediately with channels, and the
//! established stream or the failure arrives as ordinary server frames.

use std::io;
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use rune::Waker;

use super::{
    ClientCommand, Info, Launch, Reply, Request, ServerEvent, read_json, read_payload, session_dir,
    socket_path, valid_id, write_frame, write_hello,
};
use crate::terminal::persistent::{ClientFrame, ServerFrame};

/// How long a blocking connect handshake may take on the worker thread.
const CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
/// Info queries are short and stable: a host that cannot answer quickly is dead.
const INFO_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(350);

/// One end of a live host connection. Dropping it closes the command channel, which makes
/// the writer thread flush everything queued and then shut the stream down — a detach,
/// never a kill. `signal_close` marks an explicit close: even when the queue is too full
/// for the command to get through, the writer emits the Close frame itself.
pub(crate) struct Connection {
    pub cmd_tx: SyncSender<ClientFrame>,
    pub events: Receiver<ServerFrame>,
    close_signal: Arc<AtomicBool>,
}

impl Connection {
    /// Marks the connection for an explicit close. The writer thread checks this before
    /// every queued command and when the channel disconnects, so a close is never lost to
    /// a full queue.
    pub(crate) fn signal_close(&self) {
        self.close_signal.store(true, Ordering::SeqCst);
    }
}

#[cfg(test)]
/// A connection with both thread endpoints in the test's hands: `ServerFrame`s can be
/// injected deterministically and client commands inspected, no host involved.
pub(crate) fn test_connection() -> (Connection, SyncSender<ServerFrame>, Receiver<ClientFrame>) {
    let (cmd_tx, cmd_rx) = sync_channel(32);
    let (tx, events) = sync_channel(32);
    (
        Connection {
            cmd_tx,
            events,
            close_signal: Arc::new(AtomicBool::new(false)),
        },
        tx,
        cmd_rx,
    )
}

const COMMAND_QUEUE: usize = 256;
const EVENT_QUEUE: usize = 512;

/// Connects without blocking: attach to an existing host when `launch` is `None`, spawn a
/// fresh host when `launch.id == id`, or — a saved-id restore — try the saved id first and
/// fall back to spawning `launch` only when its socket is missing or refused and the launch
/// is a shell. Everything arrives on `events`: `Started` first when the id changed, then
/// the stream, or `Error` when nothing could be established.
pub(crate) fn connect_async(id: String, launch: Option<Launch>, waker: Waker) -> Connection {
    let (cmd_tx, cmd_rx) = sync_channel::<ClientFrame>(COMMAND_QUEUE);
    let (event_tx, events) = sync_channel::<ServerFrame>(EVENT_QUEUE);
    let close_signal = Arc::new(AtomicBool::new(false));
    let signal = close_signal.clone();
    std::thread::spawn(move || match establish(&id, launch) {
        Ok((stream, started)) => {
            // The id changed: listeners learn it before the first snapshot frame, which
            // cannot arrive before the reader loop below starts.
            if let Some(new_id) = started {
                let _ = event_tx.send(ServerFrame::Started(new_id));
                waker();
            }
            run_connection(stream, cmd_rx, event_tx, waker, signal);
        }
        Err(err) => {
            let _ = event_tx.send(ServerFrame::Error(err.to_string()));
            waker();
        }
    });
    Connection {
        cmd_tx,
        events,
        close_signal,
    }
}

/// The blocking establishment sequence, always on a worker thread. Returns the stream and
/// the replacement id when a saved-id restore fell back to spawning a fresh host.
fn establish(id: &str, launch: Option<Launch>) -> io::Result<(UnixStream, Option<String>)> {
    let dir = session_dir()?;
    let Some(launch) = launch else {
        return attach_stream(&dir, id)
            .map(|stream| (stream, None))
            .map_err(|err| io::Error::other(format!("could not attach to session: {err}")));
    };
    if launch.id == id {
        return spawn_stream(launch)
            .map(|stream| (stream, None))
            .map_err(|err| io::Error::other(format!("could not start the session host: {err}")));
    }
    // A saved id: reattach when the host outlived us, fall back to a fresh shell only when
    // its socket is gone or dead. Programs never respawn.
    match attach_stream(&dir, id) {
        Ok(stream) => return Ok((stream, None)),
        Err(err)
            if !matches!(
                err.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            return Err(io::Error::other(format!(
                "could not attach to session: {err}"
            )));
        }
        Err(_) => {}
    }
    if !launch.shell {
        return Err(io::Error::other(
            "the persistent session is gone; not restarting its program",
        ));
    }
    let new_id = launch.id.clone();
    let stream = spawn_stream(launch)
        .map_err(|err| io::Error::other(format!("could not start the session host: {err}")))?;
    Ok((stream, Some(new_id)))
}

/// Runs one established stream: the writer thread drains the command queue, this thread
/// reassembles events until a terminal frame or EOF.
fn run_connection(
    stream: UnixStream,
    cmd_rx: Receiver<ClientFrame>,
    event_tx: SyncSender<ServerFrame>,
    waker: Waker,
    close_signal: Arc<AtomicBool>,
) {
    stream.set_write_timeout(Some(CONNECT_TIMEOUT)).ok();
    let mut writer = match stream.try_clone() {
        Ok(writer) => writer,
        Err(_) => {
            let _ = event_tx.send(ServerFrame::Disconnected);
            waker();
            return;
        }
    };
    let mut reader = stream;

    std::thread::spawn(move || {
        let mut explicit_close = false;
        loop {
            // An explicit close preempts everything still queued and is written even when
            // the Close command itself never made it into a full queue.
            if close_signal.load(Ordering::SeqCst) {
                explicit_close = true;
                let _ = write_frame(&mut writer, &ClientCommand::Close, None);
                break;
            }
            match cmd_rx.recv() {
                Ok(frame) => {
                    let payload = match frame.header {
                        ClientCommand::Input(_) => Some(frame.payload.as_slice()),
                        _ => None,
                    };
                    if write_frame(&mut writer, &frame.header, payload).is_err() {
                        break;
                    }
                }
                Err(_) => {
                    // The channel disconnected: flush an explicit close if one was signaled
                    // while the queue was draining.
                    if close_signal.load(Ordering::SeqCst) {
                        explicit_close = true;
                        let _ = write_frame(&mut writer, &ClientCommand::Close, None);
                    }
                    break;
                }
            }
        }
        if explicit_close {
            // Only the write half closes: the reader keeps draining output until the host
            // itself ends the stream, so the host never drops this attachment for a failed
            // output write before it even reads the Close.
            let _ = writer.shutdown(std::net::Shutdown::Write);
        } else {
            let _ = writer.shutdown(std::net::Shutdown::Both);
        }
    });

    loop {
        let frame = read_event(&mut reader);
        let (frame, terminal) = match frame {
            Ok(frame) => {
                let terminal = matches!(
                    frame,
                    ServerFrame::Exited | ServerFrame::Error(_) | ServerFrame::Disconnected
                );
                (frame, terminal)
            }
            Err(_) => (ServerFrame::Disconnected, true),
        };
        // Blocking backpressure is intentional: a stalled UI must never corrupt the
        // ordered output stream by dropping bytes. When the receiver is gone — the owning
        // Session was dropped — the stream is still drained to EOF: an explicit close in
        // flight only reaches the host while it can keep writing output to us.
        if event_tx.send(frame).is_ok() {
            waker();
        }
        if terminal {
            break;
        }
    }
}

/// Reassembles one server event: header frame first, then any raw payload it declares.
fn read_event(reader: &mut UnixStream) -> io::Result<ServerFrame> {
    let event: ServerEvent = read_json(reader)?;
    match event {
        ServerEvent::Snapshot { len, meta } => {
            let bytes = read_payload(reader, len, super::MAX_SNAPSHOT)?;
            Ok(ServerFrame::Snapshot(bytes, meta))
        }
        ServerEvent::Output(len) => {
            let bytes = read_payload(reader, len, super::IO_CHUNK as u32)?;
            Ok(ServerFrame::Output(bytes))
        }
        ServerEvent::Foreground { busy, command } => Ok(ServerFrame::Foreground { busy, command }),
        ServerEvent::Resume(record) => Ok(ServerFrame::Resume(record)),
        ServerEvent::Exited => Ok(ServerFrame::Exited),
        ServerEvent::Error(error) => Ok(ServerFrame::Error(error)),
    }
}

/// Handshakes one published-socket attach. Busy is a distinct error kind; nothing spawns.
fn attach_stream(dir: &std::path::Path, id: &str) -> io::Result<UnixStream> {
    if !valid_id(id) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid session id",
        ));
    }
    let path = socket_path(dir, id)?;
    if !path.exists() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "no such persistent session",
        ));
    }
    let mut stream = UnixStream::connect(&path)?;
    stream.set_read_timeout(Some(CONNECT_TIMEOUT))?;
    write_hello(&mut stream, &Request::Attach)?;
    let reply: Reply = read_json(&mut stream)?;
    stream.set_read_timeout(None)?;
    match reply {
        Reply::Ready { .. } => Ok(stream),
        Reply::Busy => Err(io::Error::new(
            io::ErrorKind::AddrInUse,
            "session is attached elsewhere",
        )),
        Reply::Error(error) => Err(io::Error::other(error)),
        Reply::Info(_) => Err(io::Error::other("unexpected session host reply")),
    }
}

/// Spawns a host subprocess and performs the private launch handshake over the inherited
/// socketpair. No ids or arguments travel in argv; a dedicated thread reaps the child.
fn spawn_stream(launch: Launch) -> io::Result<UnixStream> {
    if !valid_id(&launch.id) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid session id",
        ));
    }
    let (mut parent_end, child_end) = UnixStream::pair()?;
    let exe = std::env::current_exe()?;
    let child: Child = Command::new(exe)
        .arg("--session-host")
        .stdin(Stdio::from(std::os::unix::io::OwnedFd::from(child_end)))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        let mut child = child;
        let _ = child.wait();
    });

    write_hello(&mut parent_end, &launch)?;
    parent_end.set_read_timeout(Some(CONNECT_TIMEOUT))?;
    let reply: Reply = read_json(&mut parent_end)?;
    parent_end.set_read_timeout(None)?;
    match reply {
        Reply::Ready { .. } => Ok(parent_end),
        Reply::Error(error) => Err(io::Error::other(format!("session host refused: {error}"))),
        _ => Err(io::Error::other("unexpected session host reply")),
    }
}

/// Spawns a detached host for `launch` and drops the initial attachment immediately, so the
/// session keeps running with no client (used to bring shell sessions back after a reboot).
pub(crate) fn spawn_detached(launch: Launch) -> io::Result<()> {
    spawn_stream(launch).map(drop)
}

/// Starts a host for every persisted shell spec whose socket is gone. Live hosts are left
/// alone; dead non-shell specs are dropped because programs are never restarted.
pub(crate) fn ensure_sessions() {
    let dir = match session_dir() {
        Ok(dir) => dir,
        Err(_) => return,
    };
    for launch in super::specs() {
        // A socket file left behind by a crash still exists; only a live Info reply counts.
        if query_info_in(&dir, &launch.id).is_ok() {
            continue;
        }
        if launch.shell {
            let _ = spawn_detached(launch);
        } else {
            super::remove_spec(&launch.id);
        }
    }
}

/// Attaches synchronously. Test helper: production connects through [`connect_async`].
#[cfg(test)]
pub(crate) fn attach_in(dir: &std::path::Path, id: &str, waker: Waker) -> io::Result<Connection> {
    let stream = attach_stream(dir, id)?;
    let (cmd_tx, cmd_rx) = sync_channel::<ClientFrame>(COMMAND_QUEUE);
    let (event_tx, events) = sync_channel::<ServerFrame>(EVENT_QUEUE);
    let close_signal = Arc::new(AtomicBool::new(false));
    let signal = close_signal.clone();
    std::thread::spawn(move || run_connection(stream, cmd_rx, event_tx, waker, signal));
    Ok(Connection {
        cmd_tx,
        events,
        close_signal,
    })
}

/// Older hosts either omit the icon or report `shell` for an unrecognized
/// wrapper. Never use a lingering title without a live foreground job.
#[cfg(target_os = "macos")]
pub(super) fn with_legacy_icon(mut info: Info) -> Info {
    use crate::ui::terminal::app_icon::{AppKind, detect_app};
    match info.icon.as_deref() {
        None => {
            if let Some(command) = crate::platform::tty_foreground_command(info.pid) {
                let kind = detect_app(None, Some(&command), &info.title);
                info.icon = Some(kind.key().to_owned());
            }
        }
        Some("shell") => {
            let title = detect_app(None, None, &info.title);
            if title != AppKind::Shell
                && let Some(command) = crate::platform::tty_foreground_command(info.pid)
                && detect_app(None, Some(&command), &info.title) == title
            {
                info.icon = Some(title.key().to_owned());
            }
        }
        _ => {}
    }
    info
}

/// A short bounded info query against one socket in one directory. Any failure — dead
/// socket, timeout, foreign peer — is the caller's cue to skip the entry.
pub(crate) fn query_info_in(dir: &std::path::Path, id: &str) -> io::Result<Info> {
    let path = socket_path(dir, id)?;
    let mut stream = UnixStream::connect(&path)?;
    stream.set_read_timeout(Some(INFO_TIMEOUT))?;
    stream.set_write_timeout(Some(INFO_TIMEOUT))?;
    write_hello(&mut stream, &Request::Info)?;
    match read_json(&mut stream)? {
        Reply::Info(info) if info.id == id => {
            #[cfg(target_os = "macos")]
            let info = with_legacy_icon(info);
            Ok(info)
        }
        _ => Err(io::Error::other("unexpected info reply")),
    }
}
