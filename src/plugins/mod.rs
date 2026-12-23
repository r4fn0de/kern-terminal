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
    ToggleZoom(usize),
    ResizePane {
        pane: usize,
        delta: f32,
    },
    BalancePanes,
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
    OpenPanel(Box<PanelSpec>),
    UpdatePanel(PanelPatch),
    ClosePanel,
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

/// A persistent side panel a plugin opened through `kern.ui.open_panel`: a
/// transcript the plugin can keep appending to while the user works, plus an
/// optional input row wired back to its Lua callbacks.
#[derive(Clone, Debug, Default)]
pub struct PanelSpec {
    pub id: String,
    pub plugin: PluginId,
    pub title: String,
    /// Transcript entries, oldest first; the view follows the newest.
    pub lines: Vec<PanelLine>,
    /// Non-empty shows an input row with this hint.
    pub placeholder: String,
    /// Small hint under the input row: keys, slash commands, context.
    pub hint: String,
    /// Initial text of the input row.
    pub input: String,
    /// A passive panel never takes keys: the terminal keeps them until the user
    /// clicks the input row. Opening one from an agent event should be passive.
    pub passive: bool,
    /// `dock` (default, a right-side strip) or `frame` (fills the content area).
    pub mode: String,
    pub on_submit: Option<u64>,
    pub on_close: Option<u64>,
}

impl PanelSpec {
    pub fn has_input(&self) -> bool {
        !self.placeholder.is_empty()
    }
}

/// One transcript entry of a plugin panel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PanelLine {
    pub text: String,
    /// `agent` (the default), `user`, `status` or `note`.
    pub role: String,
    /// For `status`: `neutral`, `info`, `success`, `warning` or `danger`.
    pub tone: String,
    /// For `status`: the pill text, e.g. `Running`; empty hides the pill.
    pub badge: String,
    /// A live streamed entry: the view marks it with a trailing caret.
    pub streaming: bool,
}

/// Fields `kern.ui.update_panel` may change on the open panel.
#[derive(Clone, Debug, Default)]
pub struct PanelPatch {
    pub plugin: PluginId,
    pub title: Option<String>,
    /// Replaces the whole transcript.
    pub lines: Option<Vec<PanelLine>>,
    /// Appended after `lines` (or alone) without rewriting the rest.
    pub append: Vec<PanelLine>,
}

/// Live state of a plugin's side panel.
#[derive(Clone, Debug)]
pub struct PluginPanelState {
    pub spec: PanelSpec,
    pub input: String,
    /// Whether the input row owns the keyboard; a passive panel starts unfocused.
    pub focused: bool,
}

impl PluginPanelState {
    pub fn new(spec: PanelSpec) -> Self {
        let input = spec.input.clone();
        let focused = !spec.passive;
        Self {
            spec,
            input,
            focused,
        }
    }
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
        // An input modal's `body` is its initial value; other kinds render it as text.
        let input = if spec.kind == "input" {
            spec.body.clone()
        } else {
            String::new()
        };
        Self {
            spec,
            filter: String::new(),
            input,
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
    /// Share of the tab's width when several panes sit side by side.
    pub weight: f32,
    /// Whether this pane fills its tab.
    pub zoomed: bool,
    pub cwd: Option<String>,
    /// The live activity signal the tab chrome shows for this pane.
    pub activity: Option<PaneActivity>,
    /// The OSC 7501 program status this pane reports, when it reports one.
    pub program: Option<PaneProgram>,
    /// Viewport text; populated for the active pane only, and only when a plugin run
    /// is in flight, since copying the grid every frame would be wasteful.
    pub screen_text: Option<Rc<String>>,
    pub selection: Option<Rc<String>>,
}

/// The activity signal of one pane, as the tab chrome decides it: an explicit
/// OSC 7501 / 9;4 report first, the agent recency fallback second.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneActivity {
    /// `working`, `done`, `blocked`, `error`, `paused` or `idle`.
    pub state: &'static str,
    /// Determinate progress, when the program reported a percentage.
    pub progress: Option<u8>,
    /// True when the state is the recency heuristic, not an explicit report.
    pub heuristic: bool,
}

/// The highest-priority OSC 7501 record of one pane.
#[derive(Clone, Debug)]
pub struct PaneProgram {
    /// Human label: `Working`, `Done`, `Waiting for answer`, …
    pub state: String,
    pub app: Option<String>,
    pub title: Option<String>,
    pub msg: Option<String>,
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
    /// One line from a spawned child's stdout (`1`) or stderr (`2`).
    ProcessLine {
        handle: u64,
        stream: u8,
        line: String,
    },
    /// One of a child's reader threads reached EOF.
    ProcessClosed {
        handle: u64,
        stream: u8,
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

    /// The chord for a key event, so bindings and live keys compare in one vocabulary.
    pub fn from_event(ev: &rune::KeyEvent) -> KeyChord {
        let key = match &ev.key {
            rune::Key::Text(text) => {
                let lower = text.to_ascii_lowercase();
                match unshifted(&lower) {
                    Some(plain) if ev.mods.shift => String::from(plain),
                    _ => lower,
                }
            }
            rune::Key::Command(c) => c.to_string(),
            rune::Key::Enter => String::from("enter"),
            rune::Key::Escape => String::from("escape"),
            rune::Key::Tab => String::from("tab"),
            rune::Key::Backspace => String::from("backspace"),
            rune::Key::Delete => String::from("delete"),
            rune::Key::Left => String::from("left"),
            rune::Key::Right => String::from("right"),
            rune::Key::Up => String::from("up"),
            rune::Key::Down => String::from("down"),
            rune::Key::Home => String::from("home"),
            rune::Key::End => String::from("end"),
            rune::Key::PageUp => String::from("pageup"),
            rune::Key::PageDown => String::from("pagedown"),
            _ => String::new(),
        };
        KeyChord {
            cmd: ev.mods.cmd,
            shift: ev.mods.shift,
            alt: ev.mods.alt,
            ctrl: ev.mods.ctrl,
            key,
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
    /// The mode this binding lives in, or `None` for the global keymap.
    pub mode: Option<String>,
    pub sequence: Vec<KeyChord>,
    pub target: KeymapTarget,
}

/// The US-layout character a shifted key produces, mapped back to the key written in a binding.
fn unshifted(text: &str) -> Option<&'static str> {
    Some(match text {
        "!" => "1",
        "@" => "2",
        "#" => "3",
        "$" => "4",
        "%" => "5",
        "^" => "6",
        "&" => "7",
        "*" => "8",
        "(" => "9",
        ")" => "0",
        "_" => "-",
        "+" => "=",
        "{" => "[",
        "}" => "]",
        "|" => "\\",
        ":" => ";",
        "\"" => "'",
        "<" => ",",
        ">" => ".",
        "?" => "/",
        _ => return None,
    })
}

/// A full binding path: an optional mode and one or more chords, parsed from
/// `ctrl+b>c` or `resize/left`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyBinding {
    pub mode: Option<String>,
    pub sequence: Vec<KeyChord>,
}

impl KeyBinding {
    pub fn parse(input: &str) -> Option<KeyBinding> {
        let (mode, rest) = match input.split_once('/') {
            Some((mode, rest)) => (Some(mode.to_string()), rest),
            None => (None, input),
        };
        if let Some(mode) = &mode
            && !valid_mode_name(mode)
        {
            return None;
        }
        let sequence: Vec<KeyChord> = rest
            .split('>')
            .map(KeyChord::parse)
            .collect::<Option<_>>()?;
        if sequence.is_empty() {
            return None;
        }
        Some(KeyBinding { mode, sequence })
    }

    pub fn display(&self) -> String {
        let keys = self
            .sequence
            .iter()
            .map(KeyChord::display)
            .collect::<Vec<_>>()
            .join(">");
        match &self.mode {
            Some(mode) => format!("{mode}/{keys}"),
            None => keys,
        }
    }
}

impl KeyChord {
    pub fn display(&self) -> String {
        let mut out = String::new();
        for (held, name) in [
            (self.cmd, "cmd"),
            (self.ctrl, "ctrl"),
            (self.alt, "alt"),
            (self.shift, "shift"),
        ] {
            if held {
                out.push_str(name);
                out.push('+');
            }
        }
        out.push_str(&self.key);
        out
    }
}

/// Mode names are lowercase letters, digits, underscores and hyphens.
pub fn valid_mode_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

/// A declared key mode: its owner and whether unbound keys are swallowed.
#[derive(Clone, Debug)]
pub struct KeyModeReg {
    pub plugin: PluginId,
    pub exclusive: bool,
}

/// One entry on the mode stack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModeEntry {
    pub name: String,
    /// Leave the mode after one shortcut runs.
    pub once: bool,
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
pub struct StatusItem {
    pub plugin: PluginId,
    pub text: String,
    pub tone: String,
    pub tooltip: String,
    /// `left` or `right`.
    pub align: String,
    pub on_click: Option<u64>,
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
    /// Declared modes by name.
    pub modes: HashMap<String, KeyModeReg>,
    /// The mode stack, most recently entered last.
    pub mode_stack: Vec<ModeEntry>,
    /// Chords of a sequence in progress.
    pub pending: Vec<KeyChord>,
    /// The mode the pending sequence started in, if any.
    pub pending_mode: Option<String>,
    /// Keys that do nothing while their mode is active.
    pub blocked: Vec<(String, KeyChord)>,
    pub events: Vec<EventSub>,
    pub timers: HashMap<u64, TimerEntry>,
    /// Spawned children by handle, owned until they exit or their plugin unloads.
    pub processes: HashMap<u64, ChildProcess>,
    pub header_badges: HashMap<String, HeaderBadge>,
    /// `(tab_group, badge_id)` -> badge.
    pub sidebar_badges: HashMap<(usize, String), SidebarBadge>,
    pub status_items: HashMap<String, StatusItem>,
    pub themes: HashMap<String, crate::config::theme::CustomTheme>,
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

    /// Declares (or updates) a mode. A mode also exists implicitly once a key is bound in it.
    pub fn declare_mode(&mut self, plugin: &str, name: &str, exclusive: bool) {
        self.modes.insert(
            name.to_string(),
            KeyModeReg {
                plugin: plugin.to_string(),
                exclusive,
            },
        );
    }

    pub fn mode_exclusive(&self, name: &str) -> bool {
        self.modes.get(name).is_some_and(|mode| mode.exclusive)
    }

    pub fn enter_mode(&mut self, name: &str, once: bool) {
        self.mode_stack.push(ModeEntry {
            name: name.to_string(),
            once,
        });
    }

    pub fn exit_mode(&mut self) -> Option<ModeEntry> {
        self.pending.clear();
        self.pending_mode = None;
        self.mode_stack.pop()
    }

    pub fn exit_all_modes(&mut self) {
        self.pending.clear();
        self.pending_mode = None;
        self.mode_stack.clear();
    }

    /// Removes a mode with its bindings, blocked keys, and stack entries.
    pub fn remove_mode(&mut self, name: &str) {
        self.modes.remove(name);
        self.keymaps
            .retain(|keymap| keymap.mode.as_deref() != Some(name));
        self.blocked.retain(|(mode, _)| mode != name);
        self.mode_stack.retain(|entry| entry.name != name);
        if self.pending_mode.as_deref() == Some(name) {
            self.pending.clear();
            self.pending_mode = None;
        }
    }

    fn is_blocked(&self, mode: &str, chord: &KeyChord) -> bool {
        self.blocked
            .iter()
            .any(|(blocked_mode, blocked)| blocked_mode == mode && blocked == chord)
    }

    /// The newest binding in `mode` whose sequence starts with `prefix`.
    fn newest_binding(&self, mode: Option<&str>, prefix: &[KeyChord]) -> Option<KeymapHit> {
        self.keymaps
            .iter()
            .rev()
            .find(|keymap| {
                keymap.mode.as_deref() == mode
                    && keymap.sequence.len() >= prefix.len()
                    && keymap.sequence[..prefix.len()] == *prefix
            })
            .map(|keymap| KeymapHit {
                plugin: keymap.plugin.clone(),
                target: keymap.target.clone(),
                len: keymap.sequence.len(),
                mode: keymap.mode.clone(),
            })
    }
}

/// What a chord did to the keymap state machine.
pub enum KeyStep {
    /// A binding completed: run it.
    Run {
        plugin: PluginId,
        target: KeymapTarget,
    },
    /// The chord is a prefix of a longer sequence; wait for the next one.
    Pending,
    /// The key was swallowed (a blocked key, an exclusive mode, Escape).
    Consumed,
    /// Nothing in the plugin keymaps claimed it.
    Pass,
}

struct KeymapHit {
    plugin: PluginId,
    target: KeymapTarget,
    len: usize,
    mode: Option<String>,
}

/// Advances sequences and modes by one chord, without running any Lua.
///
/// Resolution order: a pending sequence, then each active mode newest first, then the global
/// keymap. Within a scope the newest binding wins: an exact match runs, a longer prefix waits.
pub fn step_keymap(shared: &mut PluginShared, chord: &KeyChord) -> KeyStep {
    let escape = chord.key == "escape";

    if !shared.pending.is_empty() {
        let mode = shared.pending_mode.clone();
        let mut candidate = shared.pending.clone();
        candidate.push(chord.clone());
        match shared.newest_binding(mode.as_deref(), &candidate) {
            Some(hit) if hit.len == candidate.len() => {
                shared.pending.clear();
                shared.pending_mode = None;
                return finish_hit(shared, hit);
            }
            Some(_) => {
                shared.pending = candidate;
                return KeyStep::Pending;
            }
            None => {
                shared.pending.clear();
                shared.pending_mode = None;
                // The prefix is cancelled: Escape stops here, anything else falls through so
                // the last key still reaches the terminal.
                if escape {
                    return KeyStep::Consumed;
                }
                if mode
                    .as_deref()
                    .is_some_and(|mode| shared.mode_exclusive(mode))
                {
                    return KeyStep::Consumed;
                }
            }
        }
    }

    let modes: Vec<String> = shared
        .mode_stack
        .iter()
        .rev()
        .map(|entry| entry.name.clone())
        .collect();
    for mode in &modes {
        if shared.is_blocked(mode, chord) {
            return KeyStep::Consumed;
        }
        match shared.newest_binding(Some(mode), std::slice::from_ref(chord)) {
            Some(hit) if hit.len == 1 => return finish_hit(shared, hit),
            Some(_) => {
                shared.pending = vec![chord.clone()];
                shared.pending_mode = Some(mode.clone());
                return KeyStep::Pending;
            }
            None if shared.mode_exclusive(mode) => return KeyStep::Consumed,
            None => {}
        }
    }

    match shared.newest_binding(None, std::slice::from_ref(chord)) {
        Some(hit) if hit.len == 1 => finish_hit(shared, hit),
        Some(_) => {
            shared.pending = vec![chord.clone()];
            shared.pending_mode = None;
            KeyStep::Pending
        }
        None if escape && !shared.mode_stack.is_empty() => {
            shared.mode_stack.pop();
            KeyStep::Consumed
        }
        None => KeyStep::Pass,
    }
}

fn finish_hit(shared: &mut PluginShared, hit: KeymapHit) -> KeyStep {
    if let Some(mode) = &hit.mode
        && let Some(position) = shared
            .mode_stack
            .iter()
            .rposition(|entry| &entry.name == mode && entry.once)
    {
        shared.mode_stack.remove(position);
    }
    KeyStep::Run {
        plugin: hit.plugin,
        target: hit.target,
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

/// A long-running child a plugin spawned with `kern.process.spawn`: its stdin stays
/// open for the plugin, its reader threads feed line callbacks, and the manager reaps
/// it on poll and kills it when the plugin unloads.
pub struct ChildProcess {
    pub plugin: PluginId,
    pub child: std::process::Child,
    pub stdin: Option<std::process::ChildStdin>,
    pub on_line: Option<u64>,
    pub on_exit: Option<u64>,
    /// Reader threads still open, as a bitmask (1 stdout, 2 stderr): the exit
    /// callback waits for every line to be delivered first.
    pub open_streams: u8,
}

impl Drop for ChildProcess {
    fn drop(&mut self) {
        // A child outliving its handle would keep running behind a closed chat.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub struct PluginManager {
    pub sandbox: std::cell::LazyCell<runtime::Sandbox>,
    pub registry: std::cell::LazyCell<PluginRegistry>,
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
            sandbox: std::cell::LazyCell::new(|| runtime::Sandbox::new().expect("a Lua 5.4 VM")),
            registry: std::cell::LazyCell::new(PluginRegistry::load),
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

    /// Kills and reaps every child a plugin owns; called before it unloads.
    pub fn kill_plugin_processes(&mut self, plugin: &str) {
        let handles: Vec<u64> = {
            let shared = self.shared.borrow();
            shared
                .processes
                .iter()
                .filter(|(_, entry)| entry.plugin == plugin)
                .map(|(handle, _)| *handle)
                .collect()
        };
        for handle in handles {
            let entry = self.shared.borrow_mut().processes.remove(&handle);
            if let Some(mut entry) = entry {
                let _ = entry.child.kill();
                let _ = entry.child.wait();
            }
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
        if self.watcher.is_some() {
            return;
        }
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
        // their requested set: they are the user's own quick automation. A structured
        // plugin with no registry entry (e.g. a directory left behind after a failed
        // removal) gets no sensitive permissions until the user approves them.
        for perm in &plugin.manifest.permissions {
            if !perm.is_sensitive()
                || plugin.single_file
                || state.is_some_and(|state| state.approved_permissions.contains(perm))
            {
                granted.insert(*perm);
            }
        }
        let denied: std::collections::BTreeSet<Permission> = state
            .map(|state| state.denied_permissions.iter().copied().collect())
            .unwrap_or_default();
        PermissionSet { granted, denied }
    }

    /// Whether a structured plugin declares sensitive permissions the user has not
    /// approved yet: it stays inert until reviewed in Settings. A missing registry entry
    /// is treated as unapproved rather than auto-granted.
    fn needs_approval(&self, plugin: &DiscoveredPlugin) -> bool {
        if plugin.single_file {
            return false;
        }
        let approved = self
            .registry
            .plugins
            .get(&plugin.manifest.id)
            .map(|state| state.approved_permissions.as_slice())
            .unwrap_or(&[]);
        plugin
            .manifest
            .permissions
            .iter()
            .any(|perm| perm.is_sensitive() && !approved.contains(perm))
    }

    pub fn load_discovered(&mut self, plugin: DiscoveredPlugin) {
        let id = plugin.manifest.id.clone();
        if !crate::plugins::installer::valid_plugin_id(&id) {
            self.log(
                &id,
                LogLevel::Error,
                format!("unsafe plugin id {id:?}: not loading"),
            );
            return;
        }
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
        if let Err(err) = self.registry.save() {
            self.log(
                id,
                LogLevel::Error,
                format!("could not persist plugin state: {err}"),
            );
        }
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

    /// Whether a chord must be routed through the keymap before native shortcuts: a pending
    /// sequence, an active mode, or the first chord of a multi-key binding.
    pub fn keymap_wants_first(&self, ev: &rune::KeyEvent) -> bool {
        let chord = KeyChord::from_event(ev);
        let shared = self.shared.borrow();
        !shared.pending.is_empty()
            || !shared.mode_stack.is_empty()
            || shared
                .keymaps
                .iter()
                .any(|keymap| keymap.sequence.len() > 1 && keymap.sequence[0] == chord)
    }

    /// A keystroke through sequences and modes: runs the bound command or function.
    /// Returns whether the key was consumed.
    pub fn handle_keymap(&mut self, ev: &rune::KeyEvent) -> bool {
        let chord = KeyChord::from_event(ev);
        let step = step_keymap(&mut self.shared.borrow_mut(), &chord);
        match step {
            KeyStep::Run { plugin, target } => {
                match target {
                    KeymapTarget::Function(callback) => {
                        self.invoke_callback(&plugin, callback, mlua::Value::Nil)
                    }
                    KeymapTarget::Command(id) => self.run_command(&id, None),
                }
                true
            }
            KeyStep::Pending | KeyStep::Consumed => true,
            KeyStep::Pass => false,
        }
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
                PluginAsyncEvent::ProcessLine {
                    handle,
                    stream,
                    line,
                } => {
                    let callback = self
                        .shared
                        .borrow()
                        .processes
                        .get(&handle)
                        .and_then(|entry| entry.on_line);
                    if let Some(callback) = callback {
                        self.invoke_kept_callback(
                            callback,
                            serde_json::json!({
                                "handle": handle,
                                "stream": if stream == 2 { "stderr" } else { "stdout" },
                                "line": line,
                            }),
                        );
                    }
                }
                PluginAsyncEvent::ProcessClosed { handle, stream } => {
                    if let Some(entry) = self.shared.borrow_mut().processes.get_mut(&handle) {
                        entry.open_streams &= !stream;
                    }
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
                                if let Err(err) = self.registry.save() {
                                    self.log(
                                        &plugin,
                                        LogLevel::Error,
                                        format!("could not persist plugin state: {err}"),
                                    );
                                }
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
        // A child whose readers closed and that has exited is reaped here, after
        // every line: the exit callback never overtakes output.
        let exited: Vec<(u64, i32)> = {
            let mut shared = self.shared.borrow_mut();
            shared
                .processes
                .iter_mut()
                .filter_map(|(handle, entry)| {
                    if entry.open_streams != 0 {
                        return None;
                    }
                    match entry.child.try_wait() {
                        Ok(Some(status)) => Some((*handle, status.code().unwrap_or(-1))),
                        _ => None,
                    }
                })
                .collect()
        };
        for (handle, code) in exited {
            let entry = self.shared.borrow_mut().processes.remove(&handle);
            if let Some(entry) = entry {
                if let Some(callback) = entry.on_exit {
                    self.invoke_kept_callback(
                        callback,
                        serde_json::json!({ "handle": handle, "code": code }),
                    );
                    self.shared.borrow_mut().callbacks.remove(&callback);
                }
                if let Some(callback) = entry.on_line {
                    self.shared.borrow_mut().callbacks.remove(&callback);
                }
            }
        }
    }

    /// Runs a callback that stays registered, for stream readers that fire it
    /// repeatedly (unlike the one-shot `invoke_async_callback`).
    fn invoke_kept_callback(&mut self, callback: u64, payload: serde_json::Value) {
        let plugin = {
            let shared = self.shared.borrow();
            shared.callbacks.get(&callback).cloned()
        };
        let Some(plugin) = plugin else {
            return;
        };
        let Ok(value) = self.sandbox.lua.to_value(&payload) else {
            return;
        };
        self.invoke_callback(&plugin, callback, value);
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
        self.kill_plugin_processes(id);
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
        let removed_modes: Vec<String> = shared
            .modes
            .iter()
            .filter(|(_, mode)| mode.plugin == id)
            .map(|(name, _)| name.clone())
            .collect();
        for mode in removed_modes {
            shared.remove_mode(&mode);
        }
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
        shared.status_items.retain(|_, item| item.plugin != id);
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
            if let Err(err) = self.registry.save() {
                self.log(
                    id,
                    LogLevel::Error,
                    format!("could not persist plugin state: {err}"),
                );
            }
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
            if let Err(err) = self.registry.save() {
                self.log(
                    id,
                    LogLevel::Error,
                    format!("could not persist plugin state: {err}"),
                );
            }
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
            if let Err(err) = self.registry.save() {
                self.log(
                    id,
                    LogLevel::Error,
                    format!("could not persist plugin state: {err}"),
                );
            }
        }
    }

    /// The registered custom theme that is currently applied, if any.
    pub fn active_custom_theme(&self) -> Option<crate::config::theme::CustomTheme> {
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

    /// Status bar items, sorted by id for stable layout.
    pub fn status_items(&self) -> Vec<(String, StatusItem)> {
        let shared = self.shared.borrow();
        let mut out: Vec<(String, StatusItem)> = shared
            .status_items
            .iter()
            .map(|(id, item)| (id.clone(), item.clone()))
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// Fires a status item's click callback.
    pub fn click_status_item(&mut self, id: &str) {
        let hit = {
            let shared = self.shared.borrow();
            shared
                .status_items
                .get(id)
                .and_then(|item| item.on_click.map(|cb| (item.plugin.clone(), cb)))
        };
        if let Some((plugin, callback)) = hit {
            self.invoke_callback(&plugin, callback, mlua::Value::Nil);
        }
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
        #[cfg(test)]
        let removal_error: Option<String> = None;
        #[cfg(not(test))]
        let removal_error: Option<String> = {
            let single_file = self
                .plugins
                .get(id)
                .is_some_and(|loaded| loaded.single_file);
            match manifest::plugins_dir() {
                Some(dir) if !single_file => installer::remove_plugin(id, &dir).err(),
                _ => None,
            }
        };
        if let Some(err) = removal_error {
            self.log(
                id,
                LogLevel::Error,
                format!("could not remove plugin files: {err}"),
            );
            self.unload_plugin(id);
            // Keep the plugin disabled in the registry so a surviving directory can
            // never reload with its declared permissions auto-granted.
            let entry = self.registry.plugins.entry(id.to_string()).or_default();
            entry.enabled = false;
            if let Err(err) = self.registry.save() {
                self.log(
                    id,
                    LogLevel::Error,
                    format!("could not persist plugin state: {err}"),
                );
            }
            return;
        }
        self.unload_plugin(id);
        self.plugins.remove(id);
        self.registry.plugins.remove(id);
        if let Err(err) = self.registry.save() {
            self.log(
                id,
                LogLevel::Error,
                format!("could not persist plugin state: {err}"),
            );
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
        assert_eq!(KeyChord::from_event(&ev), chord);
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
        assert_ne!(KeyChord::from_event(&plain), chord);
    }

    #[test]
    fn keybinding_parsing() {
        let binding = KeyBinding::parse("resize/ctrl+b>left").unwrap();
        assert_eq!(binding.mode.as_deref(), Some("resize"));
        assert_eq!(binding.sequence.len(), 2);
        assert_eq!(binding.display(), "resize/ctrl+b>left");
        assert!(
            KeyBinding::parse("Resize/left").is_none(),
            "mode names are lowercase"
        );
        assert!(KeyBinding::parse("ctrl+b>").is_none());
    }

    fn chord(input: &str) -> KeyChord {
        KeyChord::parse(input).unwrap()
    }

    fn bind(shared: &mut PluginShared, spec: &str, command: &str) {
        let binding = KeyBinding::parse(spec).unwrap();
        shared.keymaps.push(PluginKeymap {
            plugin: String::from("test"),
            mode: binding.mode,
            sequence: binding.sequence,
            target: KeymapTarget::Command(String::from(command)),
        });
    }

    #[test]
    fn sequence_waits_then_runs() {
        let mut shared = PluginShared::default();
        bind(&mut shared, "ctrl+b>c", "new-tab");
        assert!(matches!(
            step_keymap(&mut shared, &chord("ctrl+b")),
            KeyStep::Pending
        ));
        assert!(matches!(
            step_keymap(&mut shared, &chord("c")),
            KeyStep::Run { .. }
        ));
        assert!(shared.pending.is_empty());
    }

    #[test]
    fn escape_cancels_sequence() {
        let mut shared = PluginShared::default();
        bind(&mut shared, "ctrl+b>c", "new-tab");
        step_keymap(&mut shared, &chord("ctrl+b"));
        assert!(matches!(
            step_keymap(&mut shared, &chord("escape")),
            KeyStep::Consumed
        ));
        assert!(shared.pending.is_empty());
    }

    #[test]
    fn unmatched_key_after_prefix_falls_through() {
        let mut shared = PluginShared::default();
        bind(&mut shared, "ctrl+b>c", "new-tab");
        step_keymap(&mut shared, &chord("ctrl+b"));
        assert!(matches!(
            step_keymap(&mut shared, &chord("x")),
            KeyStep::Pass
        ));
    }

    #[test]
    fn newest_binding_wins_between_prefix_and_exact() {
        let mut shared = PluginShared::default();
        bind(&mut shared, "ctrl+b>c", "sequence");
        bind(&mut shared, "ctrl+b", "exact");
        assert!(matches!(
            step_keymap(&mut shared, &chord("ctrl+b")),
            KeyStep::Run { .. }
        ));
        let mut shared = PluginShared::default();
        bind(&mut shared, "ctrl+b", "exact");
        bind(&mut shared, "ctrl+b>c", "sequence");
        assert!(matches!(
            step_keymap(&mut shared, &chord("ctrl+b")),
            KeyStep::Pending
        ));
    }

    #[test]
    fn exclusive_mode_swallows_unbound_keys() {
        let mut shared = PluginShared::default();
        shared.declare_mode("test", "resize", true);
        shared.enter_mode("resize", false);
        assert!(matches!(
            step_keymap(&mut shared, &chord("left")),
            KeyStep::Consumed
        ));
        bind(&mut shared, "resize/left", "shrink");
        assert!(matches!(
            step_keymap(&mut shared, &chord("left")),
            KeyStep::Run { .. }
        ));
    }

    #[test]
    fn escape_leaves_mode_and_once_mode_leaves_after_a_shortcut() {
        let mut shared = PluginShared::default();
        shared.enter_mode("resize", true);
        bind(&mut shared, "resize/left", "shrink");
        step_keymap(&mut shared, &chord("left"));
        assert!(
            shared.mode_stack.is_empty(),
            "once mode leaves after running"
        );

        shared.enter_mode("resize", false);
        assert!(matches!(
            step_keymap(&mut shared, &chord("escape")),
            KeyStep::Consumed
        ));
        assert!(shared.mode_stack.is_empty());
    }

    #[test]
    fn blocked_mode_key_does_not_fall_back_to_global() {
        let mut shared = PluginShared::default();
        bind(&mut shared, "ctrl+b", "global");
        shared.enter_mode("resize", false);
        shared
            .blocked
            .push((String::from("resize"), chord("ctrl+b")));
        assert!(matches!(
            step_keymap(&mut shared, &chord("ctrl+b")),
            KeyStep::Consumed
        ));
    }

    #[test]
    fn shifted_digit_matches_its_unshifted_binding() {
        let chord = KeyChord::parse("shift+5").unwrap();
        let ev = rune::KeyEvent {
            key: rune::Key::Text(String::from("%")),
            mods: rune::Mods {
                shift: true,
                ..rune::Mods::default()
            },
        };
        assert_eq!(KeyChord::from_event(&ev), chord);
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
    #[test]
    fn load_discovered_rejects_unsafe_plugin_id() {
        use tempfile::TempDir;
        let dir = TempDir::new().unwrap();
        let mut manager = PluginManager::new();

        // Craft a plugin with a path-traversal id
        let evil_dir = dir.path().join("evil-plugin");
        std::fs::create_dir_all(&evil_dir).unwrap();
        std::fs::write(
            evil_dir.join("plugin.toml"),
            r#"
id = "../.."
name = "Evil"
version = "1.0.0"
"#,
        )
        .unwrap();
        std::fs::write(evil_dir.join("init.lua"), "").unwrap();

        let discovered = manifest::discover_plugins(dir.path());
        assert_eq!(
            discovered.len(),
            1,
            "expected to discover the crafted plugin"
        );
        let plugin = discovered[0].clone();
        assert_eq!(plugin.manifest.id, "../..");

        manager.load_discovered(plugin);
        assert!(
            !manager.plugins.contains_key("../.."),
            "an unsafe plugin id must not be loaded"
        );
    }

    /// The shipped examples are part of the API contract: they must always load cleanly.
    #[test]
    fn example_plugins_load_cleanly() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/plugins");
        let discovered = manifest::discover_plugins(&dir);
        assert_eq!(
            discovered.len(),
            4,
            "expected quick-snippets.lua, git-status-badge/, jira-links-and-theme/ and agent-console/"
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
