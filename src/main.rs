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

use std::cell::Cell;
use std::rc::Rc;

use rune::tok::{Family, TextStyle};
use rune::{
    AppSpec, Color, Cx, Drag, El, Key, KeyEvent, Mods, PointerButton, PointerEvent, ScrollPos,
    ScrollSpec, Shape, Span, Tx, Waker, canvas, col, rich, row, text,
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
/// Height of the tab strip.
const TAB_H: f32 = 30.0;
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
    /// Modifiers as of the last key event, for clicks that need ⌘.
    mods: Mods,
    /// Where and when the last press landed, and how many clicks it made in a row:
    /// 1 starts a selection, 2 picks the word, 3 picks the line.
    last_press: (u16, u16),
    last_click: std::time::Instant,
    clicks: u8,
    /// The open search: its query and which match the user is on.
    /// The latest scroll offset of the wheel catcher in the view. It is always reset to 0, so
    /// any other value is the wheel delta since the last poll.
    wheel: Rc<Cell<f32>>,
    search: Option<Search>,
    /// Every occurrence of the query in the viewport, as (row, first column, last column + 1).
    matches: Vec<(u16, u16, u16)>,
    title: String,
}

#[derive(Default)]
struct Search {
    query: String,
    current: usize,
}

impl State {
    fn new() -> Self {
        let config = Config::load();
        let family = config
            .font
            .clone()
            .map(|name| &*Box::leak(name.into_boxed_str()));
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
            mods: Mods::default(),
            last_press: (0, 0),
            last_click: std::time::Instant::now(),
            clicks: 0,
            wheel: Rc::new(Cell::new(0.0)),
            search: None,
            matches: Vec::new(),
            config,
            family,
            title: String::from("kern"),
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
                let target = top.saturating_sub(rows / 3) + y;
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
        if cols == pane.session.cols && rows == pane.session.rows {
            return;
        }
        let cell_w = (self.cell[0] * self.scale).round() as u32;
        let cell_h = (self.cell[1] * self.scale).round() as u32;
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

    fn on_press(&mut self, index: usize, button: PointerButton, ev: PointerEvent, _tx: &mut Tx) {
        // A press focuses the pane it lands in.
        self.focus(index);
        let grid = self.panes[index].grid;
        // A press outside the grid (a tab, the scrollbar) is not a terminal click.
        if ev.window_y < grid[1] || ev.window_y > grid[1] + grid[3] {
            return;
        }
        if ev.window_x > grid[0] + grid[2] - BAR_W * 2.0 {
            return;
        }
        let cell = self.cell_at(index, ev.window_x, ev.window_y);
        let now = std::time::Instant::now();
        let repeat =
            cell == self.last_press && now.duration_since(self.last_click).as_millis() < 400;
        self.clicks = if repeat { self.clicks % 3 + 1 } else { 1 };
        self.last_press = cell;
        self.last_click = now;
        let Some(button) = mouse_button(button) else {
            return;
        };
        let mods = vt_mods(self.mods);
        let session = &mut self.pane_mut().session;
        if session.mouse_tracking() {
            // Press and release go together: Rune reports press and drag, not release, so a
            // click is completed here and `on_drag` continues with motion while held.
            session.send_mouse(ghostty_vt::mouse::Action::Press, Some(button), cell, mods);
            session.send_mouse(ghostty_vt::mouse::Action::Release, Some(button), cell, mods);
            return;
        }
        if self.mods.cmd {
            if let Some(url) = self.pane().screen.url_at(cell) {
                open_url(&url);
            }
            return;
        }
        match self.clicks {
            2 => self.select_word(),
            3 => self.select_line(cell.1),
            _ => {
                self.pane_mut().selection = Some(Selection {
                    anchor: cell,
                    head: cell,
                })
            }
        }
    }

    fn on_drag(&mut self, index: usize, drag: &mut Drag, _tx: &mut Tx) {
        self.focus(index);
        let grid = self.panes[index].grid;
        let [x, y] = drag.window_point();
        // Dragging past an edge scrolls the viewport; the selection stays in viewport cells,
        // shortcut: it does not extend into the scrollback, upgrade with scrollback-aware rows.
        if !self.pane().session.mouse_tracking() && self.pane().selection.is_some() {
            if y < grid[1] {
                self.scroll(1);
            } else if y > grid[1] + grid[3] {
                self.scroll(-1);
            }
        }
        let cell = self.cell_at(index, x, y);
        let tracking = self.pane().session.mouse_tracking();
        if tracking {
            let mods = vt_mods(self.mods);
            self.pane_mut().session.send_mouse(
                ghostty_vt::mouse::Action::Motion,
                Some(ghostty_vt::mouse::Button::Left),
                cell,
                mods,
            );
            return;
        }
        if let Some(sel) = &mut self.pane_mut().selection {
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
            let cell = self.pane().screen.cursor.unwrap_or((0, 0));
            let mods = vt_mods(self.mods);
            self.pane_mut().session.send_mouse(
                ghostty_vt::mouse::Action::Release,
                Some(ghostty_vt::mouse::Button::Left),
                cell,
                mods,
            );
        }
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

    /// The selected cells on row `y`, as a half-open column range.
    fn selection_on(&self, y: u16) -> Option<(u16, u16)> {
        let (start, end) = self.pane().selection?.ordered();
        if y < start.1 || y > end.1 {
            return None;
        }
        let from = if y == start.1 { start.0 } else { 0 };
        let to = if y == end.1 { end.0 + 1 } else { self.cols() };
        Some((from, to.max(from + 1)))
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

fn rgb(color: Color) -> [u8; 3] {
    [
        (color.r * 255.0).round() as u8,
        (color.g * 255.0).round() as u8,
        (color.b * 255.0).round() as u8,
    ]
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

/// One span per run of equal style, splitting the terminal's runs at the selection and cursor.
#[derive(Clone, Copy)]
struct Colors {
    fg: Color,
    bg: Color,
    sel: Color,
    hit: Color,
    hit_current: Color,
}

fn line_spans(line: &Line, y: u16, s: &State, c: Colors) -> Vec<Span> {
    let screen = &s.pane().screen;
    let sel_range = s.selection_on(y);
    let cursor = match (screen.cursor, screen.caret) {
        (Some((x, cy)), Caret::Block) if cy == y && s.blink_on => Some(x),
        _ => None,
    };
    let sel_rgb = rgb(c.sel);
    let hit_rgb = rgb(c.hit);
    let current_rgb = rgb(c.hit_current);
    let current = s.search.as_ref().map(|x| x.current).unwrap_or(0);
    let find = |col: u16| -> Option<bool> {
        s.matches
            .iter()
            .position(|&(row, a, b)| row == y && col >= a && col < b)
            .map(|i| i == current)
    };
    let bg_rgb = rgb(c.bg);
    let cursor_rgb = rgb(color(screen.cursor_color));

    let mut style: Option<RowStyle> = None;
    let mut start = 0u32;
    let mut out = Vec::new();
    let cols = line.offsets.len().saturating_sub(1);
    let mut run = 0;
    for col in 0..cols {
        let cell_start = line.offsets[col];
        while run + 1 < line.runs.len() && line.runs[run].end <= cell_start {
            run += 1;
        }
        let mut st = line.runs.get(run).map(|r| r.style).unwrap_or_default();
        if sel_range.is_some_and(|(a, b)| (col as u16) >= a && (col as u16) < b) {
            st.bg = Some(sel_rgb);
        }
        if let Some(is_current) = find(col as u16) {
            st.bg = Some(if is_current { current_rgb } else { hit_rgb });
        }
        if cursor == Some(col as u16) {
            st.fg = Some(bg_rgb);
            st.bg = Some(cursor_rgb);
        }
        match style {
            Some(last) if last == st => {}
            Some(last) => {
                out.push(span(last, start, cell_start, c.fg));
                style = Some(st);
                start = cell_start;
            }
            None => {
                style = Some(st);
                start = cell_start;
            }
        }
    }
    if let Some(last) = style {
        out.push(span(last, start, line.text.len() as u32, c.fg));
    }
    out
}

fn span(st: RowStyle, start: u32, end: u32, default_fg: Color) -> Span {
    let fg = st.fg.map(color).unwrap_or(default_fg);
    let mut sp = Span::new(start as usize, end as usize).mono().color(fg);
    if let Some(bg) = st.bg {
        sp = sp.bg(color(bg), 0.0);
    }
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

fn tab_bar(s: &State, k: &Kit) -> El {
    let mut bar = row()
        .key("tabs")
        .w_full()
        .h(TAB_H)
        .padding(4.0)
        .gap(4.0)
        .fill(k.c.page);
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
                .fill(if active { k.c.layer_02 } else { k.c.page })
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

/// One pane: its rows in the terminal's colors, its probe, cursor, scrollbar and the
/// wheel catcher that turns wheel events into scrolling.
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
        .fill(colors.bg)
        .on_layout_tx(move |s: &mut State, rect, tx| s.on_grid_layout(index, rect, tx))
        .on_any_press(move |s: &mut State, button, ev, tx| s.on_press(index, button, ev, tx))
        .on_drag(move |s: &mut State, drag, tx| s.on_drag(index, drag, tx))
        .on_drag_end(move |s: &mut State, outcome, tx| s.on_drag_end(index, outcome, tx));

    let wheel = s.wheel.clone();
    // Absolute, so its tall content scrolls inside the grid instead of stretching it.
    let mut vt = col()
        .key(format!("vt-{index}"))
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .scroll(ScrollSpec::default())
        .on_scroll_offset(move |pos: ScrollPos| wheel.set(pos.offset[1]));
    for (y, line) in pane.screen.lines.iter().enumerate() {
        vt = vt.child(
            rich(line.text.clone(), line_spans(line, y as u16, s, colors))
                .key(format!("row-{index}-{y}"))
                .font(font)
                .radius(0.0)
                .h(line_h),
        );
    }
    // Room to scroll: the wheel catcher never moves the terminal itself.
    vt = vt.child(col().key(format!("vt-room-{index}")).w_full().h(2000.0));
    cell = cell.child(vt);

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
    let mut root = col()
        .key("root")
        .w_full()
        .h_full()
        .fill(colors.bg)
        .child(tab_bar(s, &k));

    let mut strip = row().key("panes").w_full().grow(1.0).shrink();
    for index in s.group_panes() {
        strip = strip.child(pane_grid(s, index, &k, colors));
    }
    root = root.child(strip);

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
                .fill(k.c.layer_01)
                .child(
                    text(label)
                        .font(TextStyle::new(12.0, 400.0))
                        .color(k.c.text_base),
                ),
        );
    }
    root
}

fn setup(s: &mut State, waker: Waker) {
    s.waker = Some(waker.clone());
    let shell = s.config.shell();
    if let Err(err) = s.pane_mut().session.start_shell(waker, &shell) {
        eprintln!("kern: could not start the shell: {err}");
    }
}

/// Turns a wheel offset into terminal scrolling, or into wheel mouse events for a program
/// that asked for mouse input, then puts the invisible scroll view back at 0.
fn wheel(s: &mut State, tx: &mut Tx) -> bool {
    let offset = s.wheel.replace(0.0);
    if offset == 0.0 {
        return false;
    }
    let notches = (offset.abs() / s.cell[1]).round().max(1.0) as isize;
    let up = offset < 0.0;
    if s.pane().session.mouse_tracking() {
        let cell = (0, 0);
        let mods = vt_mods(s.mods);
        let button = if up {
            ghostty_vt::mouse::Button::Four
        } else {
            ghostty_vt::mouse::Button::Five
        };
        for _ in 0..notches {
            s.pane_mut().session.send_mouse(
                ghostty_vt::mouse::Action::Press,
                Some(button),
                cell,
                mods,
            );
            s.pane_mut().session.send_mouse(
                ghostty_vt::mouse::Action::Release,
                Some(button),
                cell,
                mods,
            );
        }
    } else {
        s.scroll(if up { notches } else { -notches });
    }
    tx.scroll_to_y("vt", 0.0);
    true
}

fn poll(s: &mut State, t: f64, tx: &mut Tx) -> bool {
    let mut changed = wheel(s, tx);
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
    s.mods = ev.mods;
    if let Key::Modifier { modifier, pressed } = &ev.key {
        match modifier {
            rune::Modifier::SuperLeft | rune::Modifier::SuperRight => s.mods.cmd = *pressed,
            rune::Modifier::AltLeft | rune::Modifier::AltRight => s.mods.alt = *pressed,
            rune::Modifier::ControlLeft | rune::Modifier::ControlRight => s.mods.ctrl = *pressed,
            rune::Modifier::ShiftLeft | rune::Modifier::ShiftRight => s.mods.shift = *pressed,
            _ => {}
        }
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
                s.scroll(s.rows() as isize);
                return true;
            }
            Key::PageDown => {
                s.scroll(-(s.rows() as isize));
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
