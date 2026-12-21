//! The local Kern server: one broker daemon per config namespace owns the public control
//! socket and serializes every CLI command. Interactive desktops connect as the single
//! exclusive client through a private endpoint after an explicit workspace checkout; with
//! no desktop attached, a windowless backend `State` executes the same commands against
//! the real PTY mirrors. Unix sockets only — there is no network surface, and the host
//! protocol still allows exactly one attachment per session, so shells are never
//! double-controlled.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::ipc;
use crate::state::State;
use crate::workspace::Workspace;

/// Forwarding a command to the desktop never blocks the broker forever.
const DESKTOP_TIMEOUT: Duration = Duration::from_secs(10);
/// Readiness of a freshly spawned daemon is polled with this cap; competing starts
/// converge because exactly one daemon can take the server lock.
const STARTUP_DEADLINE: Duration = Duration::from_secs(8);
/// Attaching mirrors and pending shells get this long to settle before a handoff or a
/// layout command reports back.
const SETTLE: Duration = Duration::from_millis(1500);

/// Commands answered by the broker itself; they are never forwarded or executed locally.
const BROKER_COMMANDS: [&str; 3] = ["server_status", "server_stop", "server_checkout"];
/// Commands that never mutate the layout: no workspace checkpoint is written after them.
const READ_ONLY: [&str; 6] = [
    "list",
    "capture",
    "blocks",
    "block",
    "workspace_list",
    "session_list",
];

fn lock_file(dir: &Path, name: &str) -> io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(dir.join(name))
}

/// Is `name` currently locked by a live owner? Probing takes and immediately releases the
/// lock: a free file proves no owner, `WouldBlock` proves one — including after a crash,
/// because the kernel releases the lock when the owner's last descriptor closes.
fn lock_held(dir: &Path, name: &str) -> bool {
    let Ok(file) = lock_file(dir, name) else {
        // No way to open the lock file means no desktop could hold it either.
        return false;
    };
    matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock))
}

fn session_dir() -> Result<PathBuf, String> {
    crate::persistence::session_dir().map_err(|err| format!("no session directory: {err}"))
}

fn desktop_socket(dir: &Path) -> PathBuf {
    dir.join("desktop.sock")
}

// ---------------------------------------------------------------------------
// Client side: status probing, daemon spawning, the CLI, the desktop checkout.
// ---------------------------------------------------------------------------

/// What answers at the public socket.
enum Probe {
    /// A broker answered `server_status`.
    Running(Value),
    /// Nothing listens: no socket file or connection refused.
    Stopped,
    /// A live socket that is not a broker (a legacy or transient window), or a peer that
    /// cannot answer in time.
    Incompatible(String),
}

fn probe() -> Probe {
    let Some(path) = ipc::socket_path() else {
        return Probe::Stopped;
    };
    let request = json!({ "cmd": "server_status", "args": {} }).to_string();
    let response = match ipc::exchange(&path, &request, Duration::from_millis(1500)) {
        Ok(response) => response,
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            return Probe::Stopped;
        }
        Err(err) => {
            return Probe::Incompatible(format!("peer at {} did not answer: {err}", path.display()));
        }
    };
    let Ok(value) = serde_json::from_str::<Value>(&response) else {
        return Probe::Incompatible(String::from("peer answered with invalid JSON"));
    };
    if value.get("ok").and_then(Value::as_bool) == Some(true) {
        Probe::Running(value.get("data").cloned().unwrap_or(Value::Null))
    } else {
        Probe::Incompatible(String::from(
            "the socket is owned by a Kern window, not a server; close it first",
        ))
    }
}

/// Spawns the broker as a detached child of this process and reaps it on a thread. The
/// daemon itself calls setsid before creating any thread, so it survives this parent.
fn spawn_daemon() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|err| format!("no current executable: {err}"))?;
    let child = std::process::Command::new(exe)
        .arg("--kern-server")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|err| format!("could not launch the kern server: {err}"))?;
    std::thread::spawn(move || {
        let mut child = child;
        let _ = child.wait();
    });
    Ok(())
}

/// Ensures a broker is running: spawns one when the socket is dead and waits, bounded,
/// for readiness. Simultaneous starters converge because exactly one daemon wins the
/// server lock; losers exit and the winner answers everyone.
fn ensure_daemon() -> Result<(), String> {
    match probe() {
        Probe::Running(_) => return Ok(()),
        Probe::Stopped => {}
        Probe::Incompatible(err) => return Err(err),
    }
    spawn_daemon()?;
    let deadline = Instant::now() + STARTUP_DEADLINE;
    loop {
        std::thread::sleep(Duration::from_millis(25));
        match probe() {
            Probe::Running(_) => return Ok(()),
            Probe::Stopped => {}
            Probe::Incompatible(err) => return Err(err),
        }
        if Instant::now() >= deadline {
            return Err(String::from("the kern server did not start in time"));
        }
    }
}

/// The desktop handshake: ensures the daemon, takes the exclusive interactive lease,
/// binds the private command endpoint and checks out the workspace. The lease file stays
/// inside the returned server, so the lease is authoritative for exactly as long as the
/// endpoint lives — a crash releases both.
pub(crate) fn connect_desktop(
    waker: rune::Waker,
) -> Result<(ipc::Server, Option<Workspace>), String> {
    let dir = session_dir()?;
    // The daemon must exist before the lease is taken: a broker restarting alongside a
    // live desktop reads the held lock once at launch and trusts this endpoint.
    ensure_daemon()?;
    let lease = lock_file(&dir, "desktop.lock").map_err(|err| err.to_string())?;
    lease.try_lock().map_err(|_| {
        String::from("another Kern window already owns the interactive session")
    })?;
    let endpoint = ipc::Server::start_locked(desktop_socket(&dir), waker, lease)
        .map_err(|err| format!("could not bind the desktop endpoint: {err}"))?;
    let checkout = json!({
        "cmd": "server_checkout",
        "args": { "dir": dir.to_string_lossy() },
    })
    .to_string();
    let Some(socket) = ipc::socket_path() else {
        return Err(String::from("no control socket path"));
    };
    let response = ipc::exchange(&socket, &checkout, DESKTOP_TIMEOUT)
        .map_err(|err| format!("checkout failed: {err}"))?;
    let value: Value = serde_json::from_str(&response)
        .map_err(|err| format!("bad checkout response: {err}"))?;
    if value.get("ok").and_then(Value::as_bool) != Some(true) {
        let err = value
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("the server refused the checkout");
        return Err(err.to_string());
    }
    let workspace = value
        .get("data")
        .and_then(|data| data.get("workspace"))
        .filter(|workspace| !workspace.is_null())
        .cloned()
        .map(|workspace| {
            serde_json::from_value(workspace)
                .map_err(|err| format!("bad workspace in checkout: {err}"))
        })
        .transpose()?;
    Ok((endpoint, workspace))
}

/// `kern server start|stop|status [--json]`.
pub fn cli(args: &[String]) -> i32 {
    const SERVER_USAGE: &str = "\
kern server <command> [--json]

  start    start the local Kern server (idempotent)
  stop     stop it, keeping every session host alive (idempotent)
  status   print whether it is running
  help     this help";
    let mut json_out = false;
    let mut positional: Vec<&str> = Vec::new();
    for arg in args {
        match arg.as_str() {
            "--json" => json_out = true,
            "-h" | "--help" | "help" => {
                println!("{SERVER_USAGE}");
                return 0;
            }
            other if other.starts_with('-') => {
                eprintln!("kern: unknown option {other}\n\n{SERVER_USAGE}");
                return 2;
            }
            other => positional.push(other),
        }
    }
    let [command, rest @ ..] = positional.as_slice() else {
        eprintln!("kern: server needs a command\n\n{SERVER_USAGE}");
        return 2;
    };
    if !rest.is_empty() || !matches!(*command, "start" | "stop" | "status") {
        eprintln!("kern: usage: kern server start|stop|status [--json]");
        return 2;
    }
    let report = |running: bool, data: Option<&Value>| {
        if json_out {
            if running {
                println!("{}", data.cloned().unwrap_or(json!({ "running": true })));
            } else {
                println!("{}", json!({ "running": false }));
            }
        } else if running {
            let pid = data
                .and_then(|data| data.get("pid"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let desktop = data
                .and_then(|data| data.get("desktop"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            println!(
                "kern server running (pid {pid}{})",
                if desktop { ", desktop attached" } else { "" }
            );
        } else {
            println!("kern server is not running");
        }
    };
    match *command {
        "status" => match probe() {
            Probe::Running(data) => {
                report(true, Some(&data));
                0
            }
            Probe::Stopped => {
                report(false, None);
                0
            }
            Probe::Incompatible(err) => {
                eprintln!("kern: {err}");
                1
            }
        },
        "start" => {
            let config = crate::config::Config::load();
            if !config.restore_session || !config.persistent_sessions {
                eprintln!(
                    "kern: the server needs restore_session and persistent_sessions enabled"
                );
                return 1;
            }
            match probe() {
                Probe::Running(data) => {
                    report(true, Some(&data));
                    0
                }
                Probe::Stopped => match ensure_daemon() {
                    Ok(()) => match probe() {
                        Probe::Running(data) => {
                            report(true, Some(&data));
                            0
                        }
                        _ => {
                            report(true, None);
                            0
                        }
                    },
                    Err(err) => {
                        eprintln!("kern: {err}");
                        1
                    }
                },
                Probe::Incompatible(err) => {
                    eprintln!("kern: {err}");
                    1
                }
            }
        }
        _ => {
            // stop: idempotent, and the broker replies before it exits.
            match probe() {
                Probe::Stopped => {
                    println!("kern server is not running");
                    0
                }
                Probe::Incompatible(err) => {
                    eprintln!("kern: {err}");
                    1
                }
                Probe::Running(_) => {
                    let Some(path) = ipc::socket_path() else {
                        eprintln!("kern: no control socket path");
                        return 1;
                    };
                    let request = json!({ "cmd": "server_stop", "args": {} }).to_string();
                    match ipc::exchange(&path, &request, Duration::from_secs(5)) {
                        Ok(response) => {
                            let ok = serde_json::from_str::<Value>(&response)
                                .ok()
                                .and_then(|value| {
                                    value.get("ok").and_then(Value::as_bool)
                                })
                                .unwrap_or(false);
                            // A clean stop answers then exits; a refused stop is an error.
                            if ok {
                                if json_out {
                                    println!("{}", json!({ "running": false }));
                                } else {
                                    println!("kern server stopped");
                                }
                                0
                            } else {
                                let err = serde_json::from_str::<Value>(&response)
                                    .ok()
                                    .and_then(|value| {
                                        value
                                            .get("error")
                                            .and_then(Value::as_str)
                                            .map(str::to_string)
                                    })
                                    .unwrap_or_else(|| String::from("stop failed"));
                                eprintln!("kern: {err}");
                                1
                            }
                        }
                        Err(err) => {
                            eprintln!("kern: could not stop the server: {err}");
                            1
                        }
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// The daemon.
// ---------------------------------------------------------------------------

/// The `--kern-server` entry point. Single-threaded here: setsid runs before any thread
/// exists, so the broker is never hit by signals aimed at the spawning process group.
pub(crate) fn run() -> i32 {
    // SAFETY: single-threaded at this point; no threads or fds depend on the old session.
    if unsafe { libc::setsid() } < 0 {
        eprintln!("kern: server could not detach: {}", io::Error::last_os_error());
        return 1;
    }
    let config = crate::config::Config::load();
    if !config.restore_session || !config.persistent_sessions {
        eprintln!("kern: the server needs restore_session and persistent_sessions enabled");
        return 1;
    }
    let dir = match session_dir() {
        Ok(dir) => dir,
        Err(err) => {
            eprintln!("kern: {err}");
            return 1;
        }
    };
    let guard = match lock_file(&dir, "server.lock") {
        Ok(guard) => guard,
        Err(err) => {
            eprintln!("kern: could not open the server lock: {err}");
            return 1;
        }
    };
    match guard.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => {
            // Competing start: the winner already answers, so this one converges quietly.
            return 0;
        }
        Err(err) => {
            eprintln!("kern: could not take the server lock: {err}");
            return 1;
        }
    }
    let owner = std::thread::current();
    let wake: rune::Waker = std::sync::Arc::new(move || owner.unpark());
    let Some(path) = ipc::socket_path() else {
        eprintln!("kern: no control socket path");
        return 1;
    };
    let listener = match ipc::Server::start_locked(path.clone(), wake.clone(), guard) {
        Ok(listener) => listener,
        Err(err) => {
            eprintln!("kern: could not bind {}: {err}", path.display());
            return 1;
        }
    };
    serve(listener, config, dir, wake)
}

/// Drains every pane mirror: terminal output, attach transitions and metadata, refreshing
/// the screen mirrors and titles capture/list read. Returns whether output is still
/// pending, in which case the loop must not park.
fn drain_terminals(s: &mut State) -> bool {
    let mut pending = false;
    for i in 0..s.panes.len() {
        s.panes[i].session.refresh_foreground_command();
        let connecting = s.panes[i].session.persistent_connecting();
        let drained = s.panes[i].session.drain();
        s.panes[i].session.take_foreground_changed();
        let attached = connecting && s.panes[i].session.persistent_connected();
        if drained || attached {
            s.panes[i].refresh_screen();
        }
        if s.panes[i].title != s.panes[i].session.title {
            let title = s.panes[i].session.title.clone();
            s.panes[i].title = title;
        }
        pending |= s.panes[i].session.output_pending();
    }
    pending
}

/// Bounded wait while mirrors attach or shells start: output and host frames unpark this
/// thread through the backend waker, so the wait is never busy and never long.
fn settle(s: &mut State, deadline: Duration) {
    let end = Instant::now() + deadline;
    loop {
        let pending = drain_terminals(s);
        let connecting = s
            .panes
            .iter()
            .any(|pane| pane.session.persistent_connecting() || pane.session.shell_pending());
        if (!connecting && !pending) || Instant::now() >= end {
            return;
        }
        std::thread::park_timeout(Duration::from_millis(15));
    }
}

/// The windowless backend: one persistent State restoring the shared checkpoint exactly
/// like the GUI would, minus anything visual — no view, GPU, plugins, notifications or
/// supervisor. Pending shells start immediately; nothing here ever kills a host.
fn create_backend(config: &crate::config::Config, wake: rune::Waker) -> State {
    let mut s = State::new();
    crate::state::apply_config(&mut s, config.clone());
    s.server_owned = true;
    s.waker = Some(wake);
    s.window_focused = false;
    if let Some(workspace) = Workspace::load() {
        s.restore_workspace(workspace);
    } else {
        s.start_pane_shell(0, None);
    }
    s.load_session_catalog();
    while s.restore_next() {}
    s
}

/// A successful mutating command checkpoints the shared workspace; a write failure is
/// reported back instead of a false success.
fn checkpoint_after(s: &State, cmd: &str, response: &str) -> String {
    if READ_ONLY.contains(&cmd) {
        return response.to_string();
    }
    let Ok(value) = serde_json::from_str::<Value>(response) else {
        return response.to_string();
    };
    if value.get("ok").and_then(Value::as_bool) != Some(true) {
        return response.to_string();
    }
    match s.workspace_snapshot().save() {
        Ok(()) => response.to_string(),
        Err(err) => json!({
            "ok": false,
            "error": format!("the change applied but the workspace checkpoint failed: {err}"),
        })
        .to_string(),
    }
}

fn parse_command(line: &str) -> (String, Value) {
    let Ok(request) = serde_json::from_str::<Value>(line) else {
        return (String::new(), Value::Null);
    };
    (
        request
            .get("cmd")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        request.get("args").cloned().unwrap_or(Value::Null),
    )
}

fn serve(
    listener: ipc::Server,
    config: crate::config::Config,
    dir: PathBuf,
    wake: rune::Waker,
) -> i32 {
    let mut backend: Option<State> = None;
    // A broker restarting next to a live desktop trusts the stable private endpoint from
    // the start; a desktop that launches later proves itself through checkout.
    let mut desktop_ready = lock_held(&dir, "desktop.lock");
    loop {
        if let Some(s) = &mut backend {
            drain_terminals(s);
        }
        for request in listener.drain() {
            let (cmd, args) = parse_command(&request.line);
            if cmd == "server_status" {
                let _ = request.reply.send(
                    json!({
                        "ok": true,
                        "data": {
                            "running": true,
                            "pid": std::process::id(),
                            "desktop": lock_held(&dir, "desktop.lock"),
                            "socket": ipc::socket_path(),
                            "version": 1,
                        },
                    })
                    .to_string(),
                );
                continue;
            }
            if cmd == "server_stop" {
                if lock_held(&dir, "desktop.lock") {
                    let _ = request.reply.send(
                        json!({
                            "ok": false,
                            "error": "a Kern window is attached; close it or stop it first",
                        })
                        .to_string(),
                    );
                    continue;
                }
                if let Some(s) = backend.take()
                    && let Err(err) = s.workspace_snapshot().save()
                {
                    let _ = request.reply.send(
                        json!({
                            "ok": false,
                            "error": format!("the workspace checkpoint failed; not stopping: {err}"),
                        })
                        .to_string(),
                    );
                    backend = Some(s);
                    continue;
                }
                let _ = request.reply.send(
                    json!({ "ok": true, "data": { "message": "server stopped" } }).to_string(),
                );
                // The reply must reach the client before the process tears down the
                // listener threads; the socket writer confirms it, bounded.
                let _ = request.flushed.recv_timeout(Duration::from_secs(2));
                return 0;
            }
            if cmd == "server_checkout" {
                let response = checkout(&mut backend, &dir, &args);
                if response.1 {
                    desktop_ready = true;
                }
                let _ = request.reply.send(response.0);
                continue;
            }
            // A free lock means no live desktop, whatever was true before: forwarding is
            // disallowed until the next checkout.
            if !lock_held(&dir, "desktop.lock") {
                desktop_ready = false;
            }
            // While the windowless backend exists it owns every command, so a desktop
            // connecting mid-stream never races it; the handoff is checkout-only.
            if let Some(s) = &mut backend {
                let (response, _) = s.answer_ipc_with_motion(&request.line);
                let response = checkpoint_after(s, &cmd, &response);
                let _ = request.reply.send(response);
                while s.restore_next() {}
                settle(s, SETTLE);
                continue;
            }
            if lock_held(&dir, "desktop.lock") {
                if !desktop_ready {
                    let _ = request.reply.send(
                        json!({
                            "ok": false,
                            "error": "the desktop is still connecting; try again",
                        })
                        .to_string(),
                    );
                    continue;
                }
                match ipc::exchange(&desktop_socket(&dir), &request.line, DESKTOP_TIMEOUT) {
                    Ok(response) => {
                        let _ = request.reply.send(response);
                    }
                    Err(err) => {
                        // A failed RPC is surfaced, never re-executed locally: replaying a
                        // mutation the desktop may have applied would corrupt state.
                        let _ = request.reply.send(
                            json!({
                                "ok": false,
                                "error": format!("the desktop did not answer: {err}"),
                            })
                            .to_string(),
                        );
                    }
                }
                continue;
            }
            let s = backend.get_or_insert_with(|| {
                let mut s = create_backend(&config, wake.clone());
                settle(&mut s, SETTLE);
                if let Err(err) = s.workspace_snapshot().save() {
                    eprintln!("kern: server could not checkpoint the workspace: {err}");
                }
                s
            });
            let (response, _) = s.answer_ipc_with_motion(&request.line);
            let response = checkpoint_after(s, &cmd, &response);
            let _ = request.reply.send(response);
            while s.restore_next() {}
            settle(s, SETTLE);
        }
        let pending = backend.as_mut().is_some_and(|s| drain_terminals(s));
        if pending {
            std::thread::park_timeout(Duration::from_millis(2));
        } else {
            std::thread::park();
        }
    }
}

/// The workspace handoff: the desktop must hold the lease and the same config namespace —
/// mismatched `KERN_SOCKET`/`XDG` namespaces never exchange layouts. A live backend
/// checkpoints and is dropped before the reply so its attachments are released for the
/// desktop to take over. Returns the response plus whether the checkout succeeded.
fn checkout(backend: &mut Option<State>, dir: &Path, args: &Value) -> (String, bool) {
    let error = |message: String| (json!({ "ok": false, "error": message }).to_string(), false);
    if !lock_held(dir, "desktop.lock") {
        return error(String::from("no desktop holds the interactive lease"));
    }
    let claimed = args.get("dir").and_then(Value::as_str).unwrap_or_default();
    if claimed != dir.to_string_lossy() {
        return error(String::from("the desktop belongs to a different config namespace"));
    }
    if let Some(s) = backend.take() {
        let workspace = s.workspace_snapshot();
        if let Err(err) = workspace.save() {
            let response = error(format!("the workspace checkpoint failed: {err}"));
            *backend = Some(s);
            return response;
        }
        // Dropping here — before the reply — releases every host attachment, so the
        // desktop's restore can take them over; the shells themselves are never killed.
        drop(s);
        return (
            json!({ "ok": true, "data": { "workspace": workspace } }).to_string(),
            true,
        );
    }
    // No live backend: the shared checkpoint on disk is the state of the world. A missing
    // file is a fresh start; a corrupt one is an error, never silently overwritten.
    let Some(path) = Workspace::path() else {
        return (json!({ "ok": true, "data": { "workspace": null } }).to_string(), true);
    };
    match std::fs::read(&path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            (json!({ "ok": true, "data": { "workspace": null } }).to_string(), true)
        }
        Err(err) => error(format!("could not read the workspace: {err}")),
        Ok(bytes) => match serde_json::from_slice::<Workspace>(&bytes) {
            Ok(workspace) => (
                json!({ "ok": true, "data": { "workspace": workspace } }).to_string(),
                true,
            ),
            Err(err) => error(format!("the workspace file is invalid: {err}")),
        },
    }
}
