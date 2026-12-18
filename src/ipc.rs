//! Local control socket: the `kern-terminal` CLI talks to the running app over a Unix
//! socket. Requests and responses are one JSON object per line.

use std::io::{BufRead, BufReader, Write};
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

/// One request handed from the socket threads to the UI thread.
pub struct Request {
    pub(crate) line: String,
    pub(crate) reply: Sender<String>,
}

/// The app side of the socket: a listener thread forwards requests and wakes the app.
pub struct Server {
    path: PathBuf,
    rx: Receiver<Request>,
}

impl Server {
    pub fn start(waker: Waker) -> std::io::Result<Server> {
        let path = socket_path().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::NotFound, "no home directory")
        })?;
        Server::start_at(path, waker)
    }

    fn start_at(path: PathBuf, waker: Waker) -> std::io::Result<Server> {
        if let Some(parent) = path.parent() {
            crate::fsutil::ensure_private_dir(parent)?;
        }
        // A crashed app leaves its socket behind. Reclaim it only when nothing answers:
        // a live app keeps the socket and this instance runs without one.
        if path.exists() && UnixStream::connect(&path).is_err() {
            let _ = std::fs::remove_file(&path);
        }
        let listener = UnixListener::bind(&path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // The socket accepts writes to the user's shell: owner-only.
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        }
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let tx = tx.clone();
                let waker = waker.clone();
                std::thread::spawn(move || serve_client(stream, tx, waker));
            }
        });
        Ok(Server { path, rx })
    }

    /// Requests received since the last drain. Each one answers through `Request::reply`.
    pub fn drain(&self) -> Vec<Request> {
        self.rx.try_iter().collect()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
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
        if tx.send(Request { line, reply }).is_err() {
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
    }
}

/// Sends one request to the running app and returns its `data`, or the app's error.
pub fn call(command: &str, args: &Value) -> Result<Value, String> {
    let path = socket_path().ok_or("no socket path")?;
    call_at(&path, command, args)
}

fn call_at(path: &std::path::Path, command: &str, args: &Value) -> Result<Value, String> {
    let mut stream = UnixStream::connect(path)
        .map_err(|err| format!("kern is not running on {}: {err}", path.display()))?;
    let line = json!({ "cmd": command, "args": args }).to_string();
    writeln!(stream, "{line}").map_err(|err| err.to_string())?;
    stream.flush().map_err(|err| err.to_string())?;
    let mut reader = BufReader::new(stream);
    let mut response = String::new();
    reader
        .read_line(&mut response)
        .map_err(|err| err.to_string())?;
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
kern-terminal <command> [options]

Control the running Kern terminal:
  list                       panes and tabs
  split                      split the focused pane
  new-tab                    open a tab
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
  skill                      print the agent skill for driving Kern

Options:
  -p, --pane <n>   target pane (default: $KERN_PANE, then the focused pane)
  --json           print the raw JSON response
  --force          close even when a command is running

The app must be running; it listens on $KERN_SOCKET.";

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
            | "help"
    ) {
        return None;
    }
    Some(run_cli(command, &args[1..]))
}

fn run_cli(command: &str, args: &[String]) -> i32 {
    if command == "skill" {
        print!("{}", include_str!("../skills/kern/SKILL.md"));
        return 0;
    }
    if command == "help" {
        println!("{USAGE}");
        return 0;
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
    if pane.is_none() {
        pane = std::env::var("KERN_PANE")
            .ok()
            .and_then(|value| value.parse().ok());
    }

    let request = match command {
        "list" | "ls" => ("list", json!({})),
        "split" => ("split", json!({})),
        "new-tab" => ("new_tab", json!({})),
        "close" => ("close", json!({ "pane": pane, "force": force })),
        "focus" => {
            let Some(target) = positional
                .first()
                .and_then(|value| value.parse::<usize>().ok())
            else {
                eprintln!("kern: focus needs a pane number");
                return 2;
            };
            ("focus", json!({ "pane": target }))
        }
        "send" => {
            let text = if positional.is_empty() {
                let mut text = String::new();
                if std::io::Read::read_to_string(&mut std::io::stdin(), &mut text).is_err() {
                    eprintln!("kern: could not read stdin");
                    return 1;
                }
                text
            } else {
                positional.join(" ")
            };
            ("send", json!({ "pane": pane, "text": text }))
        }
        "capture" => ("capture", json!({ "pane": pane })),
        "zoom" => ("zoom", json!({ "pane": pane })),
        "resize" => {
            let Some(delta) = positional
                .first()
                .and_then(|value| value.parse::<f32>().ok())
            else {
                eprintln!("kern: resize needs a number, e.g. +0.15 or -0.15");
                return 2;
            };
            ("resize", json!({ "pane": pane, "delta": delta }))
        }
        "balance" => ("balance", json!({})),
        "resume" => ("resume", json!({ "pane": pane })),
        "blocks" => ("blocks", json!({ "pane": pane })),
        "block" => {
            let Some(id) = positional
                .first()
                .and_then(|value| value.parse::<usize>().ok())
            else {
                eprintln!("kern: block needs a block id");
                return 2;
            };
            ("block", json!({ "pane": pane, "id": id }))
        }
        _ => return 2,
    };

    match call(request.0, &request.1) {
        Ok(data) => {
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
