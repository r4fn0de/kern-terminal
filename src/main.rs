//! kern: a terminal in Rune, with the VT side done by libghostty-vt.
//!
//! `session` owns a shell's pty and the terminal that interprets it, `screen` is the owned copy
//! of what the terminal shows, and this file is the Rune app: one state (a list of panes with
//! one active), one view of it, and the handlers that move keys, scrolls and drags between the
//! two.

mod config;
mod keymap;
mod screen;
mod session;
mod settings;

use rune::tok::{Family, TextStyle};
use rune::{
    AppSpec, Color, Cx, Drag, El, Key, KeyEvent, Mods, Phase, PointerButton, PointerEvent, Shape,
    Span, SystemMaterial, TextEdit, Tx, Waker, WheelEvent, canvas, col, el, rich, row, text,
};
use rune_kit::{AnsiPalette, Kit, Toast, ToastRegion};

use crate::config::{Config, ThemeMode};
use crate::keymap::Keys;
use crate::screen::{Caret, Line, RowStyle, Screen};
use crate::session::Session;

/// Cell height in points at zoom 1 (the font size comes from the config).
const CELL_H: f32 = 17.0;
/// Characters in the invisible probe that measures the font's advance.
const PROBE: usize = 64;
/// Height of the tab strip. Its 28 pt pills sit at y = 8..36, centred at y = 22
/// with the macOS traffic lights.
const TAB_H: f32 = 40.0;
/// Width of the scrollbar.
const BAR_W: f32 = 6.0;
/// How many rows a single search into the scrollback may read, to keep Enter responsive.
const SEARCH_ROWS: usize = 4000;

#[derive(Clone, Copy)]
struct Selection {
    anchor: (u16, u16),
    head: (u16, u16),
}

impl Selection {
    /// The selection in reading order, as (first, last) cells, both included.
    fn ordered(&self) -> ((u16, u16), (u16, u16)) {
        if (self.anchor.1, self.anchor.0) <= (self.head.1, self.head.0) {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }
}

/// One terminal: its shell, the last screen read from it, and this pane's own selection.
struct Pane {
    session: Session,
    screen: Screen,
    selection: Option<Selection>,
    title: String,
    /// A bell rang in this pane and nobody looked at it yet.
    bell: bool,
    /// The tab this pane belongs to: panes of one group sit side by side.
    group: usize,
    /// This pane's grid rect in window points, from its own layout handler.
    grid: [f32; 4],
}

pub struct State {
    panes: Vec<Pane>,
    active: usize,
    keys: Keys,
    /// Kept from `setup` so a new tab can start its shell and wake the app.
    waker: Option<Waker>,
    /// Measured cell size in points; the width comes from the probe, the height from `CELL_H`
    /// and the zoom.
    cell: [f32; 2],
    /// Next tab group id; groups keep their id when panes come and go.
    next_group: usize,
    /// Display scale, for the pixel size the pty and terminal are told.
    scale: f32,
    zoom: f32,
    /// Settings read at startup, and the font family resolved from them once (the `Family`
    /// type wants a `'static` name).
    pub(crate) config: Config,
    family: Option<&'static str>,
    /// Cursor visibility, updated without rebuilding the view on blink phases.
    caret_opacity: rune::Live<f32>,
    /// Where and when the last press landed, and how many clicks it made in a row:
    /// 1 arms a drag selection, 2 picks the word, 3 picks the line.
    last_press: (u16, u16),
    last_click: std::time::Instant,
    clicks: u8,
    /// The open search: its query and which match the user is on.
    search: Option<Search>,
    /// Every occurrence of the query in the viewport, as (row, first column, last column + 1).
    matches: Vec<(u16, u16, u16)>,
    title: String,
    /// Wheel movement accumulated in points until it crosses a whole terminal row.
    scroll_accum: f32,
    /// A mouse press a terminal program owns: its pane, button, and latest surface position.
    mouse_down: Option<(usize, ghostty_vt::mouse::Button, (f32, f32))>,
    /// A primary press that may become a selection if it moves far enough: its pane,
    /// starting cell, and starting window position.
    sel_anchor: Option<(usize, (u16, u16), [f32; 2])>,
    /// Whether the window was already made transparent for the backdrop.
    transparent: bool,
    /// A compact action notice: its generation, message, and when it appeared.
    notice: Option<(u64, String, std::time::Instant)>,
    notice_seq: u64,
    /// The input method's marked text while a dead key or composition is open.
    ime_preedit: Option<String>,
    /// The open native Settings window.
    pub(crate) settings_window: Option<rune::WindowHandle>,
    /// The visible Settings section.
    pub(crate) settings_section: settings::SettingsSection,
    /// The Settings search query mirrored from its input for filtering.
    pub(crate) settings_query: String,
    /// The Settings sidebar search field.
    pub(crate) settings_edit: TextEdit,
    /// The system appearance seen by the latest view build, before the theme override.
    system_dark: std::cell::Cell<Option<bool>>,
    /// The effective appearance seen by the latest view build.
    observed_dark: std::cell::Cell<Option<bool>>,
    /// The appearance already written into every ghostty terminal.
    applied_dark: Option<bool>,
}

#[derive(Default)]
struct Search {
    query: String,
    current: usize,
}

/// Whether a settings change can alter ghostty's snapshot or the terminal grid contents.
fn terminal_snapshot_config_changed(before: &Config, after: &Config) -> bool {
    before.theme != after.theme
        || before.font != after.font
        || before.font_size.to_bits() != after.font_size.to_bits()
        || before.zoom.to_bits() != after.zoom.to_bits()
        || before.cursor_style != after.cursor_style
        || before.cursor_blink != after.cursor_blink
}

fn save_config_async(config: &Config) {
    let for_worker = config.clone();
    if rune::task::spawn("kern-save-config", move || {
        let _ = for_worker.save();
    })
    .is_err()
    {
        let _ = config.save();
    }
}

impl State {
    fn new() -> Self {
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
        };
        State {
            panes: vec![pane],
            active: 0,
            keys: Keys::new().expect("a key encoder"),
            waker: None,
            cell: [config.font_size * 0.6, CELL_H],
            next_group: 1,
            scale: 2.0,
            zoom: config.zoom,
            caret_opacity: rune::Live::new(1.0),
            last_press: (0, 0),
            last_click: std::time::Instant::now(),
            clicks: 0,
            search: None,
            matches: Vec::new(),
            config,
            family,
            title: String::from("kern"),
            scroll_accum: 0.0,
            mouse_down: None,
            sel_anchor: None,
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
        }
    }

    /// Shows a short-lived confirmation for an action the terminal itself performed.
    pub(crate) fn notify_action(&mut self, msg: impl Into<String>, tx: &mut Tx) {
        if !self.config.action_notices {
            return;
        }
        self.notice_seq = self.notice_seq.wrapping_add(1);
        self.notice = Some((self.notice_seq, msg.into(), std::time::Instant::now()));
        tx.wake_after(std::time::Duration::from_millis(1600));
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
        let handle = tx.open_shared_window(settings::window_spec());
        self.settings_window = Some(handle);
    }

    fn effective_dark(&self, system_dark: bool) -> bool {
        match self.config.theme {
            ThemeMode::System => system_dark,
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
        }
    }

    /// Writes the active appearance into every terminal and rereads their screens in it.
    fn sync_theme(&mut self, dark: bool) -> bool {
        if self.applied_dark == Some(dark) {
            return false;
        }
        self.applied_dark = Some(dark);
        let (fg, bg, cursor, ansi) = terminal_theme_bytes(dark);
        for pane in &mut self.panes {
            pane.session.apply_theme(dark, fg, bg, cursor, ansi);
            pane.screen = pane.session.snapshot();
        }
        self.refresh();
        true
    }

    /// Mutates settings, applies them to every live terminal, and persists them.
    pub(crate) fn update_config(&mut self, f: impl FnOnce(&mut Config)) {
        let before = self.config.clone();
        let old_smooth_scrolling = self.config.smooth_scrolling;
        f(&mut self.config);
        self.config.font_size = self.config.font_size.clamp(10.0, 24.0);
        self.config.opacity = self.config.opacity.clamp(0.60, 1.00);
        self.config.zoom = self.zoom;
        let theme_changed = self.config.theme != before.theme;
        let snapshots_needed = terminal_snapshot_config_changed(&before, &self.config);
        if self.config.smooth_scrolling != old_smooth_scrolling {
            self.scroll_accum = 0.0;
        }
        apply_config(self, self.config.clone());
        let mut theme_resnapshotted = false;
        if theme_changed {
            self.applied_dark = None;
            if let Some(system_dark) = self.system_dark.get() {
                let dark = self.effective_dark(system_dark);
                self.observed_dark.set(Some(dark));
                self.sync_theme(dark);
                theme_resnapshotted = true;
            }
        }
        if snapshots_needed && !theme_resnapshotted {
            self.resnapshot_panes();
        }
        save_config_async(&self.config);
    }

    /// Restores every setting, including the initial zoom, and persists the defaults.
    pub(crate) fn reset_config(&mut self) {
        let before = self.config.clone();
        let old_smooth_scrolling = self.config.smooth_scrolling;
        let config = Config::default();
        let theme_changed = config.theme != before.theme;
        let snapshots_needed = terminal_snapshot_config_changed(&before, &config);
        if config.smooth_scrolling != old_smooth_scrolling {
            self.scroll_accum = 0.0;
        }
        apply_config(self, config);
        let mut theme_resnapshotted = false;
        if theme_changed {
            self.applied_dark = None;
            if let Some(system_dark) = self.system_dark.get() {
                let dark = self.effective_dark(system_dark);
                self.observed_dark.set(Some(dark));
                self.sync_theme(dark);
                theme_resnapshotted = true;
            }
        }
        if snapshots_needed && !theme_resnapshotted {
            self.resnapshot_panes();
        }
        save_config_async(&self.config);
    }

    fn pane(&self) -> &Pane {
        &self.panes[self.active]
    }

    fn pane_mut(&mut self) -> &mut Pane {
        &mut self.panes[self.active]
    }

    fn cols(&self) -> u16 {
        self.pane().session.cols
    }

    fn rows(&self) -> u16 {
        self.pane().session.rows
    }

    fn resnapshot_panes(&mut self) {
        for index in 0..self.panes.len() {
            self.panes[index].screen = self.panes[index].session.snapshot();
        }
        self.find_matches();
    }

    fn refresh(&mut self) {
        let screen = self.pane_mut().session.snapshot();
        self.pane_mut().screen = screen;
        self.find_matches();
    }

    /// Moves to the next (or previous) match: within the viewport when there is one, and
    /// otherwise paging through the scrollback.
    fn next_match(&mut self, forward: bool) {
        let Some(search) = &self.search else { return };
        let n = self.matches.len();
        if n > 0 {
            let cur = search.current.min(n - 1);
            let next = if forward {
                cur + 1
            } else {
                cur.wrapping_sub(1)
            };
            if next < n {
                self.search.as_mut().expect("open").current = next;
                return;
            }
        }
        self.search_history(if forward { 1 } else { -1 });
    }

    /// Pages the viewport through the history looking for the query, then parks the viewport
    /// on the match. One snapshot per page, so the cost stays in the tens of milliseconds.
    fn search_history(&mut self, direction: isize) {
        let Some(search) = &self.search else { return };
        let query = search.query.to_lowercase();
        if query.is_empty() {
            return;
        }
        let rows = self.rows() as usize;
        let history = self.pane().session.history_rows();
        if history == 0 || rows == 0 {
            return;
        }
        let mut back = self.pane().session.scrolled_back();
        let mut budget = history.min(SEARCH_ROWS);
        while budget > 0 {
            let step = rows as isize;
            back = (back as isize + direction * step).clamp(0, history as isize) as usize;
            budget = budget.saturating_sub(rows);
            let top = history - back;
            self.pane_mut().session.scroll_to(top);
            let screen = self.pane_mut().session.snapshot();
            let hit = screen
                .lines
                .iter()
                .position(|line| line.text.to_lowercase().contains(&query));
            if let Some(y) = hit {
                let target = top + y;
                self.pane_mut().session.scroll_to(target.min(history));
                self.pane_mut().screen = self.pane_mut().session.snapshot();
                self.find_matches();
                let current = self
                    .matches
                    .iter()
                    .position(|&(row, _, _)| row as usize >= y.saturating_sub(rows / 3))
                    .unwrap_or(0);
                if let Some(search) = &mut self.search {
                    search.current = current;
                }
                return;
            }
        }
    }

    /// Collects every place the query appears in the viewport. Search is viewport-only:
    /// shortcut: no scrollback search, upgrade when ghostty-vt exposes a search API.
    fn find_matches(&mut self) {
        self.matches.clear();
        let Some(search) = &self.search else { return };
        let needle = search.query.to_lowercase();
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

    /// Opens a pane in tab `group`, right after the focused pane when it is that tab.
    fn open_pane(&mut self, group: usize) {
        let mut session =
            Session::new(self.cols().max(20), self.rows().max(5)).expect("a terminal");
        if let Some(dark) = self.applied_dark.or(self.observed_dark.get()) {
            let (fg, bg, cursor, ansi) = terminal_theme_bytes(dark);
            session.apply_theme(dark, fg, bg, cursor, ansi);
        }
        session.apply_cursor_prefs(self.config.cursor_style, self.config.cursor_blink);
        let shell = self.config.shell();
        if let Some(waker) = &self.waker
            && let Err(err) = session.start_shell(waker.clone(), &shell)
        {
            eprintln!("kern: could not start the shell: {err}");
        }
        let title = session.title.clone();
        let screen = session.snapshot();
        let at = if group == self.active_group() {
            self.active + 1
        } else {
            self.panes.len()
        };
        let pane = Pane {
            screen,
            title,
            session,
            selection: None,
            bell: false,
            group,
            grid: [0.0; 4],
        };
        self.panes.insert(at, pane);
        self.active = at;
        self.fit_all();
    }

    fn new_tab(&mut self) {
        let group = self.next_group;
        self.next_group += 1;
        self.open_pane(group);
    }

    /// Splits the focused pane: a new pane beside it in the same tab.
    fn split(&mut self) {
        let group = self.active_group();
        self.open_pane(group);
    }

    fn close_pane(&mut self) {
        if self.panes.len() == 1 {
            return;
        }
        self.panes.remove(self.active);
        if self.active >= self.panes.len() {
            self.active = self.panes.len() - 1;
        }
        self.fit_all();
        self.refresh();
    }

    /// Makes a pane the focused one, reading its screen again if it changed.
    fn focus(&mut self, index: usize) {
        if index != self.active && index < self.panes.len() {
            self.active = index;
            self.refresh();
        }
    }

    fn select(&mut self, index: usize) {
        if index < self.panes.len() {
            self.panes[index].bell = false;
            if index != self.active {
                self.active = index;
                self.refresh();
            }
        }
    }

    /// Focuses the first pane of a tab.
    fn select_group(&mut self, group: usize) {
        if let Some(index) = self.panes.iter().position(|pane| pane.group == group) {
            self.select(index);
        }
    }

    /// Focuses the next or previous tab group, wrapping at either end.
    fn select_relative_group(&mut self, direction: isize) {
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

    fn active_group(&self) -> usize {
        self.panes[self.active].group
    }

    /// Indices of the panes in the focused tab, left to right.
    fn group_panes(&self) -> Vec<usize> {
        let group = self.active_group();
        (0..self.panes.len())
            .filter(|&i| self.panes[i].group == group)
            .collect()
    }

    /// The tab group ids, in the order they were opened.
    fn groups(&self) -> Vec<usize> {
        let mut out: Vec<usize> = Vec::new();
        for pane in &self.panes {
            if !out.contains(&pane.group) {
                out.push(pane.group);
            }
        }
        out
    }

    /// A pane's grid settled: remember its rect and refit it.
    fn on_grid_layout(&mut self, index: usize, rect: [f32; 4], tx: &mut Tx) {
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
    fn fit(&mut self, index: usize) -> bool {
        let Some(pane) = self.panes.get(index) else {
            return false;
        };
        let [_, _, w, h] = pane.grid;
        if w <= 0.0 || h <= 0.0 || self.cell[0] <= 0.0 {
            return false;
        }
        let cols = (w / self.cell[0]).floor().max(1.0) as u16;
        let rows = (h / self.cell[1]).floor().max(1.0) as u16;
        let cell_w = (self.cell[0] * self.scale).round() as u32;
        let cell_h = (self.cell[1] * self.scale).round() as u32;
        if cols == pane.session.cols
            && rows == pane.session.rows
            && pane.session.cell_px() == (cell_w, cell_h)
        {
            return false;
        }
        self.panes[index].session.resize(cols, rows, cell_w, cell_h);
        // Every pane redraws, not just the focused one: a resize reflows them all.
        let screen = self.panes[index].session.snapshot();
        self.panes[index].screen = screen;
        if index == self.active {
            self.find_matches();
        }
        true
    }

    fn fit_all(&mut self) {
        for index in 0..self.panes.len() {
            self.fit(index);
        }
    }

    fn set_zoom(&mut self, zoom: f32) {
        let zoom = (zoom * 10.0).round().clamp(5.0, 30.0) / 10.0;
        if zoom == self.zoom {
            return;
        }
        self.zoom = zoom;
        self.cell[1] = terminal_line_height(self.config.font_size, zoom);
        self.fit_all();
    }

    /// The pointer in window points, as a cell of pane `index`.
    fn cell_at(&self, index: usize, x: f32, y: f32) -> (u16, u16) {
        let pane = &self.panes[index];
        let col = ((x - pane.grid[0]) / self.cell[0]).floor().max(0.0) as u16;
        let row = ((y - pane.grid[1]) / self.cell[1]).floor().max(0.0) as u16;
        (
            col.min(pane.session.cols.saturating_sub(1)),
            row.min(pane.session.rows.saturating_sub(1)),
        )
    }

    /// A pointer position in window points, in the surface-pixel space ghostty encodes.
    fn mouse_pos(&self, index: usize, window_x: f32, window_y: f32) -> (f32, f32) {
        let grid = self.panes[index].grid;
        self.mouse_pos_local(index, window_x - grid[0], window_y - grid[1])
    }

    /// A pointer position local to a pane's grid, in the surface-pixel space ghostty encodes.
    fn mouse_pos_local(&self, index: usize, x: f32, y: f32) -> (f32, f32) {
        let pane = &self.panes[index];
        let (cw, ch) = pane.session.cell_px();
        let max_x = (u32::from(pane.session.cols) * cw).saturating_sub(1) as f32;
        let max_y = (u32::from(pane.session.rows) * ch).saturating_sub(1) as f32;
        (
            (x / self.cell[0].max(1.0) * cw as f32).clamp(0.0, max_x),
            (y / self.cell[1].max(1.0) * ch as f32).clamp(0.0, max_y),
        )
    }

    fn on_press(&mut self, index: usize, button: PointerButton, ev: PointerEvent, tx: &mut Tx) {
        // A press focuses the pane it lands in.
        let was_active = index == self.active;
        self.focus(index);
        let grid = self.panes[index].grid;
        // A press outside the grid (a tab, the scrollbar) is not a terminal click.
        if ev.window_y < grid[1] || ev.window_y > grid[1] + grid[3] {
            return;
        }
        if self.panes[index].session.history_rows() > 0
            && ev.window_x > grid[0] + grid[2] - BAR_W * 2.0
        {
            return;
        }
        let cell = self.cell_at(index, ev.window_x, ev.window_y);
        let Some(button) = mouse_button(button) else {
            return;
        };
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
        if tx.mods().cmd {
            if let Some(url) = self.pane().screen.url_at(cell) {
                open_url(&url);
            }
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
                self.sel_anchor = Some((index, cell, [ev.window_x, ev.window_y]));
            }
        }
    }

    /// Releases the press a terminal program owns, at the last position the pointer occupied.
    fn on_press_up(&mut self, _index: usize, tx: &mut Tx) {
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

    fn on_drag(&mut self, index: usize, drag: &mut Drag, tx: &mut Tx) {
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
                    self.notify_action("Copied", tx);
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

    fn on_drag_end(&mut self, index: usize, _outcome: rune::DragOutcome, tx: &mut Tx) {
        self.focus(index);
        if self.config.copy_on_select && !self.pane().session.mouse_tracking() {
            let text = self.selected_text();
            if !text.is_empty() {
                tx.copy(text);
                self.notify_action("Copied", tx);
            }
        }
        if self.pane().session.mouse_tracking() {
            self.on_press_up(index, tx);
        }
    }

    /// Hover motion for programs using any-event mouse tracking.
    fn on_pointer_move(&mut self, index: usize, ev: PointerEvent, tx: &mut Tx) {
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
        tx.live_only();
    }

    /// Double click: select the word under the pointer.
    fn select_word(&mut self) {
        let cell = self.last_press;
        let Some(line) = self.pane().screen.lines.get(cell.1 as usize) else {
            return;
        };
        let Some((from, to)) = line.word_at(cell.0) else {
            return;
        };
        let anchor = (from, cell.1);
        let head = (to.saturating_sub(1), cell.1);
        self.pane_mut().selection = Some(Selection { anchor, head });
    }

    /// Triple click: the whole line.
    fn select_line(&mut self, y: u16) {
        let cols = self.cols();
        self.pane_mut().selection = Some(Selection {
            anchor: (0, y),
            head: (cols.saturating_sub(1), y),
        });
    }

    fn select_all(&mut self) {
        let (cols, rows) = (self.cols(), self.rows());
        self.pane_mut().selection = Some(Selection {
            anchor: (0, 0),
            head: (cols.saturating_sub(1), rows.saturating_sub(1)),
        });
    }

    fn selected_text(&self) -> String {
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

    fn scroll(&mut self, delta: isize) {
        self.pane_mut().session.scroll(delta);
        self.refresh();
    }

    /// Applies whole terminal rows of wheel movement to the program or to scrollback.
    fn apply_wheel_rows(&mut self, index: usize, rows: isize, ev: WheelEvent, tx: &mut Tx) {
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
    fn on_wheel(&mut self, index: usize, ev: WheelEvent, tx: &mut Tx) -> bool {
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

/// Shows a desktop notification with the system's own tool.
fn notify(title: &str, body: &str) {
    let escape = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let script = format!(
        "display notification \"{}\" with title \"{}\"",
        escape(body),
        escape(title)
    );
    let _ = std::process::Command::new("osascript")
        .args(["-e", &script])
        .spawn();
}

fn open_url(url: &str) {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    if let Err(err) = std::process::Command::new(opener).arg(url).spawn() {
        eprintln!("kern: could not open {url}: {err}");
    }
}

fn mouse_button(button: PointerButton) -> Option<ghostty_vt::mouse::Button> {
    match button {
        PointerButton::Primary => Some(ghostty_vt::mouse::Button::Left),
        PointerButton::Secondary => Some(ghostty_vt::mouse::Button::Right),
        PointerButton::Middle => Some(ghostty_vt::mouse::Button::Middle),
        _ => None,
    }
}

fn vt_mods(mods: Mods) -> ghostty_vt::key::Mods {
    let mut out = ghostty_vt::key::Mods::empty();
    out.set(ghostty_vt::key::Mods::SHIFT, mods.shift);
    out.set(ghostty_vt::key::Mods::CTRL, mods.ctrl);
    out.set(ghostty_vt::key::Mods::ALT, mods.alt);
    out.set(ghostty_vt::key::Mods::SUPER, mods.cmd);
    out
}

fn color(c: [u8; 3]) -> Color {
    Color {
        r: rune::color::srgb_decode(c[0] as f32 / 255.0),
        g: rune::color::srgb_decode(c[1] as f32 / 255.0),
        b: rune::color::srgb_decode(c[2] as f32 / 255.0),
        a: 1.0,
    }
}

fn color_to_srgb_u8(c: Color) -> [u8; 3] {
    let channel = |v: f32| (rune::color::srgb_encode(v.clamp(0.0, 1.0)) * 255.0).round() as u8;
    [channel(c.r), channel(c.g), channel(c.b)]
}

/// The terminal palette for a kit, with muted bright black held to terminal-text contrast.
fn terminal_palette(k: &Kit) -> AnsiPalette {
    let mut palette = AnsiPalette::from_kit(k);
    palette.colors[8] = rune_kit::legible_on_all(palette.colors[8], &[palette.default_bg], 4.5);
    palette
}

fn terminal_theme_bytes(dark: bool) -> ([u8; 3], [u8; 3], [u8; 3], [[u8; 3]; 16]) {
    let k = Kit::neutral(dark);
    let palette = terminal_palette(&k);
    let ansi = palette.colors.map(color_to_srgb_u8);
    (
        color_to_srgb_u8(palette.default_fg),
        color_to_srgb_u8(palette.default_bg),
        color_to_srgb_u8(palette.default_fg),
        ansi,
    )
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    Color {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: 1.0,
    }
}

/// The terminal palette entries the view adds to the cells' own colors.
#[derive(Clone, Copy)]
struct Colors {
    fg: Color,
    bg: Color,
    sel: Color,
    hit: Color,
    hit_current: Color,
}

fn terminal_colors(k: &Kit) -> Colors {
    let palette = terminal_palette(k);
    let dark = k.dark;
    let bg = palette.default_bg;
    Colors {
        fg: palette.default_fg,
        bg,
        sel: mix(bg, k.c.bg_accent, if dark { 0.34 } else { 0.22 }),
        hit: mix(bg, k.c.warning.fg, if dark { 0.28 } else { 0.20 }),
        hit_current: mix(bg, k.c.warning.fg, if dark { 0.50 } else { 0.40 }),
    }
}

fn selection_cols(selection: Option<Selection>, cols: u16, y: u16) -> Option<(u16, u16)> {
    let (start, end) = selection?.ordered();
    if y < start.1 || y > end.1 {
        return None;
    }
    let from = if y == start.1 { start.0 } else { 0 };
    let to = if y == end.1 { end.0 + 1 } else { cols };
    Some((from, to.max(from + 1)))
}

fn style_at(line: &Line, col: usize) -> RowStyle {
    let start = line.offsets[col];
    line.runs
        .iter()
        .find(|run| start < run.end)
        .map(|run| run.style)
        .unwrap_or_default()
}

/// Resolves a cell's terminal style, then applies the view's selection, search and cursor.
fn cell_colors(
    st: RowStyle,
    c: Colors,
    selected: bool,
    search_hit: Option<bool>,
    block_cursor: bool,
    cursor_color: Color,
) -> (Color, Option<Color>) {
    let mut fg = st.fg.map(color).unwrap_or(c.fg);
    let mut bg = st.bg.map(color);
    if st.inverse {
        let normal_fg = fg;
        fg = bg.unwrap_or(c.bg);
        bg = Some(normal_fg);
    }
    if st.faint {
        fg = mix(fg, bg.unwrap_or(c.bg), 0.45);
    }
    if st.invisible {
        fg = bg.unwrap_or(c.bg);
    }
    if selected {
        bg = Some(c.sel);
    }
    if let Some(current) = search_hit {
        bg = Some(if current { c.hit_current } else { c.hit });
    }
    if block_cursor {
        fg = c.bg;
        bg = Some(cursor_color);
    }
    (fg, bg)
}

fn visual_col(line: &Line, col: usize) -> u16 {
    line.col_starts.get(col).copied().unwrap_or(col as u16)
}

fn cell_paint(
    line: &Line,
    y: u16,
    index: usize,
    col: usize,
    s: &State,
    c: Colors,
) -> (Color, Option<Color>) {
    let pane = &s.panes[index];
    let x = visual_col(line, col);
    let selected =
        selection_cols(pane.selection, pane.session.cols, y).is_some_and(|(a, b)| x >= a && x < b);
    let active = index == s.active;
    let current = s.search.as_ref().map(|search| search.current).unwrap_or(0);
    let search_hit = active.then(|| {
        s.matches
            .iter()
            .position(|&(row, a, b)| row == y && x >= a && x < b)
            .map(|i| i == current)
    });
    let search_hit = search_hit.flatten();
    cell_colors(style_at(line, col), c, selected, search_hit, false, c.fg)
}

#[derive(Clone, Copy, PartialEq)]
struct SpanKey {
    fg: Color,
    bold: bool,
    italic: bool,
    underline: bool,
}

/// One span per run of equal foreground style. Cell backgrounds paint in the canvas below.
fn line_spans(line: &Line, y: u16, index: usize, s: &State, c: Colors) -> Vec<Span> {
    let mut key: Option<SpanKey> = None;
    let mut style = RowStyle::default();
    let mut span_fg = c.fg;
    let mut start = 0u32;
    let mut out = Vec::new();
    let cols = line.offsets.len().saturating_sub(1);
    for col in 0..cols {
        let cell_start = line.offsets[col];
        let st = style_at(line, col);
        let (fg, _) = cell_paint(line, y, index, col, s, c);
        let next = SpanKey {
            fg,
            bold: st.bold,
            italic: st.italic,
            underline: st.underline,
        };
        match key {
            Some(last) if last == next => {}
            Some(_) => {
                out.push(span(style, span_fg, start, cell_start));
                key = Some(next);
                style = st;
                span_fg = fg;
                start = cell_start;
            }
            None => {
                key = Some(next);
                style = st;
                span_fg = fg;
                start = cell_start;
            }
        }
    }
    if key.is_some() {
        out.push(span(style, span_fg, start, line.text.len() as u32));
    }
    out
}

fn span(st: RowStyle, fg: Color, start: u32, end: u32) -> Span {
    let mut sp = Span::new(start as usize, end as usize).mono().color(fg);
    if st.bold {
        sp = sp.bold();
    }
    if st.italic {
        sp = sp.italic();
    }
    if st.underline {
        sp = sp.underline(fg);
    }
    sp
}

/// Square cell backgrounds, merged into horizontal runs and painted behind every text row.
fn background_shape(s: &State, index: usize, c: Colors, line_h: f32) -> Shape {
    let pane = &s.panes[index];
    let cw = s.cell[0].max(1.0);
    let mut shape = Shape::new();
    for (y, line) in pane.screen.lines.iter().enumerate() {
        let mut open: Option<(Color, u16, u16)> = None;
        let cols = line.offsets.len().saturating_sub(1);
        for col in 0..cols {
            let (_, bg) = cell_paint(line, y as u16, index, col, s, c);
            let x0 = visual_col(line, col);
            let x1 = line
                .col_starts
                .get(col + 1)
                .copied()
                .unwrap_or(x0.saturating_add(1));
            if let Some(bg) = bg {
                match open {
                    Some((open_bg, start, end)) if open_bg == bg && end == x0 => {
                        open = Some((open_bg, start, x1));
                    }
                    Some((open_bg, start, end)) => {
                        shape = shape.rect(
                            [
                                start as f32 * cw,
                                y as f32 * line_h,
                                (end - start) as f32 * cw,
                                line_h,
                            ],
                            open_bg,
                        );
                        open = Some((bg, x0, x1));
                    }
                    None => open = Some((bg, x0, x1)),
                }
            } else if let Some((open_bg, start, end)) = open.take() {
                shape = shape.rect(
                    [
                        start as f32 * cw,
                        y as f32 * line_h,
                        (end - start) as f32 * cw,
                        line_h,
                    ],
                    open_bg,
                );
            }
        }
        if let Some((open_bg, start, end)) = open.take() {
            shape = shape.rect(
                [
                    start as f32 * cw,
                    y as f32 * line_h,
                    (end - start) as f32 * cw,
                    line_h,
                ],
                open_bg,
            );
        }
    }
    shape
}

/// The compact label shown on a tab, reducing shell paths to their final component.
fn compact_tab_title(raw: &str) -> &str {
    let title = raw.trim();
    if title.is_empty() {
        return "shell";
    }

    let is_path = |value: &str| {
        value == "~" || value == "/" || value.starts_with("~/") || value.starts_with('/')
    };
    let extracted = match title.split_once(':') {
        Some((prefix, suffix))
            if prefix.contains('@')
                && !prefix.chars().any(char::is_whitespace)
                && (suffix.starts_with('~') || suffix.starts_with('/')) =>
        {
            Some(suffix)
        }
        _ if is_path(title) => Some(title),
        _ => None,
    };
    let Some(path) = extracted else {
        return title;
    };
    if !is_path(path) {
        return title;
    }

    let without_trailing = path.trim_end_matches('/');
    let path = if without_trailing.is_empty() {
        "/"
    } else {
        without_trailing
    };
    if path == "~" || path == "/" {
        return path;
    }
    path.rsplit('/')
        .find(|segment| !segment.is_empty())
        .unwrap_or(path)
}

fn tab_bar(s: &State, k: &Kit, inset: f32) -> El {
    let mut bar = row()
        .key("tabs")
        .w_full()
        .h(TAB_H)
        .pt(8.0)
        .pb(4.0)
        .pr(6.0)
        .gap(6.0)
        .center_y()
        .window_drag()
        // Room for the traffic lights, so the first tab starts after them.
        .child(col().key("traffic-space").w(inset + 12.0));
    for group in s.groups() {
        let active = group == s.active_group();
        let pane = s.panes.iter().find(|pane| pane.group == group);
        let full_title = pane.map(|pane| pane.title.clone()).unwrap_or_default();
        let bell = s.panes.iter().any(|pane| pane.group == group && pane.bell);
        let panes = s.panes.iter().filter(|pane| pane.group == group).count();
        let label = compact_tab_title(&full_title);
        let help = if !full_title.is_empty() && full_title != label {
            full_title.clone()
        } else {
            String::from("Switch tab")
        };
        let label = label.to_string();
        bar = bar.child(
            row()
                .key(format!("tab-{group}"))
                .w(150.0)
                .min_w(72.0)
                .shrink()
                .h(28.0)
                .px(10.0)
                .center_y()
                .clip_x()
                .radius(7.0)
                .fill(if active {
                    k.c.bg_base
                } else {
                    Color::TRANSPARENT
                })
                .border(
                    if active { 1.0 } else { 0.0 },
                    if active {
                        k.c.border_base
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .on_press(move |s: &mut State, _tx: &mut Tx| s.select_group(group))
                .help(help)
                .child(
                    text(if bell {
                        format!("{label} •")
                    } else if panes > 1 {
                        format!("{label} ({panes})")
                    } else {
                        label
                    })
                    .font(TextStyle::new(12.0, 500.0))
                    .truncate()
                    .color(if active {
                        k.c.text_base
                    } else {
                        k.c.text_muted
                    }),
                ),
        );
    }
    bar = bar.child(
        row()
            .key("tab-new")
            .h(28.0)
            .w(28.0)
            .center()
            .radius(7.0)
            .on_press(|s: &mut State, tx: &mut Tx| {
                s.new_tab();
                s.notify_action("New tab", tx);
            })
            .help("New tab (⌘T)")
            .child(
                text("+")
                    .font(TextStyle::new(13.0, 500.0))
                    .color(k.c.text_muted),
            ),
    );
    bar = bar
        .child(col().key("tab-trailing").grow(1.0).min_w(0.0).window_drag())
        .child(
            row()
                .key("tab-settings")
                .h(28.0)
                .w(28.0)
                .center()
                .radius(7.0)
                .on_press(|s: &mut State, tx: &mut Tx| {
                    s.open_settings(tx);
                })
                .help("Settings (⌘,)")
                .child(
                    text("⚙")
                        .font(TextStyle::new(13.0, 400.0))
                        .color(k.c.text_muted),
                ),
        );
    bar
}

fn terminal_line_height(font_size: f32, zoom: f32) -> f32 {
    CELL_H * zoom * (font_size.clamp(10.0, 24.0) / 13.0)
}

/// The monospace font at the current size and zoom.
pub(crate) fn font(s: &State) -> TextStyle {
    let family = match s.family {
        Some(name) => Family::Named(name),
        None => Family::SystemMono,
    };
    TextStyle::new(s.config.font_size * s.zoom, 400.0)
        .family(family)
        .lh(terminal_line_height(s.config.font_size, s.zoom))
}

fn color_bits(c: Color) -> [u32; 4] {
    [c.r.to_bits(), c.g.to_bits(), c.b.to_bits(), c.a.to_bits()]
}

fn colors_bits(c: Colors) -> [[u32; 4]; 5] {
    [
        color_bits(c.fg),
        color_bits(c.bg),
        color_bits(c.sel),
        color_bits(c.hit),
        color_bits(c.hit_current),
    ]
}

/// The zero-based cell index and visual width of the cell at visual column `x`.
fn visual_cell(line: &Line, x: u16) -> Option<(usize, u16)> {
    let cols = line.offsets.len().saturating_sub(1);
    for col in 0..cols {
        let x0 = visual_col(line, col);
        if x0 == x {
            let x1 = line
                .col_starts
                .get(col + 1)
                .copied()
                .unwrap_or(x0.saturating_add(1));
            return Some((col, x1.saturating_sub(x0).max(1)));
        }
    }
    None
}

/// One pane: its rows in the terminal's colors, its probe, cursor and scrollbar.
fn pane_grid(s: &State, index: usize, k: &Kit, colors: Colors) -> El {
    let pane = &s.panes[index];
    let font = font(s);
    let line_h = terminal_line_height(s.config.font_size, s.zoom);
    let grid = pane.grid;

    let mut cell = col()
        .key(format!("grid-{index}"))
        .w_full()
        .h_full()
        .grow(1.0)
        .shrink()
        .on_layout_tx(move |s: &mut State, rect, tx| s.on_grid_layout(index, rect, tx))
        .pointer_buttons([PointerButton::Secondary, PointerButton::Middle])
        .on_any_press(move |s: &mut State, button, ev, tx| s.on_press(index, button, ev, tx))
        .on_pressing_change(move |s: &mut State, pressing, tx| {
            if !pressing {
                s.on_press_up(index, tx);
            }
        })
        .on_drag(move |s: &mut State, drag, tx| s.on_drag(index, drag, tx))
        .on_drag_end(move |s: &mut State, outcome, tx| s.on_drag_end(index, outcome, tx))
        .on_secondary_press_local(move |s: &mut State, _ev, tx| s.on_press_up(index, tx))
        .on_middle_press(move |s: &mut State, tx: &mut Tx| s.on_press_up(index, tx))
        .on_pointer_move_local(move |s: &mut State, ev, tx| s.on_pointer_move(index, ev, tx))
        .on_wheel(move |s: &mut State, ev, tx| s.on_wheel(index, ev, tx));

    let bg_shape = background_shape(s, index, colors, line_h);
    if !bg_shape.is_empty() {
        cell = cell.child(
            canvas(bg_shape)
                .key(format!("cell-bg-{index}"))
                .absolute(0.0, 0.0)
                .size(grid[2], grid[3]),
        );
    }

    for (y, line) in pane.screen.lines.iter().enumerate() {
        let y16 = y as u16;
        let selection = selection_cols(pane.selection, pane.session.cols, y16);
        let current = s.search.as_ref().map(|search| search.current).unwrap_or(0);
        let row_matches = if index == s.active {
            s.matches
                .iter()
                .enumerate()
                .filter(|(_, item)| item.0 == y16)
                .map(|(match_index, item)| (item.1, item.2, match_index == current))
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let version = (
            line,
            pane.session.cols,
            selection,
            row_matches,
            s.config.font_size.to_bits(),
            s.zoom.to_bits(),
            s.family,
            colors_bits(colors),
        );
        cell = cell.child(rune::memo(format!("row-{index}-{y}"), version, || {
            rich(line.text.clone(), line_spans(line, y16, index, s, colors))
                .key(format!("row-{index}-{y}"))
                .font(font)
                .radius(0.0)
                .h(line_h)
        }));
    }

    // An invisible row of one repeated glyph: its laid-out width is the font's advance, which
    // is the terminal's cell width.
    cell = cell.child(
        text("M".repeat(PROBE))
            .key(format!("probe-{index}"))
            .absolute(0.0, 0.0)
            .opacity(0.0)
            .font(font)
            .on_layout_tx(|s: &mut State, rect, tx| {
                if rect[2] <= 0.0 {
                    tx.live_only();
                    return;
                }
                let next = rect[2] / PROBE as f32;
                if (next - s.cell[0]).abs() < 1e-4 {
                    tx.live_only();
                    return;
                }
                s.cell[0] = next;
                s.fit_all();
            }),
    );

    // Every caret shape is an overlay whose opacity is live, so blinking never rebuilds rows.
    if let Some((x, y)) = pane.screen.cursor.filter(|_| index == s.active) {
        let [cw, _] = s.cell;
        let theme_synced = matches!(
            (s.observed_dark.get(), s.applied_dark),
            (Some(observed), Some(applied)) if observed == applied
        );
        let ink = if theme_synced {
            color(pane.screen.cursor_color)
        } else {
            colors.fg
        };
        match pane.screen.caret {
            Caret::Bar => {
                let shape = Shape::new().rect([0.0, 0.0, 2.0, line_h], ink);
                cell = cell.child(
                    canvas(shape)
                        .key(format!("caret-{index}"))
                        .absolute(x as f32 * cw, y as f32 * line_h)
                        .size(cw, line_h)
                        .live_opacity(&s.caret_opacity),
                );
            }
            Caret::Underline => {
                let shape = Shape::new().rect([0.0, line_h - 2.0, cw, 2.0], ink);
                cell = cell.child(
                    canvas(shape)
                        .key(format!("caret-{index}"))
                        .absolute(x as f32 * cw, y as f32 * line_h)
                        .size(cw, line_h)
                        .live_opacity(&s.caret_opacity),
                );
            }
            Caret::Block => {
                if let Some(line) = pane.screen.lines.get(y as usize)
                    && let Some((col, width_cells)) = visual_cell(line, x)
                {
                    let start = line.offsets[col] as usize;
                    let end = line.offsets[col + 1] as usize;
                    let cell_text = line.text[start..end].to_string();
                    let st = style_at(line, col);
                    let width = cw * width_cells as f32;
                    cell = cell.child(
                        el().key(format!("caret-{index}"))
                            .absolute(x as f32 * cw, y as f32 * line_h)
                            .size(width, line_h)
                            .fill(ink)
                            .clip_x()
                            .live_opacity(&s.caret_opacity)
                            .child(
                                rich(
                                    cell_text,
                                    vec![span(st, colors.bg, 0, (end - start) as u32)],
                                )
                                .font(font)
                                .h(line_h),
                            ),
                    );
                }
            }
        }
    }

    // The input method follows the terminal caret even when a program hides it (Pi does). The
    // empty anchor only marks where composition happens; Option stays macOS's dead-key composer.
    if index == s.active {
        let rows = pane.session.rows.saturating_sub(1);
        let (x, y) = pane.screen.cursor.unwrap_or((0, rows));
        let cx = x as f32 * s.cell[0];
        let cy = y as f32 * line_h;
        cell = cell.child(
            el().key(format!("ime-{index}"))
                .absolute(cx, cy)
                .size(s.cell[0].max(2.0), line_h)
                .ime_cursor(),
        );
        if let Some(preedit) = &s.ime_preedit {
            let end = preedit.len();
            let width = (preedit.chars().count().max(1) as f32 * s.cell[0] + 6.0).max(12.0);
            cell = cell.child(
                rich(
                    preedit.clone(),
                    vec![
                        Span::new(0, end)
                            .mono()
                            .color(k.c.text_base)
                            .underline(k.c.text_base),
                    ],
                )
                .key(format!("ime-preedit-{index}"))
                .absolute(cx, cy)
                .size(width, line_h)
                .fill(k.c.layer_01.alpha(0.92))
                .font(font),
            );
        }
    }

    // Scrollbar: a thumb over the history, draggable to any row.
    let history = pane.session.history_rows();
    if history > 0 && grid[3] > 0.0 {
        let rows = pane.session.rows as usize;
        let total = history + rows;
        let track = grid[3];
        let back = pane.session.scrolled_back();
        let thumb = (track * rows as f32 / total as f32).max(24.0);
        let travel = (track - thumb).max(0.0);
        let pos = (total - rows).max(1) as f32;
        let top = travel * ((total - rows - back) as f32 / pos).clamp(0.0, 1.0);
        cell = cell.child(
            col()
                .key(format!("thumb-{index}"))
                .absolute(grid[2] - BAR_W - 2.0, top)
                .size(BAR_W, thumb)
                .radius(BAR_W / 2.0)
                .fill(k.c.text_muted.alpha(0.45))
                .on_drag(move |s: &mut State, drag, _tx| {
                    let [_, y] = drag.window_point();
                    let track = s.panes[index].grid[3];
                    let rows = s.panes[index].session.rows as usize;
                    let total = s.panes[index].session.history_rows() + rows;
                    let thumb = (track * rows as f32 / total as f32).max(24.0);
                    let travel = (track - thumb).max(1.0);
                    let frac =
                        ((y - s.panes[index].grid[1] - thumb / 2.0) / travel).clamp(0.0, 1.0);
                    let row = (frac * (total - rows) as f32) as usize;
                    s.panes[index].session.scroll_to(row);
                    if index == s.active {
                        s.refresh();
                    }
                }),
        );
    }

    cell
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let system_dark = cx.system_dark();
    s.system_dark.set(Some(system_dark));
    let dark = s.effective_dark(system_dark);
    s.observed_dark.set(Some(dark));
    if s.applied_dark != Some(dark)
        && let Some(waker) = &s.waker
    {
        waker();
    }
    let k = Kit::neutral(dark);
    let colors = terminal_colors(&k);
    // The window itself is a system material (a blurred backdrop); the tabs sit on it and the
    // terminal sits in a card above it.
    let mut root = col()
        .key("root")
        .w_full()
        .h_full()
        .system_material(SystemMaterial::Sidebar)
        .fill(k.c.page.alpha(if dark { 0.72 } else { 0.78 }))
        .on_window_focus(|s: &mut State, focused, tx| {
            s.pane_mut().session.send_focus(focused);
            tx.live_only();
        })
        .child(tab_bar(s, &k, cx.titlebar_inset()));

    let mut strip = row().key("panes").w_full().grow(1.0).shrink().gap(8.0);
    let pane_indexes = s.group_panes();
    for (position, index) in pane_indexes.iter().copied().enumerate() {
        if position > 0 {
            strip = strip.child(
                col()
                    .key(format!("pane-divider-{index}"))
                    .w(1.0)
                    .h_full()
                    .fill(k.c.border_muted),
            );
        }
        strip = strip.child(pane_grid(s, index, &k, colors));
    }
    root = root.child(
        col()
            .key("body")
            .w_full()
            .grow(1.0)
            .shrink()
            .px(4.0)
            .pt(2.0)
            .pb(4.0)
            .child(
                col()
                    .key("card")
                    .w_full()
                    .grow(1.0)
                    .shrink()
                    .padding(8.0)
                    .radius(10.0)
                    .fill(k.c.bg_base.alpha(s.config.opacity.clamp(0.60, 1.00)))
                    .border(1.0, k.c.border_base)
                    .child(strip),
            ),
    );

    if let Some(search) = &s.search {
        let count = s.matches.len();
        let label = if search.query.is_empty() {
            String::from("Search…")
        } else if count == 0 {
            format!("{}   no results", search.query)
        } else {
            format!("{}   {}/{}", search.query, search.current + 1, count)
        };
        let search_bar = row()
            .key("search")
            .absolute(
                12.0,
                s.panes[s.active].grid[1] + s.panes[s.active].grid[3] - 34.0,
            )
            .h(28.0)
            .px(10.0)
            .center_y()
            .radius(8.0)
            .fill(k.c.bg_base.alpha(0.96))
            .border(1.0, k.c.border_base)
            .child(
                text(label)
                    .font(TextStyle::new(12.0, 400.0))
                    .color(k.c.text_base),
            );
        root = root.child(k.elevate(search_bar, &k.elevation.floating));
    }
    let overlays = if let Some((seq, msg, _)) = &s.notice {
        vec![
            ToastRegion::new()
                .pin(None, None, Some(20.0), Some(20.0))
                .toast(
                    Toast::new(format!("notice-{seq}"), msg.clone())
                        .width(200.0)
                        .build(&k),
                )
                .build(&k),
        ]
    } else {
        Vec::new()
    };
    rune_kit::root(root, overlays)
}

/// Applies settings that can change the font, the zoom and the pty geometry.
fn apply_config(s: &mut State, config: Config) {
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
    s.cell[1] = terminal_line_height(config.font_size, config.zoom);
    for pane in &mut s.panes {
        pane.session
            .apply_cursor_prefs(config.cursor_style, config.cursor_blink);
    }
    s.config = config;
    s.fit_all();
}

fn setup(s: &mut State, waker: Waker) {
    // Startup IO belongs here rather than in `init`, which must stay instant.
    apply_config(s, Config::load());
    if let Some(dark) = s.applied_dark.or(s.observed_dark.get()) {
        s.sync_theme(dark);
    }
    s.waker = Some(waker.clone());
    let shell = s.config.shell();
    if let Err(err) = s.pane_mut().session.start_shell(waker, &shell) {
        eprintln!("kern: could not start the shell: {err}");
    }
}

fn poll(s: &mut State, t: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    if s.settings_query != s.settings_edit.text {
        s.settings_query = s.settings_edit.text.clone();
        changed = true;
    }
    if !s.transparent {
        // A transparent window is what lets the system material behind it blur.
        tx.set_window_transparent(true);
        s.transparent = true;
    }
    if let Some(dark) = s.observed_dark.get()
        && s.applied_dark != Some(dark)
    {
        changed |= s.sync_theme(dark);
    }
    for i in 0..s.panes.len() {
        if s.panes[i].session.drain() {
            changed = true;
            if i == s.active {
                let screen = s.panes[i].session.snapshot();
                s.panes[i].screen = screen;
            }
        }
        let title = s.panes[i].session.title.clone();
        if title != s.panes[i].title {
            s.panes[i].title = title;
            changed = true;
        }
        if s.panes[i].session.take_bell() && !s.panes[i].bell {
            s.panes[i].bell = true;
            changed = true;
        }
        if i == s.active {
            if let Some(text) = s.panes[i].session.take_clipboard() {
                tx.copy(text);
                s.notify_action("Copied", tx);
                changed = true;
            }
            if let Some((title, body)) = s.panes[i].session.take_notify() {
                notify(&title, &body);
            }
        }
    }
    if s.config.cursor_blink && s.pane().screen.cursor.is_some() {
        s.caret_opacity
            .set(if (t % 1.06) < 0.53 { 1.0 } else { 0.0 });
        let until_next_phase = (0.53 - (t % 0.53)).max(0.001);
        tx.wake_after(std::time::Duration::from_secs_f64(until_next_phase));
    } else {
        s.caret_opacity.set(1.0);
    }
    let title = s.pane().title.clone();
    if title != s.title {
        s.title = title;
        tx.set_title(s.title.clone());
    }
    if let Some((_, _, at)) = &s.notice {
        let elapsed = at.elapsed();
        let duration = std::time::Duration::from_millis(1600);
        if elapsed >= duration {
            s.notice = None;
            changed = true;
        } else {
            tx.wake_after(duration - elapsed);
        }
    }
    changed
}

/// Capture keys before focus navigation: the terminal owns typing keys in its window.
fn on_key_capture(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if matches!(&ev.key, Key::Modifier { .. }) {
        return false;
    }
    if ev.is_command(',') {
        s.open_settings(tx);
        return true;
    }
    on_key(s, ev, tx)
}

fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if matches!(&ev.key, Key::Modifier { .. }) {
        return false;
    }
    if ev.is_command(',') {
        s.open_settings(tx);
        return true;
    }
    if s.search.is_some() && !ev.mods.cmd {
        match &ev.key {
            Key::Escape => s.search = None,
            Key::Enter => s.next_match(!ev.mods.shift),
            Key::Backspace => {
                if let Some(search) = &mut s.search {
                    search.query.pop();
                    search.current = 0;
                }
                s.find_matches();
            }
            Key::Text(t) => {
                if let Some(search) = &mut s.search {
                    search.query.push_str(t);
                    search.current = 0;
                }
                s.find_matches();
            }
            _ => {}
        }
        if matches!(
            &ev.key,
            Key::Text(_) | Key::Backspace | Key::Enter | Key::Escape
        ) {
            return true;
        }
    }
    if ev.mods.cmd {
        if ev.mods.shift
            && !ev.mods.alt
            && !ev.mods.ctrl
            && let Key::Text(text) = &ev.key
        {
            match text.as_str() {
                "[" | "{" => {
                    s.select_relative_group(-1);
                    return true;
                }
                "]" | "}" => {
                    s.select_relative_group(1);
                    return true;
                }
                _ => {}
            }
        }
        if !ev.mods.shift && !ev.mods.alt && !ev.mods.ctrl {
            match ev.key {
                Key::Left => {
                    s.pane_mut().session.write(b"\x01");
                    return true;
                }
                Key::Right => {
                    s.pane_mut().session.write(b"\x05");
                    return true;
                }
                Key::Backspace => {
                    s.pane_mut().session.write(b"\x15");
                    return true;
                }
                Key::Up | Key::Home => {
                    s.pane_mut().session.scroll_to(0);
                    s.refresh();
                    return true;
                }
                Key::Down | Key::End => {
                    s.pane_mut().session.scroll_to(usize::MAX);
                    s.refresh();
                    return true;
                }
                _ => {}
            }
        }
        if ev.is_command('f') {
            s.search = if s.search.is_some() {
                None
            } else {
                Some(Search::default())
            };
            s.matches.clear();
            return true;
        }
        if ev.is_command('c') {
            let text = s.selected_text();
            if !text.is_empty() {
                tx.copy(text);
                s.pane_mut().selection = None;
                s.sel_anchor = None;
                s.notify_action("Copied", tx);
            } else {
                s.pane_mut().session.write(&[0x03]);
            }
            return true;
        }
        if ev.is_command('v') {
            tx.read_clipboard(|s: &mut State, content, tx| {
                let text = content.text();
                if !text.is_empty() {
                    s.pane_mut().session.paste(text);
                    s.notify_action("Pasted", tx);
                }
            });
            return true;
        }
        if ev.is_command('k') {
            s.pane_mut().session.write(b"\x0c");
            s.notify_action("Terminal cleared", tx);
            return true;
        }
        if ev.is_command('a') {
            s.select_all();
            s.notify_action("Selected all", tx);
            return true;
        }
        if ev.is_command('t') {
            s.new_tab();
            s.notify_action("New tab", tx);
            return true;
        }
        if ev.is_command('d') {
            s.split();
            s.notify_action("Pane split", tx);
            return true;
        }
        if ev.is_command('w') {
            s.close_pane();
            return true;
        }
        if ev.is_command('=') || ev.is_command('+') {
            s.set_zoom(s.zoom + 0.1);
            s.notify_action(format!("Zoom {}%", (s.zoom * 100.0).round() as u32), tx);
            return true;
        }
        if ev.is_command('-') {
            s.set_zoom(s.zoom - 0.1);
            s.notify_action(format!("Zoom {}%", (s.zoom * 100.0).round() as u32), tx);
            return true;
        }
        if ev.is_command('0') {
            s.set_zoom(1.0);
            s.notify_action(format!("Zoom {}%", (s.zoom * 100.0).round() as u32), tx);
            return true;
        }
        if let Key::Text(digits) = &ev.key
            && let Some(digit) = digits.chars().next().and_then(|c| c.to_digit(10))
        {
            let group = s.groups().get(digit.saturating_sub(1) as usize).copied();
            if let Some(group) = group {
                s.select_group(group);
            }
            return true;
        }
    }
    if ev.mods.shift && !ev.mods.cmd && !ev.mods.ctrl && !ev.mods.alt {
        match ev.key {
            Key::PageUp => {
                s.scroll(-(s.rows() as isize));
                return true;
            }
            Key::PageDown => {
                s.scroll(s.rows() as isize);
                return true;
            }
            Key::Home => {
                s.pane_mut().session.scroll_to(0);
                s.refresh();
                return true;
            }
            Key::End => {
                s.pane_mut().session.scroll_to(usize::MAX);
                s.refresh();
                return true;
            }
            _ => {}
        }
    }
    let mut bytes = Vec::new();
    let State {
        keys,
        panes,
        active,
        ..
    } = s;
    keys.encode(ev, panes[*active].session.terminal(), &mut bytes);
    if bytes.is_empty() {
        return false;
    }
    s.pane_mut().session.write(&bytes);
    true
}

/// Input-method events for text the terminal draws itself: dead keys and IME composition are
/// marked while open, then committed either to search or to the shell.
fn on_ime(s: &mut State, ime: &rune::Ime, _tx: &mut Tx) -> bool {
    match ime {
        rune::Ime::Preedit(text, _, _) => {
            s.ime_preedit = (!text.is_empty()).then(|| text.clone());
            true
        }
        rune::Ime::Commit(text) => {
            s.ime_preedit = None;
            if !text.is_empty() {
                if let Some(search) = &mut s.search {
                    search.query.push_str(text);
                    s.refresh();
                } else {
                    s.pane_mut().session.write(text.as_bytes());
                }
            }
            true
        }
        rune::Ime::Disabled => {
            s.ime_preedit = None;
            true
        }
        rune::Ime::Enabled => true,
        _ => false,
    }
}

fn spec() -> AppSpec<State> {
    AppSpec::<State> {
        min_size: Some((320.0, 200.0)),
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
        scenes: &[
            ("demo", |s: &mut State| {
                s.pane_mut().session.feed_demo();
                s.refresh();
            }),
            ("history", |s: &mut State| {
                let mut bytes = Vec::new();
                for n in 0..120 {
                    bytes.extend_from_slice(format!("linha {n:03}\r\n").as_bytes());
                }
                s.pane_mut().session.feed(&bytes);
                s.refresh();
            }),
            ("split", |s: &mut State| {
                s.pane_mut().session.feed_demo();
                s.refresh();
                s.split();
                s.split();
            }),
            ("alt", |s: &mut State| {
                let mut bytes = Vec::new();
                for n in 0..120 {
                    bytes.extend_from_slice(format!("linha {n:03}\r\n").as_bytes());
                }
                bytes.extend_from_slice(b"\x1b[?1049h");
                for n in 0..10 {
                    bytes.extend_from_slice(format!("ALT {n}\r\n").as_bytes());
                }
                s.pane_mut().session.feed(&bytes);
                s.refresh();
            }),
            ("hsearch", |s: &mut State| {
                let mut bytes = Vec::new();
                for n in 0..120 {
                    bytes.extend_from_slice(format!("linha {n:03}\r\n").as_bytes());
                }
                s.pane_mut().session.feed(&bytes);
                s.search = Some(Search {
                    query: String::from("linha 010"),
                    current: 0,
                });
                s.refresh();
                s.next_match(true);
            }),
            ("theme", |s: &mut State| {
                s.pane_mut().session.feed(
                    b"\x1b[32m\xE2\x9E\x9C\x1b[0m  \x1b[36mkern-terminal\x1b[0m \x1b[34mgit:(\x1b[31mmain\x1b[34m)\x1b[0m \x1b[33m\xE2\x9C\x97\x1b[0m\r\n                      \x1b[31mred\x1b[0m \x1b[32mgreen\x1b[0m \x1b[33myellow\x1b[0m \x1b[34mblue\x1b[0m \x1b[35mmagenta\x1b[0m \x1b[36mcyan\x1b[0m\r\n                      \x1b[91mbright-red\x1b[0m \x1b[92mbright-green\x1b[0m \x1b[93mbright-yellow\x1b[0m\r\n                      \x1b[94mbright-blue\x1b[0m \x1b[95mbright-magenta\x1b[0m \x1b[96mbright-cyan\x1b[0m \x1b[90mmuted\x1b[0m\r\n",
                );
                s.refresh();
            }),
            ("settings", |s: &mut State| {
                rune::scene_window(settings::window_spec());
                s.pane_mut().session.feed(
                    b"\x1b[32mkern-terminal\x1b[0m \x1b[34mgit:(\x1b[31mmain\x1b[34m)\x1b[0m\r\n",
                );
                s.refresh();
            }),
            ("search", |s: &mut State| {
                s.pane_mut().session.feed_demo();
                s.search = Some(Search {
                    query: String::from("hello"),
                    current: 0,
                });
                s.refresh();
            }),
        ],
        ..AppSpec::new("kern", (900.0, 560.0), State::new, view)
    }
}

fn main() {
    rune::prewarm_gpu();
    rune::App::new(spec())
        .titlebar(rune::Titlebar::new(TAB_H).traffic_lights(14.0, 15.0))
        .on_key_capture(on_key_capture)
        .on_ime(on_ime)
        .run();
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::CursorShape;
    use crate::settings::SettingsSection;

    fn runtime_with_selection() -> rune::Runtime<State> {
        let mut state = State::new();
        state.pane_mut().session.feed(b"hello");
        state.refresh();
        state.pane_mut().selection = Some(Selection {
            anchor: (0, 0),
            head: (4, 0),
        });
        let mut rt = rune::Runtime::new(state, view, (900.0, 560.0), rune::Env::new(true, 1.0));
        rt.on_key = Some(on_key);
        rt.frame(0.0);
        rt
    }

    fn command_c() -> KeyEvent {
        KeyEvent {
            key: Key::Command('c'),
            mods: Mods {
                cmd: true,
                logo: true,
                ..Mods::default()
            },
        }
    }

    #[test]
    fn command_c_clears_selection_and_later_plain_click_is_not_stale_cmd_click() {
        let mut rt = runtime_with_selection();
        assert!(rt.state.pane().selection.is_some());

        rt.key(command_c());
        rt.frame(0.0);
        assert!(rt.state.pane().selection.is_none());
        assert!(rt.state.sel_anchor.is_none());

        rt.state.pane_mut().selection = Some(Selection {
            anchor: (0, 0),
            head: (4, 0),
        });
        rt.frame(0.0);
        let (x, y) = rt.find("grid-0").expect("terminal grid");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert!(rt.state.pane().selection.is_none());
    }

    fn configured_runtime() -> rune::Runtime<State> {
        let spec = AppSpec::<State> {
            setup: None,
            ..spec()
        };
        rune::App::new(spec)
            .on_key_capture(on_key_capture)
            .on_ime(on_ime)
            .headless_runtime((900.0, 560.0), rune::Env::new(true, 1.0))
    }

    fn element_rect(rt: &rune::Runtime<State>, key: &str) -> [f32; 4] {
        rt.elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing element {key}"))
            .rect
    }

    fn assert_caret_alignment(style: CursorShape, caret: Caret) {
        let mut state = State::new();
        state.config.cursor_style = style;
        state.pane_mut().session.apply_cursor_prefs(style, true);
        // CSI 0 q is the terminal's reset-to-default cursor-style sequence.
        state.pane_mut().session.feed(b"\x1b[0 qhi");
        state.refresh();
        assert_eq!(state.pane().screen.caret, caret);

        let mut rt = rune::Runtime::new(state, view, (900.0, 560.0), rune::Env::new(true, 1.0));
        for frame in 0..8 {
            rt.frame(frame as f64 / 60.0);
        }

        let grid = rt.state.pane().grid;
        let (x, y) = rt.state.pane().screen.cursor.expect("a visible cursor");
        let line_h = terminal_line_height(rt.state.config.font_size, rt.state.zoom);
        let expected = [
            grid[0] + x as f32 * rt.state.cell[0],
            grid[1] + y as f32 * line_h,
            rt.state.cell[0],
            line_h,
        ];
        let rect = element_rect(&rt, "caret-0");
        for index in 0..4 {
            assert!(
                (rect[index] - expected[index]).abs() < 0.01,
                "caret rect {rect:?} should sit on the cursor cell {expected:?}"
            );
        }
    }

    #[test]
    fn bar_and_underline_carets_are_not_double_offset() {
        assert_caret_alignment(CursorShape::Bar, Caret::Bar);
        assert_caret_alignment(CursorShape::Underline, Caret::Underline);
    }

    fn focused_element(rt: &rune::Runtime<State>) -> Option<(Option<String>, String)> {
        rt.elements()
            .into_iter()
            .find(|element| element.focused)
            .map(|element| (element.key.clone(), element.path.clone()))
    }

    fn command_key(key: Key) -> KeyEvent {
        KeyEvent {
            key,
            mods: Mods {
                cmd: true,
                logo: true,
                ..Mods::default()
            },
        }
    }

    #[test]
    fn compact_tab_title_shortens_paths_and_preserves_process_titles() {
        assert_eq!(
            compact_tab_title(
                "rafaelporto@Mac-Pro-de-Rafael:~/Documents/Developer/Desktop/kern-terminal"
            ),
            "kern-terminal"
        );
        assert_eq!(compact_tab_title("user@host:~"), "~");
        assert_eq!(compact_tab_title("user@host:/"), "/");
        assert_eq!(compact_tab_title("~/a/b/"), "b");
        assert_eq!(compact_tab_title("/usr/local/bin"), "bin");
        assert_eq!(compact_tab_title("pi"), "pi");
        assert_eq!(compact_tab_title("nvim src/main.rs"), "nvim src/main.rs");
        assert_eq!(compact_tab_title("cargo test"), "cargo test");
        assert_eq!(compact_tab_title(""), "shell");
        assert_eq!(compact_tab_title("   "), "shell");
    }

    #[test]
    fn tabs_have_standard_uniform_width_and_fixed_controls_stay_visible() {
        let mut rt = configured_runtime();
        rt.update(|s, _| {
            s.new_tab();
            s.new_tab();
        });
        rt.frame(0.0);

        for key in ["tab-0", "tab-1", "tab-2"] {
            let rect = element_rect(&rt, key);
            assert!(
                (rect[2] - 150.0).abs() < 0.01,
                "{key} width {} should be the standard 150 pt",
                rect[2]
            );
        }
        let new_tab = element_rect(&rt, "tab-new");
        let settings = element_rect(&rt, "tab-settings");
        assert!(new_tab[0] > element_rect(&rt, "tab-2")[0]);
        assert!(settings[0] + settings[2] <= 900.0);
    }

    #[test]
    fn compact_tabs_keep_full_shortened_title_in_tooltip() {
        let mut rt = configured_runtime();
        rt.update(|s, _| {
            s.pane_mut().title = String::from("user@host:~/a/b/kern-terminal");
            s.pane_mut().session.title = String::from("user@host:~/a/b/kern-terminal");
            s.new_tab();
            s.pane_mut().title = String::from("pi");
            s.pane_mut().session.title = String::from("pi");
        });
        rt.frame(0.0);

        let elements = rt.elements();
        let shell_tab = elements
            .iter()
            .find(|element| element.key.as_deref() == Some("tab-0"))
            .expect("missing tab-0");
        let process_tab = elements
            .iter()
            .find(|element| element.key.as_deref() == Some("tab-1"))
            .expect("missing tab-1");
        assert_eq!(
            shell_tab.help.as_deref(),
            Some("user@host:~/a/b/kern-terminal")
        );
        assert_eq!(process_tab.help.as_deref(), Some("Switch tab"));
    }

    #[test]
    fn long_program_titles_truncate_inside_the_standard_tab() {
        let long_title =
            "nvim src/main.rs --with-an-extremely-long-command-line-title-that-cannot-fit";
        let mut rt = configured_runtime();
        rt.update(|s, _| {
            s.pane_mut().title = String::from(long_title);
            s.pane_mut().session.title = String::from(long_title);
        });
        rt.frame(0.0);

        let elements = rt.elements();
        let (tab_index, tab) = elements
            .iter()
            .enumerate()
            .find(|(_, element)| element.key.as_deref() == Some("tab-0"))
            .expect("missing tab-0");
        let label = elements
            .iter()
            .find(|element| element.parent == Some(tab_index) && element.text.is_some())
            .expect("missing tab label");
        assert!(
            label.truncate,
            "tab label should use intentional truncation"
        );
        assert!(
            label.text_cut,
            "long tab title should be cut with an ellipsis"
        );
        assert!(
            label.rect[0] + label.rect[2] <= tab.rect[0] + tab.rect[2] - 9.5,
            "truncated label should stay inside the tab padding: label {:?}, tab {:?}",
            label.rect,
            tab.rect
        );
    }

    #[test]
    fn many_tabs_shrink_evenly_without_hiding_fixed_controls() {
        let mut rt = configured_runtime();
        rt.update(|s, _| {
            for _ in 0..7 {
                s.new_tab();
            }
        });
        rt.frame(0.0);

        let widths = (0..8)
            .map(|tab| element_rect(&rt, &format!("tab-{tab}"))[2])
            .collect::<Vec<_>>();
        for (tab, width) in widths.iter().enumerate() {
            assert!(
                (72.0..=150.01).contains(width),
                "tab-{tab} width {width} should shrink within 72..=150 pt"
            );
            assert!(
                (width - widths[0]).abs() < 1.0,
                "tab-{tab} width {width} should match the other tab widths ({widths:?})"
            );
        }
        let new_tab = element_rect(&rt, "tab-new");
        let settings = element_rect(&rt, "tab-settings");
        assert!(new_tab[0] >= element_rect(&rt, "tab-7")[0] + element_rect(&rt, "tab-7")[2]);
        assert!(new_tab[0] + new_tab[2] <= settings[0]);
        assert!(settings[0] + settings[2] <= 900.0);
    }

    #[test]
    fn relative_tab_group_selection_wraps() {
        let mut state = State::new();
        let first = state.active_group();
        state.new_tab();
        let second = state.active_group();
        assert_ne!(first, second);

        state.select_relative_group(1);
        assert_eq!(state.active_group(), first);
        state.select_relative_group(-1);
        assert_eq!(state.active_group(), second);
    }

    #[test]
    fn capture_sends_tab_to_terminal_but_lets_settings_focus_navigation_work() {
        let mut rt = configured_runtime();
        rt.frame(0.0);

        rt.state.pane_mut().session.written.clear();
        rt.key(KeyEvent {
            key: Key::Tab,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert!(
            rt.state
                .pane()
                .session
                .written
                .iter()
                .any(|bytes| bytes == b"\t")
        );
        assert!(
            focused_element(&rt).is_none(),
            "terminal Tab must not move focus into the tab bar"
        );
        rt.key(KeyEvent {
            key: Key::Tab,
            mods: Mods {
                shift: true,
                ..Mods::default()
            },
        });
        rt.frame(2.0 / 60.0);
        assert!(
            rt.state
                .pane()
                .session
                .written
                .iter()
                .any(|bytes| bytes == b"\x1b[Z")
        );
        assert!(
            focused_element(&rt).is_none(),
            "terminal Shift+Tab must not move focus into the tab bar"
        );

        rt.key(command_key(Key::Command(',')));
        rt.frame(3.0 / 60.0);
        assert!(rt.state.settings_window.is_some());
        assert!(rt.shared_window_keys().contains(&"settings"));

        rt.with_window("settings", |settings| {
            settings.frame(3.5 / 60.0);
            settings.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::default(),
            });
            settings.frame(4.0 / 60.0);
            let (_, path) = focused_element(settings).expect("Settings should own focus traversal");
            assert!(
                path.contains("settings"),
                "Settings focus landed outside the window: {path}"
            );
        })
        .expect("settings shared window");

        rt.state.pane_mut().session.written.clear();
        for (frame, (key, expected)) in [
            (Key::Left, b"\x01".as_slice()),
            (Key::Right, b"\x05".as_slice()),
            (Key::Backspace, b"\x15".as_slice()),
        ]
        .into_iter()
        .enumerate()
        {
            rt.key(command_key(key));
            rt.frame((6.0 + frame as f64) / 60.0);
            assert!(
                rt.state
                    .pane()
                    .session
                    .written
                    .iter()
                    .any(|bytes| bytes.as_slice() == expected),
                "Cmd key did not write {expected:?}"
            );
        }
    }

    #[test]
    fn smooth_scrolling_toggle_controls_momentum_scrollback() {
        for smooth in [true, false] {
            let mut rt = configured_runtime();
            let mut bytes = Vec::new();
            for line in 0..120 {
                bytes.extend_from_slice(format!("line {line:03}\r\n").as_bytes());
            }
            rt.state.pane_mut().session.feed(&bytes);
            rt.state.refresh();
            rt.state.config.smooth_scrolling = smooth;
            rt.state.scroll_accum = 0.0;
            for frame in 0..4 {
                rt.frame(frame as f64 / 60.0);
            }
            let (x, y) = rt.find("grid-0").expect("terminal grid");
            let before = rt.state.pane().session.scrolled_back();

            rt.wheel_event(
                rune::WheelEvent::new(0.0, 51.0)
                    .at(x, y)
                    .precise(true)
                    .momentum(true),
            );
            rt.frame(5.0 / 60.0);
            let after = rt.state.pane().session.scrolled_back();
            if smooth {
                assert!(
                    after > before,
                    "smooth scrolling should keep momentum scrolling"
                );
            } else {
                assert_eq!(
                    after, before,
                    "crisp scrolling should ignore momentum coasting"
                );
            }
        }
    }

    #[test]
    fn settings_sidebar_switches_sections() {
        let mut rt = configured_runtime();
        rt.key(command_key(Key::Command(',')));
        rt.frame(1.0 / 60.0);
        assert!(rt.shared_window_keys().contains(&"settings"));

        rt.with_window("settings", |settings| {
            settings.frame(1.5 / 60.0);
            for key in [
                "settings-nav-general",
                "settings-nav-appearance",
                "settings-nav-terminal",
                "settings-nav-shortcuts",
            ] {
                assert!(settings.find(key).is_some(), "missing sidebar row {key}");
            }

            let (x, y) = settings
                .find("settings-nav-terminal")
                .expect("terminal nav row");
            settings.pointer_down(x, y);
            settings.pointer_up(x, y);
            settings.frame(2.0 / 60.0);
            assert_eq!(settings.state.settings_section, SettingsSection::Terminal);
            assert!(settings.find("settings-row-smooth-scrolling").is_some());
            assert!(settings.find("settings-row-cursor-blink").is_some());
        })
        .expect("settings shared window");
    }

    #[test]
    fn settings_query_filters_rows_across_sections() {
        let mut rt = configured_runtime();
        rt.key(command_key(Key::Command(',')));
        rt.frame(0.5 / 60.0);

        rt.with_window("settings", |settings| {
            settings.frame(1.0 / 60.0);
            assert!(settings.find("settings-row-config-path").is_some());

            settings.state.settings_edit.replace_text("smooth");
            settings.frame(1.5 / 60.0);
            assert!(settings.find("settings-row-smooth-scrolling").is_some());
            assert!(settings.find("settings-row-config-path").is_none());
            assert!(settings.find("settings-row-cursor-blink").is_none());

            settings
                .state
                .settings_edit
                .replace_text("definitely no such setting");
            settings.frame(2.0 / 60.0);
            assert!(settings.find("settings-no-results").is_some());
        })
        .expect("settings shared window");
    }

    #[test]
    fn settings_native_window_opens_focuses_and_closes() {
        let mut rt = configured_runtime();
        rt.key(command_key(Key::Command(',')));
        rt.frame(1.0 / 60.0);
        assert!(rt.state.settings_window.is_some());
        assert!(rt.shared_window_keys().contains(&"settings"));

        rt.key(command_key(Key::Command(',')));
        rt.frame(1.5 / 60.0);
        assert_eq!(
            rt.shared_window_keys()
                .iter()
                .filter(|key| **key == "settings")
                .count(),
            1,
            "⌘, focuses the existing Settings window instead of opening a duplicate"
        );

        rt.with_window("settings", |settings| {
            settings.frame(1.7 / 60.0);
            let (x, y) = settings.find("input").expect("Settings search input");
            settings.pointer_down(x, y);
            settings.pointer_up(x, y);
            settings.frame(1.8 / 60.0);
            assert!(
                focused_element(settings).is_some(),
                "clicking the search input focuses it"
            );
            settings.state.settings_edit.replace_text("smooth");
            settings.state.settings_query = String::from("smooth");
            settings.frame(2.0 / 60.0);
            settings.key(KeyEvent {
                key: Key::Escape,
                mods: Mods::default(),
            });
            settings.frame(2.5 / 60.0);
            assert!(settings.state.settings_query.is_empty());
        })
        .expect("first Escape should clear search without closing");
        assert!(
            rt.shared_window_keys().contains(&"settings"),
            "first Escape closed the Settings window"
        );

        rt.with_window("settings", |settings| {
            settings.key(KeyEvent {
                key: Key::Escape,
                mods: Mods::default(),
            });
            settings.frame(3.0 / 60.0);
        });
        assert!(
            !rt.shared_window_keys().contains(&"settings"),
            "second Escape should close the Settings window"
        );
        assert!(rt.state.settings_window.is_none());

        rt.state.pane_mut().session.written.clear();
        rt.key(KeyEvent {
            key: Key::Text(String::from("x")),
            mods: Mods::default(),
        });
        rt.frame(4.0 / 60.0);
        assert!(
            rt.state
                .pane()
                .session
                .written
                .iter()
                .any(|bytes| bytes == b"x"),
            "terminal input still works after Settings closes"
        );

        rt.key(command_key(Key::Command(',')));
        rt.frame(5.0 / 60.0);
        assert!(rt.shared_window_keys().contains(&"settings"));
        rt.with_window("settings", |settings| {
            settings.frame(5.5 / 60.0);
            settings.key(command_key(Key::Command('w')));
            settings.frame(6.0 / 60.0);
        });
        assert!(
            !rt.shared_window_keys().contains(&"settings"),
            "⌘W should close the Settings window"
        );
        assert!(rt.state.settings_window.is_none());

        rt.key(command_key(Key::Command(',')));
        rt.frame(7.0 / 60.0);
        assert!(rt.shared_window_keys().contains(&"settings"));
        assert!(
            rt.request_close_window("settings"),
            "native close request should close the Settings window"
        );
        assert!(!rt.shared_window_keys().contains(&"settings"));
        assert!(rt.state.settings_window.is_none());
    }

    #[test]
    fn ime_preedit_and_commit_update_search() {
        let mut rt = configured_runtime();
        rt.state.search = Some(Search::default());
        rt.frame(0.0);

        rt.ime(rune::Ime::Enabled);
        rt.ime(rune::Ime::Preedit(
            String::from("´"),
            Some((2, 2)),
            Vec::new(),
        ));
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.ime_preedit.as_deref(), Some("´"));
        assert!(rt.find("ime-preedit-0").is_some());

        rt.ime(rune::Ime::Commit(String::from("á")));
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.ime_preedit, None);
        assert!(rt.find("ime-preedit-0").is_none());
        assert_eq!(
            rt.state.search.as_ref().map(|search| search.query.as_str()),
            Some("á")
        );
    }

    #[test]
    fn command_c_shows_copied_toast_and_poll_clears_it() {
        let mut rt = configured_runtime();
        rt.state.pane_mut().session.feed(b"hello");
        rt.state.refresh();
        rt.state.pane_mut().selection = Some(Selection {
            anchor: (0, 0),
            head: (4, 0),
        });
        rt.frame(0.0);

        rt.key(command_c());
        rt.frame(1.0 / 60.0);
        assert_eq!(
            rt.state.notice.as_ref().map(|(_, msg, _)| msg.as_str()),
            Some("Copied")
        );
        assert!(
            rt.find("notice-1").is_some(),
            "toast key is in the view tree"
        );

        if let Some((_, _, at)) = &mut rt.state.notice {
            *at = std::time::Instant::now() - std::time::Duration::from_secs(2);
        }
        rt.frame(2.0);
        assert_eq!(rt.state.notice, None);
    }

    fn contrast_ratio(a: Color, b: Color) -> f32 {
        let (a, b) = (a.luminance(), b.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn terminal_theme_meets_wcag_contrast_in_light_and_dark() {
        for dark in [false, true] {
            let k = Kit::neutral(dark);
            let colors = terminal_colors(&k);
            let bg = colors.bg;
            let fg = colors.fg;
            let (_, _, cursor_bytes, ansi) = terminal_theme_bytes(dark);
            let cursor = color(cursor_bytes);
            let mut ratios = vec![
                ("fg/bg".to_string(), contrast_ratio(fg, bg)),
                ("cursor/bg".to_string(), contrast_ratio(cursor, bg)),
                ("fg/sel".to_string(), contrast_ratio(fg, colors.sel)),
                ("fg/hit".to_string(), contrast_ratio(fg, colors.hit)),
            ];
            for (index, ansi_color) in ansi.iter().enumerate() {
                ratios.push((
                    format!("ansi{index}/bg"),
                    contrast_ratio(color(*ansi_color), bg),
                ));
            }
            eprintln!(
                "theme {}: {}",
                if dark { "dark" } else { "light" },
                ratios
                    .iter()
                    .map(|(name, ratio)| format!("{name}={ratio:.2}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            );
            assert!(
                contrast_ratio(fg, bg) >= 7.0,
                "fg/bg {}",
                contrast_ratio(fg, bg)
            );
            assert!(contrast_ratio(cursor, bg) >= 7.0);
            assert!(contrast_ratio(fg, colors.sel) >= 4.5);
            assert!(contrast_ratio(fg, colors.hit) >= 4.5);
            for index in (1..=6).chain(8..=14) {
                let ratio = contrast_ratio(color(ansi[index]), bg);
                assert!(
                    ratio >= 4.5,
                    "ansi {index} contrast {ratio:.2} in dark={dark}"
                );
            }
        }
    }

    #[test]
    fn session_apply_theme_updates_cursor_and_ansi_palette() {
        let dark = false;
        let (fg, bg, cursor, ansi) = terminal_theme_bytes(dark);
        let mut session = Session::new(80, 24).unwrap();
        session.apply_theme(dark, fg, bg, cursor, ansi);
        session.feed(b"\x1b[32mX");
        let screen = session.snapshot();
        assert_eq!(screen.cursor_color, cursor);
        assert_eq!(screen.default_fg, fg);
        assert_eq!(screen.default_bg, bg);
        assert_ne!(cursor, [240, 240, 240]);
        let green = screen.lines[0]
            .runs
            .iter()
            .find_map(|run| run.style.fg)
            .expect("green ANSI foreground");
        assert_eq!(green, ansi[2]);
    }

    #[test]
    fn inverse_resolves_default_and_explicit_colors() {
        let colors = Colors {
            fg: Color {
                r: 0.8,
                g: 0.8,
                b: 0.8,
                a: 1.0,
            },
            bg: Color {
                r: 0.1,
                g: 0.1,
                b: 0.1,
                a: 1.0,
            },
            sel: Color::WHITE,
            hit: Color::WHITE,
            hit_current: Color::WHITE,
        };
        let inverse = RowStyle {
            inverse: true,
            ..RowStyle::default()
        };
        let (fg, bg) = cell_colors(inverse, colors, false, None, false, Color::WHITE);
        assert_eq!(fg, colors.bg);
        assert_eq!(bg, Some(colors.fg));

        let red = [200, 10, 20];
        let inverse_red = RowStyle {
            fg: Some(red),
            inverse: true,
            ..RowStyle::default()
        };
        let (fg, bg) = cell_colors(inverse_red, colors, false, None, false, Color::WHITE);
        assert_eq!(fg, colors.bg);
        assert_eq!(bg, Some(color(red)));
    }
}
