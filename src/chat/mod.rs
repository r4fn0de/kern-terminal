//! The native agent chat: an ACP agent (Agent Client Protocol, JSON-RPC over
//! stdio) driven in-process and drawn in the terminal's frame instead of the agent's
//! own TUI. The protocol side lives here; the view is `ui::chat::agent_chat`.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, sync_channel};

use rune::Waker;
use serde_json::{Value, json};

use crate::ui::terminal::app_icon::AppKind;

/// Longest line accepted from the agent's stdout; longer lines are drained and dropped.
const MAX_LINE_BYTES: usize = 1024 * 1024;

/// Lines buffered between the reader thread and the UI poll.
const MAX_QUEUED_LINES: usize = 256;

enum LineRead {
    Line,
    Oversize,
    Eof,
}

/// Reads one newline-terminated line (without the newline) into `buf`, bounded to
/// `MAX_LINE_BYTES`. An over-long line is consumed to its end and reported as
/// `Oversize` rather than accumulated.
fn read_bounded_line(reader: &mut impl BufRead, buf: &mut Vec<u8>) -> std::io::Result<LineRead> {
    let mut oversize = false;
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok(if oversize {
                LineRead::Oversize
            } else if buf.is_empty() {
                LineRead::Eof
            } else {
                LineRead::Line
            });
        }
        let newline = available.iter().position(|&b| b == b'\n');
        let chunk_len = newline.unwrap_or(available.len());
        if !oversize {
            if buf.len() + chunk_len > MAX_LINE_BYTES {
                oversize = true;
                buf.clear();
            } else {
                buf.extend_from_slice(&available[..chunk_len]);
            }
        }
        reader.consume(chunk_len + usize::from(newline.is_some()));
        if newline.is_some() {
            return Ok(if oversize {
                LineRead::Oversize
            } else {
                LineRead::Line
            });
        }
    }
}

/// The ACP entry of an agent, when it has one: the native chat is offered only then.
/// Agents without a built-in ACP mode run through their published adapter on `npx`
/// (the first run installs it), the same way other agent terminals do.
pub(crate) fn acp_command(kind: AppKind) -> Option<(&'static str, &'static [&'static str])> {
    match kind {
        AppKind::Omp => Some(("omp", &["acp"])),
        AppKind::Pi => Some(("npx", &["-y", "pi-acp"])),
        AppKind::Codex => Some(("npx", &["-y", "@agentclientprotocol/codex-acp"])),
        AppKind::ClaudeCode => Some(("npx", &["-y", "@zed-industries/claude-code-acp"])),
        _ => None,
    }
}

/// The agent named on the command line (`kern acp codex`), when it has an ACP entry.
pub(crate) fn acp_kind(name: &str) -> Option<AppKind> {
    match name {
        "omp" => Some(AppKind::Omp),
        "pi" => Some(AppKind::Pi),
        "codex" => Some(AppKind::Codex),
        "claude" | "claude-code" => Some(AppKind::ClaudeCode),
        _ => None,
    }
}

/// One transcript entry, styled by role in the view.
pub(crate) struct ChatEntry {
    pub(crate) text: String,
    /// `agent`, `user`, `status`, `note`, `thought`, `tool` or `permission`.
    pub(crate) role: &'static str,
    /// For status and tool: `neutral`, `info`, `success`, `warning` or `danger`.
    pub(crate) tone: &'static str,
    /// For status and tool: the pill text; empty hides it.
    pub(crate) badge: String,
    /// For tool: `read`, `edit`, `execute`, `search`, `think`, `fetch` or `other`.
    pub(crate) kind: &'static str,
    /// For tool: a short second line (command, path or first output line).
    pub(crate) detail: String,
    /// A live streamed entry: the view draws a trailing caret.
    pub(crate) streaming: bool,
}

impl ChatEntry {
    fn new(text: impl Into<String>, role: &'static str) -> Self {
        Self {
            text: text.into(),
            role,
            tone: "neutral",
            badge: String::new(),
            kind: "other",
            detail: String::new(),
            streaming: false,
        }
    }

    fn status(text: impl Into<String>, tone: &'static str, badge: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            role: "status",
            tone,
            badge: badge.into(),
            streaming: false,
            ..Self::new("", "status")
        }
    }
}

/// One choice in an agent's permission request.
pub(crate) struct PermissionOption {
    pub(crate) name: String,
    option_id: Value,
    pub(crate) kind: &'static str,
}

/// A tool the agent waits for the user to allow or refuse.
pub(crate) struct PendingPermission {
    id: Value,
    pub(crate) options: Vec<PermissionOption>,
}

/// One selectable agent setting (model, thinking effort, mode) from ACP's
/// `configOptions` (or the older `models` list).
pub(crate) struct ChatOption {
    pub(crate) id: String,
    pub(crate) name: String,
    /// ACP category: `model`, `thought_level`, `mode` or empty.
    pub(crate) category: String,
    pub(crate) current: String,
    /// The choices in the agent's order.
    pub(crate) values: Vec<ChatValue>,
    /// Came from the legacy `models` list: set with `session/set_model`.
    pub(crate) legacy_model: bool,
}

/// One value of a [`ChatOption`].
pub(crate) struct ChatValue {
    pub(crate) value: String,
    pub(crate) label: String,
    /// The ACP option group it was listed under (a provider, for models).
    pub(crate) group: Option<String>,
}

impl ChatValue {
    pub(crate) fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            group: None,
        }
    }

    /// The ACP group, else the prefix of a `provider/model` id.
    pub(crate) fn provider(&self) -> Option<&str> {
        self.group.as_deref().or_else(|| {
            self.value
                .split_once('/')
                .map(|(provider, _)| provider)
                .filter(|provider| !provider.is_empty())
        })
    }

    /// The label without the `provider/` the picker already shows as a heading.
    pub(crate) fn short_label(&self) -> &str {
        self.provider()
            .and_then(|provider| {
                let head = self.label.get(..provider.len())?;
                let rest = self.label.get(provider.len()..)?.strip_prefix('/')?;
                head.eq_ignore_ascii_case(provider).then_some(rest)
            })
            .unwrap_or(&self.label)
    }
}

impl ChatOption {
    pub(crate) fn current_label(&self) -> String {
        self.values
            .iter()
            .find(|choice| choice.value == self.current)
            .map(|choice| choice.short_label().to_string())
            .unwrap_or_else(|| self.current.clone())
    }
}

fn collect_select_options(options: &Value, group: Option<&str>, out: &mut Vec<ChatValue>) {
    for entry in options.as_array().into_iter().flatten() {
        if let Some(value) = entry.get("value").and_then(Value::as_str) {
            let label = entry.get("name").and_then(Value::as_str).unwrap_or(value);
            out.push(ChatValue {
                group: group.map(str::to_string),
                ..ChatValue::new(value, label)
            });
        } else if let Some(nested) = entry.get("options") {
            let name = entry
                .get("name")
                .or_else(|| entry.get("group"))
                .and_then(Value::as_str);
            collect_select_options(nested, name.or(group), out);
        }
    }
}

fn parse_config_options(value: &Value) -> Vec<ChatOption> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|option| {
            let id = option.get("id")?.as_str()?.to_string();
            let mut values = Vec::new();
            collect_select_options(option.get("options")?, None, &mut values);
            if values.is_empty() {
                return None;
            }
            Some(ChatOption {
                name: option
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or(&id)
                    .to_string(),
                category: option
                    .get("category")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                current: option
                    .get("currentValue")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                values,
                id,
                legacy_model: false,
            })
        })
        .collect()
}

/// The older `models` field of `session/new`: `availableModels` + `currentModelId`.
fn parse_models(value: &Value) -> Option<ChatOption> {
    let values: Vec<ChatValue> = value
        .get("availableModels")?
        .as_array()?
        .iter()
        .filter_map(|model| {
            let id = model.get("modelId")?.as_str()?;
            let name = model.get("name").and_then(Value::as_str).unwrap_or(id);
            Some(ChatValue::new(id, name))
        })
        .collect();
    if values.is_empty() {
        return None;
    }
    Some(ChatOption {
        id: String::from("model"),
        name: String::from("Model"),
        category: String::from("model"),
        current: value
            .get("currentModelId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        values,
        legacy_model: true,
    })
}

/// On-disk transcript + ACP session id, so reopening a chat resumes it like
/// opencode does.
#[derive(serde::Serialize, serde::Deserialize)]
struct StoredChat {
    session: Option<String>,
    #[serde(default)]
    title: String,
    #[serde(default)]
    updated: u64,
    entries: Vec<StoredEntry>,
}

/// One saved conversation listed in the chat's history menu.
pub(crate) struct HistorySession {
    pub(crate) path: PathBuf,
    pub(crate) title: String,
    pub(crate) updated: u64,
}

impl HistorySession {
    /// A short age for the dropdown's hint column.
    pub(crate) fn age(&self) -> String {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let age = now.saturating_sub(self.updated);
        if age < 60 {
            String::from("now")
        } else if age < 3600 {
            format!("{}m", age / 60)
        } else if age < 86400 {
            format!("{}h", age / 3600)
        } else {
            format!("{}d", age / 86400)
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct StoredEntry {
    text: String,
    role: String,
    tone: String,
    badge: String,
    kind: String,
    detail: String,
}

fn entry_from_stored(entry: StoredEntry) -> ChatEntry {
    ChatEntry {
        text: entry.text,
        role: match entry.role.as_str() {
            "agent" => "agent",
            "user" => "user",
            "status" => "status",
            "note" => "note",
            "thought" => "thought",
            "tool" => "tool",
            "permission" => "permission",
            _ => "note",
        },
        tone: match entry.tone.as_str() {
            "neutral" => "neutral",
            "info" => "info",
            "success" => "success",
            "warning" => "warning",
            "danger" => "danger",
            _ => "neutral",
        },
        badge: entry.badge,
        kind: match entry.kind.as_str() {
            "read" => "read",
            "edit" => "edit",
            "execute" => "execute",
            "search" => "search",
            "think" => "think",
            "fetch" => "fetch",
            _ => "other",
        },
        detail: entry.detail,
        streaming: false,
    }
}

/// The file a session's transcript lives in.
fn history_file(dir: &std::path::Path, session: &str) -> PathBuf {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(session, &mut hasher);
    dir.join(format!("{:016x}.json", std::hash::Hasher::finish(&hasher)))
}

/// Writes one saved conversation into `dir`, for the headless history scene.
pub(crate) fn seed_history(
    dir: &std::path::Path,
    session: &str,
    title: &str,
    updated: u64,
    entries: Vec<ChatEntry>,
) -> PathBuf {
    let path = history_file(dir, session);
    let stored = StoredChat {
        session: Some(session.to_string()),
        title: title.to_string(),
        updated,
        entries: entries
            .into_iter()
            .map(|entry| StoredEntry {
                text: entry.text,
                role: entry.role.to_string(),
                tone: entry.tone.to_string(),
                badge: entry.badge,
                kind: entry.kind.to_string(),
                detail: entry.detail,
            })
            .collect(),
    };
    let _ = std::fs::create_dir_all(dir);
    if let Ok(raw) = serde_json::to_string(&stored) {
        let _ = std::fs::write(&path, raw);
    }
    path
}

/// A chat the user can type into: the agent's child process, the transcript so far,
/// and the JSON-RPC bookkeeping.
pub(crate) struct AgentChat {
    pub(crate) agent: String,
    /// The ACP agent's app kind, for the tab's icon; `None` when started by tests.
    pub(crate) kind: Option<AppKind>,
    pub(crate) entries: Vec<ChatEntry>,
    pub(crate) input: rune::TextEdit,
    /// A prompt is in flight; another is refused until it answers.
    pub(crate) busy: bool,
    /// `session/new` answered: prompts can be sent.
    pub(crate) ready: bool,
    pub(crate) session: Option<String>,
    /// Why the chat is where it is: `connecting`, `ready`, `exited`.
    pub(crate) status: String,
    pub(crate) tone: &'static str,
    /// The working directory the agent was started in, echoed in `session/new`.
    pub(crate) cwd: String,
    /// A tool waiting for the user's answer, and the transcript row it draws in.
    pub(crate) permission: Option<PendingPermission>,
    permission_entry: Option<usize>,
    /// Model, thinking effort and other `configOptions` the agent offers.
    pub(crate) options: Vec<ChatOption>,
    /// Model ids the user picked, newest first, shared by this agent's chats.
    pub(crate) recent_models: Vec<String>,
    recent_path: Option<PathBuf>,
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
    next_id: u64,
    pending: HashMap<u64, String>,
    /// Tool-call id to its transcript row, so updates rewrite the same card.
    tools: HashMap<String, usize>,
    /// Directory holding this agent+cwd's saved sessions; `None` disables history.
    history_dir: Option<PathBuf>,
    /// The saved file this chat currently reads/writes, for the menu's check mark.
    active_history: Option<PathBuf>,
    /// Transcript changed since the last incremental save.
    dirty: bool,
    last_save: std::time::Instant,
    /// Session id read from disk, offered back through `session/load`.
    saved_session: Option<String>,
    /// `session/load` is in flight: ignore its replayed `session/update`s so the
    /// locally restored transcript is not duplicated.
    loading_session: bool,
    /// The agent advertised `agentCapabilities.loadSession`.
    resume_supported: bool,
    /// Sent prompts, newest last, for the composer's ↑/↓ recall.
    history: Vec<String>,
    /// Position in `history`; `None` edits the current draft.
    history_pos: Option<usize>,
    /// The chat's own history dropdown is open; `history_selected` is its row.
    pub(crate) history_menu: bool,
    pub(crate) history_selected: usize,
    /// The history row under the pointer (its file path); its delete button shows.
    pub(crate) history_hover: Option<String>,
    /// When a Ctrl+C armed the exit (a second press within 1.5 s closes).
    exit_armed: Option<std::time::Instant>,
    /// The live "Thinking…" row and the reasoning accumulated behind it.
    thought_line: Option<usize>,
    thought: String,
}

impl AgentChat {
    /// Spawns the agent and sends `initialize`; lines arrive on `lines` and the waker
    /// wakes the app for each one.
    pub(crate) fn start(
        command: &str,
        args: &[&str],
        cwd: Option<&str>,
        agent: &str,
        waker: Option<Waker>,
    ) -> Result<Self, String> {
        let mut process = Command::new(command);
        process.args(args);
        if let Some(cwd) = cwd {
            process.current_dir(cwd);
        }
        process
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = process
            .spawn()
            .map_err(|err| format!("could not start {command}: {err}"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| String::from("the agent has no stdout"))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| String::from("the agent has no stdin"))?;
        let (tx, lines) = sync_channel(MAX_QUEUED_LINES);
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut buf = Vec::new();
            let mut reported_oversize = false;
            loop {
                buf.clear();
                match read_bounded_line(&mut reader, &mut buf) {
                    Ok(LineRead::Eof) => break,
                    Ok(LineRead::Oversize) => {
                        if reported_oversize {
                            continue;
                        }
                        reported_oversize = true;
                        let notice = format!(
                            "agent output line exceeded {MAX_LINE_BYTES} bytes and was dropped"
                        );
                        if tx.send(notice).is_err() {
                            return;
                        }
                    }
                    Ok(LineRead::Line) => {
                        if buf.last() == Some(&b'\r') {
                            buf.pop();
                        }
                        let Ok(line) = std::str::from_utf8(&buf) else {
                            break;
                        };
                        if tx.send(line.to_string()).is_err() {
                            return;
                        }
                    }
                    Err(_) => break,
                }
                if let Some(waker) = &waker {
                    waker();
                }
            }
        });
        let mut chat = Self {
            agent: agent.to_string(),
            kind: None,
            entries: Vec::new(),
            input: rune::TextEdit::default(),
            busy: false,
            ready: false,
            session: None,
            status: String::from("Connecting…"),
            tone: "info",
            cwd: String::new(),
            permission: None,
            permission_entry: None,
            options: Vec::new(),
            recent_models: Vec::new(),
            recent_path: None,
            child,
            stdin,
            lines,
            next_id: 0,
            pending: HashMap::new(),
            tools: HashMap::new(),
            history_dir: None,
            active_history: None,
            dirty: false,
            last_save: std::time::Instant::now(),
            saved_session: None,
            loading_session: false,
            resume_supported: false,
            history: Vec::new(),
            history_pos: None,
            history_menu: false,
            history_selected: 0,
            history_hover: None,
            exit_armed: None,
            thought_line: None,
            thought: String::new(),
        };
        let cwd = cwd.map(str::to_string).unwrap_or_else(|| String::from("."));
        chat.request(
            "initialize",
            json!({
                "protocolVersion": 1,
                "clientCapabilities": {
                    "fs": { "readTextFile": false, "writeTextFile": false },
                    "terminal": false,
                },
                "clientInfo": { "name": "kern", "version": env!("CARGO_PKG_VERSION") },
            }),
        );
        chat.cwd = cwd;
        Ok(chat)
    }

    /// Loads the most recent saved conversation for this agent in `cwd` and enables
    /// saving as the transcript grows. Called once the chat is attached to a pane.
    pub(crate) fn attach_history(&mut self, kind: AppKind, cwd: &str) {
        let Some(dir) = crate::plugins::manifest::config_dir() else {
            return;
        };
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hash::hash(&format!("{kind:?}:{cwd}"), &mut hasher);
        let hash = std::hash::Hasher::finish(&hasher);
        let agent_dir = dir.join("chats").join(format!("{kind:?}"));
        self.attach_history_dir(agent_dir.join(format!("{hash:016x}")));
        self.load_recent_models(agent_dir.join("recent-models"));
    }

    fn load_recent_models(&mut self, path: PathBuf) {
        self.recent_models = std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        self.recent_path = Some(path);
    }

    fn remember_model(&mut self, value: &str) {
        const KEPT: usize = 3;
        self.recent_models.retain(|recent| recent != value);
        self.recent_models.insert(0, value.to_string());
        self.recent_models.truncate(KEPT);
        let Some(path) = &self.recent_path else {
            return;
        };
        let Ok(raw) = serde_json::to_string(&self.recent_models) else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, raw);
    }

    /// Testable seam for `attach_history`: use an explicit directory for sessions.
    pub(crate) fn attach_history_dir(&mut self, dir: PathBuf) {
        self.history_dir = Some(dir.clone());
        self.load_recent_models(dir.join("recent-models"));
        if let Some(latest) = self.history_sessions().into_iter().next() {
            self.restore_file(&latest.path);
        }
    }

    /// Saved conversations in this chat's directory, newest first.
    pub(crate) fn history_sessions(&self) -> Vec<HistorySession> {
        let Some(dir) = &self.history_dir else {
            return Vec::new();
        };
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut sessions: Vec<HistorySession> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
            .filter_map(|path| {
                let raw = std::fs::read_to_string(&path).ok()?;
                let saved: StoredChat = serde_json::from_str(&raw).ok()?;
                if saved.entries.is_empty() {
                    return None;
                }
                let title = if saved.title.is_empty() {
                    saved
                        .entries
                        .iter()
                        .find(|entry| entry.role == "user")
                        .map(|entry| entry.text.lines().next().unwrap_or("").to_string())
                        .filter(|line| !line.is_empty())
                        .unwrap_or_else(|| String::from("Untitled"))
                } else {
                    saved.title
                };
                Some(HistorySession {
                    path,
                    title,
                    updated: saved.updated,
                })
            })
            .collect();
        sessions.sort_by_key(|s| std::cmp::Reverse(s.updated));
        sessions
    }

    pub(crate) fn active_history(&self) -> Option<String> {
        self.active_history
            .as_ref()
            .map(|path| path.to_string_lossy().to_string())
    }

    pub(crate) fn toggle_history_menu(&mut self) {
        self.history_menu = !self.history_menu;
        self.history_selected = 0;
        self.history_hover = None;
    }

    pub(crate) fn close_history_menu(&mut self) {
        self.history_menu = false;
        self.history_hover = None;
    }

    pub(crate) fn set_history_hover(&mut self, id: &str, inside: bool) {
        if inside {
            self.history_hover = Some(id.to_string());
        } else if self.history_hover.as_deref() == Some(id) {
            self.history_hover = None;
        }
    }

    /// Removes a saved conversation; deleting the one on screen closes it so the
    /// live session cannot save it back under the same file.
    pub(crate) fn delete_history(&mut self, path: &std::path::Path) {
        let _ = std::fs::remove_file(path);
        if self.active_history.as_deref() == Some(path) {
            if self.ready {
                self.start_new_session();
            } else {
                self.entries.clear();
                self.session = None;
                self.saved_session = None;
                self.active_history = None;
            }
        }
        self.history_hover = None;
        let len = self.history_menu_len();
        self.history_selected = self.history_selected.min(len.saturating_sub(1));
    }

    /// Rows in the history dropdown: "New chat" plus one per saved session.
    pub(crate) fn history_menu_len(&self) -> usize {
        1 + self.history_sessions().len()
    }

    pub(crate) fn history_menu_move(&mut self, delta: i32) {
        let len = self.history_menu_len();
        if len > 0 {
            self.history_selected =
                (self.history_selected as i32 + delta).rem_euclid(len as i32) as usize;
        }
    }

    pub(crate) fn history_menu_activate(&mut self) {
        self.history_menu = false;
        let index = self.history_selected;
        let sessions = self.history_sessions();
        if index == 0 {
            self.start_new_session();
        } else if let Some(session) = sessions.get(index - 1) {
            let path = session.path.clone();
            self.open_history(&path);
        }
    }

    fn restore_file(&mut self, path: &std::path::Path) -> bool {
        let Ok(raw) = std::fs::read_to_string(path) else {
            return false;
        };
        let Ok(saved) = serde_json::from_str::<StoredChat>(&raw) else {
            return false;
        };
        self.saved_session = saved.session.clone();
        // Keep the hash that names the saved file in step with what is on screen:
        // a save during `session/load` must not land under the previous session.
        self.session = saved.session;
        self.entries = saved.entries.into_iter().map(entry_from_stored).collect();
        self.active_history = Some(path.to_path_buf());
        true
    }

    /// Switches the chat to a saved conversation, resuming its ACP session when the
    /// agent supports `session/load`.
    pub(crate) fn open_history(&mut self, path: &std::path::Path) {
        self.history_menu = false;
        let previous = self.active_history.clone();
        if !self.restore_file(path) {
            return;
        }
        if previous.as_deref() == Some(path) && self.ready {
            return;
        }
        self.busy = false;
        self.permission = None;
        self.permission_entry = None;
        self.tools.clear();
        self.thought_line = None;
        self.thought.clear();
        if !self.ready {
            return;
        }
        if self.resume_supported
            && let Some(session) = self.saved_session.clone()
        {
            self.loading_session = true;
            self.ready = false;
            self.status = String::from("Connecting…");
            self.tone = "info";
            let cwd = self.cwd.clone();
            self.request(
                "session/load",
                json!({ "sessionId": session, "cwd": cwd, "mcpServers": [] }),
            );
        } else {
            self.start_new_session();
        }
    }

    /// Drops the transcript and opens a fresh ACP session on the live agent.
    pub(crate) fn start_new_session(&mut self) {
        self.history_menu = false;
        if !self.ready {
            return;
        }
        self.entries.clear();
        self.session = None;
        self.saved_session = None;
        self.active_history = None;
        self.busy = false;
        self.permission = None;
        self.permission_entry = None;
        self.tools.clear();
        self.thought_line = None;
        self.thought.clear();
        self.ready = false;
        self.status = String::from("Connecting…");
        self.tone = "info";
        let cwd = self.cwd.clone();
        self.request("session/new", json!({ "cwd": cwd, "mcpServers": [] }));
    }

    fn save_history(&mut self) {
        let Some(dir) = &self.history_dir else {
            return;
        };
        let Some(session) = &self.session else {
            return;
        };
        if self.loading_session || !self.entries.iter().any(|entry| entry.role == "user") {
            return;
        }
        let path = history_file(dir, session);
        let title = self
            .entries
            .iter()
            .find(|entry| entry.role == "user")
            .map(|entry| {
                let line = entry.text.lines().next().unwrap_or("").trim();
                if line.chars().count() > 80 {
                    format!("{}…", line.chars().take(80).collect::<String>())
                } else {
                    line.to_string()
                }
            })
            .filter(|line| !line.is_empty())
            .unwrap_or_else(|| String::from("Untitled"));
        let updated = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let stored = StoredChat {
            session: self.session.clone(),
            title,
            updated,
            entries: self
                .entries
                .iter()
                .map(|entry| StoredEntry {
                    text: entry.text.clone(),
                    role: entry.role.to_string(),
                    tone: entry.tone.to_string(),
                    badge: entry.badge.clone(),
                    kind: entry.kind.to_string(),
                    detail: entry.detail.clone(),
                })
                .collect(),
        };
        let Ok(raw) = serde_json::to_string(&stored) else {
            return;
        };
        if let Err(err) = crate::platform::fsutil::write_private_file(&path, raw) {
            eprintln!(
                "kern: could not save chat history {}: {err}",
                path.display()
            );
            return;
        }
        self.active_history = Some(path);
        self.dirty = false;
        self.last_save = std::time::Instant::now();
    }

    fn send(&mut self, message: Value) -> bool {
        let line = format!("{message}\n");
        self.stdin.write_all(line.as_bytes()).is_ok() && self.stdin.flush().is_ok()
    }

    fn request(&mut self, method: &str, params: Value) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.pending.insert(id, method.to_string());
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        id
    }

    /// Drains everything the agent wrote since the last poll. Returns whether anything
    /// in the transcript changed.
    pub(crate) fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(line) = self.lines.try_recv() {
            changed |= self.handle_line(&line);
        }
        if self.status != "Exited"
            && let Ok(Some(code)) = self.child.try_wait()
        {
            self.status = String::from("Exited");
            self.tone = "warning";
            let code = code.code().unwrap_or(-1);
            self.push(ChatEntry::status(
                format!("The agent exited ({code})"),
                "warning",
                "Exited",
            ));
            self.settle_thought();
            changed = true;
        }
        if changed {
            self.dirty = true;
        }
        if self.dirty && self.last_save.elapsed() >= std::time::Duration::from_millis(400) {
            self.save_history();
        }
        changed
    }

    /// Feeds one line from the agent. Returns whether anything the transcript
    /// draws changed, so a replayed or ignored line never marks the chat dirty.
    fn handle_line(&mut self, line: &str) -> bool {
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            self.push(ChatEntry::new(line.to_string(), "note"));
            return true;
        };
        if let Some(id) = message.get("id").and_then(Value::as_u64)
            && (message.get("result").is_some() || message.get("error").is_some())
        {
            let method = self.pending.remove(&id).unwrap_or_default();
            match method.as_str() {
                "initialize" => self.on_initialize(&message),
                "session/new" => self.on_session_new(&message),
                "session/load" => self.on_session_load(&message),
                "session/prompt" => self.on_prompt_done(&message),
                "session/set_config_option" | "session/set_model" => self.on_option_set(&message),
                _ => return false,
            }
            return true;
        }
        if self.loading_session
            && message.get("method").and_then(Value::as_str) == Some("session/update")
        {
            // Replay of the session we already restored locally.
            return false;
        }
        match message.get("method").and_then(Value::as_str) {
            Some("session/update") => {
                self.on_update(
                    message
                        .pointer("/params/update")
                        .cloned()
                        .unwrap_or(Value::Null),
                );
                true
            }
            Some("session/request_permission") => {
                self.on_permission(&message);
                true
            }
            Some(_) => {
                // An agent request this chat cannot serve is refused, never left hanging.
                if let Some(id) = message.get("id").cloned() {
                    self.send(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": { "code": -32601, "message": "not supported" },
                    }));
                }
                false
            }
            None => false,
        }
    }

    fn on_initialize(&mut self, message: &Value) {
        if message.get("result").is_none() {
            self.fail("the agent could not start", message);
            return;
        }
        // The pane's display name ("Codex") beats the adapter's package name
        // ("@agentclientprotocol/codex-acp"); only an unnamed chat takes ACP's.
        if self.agent.is_empty() {
            let info = &message["result"]["agentInfo"];
            if let Some(name) = info.get("name").and_then(Value::as_str) {
                self.agent = name.to_string();
            }
        }
        self.resume_supported = message
            .pointer("/result/agentCapabilities/loadSession")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let cwd = self.cwd.clone();
        if self.resume_supported
            && let Some(session) = self.saved_session.clone()
        {
            self.loading_session = true;
            self.request(
                "session/load",
                json!({ "sessionId": session, "cwd": cwd, "mcpServers": [] }),
            );
            return;
        }
        // A transcript restored without a resumable session must not be saved
        // under the fresh session id, or the history shows a duplicate.
        if self.saved_session.is_none() {
            self.entries.clear();
            self.active_history = None;
        }
        self.request("session/new", json!({ "cwd": cwd, "mcpServers": [] }));
    }

    fn on_session_load(&mut self, message: &Value) {
        self.loading_session = false;
        if message.get("result").is_none() {
            // No resume: a fresh session would re-save the restored transcript
            // under a new id, duplicating the history item; drop it first.
            let detail = message
                .pointer("/error/message")
                .and_then(Value::as_str)
                .unwrap_or("unknown error");
            self.entries.clear();
            self.session = None;
            self.saved_session = None;
            self.active_history = None;
            self.push(ChatEntry::status(
                format!("Could not resume this chat: {detail}. Started a new one."),
                "warning",
                "Chat",
            ));
            let cwd = self.cwd.clone();
            self.request("session/new", json!({ "cwd": cwd, "mcpServers": [] }));
            return;
        }
        let result = &message["result"];
        self.options = parse_config_options(&result["configOptions"]);
        if !self.options.iter().any(|option| option.category == "model")
            && let Some(model) = parse_models(&result["models"])
        {
            self.options.push(model);
        }
        self.session = result
            .get("sessionId")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| self.saved_session.clone());
        self.dirty = true;
        self.ready = true;
        self.status = String::from("Ready");
        self.tone = "success";
    }

    fn on_session_new(&mut self, message: &Value) {
        let session = message
            .pointer("/result/sessionId")
            .and_then(Value::as_str)
            .map(str::to_string);
        match session {
            Some(session) => {
                let result = &message["result"];
                self.options = parse_config_options(&result["configOptions"]);
                if !self.options.iter().any(|option| option.category == "model")
                    && let Some(model) = parse_models(&result["models"])
                {
                    self.options.push(model);
                }
                self.session = Some(session);
                self.dirty = true;
                self.ready = true;
                self.status = String::from("Ready");
                self.tone = "success";
            }
            None => self.fail("the agent opened no session", message),
        }
    }

    fn on_option_set(&mut self, message: &Value) {
        if let Some(error) = message.get("error") {
            let reason = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("the agent refused");
            self.push(ChatEntry::status(
                format!("Setting not applied: {reason}"),
                "warning",
                "Settings",
            ));
            return;
        }
        self.apply_options(parse_config_options(&message["result"]["configOptions"]));
    }

    /// Replaces the settings with the agent's refreshed list, keeping a model list
    /// that came from the legacy `models` field (refreshes never repeat it).
    fn apply_options(&mut self, mut updated: Vec<ChatOption>) {
        if updated.is_empty() {
            return;
        }
        if !updated.iter().any(|option| option.category == "model") {
            updated.extend(self.options.drain(..).filter(|option| option.legacy_model));
        }
        self.options = updated;
    }

    /// Changes one agent setting (`model`, `thought_level`, ...) and tells the agent.
    pub(crate) fn select_option(&mut self, id: &str, value: &str) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let Some(option) = self.options.iter_mut().find(|option| option.id == id) else {
            return;
        };
        if option.current == value {
            return;
        }
        option.current = value.to_string();
        let legacy_model = option.legacy_model;
        if option.category == "model" {
            self.remember_model(value);
        }
        if legacy_model {
            self.request(
                "session/set_model",
                json!({ "sessionId": session, "modelId": value }),
            );
        } else {
            self.request(
                "session/set_config_option",
                json!({ "sessionId": session, "configId": id, "value": value }),
            );
        }
    }

    fn on_prompt_done(&mut self, message: &Value) {
        self.busy = false;
        self.status = String::from("Ready");
        self.tone = "success";
        self.settle_thought();
        if let Some(last) = self.entries.last_mut() {
            last.streaming = false;
        }
        if message.get("error").is_some() {
            self.fail("the turn failed", message);
            return;
        }
        if let Some(reason) = message
            .pointer("/result/stopReason")
            .and_then(Value::as_str)
            && reason != "end_turn"
        {
            self.push(ChatEntry::status(
                format!("Turn ended: {reason}"),
                "neutral",
                "Stopped",
            ));
        }
    }

    fn on_update(&mut self, update: Value) {
        let kind = update
            .get("sessionUpdate")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match kind {
            "agent_message_chunk" => {
                self.settle_thought();
                let text = update
                    .pointer("/content/text")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                self.stream(text, "agent");
            }
            "agent_thought_chunk" => {
                let text = update
                    .pointer("/content/text")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                self.think(text);
            }
            "tool_call" | "tool_call_update" => {
                self.settle_thought();
                self.on_tool_call(kind == "tool_call", &update);
            }
            "plan" => self.push(ChatEntry::status("Plan updated", "neutral", "Plan")),
            "config_option_update" => {
                self.apply_options(parse_config_options(&update["configOptions"]));
            }
            "current_mode_update" => {
                let mode = update
                    .get("currentModeId")
                    .and_then(Value::as_str)
                    .unwrap_or("?");
                self.push(ChatEntry::status(
                    format!("Mode: {mode}"),
                    "neutral",
                    "Mode",
                ));
            }
            _ => {}
        }
    }

    /// A tool call card, created once and updated in place by its `toolCallId`.
    fn on_tool_call(&mut self, fresh: bool, update: &Value) {
        let id = update
            .get("toolCallId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let kind = match update.get("kind").and_then(Value::as_str) {
            Some("read") => "read",
            Some("edit") => "edit",
            Some("execute") => "execute",
            Some("search") => "search",
            Some("think") => "think",
            Some("fetch") => "fetch",
            _ => "other",
        };
        let status = update.get("status").and_then(Value::as_str);
        let (tone, badge) = match status {
            Some("completed") => ("success", "Done"),
            Some("failed") => ("danger", "Failed"),
            _ => ("info", "Running"),
        };
        let title = update.get("title").and_then(Value::as_str);
        let detail = tool_detail(update);
        let existing = if fresh {
            None
        } else {
            self.tools.get(&id).copied()
        };
        if let Some(index) = existing
            && let Some(entry) = self.entries.get_mut(index)
        {
            if let Some(title) = title {
                entry.text = title.to_string();
            }
            if update.get("kind").is_some() {
                entry.kind = kind;
            }
            entry.tone = tone;
            entry.badge = badge.to_string();
            if !detail.is_empty() {
                entry.detail = detail;
            }
            return;
        }
        let text = title
            .or_else(|| update.get("kind").and_then(Value::as_str))
            .unwrap_or("Tool call");
        let mut entry = ChatEntry::status(text, tone, badge);
        entry.role = "tool";
        entry.kind = kind;
        entry.detail = detail;
        let index = self.entries.len();
        self.push(entry);
        if !id.is_empty() {
            self.tools.insert(id, index);
        }
    }

    /// Shows a permission request as a card; the user's choice is sent by
    /// [`answer_permission`](Self::answer_permission).
    fn on_permission(&mut self, message: &Value) {
        let options = message
            .pointer("/params/options")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let title = message
            .pointer("/params/toolCall/title")
            .and_then(Value::as_str)
            .unwrap_or("Tool call")
            .to_string();
        let options: Vec<PermissionOption> = options
            .into_iter()
            .filter_map(|option| {
                let name = option.get("name")?.as_str()?.to_string();
                let option_id = option.get("optionId")?.clone();
                let kind = match option.get("kind").and_then(Value::as_str) {
                    Some(kind) if kind.starts_with("allow") => "allow",
                    Some(kind) if kind.starts_with("reject") => "reject",
                    _ => "other",
                };
                Some(PermissionOption {
                    name,
                    option_id,
                    kind,
                })
            })
            .collect();
        let Some(id) = message.get("id").cloned() else {
            return;
        };
        let index = self.entries.len();
        let mut entry = ChatEntry::new(title.clone(), "permission");
        entry.tone = "warning";
        entry.badge = String::from("Permission");
        self.push(entry);
        self.permission_entry = Some(index);
        self.permission = Some(PendingPermission { id, options });
    }

    /// Answers the pending permission request with option `index`.
    pub(crate) fn answer_permission(&mut self, index: usize) -> bool {
        let Some(pending) = self.permission.take() else {
            return false;
        };
        let entry_index = self.permission_entry.take();
        let Some(option) = pending.options.get(index) else {
            return false;
        };
        let result = json!({
            "outcome": { "outcome": "selected", "optionId": option.option_id }
        });
        let sent = self.send(json!({ "jsonrpc": "2.0", "id": pending.id, "result": result }));
        let (tone, badge) = match option.kind {
            "allow" => ("success", String::from("Allowed")),
            "reject" => ("warning", String::from("Rejected")),
            _ => ("neutral", option.name.clone()),
        };
        if let Some(entry) = entry_index.and_then(|index| self.entries.get_mut(index)) {
            entry.role = "status";
            entry.tone = tone;
            entry.badge = badge;
        }
        sent
    }

    /// Ctrl+C, as the CLIs and Tern do: clears the draft, else stops the turn,
    /// else a second press within 1.5 s closes the chat. Returns whether to close.
    pub(crate) fn ctrl_c(&mut self) -> bool {
        const EXIT_ARM: std::time::Duration = std::time::Duration::from_millis(1500);
        if !self.input.text.is_empty() {
            self.input.replace_text(String::new());
            self.input.set_selection(0, 0);
            self.exit_armed = None;
            return false;
        }
        if self.busy {
            self.exit_armed = None;
            self.cancel();
            return false;
        }
        if self.exit_armed.is_some_and(|at| at.elapsed() < EXIT_ARM) {
            return true;
        }
        self.exit_armed = Some(std::time::Instant::now());
        // A banner row would push the empty-chat welcome aside (docking the
        // composer); on a fresh chat the armed exit stays silent instead.
        if !self.entries.is_empty() {
            self.push(ChatEntry::status(
                "Press Ctrl+C again to exit",
                "info",
                "Chat",
            ));
        }
        false
    }

    /// Asks the agent to stop the turn in flight (`session/cancel`).
    pub(crate) fn cancel(&mut self) {
        let Some(session) = self.session.clone() else {
            return;
        };
        if !self.busy {
            return;
        }
        self.send(json!({
            "jsonrpc": "2.0",
            "method": "session/cancel",
            "params": { "sessionId": session },
        }));
        self.status = String::from("Cancelling…");
        self.tone = "warning";
    }

    /// Composer prompt history: ↑ steps back through sent prompts, ↓ forward;
    /// ↓ past the newest returns to the (cleared) draft. Returns whether it moved.
    pub(crate) fn history_recall(&mut self, up: bool) -> bool {
        if self.history.is_empty() {
            return false;
        }
        let last = self.history.len() - 1;
        let next = if up {
            match self.history_pos {
                Some(0) => return false,
                Some(i) => i - 1,
                None => last,
            }
        } else {
            match self.history_pos {
                None => return false,
                Some(i) if i < last => i + 1,
                Some(_) => {
                    self.history_pos = None;
                    self.set_draft(String::new());
                    return true;
                }
            }
        };
        self.history_pos = Some(next);
        self.set_draft(self.history[next].clone());
        true
    }

    fn set_draft(&mut self, text: String) {
        self.input.replace_text(text);
        self.input.set_caret(usize::MAX);
    }

    /// Sends the composer's text as a prompt and echoes it as a user bubble.
    pub(crate) fn submit(&mut self) {
        let text = self.input.text.trim().to_string();
        if text.is_empty() {
            return;
        }
        if !self.ready {
            self.push(ChatEntry::status(
                "The chat is still connecting…",
                "neutral",
                "Wait",
            ));
            return;
        }
        if self.busy {
            self.push(ChatEntry::status(
                "The agent is still working",
                "neutral",
                "Busy",
            ));
            return;
        }
        let Some(session) = self.session.clone() else {
            return;
        };
        self.input.replace_text(String::new());
        self.input.set_selection(0, 0);
        self.busy = true;
        if self.history.last().map(String::as_str) != Some(text.as_str()) {
            self.history.push(text.clone());
        }
        self.history_pos = None;
        self.push(ChatEntry::new(text.clone(), "user"));
        self.request(
            "session/prompt",
            json!({
                "sessionId": session,
                "prompt": [{ "type": "text", "text": text }],
            }),
        );
    }

    fn fail(&mut self, what: &str, message: &Value) {
        let error = &message["error"];
        let detail = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("unknown error");
        let detail = match error.pointer("/data/details").and_then(Value::as_str) {
            Some(more) => format!("{detail} ({more})"),
            None => detail.to_string(),
        };
        self.status = String::from("Error");
        self.tone = "danger";
        self.push(ChatEntry::status(
            format!("{what}: {detail}"),
            "danger",
            "Error",
        ));
        self.settle_thought();
    }

    fn push(&mut self, entry: ChatEntry) {
        if let Some(last) = self.entries.last_mut() {
            last.streaming = false;
        }
        self.entries.push(entry);
    }

    fn stream(&mut self, text: &str, role: &'static str) {
        if text.is_empty() {
            return;
        }
        if let Some(last) = self.entries.last_mut()
            && last.streaming
            && last.role == role
        {
            last.text.push_str(text);
            return;
        }
        if let Some(last) = self.entries.last_mut() {
            last.streaming = false;
        }
        let mut entry = ChatEntry::new(text.to_string(), role);
        entry.streaming = true;
        self.entries.push(entry);
    }

    fn think(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.thought.push_str(text);
        if self.thought_line.is_none() {
            self.push(ChatEntry {
                text: String::from("Thinking…"),
                streaming: true,
                ..ChatEntry::new("", "thought")
            });
            self.thought_line = Some(self.entries.len() - 1);
        }
    }

    fn settle_thought(&mut self) {
        if let Some(index) = self.thought_line.take()
            && let Some(line) = self.entries.get_mut(index)
        {
            let summary = self
                .thought
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let summary = if summary.chars().count() > 72 {
                format!("{}…", summary.chars().take(72).collect::<String>())
            } else {
                summary
            };
            line.text = if summary.is_empty() {
                String::from("Thought")
            } else {
                format!("Thought: {summary}")
            };
            line.streaming = false;
        }
        self.thought.clear();
    }
}

impl Drop for AgentChat {
    fn drop(&mut self) {
        self.save_history();
        // Closing the chat must not leave the agent running behind it.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// One line of context for a tool card: the command, path or first output line.
fn tool_detail(update: &Value) -> String {
    let raw = update.get("rawInput");
    let line = raw
        .and_then(|raw| raw.get("command").or_else(|| raw.get("path")))
        .and_then(Value::as_str)
        .or_else(|| {
            update
                .get("locations")
                .and_then(Value::as_array)
                .and_then(|locations| locations.first())
                .and_then(|location| location.get("path"))
                .and_then(Value::as_str)
        })
        .or_else(|| {
            update
                .get("content")
                .and_then(Value::as_array)
                .and_then(|blocks| {
                    blocks.iter().find_map(|block| {
                        block
                            .pointer("/content/text")
                            .or_else(|| block.get("text"))
                            .and_then(Value::as_str)
                    })
                })
        });
    let line = line
        .and_then(|text| text.lines().find(|line| !line.trim().is_empty()))
        .unwrap_or_default()
        .trim();
    if line.chars().count() > 120 {
        format!("{}…", line.chars().take(120).collect::<String>())
    } else {
        line.to_string()
    }
}

/// A canned ACP agent in shell, so the protocol side is tested without a real
/// model, credentials or network.
#[cfg(test)]
pub(crate) fn fake_acp_agent(dir: &std::path::Path) -> std::path::PathBuf {
    let path = dir.join("fake-acp.sh");
    std::fs::write(
        &path,
        r#"#!/bin/sh
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
*'"method":"initialize"'*) printf '%s\n' "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"protocolVersion\":1,\"agentInfo\":{\"name\":\"fake\",\"version\":\"1.0\"},\"agentCapabilities\":{\"loadSession\":true}}}" ;;
*'"method":"session/load"'*) printf '%s\n' "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{}}" ;;
*'"method":"session/new"'*) printf '%s\n' "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"sessionId\":\"s1\",\"configOptions\":[{\"id\":\"model\",\"name\":\"Model\",\"category\":\"model\",\"type\":\"select\",\"currentValue\":\"a\",\"options\":[{\"value\":\"a\",\"name\":\"Model A\"},{\"value\":\"b\",\"name\":\"Model B\"}]},{\"id\":\"effort\",\"name\":\"Thinking\",\"category\":\"thought_level\",\"type\":\"select\",\"currentValue\":\"medium\",\"options\":[{\"value\":\"low\",\"name\":\"Low\"},{\"value\":\"medium\",\"name\":\"Medium\"},{\"value\":\"high\",\"name\":\"High\"}]}]}}" ;;
*'"method":"session/set_config_option"'*) printf '%s\n' "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{}}" ;;
*'"method":"session/prompt"'*) printf '%s\n' '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"hello"}}}}'; printf '%s\n' "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}" ;;
  esac
done
"#,
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pump(chat: &mut AgentChat, until: impl Fn(&AgentChat) -> bool) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            chat.poll();
            if until(chat) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        false
    }

    #[test]
    fn deleting_the_open_chat_removes_its_file_and_does_not_resave_it() {
        let dir = tempfile::tempdir().unwrap();
        let script = fake_acp_agent(dir.path());
        let history = dir.path().join("history");
        std::fs::create_dir_all(&history).unwrap();
        let mut chat = AgentChat::start(
            "sh",
            &[script.to_str().unwrap()],
            Some("/tmp"),
            "Fake",
            None,
        )
        .unwrap();
        chat.history_dir = Some(history.clone());
        assert!(pump(&mut chat, |chat| chat.ready));
        chat.entries.push(ChatEntry::new("hi", "user"));
        chat.save_history();
        let file = history_file(&history, "s1");
        assert!(file.exists());
        chat.delete_history(&file);
        assert!(!file.exists(), "the file is removed");
        assert!(chat.entries.is_empty(), "the open chat starts fresh");
        chat.dirty = true;
        chat.last_save = std::time::Instant::now() - std::time::Duration::from_millis(500);
        chat.poll();
        assert!(
            !file.exists(),
            "the live session does not write the file back"
        );
    }

    #[test]
    fn failed_session_load_does_not_duplicate_history() {
        let dir = tempfile::tempdir().unwrap();
        let script = fake_acp_agent(dir.path());
        let body = std::fs::read_to_string(&script)
            .unwrap()
            .replace(
                r#"*'"method":"session/load"'*) printf '%s\n' "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{}}" ;;
"#,
                r#"*'"method":"session/load"'*) printf '%s\n' "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":-32600,\"message\":\"in use by another client\"}}" ;;
"#,
            );
        std::fs::write(&script, body).unwrap();
        let history = dir.path().join("history");
        std::fs::create_dir_all(&history).unwrap();
        let mut chat = AgentChat::start(
            "sh",
            &[script.to_str().unwrap()],
            Some("/tmp"),
            "Fake",
            None,
        )
        .unwrap();
        chat.history_dir = Some(history.clone());
        assert!(pump(&mut chat, |chat| chat.ready));
        let older = history_file(&history, "s0");
        let stored = StoredChat {
            session: Some(String::from("s0")),
            title: String::from("older"),
            updated: 0,
            entries: vec![StoredEntry {
                text: String::from("older"),
                role: String::from("user"),
                tone: String::from("neutral"),
                badge: String::new(),
                kind: String::from("note"),
                detail: String::new(),
            }],
        };
        std::fs::write(&older, serde_json::to_string(&stored).unwrap()).unwrap();
        chat.open_history(&older);
        assert!(pump(&mut chat, |chat| chat.ready));
        chat.dirty = true;
        chat.last_save = std::time::Instant::now() - std::time::Duration::from_millis(500);
        chat.poll();
        let files: Vec<String> = std::fs::read_dir(&history)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(
            files,
            vec![
                history_file(&history, "s0")
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .to_string()
            ],
            "a failed resume must not save the restored transcript under the new session"
        );
        assert!(
            chat.entries.iter().all(|entry| entry.text != "older"),
            "the unresumable transcript is dropped, not carried into the new chat"
        );
        assert!(
            chat.entries
                .iter()
                .any(|entry| entry.text.contains("Could not resume")),
            "the user is told why the chat came up empty"
        );
    }

    #[test]
    fn every_supported_agent_has_an_acp_entry() {
        assert_eq!(acp_command(AppKind::Omp), Some(("omp", &["acp"][..])));
        for kind in [AppKind::Pi, AppKind::Codex, AppKind::ClaudeCode] {
            let (command, args) = acp_command(kind).unwrap_or_else(|| panic!("{kind:?}"));
            assert_eq!(command, "npx", "{kind:?} runs through its adapter");
            assert_eq!(args.first(), Some(&"-y"));
        }
        assert_eq!(acp_command(AppKind::Shell), None);
    }

    #[test]
    fn acp_handshake_streams_a_reply_and_concludes_the_turn() {
        let dir = tempfile::tempdir().unwrap();
        let script = fake_acp_agent(dir.path());
        let mut chat = AgentChat::start(
            "sh",
            &[script.to_str().unwrap()],
            Some("/tmp"),
            "Fake",
            None,
        )
        .unwrap();
        assert!(
            pump(&mut chat, |chat| chat.ready),
            "handshake: {:?}",
            chat.entries
                .iter()
                .map(|entry| &entry.text)
                .collect::<Vec<_>>()
        );
        assert_eq!(chat.status, "Ready");
        assert_eq!(chat.agent, "Fake", "the pane name beats agentInfo");

        chat.input.replace_text("hi");
        chat.submit();
        assert!(chat.busy, "a prompt is in flight");
        assert!(pump(&mut chat, |chat| !chat.busy), "the turn concludes");
        assert!(
            chat.entries
                .iter()
                .any(|entry| entry.text == "hello" && entry.role == "agent"),
            "the streamed message landed: {:?}",
            chat.entries
                .iter()
                .map(|entry| &entry.text)
                .collect::<Vec<_>>()
        );
        assert!(
            chat.entries
                .iter()
                .any(|entry| entry.text == "hi" && entry.role == "user")
        );
    }

    #[test]
    fn a_setting_reply_refreshes_options_and_keeps_the_legacy_model_list() {
        let dir = tempfile::tempdir().unwrap();
        let script = fake_acp_agent(dir.path());
        let mut chat =
            AgentChat::start("sh", &[script.to_str().unwrap()], None, "Fake", None).unwrap();
        chat.options = vec![
            parse_models(&json!({
                "currentModelId": "a",
                "availableModels": [{ "modelId": "a" }],
            }))
            .unwrap(),
        ];
        chat.pending
            .insert(90, String::from("session/set_config_option"));
        chat.handle_line(
            &json!({ "jsonrpc": "2.0", "id": 90, "result": { "configOptions": [{
                "id": "effort",
                "category": "thought_level",
                "currentValue": "max",
                "options": [{ "group": "g", "name": "Deep", "options": [{ "value": "max" }] }],
            }] } })
            .to_string(),
        );
        let ids: Vec<&str> = chat.options.iter().map(|o| o.id.as_str()).collect();
        assert_eq!(ids, ["effort", "model"]);
        assert_eq!(chat.options[0].values[0].provider(), Some("Deep"));
    }

    #[test]
    fn a_permission_request_waits_for_the_user() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("permission-acp.sh");
        std::fs::write(
            &script,
            r#"#!/bin/sh
while IFS= read -r line; do
  case "$line" in
    *'"method":"initialize"'*) printf '%s\n' '{"jsonrpc":"2.0","id":0,"result":{"protocolVersion":1,"agentInfo":{"name":"fake","version":"1.0"},"agentCapabilities":{"loadSession":true}}}' ;;
*'"method":"session/load"'*) printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{}}' ;;
    *'"method":"session/new"'*) printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"sessionId":"s1"}}' ;;
    *'"method":"session/prompt"'*) printf '%s\n' '{"jsonrpc":"2.0","id":9,"method":"session/request_permission","params":{"toolCall":{"title":"Bash"},"options":[{"optionId":"allow","name":"Allow","kind":"allow_once"},{"optionId":"reject","name":"Reject","kind":"reject_once"}]}}' ;;
    *'"id":9'*) printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"stopReason":"end_turn"}}' ;;
  esac
done
"#,
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let mut chat = AgentChat::start(
            "sh",
            &[script.to_str().unwrap()],
            Some("/tmp"),
            "Fake",
            None,
        )
        .unwrap();
        assert!(pump(&mut chat, |chat| chat.ready));
        chat.input.replace_text("run it");
        chat.submit();
        assert!(pump(&mut chat, |chat| chat.permission.is_some()));
        assert!(chat.busy, "the turn waits for the answer");
        assert!(
            chat.entries
                .iter()
                .any(|entry| { entry.role == "permission" && entry.text == "Bash" })
        );
        assert!(chat.answer_permission(1));
        assert!(pump(&mut chat, |chat| !chat.busy));
        assert!(
            chat.entries
                .iter()
                .any(|entry| entry.role == "status" && entry.badge == "Rejected"),
            "the chosen option is shown: {:?}",
            chat.entries
                .iter()
                .map(|entry| (&entry.text, &entry.badge))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn opening_a_history_item_saves_under_its_own_session() {
        let dir = tempfile::tempdir().unwrap();
        let script = fake_acp_agent(dir.path());
        let history = dir.path().join("history");
        std::fs::create_dir_all(&history).unwrap();
        let mut chat = AgentChat::start(
            "sh",
            &[script.to_str().unwrap()],
            Some("/tmp"),
            "Fake",
            None,
        )
        .unwrap();
        chat.history_dir = Some(history.clone());
        assert!(pump(&mut chat, |chat| chat.ready));
        let live = history_file(&history, "s1");
        chat.entries.push(ChatEntry::new("current", "user"));
        chat.save_history();
        let older = history_file(&history, "s0");
        let stored = StoredChat {
            session: Some(String::from("s0")),
            title: String::from("older"),
            updated: 0,
            entries: vec![StoredEntry {
                text: String::from("older"),
                role: String::from("user"),
                tone: String::from("neutral"),
                badge: String::new(),
                kind: String::from("note"),
                detail: String::new(),
            }],
        };
        std::fs::write(&older, serde_json::to_string(&stored).unwrap()).unwrap();
        chat.open_history(&older);
        assert_eq!(chat.session.as_deref(), Some("s0"));
        let replay = json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": { "sessionId": "s0", "update": {
                "sessionUpdate": "agent_message_chunk",
                "content": { "type": "text", "text": "older" }
            } }
        })
        .to_string();
        assert!(
            !chat.handle_line(&replay),
            "a replayed update is not a change"
        );
        assert!(pump(&mut chat, |chat| chat.ready));
        chat.dirty = true;
        chat.last_save = std::time::Instant::now() - std::time::Duration::from_millis(500);
        chat.poll();
        let mut files: Vec<String> = std::fs::read_dir(&history)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        files.sort();
        assert_eq!(files.len(), 2, "each session keeps its own file: {files:?}");
        let current: StoredChat =
            serde_json::from_str(&std::fs::read_to_string(&live).unwrap()).unwrap();
        assert_eq!(
            current.title, "current",
            "the previous chat was not overwritten"
        );
        let opened: StoredChat =
            serde_json::from_str(&std::fs::read_to_string(&older).unwrap()).unwrap();
        assert_eq!(opened.title, "older");
    }
}
