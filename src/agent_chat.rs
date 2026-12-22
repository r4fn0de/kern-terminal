//! The native agent chat: an ACP agent (Agent Client Protocol, JSON-RPC over
//! stdio) driven in-process and drawn in the terminal's frame instead of the agent's
//! own TUI. The protocol side lives here; the view is `ui::agent_chat`.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};

use rune::Waker;
use serde_json::{Value, json};

use crate::ui::app_icon::AppKind;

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
    /// `(value, label)` pairs in the agent's order.
    pub(crate) values: Vec<(String, String)>,
    /// Came from the legacy `models` list: set with `session/set_model`.
    pub(crate) legacy_model: bool,
}

impl ChatOption {
    pub(crate) fn current_label(&self) -> String {
        self.values
            .iter()
            .find(|(value, _)| *value == self.current)
            .map(|(_, label)| label.clone())
            .unwrap_or_else(|| self.current.clone())
    }
}

fn collect_select_options(options: &Value, out: &mut Vec<(String, String)>) {
    for entry in options.as_array().into_iter().flatten() {
        if let Some(value) = entry.get("value").and_then(Value::as_str) {
            let label = entry.get("name").and_then(Value::as_str).unwrap_or(value);
            out.push((value.to_string(), label.to_string()));
        } else if let Some(group) = entry.get("options") {
            collect_select_options(group, out);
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
            collect_select_options(option.get("options")?, &mut values);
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
    let values: Vec<(String, String)> = value
        .get("availableModels")?
        .as_array()?
        .iter()
        .filter_map(|model| {
            let id = model.get("modelId")?.as_str()?;
            let name = model.get("name").and_then(Value::as_str).unwrap_or(id);
            Some((id.to_string(), name.to_string()))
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
    /// The pane this chat is drawn in; `None` before it is bound to one.
    pub(crate) pane: Option<Rc<()>>,
    /// The working directory the agent was started in, echoed in `session/new`.
    pub(crate) cwd: String,
    /// A tool waiting for the user's answer, and the transcript row it draws in.
    pub(crate) permission: Option<PendingPermission>,
    permission_entry: Option<usize>,
    /// Model, thinking effort and other `configOptions` the agent offers.
    pub(crate) options: Vec<ChatOption>,
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
    next_id: u64,
    pending: HashMap<u64, String>,
    /// Tool-call id to its transcript row, so updates rewrite the same card.
    tools: HashMap<String, usize>,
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
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    return;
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
            pane: None,
            cwd: String::new(),
            permission: None,
            permission_entry: None,
            options: Vec::new(),
            child,
            stdin,
            lines,
            next_id: 0,
            pending: HashMap::new(),
            tools: HashMap::new(),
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
            self.handle_line(&line);
            changed = true;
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
        changed
    }

    fn handle_line(&mut self, line: &str) {
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            self.push(ChatEntry::new(line.to_string(), "note"));
            return;
        };
        if let Some(id) = message.get("id").and_then(Value::as_u64)
            && (message.get("result").is_some() || message.get("error").is_some())
        {
            let method = self.pending.remove(&id).unwrap_or_default();
            match method.as_str() {
                "initialize" => self.on_initialize(&message),
                "session/new" => self.on_session_new(&message),
                "session/prompt" => self.on_prompt_done(&message),
                "session/set_config_option" | "session/set_model" => self.on_option_set(&message),
                _ => {}
            }
            return;
        }
        match message.get("method").and_then(Value::as_str) {
            Some("session/update") => self.on_update(
                message
                    .pointer("/params/update")
                    .cloned()
                    .unwrap_or(Value::Null),
            ),
            Some("session/request_permission") => self.on_permission(&message),
            Some(_) => {
                // An agent request this chat cannot serve is refused, never left hanging.
                if let Some(id) = message.get("id").cloned() {
                    self.send(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": { "code": -32601, "message": "not supported" },
                    }));
                }
            }
            None => {}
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
        let cwd = self.cwd.clone();
        self.request("session/new", json!({ "cwd": cwd, "mcpServers": [] }));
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
        let updated = parse_config_options(&message["/result/configOptions"]);
        if !updated.is_empty() {
            self.options = updated;
        }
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
        if option.legacy_model {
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
                let updated = parse_config_options(&update["configOptions"]);
                if !updated.is_empty() {
                    self.options = updated;
                }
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
        self.push(ChatEntry::status(
            "Press Ctrl+C again to exit",
            "info",
            "Chat",
        ));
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
  case "$line" in
*'"method":"initialize"'*) printf '%s\n' '{"jsonrpc":"2.0","id":0,"result":{"protocolVersion":1,"agentInfo":{"name":"fake","version":"1.0"}}}' ;;
*'"method":"session/new"'*) printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"sessionId":"s1","configOptions":[{"id":"model","name":"Model","category":"model","type":"select","currentValue":"a","options":[{"value":"a","name":"Model A"},{"value":"b","name":"Model B"}]},{"id":"effort","name":"Thinking","category":"thought_level","type":"select","currentValue":"medium","options":[{"value":"low","name":"Low"},{"value":"medium","name":"Medium"},{"value":"high","name":"High"}]}]}}' ;;
*'"method":"session/set_config_option"'*) printf '%s\n' '{"jsonrpc":"2.0","id":3,"result":{}}' ;;
*'"method":"session/prompt"'*) printf '%s\n' '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"hello"}}}}'; printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"stopReason":"end_turn"}}' ;;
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
    fn a_permission_request_waits_for_the_user() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("permission-acp.sh");
        std::fs::write(
            &script,
            r#"#!/bin/sh
while IFS= read -r line; do
  case "$line" in
    *'"method":"initialize"'*) printf '%s\n' '{"jsonrpc":"2.0","id":0,"result":{"protocolVersion":1,"agentInfo":{"name":"fake","version":"1.0"}}}' ;;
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
}
