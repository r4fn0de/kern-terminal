//! kern: a terminal in Rune, with the VT side done by libghostty-vt.
//!
//! `session` owns the shell's pty and the terminal state, `screen` is the owned copy of what
//! the terminal shows, and this file is the Rune app: one state, one view of it, and the
//! handlers that move keys, scrolls and drags between the two.

mod keymap;
mod screen;
mod session;

use rune::tok::{Family, TextStyle};
use rune::{
    AppSpec, Color, Cx, El, Key, KeyEvent, PointerButton, PointerEvent, Shape, Span, Tx, canvas,
    col, rich, text,
};
use rune_kit::Kit;

use crate::keymap::Keys;
use crate::screen::{Caret, Line, RowStyle, Screen};
use crate::session::Session;

/// Terminal font size in points, and the cell height that goes with it.
const FONT_SIZE: f32 = 13.0;
const CELL_H: f32 = 17.0;
/// Characters in the invisible probe that measures the font's advance.
const PROBE: usize = 64;

#[derive(Clone, Copy)]
struct Selection {
    anchor: (u16, u16),
    head: (u16, u16),
}

pub struct State {
    session: Session,
    keys: Keys,
    screen: Screen,
    /// Measured cell size in points; the width comes from the probe, the height from `CELL_H`.
    cell: [f32; 2],
    /// The grid's rect in window points, from its layout handler.
    grid: [f32; 4],
    selection: Option<Selection>,
    title: String,
    /// Display scale, for the pixel size the pty and terminal are told.
    scale: f32,
}

impl State {
    fn new() -> Self {
        let mut session = Session::new(80, 24).expect("a terminal");
        let screen = session.snapshot();
        State {
            session,
            keys: Keys::new().expect("a key encoder"),
            screen,
            cell: [FONT_SIZE * 0.6, CELL_H],
            grid: [0.0; 4],
            selection: None,
            title: String::from("kern"),
            scale: 2.0,
        }
    }

    fn refresh(&mut self) {
        self.screen = self.session.snapshot();
    }

    /// A new grid size means a new terminal and pty size.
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
        if cols == self.session.cols && rows == self.session.rows {
            return;
        }
        let cell_w = (self.cell[0] * self.scale).round() as u32;
        let cell_h = (self.cell[1] * self.scale).round() as u32;
        self.session.resize(cols, rows, cell_w, cell_h);
        self.refresh();
    }

    /// The pointer in window points, as a terminal cell.
    fn cell_at(&self, x: f32, y: f32) -> (u16, u16) {
        let col = ((x - self.grid[0]) / self.cell[0]).floor().max(0.0) as u16;
        let row = ((y - self.grid[1]) / self.cell[1]).floor().max(0.0) as u16;
        (
            col.min(self.session.cols.saturating_sub(1)),
            row.min(self.session.rows.saturating_sub(1)),
        )
    }

    fn on_press(&mut self, button: PointerButton, ev: PointerEvent, _tx: &mut Tx) {
        if button != PointerButton::Primary {
            return;
        }
        let point = (ev.window_x, ev.window_y);
        let cell = self.cell_at(point.0, point.1);
        self.selection = Some(Selection {
            anchor: cell,
            head: cell,
        });
    }

    fn on_drag(&mut self, drag: &mut rune::Drag, _tx: &mut Tx) {
        if self.selection.is_none() {
            return;
        }
        let [x, y] = drag.window_point();
        let cell = self.cell_at(x, y);
        if let Some(sel) = &mut self.selection {
            sel.head = cell;
        }
    }

    /// The selected cells on row `y`, as a half-open column range.
    fn selection_on(&self, y: u16) -> Option<(u16, u16)> {
        let sel = self.selection?;
        let (start, end) = if (sel.anchor.1, sel.anchor.0) <= (sel.head.1, sel.head.0) {
            (sel.anchor, sel.head)
        } else {
            (sel.head, sel.anchor)
        };
        if y < start.1 || y > end.1 {
            return None;
        }
        let from = if y == start.1 { start.0 } else { 0 };
        let to = if y == end.1 {
            end.0 + 1
        } else {
            self.session.cols
        };
        Some((from, to.max(from + 1)))
    }

    fn selected_text(&self) -> String {
        let Some(sel) = self.selection else {
            return String::new();
        };
        let (start, end) = if (sel.anchor.1, sel.anchor.0) <= (sel.head.1, sel.head.0) {
            (sel.anchor, sel.head)
        } else {
            (sel.head, sel.anchor)
        };
        let mut out = String::new();
        for y in start.1..=end.1 {
            let Some(line) = self.screen.lines.get(y as usize) else {
                continue;
            };
            let from = if y == start.1 { start.0 } else { 0 };
            let to = if y == end.1 {
                end.0 + 1
            } else {
                self.session.cols
            };
            if y > start.1 {
                out.push('\n');
            }
            out.push_str(line.cells_text(from, to));
        }
        out
    }

    fn scroll(&mut self, delta: isize) {
        self.session.scroll(delta);
        self.refresh();
    }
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

/// One span per run of equal style, splitting the terminal's runs at the selection and cursor.
fn line_spans(line: &Line, y: u16, s: &State, fg: Color, bg: Color, sel: Color) -> Vec<Span> {
    let colors = &s.screen;
    let sel_range = s.selection_on(y);
    let cursor = match (colors.cursor, colors.caret) {
        (Some((x, cy)), Caret::Block) if cy == y => Some(x),
        _ => None,
    };
    let sel_rgb = rgb(sel);
    let bg_rgb = rgb(bg);
    let cursor_rgb = rgb(color(colors.cursor_color));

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
        if cursor == Some(col as u16) {
            st.fg = Some(bg_rgb);
            st.bg = Some(cursor_rgb);
        }
        match style {
            Some(last) if last == st => {}
            Some(last) => {
                out.push(span(last, start, cell_start, fg));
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
        out.push(span(last, start, line.text.len() as u32, fg));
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

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let k = Kit::neutral(cx.system_dark());
    let fg = k.c.text_base;
    let bg = k.c.page;
    let sel = k.c.bg_accent;
    let font = TextStyle::new(FONT_SIZE, 400.0)
        .family(Family::SystemMono)
        .lh(CELL_H);

    let mut grid = col()
        .key("grid")
        .w_full()
        .h_full()
        .fill(bg)
        .on_layout_tx(|s: &mut State, rect, tx| s.on_grid_layout(rect, tx))
        .on_any_press(|s: &mut State, button, ev, tx| s.on_press(button, ev, tx))
        .on_drag(|s: &mut State, drag, tx| s.on_drag(drag, tx));

    for (y, line) in s.screen.lines.iter().enumerate() {
        grid = grid.child(
            rich(
                line.text.clone(),
                line_spans(line, y as u16, s, fg, bg, sel),
            )
            .key(format!("row-{y}"))
            .font(font)
            .radius(0.0)
            .h(CELL_H),
        );
    }

    // An invisible row of one repeated glyph: its laid-out width is the font's advance, which
    // is the terminal's cell width.
    grid = grid.child(
        text("M".repeat(PROBE))
            .key("probe")
            .absolute(0.0, 0.0)
            .opacity(0.0)
            .font(font)
            .on_layout_tx(|s: &mut State, rect, tx| {
                if rect[2] > 0.0 {
                    s.cell[0] = rect[2] / PROBE as f32;
                    s.fit();
                    let _ = tx;
                }
            }),
    );

    // A bar or underline cursor is a shape; the block cursor inverts its cell in the text.
    if let Some((x, y)) = s.screen.cursor {
        let [ox, oy, ..] = s.grid;
        let [cw, ch] = s.cell;
        let ink = color(s.screen.cursor_color);
        let shape = match s.screen.caret {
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
    grid
}

fn setup(s: &mut State, waker: rune::Waker) {
    if let Err(err) = s.session.start_shell(waker) {
        eprintln!("kern: could not start the shell: {err}");
    }
}

fn poll(s: &mut State, _t: f64, tx: &mut Tx) -> bool {
    let changed = s.session.drain();
    if changed {
        s.refresh();
    }
    if s.session.title != s.title {
        s.title = s.session.title.clone();
        tx.set_title(s.title.clone());
    }
    changed
}

fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.mods.cmd {
        if ev.is_command('c') {
            let text = s.selected_text();
            if !text.is_empty() {
                tx.copy(text);
            }
            return true;
        }
        if ev.is_command('v') {
            tx.read_clipboard(|s: &mut State, content, _tx| {
                let text = content.text();
                if !text.is_empty() {
                    s.session.write(text.as_bytes());
                }
            });
            return true;
        }
        if ev.is_command('k') {
            s.session.write(b"\x0c");
            return true;
        }
    }
    if ev.mods.shift {
        match ev.key {
            Key::PageUp => {
                s.scroll(s.session.rows as isize);
                return true;
            }
            Key::PageDown => {
                s.scroll(-(s.session.rows as isize));
                return true;
            }
            Key::Home => {
                s.session.scroll_to(0);
                s.refresh();
                return true;
            }
            Key::End => {
                s.session.scroll_to(usize::MAX);
                s.refresh();
                return true;
            }
            _ => {}
        }
    }
    let mut bytes = Vec::new();
    s.keys.encode(ev, s.session.terminal(), &mut bytes);
    if bytes.is_empty() {
        return false;
    }
    s.session.write(&bytes);
    true
}

fn spec() -> AppSpec<State> {
    AppSpec::<State> {
        min_size: Some((320.0, 200.0)),
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
        scenes: &[("demo", |s: &mut State| {
            s.session.feed_demo();
            s.refresh();
        })],
        ..AppSpec::new("kern", (900.0, 560.0), State::new, view)
    }
}

fn main() {
    rune::prewarm_gpu();
    rune::App::new(spec()).run();
}
