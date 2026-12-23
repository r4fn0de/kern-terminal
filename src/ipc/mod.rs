//! Local control socket: the `kern` CLI talks to the running app over a Unix
//! socket. Requests and responses are one JSON object per line.

pub(crate) mod server;

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};

use rune::Waker;
use serde_json::{Value, json};

/// `$KERN_SOCKET`, else `$XDG_CONFIG_HOME/kern/kern.sock` / `~/.config/kern/kern.sock`.
pub fn socket_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("KERN_SOCKET") {
        return Some(PathBuf::from(path));
    }
    crate::plugins::manifest::config_dir().map(|dir| dir.join("kern.sock"))
}

/// One request handed from the socket threads to the UI thread. `flushed` fires once the
/// response bytes have been written back to this client: a shutdown path that must not
/// tear down the process mid-reply waits on it, bounded.
pub struct Request {
    pub(crate) line: String,
    pub(crate) reply: Sender<String>,
    pub(crate) flushed: Receiver<()>,
}

/// The app side of the socket: a listener thread forwards requests and wakes the app.
/// An optional exclusion `guard` (a locked file) is held for the server's lifetime and
/// released only after the socket is unlinked. `socket_id` is the bound socket's dev/ino,
/// so drop never removes a replacement socket someone else created at the same path.
pub struct Server {
    path: PathBuf,
    rx: Receiver<Request>,
    socket_id: Option<(u64, u64)>,
    _guard: Option<std::fs::File>,
}

#[cfg(unix)]
fn dev_ino(path: &std::path::Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    std::fs::symlink_metadata(path)
        .ok()
        .map(|meta| (meta.dev(), meta.ino()))
}

/// An open directory fd for the socket's parent, used so every reclaim/chmod operation
/// resolves only the basename inside that one directory instead of re-walking the full
/// path (and any symlink planted in a shared parent) after each check.
#[cfg(unix)]
fn socket_dir_fd(path: &std::path::Path) -> Option<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    std::fs::File::options()
        .read(true)
        .custom_flags(libc::O_DIRECTORY)
        .open(parent)
        .ok()
}

/// The socket's basename as a NUL-terminated C string for the `*at` calls above.
#[cfg(unix)]
fn socket_base_cstring(path: &std::path::Path) -> Option<std::ffi::CString> {
    use std::os::unix::ffi::OsStrExt;
    path.file_name()
        .and_then(|name| std::ffi::CString::new(name.as_bytes()).ok())
}

impl Server {
    pub fn start(waker: Waker) -> std::io::Result<Server> {
        let path = socket_path().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::NotFound, "no home directory")
        })?;
        Server::start_at(path, waker)
    }

    pub(crate) fn start_at(path: PathBuf, waker: Waker) -> std::io::Result<Server> {
        Server::bind(path, waker, None)
    }

    /// Binds the control socket while holding `guard` (an already-locked exclusion file)
    /// for the server's whole lifetime: the lock is released only after the socket is
    /// unlinked, so a stop/start pair never leaves a stale socket behind.
    pub(crate) fn start_locked(
        path: PathBuf,
        waker: Waker,
        guard: std::fs::File,
    ) -> std::io::Result<Server> {
        Server::bind(path, waker, Some(guard))
    }

    fn bind(path: PathBuf, waker: Waker, guard: Option<std::fs::File>) -> std::io::Result<Server> {
        // The default config-home parent is private; a custom $KERN_SOCKET parent (e.g.
        // /tmp) is preexisting and shared, so it is never chmodded here.
        let default_parent = crate::plugins::manifest::config_dir();
        if let Some(parent) = path.parent()
            && default_parent.as_deref() == Some(parent)
        {
            crate::platform::fsutil::ensure_private_dir(parent)?;
        }
        // Reclaim and chmod operate relative to a directory fd for the socket's parent:
        // the basename is resolved inside that one directory instead of re-walking the
        // full path after every check, so an attacker who can write a shared parent can
        // no longer redirect the operations through a swapped full path.
        let dir_fd = socket_dir_fd(&path);
        let base_name = socket_base_cstring(&path);
        // A crashed owner leaves its socket behind. Reclaim it only when it is a plain
        // socket (never a regular file or a symlink) and a connect is actively refused —
        // a live owner keeps the socket and this instance runs without one.
        if let (Some(dir), Some(name)) = (&dir_fd, base_name.as_deref()) {
            // SAFETY: `libc::stat` contains only plain integer fields, valid when zeroed.
            let mut st: libc::stat = unsafe { std::mem::zeroed() };
            // SAFETY: `st` is valid writable memory for one `stat` record and `name` is a
            // NUL-terminated basename; `AT_SYMLINK_NOFOLLOW` makes this an lstat relative
            // to the already-open parent directory fd.
            let entry_kind = (unsafe {
                libc::fstatat(
                    dir.as_raw_fd(),
                    name.as_ptr(),
                    &mut st,
                    libc::AT_SYMLINK_NOFOLLOW,
                )
            } == 0)
                .then_some(st.st_mode & libc::S_IFMT);
            match entry_kind {
                Some(libc::S_IFSOCK) => {
                    // Live, permission-denied, or anything unexpected: never delete.
                    let stale = matches!(
                        UnixStream::connect(&path),
                        Err(err) if err.kind() == std::io::ErrorKind::ConnectionRefused
                    );
                    if stale {
                        // SAFETY: `name` is a NUL-terminated basename inside the open
                        // parent directory fd; unlinkat removes exactly that entry.
                        if unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), 0) } != 0 {
                            return Err(std::io::Error::last_os_error());
                        }
                    }
                }
                Some(libc::S_IFLNK | libc::S_IFREG) => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::AlreadyExists,
                        format!(
                            "{} exists and is not a socket; refusing to remove it",
                            path.display()
                        ),
                    ));
                }
                // Missing, or anything else exotic: leave it to bind below.
                _ => {}
            }
        }
        let listener = UnixListener::bind(&path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // The socket accepts writes to the user's shell: owner-only. The chmod stays
            // dirfd-relative so the basename is resolved inside the opened parent, never
            // through a swapped full path.
            match (&dir_fd, base_name.as_deref()) {
                (Some(dir), Some(name)) => {
                    // SAFETY: `name` is a NUL-terminated basename inside the open parent
                    // directory fd and 0o600 only restricts access to the owner.
                    if unsafe { libc::fchmodat(dir.as_raw_fd(), name.as_ptr(), 0o600, 0) } != 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                }
                // No usable directory fd (unusual parent): the old path-based chmod,
                // accepting the small residual race rather than skipping the hardening.
                _ => {
                    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
                }
            }
        }
        let socket_id = dev_ino(&path);
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let tx = tx.clone();
                let waker = waker.clone();
                std::thread::spawn(move || serve_client(stream, tx, waker));
            }
        });
        Ok(Server {
            path,
            rx,
            socket_id,
            _guard: guard,
        })
    }

    /// Requests received since the last drain. Each one answers through `Request::reply`.
    pub fn drain(&self) -> Vec<Request> {
        self.rx.try_iter().collect()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // Only the socket this server bound: a replacement at the same path (different
        // dev/ino) belongs to someone else. The guard file releases after this, so a new
        // owner can only take the lock once the path is already gone.
        let still_mine = self
            .socket_id
            .is_some_and(|mine| dev_ino(&self.path) == Some(mine));
        if still_mine {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn serve_client(stream: UnixStream, tx: Sender<Request>, waker: Waker) {
    let reader = match stream.try_clone() {
        Ok(reader) => BufReader::new(reader),
        Err(_) => return,
    };
    let mut writer = stream;
    for line in reader.lines() {
        let Ok(line) = line else {
            break;
        };
        if line.trim().is_empty() {
            continue;
        }
        let (reply, answer) = channel();
        let (flushed_tx, flushed) = channel();
        if tx
            .send(Request {
                line,
                reply,
                flushed,
            })
            .is_err()
        {
            break;
        }
        waker();
        let Ok(response) = answer.recv() else {
            break;
        };
        if writeln!(writer, "{response}")
            .and_then(|_| writer.flush())
            .is_err()
        {
            break;
        }
        let _ = flushed_tx.send(());
    }
}

/// Sends one request to the running app and returns its `data`, or the app's error.
pub fn call(command: &str, args: &Value) -> Result<Value, String> {
    let path = socket_path().ok_or("no socket path")?;
    call_at(&path, command, args)
}

/// One bounded request/response round-trip against a control socket: connect, write one
/// line, read exactly one response line with read/write timeouts. Oversized or truncated
/// frames are clean errors, never unbounded reads.
pub(crate) fn exchange(
    path: &std::path::Path,
    line: &str,
    timeout: std::time::Duration,
) -> std::io::Result<String> {
    const MAX_FRAME: u64 = 16 * 1024 * 1024;
    let mut stream = UnixStream::connect(path)?;
    stream.set_write_timeout(Some(timeout))?;
    stream.set_read_timeout(Some(timeout))?;
    stream.write_all(line.as_bytes())?;
    stream.write_all(b"\n")?;
    stream.flush()?;
    let mut reader = BufReader::new(stream).take(MAX_FRAME + 1);
    let mut response = String::new();
    let bytes = reader.read_line(&mut response)?;
    if bytes == 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "peer closed without answering",
        ));
    }
    if bytes as u64 > MAX_FRAME || !response.ends_with('\n') {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "oversized or truncated response",
        ));
    }
    Ok(response)
}

fn call_at(path: &std::path::Path, command: &str, args: &Value) -> Result<Value, String> {
    let line = json!({ "cmd": command, "args": args }).to_string();
    let response = exchange(path, &line, std::time::Duration::from_secs(10))
        .map_err(|err| format!("kern is not running on {}: {err}", path.display()))?;
    let value: Value =
        serde_json::from_str(&response).map_err(|err| format!("bad response from kern: {err}"))?;
    match value.get("ok").and_then(Value::as_bool) {
        Some(true) => Ok(value.get("data").cloned().unwrap_or(Value::Null)),
        _ => Err(value
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("kern rejected the request")
            .to_string()),
    }
}

const USAGE: &str = "\
kern <command> [options]

Control the running Kern terminal:
  list                       panes and tabs
  split                      split the focused pane
  new-tab                    open a tab
  acp <agent>                open the native chat (omp, pi, codex, claude) in a pane
  close [pane]               close a pane (--force when a command runs)
  focus <pane>               focus a pane
  send [text...]             write text to a pane (stdin when omitted)
  capture [pane]             print a pane's visible screen
  zoom [pane]                maximize or restore a pane
  resize <delta>             grow (+) or shrink (-) a pane
  balance                    give every pane in the tab the same width
  resume [pane]              run a pane's saved resume command (resume_trust)
  blocks [pane]              list command blocks with exit codes and row ranges
  block <id> [pane]          print the output of one command block
  workspace save <name>      save the current tabs and panes under a name
  workspace open <name>      replace the window with a named workspace
  workspace list             list saved workspaces
  sessions                   persistent sessions, even when Kern is closed
  detach [pane]              close a pane but keep its session running
  attach <id>                attach a pane to a running session
  skill                      print the agent skill for driving Kern
  server start|stop|status   manage the local Kern server daemon

Options:
  -p, --pane <n>   target pane (default: $KERN_SESSION_ID, then $KERN_PANE, then focus)
  --json           print the raw JSON response
  --force          close even when a command is running

Control commands need the app on $KERN_SOCKET; sessions, skill and help work offline.";

/// Runs the CLI when the arguments name a control command. Returns the process exit code,
/// or `None` when this is a normal app launch.
pub fn maybe_run_cli() -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args.first()?.as_str();
    if !matches!(
        command,
        "list"
            | "ls"
            | "split"
            | "new-tab"
            | "acp"
            | "close"
            | "focus"
            | "send"
            | "capture"
            | "zoom"
            | "resize"
            | "balance"
            | "resume"
            | "blocks"
            | "block"
            | "skill"
            | "sessions"
            | "detach"
            | "attach"
            | "workspace"
            | "server"
            | "help"
    ) {
        return None;
    }
    Some(run_cli(command, &args[1..]))
}

fn run_cli(command: &str, args: &[String]) -> i32 {
    if command == "skill" {
        print!("{}", include_str!("../../skills/kern/SKILL.md"));
        return 0;
    }
    if command == "help" {
        println!("{USAGE}");
        return 0;
    }
    if command == "workspace" {
        return run_workspace(args);
    }
    if command == "server" {
        return crate::ipc::server::cli(args);
    }
    if command == "sessions" {
        let mut json_out = false;
        for arg in args {
            match arg.as_str() {
                "--json" => json_out = true,
                "-h" | "--help" => {
                    println!("{USAGE}");
                    return 0;
                }
                other => {
                    eprintln!("kern: unknown argument {other}\n\n{USAGE}");
                    return 2;
                }
            }
        }
        return run_sessions(json_out);
    }
    let mut json_out = false;
    let mut force = false;
    let mut pane: Option<usize> = None;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json_out = true,
            "--force" => force = true,
            "-p" | "--pane" => {
                i += 1;
                match args.get(i).and_then(|value| value.parse().ok()) {
                    Some(value) => pane = Some(value),
                    None => {
                        eprintln!("kern: --pane needs a number");
                        return 2;
                    }
                }
            }
            "-h" | "--help" => {
                println!("{USAGE}");
                return 0;
            }
            other if other.starts_with('-') && other != "-" => {
                eprintln!("kern: unknown option {other}\n\n{USAGE}");
                return 2;
            }
            other => positional.push(other.to_string()),
        }
        i += 1;
    }
    // Pane targeting precedence: explicit -p, then the command's positional pane, then the
    // stable $KERN_SESSION_ID of the shell this runs in, then legacy positional $KERN_PANE.
    // The id survives reorders, splits, and restores; pane numbers do not.
    let env_pane = std::env::var("KERN_PANE")
        .ok()
        .and_then(|value| value.parse::<usize>().ok());
    let env_session = std::env::var("KERN_SESSION_ID")
        .ok()
        .filter(|id| crate::persistence::valid_id(id));
    // An explicit positional pane that is not a number is a usage error: silently falling
    // back to the environment would target the wrong pane (`close nope` must never close
    // the caller's own pane).
    let target = |positional_index: Option<usize>| -> Result<Value, String> {
        let positional_pane = match positional_index.and_then(|index| positional.get(index)) {
            Some(value) => match value.parse::<usize>() {
                Ok(number) => Some(number),
                Err(_) => return Err(format!("invalid pane number: {value}")),
            },
            None => None,
        };
        let mut map = serde_json::Map::new();
        if let Some(number) = pane.or(positional_pane) {
            map.insert(String::from("pane"), json!(number));
        } else if let Some(id) = &env_session {
            map.insert(String::from("session_id"), json!(id));
        } else if let Some(number) = env_pane {
            map.insert(String::from("pane"), json!(number));
        }
        Ok(Value::Object(map))
    };

    let build = || -> Result<(&str, Value), String> {
        let request = match command {
            "list" | "ls" => ("list", json!({})),
            "split" => ("split", json!({})),
            "new-tab" => ("new_tab", json!({})),
            "acp" => {
                let Some(agent) = positional.first() else {
                    return Err(String::from("acp needs an agent: omp, pi, codex or claude"));
                };
                let mut args = target(None)?;
                args["agent"] = json!(agent);
                ("acp", args)
            }
            "close" => {
                let mut args = target(Some(0))?;
                args["force"] = json!(force);
                ("close", args)
            }
            "focus" => {
                let Some(target) = positional
                    .first()
                    .and_then(|value| value.parse::<usize>().ok())
                else {
                    return Err(String::from("focus needs a pane number"));
                };
                ("focus", json!({ "pane": target }))
            }
            "send" => {
                // Text is never a pane index: send only targets through -p or the environment.
                let text = if positional.is_empty() {
                    let mut text = String::new();
                    if std::io::Read::read_to_string(&mut std::io::stdin(), &mut text).is_err() {
                        return Err(String::from("could not read stdin"));
                    }
                    text
                } else {
                    positional.join(" ")
                };
                let mut args = target(None)?;
                args["text"] = json!(text);
                ("send", args)
            }
            "capture" => ("capture", target(Some(0))?),
            "zoom" => ("zoom", target(Some(0))?),
            "resize" => {
                let Some(delta) = positional
                    .first()
                    .and_then(|value| value.parse::<f32>().ok())
                else {
                    return Err(String::from("resize needs a number, e.g. +0.15 or -0.15"));
                };
                let mut args = target(None)?;
                args["delta"] = json!(delta);
                ("resize", args)
            }
            "balance" => ("balance", json!({})),
            "resume" => ("resume", target(Some(0))?),
            "blocks" => ("blocks", target(Some(0))?),
            "block" => {
                let Some(id) = positional
                    .first()
                    .and_then(|value| value.parse::<usize>().ok())
                else {
                    return Err(String::from("block needs a block id"));
                };
                let mut args = target(Some(1))?;
                args["id"] = json!(id);
                ("block", args)
            }
            "detach" => {
                if positional.len() > 1 {
                    return Err(String::from("detach takes at most one pane"));
                }
                ("detach", target(Some(0))?)
            }
            "attach" => {
                let Some(id) = positional.first() else {
                    return Err(String::from("attach needs a session id"));
                };
                if positional.len() > 1 {
                    return Err(String::from("attach takes exactly one session id"));
                }
                preflight_attach(id)?;
                ("attach", json!({ "session_id": id }))
            }
            _ => return Err(String::from("unknown command")),
        };
        Ok(request)
    };
    let request = match build() {
        Ok(request) => request,
        Err(message) => {
            if json_out {
                println!("{}", json!({ "ok": false, "error": message }));
            } else {
                eprintln!("kern: {message}");
            }
            return 2;
        }
    };

    match call(request.0, &request.1) {
        Ok(data) => {
            // Attaching is asynchronous: the answer only means the pane opened. Verify the
            // connection actually established before printing anything success-shaped.
            if command == "attach"
                && let Some(id) = positional.first()
            {
                return match verify_attach(id) {
                    Ok(()) => {
                        if json_out {
                            println!("{data}");
                        } else {
                            println!("attached to session {id}");
                        }
                        0
                    }
                    Err(message) => {
                        if json_out {
                            println!("{}", json!({ "ok": false, "error": message }));
                        } else {
                            eprintln!("kern: {message}");
                        }
                        1
                    }
                };
            }
            if json_out {
                println!("{data}");
            } else {
                print_human(command, &data);
            }
            0
        }
        Err(err) => {
            if json_out {
                println!("{}", json!({ "ok": false, "error": err }));
            } else {
                eprintln!("kern: {err}");
            }
            1
        }
    }
}

/// `kern workspace save <name> | open <name> | list`.
fn run_workspace(args: &[String]) -> i32 {
    let mut json_out = false;
    let mut positional: Vec<&str> = Vec::new();
    for arg in args {
        match arg.as_str() {
            "--json" => json_out = true,
            "-h" | "--help" => {
                println!("{USAGE}");
                return 0;
            }
            other if other.starts_with('-') => {
                eprintln!("kern: unknown option {other}\n\n{USAGE}");
                return 2;
            }
            other => positional.push(other),
        }
    }
    let result = match positional.as_slice() {
        ["list"] => Ok(json!({ "workspaces": crate::app::workspace::Workspace::list_named() })),
        ["save", name] => {
            let name = (*name).to_string();
            call("workspace_save", &json!({ "name": name }))
        }
        ["open", name] => {
            let name = (*name).to_string();
            call("workspace_open", &json!({ "name": name }))
        }
        _ => Err(String::from(
            "usage: kern workspace save <name> | open <name> | list",
        )),
    };
    match result {
        Ok(data) => {
            if json_out {
                println!("{data}");
            } else if let Some(workspaces) = data.get("workspaces").and_then(Value::as_array) {
                if workspaces.is_empty() {
                    println!("no saved workspaces");
                } else {
                    for name in workspaces {
                        println!("{}", name.as_str().unwrap_or(""));
                    }
                }
            } else if let Some(message) = data.get("message").and_then(Value::as_str) {
                println!("{message}");
            }
            0
        }
        Err(err) => {
            if json_out {
                println!("{}", json!({ "ok": false, "error": err }));
            } else {
                eprintln!("kern: {err}");
            }
            1
        }
    }
}

/// `kern sessions`: the host scan needs no running app at all.
fn run_sessions(json_out: bool) -> i32 {
    match crate::persistence::sessions() {
        Ok(sessions) => {
            if json_out {
                println!("{}", json!({ "sessions": sessions }));
            } else if sessions.is_empty() {
                println!("no persistent sessions");
            } else {
                for info in &sessions {
                    println!(
                        "{}  pid {}  {}  {}  {}",
                        info.id,
                        info.pid,
                        if info.attached {
                            "attached"
                        } else {
                            "detached"
                        },
                        strip_control(&info.title),
                        info.cwd.as_deref().map(strip_control).unwrap_or_default(),
                    );
                }
            }
            0
        }
        Err(err) => {
            eprintln!("kern: could not list sessions: {err}");
            1
        }
    }
}

/// Polls the running app until the attach either connects or fails, bounded at six
/// seconds. Anything else — still connecting — is a failure of this command.
fn verify_attach(id: &str) -> Result<(), String> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
    loop {
        std::thread::sleep(std::time::Duration::from_millis(20));
        let status = call("list", &json!({})).ok().and_then(|data| {
            data.get("panes")?
                .as_array()?
                .iter()
                .find(|pane| pane.get("session_id").and_then(Value::as_str) == Some(id))
                .map(|pane| {
                    (
                        pane.get("connected")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                        pane.get("connecting")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                    )
                })
        });
        match status {
            Some((true, _)) => return Ok(()),
            Some((false, false)) => return Err(format!("session {id} failed to connect")),
            _ => {
                if std::time::Instant::now() >= deadline {
                    return Err(format!("timed out connecting to session {id}"));
                }
            }
        }
    }
}

/// Terminal output is untrusted text: control characters never reach the user's terminal.
fn strip_control(text: &str) -> String {
    text.chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect()
}

/// Pre-validates an attach target in the CLI process: nonexistent or foreign-attached
/// sessions fail before the app is even asked, so a bogus id can never produce a shell.
fn preflight_attach(id: &str) -> Result<(), String> {
    if !crate::persistence::valid_id(id) {
        return Err(String::from("invalid session id"));
    }
    let dir = crate::persistence::session_dir().map_err(|err| err.to_string())?;
    let info = crate::persistence::client::query_info_in(&dir, id)
        .map_err(|err| format!("session {id} is not running: {err}"))?;
    if info.attached {
        // Attached somewhere — but a pane of this very window may be the owner, in which
        // case attach simply selects it.
        let list = call("list", &json!({})).map_err(|err| err.to_string())?;
        let already_open = list["panes"].as_array().is_some_and(|panes| {
            panes.iter().any(|pane| {
                pane["session_id"].as_str() == Some(id)
                    && (pane["connected"].as_bool() == Some(true)
                        || pane["connecting"].as_bool() == Some(true))
            })
        });
        if !already_open {
            return Err(format!("session {id} is attached elsewhere"));
        }
    }
    Ok(())
}

fn print_human(command: &str, data: &Value) {
    match command {
        "list" | "ls" => {
            if let Some(tabs) = data.get("tabs").and_then(Value::as_array) {
                for tab in tabs {
                    let active = tab.get("active").and_then(Value::as_bool).unwrap_or(false);
                    println!(
                        "{} tab {}  {}",
                        if active { "*" } else { " " },
                        tab.get("id").and_then(Value::as_u64).unwrap_or(0),
                        tab.get("title").and_then(Value::as_str).unwrap_or("")
                    );
                }
            }
            if let Some(panes) = data.get("panes").and_then(Value::as_array) {
                for pane in panes {
                    let active = pane.get("active").and_then(Value::as_bool).unwrap_or(false);
                    let zoomed = pane.get("zoomed").and_then(Value::as_bool).unwrap_or(false);
                    println!(
                        "{} pane {}  tab {}  {}{}  {}",
                        if active { "*" } else { " " },
                        pane.get("id").and_then(Value::as_u64).unwrap_or(0),
                        pane.get("tab").and_then(Value::as_u64).unwrap_or(0),
                        pane.get("title").and_then(Value::as_str).unwrap_or(""),
                        if zoomed { " [zoomed]" } else { "" },
                        pane.get("cwd").and_then(Value::as_str).unwrap_or("")
                    );
                    if let Some(id) = pane.get("session_id").and_then(Value::as_str) {
                        let state = if pane
                            .get("connected")
                            .and_then(Value::as_bool)
                            .unwrap_or(false)
                        {
                            "persistent"
                        } else if pane
                            .get("connecting")
                            .and_then(Value::as_bool)
                            .unwrap_or(false)
                        {
                            "connecting"
                        } else {
                            "disconnected"
                        };
                        println!("   session {id}  {state}");
                    }
                }
            }
        }
        "capture" => {
            if let Some(text) = data.get("text").and_then(Value::as_str) {
                println!("{text}");
            }
        }
        _ => {
            if let Some(message) = data.get("message").and_then(Value::as_str) {
                println!("{message}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_round_trips_over_the_socket() {
        let dir = std::env::temp_dir().join(format!("kern-ipc-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("kern.sock");
        let waker: Waker = std::sync::Arc::new(|| {});
        let server = Server::start_at(path.clone(), waker).unwrap();

        let client_path = path.clone();
        let client = std::thread::spawn(move || call_at(&client_path, "list", &json!({})));
        let request = loop {
            if let Some(request) = server.drain().pop() {
                break request;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        assert!(request.line.contains("\"list\""));
        request
            .reply
            .send(json!({ "ok": true, "data": { "panes": [] } }).to_string())
            .unwrap();
        let answer = client.join().unwrap().unwrap();
        assert_eq!(answer["panes"], json!([]));

        drop(server);
        assert!(!path.exists(), "the socket is removed on drop");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
