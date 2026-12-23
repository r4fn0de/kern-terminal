//! The `kern.*` Lua API surface. Every binding closes over the owning plugin's id, its
//! `PermissionGuard`, the shared registration state, and the host-effect queue; reads come
//! from the immutable `ContextSnapshot` the host refreshes before invoking plugin code.
//!
//! Lua functions are never owned by Rust: they live in the runtime's callback table under
//! `u64` ids, so registration state stays `Copy`-friendly and immune to ownership issues.

use std::cell::RefCell;
use std::io::{Read as _, Write as _};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex};

use mlua::{Lua, LuaSerdeExt, MultiValue, Table, Value};
use rune::Waker;

use super::permissions::{Permission, PermissionGuard};
use super::runtime::CALLBACK_TABLE;
use super::{
    AppIconReg, ChildProcess, ContextSnapshot, EventSub, HeaderBadge, HostEffect, KeyBinding,
    KeymapTarget, LinkMatcher, LogLevel, ModalSpec, PanelLine, PanelPatch, PanelSpec,
    PluginAsyncEvent, PluginCommand, PluginId, PluginKeymap, PluginShared, SidebarBadge,
    StatusItem, TimerEntry, valid_mode_name,
};

pub struct ApiContext {
    pub plugin_id: PluginId,
    pub guard: Rc<PermissionGuard>,
    pub effects: Rc<RefCell<Vec<HostEffect>>>,
    pub snapshot: Rc<RefCell<ContextSnapshot>>,
    pub shared: Rc<RefCell<PluginShared>>,
    pub async_tx: Sender<PluginAsyncEvent>,
    pub waker: Option<Waker>,
    pub config: Rc<RefCell<toml::Table>>,
    pub data_dir: PathBuf,
}

impl Clone for ApiContext {
    fn clone(&self) -> Self {
        Self {
            plugin_id: self.plugin_id.clone(),
            guard: self.guard.clone(),
            effects: self.effects.clone(),
            snapshot: self.snapshot.clone(),
            shared: self.shared.clone(),
            async_tx: self.async_tx.clone(),
            waker: self.waker.clone(),
            config: self.config.clone(),
            data_dir: self.data_dir.clone(),
        }
    }
}

// ---------------------------------------------------------------------------
// helpers

fn push_log(shared: &Rc<RefCell<PluginShared>>, plugin: &str, level: LogLevel, message: String) {
    let mut shared = shared.borrow_mut();
    let entries = shared.logs.entry(plugin.to_string()).or_default();
    if entries.len() >= 100 {
        entries.pop_front();
    }
    entries.push_back(super::PluginLogEntry {
        level,
        message,
        at: std::time::Instant::now(),
    });
}

/// Checks a sensitive permission; on denial, logs a warning and returns the error message.
fn denied(ctx: &ApiContext, perm: Permission) -> Option<String> {
    if ctx.guard.is_granted(perm) {
        return None;
    }
    let message = format!("permission denied: {perm}");
    push_log(
        &ctx.shared,
        &ctx.plugin_id,
        LogLevel::Warn,
        format!("api call blocked: {message}"),
    );
    Some(message)
}

/// The `(nil, err)` pair Lua callers receive for a denied or failed call.
fn nil_err(lua: &Lua, message: &str) -> mlua::Result<MultiValue> {
    Ok(MultiValue::from_vec(vec![
        Value::Nil,
        Value::String(lua.create_string(message)?),
    ]))
}

fn ok_true() -> MultiValue {
    MultiValue::from_vec(vec![Value::Boolean(true)])
}

fn single(value: Value) -> MultiValue {
    MultiValue::from_vec(vec![value])
}

/// Stores a Lua function in the runtime's callback table and returns its id.
fn store_fn(lua: &Lua, shared: &Rc<RefCell<PluginShared>>, f: mlua::Function) -> mlua::Result<u64> {
    let table: Table = lua.named_registry_value(CALLBACK_TABLE)?;
    let id = shared.borrow_mut().alloc_id();
    table.set(id, f)?;
    Ok(id)
}

fn parse_hex_color(input: &str) -> Option<[u8; 3]> {
    let hex = input.trim().trim_start_matches('#');
    if hex.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(hex.get(0..2)?, 16).ok()?;
    let g = u8::from_str_radix(hex.get(2..4)?, 16).ok()?;
    let b = u8::from_str_radix(hex.get(4..6)?, 16).ok()?;
    Some([r, g, b])
}

/// Maximum table nesting accepted when converting a Lua value to JSON. Both the
/// conversion and the eventual recursive drop/serialization of the resulting
/// `serde_json::Value` are bounded by this.
const MAX_JSON_DEPTH: usize = 64;

/// Iterative depth/cycle check over a Lua value's tables. Using an explicit
/// worklist keeps the check itself from recursing on the Rust stack.
fn table_depth_exceeds(value: &Value, max_depth: usize) -> bool {
    enum Work {
        Enter(Table, usize),
        Exit(*const std::ffi::c_void),
    }

    let mut work = Vec::new();
    if let Value::Table(table) = value {
        work.push(Work::Enter(table.clone(), 1));
    }
    let mut path = std::collections::HashSet::new();
    while let Some(item) = work.pop() {
        match item {
            Work::Exit(ptr) => {
                path.remove(&ptr);
            }
            Work::Enter(table, depth) => {
                if depth > max_depth {
                    return true;
                }
                let ptr = table.to_pointer();
                if !path.insert(ptr) {
                    // A cycle: mlua's serializer rejects it too, so bail out early.
                    return true;
                }
                work.push(Work::Exit(ptr));
                let mut children = Vec::new();
                for pair in table.pairs::<Value, Value>() {
                    let Ok((key, value)) = pair else { continue };
                    if let Value::Table(child) = key {
                        children.push(child);
                    }
                    if let Value::Table(child) = value {
                        children.push(child);
                    }
                }
                for child in children {
                    work.push(Work::Enter(child, depth + 1));
                }
            }
        }
    }
    false
}

fn lua_to_json(value: &Value) -> Option<serde_json::Value> {
    if table_depth_exceeds(value, MAX_JSON_DEPTH) {
        return None;
    }
    serde_json::to_value(value).ok()
}

fn table_strings(table: &Table, key: &str) -> Vec<String> {
    table
        .get::<Option<Table>>(key)
        .ok()
        .flatten()
        .map(|list| {
            list.sequence_values::<String>()
                .filter_map(Result::ok)
                .collect()
        })
        .unwrap_or_default()
}

/// One panel transcript array: each entry is a bare string or a table with
/// `text`, `role` (`agent`/`user`/`status`/`note`) and `tone`.
fn panel_lines(value: Option<Table>) -> mlua::Result<Vec<PanelLine>> {
    let mut lines = Vec::new();
    let Some(list) = value else {
        return Ok(lines);
    };
    for entry in list.sequence_values::<Value>() {
        match entry? {
            Value::String(text) => lines.push(PanelLine {
                text: text.to_string_lossy(),
                ..PanelLine::default()
            }),
            Value::Table(spec) => lines.push(PanelLine {
                text: opt_string(&spec, "text"),
                role: opt_string(&spec, "role"),
                tone: opt_string(&spec, "tone"),
                badge: opt_string(&spec, "badge"),
                streaming: spec.raw_get::<Option<bool>>("streaming")?.unwrap_or(false),
            }),
            _ => {}
        }
    }
    Ok(lines)
}

fn opt_string(table: &Table, key: &str) -> String {
    table
        .raw_get::<Option<String>>(key)
        .ok()
        .flatten()
        .unwrap_or_default()
}

fn mlua_string(lua: &Lua, text: &str) -> Value {
    lua.create_string(text)
        .map(Value::String)
        .unwrap_or(Value::Nil)
}

fn toml_to_json(value: &toml::Value) -> Option<serde_json::Value> {
    Some(match value {
        toml::Value::String(s) => serde_json::Value::String(s.clone()),
        toml::Value::Integer(i) => serde_json::json!(i),
        toml::Value::Float(f) => serde_json::json!(f),
        toml::Value::Boolean(b) => serde_json::Value::Bool(*b),
        toml::Value::Array(items) => {
            serde_json::Value::Array(items.iter().filter_map(toml_to_json).collect())
        }
        toml::Value::Table(table) => serde_json::Value::Object(
            table
                .iter()
                .filter_map(|(k, v)| toml_to_json(v).map(|v| (k.clone(), v)))
                .collect(),
        ),
        _ => return None,
    })
}

fn read_store(data_dir: &std::path::Path) -> serde_json::Map<String, serde_json::Value> {
    std::fs::read_to_string(data_dir.join("store.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default()
}

fn write_store(
    data_dir: &std::path::Path,
    store: serde_json::Map<String, serde_json::Value>,
) -> std::io::Result<()> {
    crate::platform::fsutil::write_private_file(
        &data_dir.join("store.json"),
        serde_json::to_string(&serde_json::Value::Object(store)).unwrap_or_default(),
    )
}

fn run_process(
    cmd: &str,
    argv: &[String],
    cwd: Option<&str>,
    timeout_ms: u64,
) -> (bool, String, String, i32) {
    let mut command = std::process::Command::new(cmd);
    command.args(argv);
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    command.stdout(std::process::Stdio::piped());
    command.stderr(std::process::Stdio::piped());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(err) => return (false, String::new(), err.to_string(), -1),
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return (false, String::new(), String::from("process timed out"), -1);
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(err) => return (false, String::new(), err.to_string(), -1),
        }
    }
    match child.wait_with_output() {
        Ok(output) => (
            output.status.success(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
            output.status.code().unwrap_or(-1),
        ),
        Err(err) => (false, String::new(), err.to_string(), -1),
    }
}

/// Longest line accepted from a plugin child process; longer lines are drained and dropped.
const MAX_PROCESS_LINE_BYTES: usize = 256 * 1024;

/// Maximum `ProcessLine` events a single child process may have queued for the UI.
const MAX_QUEUED_PROCESS_LINES: usize = 64;

enum LineRead {
    Line,
    Oversize,
    Eof,
}

/// Reads one newline-terminated line (without the newline) into `buf`, bounded to
/// `MAX_PROCESS_LINE_BYTES`. An over-long line is consumed to its end and reported
/// as `Oversize` rather than accumulated.
fn read_bounded_line(
    reader: &mut impl std::io::BufRead,
    buf: &mut Vec<u8>,
) -> std::io::Result<LineRead> {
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
            if buf.len() + chunk_len > MAX_PROCESS_LINE_BYTES {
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

/// Bounds the number of queued `ProcessLine` events for one child process. The
/// reader blocks once the UI is `MAX_QUEUED_PROCESS_LINES` lines behind, which
/// backpressures the child through its pipe instead of growing memory.
struct LinePermits {
    free: Mutex<usize>,
    released: Condvar,
}

impl LinePermits {
    fn new() -> Self {
        Self {
            free: Mutex::new(MAX_QUEUED_PROCESS_LINES),
            released: Condvar::new(),
        }
    }

    /// Waits for a free slot; returns false if none frees up within a bounded wait.
    fn acquire(&self) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut free = self.free.lock().unwrap_or_else(|err| err.into_inner());
        while *free == 0 {
            let now = std::time::Instant::now();
            if now >= deadline {
                return false;
            }
            let (guard, _) = self
                .released
                .wait_timeout(free, deadline - now)
                .unwrap_or_else(|err| err.into_inner());
            free = guard;
        }
        *free -= 1;
        true
    }

    fn release(&self) {
        let mut free = self.free.lock().unwrap_or_else(|err| err.into_inner());
        *free = (*free + 1).min(MAX_QUEUED_PROCESS_LINES);
        self.released.notify_one();
    }
}

/// Reads one child stream on its own thread: every line becomes a `ProcessLine`
/// event, and EOF a `ProcessClosed` marker the exit callback waits for.
fn spawn_reader<R: std::io::Read + Send + 'static>(
    pipe: R,
    handle: u64,
    stream: u8,
    tx: Sender<PluginAsyncEvent>,
    waker: Option<rune::Waker>,
    permits: Option<Arc<LinePermits>>,
) {
    std::thread::spawn(move || {
        let mut reader = std::io::BufReader::new(pipe);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match read_bounded_line(&mut reader, &mut buf) {
                Ok(LineRead::Eof) => break,
                Ok(LineRead::Oversize) => continue,
                Ok(LineRead::Line) => {
                    let Some(permits) = &permits else { continue };
                    if buf.last() == Some(&b'\r') {
                        buf.pop();
                    }
                    let Ok(line) = String::from_utf8(std::mem::take(&mut buf)) else {
                        break;
                    };
                    if !permits.acquire() {
                        break;
                    }
                    if tx
                        .send(PluginAsyncEvent::ProcessLine {
                            handle,
                            stream,
                            line,
                        })
                        .is_err()
                    {
                        return;
                    }
                    if let Some(waker) = &waker {
                        waker();
                    }
                }
                Err(_) => break,
            }
        }
        let _ = tx.send(PluginAsyncEvent::ProcessClosed { handle, stream });
        if let Some(waker) = &waker {
            waker();
        }
    });
}

/// Maximum HTTP response body buffered for `kern.http.request`.
const MAX_HTTP_BODY_BYTES: usize = 8 * 1024 * 1024;

fn read_http_body(response: ureq::Response) -> Result<String, String> {
    let declared = response
        .header("Content-Length")
        .and_then(|value| value.trim().parse::<u64>().ok());
    if declared.is_some_and(|len| len > MAX_HTTP_BODY_BYTES as u64) {
        return Err(format!("response body exceeds {MAX_HTTP_BODY_BYTES} bytes"));
    }
    let mut body = String::new();
    response
        .into_reader()
        .take(MAX_HTTP_BODY_BYTES as u64 + 1)
        .read_to_string(&mut body)
        .map_err(|err| format!("could not read response body: {err}"))?;
    if body.len() > MAX_HTTP_BODY_BYTES {
        return Err(format!("response body exceeds {MAX_HTTP_BODY_BYTES} bytes"));
    }
    Ok(body)
}

fn run_http(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: Option<&str>,
    timeout_ms: u64,
) -> (bool, u16, String, String) {
    let agent = ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_millis(timeout_ms))
        .build();
    let mut request = agent.request(method, url);
    for (name, value) in headers {
        request = request.set(name, value);
    }
    let result = match body {
        Some(body) => request.send_string(body),
        None => request.call(),
    };
    match result {
        Ok(response) => {
            let status = response.status();
            match read_http_body(response) {
                Ok(body) => ((200..400).contains(&status), status, body, String::new()),
                Err(err) => (false, status, String::new(), err),
            }
        }
        Err(ureq::Error::Status(status, response)) => match read_http_body(response) {
            Ok(body) => (false, status, body, format!("http status {status}")),
            Err(err) => (
                false,
                status,
                String::new(),
                format!("http status {status}: {err}"),
            ),
        },
        Err(err) => (false, 0, String::new(), err.to_string()),
    }
}

// ---------------------------------------------------------------------------
// the kern table

/// Builds the plugin-specific `kern` table bound into its environment.
pub fn build_kern_table(lua: &Lua, ctx: &ApiContext) -> mlua::Result<Table> {
    let kern = lua.create_table()?;

    // --- kern.commands ---------------------------------------------------------
    let commands = lua.create_table()?;
    {
        let ctx = ctx.clone();
        commands.set(
            "register",
            lua.create_function(move |lua, spec: Table| {
                if let Some(err) = denied(&ctx, Permission::Commands) {
                    return nil_err(lua, &err);
                }
                let id: String = spec.get("id")?;
                let run: mlua::Function = spec.get("run")?;
                let callback = store_fn(lua, &ctx.shared, run)?;
                let command = PluginCommand {
                    plugin: ctx.plugin_id.clone(),
                    id: id.clone(),
                    title: opt_string(&spec, "title"),
                    description: opt_string(&spec, "description"),
                    category: opt_string(&spec, "category"),
                    shortcut: spec.get::<Option<String>>("shortcut")?,
                    run: callback,
                };
                let mut shared = ctx.shared.borrow_mut();
                shared
                    .commands
                    .retain(|existing| !(existing.plugin == ctx.plugin_id && existing.id == id));
                shared.commands.push(command);
                Ok(ok_true())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        commands.set(
            "unregister",
            lua.create_function(move |_lua, id: String| {
                ctx.shared
                    .borrow_mut()
                    .commands
                    .retain(|command| !(command.plugin == ctx.plugin_id && command.id == id));
                Ok(())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        commands.set(
            "run",
            lua.create_function(move |_lua, (id, args): (String, Option<Value>)| {
                let args = args.as_ref().and_then(lua_to_json);
                ctx.effects
                    .borrow_mut()
                    .push(HostEffect::RunCommand { id, args });
                Ok(())
            })?,
        )?;
    }
    kern.set("commands", commands)?;

    // --- kern.keymaps ----------------------------------------------------------
    let keymaps = lua.create_table()?;
    {
        let ctx = ctx.clone();
        keymaps.set(
            "bind",
            lua.create_function(move |lua, (input, target): (String, Value)| {
                if let Some(err) = denied(&ctx, Permission::Keybindings) {
                    return nil_err(lua, &err);
                }
                let Some(binding) = KeyBinding::parse(&input) else {
                    return nil_err(lua, &format!("invalid key binding: {input}"));
                };
                let target = match target {
                    Value::Function(f) => KeymapTarget::Function(store_fn(lua, &ctx.shared, f)?),
                    Value::String(s) => {
                        KeymapTarget::Command(s.to_str().map(|s| s.to_string()).unwrap_or_default())
                    }
                    _ => {
                        return nil_err(lua, "keymap target must be a function or command id");
                    }
                };
                let mut shared = ctx.shared.borrow_mut();
                shared.keymaps.retain(|keymap| {
                    !(keymap.plugin == ctx.plugin_id
                        && keymap.mode == binding.mode
                        && keymap.sequence == binding.sequence)
                });
                shared.keymaps.push(PluginKeymap {
                    plugin: ctx.plugin_id.clone(),
                    mode: binding.mode,
                    sequence: binding.sequence,
                    target,
                });
                Ok(ok_true())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        keymaps.set(
            "unbind",
            lua.create_function(move |_lua, input: String| {
                if let Some(binding) = KeyBinding::parse(&input) {
                    let mut shared = ctx.shared.borrow_mut();
                    shared.keymaps.retain(|keymap| {
                        !(keymap.plugin == ctx.plugin_id
                            && keymap.mode == binding.mode
                            && keymap.sequence == binding.sequence)
                    });
                    // Unbinding a mode key blocks it there, as in Rex: it does not fall back
                    // to what the key does outside the mode.
                    if let Some(mode) = binding.mode
                        && binding.sequence.len() == 1
                        && !shared
                            .blocked
                            .iter()
                            .any(|(m, c)| m == &mode && c == &binding.sequence[0])
                    {
                        shared.blocked.push((mode, binding.sequence[0].clone()));
                    }
                }
                Ok(())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        keymaps.set(
            "mode",
            lua.create_function(move |lua, (name, opts): (String, Option<Table>)| {
                if let Some(err) = denied(&ctx, Permission::Keybindings) {
                    return nil_err(lua, &err);
                }
                if !valid_mode_name(&name) {
                    return nil_err(lua, "mode names use lowercase letters, digits, _ and -");
                }
                let exclusive = opts
                    .and_then(|opts| opts.get::<Option<bool>>("exclusive").ok().flatten())
                    .unwrap_or(false);
                ctx.shared
                    .borrow_mut()
                    .declare_mode(&ctx.plugin_id, &name, exclusive);
                Ok(ok_true())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        keymaps.set(
            "enter_mode",
            lua.create_function(move |lua, (name, opts): (String, Option<Table>)| {
                if let Some(err) = denied(&ctx, Permission::Keybindings) {
                    return nil_err(lua, &err);
                }
                if !valid_mode_name(&name) {
                    return nil_err(lua, "mode names use lowercase letters, digits, _ and -");
                }
                let once = opts
                    .and_then(|opts| opts.get::<Option<bool>>("once").ok().flatten())
                    .unwrap_or(false);
                ctx.shared.borrow_mut().enter_mode(&name, once);
                Ok(ok_true())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        keymaps.set(
            "exit_mode",
            lua.create_function(move |_lua, ()| {
                Ok(ctx.shared.borrow_mut().exit_mode().map(|entry| entry.name))
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        keymaps.set(
            "exit_all_modes",
            lua.create_function(move |_lua, ()| {
                ctx.shared.borrow_mut().exit_all_modes();
                Ok(())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        keymaps.set(
            "active_modes",
            lua.create_function(move |lua, ()| {
                let shared = ctx.shared.borrow();
                let out = lua.create_table()?;
                for (i, entry) in shared.mode_stack.iter().enumerate() {
                    let row = lua.create_table()?;
                    row.set("name", entry.name.clone())?;
                    row.set("once", entry.once)?;
                    row.set("exclusive", shared.mode_exclusive(&entry.name))?;
                    out.set(i + 1, row)?;
                }
                Ok(out)
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        keymaps.set(
            "remove_mode",
            lua.create_function(move |_lua, name: String| {
                ctx.shared.borrow_mut().remove_mode(&name);
                Ok(())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        keymaps.set(
            "list",
            lua.create_function(move |lua, ()| {
                let shared = ctx.shared.borrow();
                let out = lua.create_table()?;
                for (i, keymap) in shared.keymaps.iter().enumerate() {
                    let row = lua.create_table()?;
                    row.set(
                        "binding",
                        KeyBinding {
                            mode: keymap.mode.clone(),
                            sequence: keymap.sequence.clone(),
                        }
                        .display(),
                    )?;
                    row.set("mode", keymap.mode.clone())?;
                    if let KeymapTarget::Command(id) = &keymap.target {
                        row.set("command", id.clone())?;
                    }
                    out.set(i + 1, row)?;
                }
                Ok(out)
            })?,
        )?;
    }
    kern.set("keymaps", keymaps)?;

    // --- kern.tabs -------------------------------------------------------------
    let tabs = lua.create_table()?;
    {
        let ctx = ctx.clone();
        tabs.set(
            "list",
            lua.create_function(move |lua, ()| {
                let snapshot = ctx.snapshot.borrow();
                let out = lua.create_table()?;
                for (i, tab) in snapshot.tabs.iter().enumerate() {
                    let row = lua.create_table()?;
                    row.set("id", tab.id)?;
                    row.set("title", tab.title.clone())?;
                    row.set("pinned", tab.pinned)?;
                    row.set("active", tab.active)?;
                    out.set(i + 1, row)?;
                }
                Ok(out)
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        tabs.set(
            "active",
            lua.create_function(move |_lua, ()| Ok(ctx.snapshot.borrow().active_tab))?,
        )?;
    }
    {
        let ctx = ctx.clone();
        tabs.set(
            "new",
            lua.create_function(move |lua, ()| {
                if let Some(err) = denied(&ctx, Permission::Commands) {
                    return nil_err(lua, &err);
                }
                ctx.effects.borrow_mut().push(HostEffect::NewTab);
                Ok(ok_true())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        tabs.set(
            "focus",
            lua.create_function(move |lua, tab: usize| {
                if let Some(err) = denied(&ctx, Permission::Commands) {
                    return nil_err(lua, &err);
                }
                ctx.effects.borrow_mut().push(HostEffect::FocusTab(tab));
                Ok(ok_true())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        tabs.set(
            "rename",
            lua.create_function(move |lua, (tab, name): (usize, String)| {
                if let Some(err) = denied(&ctx, Permission::Commands) {
                    return nil_err(lua, &err);
                }
                ctx.effects
                    .borrow_mut()
                    .push(HostEffect::RenameTab(tab, name));
                Ok(ok_true())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        tabs.set(
            "pin",
            lua.create_function(move |lua, (tab, pinned): (usize, bool)| {
                if let Some(err) = denied(&ctx, Permission::Commands) {
                    return nil_err(lua, &err);
                }
                ctx.effects
                    .borrow_mut()
                    .push(HostEffect::PinTab(tab, pinned));
                Ok(ok_true())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        tabs.set(
            "close",
            lua.create_function(move |lua, tab: usize| {
                if let Some(err) = denied(&ctx, Permission::Commands) {
                    return nil_err(lua, &err);
                }
                ctx.effects.borrow_mut().push(HostEffect::CloseTab(tab));
                Ok(ok_true())
            })?,
        )?;
    }
    kern.set("tabs", tabs)?;

    // --- kern.panes ------------------------------------------------------------
    let panes = lua.create_table()?;
    {
        let ctx = ctx.clone();
        panes.set(
            "active",
            lua.create_function(move |_lua, ()| Ok(ctx.snapshot.borrow().active_pane))?,
        )?;
    }
    {
        let ctx = ctx.clone();
        panes.set(
            "list",
            lua.create_function(move |lua, ()| {
                let snapshot = ctx.snapshot.borrow();
                let out = lua.create_table()?;
                for (i, pane) in snapshot.panes.iter().enumerate() {
                    let row = lua.create_table()?;
                    row.set("id", pane.id)?;
                    row.set("tab", pane.tab)?;
                    row.set("title", pane.title.clone())?;
                    row.set("active", pane.active)?;
                    row.set("weight", pane.weight)?;
                    row.set("zoomed", pane.zoomed)?;
                    out.set(i + 1, row)?;
                }
                Ok(out)
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        panes.set(
            "split",
            lua.create_function(move |lua, ()| {
                if let Some(err) = denied(&ctx, Permission::Commands) {
                    return nil_err(lua, &err);
                }
                ctx.effects.borrow_mut().push(HostEffect::SplitPane);
                Ok(ok_true())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        panes.set(
            "zoom",
            lua.create_function(move |lua, pane: Option<usize>| {
                if let Some(err) = denied(&ctx, Permission::Commands) {
                    return nil_err(lua, &err);
                }
                let pane = pane
                    .or(ctx.snapshot.borrow().active_pane)
                    .unwrap_or_default();
                ctx.effects.borrow_mut().push(HostEffect::ToggleZoom(pane));
                Ok(ok_true())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        panes.set(
            "resize",
            lua.create_function(move |lua, (delta, pane): (f32, Option<usize>)| {
                if let Some(err) = denied(&ctx, Permission::Commands) {
                    return nil_err(lua, &err);
                }
                let pane = pane
                    .or(ctx.snapshot.borrow().active_pane)
                    .unwrap_or_default();
                ctx.effects
                    .borrow_mut()
                    .push(HostEffect::ResizePane { pane, delta });
                Ok(ok_true())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        panes.set(
            "balance",
            lua.create_function(move |lua, ()| {
                if let Some(err) = denied(&ctx, Permission::Commands) {
                    return nil_err(lua, &err);
                }
                ctx.effects.borrow_mut().push(HostEffect::BalancePanes);
                Ok(ok_true())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        panes.set(
            "close",
            lua.create_function(move |lua, pane: usize| {
                if let Some(err) = denied(&ctx, Permission::Commands) {
                    return nil_err(lua, &err);
                }
                ctx.effects.borrow_mut().push(HostEffect::ClosePane(pane));
                Ok(ok_true())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        panes.set(
            "send_text",
            lua.create_function(move |lua, (pane, text): (usize, String)| {
                if let Some(err) = denied(&ctx, Permission::PtyWrite) {
                    return nil_err(lua, &err);
                }
                ctx.effects
                    .borrow_mut()
                    .push(HostEffect::SendText { pane, text });
                Ok(ok_true())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        panes.set(
            "paste",
            lua.create_function(move |lua, (pane, text): (usize, String)| {
                if let Some(err) = denied(&ctx, Permission::PtyWrite) {
                    return nil_err(lua, &err);
                }
                ctx.effects
                    .borrow_mut()
                    .push(HostEffect::Paste { pane, text });
                Ok(ok_true())
            })?,
        )?;
    }
    macro_rules! pane_read {
        ($name:literal, $field:ident) => {{
            let ctx = ctx.clone();
            panes.set(
                $name,
                lua.create_function(move |lua, pane: usize| {
                    if let Some(err) = denied(&ctx, Permission::PtyRead) {
                        return nil_err(lua, &err);
                    }
                    let text = {
                        let snapshot = ctx.snapshot.borrow();
                        snapshot
                            .panes
                            .iter()
                            .find(|info| info.id == pane)
                            .and_then(|info| info.$field.clone())
                    };
                    Ok(single(match text {
                        Some(text) => mlua_string(lua, text.as_str()),
                        None => Value::Nil,
                    }))
                })?,
            )?;
        }};
    }
    pane_read!("screen_text", screen_text);
    pane_read!("selection", selection);
    {
        let ctx = ctx.clone();
        panes.set(
            "activity",
            lua.create_function(move |lua, pane: usize| {
                let activity = {
                    let snapshot = ctx.snapshot.borrow();
                    snapshot
                        .panes
                        .iter()
                        .find(|info| info.id == pane)
                        .and_then(|info| info.activity)
                };
                let Some(activity) = activity else {
                    return Ok(single(Value::Nil));
                };
                let table = lua.create_table()?;
                table.set("state", activity.state)?;
                table.set("heuristic", activity.heuristic)?;
                if let Some(progress) = activity.progress {
                    table.set("progress", progress)?;
                }
                Ok(single(Value::Table(table)))
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        panes.set(
            "program_status",
            lua.create_function(move |lua, pane: usize| {
                let program = {
                    let snapshot = ctx.snapshot.borrow();
                    snapshot
                        .panes
                        .iter()
                        .find(|info| info.id == pane)
                        .and_then(|info| info.program.clone())
                };
                let Some(program) = program else {
                    return Ok(single(Value::Nil));
                };
                let table = lua.create_table()?;
                table.set("state", program.state)?;
                for (key, value) in [
                    ("app", program.app),
                    ("title", program.title),
                    ("msg", program.msg),
                ] {
                    if let Some(value) = value {
                        table.set(key, value)?;
                    }
                }
                Ok(single(Value::Table(table)))
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        panes.set(
            "cwd",
            lua.create_function(move |lua, pane: usize| {
                if let Some(err) = denied(&ctx, Permission::PtyRead) {
                    return nil_err(lua, &err);
                }
                let cwd = {
                    let snapshot = ctx.snapshot.borrow();
                    snapshot
                        .panes
                        .iter()
                        .find(|info| info.id == pane)
                        .and_then(|info| info.cwd.clone())
                };
                Ok(single(match cwd {
                    Some(cwd) => mlua_string(lua, &cwd),
                    None => Value::Nil,
                }))
            })?,
        )?;
    }
    kern.set("panes", panes)?;

    // --- kern.events -----------------------------------------------------------
    let events = lua.create_table()?;
    {
        let ctx = ctx.clone();
        events.set(
            "on",
            lua.create_function(move |lua, (event, f): (String, mlua::Function)| {
                if let Some(err) = denied(&ctx, Permission::Events) {
                    return nil_err(lua, &err);
                }
                let callback = store_fn(lua, &ctx.shared, f)?;
                let id = ctx.shared.borrow_mut().alloc_id();
                ctx.shared.borrow_mut().events.push(EventSub {
                    id,
                    plugin: ctx.plugin_id.clone(),
                    event,
                    callback,
                });
                Ok(single(Value::Integer(id as i64)))
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        events.set(
            "off",
            lua.create_function(move |_lua, sub_id: i64| {
                ctx.shared
                    .borrow_mut()
                    .events
                    .retain(|sub| !(sub.id == sub_id as u64 && sub.plugin == ctx.plugin_id));
                Ok(())
            })?,
        )?;
    }
    kern.set("events", events)?;

    // --- kern.ui ---------------------------------------------------------------
    let ui = lua.create_table()?;
    {
        let ctx = ctx.clone();
        ui.set(
            "toast",
            lua.create_function(move |lua, msg: String| {
                if let Some(err) = denied(&ctx, Permission::Ui) {
                    return nil_err(lua, &err);
                }
                ctx.effects.borrow_mut().push(HostEffect::Toast(msg));
                Ok(ok_true())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        ui.set(
            "notify",
            lua.create_function(move |lua, (title, body): (String, String)| {
                if let Some(err) = denied(&ctx, Permission::Notifications) {
                    return nil_err(lua, &err);
                }
                ctx.effects
                    .borrow_mut()
                    .push(HostEffect::Notify { title, body });
                Ok(ok_true())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        ui.set(
            "set_header_badge",
            lua.create_function(move |lua, (id, spec): (String, Table)| {
                if let Some(err) = denied(&ctx, Permission::Ui) {
                    return nil_err(lua, &err);
                }
                let on_click_fn = spec.raw_get::<Option<mlua::Function>>("on_click")?;
                let text = opt_string(&spec, "text");
                let tone = opt_string(&spec, "tone");
                let tooltip = opt_string(&spec, "tooltip");
                let on_click = on_click_fn
                    .map(|f| store_fn(lua, &ctx.shared, f))
                    .transpose()?;
                if let Some(cb) = on_click {
                    ctx.shared
                        .borrow_mut()
                        .callbacks
                        .insert(cb, ctx.plugin_id.clone());
                }
                ctx.shared.borrow_mut().header_badges.insert(
                    id,
                    HeaderBadge {
                        plugin: ctx.plugin_id.clone(),
                        text,
                        tone,
                        tooltip,
                        on_click,
                    },
                );
                Ok(ok_true())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        ui.set(
            "remove_header_badge",
            lua.create_function(move |_lua, id: String| {
                ctx.shared.borrow_mut().header_badges.remove(&id);
                Ok(())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        ui.set(
            "set_sidebar_badge",
            lua.create_function(move |lua, (tab, id, spec): (usize, String, Table)| {
                if let Some(err) = denied(&ctx, Permission::Ui) {
                    return nil_err(lua, &err);
                }
                let text = opt_string(&spec, "text");
                let tone = opt_string(&spec, "tone");
                ctx.shared.borrow_mut().sidebar_badges.insert(
                    (tab, id),
                    SidebarBadge {
                        plugin: ctx.plugin_id.clone(),
                        text,
                        tone,
                    },
                );
                Ok(ok_true())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        ui.set(
            "clear_sidebar_badge",
            lua.create_function(move |_lua, (tab, id): (usize, String)| {
                ctx.shared.borrow_mut().sidebar_badges.remove(&(tab, id));
                Ok(())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        ui.set(
            "set_status",
            lua.create_function(move |lua, (id, spec): (String, Table)| {
                if let Some(err) = denied(&ctx, Permission::Ui) {
                    return nil_err(lua, &err);
                }
                let on_click_fn = spec.raw_get::<Option<mlua::Function>>("on_click")?;
                let align = match opt_string(&spec, "align").as_str() {
                    "right" => String::from("right"),
                    _ => String::from("left"),
                };
                let text = opt_string(&spec, "text");
                let tone = opt_string(&spec, "tone");
                let tooltip = opt_string(&spec, "tooltip");
                let on_click = on_click_fn
                    .map(|f| store_fn(lua, &ctx.shared, f))
                    .transpose()?;
                if let Some(cb) = on_click {
                    ctx.shared
                        .borrow_mut()
                        .callbacks
                        .insert(cb, ctx.plugin_id.clone());
                }
                ctx.shared.borrow_mut().status_items.insert(
                    id,
                    StatusItem {
                        plugin: ctx.plugin_id.clone(),
                        text,
                        tone,
                        tooltip,
                        align,
                        on_click,
                    },
                );
                Ok(ok_true())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        ui.set(
            "clear_status",
            lua.create_function(move |_lua, id: String| {
                ctx.shared.borrow_mut().status_items.remove(&id);
                Ok(())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        ui.set(
            "open_modal",
            lua.create_function(move |lua, spec: Table| {
                if let Some(err) = denied(&ctx, Permission::Ui) {
                    return nil_err(lua, &err);
                }
                let mut modal = ModalSpec {
                    plugin: ctx.plugin_id.clone(),
                    id: opt_string(&spec, "id"),
                    title: opt_string(&spec, "title"),
                    kind: {
                        let kind = opt_string(&spec, "kind");
                        if kind.is_empty() {
                            String::from("list")
                        } else {
                            kind
                        }
                    },
                    items: table_strings(&spec, "items"),
                    placeholder: opt_string(&spec, "placeholder"),
                    body: opt_string(&spec, "body"),
                    confirm_label: {
                        let label = opt_string(&spec, "confirm_label");
                        if label.is_empty() {
                            String::from("OK")
                        } else {
                            label
                        }
                    },
                    cancel_label: {
                        let label = opt_string(&spec, "cancel_label");
                        if label.is_empty() {
                            String::from("Cancel")
                        } else {
                            label
                        }
                    },
                    ..ModalSpec::default()
                };
                for key in ["on_submit", "on_select", "on_cancel"] {
                    if let Some(f) = spec.get::<Option<mlua::Function>>(key)? {
                        let cb = store_fn(lua, &ctx.shared, f)?;
                        ctx.shared
                            .borrow_mut()
                            .callbacks
                            .insert(cb, ctx.plugin_id.clone());
                        match key {
                            "on_submit" => modal.on_submit = Some(cb),
                            "on_select" => modal.on_select = Some(cb),
                            _ => modal.on_cancel = Some(cb),
                        }
                    }
                }
                ctx.effects
                    .borrow_mut()
                    .push(HostEffect::OpenModal(Box::new(modal)));
                Ok(ok_true())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        ui.set(
            "open_palette",
            lua.create_function(move |lua, ()| {
                if let Some(err) = denied(&ctx, Permission::Ui) {
                    return nil_err(lua, &err);
                }
                ctx.effects.borrow_mut().push(HostEffect::OpenPalette);
                Ok(ok_true())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        ui.set(
            "close_modal",
            lua.create_function(move |_lua, ()| {
                ctx.effects.borrow_mut().push(HostEffect::CloseModal);
                Ok(())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        ui.set(
            "open_panel",
            lua.create_function(move |lua, spec: Table| {
                if let Some(err) = denied(&ctx, Permission::Ui) {
                    return nil_err(lua, &err);
                }
                let mut panel = PanelSpec {
                    plugin: ctx.plugin_id.clone(),
                    id: opt_string(&spec, "id"),
                    title: opt_string(&spec, "title"),
                    lines: panel_lines(spec.get::<Option<Table>>("lines")?)?,
                    placeholder: opt_string(&spec, "placeholder"),
                    hint: opt_string(&spec, "hint"),
                    input: opt_string(&spec, "input"),
                    passive: spec.get::<Option<bool>>("passive")?.unwrap_or(false),
                    mode: opt_string(&spec, "mode"),
                    ..PanelSpec::default()
                };
                for key in ["on_submit", "on_close"] {
                    if let Some(f) = spec.get::<Option<mlua::Function>>(key)? {
                        let cb = store_fn(lua, &ctx.shared, f)?;
                        ctx.shared
                            .borrow_mut()
                            .callbacks
                            .insert(cb, ctx.plugin_id.clone());
                        match key {
                            "on_submit" => panel.on_submit = Some(cb),
                            _ => panel.on_close = Some(cb),
                        }
                    }
                }
                ctx.effects
                    .borrow_mut()
                    .push(HostEffect::OpenPanel(Box::new(panel)));
                Ok(ok_true())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        ui.set(
            "update_panel",
            lua.create_function(move |lua, patch: Table| {
                if let Some(err) = denied(&ctx, Permission::Ui) {
                    return nil_err(lua, &err);
                }
                let lines = match patch.raw_get::<Option<Table>>("lines")? {
                    Some(list) => Some(panel_lines(Some(list))?),
                    None => None,
                };
                let append = panel_lines(patch.raw_get::<Option<Table>>("append")?)?;
                let title = patch.raw_get::<Option<String>>("title")?;
                ctx.effects
                    .borrow_mut()
                    .push(HostEffect::UpdatePanel(PanelPatch {
                        plugin: ctx.plugin_id.clone(),
                        title,
                        lines,
                        append,
                    }));
                Ok(ok_true())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        ui.set(
            "close_panel",
            lua.create_function(move |_lua, ()| {
                ctx.effects.borrow_mut().push(HostEffect::ClosePanel);
                Ok(())
            })?,
        )?;
    }
    // Sugar over `open_modal`: a callback-shaped input and picker.
    let install_ui_helpers: mlua::Function = lua
        .load(
            r#"
            return function(ui)
                function ui.input(opts, on_submit)
                    opts = opts or {}
                    return ui.open_modal({
                        id = opts.id or "input",
                        kind = "input",
                        title = opts.title or "Input",
                        placeholder = opts.placeholder or "",
                        body = opts.value or "",
                        confirm_label = opts.confirm_label,
                        cancel_label = opts.cancel_label,
                        on_submit = on_submit or opts.on_submit,
                        on_cancel = opts.on_cancel,
                    })
                end
                function ui.pick(opts, on_select)
                    opts = opts or {}
                    return ui.open_modal({
                        id = opts.id or "pick",
                        kind = "list",
                        title = opts.title or "Pick",
                        items = opts.items or {},
                        on_select = on_select or opts.on_select,
                        on_cancel = opts.on_cancel,
                    })
                end
            end
            "#,
        )
        .eval()?;
    install_ui_helpers.call::<()>(&ui)?;
    kern.set("ui", ui)?;

    // --- kern.themes -----------------------------------------------------------
    let themes = lua.create_table()?;
    {
        let ctx = ctx.clone();
        themes.set(
            "register",
            lua.create_function(move |lua, (name, palette): (String, Table)| {
                if let Some(err) = denied(&ctx, Permission::Themes) {
                    return nil_err(lua, &err);
                }
                let color_of = |key: &str| -> Option<[u8; 3]> {
                    palette
                        .get::<Option<String>>(key)
                        .ok()
                        .flatten()
                        .and_then(|s| parse_hex_color(&s))
                };
                let mut ansi = [[0u8; 3]; 16];
                if let Ok(Some(list)) = palette.get::<Option<Table>>("ansi") {
                    for (i, slot) in ansi.iter_mut().enumerate() {
                        if let Ok(hex) = list.get::<String>(i + 1)
                            && let Some(rgb) = parse_hex_color(&hex)
                        {
                            *slot = rgb;
                        }
                    }
                }
                let theme = crate::config::theme::CustomTheme {
                    name: name.clone(),
                    dark: palette.get::<Option<bool>>("dark")?.unwrap_or(true),
                    fg: color_of("fg").unwrap_or([230, 230, 234]),
                    bg: color_of("bg").unwrap_or([35, 35, 40]),
                    cursor: color_of("cursor").unwrap_or([230, 230, 234]),
                    selection: color_of("selection").unwrap_or([80, 80, 90]),
                    ansi,
                };
                ctx.shared.borrow_mut().themes.insert(name, theme);
                Ok(ok_true())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        themes.set(
            "apply",
            lua.create_function(move |lua, name: String| {
                if let Some(err) = denied(&ctx, Permission::Themes) {
                    return nil_err(lua, &err);
                }
                ctx.effects.borrow_mut().push(HostEffect::ApplyTheme(name));
                Ok(ok_true())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        themes.set(
            "current",
            lua.create_function(move |_lua, ()| Ok(ctx.shared.borrow().active_theme.clone()))?,
        )?;
    }
    kern.set("themes", themes)?;

    // --- kern.icons ------------------------------------------------------------
    let icons = lua.create_table()?;
    {
        let ctx = ctx.clone();
        icons.set(
            "register_app_icon",
            lua.create_function(move |lua, spec: Table| {
                if let Some(err) = denied(&ctx, Permission::Icons) {
                    return nil_err(lua, &err);
                }
                let icon = AppIconReg {
                    plugin: ctx.plugin_id.clone(),
                    id: opt_string(&spec, "id"),
                    match_commands: table_strings(&spec, "match_commands"),
                    match_titles: table_strings(&spec, "match_titles"),
                    svg_path: opt_string(&spec, "svg_path"),
                    color: spec.get::<Option<String>>("color")?,
                    bg: spec.get::<Option<String>>("bg")?,
                };
                let mut shared = ctx.shared.borrow_mut();
                shared
                    .icons
                    .retain(|existing| !(existing.plugin == icon.plugin && existing.id == icon.id));
                shared.icons.push(icon);
                Ok(ok_true())
            })?,
        )?;
    }
    kern.set("icons", icons)?;

    // --- kern.links ------------------------------------------------------------
    let links = lua.create_table()?;
    {
        let ctx = ctx.clone();
        links.set(
            "register_matcher",
            lua.create_function(move |lua, spec: Table| {
                if let Some(err) = denied(&ctx, Permission::Links) {
                    return nil_err(lua, &err);
                }
                let pattern: String = spec.get("pattern")?;
                let regex = match regex::Regex::new(&pattern) {
                    Ok(regex) => regex,
                    Err(err) => return nil_err(lua, &format!("invalid regex: {err}")),
                };
                let on_click = spec
                    .get::<Option<mlua::Function>>("on_click")?
                    .map(|f| store_fn(lua, &ctx.shared, f))
                    .transpose()?;
                let id = opt_string(&spec, "id");
                let mut shared = ctx.shared.borrow_mut();
                shared
                    .link_matchers
                    .retain(|matcher| !(matcher.plugin == ctx.plugin_id && matcher.id == id));
                shared.link_matchers.push(LinkMatcher {
                    plugin: ctx.plugin_id.clone(),
                    id,
                    regex,
                    on_click,
                });
                Ok(ok_true())
            })?,
        )?;
    }
    kern.set("links", links)?;

    // --- kern.clipboard --------------------------------------------------------
    let clipboard = lua.create_table()?;
    {
        let ctx = ctx.clone();
        clipboard.set(
            "write",
            lua.create_function(move |lua, text: String| {
                if let Some(err) = denied(&ctx, Permission::Clipboard) {
                    return nil_err(lua, &err);
                }
                ctx.effects
                    .borrow_mut()
                    .push(HostEffect::ClipboardWrite(text));
                Ok(ok_true())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        clipboard.set(
            "read",
            lua.create_function(move |lua, f: mlua::Function| {
                if let Some(err) = denied(&ctx, Permission::Clipboard) {
                    return nil_err(lua, &err);
                }
                let cb = store_fn(lua, &ctx.shared, f)?;
                ctx.shared
                    .borrow_mut()
                    .callbacks
                    .insert(cb, ctx.plugin_id.clone());
                ctx.effects.borrow_mut().push(HostEffect::ClipboardRead(cb));
                Ok(ok_true())
            })?,
        )?;
    }
    kern.set("clipboard", clipboard)?;

    // --- kern.storage ----------------------------------------------------------
    let storage = lua.create_table()?;
    {
        let ctx = ctx.clone();
        storage.set(
            "get",
            lua.create_function(move |lua, key: String| {
                if let Some(err) = denied(&ctx, Permission::Storage) {
                    return nil_err(lua, &err);
                }
                let store = read_store(&ctx.data_dir);
                Ok(single(match store.get(&key) {
                    Some(value) => lua.to_value(value)?,
                    None => Value::Nil,
                }))
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        storage.set(
            "set",
            lua.create_function(move |lua, (key, value): (String, Value)| {
                if let Some(err) = denied(&ctx, Permission::Storage) {
                    return nil_err(lua, &err);
                }
                let Some(json) = lua_to_json(&value) else {
                    return nil_err(lua, "value is not serializable");
                };
                let mut store = read_store(&ctx.data_dir);
                store.insert(key, json);
                if let Err(err) = write_store(&ctx.data_dir, store) {
                    return nil_err(lua, &format!("could not persist store: {err}"));
                }
                Ok(ok_true())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        storage.set(
            "delete",
            lua.create_function(move |lua, key: String| {
                if let Some(err) = denied(&ctx, Permission::Storage) {
                    return nil_err(lua, &err);
                }
                let mut store = read_store(&ctx.data_dir);
                store.remove(&key);
                if let Err(err) = write_store(&ctx.data_dir, store) {
                    return nil_err(lua, &format!("could not persist store: {err}"));
                }
                Ok(ok_true())
            })?,
        )?;
    }
    kern.set("storage", storage)?;

    // --- kern.config -----------------------------------------------------------
    let config = lua.create_table()?;
    {
        let ctx = ctx.clone();
        config.set(
            "get",
            lua.create_function(move |lua, (key, default): (String, Option<Value>)| {
                let stored = ctx.config.borrow().get(&key).and_then(toml_to_json);
                if let Some(json) = stored {
                    return Ok(single(lua.to_value(&json)?));
                }
                Ok(single(default.unwrap_or(Value::Nil)))
            })?,
        )?;
    }
    kern.set("config", config)?;

    // --- kern.timers -----------------------------------------------------------
    let timers = lua.create_table()?;
    fn spawn_timer(
        ctx: &ApiContext,
        lua: &Lua,
        ms: u64,
        f: mlua::Function,
        interval: bool,
    ) -> mlua::Result<MultiValue> {
        let key_id = store_fn(lua, &ctx.shared, f)?;
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let timer_id = {
            let mut shared = ctx.shared.borrow_mut();
            let timer_id = shared.alloc_id();
            shared.timers.insert(
                timer_id,
                TimerEntry {
                    plugin: ctx.plugin_id.clone(),
                    key_id,
                    cancel: cancel.clone(),
                    interval,
                },
            );
            timer_id
        };
        let tx = ctx.async_tx.clone();
        let waker = ctx.waker.clone();
        std::thread::spawn(move || {
            let wake = || {
                if tx.send(PluginAsyncEvent::TimerFired(timer_id)).is_ok()
                    && let Some(waker) = &waker
                {
                    waker();
                }
            };
            if interval {
                loop {
                    std::thread::sleep(std::time::Duration::from_millis(ms.max(10)));
                    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                        break;
                    }
                    wake();
                }
            } else {
                std::thread::sleep(std::time::Duration::from_millis(ms.max(1)));
                if !cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    wake();
                }
            }
        });
        Ok(single(Value::Integer(timer_id as i64)))
    }
    {
        let ctx = ctx.clone();
        timers.set(
            "set_timeout",
            lua.create_function(move |lua, (ms, f): (u64, mlua::Function)| {
                spawn_timer(&ctx, lua, ms, f, false)
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        timers.set(
            "set_interval",
            lua.create_function(move |lua, (ms, f): (u64, mlua::Function)| {
                spawn_timer(&ctx, lua, ms, f, true)
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        timers.set(
            "clear",
            lua.create_function(move |_lua, id: i64| {
                let mut shared = ctx.shared.borrow_mut();
                if let Some(timer) = shared.timers.remove(&(id as u64)) {
                    timer
                        .cancel
                        .store(true, std::sync::atomic::Ordering::Relaxed);
                }
                Ok(())
            })?,
        )?;
    }
    kern.set("timers", timers)?;

    // --- kern.process ----------------------------------------------------------
    let process = lua.create_table()?;
    {
        let ctx = ctx.clone();
        process.set(
            "exec",
            lua.create_function(
                move |lua,
                      (cmd, args, opts, callback): (
                    String,
                    Option<Table>,
                    Option<Table>,
                    mlua::Function,
                )| {
                    if let Some(err) = denied(&ctx, Permission::ProcessExec) {
                        return nil_err(lua, &err);
                    }
                    let argv: Vec<String> = args
                        .map(|table| {
                            table
                                .sequence_values::<String>()
                                .filter_map(Result::ok)
                                .collect()
                        })
                        .unwrap_or_default();
                    let cwd = opts
                        .as_ref()
                        .and_then(|t| t.get::<Option<String>>("cwd").ok().flatten());
                    let timeout_ms = opts
                        .as_ref()
                        .and_then(|t| t.get::<Option<u64>>("timeout_ms").ok().flatten())
                        .unwrap_or(15_000)
                        .max(100);
                    let cb = store_fn(lua, &ctx.shared, callback)?;
                    ctx.shared
                        .borrow_mut()
                        .callbacks
                        .insert(cb, ctx.plugin_id.clone());
                    let tx = ctx.async_tx.clone();
                    let waker = ctx.waker.clone();
                    std::thread::spawn(move || {
                        let (ok, stdout, stderr, code) =
                            run_process(&cmd, &argv, cwd.as_deref(), timeout_ms);
                        let _ = tx.send(PluginAsyncEvent::ExecResult {
                            callback: cb,
                            ok,
                            stdout,
                            stderr,
                            code,
                        });
                        if let Some(waker) = &waker {
                            waker();
                        }
                    });
                    Ok(ok_true())
                },
            )?,
        )?;
    }
    {
        let ctx = ctx.clone();
        process.set(
            "spawn",
            lua.create_function(
                move |lua,
                      (cmd, args, opts, callbacks): (
                    String,
                    Option<Table>,
                    Option<Table>,
                    Option<Table>,
                )| {
                    if let Some(err) = denied(&ctx, Permission::ProcessExec) {
                        return nil_err(lua, &err);
                    }
                    let argv: Vec<String> = args
                        .map(|table| {
                            table
                                .sequence_values::<String>()
                                .filter_map(Result::ok)
                                .collect()
                        })
                        .unwrap_or_default();
                    let cwd = opts
                        .as_ref()
                        .and_then(|t| t.get::<Option<String>>("cwd").ok().flatten());
                    let mut command = std::process::Command::new(&cmd);
                    command.args(&argv);
                    if let Some(cwd) = cwd.as_deref() {
                        command.current_dir(cwd);
                    }
                    command
                        .stdin(std::process::Stdio::piped())
                        .stdout(std::process::Stdio::piped())
                        .stderr(std::process::Stdio::piped());
                    let mut child = match command.spawn() {
                        Ok(child) => child,
                        Err(err) => return nil_err(lua, &err.to_string()),
                    };
                    let stdout = child.stdout.take();
                    let stderr = child.stderr.take();
                    let stdin = child.stdin.take();
                    let permits = Arc::new(LinePermits::new());
                    let mut on_line = None;
                    let mut on_exit = None;
                    for key in ["on_line", "on_exit"] {
                        if let Some(f) = callbacks
                            .as_ref()
                            .and_then(|t| t.get::<Option<mlua::Function>>(key).ok().flatten())
                        {
                            let f = if key == "on_line" {
                                let permits = permits.clone();
                                lua.create_function(move |_, args: MultiValue| {
                                    struct Release(Arc<LinePermits>);
                                    impl Drop for Release {
                                        fn drop(&mut self) {
                                            self.0.release();
                                        }
                                    }
                                    let _release = Release(permits.clone());
                                    f.call::<MultiValue>(args)
                                })?
                            } else {
                                f
                            };
                            let cb = store_fn(lua, &ctx.shared, f)?;
                            ctx.shared
                                .borrow_mut()
                                .callbacks
                                .insert(cb, ctx.plugin_id.clone());
                            match key {
                                "on_line" => on_line = Some(cb),
                                _ => on_exit = Some(cb),
                            }
                        }
                    }
                    let handle = ctx.shared.borrow_mut().alloc_id();
                    let open_streams =
                        u8::from(stdout.is_some()) | (u8::from(stderr.is_some()) << 1);
                    ctx.shared.borrow_mut().processes.insert(
                        handle,
                        ChildProcess {
                            plugin: ctx.plugin_id.clone(),
                            child,
                            stdin,
                            on_line,
                            on_exit,
                            open_streams,
                        },
                    );
                    // Reader threads deliver every line, then a closed marker: the
                    // exit callback only runs once both streams are drained.
                    let line_permits = on_line.map(|_| permits.clone());
                    if let Some(stdout) = stdout {
                        spawn_reader(
                            stdout,
                            handle,
                            1,
                            ctx.async_tx.clone(),
                            ctx.waker.clone(),
                            line_permits.clone(),
                        );
                    }
                    if let Some(stderr) = stderr {
                        spawn_reader(
                            stderr,
                            handle,
                            2,
                            ctx.async_tx.clone(),
                            ctx.waker.clone(),
                            line_permits,
                        );
                    }
                    Ok(single(Value::Integer(handle as i64)))
                },
            )?,
        )?;
    }
    {
        let ctx = ctx.clone();
        process.set(
            "write",
            lua.create_function(move |lua, (handle, text): (u64, String)| {
                if let Some(err) = denied(&ctx, Permission::ProcessExec) {
                    return nil_err(lua, &err);
                }
                let mut shared = ctx.shared.borrow_mut();
                let Some(entry) = shared.processes.get_mut(&handle) else {
                    return nil_err(lua, "unknown process handle");
                };
                if entry.plugin != ctx.plugin_id {
                    return nil_err(lua, "unknown process handle");
                }
                let Some(stdin) = entry.stdin.as_mut() else {
                    return nil_err(lua, "the process has no stdin");
                };
                match stdin
                    .write_all(text.as_bytes())
                    .and_then(|()| stdin.flush())
                {
                    Ok(()) => Ok(ok_true()),
                    Err(err) => nil_err(lua, &err.to_string()),
                }
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        process.set(
            "close_stdin",
            lua.create_function(move |lua, handle: u64| {
                let mut shared = ctx.shared.borrow_mut();
                let Some(entry) = shared.processes.get_mut(&handle) else {
                    return nil_err(lua, "unknown process handle");
                };
                if entry.plugin != ctx.plugin_id {
                    return nil_err(lua, "unknown process handle");
                }
                entry.stdin.take();
                Ok(ok_true())
            })?,
        )?;
    }
    {
        let ctx = ctx.clone();
        process.set(
            "kill",
            lua.create_function(move |lua, handle: u64| {
                if let Some(err) = denied(&ctx, Permission::ProcessExec) {
                    return nil_err(lua, &err);
                }
                let mut shared = ctx.shared.borrow_mut();
                let Some(entry) = shared.processes.get_mut(&handle) else {
                    return nil_err(lua, "unknown process handle");
                };
                if entry.plugin != ctx.plugin_id {
                    return nil_err(lua, "unknown process handle");
                }
                match entry.child.kill() {
                    Ok(()) => Ok(ok_true()),
                    Err(err) => nil_err(lua, &err.to_string()),
                }
            })?,
        )?;
    }
    kern.set("process", process)?;

    // --- kern.http -------------------------------------------------------------
    let http = lua.create_table()?;
    {
        let ctx = ctx.clone();
        http.set(
            "request",
            lua.create_function(move |lua, (opts, callback): (Table, mlua::Function)| {
                if let Some(err) = denied(&ctx, Permission::NetHttp) {
                    return nil_err(lua, &err);
                }
                let method = {
                    let method = opt_string(&opts, "method");
                    if method.is_empty() {
                        String::from("GET")
                    } else {
                        method.to_ascii_uppercase()
                    }
                };
                let url: String = opts.get("url")?;
                let body = opts.get::<Option<String>>("body")?;
                let timeout_ms = opts
                    .get::<Option<u64>>("timeout_ms")?
                    .unwrap_or(15_000)
                    .max(100);
                let mut headers: Vec<(String, String)> = Vec::new();
                if let Some(table) = opts.get::<Option<Table>>("headers")? {
                    for pair in table.pairs::<String, String>().flatten() {
                        headers.push(pair);
                    }
                }
                let cb = store_fn(lua, &ctx.shared, callback)?;
                ctx.shared
                    .borrow_mut()
                    .callbacks
                    .insert(cb, ctx.plugin_id.clone());
                let tx = ctx.async_tx.clone();
                let waker = ctx.waker.clone();
                std::thread::spawn(move || {
                    let (ok, status, body, error) =
                        run_http(&method, &url, &headers, body.as_deref(), timeout_ms);
                    let _ = tx.send(PluginAsyncEvent::HttpResult {
                        callback: cb,
                        ok,
                        status,
                        body,
                        error,
                    });
                    if let Some(waker) = &waker {
                        waker();
                    }
                });
                Ok(ok_true())
            })?,
        )?;
    }
    kern.set("http", http)?;

    // --- kern.json ---------------------------------------------------------------
    let json = lua.create_table()?;
    json.set(
        "encode",
        lua.create_function(move |lua, value: Value| {
            Ok(single(
                match lua_to_json(&value).and_then(|json| serde_json::to_string(&json).ok()) {
                    Some(text) => mlua_string(lua, &text),
                    None => Value::Nil,
                },
            ))
        })?,
    )?;
    json.set(
        "decode",
        lua.create_function(move |lua, text: String| {
            Ok(single(
                match serde_json::from_str::<serde_json::Value>(&text) {
                    Ok(value) => lua.to_value(&value)?,
                    Err(_) => Value::Nil,
                },
            ))
        })?,
    )?;
    // An empty Lua table is ambiguous; this marks it as a JSON array so
    // protocols that require `[]` (ACP's mcpServers, for one) get one.
    json.set(
        "array",
        lua.create_function(move |lua, values: Option<Table>| {
            let out = lua.create_table()?;
            if let Some(values) = values {
                for (index, value) in values.sequence_values::<Value>().enumerate() {
                    out.raw_set(index + 1, value?)?;
                }
            }
            out.set_metatable(Some(lua.array_metatable()));
            Ok(out)
        })?,
    )?;
    kern.set("json", json)?;

    // --- kern.log ----------------------------------------------------------------
    let log = lua.create_table()?;
    macro_rules! log_fn {
        ($name:literal, $level:expr) => {{
            let ctx = ctx.clone();
            log.set(
                $name,
                lua.create_function(move |_lua, msg: Value| {
                    let text = match &msg {
                        Value::String(s) => s.to_str().map(|s| s.to_string()).unwrap_or_default(),
                        other => format!("{other:?}"),
                    };
                    push_log(&ctx.shared, &ctx.plugin_id, $level, text);
                    Ok(())
                })?,
            )?;
        }};
    }
    log_fn!("info", LogLevel::Info);
    log_fn!("warn", LogLevel::Warn);
    log_fn!("error", LogLevel::Error);
    kern.set("log", log)?;

    kern.set("version", env!("CARGO_PKG_VERSION"))?;
    kern.set("dark", ctx.snapshot.borrow().dark)?;
    Ok(kern)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::plugins::KeyChord;
    use crate::plugins::permissions::PermissionSet;
    use crate::plugins::runtime::Sandbox;

    struct Harness {
        sandbox: Sandbox,
        env: Table,
        effects: Rc<RefCell<Vec<HostEffect>>>,
        shared: Rc<RefCell<PluginShared>>,
        dir: PathBuf,
    }

    fn harness(granted: &[Permission]) -> Harness {
        let sandbox = Sandbox::new().unwrap();
        let shared = Rc::new(RefCell::new(PluginShared::default()));
        let effects = Rc::new(RefCell::new(Vec::new()));
        let (tx, _rx) = std::sync::mpsc::channel();
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("kern-api-test-{}-{}", std::process::id(), unique));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = ApiContext {
            plugin_id: String::from("test"),
            guard: Rc::new(PermissionGuard::new(PermissionSet {
                granted: granted.iter().copied().collect::<BTreeSet<_>>(),
                denied: BTreeSet::new(),
            })),
            effects: effects.clone(),
            snapshot: Rc::new(RefCell::new(ContextSnapshot::default())),
            shared: shared.clone(),
            async_tx: tx,
            waker: None,
            config: Rc::new(RefCell::new(toml::Table::new())),
            data_dir: dir.join("data"),
        };
        let env = sandbox.prepare_env(&ctx, &dir).unwrap();
        Harness {
            sandbox,
            env,
            effects,
            shared,
            dir,
        }
    }

    impl Harness {
        fn run(&self, source: &str) -> mlua::Result<Value> {
            self.sandbox
                .lua
                .load(source)
                .set_environment(self.env.clone())
                .eval()
        }

        fn eval<V: mlua::FromLua>(&self, source: &str) -> V {
            self.sandbox
                .lua
                .load(source)
                .set_environment(self.env.clone())
                .eval()
                .unwrap()
        }
    }

    impl Drop for Harness {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn send_text_requires_pty_write() {
        const EXPECTED_TEXT: &str = "ls\n";
        const LUA_SEND: &str = "kern.panes.send_text(2, 'ls\\n')";
        let h = harness(&[]);
        let (ok, err): (Value, String) = h
            .sandbox
            .lua
            .load("return kern.panes.send_text(0, 'hi')")
            .set_environment(h.env.clone())
            .eval()
            .unwrap();
        assert!(matches!(ok, Value::Nil));
        assert!(err.contains("permission denied: pty.write"), "{err}");
        assert!(h.effects.borrow().is_empty());
        let logs = &h.shared.borrow().logs["test"];
        assert!(
            logs.iter().any(|entry| entry.level == LogLevel::Warn),
            "a warning must be logged"
        );

        let h = harness(&[Permission::PtyWrite]);
        h.run(LUA_SEND).unwrap();
        let effects = h.effects.borrow();
        assert!(
            effects.iter().any(
                |e| matches!(e, HostEffect::SendText { pane: 2, text } if text == EXPECTED_TEXT)
            ),
            "effects: {effects:?}"
        );
    }

    #[test]
    fn process_exec_requires_permission() {
        let h = harness(&[]);
        let err: String = h
            .sandbox
            .lua
            .load("local ok, err = kern.process.exec('echo', {}, nil, function() end) return err")
            .set_environment(h.env.clone())
            .eval()
            .unwrap();
        assert!(err.contains("permission denied: process.exec"), "{err}");
    }

    #[test]
    fn sandboxed_require_loads_plugin_modules() {
        let h = harness(&[]);
        std::fs::write(
            h.dir.join("helper.lua"),
            "return { answer = function() return 42 end }",
        )
        .unwrap();
        let answer: i64 = h.eval("local m = require('helper') return m.answer()");
        assert_eq!(answer, 42);
    }

    #[test]
    fn sandboxed_require_rejects_traversal_and_absolute_paths() {
        let h = harness(&[]);
        for bad in [
            "require('../outside')",
            "require('/etc/passwd')",
            "require('a/b')",
        ] {
            let result: mlua::Result<Value> = h.run(bad);
            assert!(result.is_err(), "{bad} must fail");
        }
    }

    #[test]
    fn commands_register_and_events_round_trip() {
        let h = harness(&[Permission::Commands, Permission::Events]);
        h.run(
            "kern.commands.register({ id = 'x', title = 'X', run = function() end })
             local id = kern.events.on('bell', function() end)
             kern.events.off(id)",
        )
        .unwrap();
        let shared = h.shared.borrow();
        assert_eq!(shared.commands.len(), 1);
        assert_eq!(shared.commands[0].id, "x");
        assert!(shared.events.is_empty(), "off must remove the subscription");
    }

    #[test]
    fn keymap_binding_registers_chord() {
        let h = harness(&[Permission::Keybindings]);
        h.run("kern.keymaps.bind('cmd+shift+g', function() end)")
            .unwrap();
        let shared = h.shared.borrow();
        assert_eq!(shared.keymaps.len(), 1);
        assert_eq!(
            shared.keymaps[0].sequence,
            vec![KeyChord::parse("cmd+shift+g").unwrap()]
        );
    }

    #[test]
    fn keymap_binding_registers_sequence_in_mode() {
        let h = harness(&[Permission::Keybindings]);
        h.run("kern.keymaps.bind('resize/ctrl+b>left', function() end)")
            .unwrap();
        let shared = h.shared.borrow();
        assert_eq!(shared.keymaps.len(), 1);
        assert_eq!(shared.keymaps[0].mode.as_deref(), Some("resize"));
        assert_eq!(
            shared.keymaps[0].sequence,
            vec![
                KeyChord::parse("ctrl+b").unwrap(),
                KeyChord::parse("left").unwrap()
            ]
        );
    }

    #[test]
    fn modes_enter_exit_and_block() {
        let h = harness(&[Permission::Keybindings]);
        h.run(
            "kern.keymaps.mode('resize', { exclusive = true })\n\
             kern.keymaps.bind('resize/left', function() end)\n\
             kern.keymaps.enter_mode('resize')",
        )
        .unwrap();
        {
            let shared = h.shared.borrow();
            assert!(shared.mode_exclusive("resize"));
            assert_eq!(shared.mode_stack.len(), 1);
        }
        h.run("kern.keymaps.exit_mode()").unwrap();
        assert!(h.shared.borrow().mode_stack.is_empty());
    }

    #[test]
    fn link_matcher_compiles_and_matches() {
        let h = harness(&[Permission::Links]);
        h.run(
            r#"kern.links.register_matcher({ id = 'jira', pattern = 'PROJ-\\d+', on_click = function() end })"#,
        )
        .unwrap();
        let shared = h.shared.borrow();
        let matcher = &shared.link_matchers[0];
        assert_eq!(
            matcher.regex.find("see PROJ-123 now").map(|m| m.as_str()),
            Some("PROJ-123")
        );

        drop(shared);
        let err: String = h
            .sandbox
            .lua
            .load("local ok, err = kern.links.register_matcher({ id = 'x', pattern = '([' }) return err")
            .set_environment(h.env.clone())
            .eval()
            .unwrap();
        assert!(err.contains("invalid regex"), "{err}");
    }

    #[test]
    fn json_and_storage_round_trip() {
        let h = harness(&[Permission::Storage]);
        let out: String = h.eval(
            r#"local t = kern.json.decode('{"a": 1}')
               kern.storage.set('k', { nested = 'v' })
               local got = kern.storage.get('k')
               return kern.json.encode({ a = t.a, nested = got.nested })"#,
        );
        assert!(out.contains(r#""a":1"#), "{out}");
        assert!(out.contains(r#""nested":"v""#), "{out}");
        let delete: bool = h.eval("return kern.storage.delete('k')");
        assert!(delete);
    }

    #[test]
    fn json_array_marks_empty_tables_as_arrays() {
        let h = harness(&[]);
        let out: String = h.eval(
            r#"return kern.json.encode({
                   list = kern.json.array({}),
                   filled = kern.json.array({ 'a', 'b' }),
                   object = {},
               })"#,
        );
        assert!(out.contains(r#""list":[]"#), "{out}");
        assert!(out.contains(r#""filled":["a","b"]"#), "{out}");
        assert!(out.contains(r#""object":{}"#), "{out}");
    }

    #[test]
    fn custom_theme_registration_parses_palette() {
        let h = harness(&[Permission::Themes]);
        h.run(
            "kern.themes.register('night', {
                 dark = true, fg = '#e6e6ea', bg = '#232328',
                 ansi = { '#000000', '#ff0000' }
             })
             kern.themes.apply('night')",
        )
        .unwrap();
        let shared = h.shared.borrow();
        let theme = &shared.themes["night"];
        assert_eq!(theme.fg, [230, 230, 234]);
        assert_eq!(theme.bg, [35, 35, 40]);
        assert_eq!(theme.ansi[1], [255, 0, 0]);
        drop(shared);
        assert!(
            h.effects
                .borrow()
                .iter()
                .any(|e| matches!(e, HostEffect::ApplyTheme(name) if name == "night"))
        );
    }

    #[test]
    fn clipboard_denied_then_granted() {
        let h = harness(&[]);
        let err: String = h
            .sandbox
            .lua
            .load("local ok, err = kern.clipboard.write('x') return err")
            .set_environment(h.env.clone())
            .eval()
            .unwrap();
        assert!(err.contains("permission denied: clipboard"));

        let h = harness(&[Permission::Clipboard]);
        h.run("kern.clipboard.write('hello')").unwrap();
        assert!(
            h.effects
                .borrow()
                .iter()
                .any(|e| matches!(e, HostEffect::ClipboardWrite(text) if text == "hello"))
        );
    }

    #[test]
    fn log_entries_land_in_the_ring_buffer() {
        let h = harness(&[]);
        h.run("kern.log.info('first') kern.log.warn('second') kern.log.error('third')")
            .unwrap();
        let shared = h.shared.borrow();
        let entries = &shared.logs["test"];
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].level, LogLevel::Info);
        assert_eq!(entries[2].level, LogLevel::Error);
    }

    #[test]
    fn ui_input_and_pick_open_modals() {
        let h = harness(&[Permission::Ui]);
        h.run("kern.ui.input({ title = 'Name', value = 'hi' }, function() end)")
            .unwrap();
        {
            let effects = h.effects.borrow();
            match &effects[0] {
                HostEffect::OpenModal(spec) => {
                    assert_eq!(spec.kind, "input");
                    assert_eq!(spec.title, "Name");
                    assert_eq!(spec.body, "hi");
                    assert!(spec.on_submit.is_some());
                }
                other => panic!("expected a modal, got {other:?}"),
            }
        }
        h.effects.borrow_mut().clear();
        h.run("kern.ui.pick({ items = { 'a', 'b' } }, function() end)")
            .unwrap();
        let effects = h.effects.borrow();
        match &effects[0] {
            HostEffect::OpenModal(spec) => {
                assert_eq!(spec.kind, "list");
                assert_eq!(spec.items, vec!["a", "b"]);
                assert!(spec.on_select.is_some());
            }
            other => panic!("expected a modal, got {other:?}"),
        }
    }

    #[test]
    fn modal_and_badges_register() {
        let h = harness(&[Permission::Ui]);
        h.run(
            "kern.ui.set_header_badge('git', { text = 'main', tone = 'info' })
             kern.ui.set_sidebar_badge(0, 'st', { text = '2', tone = 'warn' })
             kern.ui.open_modal({ id = 'm', kind = 'list', items = { 'a', 'b' }, on_select = function() end })",
        )
        .unwrap();
        let shared = h.shared.borrow();
        assert_eq!(shared.header_badges["git"].text, "main");
        assert_eq!(shared.sidebar_badges[&(0, String::from("st"))].text, "2");
        drop(shared);
        let effects = h.effects.borrow();
        let modal = effects.iter().find_map(|e| match e {
            HostEffect::OpenModal(spec) => Some(spec),
            _ => None,
        });
        let modal = modal.expect("a modal effect");
        assert_eq!(modal.items, vec!["a", "b"]);
        assert!(modal.on_select.is_some());
    }

    #[test]
    fn status_items_register_and_clear() {
        let h = harness(&[Permission::Ui]);
        h.run(
            "kern.ui.set_status('git', { text = 'main', tone = 'info', align = 'right', on_click = function() end })
             kern.ui.set_status('clock', { text = '12:00' })",
        )
        .unwrap();
        {
            let shared = h.shared.borrow();
            assert_eq!(shared.status_items["git"].text, "main");
            assert_eq!(shared.status_items["git"].align, "right");
            assert!(shared.status_items["git"].on_click.is_some());
            assert_eq!(shared.status_items["clock"].align, "left");
        }
        h.run("kern.ui.clear_status('clock')").unwrap();
        assert!(!h.shared.borrow().status_items.contains_key("clock"));
    }

    #[test]
    fn deeply_nested_tables_are_rejected_by_lua_to_json() {
        let h = harness(&[Permission::Storage]);
        let encoded: Value = h.eval(
            "local t = {} for _ = 1, 200 do t = { t } end
             return kern.json.encode(t)",
        );
        assert!(matches!(encoded, Value::Nil));

        let shallow: String = h.eval(
            "local t = {} for _ = 1, 10 do t = { t } end
             return kern.json.encode(t)",
        );
        assert!(shallow.starts_with('['), "{shallow}");

        let (result, err): (Value, String) = h
            .sandbox
            .lua
            .load(
                "local t = {} for _ = 1, 200 do t = { t } end
                 local ok, err = kern.storage.set('deep', t)
                 return ok, err",
            )
            .set_environment(h.env.clone())
            .eval()
            .unwrap();
        assert!(matches!(result, Value::Nil));
        assert!(err.contains("not serializable"), "{err}");
    }

    #[test]
    fn spec_metamethods_cannot_reenter_refcell_borrows() {
        let h = harness(&[Permission::Ui]);
        h.run(
            "kern.ui.set_header_badge('x', setmetatable({}, {
                 __index = function() kern.log.info('reentered') return 'v' end,
             }))
             kern.ui.set_sidebar_badge(0, 's', setmetatable({}, {
                 __index = function() kern.log.info('reentered') end,
             }))
             kern.ui.set_status('st', setmetatable({}, {
                 __index = function() kern.log.info('reentered') end,
             }))
             kern.ui.update_panel(setmetatable({}, {
                 __index = function() kern.ui.toast('reentered') end,
             }))",
        )
        .unwrap();
        assert!(h.shared.borrow().header_badges["x"].text.is_empty());
        assert!(
            h.effects
                .borrow()
                .iter()
                .all(|effect| !matches!(effect, HostEffect::Toast(_)))
        );
    }
}
