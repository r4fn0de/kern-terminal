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

use rune::tok::{Family, TextStyle};
use rune::{
    AppSpec, Color, Cx, Drag, El, Key, KeyEvent, Mods, Phase, PointerButton, PointerEvent, Shape,
    Span, SystemMaterial, Tx, Waker, WheelEvent, canvas, col, rich, row, text,
};
use rune_kit::Kit;

use crate::config::Config;
use crate::keymap::Keys;
use crate::screen::{Caret, Line, RowStyle, Screen};
use crate::session::Session;

/// Cell height in points at zoom 1 (the font size comes from the config).
const CELL_H: f32 = 17.0;
/// Characters in the invisible probe that measures the font's advance.
const PROBE: usize = 64;
/// Height of the tab strip. Its centre (TAB_H / 2) lines up with the centre of the macOS
/// traffic lights, which AppKit draws 14 pt tall from y = 6.
const TAB_H: f32 = 26.0;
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
    config: Config,
    family: Option<&'static str>,
    /// Half-period phase of the cursor blink.
    blink_on: bool,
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
}

#[derive(Default)]
struct Search {
    query: String,
    current: usize,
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
            blink_on: true,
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
        }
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
        if let Some(pane) = self.panes.get_mut(index) {
            pane.grid = rect;
        }
        self.scale = tx.scale();
        self.fit(index);
    }

    /// Sizes one pane's terminal and pty from its grid rect and the measured cell.
    fn fit(&mut self, index: usize) {
        let Some(pane) = self.panes.get(index) else {
            return;
        };
        let [_, _, w, h] = pane.grid;
        if w <= 0.0 || h <= 0.0 || self.cell[0] <= 0.0 {
            return;
        }
        let cols = (w / self.cell[0]).floor().max(1.0) as u16;
        let rows = (h / self.cell[1]).floor().max(1.0) as u16;
        let cell_w = (self.cell[0] * self.scale).round() as u32;
        let cell_h = (self.cell[1] * self.scale).round() as u32;
        if cols == pane.session.cols
            && rows == pane.session.rows
            && pane.session.cell_px() == (cell_w, cell_h)
        {
            return;
        }
        self.panes[index].session.resize(cols, rows, cell_w, cell_h);
        // Every pane redraws, not just the focused one: a resize reflows them all.
        let screen = self.panes[index].session.snapshot();
        self.panes[index].screen = screen;
        if index == self.active {
            self.find_matches();
        }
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
        self.cell[1] = CELL_H * zoom;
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
        if self.scroll_accum * ev.dy < 0.0 {
            self.scroll_accum = 0.0;
        }
        self.scroll_accum += ev.dy;
        let cell_h = self.cell[1].max(1.0);
        let rows = (self.scroll_accum / cell_h).trunc() as isize;
        if rows == 0 {
            tx.live_only();
            return true;
        }
        self.scroll_accum -= rows as f32 * cell_h;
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
        r: c[0] as f32 / 255.0,
        g: c[1] as f32 / 255.0,
        b: c[2] as f32 / 255.0,
        a: 1.0,
    }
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
    let block_cursor = active
        && s.blink_on
        && matches!(
            (pane.screen.cursor, pane.screen.caret),
            (Some((cx, cy)), Caret::Block) if cx == x && cy == y
        );
    cell_colors(
        style_at(line, col),
        c,
        selected,
        search_hit,
        block_cursor,
        color(pane.screen.cursor_color),
    )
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

fn tab_bar(s: &State, k: &Kit, inset: f32) -> El {
    let mut bar = row()
        .key("tabs")
        .w_full()
        .h(TAB_H)
        .padding(1.0)
        .gap(4.0)
        // Room for the traffic lights, so the first tab starts after them.
        .child(col().key("traffic-space").w(inset + 6.0));
    for group in s.groups() {
        let active = group == s.active_group();
        let pane = s.panes.iter().find(|pane| pane.group == group);
        let title = pane.map(|pane| pane.title.clone()).unwrap_or_default();
        let bell = s.panes.iter().any(|pane| pane.group == group && pane.bell);
        let panes = s.panes.iter().filter(|pane| pane.group == group).count();
        bar = bar.child(
            row()
                .key(format!("tab-{group}"))
                .h_full()
                .padding(4.0)
                .radius(6.0)
                .fill(if active {
                    k.c.layer_02
                } else {
                    Color::TRANSPARENT
                })
                .on_press(move |s: &mut State, _tx: &mut Tx| s.select_group(group))
                .child(
                    text(if bell {
                        format!("{title} •")
                    } else if panes > 1 {
                        format!("{title} ({panes})")
                    } else {
                        title
                    })
                    .font(TextStyle::new(12.0, 500.0))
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
            .h_full()
            .padding(4.0)
            .radius(6.0)
            .on_press(|s: &mut State, _tx: &mut Tx| s.new_tab())
            .child(
                text("+")
                    .font(TextStyle::new(13.0, 500.0))
                    .color(k.c.text_muted),
            ),
    );
    bar
}

/// The monospace font at the current size and zoom.
fn font(s: &State) -> TextStyle {
    let family = match s.family {
        Some(name) => Family::Named(name),
        None => Family::SystemMono,
    };
    TextStyle::new(s.config.font_size * s.zoom, 400.0)
        .family(family)
        .lh(CELL_H * s.zoom)
}

/// One pane: its rows in the terminal's colors, its probe, cursor and scrollbar.
fn pane_grid(s: &State, index: usize, k: &Kit, colors: Colors) -> El {
    let pane = &s.panes[index];
    let font = font(s);
    let line_h = CELL_H * s.zoom;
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
        cell = cell.child(
            rich(
                line.text.clone(),
                line_spans(line, y as u16, index, s, colors),
            )
            .key(format!("row-{index}-{y}"))
            .font(font)
            .radius(0.0)
            .h(line_h),
        );
    }

    // An invisible row of one repeated glyph: its laid-out width is the font's advance, which
    // is the terminal's cell width.
    cell = cell.child(
        text("M".repeat(PROBE))
            .key(format!("probe-{index}"))
            .absolute(0.0, 0.0)
            .opacity(0.0)
            .font(font)
            .on_layout_tx(|s: &mut State, rect, _tx| {
                if rect[2] > 0.0 {
                    s.cell[0] = rect[2] / PROBE as f32;
                    s.fit_all();
                }
            }),
    );

    // A bar or underline cursor is a shape; the block cursor inverts its cell in the text.
    if let Some((x, y)) = pane
        .screen
        .cursor
        .filter(|_| s.blink_on && index == s.active)
    {
        let [ox, oy, ..] = grid;
        let [cw, ch] = s.cell;
        let ink = color(pane.screen.cursor_color);
        let shape = match pane.screen.caret {
            Caret::Bar => Some(Shape::new().rect([0.0, 0.0, 2.0, ch], ink)),
            Caret::Underline => Some(Shape::new().rect([0.0, ch - 2.0, cw, 2.0], ink)),
            Caret::Block => None,
        };
        if let Some(shape) = shape {
            cell = cell.child(
                canvas(shape)
                    .key(format!("caret-{index}"))
                    .absolute(ox + x as f32 * cw, oy + y as f32 * ch)
                    .size(cw, ch),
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
                .fill(k.c.text_faint)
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
    let k = Kit::neutral(cx.system_dark());
    let colors = Colors {
        fg: k.c.text_base,
        bg: k.c.page,
        sel: mix(k.c.page, k.c.bg_accent, 0.35),
        hit: mix(k.c.page, k.c.warning.bg, 0.30),
        hit_current: mix(k.c.page, k.c.warning.bg, 0.70),
    };
    // The window itself is a system material (a blurred backdrop); the tabs sit on it and the
    // terminal sits in a card above it.
    let mut root = col()
        .key("root")
        .w_full()
        .h_full()
        .system_material(SystemMaterial::Sidebar)
        .fill(k.c.page.alpha(0.35))
        .on_window_focus(|s: &mut State, focused, tx| {
            s.pane_mut().session.send_focus(focused);
            tx.live_only();
        })
        .child(tab_bar(s, &k, cx.titlebar_inset()));

    let mut strip = row().key("panes").w_full().grow(1.0).shrink();
    for index in s.group_panes() {
        strip = strip.child(pane_grid(s, index, &k, colors));
    }
    root = root.child(
        col()
            .key("body")
            .w_full()
            .grow(1.0)
            .shrink()
            .padding(10.0)
            .child(
                col()
                    .key("card")
                    .w_full()
                    .grow(1.0)
                    .shrink()
                    .padding(8.0)
                    .radius(12.0)
                    .fill(k.c.page.alpha(0.55))
                    .child(strip),
            ),
    );

    if let Some(search) = &s.search {
        let count = s.matches.len();
        let label = if search.query.is_empty() {
            String::from("buscar…")
        } else if count == 0 {
            format!("{}   sem resultado", search.query)
        } else {
            format!("{}   {}/{}", search.query, search.current + 1, count)
        };
        root = root.child(
            row()
                .key("search")
                .absolute(
                    12.0,
                    s.panes[s.active].grid[1] + s.panes[s.active].grid[3] - 34.0,
                )
                .h(26.0)
                .padding(6.0)
                .radius(6.0)
                .fill(k.c.layer_01.alpha(0.9))
                .child(
                    text(label)
                        .font(TextStyle::new(12.0, 400.0))
                        .color(k.c.text_base),
                ),
        );
    }
    root
}

/// Applies settings that can change the font, the zoom and the pty geometry.
fn apply_config(s: &mut State, config: Config) {
    // `Family::Named` wants a `'static` name, and this runs once.
    s.family = config
        .font
        .clone()
        .map(|name| &*Box::leak(name.into_boxed_str()));
    s.zoom = config.zoom;
    s.cell[1] = CELL_H * config.zoom;
    s.config = config;
    s.fit_all();
}

fn setup(s: &mut State, waker: Waker) {
    // Startup IO belongs here rather than in `init`, which must stay instant.
    apply_config(s, Config::load());
    s.waker = Some(waker.clone());
    let shell = s.config.shell();
    if let Err(err) = s.pane_mut().session.start_shell(waker, &shell) {
        eprintln!("kern: could not start the shell: {err}");
    }
}

fn poll(s: &mut State, t: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    if !s.transparent {
        // A transparent window is what lets the system material behind it blur.
        tx.set_window_transparent(true);
        s.transparent = true;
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
            }
            if let Some((title, body)) = s.panes[i].session.take_notify() {
                notify(&title, &body);
            }
        }
    }
    if s.pane().screen.cursor.is_some() {
        let on = (t % 1.06) < 0.53;
        if on != s.blink_on {
            s.blink_on = on;
            changed = true;
        }
        tx.wake_after(std::time::Duration::from_millis(270));
    }
    let title = s.pane().title.clone();
    if title != s.title {
        s.title = title;
        tx.set_title(s.title.clone());
    }
    changed
}

fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if matches!(&ev.key, Key::Modifier { .. }) {
        return false;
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
            } else {
                s.pane_mut().session.write(&[0x03]);
            }
            return true;
        }
        if ev.is_command('v') {
            tx.read_clipboard(|s: &mut State, content, _tx| {
                let text = content.text();
                if !text.is_empty() {
                    s.pane_mut().session.paste(text);
                }
            });
            return true;
        }
        if ev.is_command('k') {
            s.pane_mut().session.write(b"\x0c");
            return true;
        }
        if ev.is_command('a') {
            s.select_all();
            return true;
        }
        if ev.is_command('t') {
            s.new_tab();
            return true;
        }
        if ev.is_command('d') {
            s.split();
            return true;
        }
        if ev.is_command('w') {
            s.close_pane();
            return true;
        }
        if ev.is_command('=') || ev.is_command('+') {
            s.set_zoom(s.zoom + 0.1);
            return true;
        }
        if ev.is_command('-') {
            s.set_zoom(s.zoom - 0.1);
            return true;
        }
        if ev.is_command('0') {
            s.set_zoom(1.0);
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
    if ev.mods.shift {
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
    rune::App::new(spec()).run();
}
#[cfg(test)]
mod tests {
    use super::*;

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
