//! The Lua 5.4 plugin subsystem: discovery, sandboxed runtime, granular permissions,
//! declarative UI state, and the host-effect queue the app applies after every Lua call.

pub mod api;
pub mod installer;
pub mod manifest;
pub mod permissions;
pub mod runtime;
pub mod watcher;

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};

use mlua::LuaSerdeExt;
use rune::Waker;

use manifest::{DiscoveredPlugin, PluginManifest, PluginRegistry};
pub use permissions::Permission;
use permissions::{PermissionGuard, PermissionSet};

pub type PluginId = String;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginStatus {
    Active,
    Disabled,
    PendingApproval,
    Error(String),
    Faulted(String),
}

impl PluginStatus {
    pub fn label(&self) -> String {
        match self {
            PluginStatus::Active => String::from("Active"),
            PluginStatus::Disabled => String::from("Disabled"),
            PluginStatus::PendingApproval => String::from("Pending approval"),
            PluginStatus::Error(_) => String::from("Error"),
            PluginStatus::Faulted(_) => String::from("Faulted"),
        }
    }
}

/// Something a plugin asked the host to do; applied by `State::apply_plugin_effects`
/// right after the Lua call returns, where `&mut State` and `Tx` are available.
#[derive(Clone, Debug)]
pub enum HostEffect {
    Toast(String),
    Notify {
        title: String,
        body: String,
    },
    NewTab,
    FocusTab(usize),
    RenameTab(usize, String),
    PinTab(usize, bool),
    CloseTab(usize),
    SplitPane,
    ClosePane(usize),
    SendText {
        pane: usize,
        text: String,
    },
    Paste {
        pane: usize,
        text: String,
    },
    ClipboardWrite(String),
    ClipboardRead(u64),
    ApplyTheme(String),
    OpenModal(Box<ModalSpec>),
    CloseModal,
    RunCommand {
        id: String,
        args: Option<serde_json::Value>,
    },
    OpenPalette,
}

/// A declarative modal a plugin opened through `kern.ui.open_modal`.
#[derive(Clone, Debug, Default)]
pub struct ModalSpec {
    pub id: String,
    pub plugin: PluginId,
    pub title: String,
    /// `list`, `input`, `markdown`, or `confirm`.
    pub kind: String,
    pub items: Vec<String>,
    pub placeholder: String,
    pub body: String,
    pub confirm_label: String,
    pub cancel_label: String,
    pub on_submit: Option<u64>,
    pub on_select: Option<u64>,
    pub on_cancel: Option<u64>,
}

/// Live state of the Command Palette overlay (rendered in Phase 3).
#[derive(Clone, Debug, Default)]
pub struct CommandPaletteState {
    pub query: String,
    pub selected: usize,
}

/// Live state of a plugin's declarative modal (rendered in Phase 3).
#[derive(Clone, Debug)]
pub struct PluginModalState {
    pub spec: ModalSpec,
    pub filter: String,
    pub input: String,
    pub selected: usize,
}

impl PluginModalState {
    pub fn new(spec: ModalSpec) -> Self {
        Self {
            spec,
            filter: String::new(),
            input: String::new(),
            selected: 0,
        }
    }

    /// The list items surviving the filter, in declared order.
    pub fn visible_items(&self) -> Vec<&str> {
        let needle = self.filter.to_lowercase();
        self.spec
            .items
            .iter()
            .filter(|item| needle.is_empty() || item.to_lowercase().contains(&needle))
            .map(String::as_str)
            .collect()
    }
}

/// One row of a plugin's log ring buffer.
#[derive(Clone, Debug)]
pub struct PluginLogEntry {
    pub level: LogLevel,
    pub message: String,
    pub at: std::time::Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Warn,
    Error,
}

/// What the host world looked like when a plugin callback started: immutable reads.
#[derive(Clone, Debug, Default)]
pub struct ContextSnapshot {
    pub tabs: Vec<TabInfo>,
    pub active_tab: Option<usize>,
    pub panes: Vec<PaneInfo>,
    pub active_pane: Option<usize>,
    pub dark: bool,
}

#[derive(Clone, Debug)]
pub struct TabInfo {
    pub id: usize,
    pub title: String,
    pub pinned: bool,
    pub active: bool,
}

#[derive(Clone, Debug)]
pub struct PaneInfo {
    pub id: usize,
    pub tab: usize,
    pub title: String,
    pub active: bool,
    pub cwd: Option<String>,
    /// Viewport text; populated for the active pane only, and only when a plugin run
    /// is in flight, since copying the grid every frame would be wasteful.
    pub screen_text: Option<Rc<String>>,
    pub selection: Option<Rc<String>>,
}

/// Off-thread completions the manager folds back into Lua on the next `poll`.
#[derive(Debug)]
pub enum PluginAsyncEvent {
    TimerFired(u64),
    ExecResult {
        callback: u64,
        ok: bool,
        stdout: String,
        stderr: String,
        code: i32,
    },
    HttpResult {
        callback: u64,
        ok: bool,
        status: u16,
        body: String,
        error: String,
    },
    /// Produced by the hot-reload watcher, which the test harness never starts.
    #[cfg_attr(test, allow(dead_code))]
    FileChanged(PluginId),
    GitInstalled {
        plugin: PluginId,
        url: String,
        error: Option<String>,
    },
}

/// A parsed key chord such as `cmd+shift+g`, matched against `rune::KeyEvent`s.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyChord {
    pub cmd: bool,
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
    pub key: String,
}

impl KeyChord {
    pub fn parse(input: &str) -> Option<KeyChord> {
        let mut chord = KeyChord {
            cmd: false,
            shift: false,
            alt: false,
            ctrl: false,
            key: String::new(),
        };
        let parts: Vec<&str> = input.split('+').map(str::trim).collect();
        if parts.is_empty() {
            return None;
        }
        for (i, part) in parts.iter().enumerate() {
            let lower = part.to_ascii_lowercase();
            let is_key = i == parts.len() - 1;
            match lower.as_str() {
                "cmd" | "command" | "super" | "meta" if !is_key => chord.cmd = true,
                "shift" if !is_key => chord.shift = true,
                "alt" | "option" | "opt" if !is_key => chord.alt = true,
                "ctrl" | "control" if !is_key => chord.ctrl = true,
                _ if is_key => {
                    if lower.is_empty() {
                        return None;
                    }
                    chord.key = lower;
                }
                // A modifier named in key position is the key itself (e.g. `cmd+shift` is odd
                // but `+` as a key, written `ctrl++`, must survive).
                other => {
                    if is_key {
                        chord.key = other.to_string();
                    } else {
                        return None;
                    }
                }
            }
        }
        if chord.key.is_empty() {
            return None;
        }
        Some(chord)
    }

    pub fn matches(&self, ev: &rune::KeyEvent) -> bool {
        if ev.mods.cmd != self.cmd
            || ev.mods.shift != self.shift
            || ev.mods.alt != self.alt
            || ev.mods.ctrl != self.ctrl
        {
            return false;
        }
        match &ev.key {
            rune::Key::Text(text) => text.to_ascii_lowercase() == self.key,
            rune::Key::Command(c) => c.to_string() == self.key,
            rune::Key::Enter => self.key == "enter" || self.key == "return",
            rune::Key::Escape => self.key == "escape" || self.key == "esc",
            rune::Key::Tab => self.key == "tab",
            rune::Key::Backspace => self.key == "backspace",
            rune::Key::Delete => self.key == "delete",
            rune::Key::Left => self.key == "left",
            rune::Key::Right => self.key == "right",
            rune::Key::Up => self.key == "up",
            rune::Key::Down => self.key == "down",
            rune::Key::Home => self.key == "home",
            rune::Key::End => self.key == "end",
            rune::Key::PageUp => self.key == "pageup",
            rune::Key::PageDown => self.key == "pagedown",
            _ => false,
        }
    }
}

/// What a keybinding runs: a plugin function or a named command.
#[derive(Clone)]
pub enum KeymapTarget {
    Function(u64),
    Command(String),
}

pub struct PluginKeymap {
    pub plugin: PluginId,
    pub chord: KeyChord,
    pub target: KeymapTarget,
}

pub struct PluginCommand {
    pub plugin: PluginId,
    pub id: String,
    pub title: String,
    pub description: String,
    pub category: String,
    pub shortcut: Option<String>,
    /// Callback id in the runtime's callback table.
    pub run: u64,
}

pub struct EventSub {
    pub id: u64,
    pub plugin: PluginId,
    pub event: String,
    /// Callback id in the runtime's callback table.
    pub callback: u64,
}

pub struct TimerEntry {
    pub plugin: PluginId,
    pub key_id: u64,
    pub cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub interval: bool,
}

#[derive(Clone, Debug)]
pub struct HeaderBadge {
    pub plugin: PluginId,
    pub text: String,
    pub tone: String,
    pub tooltip: String,
    pub on_click: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct SidebarBadge {
    pub plugin: PluginId,
    pub text: String,
    pub tone: String,
}

#[derive(Clone, Debug)]
pub struct AppIconReg {
    pub plugin: PluginId,
    pub id: String,
    pub match_commands: Vec<String>,
    pub match_titles: Vec<String>,
    pub svg_path: String,
    pub color: Option<String>,
    pub bg: Option<String>,
}

pub struct LinkMatcher {
    pub plugin: PluginId,
    pub id: String,
    pub regex: regex::Regex,
    pub on_click: Option<u64>,
}

/// Registration and runtime state the `kern.*` bindings mutate directly. Everything lives
/// behind `Rc<RefCell<>>` because Lua, the terminal, and the callbacks are all UI-thread.
#[derive(Default)]
pub struct PluginShared {
    pub commands: Vec<PluginCommand>,
    pub keymaps: Vec<PluginKeymap>,
    pub events: Vec<EventSub>,
    pub timers: HashMap<u64, TimerEntry>,
    pub header_badges: HashMap<String, HeaderBadge>,
    /// `(tab_group, badge_id)` -> badge.
    pub sidebar_badges: HashMap<(usize, String), SidebarBadge>,
    pub themes: HashMap<String, crate::theme::CustomTheme>,
    pub active_theme: Option<String>,
    pub icons: Vec<AppIconReg>,
    pub link_matchers: Vec<LinkMatcher>,
    /// Async callback ids (timers, exec, http, clipboard, modal) -> owning plugin.
    /// The functions themselves live in the runtime's callback table under the same ids.
    pub callbacks: HashMap<u64, PluginId>,
    /// Per-plugin log ring buffers, written by the `kern.log` bindings and by the host.
    pub logs: HashMap<PluginId, VecDeque<PluginLogEntry>>,
    pub next_id: u64,
}

impl PluginShared {
    pub fn alloc_id(&mut self) -> u64 {
        self.next_id = self.next_id.wrapping_add(1).max(1);
        self.next_id
    }
}

/// A settings-page view of one installed plugin.
#[derive(Clone, Debug)]
pub struct PluginInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub author: String,
    pub is_git: bool,
    pub status: PluginStatus,
    pub dir: String,
    pub single_file: bool,
    pub requested: Vec<Permission>,
    pub granted: Vec<Permission>,
    pub denied: Vec<Permission>,
}

/// One loaded plugin: its manifest, guard, and Lua-side module table when it has one.
pub struct LoadedPlugin {
    pub manifest: PluginManifest,
    pub status: PluginStatus,
    pub guard: Rc<PermissionGuard>,
    pub dir: PathBuf,
    pub single_file: bool,
    pub consecutive_failures: u32,
}

const MAX_LOG_ENTRIES: usize = 100;
const MAX_CONSECUTIVE_FAILURES: u32 = 5;

pub struct PluginManager {
    pub sandbox: runtime::Sandbox,
    pub registry: PluginRegistry,
    pub plugins: HashMap<PluginId, LoadedPlugin>,
    pub shared: Rc<RefCell<PluginShared>>,
    pub snapshot: Rc<RefCell<ContextSnapshot>>,
    pub effects: Rc<RefCell<Vec<HostEffect>>>,
    pub async_tx: Sender<PluginAsyncEvent>,
    pub async_rx: Receiver<PluginAsyncEvent>,
    pub waker: Option<Waker>,
    watcher: Option<watcher::PluginWatcher>,
    /// The most recent git install/update outcome: `(input, error)`; the Settings page reads it.
    pub last_install: Option<(String, Option<String>)>,
}

impl PluginManager {
    pub fn new() -> Self {
        let (async_tx, async_rx) = channel();
        Self {
            sandbox: runtime::Sandbox::new().expect("a Lua 5.4 VM"),
            registry: PluginRegistry::load(),
            plugins: HashMap::new(),
            shared: Rc::new(RefCell::new(PluginShared::default())),
            snapshot: Rc::new(RefCell::new(ContextSnapshot::default())),
            effects: Rc::new(RefCell::new(Vec::new())),
            async_tx,
            async_rx,
            waker: None,
            watcher: None,
            last_install: None,
        }
    }

    pub fn log(&mut self, plugin: &str, level: LogLevel, message: String) {
        let mut shared = self.shared.borrow_mut();
        let entries = shared.logs.entry(plugin.to_string()).or_default();
        if entries.len() >= MAX_LOG_ENTRIES {
            entries.pop_front();
        }
        entries.push_back(PluginLogEntry {
            level,
            message,
            at: std::time::Instant::now(),
        });
    }

    /// The ring buffer of a plugin's logs, newest last.
    pub fn logs(&self, plugin: &str) -> Vec<PluginLogEntry> {
        self.shared
            .borrow()
            .logs
            .get(plugin)
            .map(|entries| entries.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// Startup: discover plugins on disk and load every enabled one.
    pub fn init(&mut self, waker: Waker) {
        self.waker = Some(waker);
        #[cfg(not(test))]
        let dir = manifest::plugins_dir();
        #[cfg(test)]
        let dir: Option<PathBuf> = None;
        let Some(dir) = dir else { return };
        let discovered = manifest::discover_plugins(&dir);
        for plugin in discovered {
            self.load_discovered(plugin);
        }
    }

    /// Starts the hot-reload watcher for the plugins directory.
    pub fn start_watcher(&mut self) {
        #[cfg(test)]
        return;
        #[cfg(not(test))]
        {
            let (Some(dir), Some(waker)) = (manifest::plugins_dir(), self.waker.clone()) else {
                return;
            };
            self.watcher = Some(watcher::PluginWatcher::start(
                dir,
                self.async_tx.clone(),
                waker,
            ));
        }
    }

    pub fn stop_watcher(&mut self) {
        if let Some(watcher) = self.watcher.take() {
            watcher.stop();
        }
    }

    /// The permission set a plugin starts with: safe defaults for local plugins, plus
    /// whatever the user already approved in `plugins.toml`, minus explicit denials.
    fn initial_permission_set(&self, plugin: &DiscoveredPlugin) -> PermissionSet {
        let state = self.registry.plugins.get(&plugin.manifest.id);
        let mut granted = Permission::local_safe_defaults();
        // Sensitive permissions come only from an explicit manifest request combined with
        // a stored approval, except for local single-file scripts, which default-grant
        // their requested set: they are the user's own quick automation.
        for perm in &plugin.manifest.permissions {
            if !perm.is_sensitive()
                || plugin.single_file
                || state.is_some_and(|state| state.approved_permissions.contains(perm))
            {
                granted.insert(*perm);
            } else if matches!(
                state.map(|state| &state.source),
                Some(manifest::PluginSource::Local) | None
            ) {
                // Local structured plugins are user-installed by hand: honor their manifest.
                granted.insert(*perm);
            }
        }
        let denied: std::collections::BTreeSet<Permission> = state
            .map(|state| state.denied_permissions.iter().copied().collect())
            .unwrap_or_default();
        PermissionSet { granted, denied }
    }

    /// Whether a Git-installed plugin declares sensitive permissions the user has not
    /// approved yet: it stays inert until reviewed in Settings.
    fn needs_approval(&self, plugin: &DiscoveredPlugin) -> bool {
        let Some(state) = self.registry.plugins.get(&plugin.manifest.id) else {
            return false;
        };
        if !matches!(state.source, manifest::PluginSource::Git { .. }) {
            return false;
        }
        plugin
            .manifest
            .permissions
            .iter()
            .any(|perm| perm.is_sensitive() && !state.approved_permissions.contains(perm))
    }

    pub fn load_discovered(&mut self, plugin: DiscoveredPlugin) {
        let id = plugin.manifest.id.clone();
        let enabled = self
            .registry
            .plugins
            .get(&id)
            .map(|state| state.enabled)
            .unwrap_or(true);
        let set = self.initial_permission_set(&plugin);
        let guard = Rc::new(PermissionGuard::new(set));
        let mut status = if !enabled {
            PluginStatus::Disabled
        } else if self.needs_approval(&plugin) {
            PluginStatus::PendingApproval
        } else {
            PluginStatus::Active
        };
        let loaded = LoadedPlugin {
            manifest: plugin.manifest.clone(),
            status: status.clone(),
            guard: guard.clone(),
            dir: plugin.dir.clone(),
            single_file: plugin.single_file,
            consecutive_failures: 0,
        };
        self.plugins.insert(id.clone(), loaded);
        if status == PluginStatus::Active {
            match self.run_plugin_entry(&id, &plugin) {
                Ok(()) => {}
                Err(err) => {
                    status = PluginStatus::Error(err.clone());
                    self.log(&id, LogLevel::Error, err.clone());
                }
            }
            if let Some(loaded) = self.plugins.get_mut(&id) {
                loaded.status = status;
            }
        }
        self.persist_plugin_state(&id);
    }

    fn persist_plugin_state(&mut self, id: &str) {
        let Some(loaded) = self.plugins.get(id) else {
            return;
        };
        let snapshot = loaded.guard.snapshot();
        let entry = self.registry.plugins.entry(id.to_string()).or_default();
        entry.approved_permissions = snapshot
            .granted
            .iter()
            .copied()
            .filter(|perm| perm.is_sensitive())
            .collect();
        entry.denied_permissions = snapshot.denied.iter().copied().collect();
        entry.enabled = !matches!(loaded.status, PluginStatus::Disabled);
        let _ = self.registry.save();
    }

    /// Reads and runs the entrypoint in its isolated environment, then `setup(ctx)`.
    fn run_plugin_entry(&mut self, id: &PluginId, plugin: &DiscoveredPlugin) -> Result<(), String> {
        let source = std::fs::read_to_string(&plugin.entry_path)
            .map_err(|err| format!("cannot read {}: {err}", plugin.entry_path.display()))?;
        let config = self
            .registry
            .plugins
            .get(id)
            .map(|state| state.config.clone())
            .unwrap_or_default();
        let guard = self
            .plugins
            .get(id)
            .map(|loaded| loaded.guard.clone())
            .ok_or_else(|| String::from("plugin missing"))?;
        let env = self
            .sandbox
            .prepare_env(&self.lua_api_context(id, guard, config), &plugin.dir)
            .map_err(|err| err.to_string())?;
        self.sandbox
            .run_source_in_env(&source, &plugin.entry_path, env, runtime::SETUP_BUDGET_MS)
            .map_err(|err| err.to_string())
    }

    fn lua_api_context(
        &self,
        id: &str,
        guard: Rc<PermissionGuard>,
        config: toml::Table,
    ) -> api::ApiContext {
        api::ApiContext {
            plugin_id: id.to_string(),
            guard,
            effects: self.effects.clone(),
            snapshot: self.snapshot.clone(),
            shared: self.shared.clone(),
            async_tx: self.async_tx.clone(),
            waker: self.waker.clone(),
            config: Rc::new(RefCell::new(config)),
            data_dir: manifest::config_dir()
                .unwrap_or_else(|| PathBuf::from("/tmp"))
                .join("plugin-data")
                .join(id),
        }
    }

    /// The effects accumulated since the last drain.
    pub fn take_effects(&self) -> Vec<HostEffect> {
        std::mem::take(&mut *self.effects.borrow_mut())
    }

    /// Calls a stored Lua callback under the interactive watchdog budget, logging failures
    /// and faulting plugins that keep crashing.
    pub fn invoke_callback(&mut self, plugin: &str, callback: u64, args: impl mlua::IntoLuaMulti) {
        let Some(function) = self.sandbox.function_for(callback) else {
            return;
        };
        let result = self
            .sandbox
            .call(&function, args, runtime::INTERACTIVE_BUDGET_MS);
        if let Err(err) = result {
            self.record_failure(plugin, err.to_string());
        } else if let Some(loaded) = self.plugins.get_mut(plugin) {
            loaded.consecutive_failures = 0;
        }
    }

    fn record_failure(&mut self, plugin: &str, message: String) {
        self.log(plugin, LogLevel::Error, message.clone());
        let mut faulted = false;
        if let Some(loaded) = self.plugins.get_mut(plugin) {
            loaded.consecutive_failures += 1;
            if loaded.consecutive_failures >= MAX_CONSECUTIVE_FAILURES
                && !matches!(loaded.status, PluginStatus::Faulted(_))
            {
                loaded.status = PluginStatus::Faulted(message);
                faulted = true;
            }
        }
        if faulted {
            self.log(
                plugin,
                LogLevel::Error,
                String::from("plugin faulted after repeated failures"),
            );
        }
    }

    /// Emits a session/lifecycle event to every subscriber with a JSON-shaped payload.
    pub fn emit_event(&mut self, event: &str, payload: serde_json::Value) {
        let subs: Vec<(PluginId, u64)> = {
            let shared = self.shared.borrow();
            shared
                .events
                .iter()
                .filter(|sub| sub.event == event)
                .map(|sub| (sub.plugin.clone(), sub.callback))
                .collect()
        };
        if subs.is_empty() {
            return;
        }
        // `output` additionally requires the pty.read permission.
        for (plugin, callback) in subs {
            let allowed = event != "output"
                || self
                    .plugins
                    .get(&plugin)
                    .is_some_and(|loaded| loaded.guard.is_granted(Permission::PtyRead));
            if !allowed {
                continue;
            }
            if !matches!(
                self.plugins.get(&plugin).map(|loaded| &loaded.status),
                Some(PluginStatus::Active)
            ) {
                continue;
            }
            let value = match self.sandbox.lua.to_value(&payload) {
                Ok(value) => value,
                Err(_) => continue,
            };
            self.invoke_callback(&plugin, callback, value);
        }
    }

    /// Whether any active plugin holds an `output` subscription with `pty.read`: only then
    /// is capturing pty output for plugins worth the copies.
    pub fn wants_output_capture(&self) -> bool {
        self.shared.borrow().events.iter().any(|sub| {
            sub.event == "output"
                && self.plugins.get(&sub.plugin).is_some_and(|loaded| {
                    matches!(loaded.status, PluginStatus::Active)
                        && loaded.guard.is_granted(Permission::PtyRead)
                })
        })
    }

    /// A custom keystroke: runs the bound command or function. Returns whether it matched.
    pub fn match_keymap(&mut self, ev: &rune::KeyEvent) -> bool {
        let hit = {
            let shared = self.shared.borrow();
            shared
                .keymaps
                .iter()
                .find(|keymap| keymap.chord.matches(ev))
                .map(|keymap| (keymap.plugin.clone(), keymap.target.clone()))
        };
        let Some((plugin, target)) = hit else {
            return false;
        };
        match target {
            KeymapTarget::Function(callback) => {
                self.invoke_callback(&plugin, callback, mlua::Value::Nil)
            }
            KeymapTarget::Command(id) => self.run_command(&id, None),
        }
        true
    }

    /// Executes a registered plugin command by id.
    pub fn run_command(&mut self, command_id: &str, args: Option<serde_json::Value>) {
        let found = {
            let shared = self.shared.borrow();
            shared
                .commands
                .iter()
                .find(|command| command.id == command_id)
                .map(|command| (command.plugin.clone(), command.run))
        };
        let Some((plugin, callback)) = found else {
            return;
        };
        let value = args
            .and_then(|args| self.sandbox.lua.to_value(&args).ok())
            .unwrap_or(mlua::Value::Nil);
        self.invoke_callback(&plugin, callback, value);
    }

    /// Drains off-thread completions: timers, exec/http results, hot reload, git installs.
    pub fn poll_async(&mut self) {
        while let Ok(event) = self.async_rx.try_recv() {
            match event {
                PluginAsyncEvent::TimerFired(timer_id) => {
                    let entry = {
                        let mut shared = self.shared.borrow_mut();
                        let entry = shared
                            .timers
                            .get(&timer_id)
                            .map(|timer| (timer.plugin.clone(), timer.key_id, timer.interval));
                        // One-shot timers are consumed when they fire.
                        if matches!(entry, Some((_, _, false))) {
                            shared.timers.remove(&timer_id);
                        }
                        entry
                    };
                    if let Some((plugin, key_id, _)) = entry {
                        self.invoke_callback(&plugin, key_id, mlua::Value::Nil);
                    }
                }
                PluginAsyncEvent::ExecResult {
                    callback,
                    ok,
                    stdout,
                    stderr,
                    code,
                } => {
                    self.invoke_async_callback(
                        callback,
                        serde_json::json!({
                            "ok": ok,
                            "stdout": stdout,
                            "stderr": stderr,
                            "code": code,
                        }),
                    );
                }
                PluginAsyncEvent::HttpResult {
                    callback,
                    ok,
                    status,
                    body,
                    error,
                } => {
                    self.invoke_async_callback(
                        callback,
                        serde_json::json!({
                            "ok": ok,
                            "status": status,
                            "body": body,
                            "error": error,
                        }),
                    );
                }
                PluginAsyncEvent::FileChanged(plugin) => {
                    if plugin == "*" {
                        self.reload_all();
                    } else {
                        self.reload_plugin(&plugin);
                    }
                }
                PluginAsyncEvent::GitInstalled { plugin, url, error } => {
                    match &error {
                        Some(err) => self.log(&plugin, LogLevel::Error, err.clone()),
                        None => {
                            if !url.is_empty() {
                                let entry =
                                    self.registry.plugins.entry(plugin.clone()).or_default();
                                entry.source = installer::git_source(&url);
                                entry.enabled = true;
                                let _ = self.registry.save();
                            }
                            self.log(&plugin, LogLevel::Info, String::from("installed from git"));
                        }
                    }
                    self.last_install = Some((plugin.clone(), error.clone()));
                    if error.is_none() {
                        self.reload_all();
                    }
                }
            }
        }
    }

    pub(crate) fn invoke_async_callback(&mut self, callback: u64, payload: serde_json::Value) {
        let plugin = {
            let shared = self.shared.borrow();
            shared.callbacks.get(&callback).cloned()
        };
        let Some(plugin) = plugin else {
            return;
        };
        // exec/http callbacks are one-shot.
        self.shared.borrow_mut().callbacks.remove(&callback);
        let value = match self.sandbox.lua.to_value(&payload) {
            Ok(value) => value,
            Err(_) => return,
        };
        self.invoke_callback(&plugin, callback, value);
    }

    /// Reloads every active plugin, used by the hot-reload watcher on any change.
    pub fn reload_all(&mut self) {
        #[cfg(not(test))]
        if let Some(dir) = manifest::plugins_dir() {
            let ids: Vec<PluginId> = self.plugins.keys().cloned().collect();
            for id in ids {
                self.unload_plugin(&id);
            }
            for plugin in manifest::discover_plugins(&dir) {
                let enabled = self
                    .registry
                    .plugins
                    .get(&plugin.manifest.id)
                    .map(|state| state.enabled)
                    .unwrap_or(true);
                if enabled {
                    self.load_discovered(plugin);
                }
            }
        }
    }

    /// Full teardown + reload of one plugin from disk.
    pub fn reload_plugin(&mut self, id: &str) {
        self.unload_plugin(id);
        #[cfg(not(test))]
        if let Some(dir) = manifest::plugins_dir() {
            for plugin in manifest::discover_plugins(&dir) {
                if plugin.manifest.id == id {
                    self.load_discovered(plugin);
                    self.log(id, LogLevel::Info, String::from("reloaded"));
                    return;
                }
            }
        }
    }

    /// Removes a plugin's registrations and callbacks.
    pub fn unload_plugin(&mut self, id: &str) {
        let callback_ids: Vec<u64> = {
            let shared = self.shared.borrow();
            shared
                .commands
                .iter()
                .filter(|command| command.plugin == id)
                .map(|command| command.run)
                .chain(
                    shared
                        .events
                        .iter()
                        .filter(|sub| sub.plugin == id)
                        .map(|sub| sub.callback),
                )
                .chain(shared.keymaps.iter().filter_map(|keymap| {
                    if keymap.plugin != id {
                        return None;
                    }
                    match keymap.target {
                        KeymapTarget::Function(cb) => Some(cb),
                        KeymapTarget::Command(_) => None,
                    }
                }))
                .chain(
                    shared
                        .link_matchers
                        .iter()
                        .filter(|matcher| matcher.plugin == id)
                        .filter_map(|matcher| matcher.on_click),
                )
                .chain(
                    shared
                        .callbacks
                        .iter()
                        .filter(|(_, plugin)| plugin.as_str() == id)
                        .map(|(cb, _)| *cb),
                )
                .collect()
        };
        for callback in callback_ids {
            self.sandbox.clear_function(callback);
        }
        let mut shared = self.shared.borrow_mut();
        shared.commands.retain(|command| command.plugin != id);
        shared.keymaps.retain(|keymap| keymap.plugin != id);
        shared.events.retain(|sub| sub.plugin != id);
        shared.timers.retain(|_, timer| {
            if timer.plugin == id {
                timer
                    .cancel
                    .store(true, std::sync::atomic::Ordering::Relaxed);
                false
            } else {
                true
            }
        });
        shared.header_badges.retain(|_, badge| badge.plugin != id);
        shared.sidebar_badges.retain(|_, badge| badge.plugin != id);
        shared.icons.retain(|icon| icon.plugin != id);
        shared.link_matchers.retain(|matcher| matcher.plugin != id);
        shared.callbacks.retain(|_, plugin| plugin != id);
        if let Some(loaded) = self.plugins.get_mut(id)
            && matches!(
                loaded.status,
                PluginStatus::Active | PluginStatus::Faulted(_)
            )
        {
            loaded.status = PluginStatus::Disabled;
        }
    }

    /// Enables or disables a plugin, persisting the choice.
    pub fn set_enabled(&mut self, id: &str, enabled: bool) {
        if enabled {
            if let Some(loaded) = self.plugins.get_mut(id)
                && matches!(loaded.status, PluginStatus::Disabled)
            {
                loaded.status = PluginStatus::Active;
            }
            self.reload_plugin(id);
        } else {
            self.unload_plugin(id);
            if let Some(loaded) = self.plugins.get_mut(id) {
                loaded.status = PluginStatus::Disabled;
            }
        }
        if let Some(entry) = self.registry.plugins.get_mut(id) {
            entry.enabled = enabled;
            let _ = self.registry.save();
        }
    }

    /// Approves a permission for a plugin; reactivates it if it was pending approval.
    pub fn approve_permission(&mut self, id: &str, perm: Permission) {
        if let Some(loaded) = self.plugins.get(id) {
            loaded.guard.approve(perm);
        }
        if let Some(entry) = self.registry.plugins.get_mut(id) {
            if !entry.approved_permissions.contains(&perm) {
                entry.approved_permissions.push(perm);
            }
            entry.denied_permissions.retain(|p| p != &perm);
            let _ = self.registry.save();
        }
        let was_pending = self
            .plugins
            .get(id)
            .is_some_and(|loaded| matches!(loaded.status, PluginStatus::PendingApproval));
        if was_pending {
            if let Some(loaded) = self.plugins.get_mut(id) {
                loaded.status = PluginStatus::Active;
            }
            self.reload_plugin(id);
        }
    }

    pub fn deny_permission(&mut self, id: &str, perm: Permission) {
        if let Some(loaded) = self.plugins.get(id) {
            loaded.guard.deny(perm);
        }
        if let Some(entry) = self.registry.plugins.get_mut(id) {
            if !entry.denied_permissions.contains(&perm) {
                entry.denied_permissions.push(perm);
            }
            let _ = self.registry.save();
        }
    }

    /// The registered custom theme that is currently applied, if any.
    pub fn active_custom_theme(&self) -> Option<crate::theme::CustomTheme> {
        let shared = self.shared.borrow();
        let name = shared.active_theme.as_ref()?;
        shared.themes.get(name).cloned()
    }

    /// Tries the plugin link matchers against a clicked line; on a hit, fires the matcher
    /// callback with the matched text. Returns whether a matcher consumed the click.
    pub fn click_link(&mut self, line_text: &str) -> bool {
        let hits: Vec<(PluginId, u64, String)> = {
            let shared = self.shared.borrow();
            shared
                .link_matchers
                .iter()
                .filter_map(|matcher| {
                    let found = matcher.regex.find(line_text)?;
                    Some((
                        matcher.plugin.clone(),
                        matcher.on_click?,
                        found.as_str().to_string(),
                    ))
                })
                .collect()
        };
        if hits.is_empty() {
            return false;
        }
        for (plugin, callback, text) in hits {
            let value = self
                .sandbox
                .lua
                .to_value(&serde_json::json!({ "text": text }))
                .unwrap_or(mlua::Value::Nil);
            self.invoke_callback(&plugin, callback, value);
        }
        true
    }

    /// Header badges to render next to the session status, sorted for stable layout.
    pub fn header_badges(&self) -> Vec<(String, HeaderBadge)> {
        let shared = self.shared.borrow();
        let mut out: Vec<(String, HeaderBadge)> = shared
            .header_badges
            .iter()
            .map(|(id, badge)| (id.clone(), badge.clone()))
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// Sidebar badges for one tab group, sorted for stable layout.
    pub fn sidebar_badges(&self, tab: usize) -> Vec<(String, SidebarBadge)> {
        let shared = self.shared.borrow();
        let mut out: Vec<(String, SidebarBadge)> = shared
            .sidebar_badges
            .iter()
            .filter(|((group, _), _)| *group == tab)
            .map(|((_, id), badge)| (id.clone(), badge.clone()))
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// Fires a header badge's click callback.
    pub fn click_header_badge(&mut self, id: &str) {
        let hit = {
            let shared = self.shared.borrow();
            shared
                .header_badges
                .get(id)
                .and_then(|badge| badge.on_click.map(|cb| (badge.plugin.clone(), cb)))
        };
        if let Some((plugin, callback)) = hit {
            self.invoke_callback(&plugin, callback, mlua::Value::Nil);
        }
    }

    /// The first plugin icon whose command or title matchers hit, if any.
    pub fn matching_app_icon(&self, command: Option<&str>, title: &str) -> Option<AppIconReg> {
        let command = command.unwrap_or("").to_lowercase();
        let title = title.to_lowercase();
        let shared = self.shared.borrow();
        shared
            .icons
            .iter()
            .find(|icon| {
                let hits = |needles: &[String], haystack: &str| {
                    needles.iter().any(|needle| {
                        !needle.is_empty() && haystack.contains(&needle.to_lowercase())
                    })
                };
                hits(&icon.match_commands, &command) || hits(&icon.match_titles, &title)
            })
            .cloned()
    }

    /// Kicks off an install from a git remote; completion arrives through `poll_async`.
    pub fn install_git_async(&mut self, url_input: &str) -> Result<(), String> {
        let url = installer::validate_git_url(url_input)?;
        let Some(dir) = manifest::plugins_dir() else {
            return Err(String::from("no config directory"));
        };
        installer::install_async(
            url_input.to_string(),
            url,
            dir,
            self.async_tx.clone(),
            self.waker.clone(),
        );
        Ok(())
    }

    /// `git pull` an installed plugin off-thread; completion arrives through `poll_async`.
    pub fn update_git_async(&mut self, id: &str) {
        let Some(dir) = manifest::plugins_dir() else {
            return;
        };
        let plugin = id.to_string();
        let tx = self.async_tx.clone();
        let waker = self.waker.clone();
        std::thread::spawn(move || {
            let error = installer::update_plugin(&plugin, &dir).err();
            let _ = tx.send(PluginAsyncEvent::GitInstalled {
                plugin,
                url: String::new(),
                error,
            });
            if let Some(waker) = &waker {
                waker();
            }
        });
    }

    /// Removes a plugin: unload, delete files, drop the registry entry.
    pub fn remove(&mut self, id: &str) {
        self.unload_plugin(id);
        self.plugins.remove(id);
        self.registry.plugins.remove(id);
        let _ = self.registry.save();
        #[cfg(not(test))]
        if let Some(dir) = manifest::plugins_dir() {
            let _ = installer::remove_plugin(id, &dir);
        }
    }

    /// Everything the Settings page needs to draw one plugin card.
    pub fn plugin_infos(&self) -> Vec<PluginInfo> {
        let mut out: Vec<PluginInfo> = self
            .plugins
            .values()
            .map(|loaded| {
                let id = &loaded.manifest.id;
                let state = self.registry.plugins.get(id);
                let is_git = state.is_some_and(|state| {
                    matches!(state.source, manifest::PluginSource::Git { .. })
                });
                let snapshot = loaded.guard.snapshot();
                PluginInfo {
                    id: id.clone(),
                    name: if loaded.manifest.name.is_empty() {
                        id.clone()
                    } else {
                        loaded.manifest.name.clone()
                    },
                    version: loaded.manifest.version.clone(),
                    description: loaded.manifest.description.clone(),
                    author: loaded.manifest.author.clone(),
                    is_git,
                    status: loaded.status.clone(),
                    dir: loaded.dir.to_string_lossy().into_owned(),
                    single_file: loaded.single_file,
                    requested: loaded.manifest.permissions.clone(),
                    granted: snapshot.granted.iter().copied().collect(),
                    denied: snapshot.denied.iter().copied().collect(),
                }
            })
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    /// Loads Lua source directly as an active plugin, bypassing the filesystem. Scenes and
    /// tests use it for in-memory demo plugins; nothing on disk is read or written.
    pub fn load_inline(
        &mut self,
        id: &str,
        source: &str,
        permissions: &[Permission],
    ) -> Result<(), String> {
        let mut granted = Permission::local_safe_defaults();
        granted.extend(permissions.iter().copied());
        let guard = Rc::new(PermissionGuard::new(PermissionSet {
            granted,
            denied: std::collections::BTreeSet::new(),
        }));
        let manifest = PluginManifest {
            id: id.to_string(),
            name: id.to_string(),
            permissions: permissions.to_vec(),
            ..toml::from_str::<PluginManifest>(&format!("id = \"{id}\""))
                .map_err(|err| err.to_string())?
        };
        let loaded = LoadedPlugin {
            manifest: manifest.clone(),
            status: PluginStatus::Active,
            guard: guard.clone(),
            dir: std::env::temp_dir(),
            single_file: true,
            consecutive_failures: 0,
        };
        self.plugins.insert(id.to_string(), loaded);
        let env = self
            .sandbox
            .prepare_env(
                &self.lua_api_context(id, guard, toml::Table::new()),
                &std::env::temp_dir(),
            )
            .map_err(|err| err.to_string())?;
        let path = std::env::temp_dir().join(format!("{id}-inline.lua"));
        let result = self
            .sandbox
            .run_source_in_env(source, &path, env, runtime::SETUP_BUDGET_MS)
            .map_err(|err| err.to_string());
        if let Err(err) = &result {
            if let Some(loaded) = self.plugins.get_mut(id) {
                loaded.status = PluginStatus::Error(err.clone());
            }
            self.log(id, LogLevel::Error, err.clone());
        }
        result
    }

    /// Commands visible in the palette: `(plugin, id, title, category, description, shortcut)`.
    pub fn command_list(&self) -> Vec<(PluginId, String, String, String, String, Option<String>)> {
        self.shared
            .borrow()
            .commands
            .iter()
            .map(|command| {
                (
                    command.plugin.clone(),
                    command.id.clone(),
                    command.title.clone(),
                    command.category.clone(),
                    command.description.clone(),
                    command.shortcut.clone(),
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keychord_parsing() {
        let chord = KeyChord::parse("cmd+shift+g").unwrap();
        assert!(chord.cmd && chord.shift && !chord.alt && !chord.ctrl);
        assert_eq!(chord.key, "g");
        let chord = KeyChord::parse("alt+j").unwrap();
        assert!(chord.alt && !chord.cmd);
        assert_eq!(chord.key, "j");
        let chord = KeyChord::parse("ctrl+k").unwrap();
        assert!(chord.ctrl);
        assert_eq!(chord.key, "k");
        assert!(KeyChord::parse("").is_none());
        assert!(KeyChord::parse("cmd+").is_none());
    }

    #[test]
    fn keychord_matches_events() {
        let chord = KeyChord::parse("cmd+shift+p").unwrap();
        let ev = rune::KeyEvent {
            key: rune::Key::Text(String::from("p")),
            mods: rune::Mods {
                shift: true,
                cmd: true,
                alt: false,
                ctrl: false,
                logo: false,
            },
        };
        assert!(chord.matches(&ev));
        let plain = rune::KeyEvent {
            key: rune::Key::Text(String::from("p")),
            mods: rune::Mods {
                shift: false,
                cmd: true,
                alt: false,
                ctrl: false,
                logo: false,
            },
        };
        assert!(!chord.matches(&plain));
    }

    #[test]
    fn modal_filtering() {
        let spec = ModalSpec {
            items: vec![
                String::from("alpha"),
                String::from("beta"),
                String::from("alpine"),
            ],
            ..ModalSpec::default()
        };
        let mut modal = PluginModalState::new(spec);
        assert_eq!(modal.visible_items().len(), 3);
        modal.filter = String::from("alp");
        assert_eq!(modal.visible_items(), vec!["alpha", "alpine"]);
    }
    /// The shipped examples are part of the API contract: they must always load cleanly.
    #[test]
    fn example_plugins_load_cleanly() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/plugins");
        let discovered = manifest::discover_plugins(&dir);
        assert_eq!(
            discovered.len(),
            3,
            "expected quick-snippets.lua, git-status-badge/ and jira-links-and-theme/"
        );
        let mut manager = PluginManager::new();
        for plugin in discovered {
            let id = plugin.manifest.id.clone();
            // Grant everything the manifest requests, as a user approving in Settings would.
            let approved: Vec<Permission> = plugin.manifest.permissions.clone();
            manager
                .registry
                .plugins
                .entry(id.clone())
                .or_default()
                .approved_permissions = approved;
            manager.load_discovered(plugin);
            let loaded = &manager.plugins[&id];
            assert!(
                matches!(loaded.status, PluginStatus::Active),
                "{id} failed to load: {:?}",
                loaded.status
            );
        }
    }
}
