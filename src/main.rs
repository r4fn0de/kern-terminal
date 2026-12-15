//! kern: a terminal in Rune, with the VT side done by libghostty-vt.
//!
//! `session` owns a shell's pty and the terminal that interprets it, `screen` is the owned copy
//! of what the terminal shows, and this file is the Rune app: one state (a list of panes with
//! one active), one view of it, and the handlers that move keys, scrolls and drags between the
//! two.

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

use crate::keymap::Keys;
use crate::screen::{Caret, Line, RowStyle, Screen};
use crate::session::Session;

/// Terminal font size in points at zoom 1, and the cell height that goes with it.
const FONT_SIZE: f32 = 13.0;
const CELL_H: f32 = 17.0;
/// Characters in the invisible probe that measures the font's advance.
const PROBE: usize = 64;
/// Height of the tab strip.
const TAB_H: f32 = 30.0;
/// Width of the scrollbar.
const BAR_W: f32 = 6.0;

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
    /// The grid's rect in window points, from its layout handler.
    grid: [f32; 4],
    /// Display scale, for the pixel size the pty and terminal are told.
    scale: f32,
    zoom: f32,
    /// Half-period phase of the cursor blink.
    blink_on: bool,
    /// Modifiers as of the last key event, for clicks that need ⌘.
    mods: Mods,
    /// Where the last press landed, for double-click word selection.
    last_press: (u16, u16),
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
        let mut session = Session::new(80, 24).expect("a terminal");
        let screen = session.snapshot();
        let pane = Pane {
            screen,
            title: String::from("shell"),
            session,
            selection: None,
        };
        State {
            panes: vec![pane],
            active: 0,
            keys: Keys::new().expect("a key encoder"),
            waker: None,
            cell: [FONT_SIZE * 0.6, CELL_H],
            grid: [0.0; 4],
            scale: 2.0,
            zoom: 1.0,
            blink_on: true,
            mods: Mods::default(),
            last_press: (0, 0),
            wheel: Rc::new(Cell::new(0.0)),
            search: None,
            matches: Vec::new(),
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

    fn new_pane(&mut self) {
        let mut session =
            Session::new(self.cols().max(20), self.rows().max(5)).expect("a terminal");
        if let Some(waker) = &self.waker
            && let Err(err) = session.start_shell(waker.clone())
        {
            eprintln!("kern: could not start the shell: {err}");
        }
        let title = session.title.clone();
        let screen = session.snapshot();
        self.panes.push(Pane {
            screen,
            title,
            session,
            selection: None,
        });
        self.active = self.panes.len() - 1;
        self.fit();
    }

    fn close_pane(&mut self) {
        if self.panes.len() == 1 {
            return;
        }
        self.panes.remove(self.active);
        if self.active >= self.panes.len() {
            self.active = self.panes.len() - 1;
        }
        self.fit();
        self.refresh();
    }

    fn select(&mut self, index: usize) {
        if index < self.panes.len() && index != self.active {
            self.active = index;
            self.refresh();
        }
    }

    /// A new grid size means a new terminal and pty size for the active pane.
    fn on_grid_layout(&mut self, rect: [f32; 4], tx: &mut Tx) {
        self.grid = rect;
        self.scale = tx.scale();
        self.fit();
    }

    fn fit(&mut self) {
        let (w, h) = (self.grid[2], self.grid[3]);
        if w <= 0.0 || h <= 0.0 || self.cell[0] <= 0.0 {
            return;
        }
        let cols = (w / self.cell[0]).floor().max(1.0) as u16;
        let rows = (h / self.cell[1]).floor().max(1.0) as u16;
        if cols == self.cols() && rows == self.rows() {
            return;
        }
        let cell_w = (self.cell[0] * self.scale).round() as u32;
        let cell_h = (self.cell[1] * self.scale).round() as u32;
        self.pane_mut().session.resize(cols, rows, cell_w, cell_h);
        self.refresh();
    }

    fn set_zoom(&mut self, zoom: f32) {
        let zoom = (zoom * 10.0).round().clamp(5.0, 30.0) / 10.0;
        if zoom == self.zoom {
            return;
        }
        self.zoom = zoom;
        self.cell[1] = CELL_H * zoom;
        self.fit();
    }

    /// The pointer in window points, as a terminal cell.
    fn cell_at(&self, x: f32, y: f32) -> (u16, u16) {
        let col = ((x - self.grid[0]) / self.cell[0]).floor().max(0.0) as u16;
        let row = ((y - self.grid[1]) / self.cell[1]).floor().max(0.0) as u16;
        (
            col.min(self.cols().saturating_sub(1)),
            row.min(self.rows().saturating_sub(1)),
        )
    }

    fn on_press(&mut self, button: PointerButton, ev: PointerEvent, _tx: &mut Tx) {
        // A press outside the grid (a tab, the scrollbar) is not a terminal click.
        if ev.window_y < self.grid[1] || ev.window_y > self.grid[1] + self.grid[3] {
            return;
        }
        if ev.window_x > self.grid[0] + self.grid[2] - BAR_W * 2.0 {
            return;
        }
        let cell = self.cell_at(ev.window_x, ev.window_y);
        self.last_press = cell;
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
        self.pane_mut().selection = Some(Selection {
            anchor: cell,
            head: cell,
        });
    }

    fn on_drag(&mut self, drag: &mut Drag, _tx: &mut Tx) {
        let [x, y] = drag.window_point();
        let cell = self.cell_at(x, y);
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

    fn on_drag_end(&mut self, _outcome: rune::DragOutcome, _tx: &mut Tx) {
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
    fn select_word(&mut self, _tx: &mut Tx) {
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
    for (i, pane) in s.panes.iter().enumerate() {
        let active = i == s.active;
        bar = bar.child(
            row()
                .key(format!("tab-{i}"))
                .h_full()
                .padding(4.0)
                .radius(6.0)
                .fill(if active { k.c.layer_02 } else { k.c.page })
                .on_press(move |s: &mut State, _tx: &mut Tx| s.select(i))
                .child(
                    text(pane.title.clone())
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
            .on_press(|s: &mut State, _tx: &mut Tx| s.new_pane())
            .child(
                text("+")
                    .font(TextStyle::new(13.0, 500.0))
                    .color(k.c.text_muted),
            ),
    );
    bar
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
    let size = FONT_SIZE * s.zoom;
    let line_h = CELL_H * s.zoom;
    let font = TextStyle::new(size, 400.0)
        .family(Family::SystemMono)
        .lh(line_h);

    let pane = s.pane();
    let mut root = col()
        .key("root")
        .w_full()
        .h_full()
        .fill(colors.bg)
        .child(tab_bar(s, &k));

    let mut grid = col()
        .key("grid")
        .w_full()
        .grow(1.0)
        .shrink()
        .fill(colors.bg)
        .on_layout_tx(|s: &mut State, rect, tx| s.on_grid_layout(rect, tx))
        .on_any_press(|s: &mut State, button, ev, tx| s.on_press(button, ev, tx))
        .on_drag(|s: &mut State, drag, tx| s.on_drag(drag, tx))
        .on_drag_end(|s: &mut State, outcome, tx| s.on_drag_end(outcome, tx))
        .on_double_press(|s: &mut State, tx: &mut Tx| s.select_word(tx));

    let wheel = s.wheel.clone();
    // Absolute, so its tall content scrolls inside the grid instead of stretching it.
    let mut vt = col()
        .key("vt")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .scroll(ScrollSpec::default())
        .on_scroll_offset(move |pos: ScrollPos| wheel.set(pos.offset[1]));
    for (y, line) in pane.screen.lines.iter().enumerate() {
        vt = vt.child(
            rich(line.text.clone(), line_spans(line, y as u16, s, colors))
                .key(format!("row-{y}"))
                .font(font)
                .radius(0.0)
                .h(line_h),
        );
    }
    // Room to scroll: the wheel catcher never moves the terminal itself.
    vt = vt.child(col().key("vt-room").w_full().h(2000.0));
    grid = grid.child(vt);

    // An invisible row of one repeated glyph: its laid-out width is the font's advance, which
    // is the terminal's cell width.
    grid = grid.child(
        text("M".repeat(PROBE))
            .key("probe")
            .absolute(0.0, 0.0)
            .opacity(0.0)
            .font(font)
            .on_layout_tx(|s: &mut State, rect, _tx| {
                if rect[2] > 0.0 {
                    s.cell[0] = rect[2] / PROBE as f32;
                    s.fit();
                }
            }),
    );

    // A bar or underline cursor is a shape; the block cursor inverts its cell in the text.
    if let Some((x, y)) = pane.screen.cursor.filter(|_| s.blink_on) {
        let [ox, oy, ..] = s.grid;
        let [cw, ch] = s.cell;
        let ink = color(pane.screen.cursor_color);
        let shape = match pane.screen.caret {
            Caret::Bar => Some(Shape::new().rect([0.0, 0.0, 2.0, ch], ink)),
            Caret::Underline => Some(Shape::new().rect([0.0, ch - 2.0, cw, 2.0], ink)),
            Caret::Block => None,
        };
        if let Some(shape) = shape {
            grid = grid.child(
                canvas(shape)
                    .key("caret")
                    .absolute(ox + x as f32 * cw, oy + y as f32 * ch)
                    .size(cw, ch),
            );
        }
    }

    // Scrollbar: a thumb over the history, draggable to any row.
    let history = pane.session.history_rows();
    if history > 0 && s.grid[3] > 0.0 {
        let rows = pane.session.rows as usize;
        let total = history + rows;
        let track = s.grid[3];
        let back = pane.session.scrolled_back();
        let thumb = (track * rows as f32 / total as f32).max(24.0);
        let travel = (track - thumb).max(0.0);
        let pos = (total - rows).max(1) as f32;
        let top = travel * ((total - rows - back) as f32 / pos).clamp(0.0, 1.0);
        grid = grid.child(
            col()
                .key("thumb")
                .absolute(s.grid[2] - BAR_W - 2.0, top)
                .size(BAR_W, thumb)
                .radius(BAR_W / 2.0)
                .fill(k.c.text_faint)
                .on_drag(|s: &mut State, drag, _tx| {
                    let [_, y] = drag.window_point();
                    let track = s.grid[3];
                    let rows = s.pane().session.rows as usize;
                    let total = s.pane().session.history_rows() + rows;
                    let thumb = (track * rows as f32 / total as f32).max(24.0);
                    let travel = (track - thumb).max(1.0);
                    let frac = ((y - s.grid[1] - thumb / 2.0) / travel).clamp(0.0, 1.0);
                    let row = (frac * (total - rows) as f32) as usize;
                    s.pane_mut().session.scroll_to(row);
                    s.refresh();
                }),
        );
    }

    root = root.child(grid);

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
                .absolute(12.0, s.grid[1] + s.grid[3] - 34.0)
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
    if let Err(err) = s.pane_mut().session.start_shell(waker) {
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
            Key::Enter => {
                if !s.matches.is_empty() {
                    let current = &mut s.search.as_mut().expect("open").current;
                    *current = (*current + 1) % s.matches.len();
                }
            }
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
                    s.pane_mut().session.write(text.as_bytes());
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
            s.new_pane();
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
            s.select(digit.saturating_sub(1) as usize);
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
