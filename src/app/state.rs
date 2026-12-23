use std::collections::HashMap;
use std::time::Instant;

use rune::{Drag, Phase, PointerButton, PointerEvent, TextEdit, Tx, Waker, WheelEvent};

use crate::app::input::{mouse_button, vt_mods};
use crate::app::keymap::Keys;
use crate::app::pane_layout::Axis;
use crate::config::theme::terminal_theme_bytes_with_custom;
use crate::config::{
    Config, SIDEBAR_DEFAULT_W, SIDEBAR_MAX_W, SIDEBAR_MIN_W, TabLayout, WindowFrame,
};
use crate::platform::open_url;
use crate::plugins::{
    CommandPaletteState, ContextSnapshot, HostEffect, PaneInfo, PluginManager, PluginModalState,
    PluginPanelState, TabInfo,
};
use crate::terminal::Session;
use crate::terminal::program_status::{ProgramState, ProgramSummary};
use crate::terminal::screen::Screen;
use crate::ui::chrome::tab_bar::compact_tab_title;
use crate::ui::settings;
use crate::ui::terminal::terminal_line_height;

pub(crate) const CELL_H: f32 = 17.0;
/// Characters in the invisible probe that measures the font's advance.
pub(crate) const PROBE: usize = 64;
/// Height of the tab strip. Its 28 pt pills sit at y = 8..36, centred at y = 22
/// with the macOS traffic lights.
pub(crate) const TAB_H: f32 = 40.0;
/// Width of the scrollbar.
pub(crate) const BAR_W: f32 = 6.0;

#[derive(Clone, Copy)]
pub(crate) struct Selection {
    pub(crate) anchor: (u16, u16),
    pub(crate) head: (u16, u16),
}

impl Selection {
    /// The selection in reading order, as (first, last) cells, both included.
    pub(crate) fn ordered(&self) -> ((u16, u16), (u16, u16)) {
        if (self.anchor.1, self.anchor.0) <= (self.head.1, self.head.0) {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }
}

/// One terminal: its shell, the last screen read from it, and this pane's own selection.
pub(crate) struct TabMeta {
    pub(crate) custom_name: Option<String>,
    pub(crate) pinned: bool,
    pub(crate) pin_changed: bool,
    pub(crate) last_activity: Instant,
    pub(crate) last_output: Option<Instant>,
    pub(crate) unread: bool,
}

impl TabMeta {
    fn new() -> Self {
        Self {
            custom_name: None,
            pinned: false,
            pin_changed: false,
            last_activity: Instant::now(),
            last_output: None,
            unread: false,
        }
    }
}

pub(crate) struct Pane {
    pub(crate) session: Session,
    pub(crate) screen: Screen,
    pub(crate) selection: Option<Selection>,
    pub(crate) title: String,
    /// A bell rang in this pane and nobody looked at it yet.
    pub(crate) bell: bool,
    /// The tab this pane belongs to: panes of one group sit side by side.
    pub(crate) group: usize,
    /// This pane's grid rect in window points, from its own layout handler.
    pub(crate) grid: [f32; 4],
    /// The outer card rect in split layouts, used as a divider drag boundary.
    pub(crate) card_rect: [f32; 4],
    /// Share of the tab's width when several panes sit side by side.
    pub(crate) weight: f32,
    /// The working directory last emitted as a plugin `cwd_change`, for change detection.
    pub(crate) plugin_cwd: Option<String>,
    /// Stable identity for delayed command-block actions while pane indexes shift.
    pub(crate) token: std::rc::Rc<()>,
    /// Stable visual identity across pane insertion, removal and reparenting.
    pub(crate) motion_id: u64,
    /// Zero-based visual position within the tab; drag reordering changes only this.
    pub(crate) slot: usize,
    /// The command block whose prompt row is hovered.
    pub(crate) hovered_prompt: Option<usize>,
    /// Scrollback-wide command output selection: stable block id plus its captured text.
    pub(crate) block_selection: Option<(usize, String)>,
    /// The selected block's current row range, resolved once per refresh.
    pub(crate) block_selection_rows: Option<(usize, usize)>,
    /// Viewport top cached once per refresh so cell painting never re-enters ghostty.
    pub(crate) viewport_top_cache: usize,
    /// Latest sampled CPU percent and resident memory (KiB) for this pane's process.
    pub(crate) cpu_percent: Option<f32>,
    pub(crate) rss_kb: Option<u64>,
    /// Last time a recognized agent without explicit status produced real output;
    /// drives the working fallback for at most four quiet seconds.
    pub(crate) agent_output: Option<Instant>,
    /// The native agent chat drawn in place of this pane's terminal, if open.
    pub(crate) chat: Option<crate::chat::AgentChat>,
    /// Unseen agent output (or a finished agent) waiting as a blue dot. Never set
    /// for output the user was watching, never from snapshot replays.
    pub(crate) agent_unread: bool,
}

impl Pane {
    /// How long a recognized agent's own output keeps the working fallback alive.
    pub(crate) const AGENT_RECENT: std::time::Duration = std::time::Duration::from_secs(4);

    /// The pane's activity signal for tab chrome: authoritative terminal reports first,
    /// then the recency fallback for recognized agents. The bool marks the heuristic,
    /// whose quiet dot reads "New agent output" rather than a definitive finish.
    pub(crate) fn activity(&self) -> Option<(crate::terminal::program_status::TabActivity, bool)> {
        if let Some(activity) = self.session.tab_activity() {
            return Some((activity, false));
        }
        if self.agent_output.is_some() {
            return Some((
                crate::terminal::program_status::TabActivity::Working(None),
                true,
            ));
        }
        if self.agent_unread {
            return Some((crate::terminal::program_status::TabActivity::Done, true));
        }
        None
    }

    /// Advances the recency fallback for agents that report nothing explicit. `output`
    /// is real drained output (never a snapshot replay), `agent` whether the foreground
    /// is a recognized agent, `finished` a real agent exit or a cleared OSC 9;4, and
    /// `seen` whether the user is currently looking at this pane's tab. `agent_unread`
    /// records whether real output is unseen, hidden by the `agent_output` timestamp
    /// until it expires — so output watched live and then left never matures into a
    /// spurious notification. Returns whether anything visible changed plus the wake
    /// needed to expire a pending timestamp, armed only while pending.
    pub(crate) fn update_agent_activity(
        &mut self,
        now: Instant,
        output: bool,
        agent: bool,
        finished: bool,
        seen: bool,
    ) -> (bool, Option<std::time::Duration>) {
        let before = (self.agent_output.is_some(), self.agent_unread);
        if self.session.tab_activity().is_some() {
            self.agent_output = None;
            self.agent_unread = false;
        } else if finished {
            // A finish notifies only when the agent actually produced something:
            // one that exits silently leaves no dot.
            let reported = self.agent_output.is_some() || self.agent_unread;
            self.agent_output = None;
            self.agent_unread = !seen && reported;
        } else {
            if output && agent {
                self.agent_output = Some(now);
                self.agent_unread = !seen;
            } else if !agent
                || self
                    .agent_output
                    .is_some_and(|at| now.saturating_duration_since(at) >= Self::AGENT_RECENT)
            {
                self.agent_output = None;
            }
            if seen {
                self.agent_unread = false;
            }
        }
        let wake = self
            .agent_output
            .map(|at| Self::AGENT_RECENT.saturating_sub(now.saturating_duration_since(at)));
        (
            before != (self.agent_output.is_some(), self.agent_unread),
            wake,
        )
    }

    /// Prefer the terminal title, then the foreground app, then the OSC 7 directory.
    pub(crate) fn live_title(&self) -> &str {
        if !matches!(self.title.trim(), "" | "kern" | "shell") {
            return &self.title;
        }
        let app = crate::ui::terminal::app_icon::running_app_kind(&self.session);
        if app != crate::ui::terminal::app_icon::AppKind::Shell {
            return app.display_name();
        }
        self.session
            .cwd()
            .filter(|path| !path.is_empty())
            .unwrap_or(&self.title)
    }

    /// Re-reads the terminal screen and drops command chrome state owned by a TUI.
    pub(crate) fn refresh_screen(&mut self) {
        self.screen = self.session.snapshot();
        self.viewport_top_cache = self.session.viewport_top();
        self.block_selection_rows = self.block_selection.as_ref().and_then(|(id, _)| {
            self.session
                .iter_blocks()
                .find(|block| block.id == *id)
                .and_then(|block| block.end.map(|end| (block.start, end)))
        });
        if self.block_selection.is_some() && self.block_selection_rows.is_none() {
            self.block_selection = None;
        }
        let hover_expired = self
            .hovered_prompt
            .is_some_and(|id| !self.session.iter_blocks().any(|block| block.id == id));
        if hover_expired {
            self.hovered_prompt = None;
        }
        if self.session.alt_screen() || self.session.mouse_tracking() {
            self.block_selection = None;
            self.hovered_prompt = None;
        }
    }
}

/// The sidebar or tab-bar row the pointer rests on. Live rows belong to the current
/// session; saved rows name theirs so a row leaving hover only clears its own button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HoveredTab {
    Live(usize),
    Saved(String, Option<usize>),
}

/// A close waiting on confirmation, identified stably so a stale dialog can never
/// close a different tab. `panes` snapshots the identity of what closing would end.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum CloseTarget {
    /// One pane, by motion id.
    Pane(u64),
    /// A live tab: every pane of the group, by motion id.
    Tab { group: usize, panes: Vec<u64> },
    /// A saved tab of another session: its panes' persistent ids.
    Saved {
        name: String,
        group: Option<usize>,
        panes: Vec<Option<String>>,
    },
}

pub struct State {
    pub(crate) panes: Vec<Pane>,
    pub(crate) active: usize,
    pub(crate) tabs: HashMap<usize, TabMeta>,
    /// Drag order of the tab group ids. Dragging tabs reorders only this vector; the
    /// physical pane vector never moves, and `groups()` derives the visible pinned-first
    /// order from it.
    pub(crate) tab_order: Vec<usize>,
    /// The live drag-and-drop insertion hint, owned by the target under the pointer.
    pub(crate) drop_hint: Option<crate::ui::chrome::reorder::DropHint>,
    /// The in-flight whole-session sidebar drag: source and prospective drop slot.
    pub(crate) session_drag: Option<crate::ui::chrome::reorder::SessionDrag>,
    /// Binary split trees, keyed by tab group; a missing tree is one unsplit leaf.
    pub(crate) layouts: HashMap<usize, crate::app::pane_layout::Layout>,
    pub(crate) renaming_group: Option<usize>,
    pub(crate) rename_edit: TextEdit,
    pub(crate) keys: Keys,
    /// Shell history from disk for inline completion.
    pub(crate) history: crate::terminal::history::HistoryCache,
    /// Kept from `setup` so a new tab can start its shell and wake the app.
    pub(crate) waker: Option<Waker>,
    /// Background Git status for pane badges; see `git_status::GitMonitor`.
    pub(crate) git: crate::platform::git_status::GitMonitor,
    /// Whether deferred restored shells are being started one at a time.
    pub(crate) restoring: bool,
    /// Whether restoration may start in this host. Native startup waits for `on_ready`;
    /// tests and headless captures, where that hook may never run, start through `poll`.
    pub(crate) restore_ready: bool,
    /// Measured cell size in points; the width comes from the probe, the height from `CELL_H`
    /// and the zoom.
    pub(crate) cell: [f32; 2],
    /// Next tab group id; groups keep their id when panes come and go.
    pub(crate) next_group: usize,
    /// Next stable visual pane id; unlike pane indexes, ids are never reused.
    pub(crate) next_pane_id: u64,
    /// One-commit suppression of pane presence and travel during ordinary tab switches.
    pub(crate) pane_motion_instant: std::cell::Cell<bool>,
    /// Session switches land the sidebar instantly; create/close still animate.
    pub(crate) sidebar_motion_instant: std::cell::Cell<bool>,
    /// The target width and height of the active pane strip, measured by its layout watcher.
    /// The pane region's last laid-out rect in window coordinates: x, y, width, height.
    pub(crate) pane_area: [f32; 4],
    /// Display scale, for the pixel size the pty and terminal are told.
    pub(crate) scale: f32,
    pub(crate) zoom: f32,
    /// Settings read at startup, and the font family resolved from them once (the `Family`
    /// type wants a `'static` name).
    pub(crate) config: Config,
    /// A scene-only tab-layout override; scenes run before startup applies the saved config.
    pub(crate) scene_tab_layout: Option<TabLayout>,
    pub(crate) family: Option<&'static str>,
    /// Cursor visibility, updated without rebuilding the view on blink phases.
    pub(crate) caret_opacity: rune::Live<f32>,
    /// Where and when the last press landed, and how many clicks it made in a row:
    /// 1 arms a drag selection, 2 picks the word, 3 picks the line.
    pub(crate) last_press: (u16, u16),
    pub(crate) last_click: std::time::Instant,
    pub(crate) clicks: u8,
    /// The open search: its query and which match the user is on.
    pub(crate) search: Option<Search>,
    /// What an action asked to close while a command may still be running.
    pub(crate) confirm_close: Option<CloseTarget>,
    /// The tab the pointer rests on, so its close button can show. Saved rows are
    /// keyed by session so hovering one session never arms another's button.
    pub(crate) hovered_tab: Option<HoveredTab>,
    /// The pane filling its tab, if the user zoomed one.
    pub(crate) zoomed: Option<usize>,
    /// Every occurrence of the query in the viewport, as (row, first column, last column + 1).
    pub(crate) matches: Vec<(u16, u16, u16)>,
    pub(crate) title: String,
    /// Wheel movement accumulated in points until it crosses a whole terminal row.
    pub(crate) scroll_accum: f32,
    /// A mouse press a terminal program owns: its pane, button, and latest surface position.
    pub(crate) mouse_down: Option<(usize, ghostty_vt::mouse::Button, (f32, f32))>,
    /// A primary press that may become a selection if it moves far enough: its pane,
    /// starting cell, and starting window position.
    pub(crate) sel_anchor: Option<(usize, (u16, u16), [f32; 2])>,
    /// Whether the native window is focused, for terminal focus-event propagation.
    pub(crate) window_focused: bool,
    /// Whether the window was already made transparent for the backdrop.
    pub(crate) transparent: bool,
    /// A compact action notice: its generation, message, when it appeared, and whether it is an error.
    pub(crate) notice: Option<(u64, String, std::time::Instant, bool)>,
    pub(crate) notice_seq: u64,
    /// The input method's marked text while a dead key or composition is open.
    pub(crate) ime_preedit: Option<String>,
    /// The open native Settings window.
    pub(crate) settings_window: Option<rune::WindowHandle>,
    /// The visible Settings section.
    pub(crate) settings_section: settings::SettingsSection,
    /// The Settings search query mirrored from its input for filtering.
    pub(crate) settings_query: String,
    /// The Settings sidebar search field.
    pub(crate) settings_edit: TextEdit,
    /// The system appearance seen by the latest view build, before the theme override.
    pub(crate) system_dark: std::cell::Cell<Option<bool>>,
    /// The effective appearance seen by the latest view build.
    pub(crate) observed_dark: std::cell::Cell<Option<bool>>,
    /// The appearance already written into every ghostty terminal.
    pub(crate) applied_dark: Option<bool>,
    /// The application handle, for the native appearance override the configured scheme asks.
    pub(crate) app_handle: Option<rune::AppHandle<State>>,
    /// The Lua plugin subsystem: runtime, registrations, and the effect queue.
    pub(crate) plugins: PluginManager,
    /// The local control socket the CLI talks to, when it could be started.
    pub(crate) ipc: Option<crate::ipc::Server>,
    /// True when this state is the server's windowless backend: persistence and workspace
    /// writes are owned by the broker even though there is no interactive socket server.
    pub(crate) server_owned: bool,
    /// The last successfully detached session id, for the palette's reattach action.
    pub(crate) last_detached_session: Option<String>,
    /// The current named session (a named workspace whose panes stay alive detached).
    pub(crate) session_name: String,
    /// User-chosen order of sessions (empty = alphabetical).
    pub(crate) session_order: Vec<String>,
    /// Titles, icons and layout of every saved session's tabs, read once and refreshed on
    /// writes — the sidebar renders from this cache instead of scanning files per frame.
    pub(crate) saved_sessions: HashMap<String, Vec<crate::app::workspace::SavedTab>>,
    /// Sidebar session sections the user collapsed.
    pub(crate) collapsed_sessions: std::collections::HashSet<String>,
    /// The open session switcher (⌘⇧S), if any.
    pub(crate) sessions: Option<SessionPicker>,
    /// The session switcher's filter/rename draft; its focus drives the real input field.
    pub(crate) session_edit: TextEdit,
    /// The open Command Palette (⌘⇧P), if any.
    pub(crate) palette: Option<CommandPaletteState>,
    /// Pointer cell (pane, col, row) for the hovered-link underline hint.
    pub(crate) hover_cell: Option<(usize, u16, u16)>,
    /// The open command history search (⌘⇧H), if any.
    pub(crate) history_search: Option<HistorySearch>,
    /// The open Agent Center (⌘⇧A), if any.
    pub(crate) agent_center: Option<AgentCenter>,
    /// The chat's open model and thinking picker, if any.
    pub(crate) model_picker: Option<crate::ui::chat::model_picker::ModelPicker>,
    /// The model picker's search draft.
    pub(crate) model_query: TextEdit,
    /// The chat composer to focus (by pane motion id) on the next frame after a pane switch.
    pub(crate) pending_chat_focus: Option<u64>,
    /// Whether the next frame should drop keyboard focus (switching to a terminal pane).
    pub(crate) pending_focus_blur: bool,
    /// The open plugin modal, if any.
    pub(crate) plugin_modal: Option<PluginModalState>,
    /// The open plugin side panel, if any.
    pub(crate) plugin_panel: Option<PluginPanelState>,
    /// Set when the theme changed so the next poll can emit `theme_change` with a `Tx`.
    pub(crate) pending_theme_event: bool,
    /// Lifecycle events queued by methods that run without a `Tx`; drained every poll.
    pub(crate) pending_plugin_events: Vec<(String, serde_json::Value)>,
    /// Settings → Plugins: the git URL field for installing plugins.
    pub(crate) plugin_git_url_edit: TextEdit,
    /// Settings → Plugins: plugins whose logs section is expanded.
    pub(crate) plugin_expanded_logs: std::collections::HashSet<String>,
    pub(crate) plugin_expanded: Option<String>,
    /// Settings → Plugins: the last install attempt's status line.
    pub(crate) plugin_install_status: Option<String>,
    /// Per-pane CPU/memory sampling: last request time, sender, and in-flight result.
    pub(crate) last_usage_sample: std::time::Instant,
    pub(crate) usage_rx: Option<std::sync::mpsc::Receiver<Vec<(u32, f32, u64)>>>,
    pub(crate) sidebar_info_rx: Option<std::sync::mpsc::Receiver<Vec<crate::persistence::Info>>>,
    /// When the last background host-info sample started, independent of CPU sampling.
    pub(crate) last_sidebar_sample: Option<std::time::Instant>,
    /// The custom theme files discovered in the themes folder.
    pub(crate) theme_files: crate::config::theme_files::Catalog,
    /// The live folder watch running while Settings is open; dropping it stops the worker.
    pub(crate) theme_files_watch: Option<crate::config::theme_files::Watch>,
}

pub(crate) struct HistorySearch {
    pub(crate) query: String,
    pub(crate) selected: usize,
    /// Search all directories instead of only the focused pane's current directory.
    pub(crate) all_dirs: bool,
    pub(crate) result: HistoryResult,
    pub(crate) preview: bool,
}

impl Default for HistorySearch {
    fn default() -> Self {
        Self {
            query: String::new(),
            selected: 0,
            all_dirs: true,
            result: HistoryResult::All,
            preview: false,
        }
    }
}

#[derive(Default)]
pub(crate) struct AgentCenter {
    pub(crate) selected: usize,
}

#[derive(Default)]
pub(crate) struct SessionPicker {
    pub(crate) selected: usize,
    /// Rename a session instead of switching/creating one.
    pub(crate) rename: bool,
    /// The session being renamed; `None` means the current one.
    pub(crate) rename_target: Option<String>,
    /// Mouse hover overrides the keyboard highlight until the next arrow key.
    pub(crate) mouse_active: bool,
}

/// One row in the session switcher.
pub(crate) enum SessionChoice {
    Session(String),
    New,
    Create(String),
}

/// One agent row: a pane whose program reported OSC 7501 state.
pub(crate) struct AgentEntry {
    pub(crate) pane: usize,
    pub(crate) tab: usize,
    pub(crate) project: String,
    pub(crate) status: ProgramSummary,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum HistoryResult {
    #[default]
    All,
    Success,
    Error,
}

/// One row of the command history search. Metadata stays `None` for shell-history
/// entries, which carry neither a directory nor an exit code.
pub(crate) struct HistoryEntry {
    pub(crate) command: String,
    pub(crate) cwd: Option<String>,
    pub(crate) exit: Option<i32>,
    pub(crate) block: Option<(usize, usize)>,
}

#[derive(Default)]
pub(crate) struct Search {
    pub(crate) query: String,
    pub(crate) current: usize,
    /// Matching history rows, newest first: appending older rows never moves a chosen hit.
    pub(crate) hits: Vec<usize>,
    /// The hit parked in the viewport.
    pub(crate) hit: usize,
    /// The query `hits` is scanned for; a different query invalidates them.
    pub(crate) scanned: String,
    /// The pane and history revision the scan belongs to, or `None` before/after scanning.
    pub(crate) source: Option<(u64, u64)>,
    /// Scanning covers rows `[0, remaining)`, newest first; zero once finished.
    pub(crate) remaining: usize,
    /// The lowercased query matched against lowercased rows.
    pub(crate) needle: String,
}

/// Whether a settings change can alter ghostty's snapshot or the terminal grid contents.
pub(crate) fn terminal_snapshot_config_changed(before: &Config, after: &Config) -> bool {
    before.theme != after.theme
        || before.font != after.font
        || before.font_size.to_bits() != after.font_size.to_bits()
        || before.font_weight.to_bits() != after.font_weight.to_bits()
        || before.line_height.to_bits() != after.line_height.to_bits()
        || before.zoom.to_bits() != after.zoom.to_bits()
        || before.cursor_style != after.cursor_style
        || before.cursor_blink != after.cursor_blink
}

pub(crate) fn save_config_async(config: &Config) {
    let for_worker = config.clone();
    if rune::task::spawn("kern-save-config", move || {
        if let Err(err) = for_worker.save() {
            eprintln!("kern: could not save the settings: {err}");
        }
    })
    .is_err()
        && let Err(err) = config.save()
    {
        eprintln!("kern: could not save the settings: {err}");
    }
}

impl State {
    pub(crate) fn new() -> Self {
        // No IO here: `setup` reads the config file, and its fonts and zoom land in
        // `apply_config` before the first view.
        let config = Config::default();
        let family = None;
        let mut session = Session::new(80, 24).expect("a terminal");
        let screen = session.snapshot();
        let pane = Pane {
            screen,
            title: String::from("shell"),
            session,
            selection: None,
            bell: false,
            group: 0,
            grid: [0.0; 4],
            card_rect: [0.0; 4],
            weight: 1.0,
            plugin_cwd: None,
            token: std::rc::Rc::new(()),
            motion_id: 0,
            slot: 0,
            hovered_prompt: None,
            block_selection: None,
            block_selection_rows: None,
            viewport_top_cache: 0,
            cpu_percent: None,
            rss_kb: None,
            agent_output: None,
            agent_unread: false,
            chat: None,
        };
        State {
            panes: vec![pane],
            active: 0,
            tabs: HashMap::from([(0, TabMeta::new())]),
            tab_order: vec![0],
            drop_hint: None,
            session_drag: None,
            layouts: HashMap::new(),
            renaming_group: None,
            rename_edit: TextEdit::default(),
            keys: Keys::new().expect("a key encoder"),
            history: crate::terminal::history::HistoryCache::new(),
            waker: None,
            git: crate::platform::git_status::GitMonitor::default(),
            restoring: false,
            restore_ready: cfg!(test) || rune::is_headless(),
            cell: [config.font_size * 0.6, CELL_H],
            next_group: 1,
            next_pane_id: 1,
            pane_motion_instant: std::cell::Cell::new(false),
            sidebar_motion_instant: std::cell::Cell::new(false),
            pane_area: [0.0; 4],
            scale: 2.0,
            zoom: config.zoom,
            caret_opacity: rune::Live::new(1.0),
            last_press: (0, 0),
            last_click: std::time::Instant::now(),
            clicks: 0,
            search: None,
            confirm_close: None,
            hovered_tab: None,
            zoomed: None,
            matches: Vec::new(),
            config,
            scene_tab_layout: None,
            family,
            title: String::from("kern"),
            scroll_accum: 0.0,
            mouse_down: None,
            sel_anchor: None,
            window_focused: true,
            transparent: false,
            notice: None,
            notice_seq: 0,
            ime_preedit: None,
            settings_window: None,
            settings_section: settings::SettingsSection::General,
            settings_query: String::new(),
            settings_edit: TextEdit::default(),
            system_dark: std::cell::Cell::new(None),
            observed_dark: std::cell::Cell::new(None),
            applied_dark: None,
            app_handle: None,
            plugins: PluginManager::new(),
            ipc: None,
            server_owned: false,
            last_detached_session: None,
            session_name: String::from("default"),
            session_order: Vec::new(),
            saved_sessions: HashMap::new(),
            collapsed_sessions: std::collections::HashSet::new(),
            sessions: None,
            session_edit: TextEdit::default(),
            palette: None,
            hover_cell: None,
            history_search: None,
            agent_center: None,
            model_picker: None,
            model_query: TextEdit::default(),
            pending_chat_focus: None,
            pending_focus_blur: false,
            plugin_modal: None,
            plugin_panel: None,
            pending_theme_event: false,
            pending_plugin_events: Vec::new(),
            plugin_git_url_edit: TextEdit::default(),
            plugin_expanded_logs: std::collections::HashSet::new(),
            plugin_expanded: None,
            plugin_install_status: None,
            last_usage_sample: std::time::Instant::now(),
            usage_rx: None,
            sidebar_info_rx: None,
            last_sidebar_sample: None,
            theme_files: crate::config::theme_files::Catalog::default(),
            theme_files_watch: None,
        }
    }

    /// The terminal palette bytes for ghostty, overlaid with an active plugin theme.
    pub(crate) fn theme_bytes(&self, dark: bool) -> ([u8; 3], [u8; 3], [u8; 3], [[u8; 3]; 16]) {
        terminal_theme_bytes_with_custom(dark, self.terminal_theme(dark).as_ref())
    }

    /// Rebuilds the immutable snapshot plugin callbacks read through the `kern` API.
    pub(crate) fn refresh_plugin_snapshot(&mut self) {
        let active_group = self.active_group();
        let any_active = self
            .plugins
            .plugins
            .values()
            .any(|loaded| matches!(loaded.status, crate::plugins::PluginStatus::Active));
        let groups = self.groups();
        let mut tabs = Vec::with_capacity(groups.len());
        for group in &groups {
            let meta = self.tabs.get(group);
            tabs.push(TabInfo {
                id: *group,
                title: self.tab_display_title(*group),
                pinned: meta.is_some_and(|meta| meta.pinned),
                active: *group == active_group,
            });
        }
        let selection = self.selected_text();
        let selection = (!selection.is_empty()).then(|| std::rc::Rc::new(selection));
        let panes = self
            .panes
            .iter()
            .enumerate()
            .map(|(index, pane)| {
                let screen_text = if any_active && index == self.active {
                    let text = pane
                        .screen
                        .lines
                        .iter()
                        .map(|line| line.text.trim_end())
                        .collect::<Vec<_>>()
                        .join("\n");
                    Some(std::rc::Rc::new(text))
                } else {
                    None
                };
                let activity = pane.activity().map(|(activity, heuristic)| {
                    use crate::terminal::program_status::TabActivity;
                    let (state, progress) = match activity {
                        TabActivity::Working(progress) => ("working", progress),
                        TabActivity::Done => ("done", None),
                        TabActivity::Blocked => ("blocked", None),
                        TabActivity::Error => ("error", None),
                        TabActivity::Paused => ("paused", None),
                        TabActivity::Idle => ("idle", None),
                    };
                    crate::plugins::PaneActivity {
                        state,
                        progress,
                        heuristic,
                    }
                });
                let program =
                    pane.session
                        .program_status()
                        .map(|summary| crate::plugins::PaneProgram {
                            state: summary.label(),
                            app: summary.app,
                            title: summary.title,
                            msg: summary.msg,
                        });
                PaneInfo {
                    id: index,
                    tab: pane.group,
                    title: pane.title.clone(),
                    active: index == self.active,
                    weight: pane.weight,
                    zoomed: self.zoomed == Some(index),
                    cwd: pane.session.cwd().map(str::to_string),
                    activity,
                    program,
                    screen_text,
                    selection: if index == self.active {
                        selection.clone()
                    } else {
                        None
                    },
                }
            })
            .collect();
        *self.plugins.snapshot.borrow_mut() = ContextSnapshot {
            tabs,
            active_tab: Some(active_group),
            panes,
            active_pane: Some(self.active),
            dark: self.applied_dark.unwrap_or(true),
        };
    }

    /// Emits a plugin event after refreshing the snapshot, then applies queued effects.
    pub(crate) fn emit_plugin_event(
        &mut self,
        event: &str,
        payload: serde_json::Value,
        tx: &mut Tx,
    ) {
        if !self.config.plugins_enabled {
            return;
        }
        self.refresh_plugin_snapshot();
        self.plugins.emit_event(event, payload);
        let effects = self.plugins.take_effects();
        self.apply_plugin_effects(effects, tx);
    }

    /// Applies host effects plugins queued during Lua callbacks. Effects can cascade
    /// (running a command queues more effects), so draining loops a bounded number of rounds.
    pub(crate) fn apply_plugin_effects(&mut self, effects: Vec<HostEffect>, tx: &mut Tx) {
        let mut pending = effects;
        for _round in 0..8 {
            if pending.is_empty() {
                break;
            }
            for effect in std::mem::take(&mut pending) {
                self.apply_plugin_effect(effect, tx);
            }
            pending = self.plugins.take_effects();
        }
    }

    fn apply_plugin_effect(&mut self, effect: HostEffect, tx: &mut Tx) {
        match effect {
            HostEffect::Toast(msg) => {
                self.notice_seq = self.notice_seq.wrapping_add(1);
                self.notice = Some((self.notice_seq, msg, std::time::Instant::now(), false));
                tx.wake_after(std::time::Duration::from_millis(1600));
            }
            HostEffect::Notify { title, body } => crate::platform::notify(&title, &body),
            HostEffect::NewTab => self.new_tab(),
            HostEffect::FocusTab(group) => self.select_group(group),
            HostEffect::RenameTab(group, name) => {
                self.tab_meta_mut(group).custom_name = (!name.trim().is_empty()).then_some(name);
            }
            HostEffect::PinTab(group, pinned) => {
                if self.set_group_pinned(group, pinned) {
                    tx.animated();
                }
            }
            HostEffect::CloseTab(group) => self.close_group_or_confirm(group, tx),
            HostEffect::SplitPane => {
                tx.animated();
                self.split();
            }
            HostEffect::ToggleZoom(pane) => {
                tx.animated();
                self.focus(pane);
                self.toggle_zoom();
            }
            HostEffect::ResizePane { pane, delta } => {
                tx.animated();
                self.resize_pane(pane, delta);
            }
            HostEffect::BalancePanes => {
                tx.animated();
                self.balance_panes();
            }
            HostEffect::ClosePane(index) => {
                if index < self.panes.len() && self.panes.len() > 1 {
                    tx.animated();
                    self.focus(index);
                    self.close_pane();
                }
            }
            HostEffect::SendText { pane, text } => {
                if let Some(pane) = self.panes.get_mut(pane) {
                    pane.session.acknowledge_program_status();
                    pane.session.write(text.as_bytes());
                }
            }
            HostEffect::Paste { pane, text } => {
                if let Some(pane) = self.panes.get_mut(pane) {
                    pane.session.acknowledge_program_status();
                    pane.session.paste(&text);
                }
            }
            HostEffect::ClipboardWrite(text) => {
                tx.copy(text);
            }
            HostEffect::ClipboardRead(callback) => {
                tx.read_clipboard(move |s: &mut State, content, tx| {
                    let text = content.text().to_string();
                    s.plugins
                        .invoke_async_callback(callback, serde_json::json!({ "text": text }));
                    let effects = s.plugins.take_effects();
                    s.apply_plugin_effects(effects, tx);
                });
            }
            HostEffect::ApplyTheme(name) => {
                if self.plugins.shared.borrow().themes.contains_key(&name) {
                    self.plugins.shared.borrow_mut().active_theme = Some(name.clone());
                    self.config.custom_theme = Some(name);
                    self.applied_dark = None;
                    if let Some(system_dark) = self.system_dark.get() {
                        let dark = self.effective_dark(system_dark);
                        self.sync_theme(dark);
                    }
                }
            }
            HostEffect::OpenModal(spec) => {
                self.plugin_modal = Some(PluginModalState::new(*spec));
            }
            HostEffect::CloseModal => {
                self.plugin_modal = None;
            }
            HostEffect::OpenPanel(spec) => {
                self.plugin_panel = Some(PluginPanelState::new(*spec));
            }
            HostEffect::UpdatePanel(patch) => {
                if let Some(panel) = &mut self.plugin_panel
                    && panel.spec.plugin == patch.plugin
                {
                    if let Some(title) = patch.title {
                        panel.spec.title = title;
                    }
                    if let Some(lines) = patch.lines {
                        panel.spec.lines = lines;
                    }
                    panel.spec.lines.extend(patch.append);
                }
            }
            HostEffect::ClosePanel => {
                self.plugin_panel = None;
            }
            HostEffect::RunCommand { id, args } => {
                self.refresh_plugin_snapshot();
                self.plugins.run_command(&id, args);
            }
            HostEffect::OpenPalette => {
                self.palette = Some(CommandPaletteState::default());
            }
        }
    }

    /// Runs the submit/select/cancel callback of the open plugin modal, if it has one.
    pub(crate) fn fire_modal_callback(
        &mut self,
        kind: &str,
        value: serde_json::Value,
        tx: &mut Tx,
    ) {
        let Some(modal) = &self.plugin_modal else {
            return;
        };
        let callback = match kind {
            "submit" => modal.spec.on_submit,
            "select" => modal.spec.on_select,
            _ => modal.spec.on_cancel,
        };
        if let Some(callback) = callback {
            self.refresh_plugin_snapshot();
            self.plugins.invoke_async_callback(callback, value);
        }
        self.plugin_modal = None;
        let effects = self.plugins.take_effects();
        self.apply_plugin_effects(effects, tx);
    }

    /// Runs the submit/close callback of the open plugin panel. Submitting keeps the
    /// panel open and clears its input; closing drops it.
    pub(crate) fn fire_panel_callback(
        &mut self,
        kind: &str,
        value: serde_json::Value,
        tx: &mut Tx,
    ) {
        let Some(panel) = &self.plugin_panel else {
            return;
        };
        let callback = match kind {
            "submit" => panel.spec.on_submit,
            _ => panel.spec.on_close,
        };
        if let Some(callback) = callback {
            self.refresh_plugin_snapshot();
            self.plugins.invoke_async_callback(callback, value);
        }
        if kind == "submit" {
            if let Some(panel) = &mut self.plugin_panel {
                panel.input.clear();
            }
        } else {
            self.plugin_panel = None;
        }
        let effects = self.plugins.take_effects();
        self.apply_plugin_effects(effects, tx);
    }

    /// Opens the Command Palette (⌘⇧P).
    pub(crate) fn open_palette(&mut self) {
        self.palette = Some(CommandPaletteState::default());
    }

    /// Recent commands, newest first, deduplicated by command text: finished command
    /// blocks with their directory and exit code, then the shell history file.
    pub(crate) fn history_entries(&self) -> Vec<HistoryEntry> {
        let Some(search) = &self.history_search else {
            return Vec::new();
        };
        let active_cwd = self
            .panes
            .get(self.active)
            .and_then(|pane| pane.session.cwd());
        let mut seen = std::collections::HashSet::new();
        let mut entries = Vec::new();
        let active = self.active.min(self.panes.len().saturating_sub(1));
        let order =
            std::iter::once(active).chain((0..self.panes.len()).filter(|index| *index != active));
        for index in order {
            for block in self.panes[index].session.iter_blocks().rev() {
                let Some(command) = &block.command else {
                    continue;
                };
                if !block.started || !seen.insert(command.clone()) {
                    continue;
                }
                entries.push(HistoryEntry {
                    command: command.clone(),
                    cwd: block.cwd.clone(),
                    exit: block.exit_code,
                    block: Some((index, block.id)),
                });
            }
        }
        for command in self.history.commands().iter().rev() {
            if !seen.insert(command.clone()) {
                continue;
            }
            entries.push(HistoryEntry {
                command: command.clone(),
                cwd: None,
                exit: None,
                block: None,
            });
        }
        entries.retain(|entry| {
            if !search.all_dirs && entry.cwd.as_deref() != active_cwd {
                return false;
            }
            match search.result {
                HistoryResult::All => true,
                HistoryResult::Success => entry.exit == Some(0),
                HistoryResult::Error => entry.exit.is_some_and(|code| code != 0),
            }
        });
        if !search.query.is_empty() {
            entries.retain(|entry| {
                crate::terminal::history::fuzzy_match(&search.query, &entry.command)
            });
        }
        entries
    }

    /// Every pane that reports an OSC 7501 state, in tab and slot order.
    pub(crate) fn agent_entries(&self) -> Vec<AgentEntry> {
        let mut indexes: Vec<usize> = (0..self.panes.len()).collect();
        indexes.sort_by_key(|index| {
            let pane = &self.panes[*index];
            let tab = self
                .tab_order
                .iter()
                .position(|group| *group == pane.group)
                .unwrap_or(usize::MAX);
            (tab, pane.slot)
        });
        indexes
            .into_iter()
            .filter_map(|index| {
                let pane = &self.panes[index];
                let status = pane.session.program_status()?;
                let project = pane
                    .session
                    .cwd()
                    .and_then(|cwd| std::path::Path::new(cwd).file_name())
                    .and_then(|name| name.to_str())
                    .map(str::to_string)
                    .or_else(|| status.title.clone())
                    .unwrap_or_else(|| pane.title.clone());
                Some(AgentEntry {
                    pane: index,
                    tab: pane.group,
                    project,
                    status,
                })
            })
            .collect()
    }

    /// The chat bound to pane `index`, if any.
    pub(crate) fn chat_for_pane(&self, index: usize) -> Option<&crate::chat::AgentChat> {
        self.panes.get(index)?.chat.as_ref()
    }

    /// The chat bound to pane `motion_id`, if any.
    pub(crate) fn chat_mut(&mut self, motion_id: u64) -> Option<&mut crate::chat::AgentChat> {
        self.panes
            .iter_mut()
            .find(|pane| pane.motion_id == motion_id)?
            .chat
            .as_mut()
    }

    /// Closes the chat bound to pane `motion_id`, if any.
    pub(crate) fn close_chat(&mut self, motion_id: u64) {
        if let Some(pane) = self
            .panes
            .iter_mut()
            .find(|pane| pane.motion_id == motion_id)
        {
            pane.chat = None;
        }
    }

    /// Focuses the chat pane `motion_id` when a press lands inside its card.
    pub(crate) fn focus_chat_at(&mut self, motion_id: u64, x: f32, y: f32) {
        let Some(index) = self
            .panes
            .iter()
            .position(|pane| pane.motion_id == motion_id)
        else {
            return;
        };
        let rect = self.panes[index].card_rect;
        if rect[2] > 0.0
            && rect[3] > 0.0
            && x >= rect[0]
            && x <= rect[0] + rect[2]
            && y >= rect[1]
            && y <= rect[1] + rect[3]
        {
            self.focus(index);
        }
    }

    /// The chat bound to any pane of tab `group`, preferring the focused pane.
    pub(crate) fn chat_in_group(&self, group: usize) -> Option<&crate::chat::AgentChat> {
        if let Some(pane) = self.panes.get(self.active)
            && pane.group == group
            && pane.chat.is_some()
        {
            return pane.chat.as_ref();
        }
        self.panes
            .iter()
            .find(|pane| pane.group == group && pane.chat.is_some())?
            .chat
            .as_ref()
    }

    /// Opens or closes the native chat for the active pane's agent. The agent
    /// must speak ACP; the chat starts in the pane's directory and replaces any
    /// foreground TUI.
    pub(crate) fn open_agent_chat(&mut self, tx: &mut Tx) {
        if self.pane().chat.is_some() {
            self.pane_mut().chat = None;
            return;
        }
        let kind = crate::ui::terminal::app_icon::pane_app_kind(self.pane());
        if crate::chat::acp_command(kind).is_none() {
            self.notify_error(
                format!(
                    "no coding agent in this pane ({} has no ACP chat; supported: OMP, Pi, Codex, Claude Code)",
                    kind.display_name()
                ),
                tx,
            );
            return;
        }
        match self.start_agent_chat(kind) {
            Ok(()) => {
                self.pane_mut().session.terminate_foreground();
                tx.focus(format!("agent-chat-field-{}", self.pane().motion_id), false);
                tx.animated();
            }
            Err(err) => self.notify_error(err, tx),
        }
    }

    /// Starts the native chat for `kind` in the active pane, without touching any
    /// foreground program: `kern acp <agent>` opens the chat before a TUI ever runs.
    pub(crate) fn start_agent_chat(
        &mut self,
        kind: crate::ui::terminal::app_icon::AppKind,
    ) -> Result<(), String> {
        let Some((command, args)) = crate::chat::acp_command(kind) else {
            return Err(format!("{} has no ACP chat", kind.display_name()));
        };
        let cwd = self.pane().session.cwd().map(str::to_string).or_else(|| {
            std::env::current_dir()
                .ok()
                .map(|dir| dir.to_string_lossy().into_owned())
        });
        let mut chat = crate::chat::AgentChat::start(
            command,
            args,
            cwd.as_deref(),
            kind.display_name(),
            self.waker.clone(),
        )
        .map_err(|err| format!("agent chat: {err}"))?;
        chat.kind = Some(kind);
        chat.attach_history(kind, cwd.as_deref().unwrap_or("."));
        for pane in &mut self.panes {
            if let Some(other) = &mut pane.chat {
                other.input.focused = false;
            }
        }
        chat.input.focused = true;
        self.pane_mut().chat = Some(chat);
        Ok(())
    }

    /// Focuses the next pane (after the active one, wrapping) that needs attention.
    pub(crate) fn focus_next_attention(&mut self) -> Option<usize> {
        let count = self.panes.len();
        for offset in 1..=count {
            let index = (self.active + offset) % count;
            let needs = self.panes[index]
                .session
                .program_status()
                .is_some_and(|status| {
                    matches!(
                        status.state,
                        ProgramState::Blocked | ProgramState::Error | ProgramState::Done
                    )
                });
            if needs {
                self.select(index);
                return Some(index);
            }
        }
        None
    }

    /// The output of the selected history entry's block, when it is still in scrollback.
    pub(crate) fn history_preview(&self) -> Option<String> {
        let search = self.history_search.as_ref()?;
        if !search.preview {
            return None;
        }
        let entry = self.history_entries().into_iter().nth(search.selected)?;
        let (pane, block) = entry.block?;
        self.panes.get(pane)?.session.block_text(block)
    }

    /// Shows a short-lived notice for an important action outcome or failure.
    pub(crate) fn notify_action(&mut self, msg: impl Into<String>, tx: &mut Tx) {
        self.push_notice(msg, tx, false);
    }

    /// Shows an error notice; errors are announced assertively.
    pub(crate) fn notify_error(&mut self, msg: impl Into<String>, tx: &mut Tx) {
        self.push_notice(msg, tx, true);
    }

    fn push_notice(&mut self, msg: impl Into<String>, tx: &mut Tx, error: bool) {
        if !self.config.action_notices {
            return;
        }
        self.notice_seq = self.notice_seq.wrapping_add(1);
        self.notice = Some((
            self.notice_seq,
            msg.into(),
            std::time::Instant::now(),
            error,
        ));
        tx.wake_after(std::time::Duration::from_millis(if error {
            3000
        } else {
            1800
        }));
    }

    /// Opens Settings, or brings its existing native window forward.
    pub(crate) fn open_settings(&mut self, tx: &mut Tx) {
        self.search = None;
        self.matches.clear();
        if let Some(handle) = &self.settings_window {
            if !handle.is_closed() {
                handle.focus();
                return;
            }
            self.settings_window = None;
        }
        let handle = tx.open_shared_window(settings::window_spec(self.config.solid_window));
        self.settings_window = Some(handle);
        // The themes folder is watched only while Settings is open, off the UI thread.
        if self.theme_files_watch.is_none()
            && let (Some(waker), Some(dir)) =
                (self.waker.clone(), crate::config::theme_files::directory())
        {
            self.theme_files_watch = Some(crate::config::theme_files::watch(dir, waker));
        }
    }

    pub(crate) fn effective_dark(&self, system_dark: bool) -> bool {
        self.config
            .theme
            .resolved_dark(Some(system_dark))
            .unwrap_or(system_dark)
    }

    /// Resolves the configured appearance and writes it into every terminal. For System the
    /// OS appearance is needed; without a frame there is nothing to apply yet.
    pub(crate) fn sync_configured_theme(&mut self) -> bool {
        self.applied_dark = None;
        let Some(dark) = self.config.theme.resolved_dark(self.system_dark.get()) else {
            self.observed_dark.set(None);
            return false;
        };
        self.observed_dark.set(Some(dark));
        self.sync_theme(dark)
    }

    /// A theme setting change: the native appearance follows the configured scheme (including
    /// back to System), then the terminals resnapshot even within the same light/dark bucket.
    fn apply_theme_change(&mut self) -> bool {
        if let Some(handle) = &self.app_handle {
            handle.set_color_scheme(self.config.theme.native_scheme());
        }
        self.sync_configured_theme()
    }

    /// The terminal theme overlay in effect for one brightness: an active plugin theme
    /// matching it keeps priority, then the picked custom theme file, then the built-in.
    pub(crate) fn terminal_theme(&self, dark: bool) -> Option<crate::config::theme::CustomTheme> {
        self.terminal_theme_for(&self.config, dark)
    }

    /// The effective overlay for a configuration snapshot, so preference changes can be
    /// compared by what the user would actually see rather than by raw keys.
    pub(crate) fn terminal_theme_for(
        &self,
        config: &Config,
        dark: bool,
    ) -> Option<crate::config::theme::CustomTheme> {
        self.plugins
            .active_custom_theme()
            .filter(|theme| theme.dark == dark)
            .or_else(|| self.theme_files.selected(config, dark).cloned())
            .or_else(|| crate::config::theme::builtin_theme(config.theme_for(dark)))
    }

    /// Swaps in a freshly scanned themes-folder catalog, resyncing terminals only when the
    /// palette actually in effect changed: edits to the other brightness stay silent.
    pub(crate) fn replace_theme_files(&mut self, files: crate::config::theme_files::Catalog) {
        let dark = self.config.theme.resolved_dark(self.system_dark.get());
        let before = dark.and_then(|d| self.terminal_theme(d));
        self.theme_files = files;
        if before != dark.and_then(|d| self.terminal_theme(d)) {
            self.sync_configured_theme();
        }
    }

    /// Writes the active appearance into every terminal and rereads their screens in it.
    pub(crate) fn sync_theme(&mut self, dark: bool) -> bool {
        if self.applied_dark == Some(dark) {
            return false;
        }
        self.pending_theme_event = true;
        self.applied_dark = Some(dark);
        let (fg, bg, cursor, ansi) = self.theme_bytes(dark);
        for pane in &mut self.panes {
            pane.session.apply_theme(dark, fg, bg, cursor, ansi);
            pane.refresh_screen();
        }
        self.refresh();
        true
    }

    /// Mutates settings, applies them to every live terminal, and persists them.
    pub(crate) fn update_config(&mut self, f: impl FnOnce(&mut Config)) {
        let mut config = self.config.clone();
        f(&mut config);
        config.zoom = self.zoom;
        config.sanitize();
        self.apply_preferences(config);
    }

    /// Restores every setting, including the initial zoom, and persists the defaults.
    pub(crate) fn reset_config(&mut self) {
        self.apply_preferences(Config::default());
    }

    /// Applies a new configuration snapshot so `apply_config` can still compare it against
    /// the preferences currently in effect, then repaints, resnapshots and persists.
    fn apply_preferences(&mut self, config: Config) {
        let before = &self.config;
        // Only the palette actually in effect justifies a terminal resync, a theme-change
        // plugin event or a native scheme update; edits to the inactive row stay silent.
        let theme_changed = config.theme != before.theme
            || config
                .theme
                .resolved_dark(self.system_dark.get())
                .is_some_and(|dark| {
                    self.terminal_theme_for(&config, dark) != self.terminal_theme_for(before, dark)
                });
        let snapshots_needed = terminal_snapshot_config_changed(before, &config);
        if config.smooth_scrolling != before.smooth_scrolling {
            self.scroll_accum = 0.0;
        }
        apply_config(self, config);
        let theme_resnapshotted = theme_changed && self.apply_theme_change();
        if snapshots_needed && !theme_resnapshotted {
            self.resnapshot_panes();
        }
        save_config_async(&self.config);
    }

    /// Updates the sidebar width during a drag without writing the config file.
    pub(crate) fn set_sidebar_width(&mut self, width: f32) -> bool {
        if !width.is_finite() {
            return false;
        }
        let next = width.clamp(SIDEBAR_MIN_W, SIDEBAR_MAX_W).round();
        if (next - self.config.sidebar_width).abs() < 0.5 {
            return false;
        }
        self.config.sidebar_width = next;
        true
    }

    /// Persists the current config after a transient interaction such as a drag.
    pub(crate) fn persist_config(&self) {
        save_config_async(&self.config);
    }

    /// Restores the default sidebar width and persists it.
    pub(crate) fn reset_sidebar_width(&mut self) {
        self.config.sidebar_width = SIDEBAR_DEFAULT_W;
        save_config_async(&self.config);
    }

    pub(crate) fn pane(&self) -> &Pane {
        &self.panes[self.active]
    }

    pub(crate) fn pane_mut(&mut self) -> &mut Pane {
        &mut self.panes[self.active]
    }

    pub(crate) fn cols(&self) -> u16 {
        self.pane().session.cols
    }

    pub(crate) fn rows(&self) -> u16 {
        self.pane().session.rows
    }

    pub(crate) fn resnapshot_panes(&mut self) {
        for index in 0..self.panes.len() {
            self.panes[index].refresh_screen();
        }
        self.find_matches();
    }

    pub(crate) fn refresh(&mut self) {
        self.pane_mut().refresh_screen();
        self.find_matches();
    }

    /// The inline history completion for the active pane's current input line, if any.
    pub(crate) fn active_suggestion(&self) -> Option<String> {
        let pane = self.panes.get(self.active)?;
        let session = &pane.session;
        if session.alt_screen() {
            return None;
        }
        let typed = session.typed_line();
        let suffix = self.history.suggest(typed)?;
        // Only draw the ghost text once the shell has echoed the typed line, so it never
        // sits at the previous cursor cell for a frame and jumps when the echo arrives.
        let (x, y) = pane.screen.cursor?;
        let line = pane.screen.lines.get(y as usize)?;
        let (col, _) = crate::ui::terminal::visual_cell(line, x)?;
        let before = line.cells_text(0, col as u16);
        // The shell may draw its own autosuggestion after the cursor (zsh/fish);
        // ours would land on top of it, so only ghost when the line ends at the cursor.
        let after = line.cells_text(col as u16, u16::MAX);
        (before.ends_with(typed) && after.is_empty()).then(|| suffix.to_string())
    }

    /// Answers IPC and reports whether the command should animate pane layout.
    pub(crate) fn answer_ipc_with_motion(&mut self, line: &str) -> (String, bool) {
        let mut animate = false;
        let response = match serde_json::from_str::<serde_json::Value>(line) {
            Ok(request) => {
                let cmd = request
                    .get("cmd")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default();
                let args = request
                    .get("args")
                    .cloned()
                    .unwrap_or(serde_json::Value::Null);
                match self.run_ipc_command(cmd, &args) {
                    Ok(data) => {
                        animate = matches!(
                            cmd,
                            "split" | "close" | "zoom" | "resize" | "balance" | "acp"
                        );
                        serde_json::json!({ "ok": true, "data": data })
                    }
                    Err(err) => serde_json::json!({ "ok": false, "error": err }),
                }
            }
            Err(err) => serde_json::json!({ "ok": false, "error": format!("bad request: {err}") }),
        };
        (response.to_string(), animate)
    }

    #[cfg(test)]
    pub(crate) fn answer_ipc(&mut self, line: &str) -> String {
        self.answer_ipc_with_motion(line).0
    }

    /// A pane argument from the CLI: an explicit index, else the focused pane.
    pub(crate) fn ipc_pane(&self, args: &serde_json::Value) -> Result<usize, String> {
        // A stable session id resolves through every reorder, split, and restore — unlike
        // the positional pane indexes, which is why a shell inside Kern prefers it.
        if let Some(value) = args.get("session_id") {
            // An explicit but malformed id must never fall through to the focused pane.
            let Some(id) = value.as_str().filter(|id| crate::persistence::valid_id(id)) else {
                return Err(String::from("invalid session id"));
            };
            return self
                .panes
                .iter()
                .position(|pane| pane.session.persistent_id() == Some(id))
                .ok_or_else(|| format!("no pane for session {id}"));
        }
        match args.get("pane").and_then(serde_json::Value::as_u64) {
            Some(pane) if (pane as usize) < self.panes.len() => Ok(pane as usize),
            Some(pane) => Err(format!("no pane {pane}")),
            None => Ok(self.active),
        }
    }

    /// A pane's visible screen as plain text, for `capture`.
    fn pane_text(&self, index: usize) -> String {
        self.panes[index]
            .screen
            .lines
            .iter()
            .map(|line| line.text.trim_end())
            .collect::<Vec<_>>()
            .join("\n")
            .trim_end()
            .to_string()
    }

    fn run_ipc_command(
        &mut self,
        cmd: &str,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        use serde_json::json;
        match cmd {
            "list" => {
                let panes: Vec<serde_json::Value> = self
                    .panes
                    .iter()
                    .enumerate()
                    .map(|(id, pane)| {
                        json!({
                            "id": id,
                            "tab": pane.group,
                            "title": pane.title,
                            "active": id == self.active,
                            "weight": pane.weight,
                            "zoomed": self.zoomed == Some(id),
                            "cwd": pane.session.cwd(),
                            "session_id": pane.session.persistent_id(),
                            "connected": pane.session.persistent_connected(),
                            "connecting": pane.session.persistent_connecting(),
                        })
                    })
                    .collect();
                let tabs: Vec<serde_json::Value> = self
                    .groups()
                    .iter()
                    .map(|group| {
                        json!({
                            "id": group,
                            "title": self.tab_raw_title(*group),
                            "active": *group == self.active_group(),
                        })
                    })
                    .collect();
                Ok(json!({
                    "panes": panes,
                    "tabs": tabs,
                    "active": self.active,
                    "zoomed": self.zoomed,
                    "session": self.session_name,
                }))
            }
            "split" => {
                self.split();
                Ok(
                    json!({ "active": self.active, "message": format!("split into pane {}", self.active) }),
                )
            }
            "new_tab" => {
                self.new_tab();
                Ok(
                    json!({ "active": self.active, "message": format!("opened tab {}", self.active_group()) }),
                )
            }
            "acp" => {
                let pane = self.ipc_pane(args)?;
                let agent = args
                    .get("agent")
                    .and_then(serde_json::Value::as_str)
                    .ok_or("acp needs an agent: omp, pi, codex or claude")?;
                let kind = crate::chat::acp_kind(agent).ok_or_else(|| {
                    format!("unknown agent {agent}; supported: omp, pi, codex, claude")
                })?;
                // A TUI already running in the target pane is replaced; a plain shell
                // (`kern acp codex` typed at the prompt) has nothing to terminate.
                let replace_tui =
                    crate::ui::terminal::app_icon::pane_app_kind(&self.panes[pane]).is_agent();
                self.select(pane);
                self.start_agent_chat(kind)?;
                if replace_tui {
                    self.panes[pane].session.terminate_foreground();
                }
                Ok(
                    json!({ "pane": pane, "agent": agent, "message": format!("opened {agent} chat in pane {pane}") }),
                )
            }
            "close" => {
                let pane = self.ipc_pane(args)?;
                if self.panes.len() == 1 {
                    return Err(String::from("the last pane cannot close"));
                }
                let force = args
                    .get("force")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false);
                if !force && self.panes[pane].session.foreground_job() {
                    return Err(String::from("pane has a running command; pass --force"));
                }
                self.focus(pane);
                self.close_pane();
                Ok(json!({ "closed": pane, "message": format!("closed pane {pane}") }))
            }
            "focus" => {
                let pane = self.ipc_pane(args)?;
                self.select(pane);
                Ok(json!({ "active": self.active, "message": format!("focused pane {pane}") }))
            }
            "send" => {
                let pane = self.ipc_pane(args)?;
                let text = args
                    .get("text")
                    .and_then(serde_json::Value::as_str)
                    .ok_or("send needs text")?;
                let session = &mut self.panes[pane].session;
                if session.persistent_disconnected() {
                    return Err(String::from(
                        "session is disconnected; reattach it instead of typing blindly",
                    ));
                }
                session.acknowledge_program_status();
                session.write(text.as_bytes());
                Ok(json!({ "pane": pane, "bytes": text.len() }))
            }
            "capture" => {
                let pane = self.ipc_pane(args)?;
                Ok(json!({ "pane": pane, "text": self.pane_text(pane) }))
            }
            "zoom" => {
                let pane = self.ipc_pane(args)?;
                if self.active != pane {
                    self.select(pane);
                }
                self.toggle_zoom();
                let zoomed = self.zoomed == Some(pane);
                Ok(json!({
                    "pane": pane,
                    "zoomed": zoomed,
                    "message": if zoomed { format!("zoomed pane {pane}") } else { String::from("restored the split") },
                }))
            }
            "resize" => {
                let pane = self.ipc_pane(args)?;
                let delta = args
                    .get("delta")
                    .and_then(serde_json::Value::as_f64)
                    .ok_or("resize needs a delta")? as f32;
                self.resize_pane(pane, delta);
                Ok(json!({ "pane": pane, "weight": self.panes[pane].weight }))
            }
            "balance" => {
                self.balance_panes();
                Ok(json!({ "message": "panes balanced" }))
            }
            "resume" => {
                let pane = self.ipc_pane(args)?;
                let resumed = self.resume_pane(pane)?;
                Ok(json!({ "pane": resumed, "message": format!("resumed in pane {resumed}") }))
            }
            "blocks" => {
                let pane = self.ipc_pane(args)?;
                let blocks: Vec<serde_json::Value> = self.panes[pane]
                    .session
                    .blocks()
                    .into_iter()
                    .map(|block| {
                        json!({
                            "id": block.id,
                            "cwd": block.cwd,
                            "prompt": block.prompt,
                            "start": block.start,
                            "end": block.end,
                            "command": block.command,
                            "elapsed_ms": block.elapsed.map(|elapsed| elapsed.as_millis() as u64),
                            "exit": block.exit_code,
                            "running": block.started && block.end.is_none(),
                        })
                    })
                    .collect();
                Ok(json!({ "pane": pane, "blocks": blocks }))
            }
            "block" => {
                let pane = self.ipc_pane(args)?;
                let id = args
                    .get("id")
                    .and_then(serde_json::Value::as_u64)
                    .ok_or("block needs an id")? as usize;
                let text = self.panes[pane]
                    .session
                    .block_text(id)
                    .ok_or_else(|| format!("no block {id}"))?;
                Ok(json!({ "pane": pane, "id": id, "text": text }))
            }
            "workspace_save" => {
                let name = args
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .ok_or("workspace save needs a name")?;
                self.save_named_workspace(name)?;
                Ok(json!({
                    "name": name,
                    "message": format!("saved workspace {name}"),
                }))
            }
            "workspace_open" => {
                let name = args
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .ok_or("workspace open needs a name")?;
                self.open_named_workspace(name)?;
                Ok(json!({
                    "name": name,
                    "message": format!("opened workspace {name}"),
                }))
            }
            "workspace_list" => {
                let workspaces = crate::app::workspace::Workspace::list_named();
                Ok(json!({ "workspaces": workspaces }))
            }
            "detach" => {
                let pane = self.ipc_pane(args)?;
                let id = self.detach_pane(pane)?;
                Ok(json!({
                    "session_id": id,
                    "message": format!("detached session {id}; reattach with `kern attach {id}`"),
                }))
            }
            "attach" => {
                let id = args
                    .get("session_id")
                    .and_then(serde_json::Value::as_str)
                    .ok_or("attach needs a session id")?;
                let pane = self.attach_session(id)?;
                Ok(json!({
                    "pane": pane,
                    "session_id": id,
                    "message": format!("connecting to session {id}"),
                }))
            }
            "session_list" => Ok(json!({
                "sessions": self.session_names(),
                "active": self.session_name,
            })),
            "session_new" | "session_open" => {
                let name = args
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .ok_or("session needs a name")?;
                if cmd == "session_new" {
                    self.new_session(name)?;
                } else {
                    self.switch_session(name)?;
                }
                Ok(json!({
                    "name": self.session_name,
                    "message": format!("in session {}", self.session_name),
                }))
            }
            "session_close" => {
                let name = args
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .ok_or("session close needs a name")?;
                if !self.session_names().iter().any(|n| n == name) {
                    return Err(format!("no session {name}"));
                }
                let force = args
                    .get("force")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false);
                if !force {
                    if name == self.session_name {
                        for index in 0..self.panes.len() {
                            if self.panes[index].session.foreground_job() {
                                return Err(format!(
                                    "session {name} has a running command; pass --force"
                                ));
                            }
                        }
                    }
                    // A detached host behind the saved tabs would lose its owner: closing
                    // needs the same explicit confirmation as a busy foreground job.
                    let detached = if name == self.session_name {
                        self.panes
                            .iter()
                            .any(|pane| pane.session.persistent_id().is_some())
                    } else {
                        self.saved_sessions.get(name).is_some_and(|tabs| {
                            tabs.iter()
                                .flat_map(|tab| tab.panes.iter())
                                .any(|pane| pane.session_id.is_some())
                        })
                    };
                    if detached {
                        return Err(format!(
                            "session {name} has persistent terminal sessions; pass --force"
                        ));
                    }
                }
                self.close_session(name)?;
                Ok(json!({
                    "name": name,
                    "message": format!("closed session {name}"),
                }))
            }
            other => Err(format!("unknown command: {other}")),
        }
    }

    /// Drops scan state that no longer matches the query or the pane it scanned,
    /// preserving the query itself.
    pub(crate) fn invalidate_search(&mut self) {
        if let Some(search) = &mut self.search {
            search.scanned = String::new();
            search.needle = String::new();
            search.hits.clear();
            search.hit = 0;
            search.current = 0;
            search.remaining = 0;
            search.source = None;
        }
    }

    fn search_is_stale(&self) -> bool {
        let Some(search) = &self.search else {
            return false;
        };
        if search.scanned != search.query {
            return true;
        }
        search.source.is_some_and(|(motion, revision)| {
            let pane = self.pane();
            pane.motion_id != motion || pane.session.history_revision != revision
        })
    }

    fn invalidate_stale_search(&mut self) {
        if self.search_is_stale() {
            self.invalidate_search();
        }
    }

    /// Moves to the next (or previous) match. The first Enter for a query starts a bounded
    /// newest-first scrollback scan; later Enters walk the hits gathered so far.
    pub(crate) fn next_match(&mut self, forward: bool) {
        self.invalidate_stale_search();
        let Some(search) = &self.search else {
            return;
        };
        if search.query.is_empty() {
            return;
        }
        if search.scanned != search.query {
            let Some(search) = &mut self.search else {
                return;
            };
            let pane = &self.panes[self.active];
            search.scanned.clone_from(&search.query);
            search.needle = search.query.to_lowercase();
            search.source = Some((pane.motion_id, pane.session.history_revision));
            search.remaining = pane.session.history_rows() + usize::from(pane.session.rows);
            search.hits.clear();
            search.hit = 0;
            self.advance_search();
            return;
        }
        if search.hits.is_empty() {
            return;
        }
        let n = search.hits.len();
        // Hits are newest first: forward walks toward newer rows, backward toward older.
        let hit = if forward {
            (search.hit + n - 1) % n
        } else {
            (search.hit + 1) % n
        };
        let row = search.hits[hit];
        if let Some(search) = &mut self.search {
            search.hit = hit;
        }
        self.park_on(row);
    }

    /// Reads one bounded chunk of unscanned history, newest rows first. Returns whether the
    /// label, hits or position changed, or the scan finished or was cancelled.
    pub(crate) fn advance_search(&mut self) -> bool {
        let Some(search) = &mut self.search else {
            return false;
        };
        let pane = &self.panes[self.active];
        let source = Some((pane.motion_id, pane.session.history_revision));
        if search.source != source || search.scanned != search.query {
            if search.source.is_some() {
                self.invalidate_search();
                return true;
            }
            return false;
        }
        if search.remaining == 0 || search.needle.is_empty() {
            return false;
        }
        let cols = usize::from(pane.session.cols).max(1);
        let rows = (32768usize / cols).clamp(1, 256);
        let end = search.remaining;
        let start = end.saturating_sub(rows);
        let Some(text) = pane.session.text_between(start, end) else {
            self.invalidate_search();
            return true;
        };
        let before = search.hits.len();
        let needle = &search.needle;
        search.hits.extend(
            text.lines()
                .enumerate()
                .filter(|(_, line)| line.to_lowercase().contains(needle))
                .map(|(index, _)| start + index),
        );
        search.hits[before..].reverse();
        search.remaining = start;
        let added = search.hits.len() != before;
        if before == 0
            && let Some(&row) = search.hits.first()
        {
            self.park_on(row);
        }
        added || start == 0
    }

    /// Scrolls the viewport so history row `row` sits a third of the way down, then re-reads it.
    fn park_on(&mut self, row: usize) {
        let rows = self.rows() as usize;
        let history = self.pane().session.history_rows();
        let top = row.saturating_sub(rows / 3).min(history);
        self.pane_mut().session.scroll_to(top);
        self.pane_mut().refresh_screen();
        self.find_matches();
        let line = row.saturating_sub(top);
        let current = self
            .matches
            .iter()
            .position(|&(y, _, _)| y as usize >= line)
            .unwrap_or(0);
        if let Some(search) = &mut self.search {
            search.current = current;
        }
    }

    /// The match the search bar shows: position and count, oldest first for display even
    /// though hits are stored newest first.
    pub(crate) fn search_position(&self) -> (usize, usize) {
        match &self.search {
            Some(search) if search.scanned == search.query && !search.hits.is_empty() => {
                (search.hits.len() - 1 - search.hit, search.hits.len())
            }
            Some(search) => (search.current, self.matches.len()),
            None => (0, 0),
        }
    }

    /// Collects every place the query appears in the viewport, for highlighting.
    pub(crate) fn find_matches(&mut self) {
        self.invalidate_stale_search();
        self.matches.clear();
        let Some(query) = self.search.as_ref().map(|search| search.query.clone()) else {
            return;
        };
        let needle = query.to_lowercase();
        if needle.is_empty() {
            return;
        }
        let mut found = Vec::new();
        for (y, line) in self.pane().screen.lines.iter().enumerate() {
            // Lowercasing can shift byte offsets for a few scripts; ASCII and most text map 1:1.
            let hay = line.text.to_lowercase();
            let mut from = 0;
            while let Some(at) = hay[from..].find(&needle) {
                let start = from + at;
                let end = start + needle.len();
                let (a, b) = line.cols_for(start, end);
                let a = line.col_starts.get(a as usize).copied().unwrap_or(a);
                let b = line.col_starts.get(b as usize).copied().unwrap_or(b);
                found.push((y as u16, a, b));
                from = end;
            }
        }
        self.matches = found;
    }

    pub(crate) fn tab_layout(&self) -> TabLayout {
        self.scene_tab_layout.unwrap_or(self.config.tab_layout)
    }

    pub(crate) fn set_tab_layout(&mut self, layout: TabLayout, tx: &mut Tx) {
        self.scene_tab_layout = None;
        if layout == TabLayout::Horizontal {
            self.renaming_group = None;
            self.rename_edit.focused = false;
        }
        self.update_config(|config| {
            config.tab_layout = layout;
            if layout == TabLayout::Sidebar {
                config.sidebar = true;
            }
        });
        tx.animated();
        self.persist_config();
    }

    pub(crate) fn toggle_tab_layout(&mut self, tx: &mut Tx) {
        let next = match self.config.tab_layout {
            TabLayout::Sidebar => TabLayout::Horizontal,
            TabLayout::Horizontal => TabLayout::Sidebar,
        };
        self.set_tab_layout(next, tx);
    }

    pub(crate) fn toggle_sidebar(&mut self, tx: &mut Tx) {
        if self.tab_layout() == TabLayout::Horizontal {
            self.set_tab_layout(TabLayout::Sidebar, tx);
            return;
        }
        self.update_config(|config| config.sidebar = !config.sidebar);
    }

    pub(crate) fn tab_meta_mut(&mut self, group: usize) -> &mut TabMeta {
        self.tabs.entry(group).or_insert_with(TabMeta::new)
    }

    pub(crate) fn set_group_pinned(&mut self, group: usize, pinned: bool) -> bool {
        let meta = self.tab_meta_mut(group);
        if meta.pinned == pinned {
            return false;
        }
        meta.pinned = pinned;
        meta.pin_changed = true;
        true
    }

    pub(crate) fn begin_rename_group(&mut self, group: usize) {
        self.sessions = None;
        self.palette = None;
        self.history_search = None;
        self.agent_center = None;
        self.model_picker = None;
        if self.tab_layout() == TabLayout::Sidebar {
            self.collapsed_sessions.remove(&self.session_name);
        }
        self.renaming_group = Some(group);
        self.rename_edit.replace_text(self.tab_display_title(group));
        self.rename_edit.focused = true;
    }

    pub(crate) fn commit_rename(&mut self) {
        let Some(group) = self.renaming_group.take() else {
            return;
        };
        let trimmed = self.rename_edit.text.trim().to_string();
        self.tab_meta_mut(group).custom_name = (!trimmed.is_empty()).then_some(trimmed);
        self.rename_edit.focused = false;
    }

    pub(crate) fn cancel_rename(&mut self) {
        self.renaming_group = None;
        self.rename_edit.focused = false;
    }

    /// The pane whose title speaks for the tab: the focused split in the visible tab,
    /// the first slot everywhere else.
    pub(crate) fn tab_title_pane(&self, group: usize) -> Option<&Pane> {
        if self.active_group() == group {
            Some(self.pane())
        } else {
            self.first_in_group(group).map(|i| &self.panes[i])
        }
    }

    /// Whether no pane in `group` has a foreground process running.
    pub(crate) fn group_idle(&self, group: usize) -> bool {
        let mut any = false;
        for pane in self.panes.iter().filter(|pane| pane.group == group) {
            any = true;
            if pane.session.foreground_command().is_some() {
                return false;
            }
        }
        any
    }

    /// The compact current directory to show before an unrenamed, idle tab's title.
    pub(crate) fn tab_cwd_prefix(&self, group: usize) -> Option<String> {
        if self
            .tabs
            .get(&group)
            .is_some_and(|meta| meta.custom_name.is_some())
            || self.chat_in_group(group).is_some()
        {
            return None;
        }
        if !self.group_idle(group) {
            return None;
        }
        let cwd = self.tab_title_pane(group)?.session.cwd()?;
        Some(crate::ui::chrome::pane_card::compact_home(cwd))
    }

    pub(crate) fn tab_raw_title(&self, group: usize) -> &str {
        self.tab_title_pane(group).map_or("", Pane::live_title)
    }

    pub(crate) fn tab_display_title(&self, group: usize) -> String {
        if let Some(custom) = self
            .tabs
            .get(&group)
            .and_then(|meta| meta.custom_name.as_deref())
        {
            return custom.to_string();
        }
        let chat = if self.active_group() == group {
            self.tab_title_pane(group)
                .and_then(|pane| pane.chat.as_ref())
        } else {
            self.chat_in_group(group)
        };
        if let Some(chat) = chat {
            return chat.agent.clone();
        }
        let Some(pane) = self.tab_title_pane(group) else {
            return String::from("shell");
        };
        // A saved title bridges a pending snapshot, never a completed one.
        if pane.session.awaiting_snapshot()
            && matches!(pane.title.trim(), "" | "shell" | "kern")
            && let Some(tab) = self
                .saved_sessions
                .get(&self.session_name)
                .and_then(|tabs| tabs.iter().find(|tab| tab.id == group))
            && tab.display_label() != "shell"
        {
            return tab.display_label().to_owned();
        }
        compact_tab_title(pane.live_title()).to_owned()
    }

    /// The last icon live hosts observably reported for this tab, bridged over the
    /// reattach gap — display only, and only when every pane of the group is still
    /// awaiting its snapshot under the exact same set of host ids the cache recorded.
    pub(crate) fn reconnecting_tab_icon(
        &self,
        group: usize,
    ) -> Option<crate::ui::terminal::app_icon::AppKind> {
        // Only bridge the gap before a snapshot for the exact same set of hosts.
        let mut panes = self.panes.iter().filter(|pane| pane.group == group);
        let first = panes.next()?;
        if !first.session.awaiting_snapshot() {
            return None;
        }
        let tab = self
            .saved_sessions
            .get(&self.session_name)?
            .iter()
            .find(|tab| tab.id == group)?;
        let icon = tab.icon?;
        let mut count = 0;
        for pane in std::iter::once(first).chain(panes) {
            let id = pane.session.persistent_id()?;
            if !pane.session.awaiting_snapshot()
                || !tab
                    .panes
                    .iter()
                    .any(|p| p.session_id.as_deref() == Some(id))
            {
                return None;
            }
            count += 1;
        }
        (count == tab.panes.len()).then_some(icon)
    }

    pub(crate) fn tab_subtitle(&self, group: usize) -> Option<String> {
        let title = self.tab_raw_title(group).trim();
        let is_path = |value: &str| {
            value == "~" || value == "/" || value.starts_with("~/") || value.starts_with('/')
        };
        if let Some((prefix, suffix)) = title.split_once(':')
            && prefix.contains('@')
            && !prefix.chars().any(char::is_whitespace)
            && (suffix.starts_with('~') || suffix.starts_with('/'))
        {
            return Some(suffix.to_string());
        }
        is_path(title).then(|| title.to_string())
    }

    /// Opens a pane whose shell starts in `cwd`, when one is given.
    pub(crate) fn open_pane_with_cwd(&mut self, group: usize, cwd: Option<&str>) {
        self.open_pane_axis(group, cwd, Axis::Columns);
    }

    /// Opens a same-tab pane whose split lies along `axis`.
    pub(crate) fn open_pane_axis(&mut self, group: usize, cwd: Option<&str>, axis: Axis) {
        self.open_pane_spawn(group, cwd, None, true, axis);
    }

    /// Opens a pane that runs `argv` as its first process in `cwd`.
    pub(crate) fn open_program_pane(&mut self, group: usize, argv: &[String], cwd: Option<&str>) {
        self.open_pane_spawn(group, cwd, Some(argv), true, Axis::Columns);
    }

    fn open_pane_spawn(
        &mut self,
        group: usize,
        cwd: Option<&str>,
        argv: Option<&[String]>,
        fit: bool,
        axis: Axis,
    ) {
        let mut session =
            Session::new(self.cols().max(20), self.rows().max(5)).expect("a terminal");
        if let Some(dark) = self.applied_dark.or(self.observed_dark.get()) {
            let (fg, bg, cursor, ansi) = self.theme_bytes(dark);
            session.apply_theme(dark, fg, bg, cursor, ansi);
        }
        session.apply_cursor_prefs(self.config.cursor_style, self.config.cursor_blink);
        session.apply_scrollback(
            self.config.scrollback_limit_bytes,
            self.config.scrollback_limit_lines,
        );
        session.seed_cwd(cwd);
        let same_group = group == self.active_group();
        if !fit || !same_group {
            self.pane_motion_instant.set(true);
        }
        let split_insert = if fit && same_group {
            self.group_ordinal(self.active).map(|ordinal| {
                let before_weights: Vec<f32> = self
                    .group_local_indexes(group)
                    .iter()
                    .map(|index| self.panes[*index].weight)
                    .collect();
                (ordinal, before_weights)
            })
        } else {
            None
        };
        // Visual order bookkeeping: the new pane takes the slot after the active pane in its
        // tab (or the first slot of a new tab) and shifts later slots up.
        let slot = if same_group { self.pane().slot + 1 } else { 0 };
        for pane in &mut self.panes {
            if pane.group == group && pane.slot >= slot {
                pane.slot += 1;
            }
        }
        if !self.tab_order.contains(&group) {
            self.tab_order.push(group);
        }
        let at = if same_group {
            self.active + 1
        } else {
            self.panes.len()
        };
        if let Some(waker) = &self.waker {
            if self.use_persistence() {
                session.enable_persistence(None);
            }
            let result = match argv {
                Some(argv) => {
                    session.start_program(waker.clone(), argv, cwd.map(std::path::Path::new))
                }
                None => {
                    session.agents_as_chat = self.config.agents_as_chat;
                    session.start_shell(
                        waker.clone(),
                        &self.config.shell(),
                        Some(at),
                        cwd.map(std::path::Path::new),
                        self.config.shell_integration,
                    )
                }
            };
            if let Err(err) = result {
                eprintln!("kern: could not start the program: {err}");
            }
        }
        let title = session.title.clone();
        let screen = session.snapshot();
        let pane = Pane {
            screen,
            title,
            session,
            selection: None,
            bell: false,
            group,
            grid: [0.0; 4],
            card_rect: [0.0; 4],
            weight: 1.0,
            plugin_cwd: None,
            token: std::rc::Rc::new(()),
            motion_id: self.next_pane_id,
            slot,
            hovered_prompt: None,
            block_selection: None,
            block_selection_rows: None,
            viewport_top_cache: 0,
            cpu_percent: None,
            rss_kb: None,
            agent_output: None,
            agent_unread: false,
            chat: None,
        };
        self.next_pane_id = self.next_pane_id.wrapping_add(1);
        self.tab_meta_mut(group);
        if fit && self.window_focused {
            self.panes[self.active].session.send_focus(false);
        }
        self.panes.insert(at, pane);
        if self.restoring {
            self.reindex_pending_shells();
        }
        self.active = at;
        if fit && self.window_focused {
            self.panes[at].session.send_focus(true);
        }
        self.zoomed = None;
        if fit {
            if same_group && let Some((ordinal, before_weights)) = split_insert {
                let count = before_weights.len();
                let layout = self
                    .layouts
                    .entry(group)
                    .or_insert_with(|| crate::app::pane_layout::Layout::legacy(&before_weights));
                if !layout.valid(count) {
                    *layout = crate::app::pane_layout::Layout::legacy(&before_weights);
                }
                if layout.split(ordinal, axis) {
                    self.balance_group(group);
                }
            }
            self.fit_all();
        }
    }

    fn reindex_pending_shells(&mut self) {
        for (index, pane) in self.panes.iter_mut().enumerate() {
            pane.session.set_pending_index(index);
        }
    }

    /// Whether new terminals in this instance run through session hosts. The control
    /// socket doubles as the single-instance marker: without it this is a second instance
    /// or a headless scene, and persistent sessions must not attach to (or overwrite) the
    /// first instance's state.
    pub(crate) fn use_persistence(&self) -> bool {
        self.config.persistent_sessions
            && self.config.restore_session
            && (self.ipc.is_some() || self.server_owned)
    }

    /// Starts (or restarts) one pane's shell, optionally in `cwd`.
    pub(crate) fn start_pane_shell(&mut self, index: usize, cwd: Option<&str>) {
        let shell = self.config.shell();
        if self.use_persistence() {
            self.panes[index].session.enable_persistence(None);
        }
        self.panes[index].session.agents_as_chat = self.config.agents_as_chat;
        if let Some(waker) = &self.waker
            && let Err(err) = self.panes[index].session.start_shell(
                waker.clone(),
                &shell,
                Some(index),
                cwd.map(std::path::Path::new),
                self.config.shell_integration,
            )
        {
            eprintln!("kern: could not start the shell: {err}");
        }
    }

    /// Saves the current tabs and panes under a named workspace.
    pub(crate) fn save_named_workspace(&mut self, name: &str) -> Result<(), String> {
        let mut workspace = crate::app::workspace::Workspace::from_state(self);
        workspace.name = Some(name.to_string());
        workspace.save_named(name)?;
        self.cache_session(name, workspace.tabs);
        Ok(())
    }

    /// Normalizes a session's saved tabs into the render cache: no empty or duplicated
    /// tabs, pinned first like the live view.
    pub(crate) fn cache_session(
        &mut self,
        name: &str,
        mut tabs: Vec<crate::app::workspace::SavedTab>,
    ) {
        let mut seen = std::collections::HashSet::new();
        tabs.retain(|tab| !tab.panes.is_empty() && seen.insert(tab.id));
        tabs.sort_by_key(|tab| !tab.pinned);
        self.saved_sessions.insert(name.to_owned(), tabs);
    }

    /// Reads every named workspace once, for the sidebar and session switching. Rendering
    /// never touches the disk; this runs on startup and writes refresh single entries.
    pub(crate) fn load_session_catalog(&mut self) {
        self.saved_sessions.clear();
        for name in crate::app::workspace::Workspace::list_named() {
            match crate::app::workspace::Workspace::load_named(&name) {
                Ok(workspace) => self.cache_session(&name, workspace.tabs),
                Err(err) => eprintln!("kern: {err}"),
            }
        }
    }

    /// Replaces the current tabs and panes with a named workspace. The current panes
    /// detach (their hosts keep running); the workspace's own panes spawn fresh shells or
    /// reattach by session id.
    pub(crate) fn open_named_workspace(&mut self, name: &str) -> Result<(), String> {
        self.switch_session(name)
    }

    /// Every session name: the current one plus every saved named workspace.
    pub(crate) fn session_names(&self) -> Vec<String> {
        let mut names: Vec<_> = self.saved_sessions.keys().cloned().collect();
        if !names.contains(&self.session_name) {
            names.push(self.session_name.clone());
        }
        let order = &self.session_order;
        names.sort_by(|a, b| {
            let pos = |n: &String| order.iter().position(|x| x == n).unwrap_or(usize::MAX);
            pos(a).cmp(&pos(b)).then_with(|| a.cmp(b))
        });
        names
    }

    /// Rows shown in the session switcher for the current query.
    pub(crate) fn session_choices(&self) -> Vec<SessionChoice> {
        let Some(picker) = &self.sessions else {
            return Vec::new();
        };
        if picker.rename {
            return Vec::new();
        }
        let query = self.session_edit.text.trim();
        let needle = query.to_lowercase();
        let mut out = Vec::new();
        let names = self.session_names();
        for name in &names {
            if needle.is_empty() || name.to_lowercase().contains(&needle) {
                out.push(SessionChoice::Session(name.clone()));
            }
        }
        if !query.is_empty()
            && !names.iter().any(|name| name == query)
            && crate::app::workspace::Workspace::validate_name(query).is_ok()
        {
            out.push(SessionChoice::Create(query.to_string()));
        }
        if needle.is_empty() || "new session".contains(&needle) {
            out.push(SessionChoice::New);
        }
        out
    }

    /// Switches to a named session, saving the current one and detaching its panes so
    /// their hosts keep running for when the user comes back.
    pub(crate) fn switch_session(&mut self, name: &str) -> Result<(), String> {
        self.switch_session_tab(name, None)
    }

    /// Switches to a named session, optionally focusing one of its tabs by saved id. The
    /// target workspace is read fresh from disk before anything changes, the current
    /// session order carries over, and focus lands on the tab itself without passing
    /// through whatever the file remembered as active.
    pub(crate) fn switch_session_tab(
        &mut self,
        name: &str,
        group: Option<usize>,
    ) -> Result<(), String> {
        crate::app::workspace::Workspace::validate_name(name)?;
        if name == self.session_name {
            self.collapsed_sessions.remove(name);
            if let Some(group) = group
                && self.tabs.contains_key(&group)
            {
                self.select_group(group);
            }
            return Ok(());
        }
        let mut target = crate::app::workspace::Workspace::load_named(name)?;
        if let Some(id) = group {
            // The flattened pane index of the target tab's first slot, skipping the same
            // empty and duplicated entries restore would — in the file's raw order.
            let mut seen = std::collections::HashSet::new();
            let mut offset = 0;
            let mut found = false;
            for tab in &target.tabs {
                if tab.panes.is_empty() || !seen.insert(tab.id) {
                    continue;
                }
                if tab.id == id {
                    if !(offset..offset + tab.panes.len()).contains(&target.active_pane) {
                        target.active_pane = offset;
                    }
                    found = true;
                    break;
                }
                offset += tab.panes.len();
            }
            if !found {
                return Err(String::from("Tab no longer exists"));
            }
        }
        let current = self.session_name.clone();
        self.save_named_workspace(&current)?;
        target.session_order.clone_from(&self.session_order);
        target.name = Some(name.to_string());
        self.collapsed_sessions.remove(name);
        self.sidebar_motion_instant.set(true);
        self.replace_workspace(target);
        self.save_workspace();
        Ok(())
    }

    /// Creates a fresh session with a generated name and switches to it.
    pub(crate) fn new_session_auto(&mut self) -> Result<String, String> {
        let existing = self.session_names();
        let mut n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0)
            ^ (std::process::id() as u64).rotate_left(17);
        let name = loop {
            let mut value = n;
            let mut suffix = String::new();
            for _ in 0..5 {
                let digit = (value % 36) as u8;
                suffix.push(if digit < 10 {
                    (b'0' + digit) as char
                } else {
                    (b'a' + digit - 10) as char
                });
                value /= 36;
            }
            let candidate = format!("session-{suffix}");
            if !existing.contains(&candidate) {
                break candidate;
            }
            n = n.wrapping_add(1);
        };
        self.new_session(&name)?;
        Ok(name)
    }

    /// Creates a fresh session under `name` and switches to it. An existing session is
    /// simply switched to.
    pub(crate) fn new_session(&mut self, name: &str) -> Result<(), String> {
        crate::app::workspace::Workspace::validate_name(name)?;
        if self.session_names().contains(&name.to_string()) {
            return self.switch_session(name);
        }
        if crate::app::workspace::Workspace::named_path(name)?.exists() {
            return Err(format!("session “{name}” already exists but is unreadable"));
        }
        let current = self.session_name.clone();
        self.save_named_workspace(&current)?;
        let workspace = crate::app::workspace::Workspace {
            name: Some(name.to_string()),
            tabs: Vec::new(),
            active_pane: 0,
            session_order: self.session_order.clone(),
        };
        workspace.save_named(name)?;
        self.replace_workspace(workspace);
        self.save_workspace();
        Ok(())
    }

    /// Renames the current session, moving its saved workspace file.
    pub(crate) fn rename_session(&mut self, new_name: &str) -> Result<(), String> {
        let old = self.session_name.clone();
        self.rename_named_session(&old, new_name)
    }

    /// Renames any session, moving its saved workspace file and preserving its panes.
    pub(crate) fn rename_named_session(&mut self, old: &str, new_name: &str) -> Result<(), String> {
        crate::app::workspace::Workspace::validate_name(new_name)?;
        if old == new_name {
            return Ok(());
        }
        if self.session_names().iter().any(|n| n == new_name) {
            return Err(format!("session “{new_name}” already exists"));
        }
        if crate::app::workspace::Workspace::named_path(new_name)?.exists() {
            return Err(format!(
                "session “{new_name}” already exists but is unreadable"
            ));
        }
        if old == self.session_name {
            self.save_named_workspace(new_name)?;
            if crate::app::workspace::Workspace::validate_name(old).is_ok() {
                crate::app::workspace::Workspace::delete_named(old)?;
            }
            self.session_name = new_name.to_string();
        } else {
            let mut workspace = crate::app::workspace::Workspace::load_named(old)?;
            workspace.name = Some(new_name.to_string());
            workspace.save_named(new_name)?;
            crate::app::workspace::Workspace::delete_named(old)?;
            self.cache_session(new_name, workspace.tabs);
        }
        self.saved_sessions.remove(old);
        if self.collapsed_sessions.remove(old) {
            self.collapsed_sessions.insert(new_name.to_string());
        }
        for entry in &mut self.session_order {
            if entry == old {
                *entry = new_name.to_string();
            }
        }
        self.save_workspace();
        Ok(())
    }

    /// Moves a session one slot up (`delta = -1`) or down (`delta = 1`).
    pub(crate) fn move_session(&mut self, name: &str, delta: isize) {
        let mut names = self.session_names();
        let Some(index) = names.iter().position(|n| n == name) else {
            return;
        };
        let target = index as isize + delta;
        if target < 0 || target >= names.len() as isize {
            return;
        }
        names.swap(index, target as usize);
        self.session_order = names;
        self.save_workspace();
    }

    /// Moves `from` into `target`'s final position in `names`. Shared between the sidebar's
    /// projected drag order and the drop commit; false when either name is missing or same.
    pub(crate) fn place_session(names: &mut Vec<String>, from: &str, target: &str) -> bool {
        let position = |name: &str| names.iter().position(|n| n == name);
        let (Some(src), Some(dst)) = (position(from), position(target)) else {
            return false;
        };
        if src == dst {
            return false;
        }
        let moved = names.remove(src);
        names.insert(dst, moved);
        true
    }

    /// Commits a sidebar session drag: the canonical order changes only on a valid drop.
    pub(crate) fn reorder_session(&mut self, from: &str, target: &str) -> bool {
        let mut names = self.session_names();
        if !Self::place_session(&mut names, from, target) {
            return false;
        }
        self.session_order = names;
        self.save_workspace();
        true
    }

    /// Opens a new tab in the given session, switching to it when needed.
    pub(crate) fn new_tab_in_session(&mut self, name: &str) -> Result<(), String> {
        if name != self.session_name {
            self.switch_session(name)?;
        }
        self.new_tab();
        self.save_named_workspace(name)
    }

    /// Closes a session and its workspace file. The last session is refused — one tab
    /// must survive globally — and nothing destructive happens before the destination
    /// workspace is loaded and the file delete has succeeded: a failed load or delete
    /// leaves the live panes and their hosts untouched.
    pub(crate) fn close_session(&mut self, name: &str) -> Result<(), String> {
        let names = self.session_names();
        if names.len() < 2 {
            return Err(String::from("cannot close the only session"));
        }
        if name == self.session_name {
            let position = names.iter().position(|n| n == name).unwrap_or(0);
            let next = names
                .get(position + 1)
                .or_else(|| position.checked_sub(1).and_then(|i| names.get(i)))
                .cloned();
            let Some(next) = next else {
                return Err(String::from("cannot close the only session"));
            };
            // The destination must load before anything is destroyed.
            let mut target = crate::app::workspace::Workspace::load_named(&next)?;
            crate::app::workspace::Workspace::delete_named(name)?;
            for pane in &mut self.panes {
                pane.session.terminate_persistent();
            }
            self.forget_session(name);
            self.collapsed_sessions.remove(&next);
            target.name = Some(next.clone());
            target.session_order = self.session_order.clone();
            self.replace_workspace(target);
            self.session_name = next;
            self.save_workspace();
        } else {
            let workspace = crate::app::workspace::Workspace::load_named(name)?;
            self.delete_saved_session(name, &workspace)?;
        }
        Ok(())
    }

    pub(crate) fn open_rename_session(&mut self, target: Option<String>) {
        self.cancel_rename();
        self.session_edit
            .replace_text(target.as_deref().unwrap_or(&self.session_name));
        self.session_edit.focused = true;
        self.palette = None;
        self.history_search = None;
        self.agent_center = None;
        self.model_picker = None;
        self.sessions = Some(SessionPicker {
            rename: true,
            rename_target: target,
            ..Default::default()
        });
    }

    pub(crate) fn toggle_session_collapsed(&mut self, name: &str) {
        if !self.collapsed_sessions.remove(name) {
            self.collapsed_sessions.insert(name.to_string());
        }
    }

    pub(crate) fn open_sessions(&mut self) {
        self.cancel_rename();
        self.session_edit.clear();
        self.session_edit.focused = true;
        self.palette = None;
        self.history_search = None;
        self.agent_center = None;
        self.model_picker = None;
        self.sessions = Some(SessionPicker::default());
    }

    /// Tears the window down to a fresh pane and rebuilds it from `workspace`.
    pub(crate) fn replace_workspace(&mut self, workspace: crate::app::workspace::Workspace) {
        self.pane_motion_instant.set(true);
        self.reset_for_workspace();
        self.restore_workspace(workspace);
        self.refresh();
    }

    /// Collapses the window to one fresh, shell-less pane so `restore_workspace` can
    /// rebuild tabs and panes from scratch.
    fn reset_for_workspace(&mut self) {
        // A sidebar info sample in flight describes the workspace we are leaving.
        self.sidebar_info_rx = None;
        self.last_sidebar_sample = None;
        for pane in &mut self.panes {
            // Switching sessions detaches: the host keeps the shell alive for reattach.
            pane.session.detach_persistent();
        }
        let mut session =
            Session::new(self.cols().max(20), self.rows().max(5)).expect("a terminal");
        if let Some(dark) = self.applied_dark.or(self.observed_dark.get()) {
            let (fg, bg, cursor, ansi) = self.theme_bytes(dark);
            session.apply_theme(dark, fg, bg, cursor, ansi);
        }
        session.apply_cursor_prefs(self.config.cursor_style, self.config.cursor_blink);
        session.apply_scrollback(
            self.config.scrollback_limit_bytes,
            self.config.scrollback_limit_lines,
        );
        let screen = session.snapshot();
        let title = session.title.clone();
        self.panes = vec![Pane {
            screen,
            title,
            session,
            selection: None,
            bell: false,
            group: 0,
            grid: [0.0; 4],
            card_rect: [0.0; 4],
            weight: 1.0,
            plugin_cwd: None,
            token: std::rc::Rc::new(()),
            motion_id: self.next_pane_id,
            slot: 0,
            hovered_prompt: None,
            block_selection: None,
            block_selection_rows: None,
            viewport_top_cache: 0,
            cpu_percent: None,
            rss_kb: None,
            agent_output: None,
            agent_unread: false,
            chat: None,
        }];
        self.next_pane_id = self.next_pane_id.wrapping_add(1);
        self.active = 0;
        self.tabs = HashMap::from([(0, TabMeta::new())]);
        self.tab_order = vec![0];
        self.layouts.clear();
        self.next_group = 1;
        self.zoomed = None;
        self.search = None;
        self.confirm_close = None;
        self.renaming_group = None;
        self.restoring = false;
        self.palette = None;
        self.history_search = None;
        self.agent_center = None;
        self.model_picker = None;
        self.sessions = None;
        self.hovered_tab = None;
        self.drop_hint = None;
        self.session_drag = None;
    }

    /// Rebuilds the saved tabs, panes, split trees and focus. The first pane reuses the one
    /// `State::new` made, so the layout always has somewhere to land.
    pub(crate) fn restore_workspace(&mut self, workspace: crate::app::workspace::Workspace) {
        self.session_order = workspace.session_order.clone();
        if let Some(name) = workspace
            .name
            .clone()
            .filter(|name| crate::app::workspace::Workspace::validate_name(name).is_ok())
        {
            self.session_name = name;
        }
        let mut seen = std::collections::HashSet::new();
        let tabs: Vec<crate::app::workspace::SavedTab> = workspace
            .tabs
            .into_iter()
            .filter(|tab| !tab.panes.is_empty() && seen.insert(tab.id))
            .collect();
        let Some(first) = tabs.first() else {
            self.start_pane_shell(0, None);
            return;
        };
        let waker = self.waker.take();
        self.tab_order = vec![first.id];
        self.panes[0].group = first.id;
        self.panes[0].slot = 0;
        self.panes[0].weight = first.panes[0].weight.clamp(0.2, 8.0);
        self.panes[0]
            .session
            .set_resume(first.panes[0].resume.clone());
        self.panes[0]
            .session
            .seed_cwd(first.panes[0].cwd.as_deref());
        for tab in &tabs {
            for (position, pane) in tab.panes.iter().enumerate() {
                if tab.id == first.id && position == 0 {
                    continue;
                }
                self.open_pane_spawn(tab.id, pane.cwd.as_deref(), None, false, Axis::Columns);
                self.panes[self.active].weight = pane.weight.clamp(0.2, 8.0);
                self.panes[self.active]
                    .session
                    .set_resume(pane.resume.clone());
            }
            let meta = self.tab_meta_mut(tab.id);
            meta.pinned = tab.pinned;
            meta.custom_name.clone_from(&tab.custom_name);
            let weights: Vec<f32> = tab.panes.iter().map(|pane| pane.weight).collect();
            let count = tab.panes.len();
            if count > 1 {
                let layout = tab
                    .layout
                    .clone()
                    .filter(|layout| layout.valid(count))
                    .unwrap_or_else(|| crate::app::pane_layout::Layout::legacy(&weights));
                self.layouts.insert(tab.id, layout);
            } else {
                self.layouts.remove(&tab.id);
            }
        }
        let live: std::collections::HashSet<usize> =
            self.panes.iter().map(|pane| pane.group).collect();
        self.tabs.retain(|group, _| live.contains(group));
        self.next_group = live.iter().copied().max().unwrap_or(0) + 1;
        self.active = workspace.active_pane.min(self.panes.len() - 1);
        self.zoomed = None;
        self.fit_all();
        self.waker = waker;
        // The persistent identity of a restored pane is part of the workspace itself, so
        // it is enabled whether or not the shell can start yet. A duplicated id can never
        // attach twice — the second host attach is Busy and the pane would error — so
        // repeats degrade to fresh shells instead.
        let persistence = self.use_persistence();
        let mut claimed = std::collections::HashSet::new();
        for (index, saved) in tabs.iter().flat_map(|tab| &tab.panes).enumerate() {
            if persistence {
                let id = saved
                    .session_id
                    .as_deref()
                    .filter(|id| claimed.insert((*id).to_string()));
                self.panes[index].session.enable_persistence(id);
            }
        }
        if let Some(waker) = &self.waker {
            let shell = self.config.shell();
            for (index, saved) in tabs.iter().flat_map(|tab| &tab.panes).enumerate() {
                self.panes[index].session.agents_as_chat = self.config.agents_as_chat;
                self.panes[index].session.defer_shell(
                    waker.clone(),
                    shell.clone(),
                    index,
                    saved.cwd.clone(),
                    self.config.shell_integration,
                );
            }
        }
        self.panes[self.active].session.start_pending();
        self.restoring = self.panes.iter().any(|pane| pane.session.shell_pending());
    }

    /// Starts one deferred restored shell, preferring the focused pane, then its visible
    /// tab, then the remaining panes in layout order. Returns whether more remain.
    pub(crate) fn restore_next(&mut self) -> bool {
        let active_group = self.active_group();
        let next = if self.panes[self.active].session.shell_pending() {
            Some(self.active)
        } else {
            self.panes
                .iter()
                .position(|pane| pane.group == active_group && pane.session.shell_pending())
                .or_else(|| {
                    self.panes
                        .iter()
                        .position(|pane| pane.session.shell_pending())
                })
        };
        if let Some(index) = next {
            self.panes[index].session.start_pending();
        }
        self.panes.iter().any(|pane| pane.session.shell_pending())
    }

    /// The current layout with its session name, for saving and for server handoffs.
    pub(crate) fn workspace_snapshot(&self) -> crate::app::workspace::Workspace {
        let mut workspace = crate::app::workspace::Workspace::from_state(self);
        workspace.name = Some(self.session_name.clone());
        workspace
    }

    /// Writes the current layout for the next launch, when session restore is on.
    pub(crate) fn save_workspace(&self) {
        // No control ownership means a second instance or a headless scene: neither may
        // overwrite the shared workspace. Tests and scenes never reach this either way.
        if !self.config.restore_session || (self.ipc.is_none() && !self.server_owned) {
            return;
        }
        if let Err(err) = self.workspace_snapshot().save() {
            eprintln!("kern: could not save the workspace: {err}");
        }
    }

    /// Runs the focused pane's saved OSC 7577 command in a new tab, when it is trusted.
    pub(crate) fn resume_pane(&mut self, index: usize) -> Result<usize, String> {
        let record = self
            .panes
            .get(index)
            .and_then(|pane| pane.session.resume().cloned())
            .ok_or_else(|| String::from("nothing to resume in this pane"))?;
        if !self
            .config
            .resume_trust
            .iter()
            .any(|name| name == record.program())
        {
            return Err(format!(
                "{} is not trusted; add it to resume_trust",
                record.program()
            ));
        }
        if let Some(cwd) = &record.cwd
            && !std::path::Path::new(cwd).is_dir()
        {
            return Err(format!("{cwd} no longer exists"));
        }
        let group = self.next_group;
        self.next_group += 1;
        self.open_program_pane(group, &record.argv, record.cwd.as_deref());
        Ok(self.active)
    }

    /// Moves the focused pane's viewport between shell prompt rows.
    pub(crate) fn jump_prompt(&mut self, dir: isize) -> bool {
        if self.panes[self.active].session.alt_screen() {
            return false;
        }
        let rows = self.panes[self.active].session.prompt_rows();
        if rows.is_empty() {
            return false;
        }
        let top = self.panes[self.active].session.viewport_top();
        let target = if dir < 0 {
            rows.iter().copied().rfind(|row| *row < top)
        } else {
            rows.iter().copied().find(|row| *row > top)
        };
        match target {
            Some(row) => self.panes[self.active].session.scroll_to(row),
            None if dir > 0 => self.panes[self.active].session.scroll_to(usize::MAX),
            None => {}
        }
        self.refresh();
        true
    }

    /// The output text of the newest finished command block.
    pub(crate) fn last_command_output(&mut self) -> Option<String> {
        let id = self.panes[self.active]
            .session
            .iter_blocks()
            .rev()
            .find(|block| block.end.is_some())?
            .id;
        self.panes[self.active].session.block_text(id)
    }

    /// The command text of the newest command block that carries one.
    pub(crate) fn last_command_text(&self) -> Option<String> {
        self.panes[self.active]
            .session
            .iter_blocks()
            .rev()
            .find(|block| block.started)?
            .command
            .clone()
    }

    pub(crate) fn new_tab(&mut self) {
        self.collapsed_sessions.remove(&self.session_name);
        let group = self.next_group;
        self.next_group += 1;
        let cwd = self
            .panes
            .get(self.active)
            .and_then(|pane| pane.session.cwd())
            .map(str::to_owned);
        self.open_pane_with_cwd(group, cwd.as_deref());
        self.pending_plugin_events
            .push((String::from("tab_open"), serde_json::json!({ "id": group })));
    }

    /// Splits the focused pane: a new pane beside it in the same tab.
    pub(crate) fn split(&mut self) {
        self.split_focused(Axis::Columns);
    }

    /// Splits the focused pane vertically: a new pane below it in the same tab.
    pub(crate) fn split_below(&mut self) {
        self.split_focused(Axis::Rows);
    }

    /// Removes the focused pane, optionally terminating a persistent session inside it.
    /// Detach passes `false`: the host keeps running and the id stays attachable.
    pub(crate) fn remove_active_pane(&mut self, terminate: bool) {
        if self.panes.len() == 1 {
            return;
        }
        // A pane closing with its tab shares the whole-group cleanup.
        let closed_group = self.active_group();
        if !self
            .panes
            .iter()
            .enumerate()
            .any(|(index, pane)| index != self.active && pane.group == closed_group)
        {
            self.remove_group_panes(closed_group, terminate);
            return;
        }
        let closed_index = self.active;
        if terminate {
            self.panes[closed_index].session.terminate_persistent();
        }
        let closed_ordinal = self.group_ordinal(closed_index).unwrap_or(0);
        if let Some(layout) = self.layouts.get_mut(&closed_group) {
            layout.remove(closed_ordinal);
        }
        self.panes.remove(closed_index);
        for pane in &mut self.panes {
            if pane.group == closed_group && pane.slot > closed_ordinal {
                pane.slot -= 1;
            }
        }
        self.reindex_pending_shells();
        self.hovered_tab = None;
        self.zoomed = None;
        self.balance_group(closed_group);
        let group_indexes = self.group_local_indexes(closed_group);
        let ordinal = closed_ordinal.min(group_indexes.len() - 1);
        self.active = group_indexes[ordinal];
        if self.window_focused {
            self.panes[self.active].session.send_focus(true);
        }
        self.fit_all();
        self.refresh();
    }

    pub(crate) fn close_pane(&mut self) {
        self.remove_active_pane(true);
    }

    /// Whether any tab may close at all: at least one tab must survive globally. A
    /// cached entry of another session always stands for at least one tab — even a
    /// session without restorable tabs falls back to a plain shell row.
    pub(crate) fn can_close_tab(&self) -> bool {
        self.tab_order.len() > 1
            || self
                .saved_sessions
                .keys()
                .any(|name| name != &self.session_name)
    }

    /// Whether the focused pane may close: another pane survives, or closing the sole
    /// pane may cascade into closing its session because another session exists.
    pub(crate) fn can_close_pane(&self) -> bool {
        self.panes.len() > 1 || self.can_close_tab()
    }

    /// Closes the focused pane without a confirmation. A sole pane empties its
    /// session, so the close cascades to it — closing the session or, when it is
    /// the only one, failing there.
    fn close_focused_pane(&mut self) -> Result<(), String> {
        if self.panes.len() == 1 {
            let name = self.session_name.clone();
            return self.close_session(&name);
        }
        self.close_pane();
        Ok(())
    }

    /// Closes the focused pane, asking first when a command is still running in it.
    pub(crate) fn close_pane_or_confirm(&mut self, tx: &mut Tx) {
        if !self.can_close_pane() {
            return;
        }
        if self.panes[self.active].session.foreground_job() {
            self.confirm_close = Some(CloseTarget::Pane(self.panes[self.active].motion_id));
            tx.focus("confirm-close-accept", true);
        } else if let Err(err) = self.close_focused_pane() {
            self.notify_error(err, tx);
        }
    }

    /// Closes the whole tab `group` — every pane in it — asking once first when any
    /// of them still has a command running. Closing the session's last tab closes the
    /// session itself; the last tab globally is refused.
    pub(crate) fn close_group_or_confirm(&mut self, group: usize, tx: &mut Tx) {
        if !self.can_close_tab() {
            return;
        }
        if !self.panes.iter().any(|pane| pane.group == group) {
            return;
        }
        if self
            .panes
            .iter_mut()
            .any(|pane| pane.group == group && pane.session.foreground_job())
        {
            let panes = self
                .panes
                .iter()
                .filter(|pane| pane.group == group)
                .map(|pane| pane.motion_id)
                .collect();
            self.confirm_close = Some(CloseTarget::Tab { group, panes });
            tx.focus("confirm-close-accept", true);
        } else if let Err(err) = self.close_live_tab(group) {
            self.notify_error(err, tx);
        }
    }

    /// Closes every pane of a live tab. When the tab is the session's last one the
    /// whole session closes instead; the guard keeps one tab alive globally.
    fn close_live_tab(&mut self, group: usize) -> Result<(), String> {
        if !self.can_close_tab() {
            return Err(String::from("cannot close the last tab"));
        }
        if !self.panes.iter().any(|pane| pane.group == group) {
            return Err(String::from("tab no longer exists"));
        }
        if self.tab_order.len() == 1 {
            let name = self.session_name.clone();
            return self.close_session(&name);
        }
        self.remove_group_panes(group, true);
        Ok(())
    }

    /// Removes every pane of `group` in one batch. Closing a background group keeps
    /// the focus and zoom exactly where they were; closing the active one moves focus
    /// to the neighbor in visible order, like removing its panes one by one would.
    fn remove_group_panes(&mut self, group: usize, terminate: bool) {
        if self.tab_order.len() < 2 || !self.panes.iter().any(|pane| pane.group == group) {
            return;
        }
        let active_id = self.panes[self.active].motion_id;
        let active_in_group = self.panes[self.active].group == group;
        let zoomed_id = self
            .zoomed
            .and_then(|index| self.panes.get(index))
            .filter(|pane| pane.group != group)
            .map(|pane| pane.motion_id);
        let visible = self.groups();
        let position = visible.iter().position(|id| *id == group);
        if terminate {
            for pane in self.panes.iter_mut().filter(|pane| pane.group == group) {
                pane.session.terminate_persistent();
            }
        }
        self.panes.retain(|pane| pane.group != group);
        self.layouts.remove(&group);
        self.tabs.remove(&group);
        self.tab_order.retain(|id| *id != group);
        self.pending_plugin_events.push((
            String::from("tab_close"),
            serde_json::json!({ "id": group }),
        ));
        if self.renaming_group == Some(group) {
            self.cancel_rename();
        }
        self.reindex_pending_shells();
        self.hovered_tab = None;
        self.zoomed = None;
        if active_in_group {
            let neighbor = position.and_then(|at| {
                visible
                    .get(at + 1)
                    .or_else(|| at.checked_sub(1).and_then(|i| visible.get(i)))
                    .copied()
            });
            self.pane_motion_instant.set(true);
            if let Some(neighbor) = neighbor
                && let Some(index) = self.first_in_group(neighbor)
            {
                self.active = index;
            }
            if self.active >= self.panes.len() {
                self.active = self.panes.len() - 1;
            }
            if self.window_focused {
                self.panes[self.active].session.send_focus(true);
            }
        } else {
            if let Some(index) = self
                .panes
                .iter()
                .position(|pane| pane.motion_id == active_id)
            {
                self.active = index;
            }
            if let Some(index) =
                zoomed_id.and_then(|id| self.panes.iter().position(|pane| pane.motion_id == id))
            {
                self.zoomed = Some(index);
            }
        }
        self.fit_all();
        self.refresh();
    }

    /// The persistent ids of a saved close target, for both the request and the
    /// confirmation revalidation: `None` when the session or tab is missing or the
    /// fallback row does not apply, `Some` with the pane ids — empty for the
    /// plain-shell fallback — when the target is valid.
    fn saved_close_ids(&self, name: &str, group: Option<usize>) -> Option<Vec<Option<String>>> {
        let tabs = self.saved_sessions.get(name)?;
        match group {
            Some(id) => tabs.iter().find(|tab| tab.id == id).map(|tab| {
                tab.panes
                    .iter()
                    .map(|pane| pane.session_id.clone())
                    .collect()
            }),
            None => tabs.is_empty().then(Vec::new),
        }
    }

    /// Closes a saved tab of another session — on hover the button only shows for a
    /// closable target, and this revalidates before touching anything. Sessions whose
    /// persistent ids are still running ask first; plain tabs close directly.
    pub(crate) fn close_saved_tab_or_confirm(
        &mut self,
        name: &str,
        group: Option<usize>,
        tx: &mut Tx,
    ) {
        if name == self.session_name {
            return;
        }
        let Some(ids) = self.saved_close_ids(name, group) else {
            return;
        };
        if ids.iter().any(Option::is_some) {
            self.confirm_close = Some(CloseTarget::Saved {
                name: name.to_owned(),
                group,
                panes: ids,
            });
            tx.focus("confirm-close-accept", true);
        } else if let Err(err) = self.close_saved_tab(name, group, &ids) {
            self.notify_error(err, tx);
        }
    }

    /// Removes one saved tab from another session's workspace file. The file is
    /// loaded fresh, filtered like restore would, and written before the cache or any
    /// host is touched, so a failed write changes nothing. Closing the session's last
    /// tab removes the newly empty session with it. Surviving cached tabs keep their
    /// transient titles and icons because the cache is updated in place.
    fn close_saved_tab(
        &mut self,
        name: &str,
        group: Option<usize>,
        expected: &[Option<String>],
    ) -> Result<(), String> {
        if name == self.session_name {
            return Err(String::from("session is active; close its tab directly"));
        }
        let mut workspace = crate::app::workspace::Workspace::load_named(name)?;
        let mut seen = std::collections::HashSet::new();
        workspace
            .tabs
            .retain(|tab| !tab.panes.is_empty() && seen.insert(tab.id));
        let Some(group) = group else {
            // The plain-shell fallback row only exists for a session without any
            // restorable tab — confirm the file agrees before removing it whole.
            if !workspace.tabs.is_empty() {
                return Err(String::from("session has restorable tabs"));
            }
            return self.delete_saved_session(name, &workspace);
        };
        let Some(position) = workspace.tabs.iter().position(|tab| tab.id == group) else {
            return Err(String::from("Tab no longer exists"));
        };
        if !workspace.tabs[position]
            .panes
            .iter()
            .map(|pane| &pane.session_id)
            .eq(expected.iter())
        {
            return Err(String::from("tab changed on disk; not closing"));
        }
        if workspace.tabs.len() == 1 {
            // The last tab of the session: the empty session goes away with it.
            return self.delete_saved_session(name, &workspace);
        }
        let removed = workspace.remove_tab(position);
        workspace.save_named(name)?;
        if let Some(cached) = self.saved_sessions.get_mut(name) {
            cached.retain(|tab| tab.id != group);
        }
        self.terminate_saved_tabs(std::slice::from_ref(&removed));
        if matches!(&self.hovered_tab, Some(HoveredTab::Saved(session, hovered)) if session == name && *hovered == Some(group))
        {
            self.hovered_tab = None;
        }
        self.save_workspace();
        Ok(())
    }

    /// Deletes an inactive session's workspace file and every piece of state it left
    /// behind, terminating the detached hosts its tabs still own.
    fn delete_saved_session(
        &mut self,
        name: &str,
        workspace: &crate::app::workspace::Workspace,
    ) -> Result<(), String> {
        crate::app::workspace::Workspace::delete_named(name)?;
        self.forget_session(name);
        self.terminate_saved_tabs(&workspace.tabs);
        self.save_workspace();
        Ok(())
    }

    /// Drops every piece of state a session left behind: its cache entry, collapse
    /// and ordering state, and a hover pointing at one of its rows.
    fn forget_session(&mut self, name: &str) {
        self.saved_sessions.remove(name);
        self.collapsed_sessions.remove(name);
        self.session_order.retain(|n| n != name);
        if matches!(&self.hovered_tab, Some(HoveredTab::Saved(session, _)) if session == name) {
            self.hovered_tab = None;
        }
    }

    /// Terminates the detached persistent hosts of saved tabs. Ids still referenced
    /// by a live pane or another retained saved tab belong to those and are skipped;
    /// the current session's cache is stale, so only its live panes count.
    fn terminate_saved_tabs(&self, tabs: &[crate::app::workspace::SavedTab]) {
        let mut referenced = std::collections::HashSet::new();
        for pane in &self.panes {
            if let Some(id) = pane.session.persistent_id() {
                referenced.insert(id);
            }
        }
        for (name, saved) in &self.saved_sessions {
            if name == &self.session_name {
                continue;
            }
            for tab in saved {
                for pane in &tab.panes {
                    if let Some(id) = pane.session_id.as_deref() {
                        referenced.insert(id);
                    }
                }
            }
        }
        for tab in tabs {
            for pane in &tab.panes {
                let Some(id) = pane.session_id.as_deref() else {
                    continue;
                };
                if !crate::persistence::valid_id(id) || !referenced.insert(id) {
                    continue;
                }
                crate::persistence::remove_spec(id);
                if let Some(waker) = self.waker.clone() {
                    crate::persistence::client::connect_async(id.to_owned(), None, waker)
                        .signal_close();
                }
            }
        }
    }

    /// Detaches the pane's persistent session: the pane closes, the shell keeps running in
    /// its host, and the id stays attachable. Transient panes, not-yet-connected mirrors,
    /// and panes with a pending close confirmation are refused.
    pub(crate) fn detach_pane(&mut self, index: usize) -> Result<String, String> {
        let Some(pane) = self.panes.get(index) else {
            return Err(String::from("no such pane"));
        };
        // Any pending confirmation is about positions that shift when the pane leaves.
        if self.confirm_close.is_some() {
            return Err(String::from("a pane has a pending close confirmation"));
        }
        let Some(id) = pane.session.persistent_id().map(str::to_string) else {
            return Err(String::from("pane is not a persistent session"));
        };
        if !pane.session.persistent_connected() {
            return Err(String::from("session is not connected yet"));
        }
        // Never leave the user looking at an empty window: a solo pane gets a fresh
        // replacement tab first. Removal itself refocuses the neighbor.
        if self.panes.len() == 1 {
            self.new_tab();
        }
        self.focus(index);
        if self.window_focused {
            self.panes[index].session.send_focus(false);
        }
        self.remove_active_pane(false);
        self.last_detached_session = Some(id.clone());
        Ok(id)
    }

    /// Refreshes inactive saved tabs from live host info samples: the icon is whatever
    /// is observably in the foreground right now (idle, legacy and unreachable hosts all
    /// read as a plain shell), and the title follows meaningful live host titles. Tabs
    /// without persistent ids are left alone. Returns true when anything changed.
    pub(crate) fn update_saved_session_icons(
        &mut self,
        infos: &[crate::persistence::Info],
    ) -> bool {
        let by_id: std::collections::HashMap<&str, &crate::persistence::Info> =
            infos.iter().map(|info| (info.id.as_str(), info)).collect();
        let mut changed = false;
        for (name, tabs) in &mut self.saved_sessions {
            if *name == self.session_name {
                continue;
            }
            for tab in tabs {
                // Live hosts keep the saved working directories in sync: shell
                // integration often reports only OSC 7, never a title.
                for pane in &mut tab.panes {
                    if let Some(cwd) = pane
                        .session_id
                        .as_deref()
                        .and_then(|id| by_id.get(id))
                        .and_then(|info| info.cwd.as_deref())
                        .filter(|cwd| !cwd.is_empty())
                        && pane.cwd.as_deref() != Some(cwd)
                    {
                        pane.cwd = Some(cwd.to_string());
                        changed = true;
                    }
                }
                let ids = tab
                    .panes
                    .iter()
                    .filter_map(|pane| pane.session_id.as_deref());
                if ids.clone().next().is_none() {
                    continue;
                }
                let mut hosts = ids.filter_map(|id| by_id.get(id).copied());
                let icon = hosts
                    .clone()
                    .filter_map(|info| {
                        info.icon
                            .as_deref()
                            .and_then(crate::ui::terminal::app_icon::AppKind::from_key)
                    })
                    .find(|kind| *kind != crate::ui::terminal::app_icon::AppKind::Shell);
                if tab.icon != icon {
                    tab.icon = icon;
                    changed = true;
                }
                let activity = hosts
                    .clone()
                    .filter_map(|info| info.activity)
                    .min_by_key(|activity| activity.priority());
                if tab.activity != activity {
                    tab.activity = activity;
                    changed = true;
                }
                if let Some(info) = hosts.next() {
                    // Empty or generic host titles clear the hint instead of freezing
                    // the last program's title forever; the cwd fallback takes over.
                    // Compare the raw title: a real path ending in /kern is not generic.
                    let title = crate::ui::chrome::tab_bar::compact_tab_title(&info.title);
                    let title = (!matches!(info.title.trim(), "" | "kern" | "shell"))
                        .then(|| title.chars().take(256).collect::<String>());
                    if tab.title != title {
                        tab.title = title;
                        changed = true;
                    }
                }
            }
        }
        changed
    }

    /// Attaches every live, detached persistent session not already mirrored by a pane.
    /// Returns how many panes were opened.
    pub(crate) fn auto_attach_sessions(&mut self) -> usize {
        if !self.use_persistence() {
            return 0;
        }
        let Ok(list) = crate::persistence::sessions() else {
            return 0;
        };
        let mut existing: std::collections::HashSet<String> = self
            .panes
            .iter()
            .filter_map(|pane| pane.session.persistent_id().map(str::to_string))
            .collect();
        // Panes belonging to other named sessions stay detached; only orphans auto-attach.
        for (name, tabs) in &self.saved_sessions {
            if *name == self.session_name {
                continue;
            }
            existing.extend(
                tabs.iter()
                    .flat_map(|tab| &tab.panes)
                    .filter_map(|pane| pane.session_id.clone()),
            );
        }
        // Icons and titles of inactive rows mirror whatever the live hosts report.
        self.update_saved_session_icons(&list);
        let mut opened = 0;
        for info in list {
            if info.attached || existing.contains(&info.id) {
                continue;
            }
            if self.attach_session(&info.id).is_ok() {
                opened += 1;
            }
        }
        opened
    }

    /// Attaches a pane to an existing session host by id. A pane already mirroring that id
    /// — even a failed or disconnected one — is selected instead of duplicating; a fresh
    /// attach always opens a new tab without starting a shell.
    pub(crate) fn attach_session(&mut self, id: &str) -> Result<usize, String> {
        if !crate::persistence::valid_id(id) {
            return Err(String::from("invalid session id"));
        }
        let Some(waker) = self.waker.clone() else {
            return Err(String::from("app is not ready yet"));
        };
        if self.last_detached_session.as_deref() == Some(id) {
            self.last_detached_session = None;
        }
        if let Some(index) = self
            .panes
            .iter()
            .position(|pane| pane.session.persistent_id() == Some(id))
        {
            self.focus(index);
            // A disconnected or still-pending mirror must genuinely reconnect — focusing
            // alone leaves it dead — while a live or connecting pane only needs the focus.
            let session = &self.panes[index].session;
            let stale = session.persistent_disconnected()
                || (session.shell_pending() && !session.persistent_connected());
            if stale {
                self.panes[index].selection = None;
                self.panes[index].block_selection = None;
                self.panes[index]
                    .session
                    .attach_persistent(id, waker)
                    .map_err(|err| format!("could not attach: {err}"))?;
            } else {
                self.panes[index].session.start_pending();
            }
            return Ok(index);
        }
        let group = self.next_group;
        self.next_group += 1;
        // A bare new tab: no shell, no fallback — the pane only ever mirrors this host.
        let held = self.waker.take();
        self.open_pane_spawn(group, None, None, true, Axis::Columns);
        self.waker = held;
        let index = self.active;
        self.panes[index]
            .session
            .attach_persistent(id, waker)
            .map_err(|err| format!("could not attach: {err}"))?;
        self.pending_plugin_events
            .push((String::from("tab_open"), serde_json::json!({ "id": group })));
        Ok(index)
    }

    /// Confirms the pending close, revalidating the target before acting. A target
    /// that disappeared or changed since the dialog opened is reported, never closed.
    pub(crate) fn confirm_close_target(&mut self, tx: &mut Tx) {
        if let Some(target) = self.confirm_close.take()
            && let Err(err) = self.finish_close(target)
        {
            self.notify_error(err, tx);
        }
    }

    /// Executes a close after any confirmation, revalidating guards and identities.
    fn finish_close(&mut self, target: CloseTarget) -> Result<(), String> {
        match target {
            CloseTarget::Pane(motion_id) => {
                let Some(index) = self
                    .panes
                    .iter()
                    .position(|pane| pane.motion_id == motion_id)
                else {
                    return Err(String::from("pane no longer exists"));
                };
                if !self.can_close_pane() {
                    return Err(String::from("cannot close the last tab"));
                }
                self.focus(index);
                self.close_focused_pane()
            }
            CloseTarget::Tab { group, panes } => {
                let current: Vec<u64> = self
                    .panes
                    .iter()
                    .filter(|pane| pane.group == group)
                    .map(|pane| pane.motion_id)
                    .collect();
                if current.is_empty() {
                    return Err(String::from("tab no longer exists"));
                }
                if current != panes {
                    return Err(String::from("tab changed since the confirmation"));
                }
                self.close_live_tab(group)
            }
            CloseTarget::Saved { name, group, panes } => {
                if name == self.session_name {
                    return Err(String::from("session is now active"));
                }
                let Some(expected) = self.saved_close_ids(&name, group) else {
                    return Err(String::from("tab no longer exists"));
                };
                if expected != panes {
                    return Err(String::from("tab changed since the confirmation"));
                }
                self.close_saved_tab(&name, group, &panes)
            }
        }
    }

    /// Makes a pane the focused one, reading its screen again if it changed.
    pub(crate) fn focus(&mut self, index: usize) {
        if index != self.active && index < self.panes.len() {
            let previous = self.active;
            if self.panes[previous].group != self.panes[index].group {
                self.pane_motion_instant.set(true);
            }
            if self.window_focused {
                self.panes[previous].session.send_focus(false);
            }
            self.active = index;
            self.zoomed = None;
            let target = self.panes[index].motion_id;
            let has_chat = self.panes[index].chat.is_some();
            for pane in &mut self.panes {
                if let Some(chat) = &mut pane.chat {
                    chat.input.focused = has_chat && pane.motion_id == target;
                }
            }
            if has_chat {
                self.pending_chat_focus = Some(target);
            } else {
                self.pending_focus_blur = true;
            }
            if self.window_focused {
                self.panes[index].session.send_focus(true);
            }
            self.refresh();
        }
    }

    pub(crate) fn select(&mut self, index: usize) {
        if index < self.panes.len() {
            let group = self.panes[index].group;
            if let Some(meta) = self.tabs.get_mut(&group) {
                meta.unread = false;
            }
            // Selecting a tab clears bells and fallback dots across the group and
            // acknowledges completion — but only where a completion is actually showing:
            // errors summarize ahead of done, so anything else stays until its own pane.
            for (i, pane) in self.panes.iter_mut().enumerate() {
                if pane.group == group {
                    pane.bell = false;
                    pane.agent_unread = false;
                    if i == index
                        || pane.session.tab_activity()
                            == Some(crate::terminal::program_status::TabActivity::Done)
                    {
                        pane.session.acknowledge_program_status();
                    }
                }
            }
            if index != self.active {
                let previous = self.active;
                if self.panes[previous].group != group {
                    self.pane_motion_instant.set(true);
                }
                if self.window_focused {
                    self.panes[previous].session.send_focus(false);
                }
                self.active = index;
                self.zoomed = None;
                if self.window_focused {
                    self.panes[index].session.send_focus(true);
                }
                self.refresh();
                self.pending_plugin_events.push((
                    String::from("pane_focus"),
                    serde_json::json!({ "pane": index, "tab": group }),
                ));
            }
        }
    }

    /// Focuses the first pane of a tab.
    pub(crate) fn select_group(&mut self, group: usize) {
        if let Some(index) = self.first_in_group(group) {
            self.select(index);
        }
    }

    /// Whether one tab may drop before or after another: both live, distinct, and inside
    /// the same pin section, which both layouts separate.
    pub(crate) fn can_reorder_tab(&self, from: usize, target: usize) -> bool {
        from != target
            && self.tabs.contains_key(&from)
            && self.tabs.contains_key(&target)
            && self.group_pinned(from) == self.group_pinned(target)
    }

    /// Move a tab group before or after another without renumbering live panes.
    pub(crate) fn reorder_tab(&mut self, from: usize, target: usize, after: bool) -> bool {
        if !self.can_reorder_tab(from, target) {
            return false;
        }
        let position = |id| self.tab_order.iter().position(|&group| group == id);
        let (Some(src), Some(dst)) = (position(from), position(target)) else {
            return false;
        };
        let to = dst + usize::from(after) - usize::from(src < dst);
        if src == to {
            return false;
        }
        self.tab_order.remove(src);
        self.tab_order.insert(to, from);
        true
    }

    /// Focuses the next or previous tab group, wrapping at either end.
    pub(crate) fn select_relative_group(&mut self, direction: isize) {
        let groups = self.groups();
        if groups.is_empty() {
            return;
        }
        let current = self.active_group();
        let position = groups
            .iter()
            .position(|group| *group == current)
            .unwrap_or(0);
        let len = groups.len() as isize;
        let next = (position as isize + direction).rem_euclid(len) as usize;
        self.select_group(groups[next]);
    }

    pub(crate) fn active_group(&self) -> usize {
        self.panes[self.active].group
    }

    /// Maximizes the focused pane in its tab, or restores the split.
    pub(crate) fn toggle_zoom(&mut self) {
        self.zoomed = if self.zoomed == Some(self.active) {
            None
        } else {
            Some(self.active)
        };
    }

    /// Grows or shrinks one pane, preserving the legacy weight and updating its split tree.
    pub(crate) fn resize_pane(&mut self, index: usize, delta: f32) {
        if !delta.is_finite() {
            return;
        }
        let Some(pane) = self.panes.get_mut(index) else {
            return;
        };
        let old_weight = pane.weight;
        let new_weight = (old_weight + delta).clamp(0.2, 8.0);
        if !old_weight.is_finite() || !new_weight.is_finite() {
            return;
        }
        pane.weight = new_weight;
        self.resize_tree_pane(index, old_weight, new_weight);
    }

    /// Gives every pane in the tab an equal share within each matching-axis split span.
    pub(crate) fn balance_panes(&mut self) {
        self.balance_group(self.active_group());
    }

    /// Balances one tab without disturbing explicit sizes in any other tab.
    pub(crate) fn balance_group(&mut self, group: usize) {
        for pane in &mut self.panes {
            if pane.group == group {
                pane.weight = 1.0;
            }
        }
        let count = self.group_local_indexes(group).len();
        if count > 1 {
            let mut layout = self.layout_for_group(group);
            layout.balance();
            self.layouts.insert(group, layout);
        }
    }

    /// Whether a tab group is pinned.
    pub(crate) fn group_pinned(&self, group: usize) -> bool {
        self.tabs.get(&group).is_some_and(|meta| meta.pinned)
    }

    /// Both layouts show pinned tabs first, preserving the drag order within each section.
    pub(crate) fn groups(&self) -> Vec<usize> {
        let mut order = self.tab_order.clone();
        order.sort_by_key(|&id| !self.group_pinned(id));
        order
    }

    /// The pane index of a tab's first visual slot, for titles, icons and tab targeting.
    pub(crate) fn first_in_group(&self, group: usize) -> Option<usize> {
        self.panes
            .iter()
            .position(|pane| pane.group == group && pane.slot == 0)
    }

    /// Caches the pane strip's target rect for the flat absolute pane layout.
    pub(crate) fn on_pane_area_layout(&mut self, rect: [f32; 4], tx: &mut Tx) {
        let next = [
            rect[0].max(0.0),
            rect[1].max(0.0),
            rect[2].max(0.0),
            rect[3].max(0.0),
        ];
        let changed = self
            .pane_area
            .iter()
            .zip(next.iter())
            .any(|(old, new)| (old - new).abs() > 0.01);
        if changed {
            self.pane_area = next;
        } else {
            tx.live_only();
        }
    }

    /// A split card settled: cache its outer rect for divider hit math without repainting.
    pub(crate) fn on_card_layout(
        &mut self,
        index: usize,
        motion_id: u64,
        rect: [f32; 4],
        tx: &mut Tx,
    ) {
        if let Some(pane) = self.panes.get_mut(index)
            && pane.motion_id == motion_id
        {
            pane.card_rect = rect;
        }
        tx.live_only();
    }

    /// A pane's grid settled: remember its rect and refit it.
    pub(crate) fn on_grid_layout(
        &mut self,
        index: usize,
        motion_id: u64,
        rect: [f32; 4],
        tx: &mut Tx,
    ) {
        let current = self
            .panes
            .get(index)
            .is_some_and(|pane| pane.motion_id == motion_id);
        if !current {
            tx.live_only();
            return;
        }
        let grid_changed = self.panes.get(index).is_some_and(|pane| pane.grid != rect);
        if let Some(pane) = self.panes.get_mut(index) {
            pane.grid = rect;
        }
        let next_scale = tx.scale();
        let scale_changed = self.scale != next_scale;
        self.scale = next_scale;
        let terminal_changed = self.fit(index);
        if !grid_changed && !scale_changed && !terminal_changed {
            tx.live_only();
        }
    }

    /// Sizes one pane's terminal and pty from its grid rect and the measured cell.
    /// Returns whether the terminal's dimensions or cell pixels changed.
    pub(crate) fn fit(&mut self, index: usize) -> bool {
        let Some(pane) = self.panes.get(index) else {
            return false;
        };
        let [_, _, w, h] = pane.grid;
        let sane_grid = w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0;
        let sane_cell = self.cell[0].is_finite()
            && self.cell[1].is_finite()
            && self.cell[0] > 0.0
            && self.cell[1] > 0.0
            && self.scale.is_finite()
            && self.scale > 0.0;
        if !sane_grid || !sane_cell {
            return false;
        }
        let cols = (w / self.cell[0]).floor().clamp(1.0, u16::MAX as f32) as u16;
        let rows = (h / self.cell[1]).floor().clamp(1.0, u16::MAX as f32) as u16;
        let cell_w = (self.cell[0] * self.scale)
            .round()
            .clamp(1.0, u32::MAX as f32) as u32;
        let cell_h = (self.cell[1] * self.scale)
            .round()
            .clamp(1.0, u32::MAX as f32) as u32;
        if cols == pane.session.cols
            && rows == pane.session.rows
            && pane.session.cell_px() == (cell_w, cell_h)
        {
            return false;
        }
        self.panes[index].session.resize(cols, rows, cell_w, cell_h);
        // Every pane redraws, not just the focused one: a resize reflows them all.
        self.panes[index].refresh_screen();
        if index == self.active {
            self.find_matches();
        }
        true
    }

    pub(crate) fn fit_all(&mut self) {
        for index in 0..self.panes.len() {
            self.fit(index);
        }
    }

    pub(crate) fn set_zoom(&mut self, zoom: f32) {
        if !zoom.is_finite() {
            return;
        }
        let zoom = (zoom * 10.0).round().clamp(5.0, 30.0) / 10.0;
        if zoom == self.zoom {
            return;
        }
        self.zoom = zoom;
        self.cell[1] = terminal_line_height(self.config.font_size, zoom, self.config.line_height);
        self.fit_all();
    }

    /// The pointer in window points, as a cell of pane `index`.
    pub(crate) fn cell_at(&self, index: usize, x: f32, y: f32) -> (u16, u16) {
        let pane = &self.panes[index];
        let col = ((x - pane.grid[0]) / self.cell[0]).floor().max(0.0) as u16;
        let row = ((y - pane.grid[1]) / self.cell[1]).floor().max(0.0) as u16;
        (
            col.min(pane.session.cols.saturating_sub(1)),
            row.min(pane.session.rows.saturating_sub(1)),
        )
    }

    /// A pointer position in window points, in the surface-pixel space ghostty encodes.
    pub(crate) fn mouse_pos(&self, index: usize, window_x: f32, window_y: f32) -> (f32, f32) {
        let grid = self.panes[index].grid;
        self.mouse_pos_local(index, window_x - grid[0], window_y - grid[1])
    }

    /// A pointer position local to a pane's grid, in the surface-pixel space ghostty encodes.
    pub(crate) fn mouse_pos_local(&self, index: usize, x: f32, y: f32) -> (f32, f32) {
        let pane = &self.panes[index];
        let (cw, ch) = pane.session.cell_px();
        let max_x = (u32::from(pane.session.cols) * cw).saturating_sub(1) as f32;
        let max_y = (u32::from(pane.session.rows) * ch).saturating_sub(1) as f32;
        (
            (x / self.cell[0].max(1.0) * cw as f32).clamp(0.0, max_x),
            (y / self.cell[1].max(1.0) * ch as f32).clamp(0.0, max_y),
        )
    }

    /// Opens an OSC 8 link: web URLs through the browser, local file paths in the editor.
    fn open_link(&self, uri: &str, line: Option<(u32, Option<u32>)>) {
        if uri.starts_with("https://") || uri.starts_with("http://") {
            open_url(uri);
            return;
        }
        let raw = uri.strip_prefix("file://").unwrap_or(uri);
        let decoded = percent_decode(raw);
        let path = std::path::Path::new(&decoded);
        if path.is_dir() {
            crate::platform::open_path(&decoded);
        } else if path.is_file() {
            let (l, c) = line.unwrap_or((1, None));
            crate::platform::open_editor(path, l, c, self.config.editor.as_deref());
        }
    }

    fn open_click_target(&self, target: crate::terminal::screen::ClickTarget) {
        use crate::terminal::screen::ClickTarget;
        match target {
            ClickTarget::Uri(uri) => self.open_link(&uri, None),
            ClickTarget::Url(url) => open_url(&url),
            ClickTarget::File { path, line, col } => {
                crate::platform::open_editor(&path, line, col, self.config.editor.as_deref())
            }
            ClickTarget::Dir(path) => crate::platform::open_path(&path.to_string_lossy()),
        }
    }

    /// Opens whatever clickable target sits under `cell` (OSC 8, URL, file, directory).
    fn try_open_link(&mut self, cell: (u16, u16)) -> bool {
        let cwd = self.pane().session.cwd().map(str::to_string);
        let Some(target) = self.pane().screen.click_target_at(cell, cwd.as_deref()) else {
            return false;
        };
        self.open_click_target(target);
        true
    }

    pub(crate) fn on_press(
        &mut self,
        index: usize,
        button: PointerButton,
        ev: PointerEvent,
        tx: &mut Tx,
    ) {
        let grid = self.panes[index].grid;
        // A press outside the grid (a tab or divider) is not a terminal click.
        if ev.window_x < grid[0]
            || ev.window_x > grid[0] + grid[2]
            || ev.window_y < grid[1]
            || ev.window_y > grid[1] + grid[3]
        {
            return;
        }
        // A press focuses the pane it lands in.
        let was_active = index == self.active;
        self.focus(index);
        if self.panes[index].session.history_rows() > 0
            && ev.window_x > grid[0] + grid[2] - BAR_W * 2.0
        {
            return;
        }
        let cell = self.cell_at(index, ev.window_x, ev.window_y);
        let Some(button) = mouse_button(button) else {
            return;
        };
        let cmd = tx.mods().cmd;
        if cmd && button == ghostty_vt::mouse::Button::Left {
            let line_text = self
                .pane()
                .screen
                .lines
                .get(cell.1 as usize)
                .map(|line| line.text.clone())
                .unwrap_or_default();
            if self.config.plugins_enabled && !line_text.is_empty() {
                self.refresh_plugin_snapshot();
                if self.plugins.click_link(&line_text) {
                    let effects = self.plugins.take_effects();
                    self.apply_plugin_effects(effects, tx);
                    return;
                }
            }
            if self.try_open_link(cell) {
                return;
            }
        }
        let mods = vt_mods(tx.mods());
        if self.panes[index].session.mouse_tracking() {
            let pos = self.mouse_pos(index, ev.window_x, ev.window_y);
            self.mouse_down = Some((index, button, pos));
            self.panes[index].session.send_mouse(
                ghostty_vt::mouse::Action::Press,
                Some(button),
                pos,
                true,
                mods,
            );
            if was_active {
                tx.live_only();
            }
            return;
        }
        if button != ghostty_vt::mouse::Button::Left {
            return;
        }
        let now = std::time::Instant::now();
        let repeat =
            cell == self.last_press && now.duration_since(self.last_click).as_millis() < 400;
        self.clicks = if repeat { self.clicks % 3 + 1 } else { 1 };
        self.last_press = cell;
        self.last_click = now;
        if cmd {
            return;
        }
        if self.clicks == 1 && self.try_open_link(cell) {
            return;
        }
        match self.clicks {
            2 => {
                self.sel_anchor = None;
                self.select_word();
            }
            3 => {
                self.sel_anchor = None;
                self.select_line(cell.1);
            }
            _ => {
                self.pane_mut().selection = None;
                self.pane_mut().block_selection = None;
                self.sel_anchor = Some((index, cell, [ev.window_x, ev.window_y]));
            }
        }
    }

    /// Releases the press a terminal program owns, at the last position the pointer occupied.
    pub(crate) fn on_press_up(&mut self, _index: usize, tx: &mut Tx) {
        self.sel_anchor = None;
        if self.mouse_down.is_none() {
            tx.live_only();
            return;
        }
        if let Some((down_index, button, pos)) = self.mouse_down.take()
            && self
                .panes
                .get(down_index)
                .is_some_and(|pane| pane.session.mouse_tracking())
        {
            self.panes[down_index].session.send_mouse(
                ghostty_vt::mouse::Action::Release,
                Some(button),
                pos,
                false,
                vt_mods(tx.mods()),
            );
        }
        tx.live_only();
    }

    pub(crate) fn on_drag(&mut self, index: usize, drag: &mut Drag, tx: &mut Tx) {
        self.focus(index);
        let grid = self.panes[index].grid;
        let [x, y] = drag.window_point();
        // Dragging past an edge scrolls the viewport; the selection stays in viewport cells,
        // shortcut: it does not extend into the scrollback, upgrade with scrollback-aware rows.
        if !self.pane().session.mouse_tracking()
            && self.pane().selection.is_some()
            && self.sel_anchor.is_some()
        {
            if y < grid[1] {
                self.scroll(-1);
            } else if y > grid[1] + grid[3] {
                self.scroll(1);
            }
        }
        let cell = self.cell_at(index, x, y);
        let tracking = self.pane().session.mouse_tracking();
        if tracking {
            if drag.phase == Phase::Down {
                tx.live_only();
                return;
            }
            let pos = self.mouse_pos(index, x, y);
            let button = self
                .mouse_down
                .map(|(_, button, _)| button)
                .unwrap_or(ghostty_vt::mouse::Button::Left);
            if let Some((down_index, _, down_pos)) = &mut self.mouse_down
                && *down_index == index
            {
                *down_pos = pos;
            }
            if drag.phase == Phase::Up {
                self.on_press_up(index, tx);
                return;
            }
            let mods = vt_mods(tx.mods());
            self.pane_mut().session.send_mouse(
                ghostty_vt::mouse::Action::Motion,
                Some(button),
                pos,
                true,
                mods,
            );
            tx.live_only();
            return;
        }
        if drag.phase == Phase::Up {
            self.sel_anchor = None;
            if self.config.copy_on_select {
                let text = self.selected_text();
                if !text.is_empty() {
                    tx.copy(text);
                }
            }
            return;
        }
        if drag.phase == Phase::Down {
            return;
        }
        if self.pane().selection.is_none() {
            if let Some((anchor_index, anchor_cell, [ax, ay])) = self.sel_anchor
                && anchor_index == index
                && (cell != anchor_cell || (x - ax).hypot(y - ay) >= 3.0)
            {
                self.pane_mut().selection = Some(Selection {
                    anchor: anchor_cell,
                    head: cell,
                });
            }
        } else if self.sel_anchor.is_some()
            && let Some(sel) = &mut self.pane_mut().selection
        {
            sel.head = cell;
        }
    }

    pub(crate) fn on_drag_end(&mut self, index: usize, _outcome: rune::DragOutcome, tx: &mut Tx) {
        self.focus(index);
        if self.config.copy_on_select && !self.pane().session.mouse_tracking() {
            let text = self.selected_text();
            if !text.is_empty() {
                tx.copy(text);
            }
        }
        if self.pane().session.mouse_tracking() {
            self.on_press_up(index, tx);
        }
    }

    /// Hover motion for programs using any-event mouse tracking.
    pub(crate) fn on_pointer_move(&mut self, index: usize, ev: PointerEvent, tx: &mut Tx) {
        if self.panes.get(index).is_none() {
            tx.live_only();
            return;
        }
        let row = (ev.y / self.cell[1].max(1.0)).floor().max(0.0) as u16;
        let col = (ev.x / self.cell[0].max(1.0)).floor().max(0.0) as u16;
        let hover_cell = Some((index, col, row));
        let cell_changed = self.hover_cell != hover_cell;
        if cell_changed {
            self.hover_cell = hover_cell;
        }
        let hovered = crate::ui::terminal::command_blocks::prompt_block_at(&self.panes[index], row);
        let hover_changed = self.panes[index].hovered_prompt != hovered;
        if hover_changed {
            self.panes[index].hovered_prompt = hovered;
        }
        if self.mouse_down.is_none()
            && self
                .panes
                .get(index)
                .is_some_and(|pane| pane.session.mouse_tracking())
        {
            let pos = self.mouse_pos(index, ev.window_x, ev.window_y);
            let mods = vt_mods(tx.mods());
            self.panes[index].session.send_mouse(
                ghostty_vt::mouse::Action::Motion,
                None,
                pos,
                false,
                mods,
            );
        }
        if !hover_changed && !cell_changed {
            tx.live_only();
        }
    }

    /// Double click: select the word under the pointer.
    pub(crate) fn select_word(&mut self) {
        let cell = self.last_press;
        let Some(line) = self.pane().screen.lines.get(cell.1 as usize) else {
            return;
        };
        let Some((from, to)) = line.word_at(cell.0) else {
            return;
        };
        let anchor = (from, cell.1);
        let head = (to.saturating_sub(1), cell.1);
        self.pane_mut().block_selection = None;
        self.pane_mut().selection = Some(Selection { anchor, head });
    }

    /// Triple click: the whole line.
    pub(crate) fn select_line(&mut self, y: u16) {
        let cols = self.cols();
        self.pane_mut().block_selection = None;
        self.pane_mut().selection = Some(Selection {
            anchor: (0, y),
            head: (cols.saturating_sub(1), y),
        });
    }

    pub(crate) fn select_all(&mut self) {
        self.pane_mut().block_selection = None;
        let (cols, rows) = (self.cols(), self.rows());
        self.pane_mut().selection = Some(Selection {
            anchor: (0, 0),
            head: (cols.saturating_sub(1), rows.saturating_sub(1)),
        });
    }

    pub(crate) fn selected_text(&self) -> String {
        if let Some((_, text)) = &self.pane().block_selection {
            return text.clone();
        }
        let Some(sel) = self.pane().selection else {
            return String::new();
        };
        let (start, end) = sel.ordered();
        let mut out = String::new();
        for y in start.1..=end.1 {
            let Some(line) = self.pane().screen.lines.get(y as usize) else {
                continue;
            };
            let from = if y == start.1 { start.0 } else { 0 };
            let to = if y == end.1 { end.0 + 1 } else { self.cols() };
            if y > start.1 {
                out.push('\n');
            }
            out.push_str(line.cells_text(from, to));
        }
        out
    }

    pub(crate) fn scroll(&mut self, delta: isize) {
        self.pane_mut().session.scroll(delta);
        self.refresh();
    }

    /// Applies whole terminal rows of wheel movement to the program or to scrollback.
    pub(crate) fn apply_wheel_rows(
        &mut self,
        index: usize,
        rows: isize,
        ev: WheelEvent,
        tx: &mut Tx,
    ) {
        if self.pane().session.mouse_tracking() {
            let up = rows > 0;
            let pos = self.mouse_pos_local(index, ev.x, ev.y);
            let mods = vt_mods(ev.mods);
            let button = if up {
                ghostty_vt::mouse::Button::Four
            } else {
                ghostty_vt::mouse::Button::Five
            };
            let any_button_pressed = self.mouse_down.is_some();
            for _ in 0..rows.unsigned_abs() {
                self.pane_mut().session.send_mouse(
                    ghostty_vt::mouse::Action::Press,
                    Some(button),
                    pos,
                    any_button_pressed,
                    mods,
                );
            }
            tx.live_only();
        } else if self.pane().session.alt_screen() {
            tx.live_only();
        } else {
            self.scroll(-rows);
        }
    }

    /// The wheel over a pane: it scrolls the history, or goes to a program that asked for
    /// mouse input, or does nothing on the alternate screen, which has no scrollback.
    pub(crate) fn on_wheel(&mut self, index: usize, ev: WheelEvent, tx: &mut Tx) -> bool {
        if index != self.active {
            self.focus(index);
        }
        if ev.dy == 0.0 {
            tx.live_only();
            return true;
        }
        let cell_h = self.cell[1].max(1.0);
        if !self.config.smooth_scrolling {
            if ev.momentum {
                self.scroll_accum = 0.0;
                tx.live_only();
                return true;
            }
            let rows = if ev.precise {
                if self.scroll_accum * ev.dy < 0.0 {
                    self.scroll_accum = 0.0;
                }
                self.scroll_accum += ev.dy;
                let steps = (self.scroll_accum / (cell_h * 3.0)).trunc() as isize;
                if steps == 0 {
                    tx.live_only();
                    return true;
                }
                self.scroll_accum -= steps as f32 * cell_h * 3.0;
                steps * 3
            } else {
                self.scroll_accum = 0.0;
                let step = (ev.dy / cell_h).round() as isize;
                if step == 0 {
                    ev.dy.signum() as isize * 3
                } else {
                    step
                }
            };
            self.apply_wheel_rows(index, rows, ev, tx);
            return true;
        }
        if self.scroll_accum * ev.dy < 0.0 {
            self.scroll_accum = 0.0;
        }
        self.scroll_accum += ev.dy;
        let rows = (self.scroll_accum / cell_h).trunc() as isize;
        if rows == 0 {
            tx.live_only();
            return true;
        }
        self.scroll_accum -= rows as f32 * cell_h;
        self.apply_wheel_rows(index, rows, ev, tx);
        true
    }
}

/// Applies settings that can change the font, the zoom and the pty geometry.
pub(crate) fn apply_config(s: &mut State, mut config: Config) {
    // Defense in depth: never let non-finite or out-of-range floats reach the geometry.
    config.sanitize();
    // `Family::Named` wants a `'static` name; leak it only when the family changes.
    let family_changed = match (&config.font, s.family) {
        (None, None) => false,
        (Some(configured), Some(current)) => configured != current,
        _ => true,
    };
    if family_changed {
        s.family = config
            .font
            .clone()
            .map(|name| &*Box::leak(name.into_boxed_str()));
    }
    s.zoom = config.zoom;
    s.cell[1] = terminal_line_height(config.font_size, config.zoom, config.line_height);
    let mut scrollback_changed = false;
    for pane in &mut s.panes {
        pane.session
            .apply_cursor_prefs(config.cursor_style, config.cursor_blink);
        if pane
            .session
            .apply_scrollback(config.scrollback_limit_bytes, config.scrollback_limit_lines)
        {
            pane.selection = None;
            pane.refresh_screen();
            scrollback_changed = true;
        }
    }
    if s.config.solid_window != config.solid_window
        && let Some(window) = &s.settings_window
    {
        window.set_transparent(!config.solid_window);
    }
    s.config = config;
    s.fit_all();
    if scrollback_changed {
        s.find_matches();
    }
}

/// Rebuilds the saved window frame as the placement the app reopens at.
pub(crate) fn saved_window_placement(frame: WindowFrame) -> rune::WindowPlacement {
    rune::WindowPlacement {
        position: frame.position,
        content_position: frame.position,
        content_size: frame.content_size,
        scale: frame.scale,
        maximized: frame.maximized,
        full_screen: frame.full_screen,
        ..Default::default()
    }
}

/// Saves the window's frame whenever it moves or resizes, so the next launch reopens it there.
pub(crate) fn remember_window_placement(
    s: &mut State,
    placement: rune::WindowPlacement,
    _tx: &mut Tx,
) -> bool {
    s.config.window = Some(WindowFrame {
        position: placement.position,
        content_size: placement.content_size,
        scale: placement.scale,
        maximized: placement.maximized,
        full_screen: placement.full_screen,
    });
    save_config_async(&s.config);
    false
}

/// Decodes `%XX` escapes in a `file://` URI path.
fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(value) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(value);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
