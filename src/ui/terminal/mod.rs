pub(crate) mod app_icon;
pub(crate) mod command_blocks;
pub(crate) mod git_badge;

use std::rc::Rc;

use rune::tok::{Family, TextStyle};
use rune::{Color, El, GridRow, PointerButton, Shape, Span, Tx, canvas, col, el, rich, text};
use rune_kit::Kit;

use crate::app::state::{BAR_W, CELL_H, PROBE, Pane, Selection, State};
use crate::config::theme::{Colors, cell_colors, color, colors_bits};
use crate::terminal::screen::{Caret, Line, RowStyle, UnderlineStyle};

pub(crate) fn selection_cols(
    selection: Option<Selection>,
    cols: u16,
    y: u16,
) -> Option<(u16, u16)> {
    let (start, end) = selection?.ordered();
    if y < start.1 || y > end.1 {
        return None;
    }
    let from = if y == start.1 { start.0 } else { 0 };
    let to = if y == end.1 { end.0 + 1 } else { cols };
    Some((from, to.max(from + 1)))
}

/// The row highlight for either a scrollback-wide command-output selection or the
/// ordinary viewport-cell selection. `viewport_top_cache` is refreshed outside the
/// per-cell paint path.
pub(crate) fn row_selection(pane: &Pane, y: u16) -> Option<(u16, u16)> {
    if pane.block_selection.is_some()
        && let Some((start, end)) = pane.block_selection_rows
    {
        let row = pane.viewport_top_cache + y as usize;
        if row >= start && row < end {
            return Some((0, pane.session.cols));
        }
    }
    selection_cols(pane.selection, pane.session.cols, y)
}

pub(crate) fn style_at(line: &Line, col: usize) -> RowStyle {
    let start = line.offsets[col];
    line.runs
        .iter()
        .find(|run| start < run.end)
        .map(|run| run.style)
        .unwrap_or_default()
}

fn explicit_surface_bg(line: &Line, col: u16) -> Option<[u8; 3]> {
    if col as usize >= line.offsets.len().saturating_sub(1) {
        return None;
    }
    let style = style_at(line, col as usize);
    if style.inverse { style.fg } else { style.bg }
}

/// The TUI's own surface color when it repaints its whole alternate screen, so the chrome
/// padding can continue that color instead of framing the application in the terminal default.
pub(crate) fn tui_surface_bg(pane: &Pane, default_bg: [u8; 3]) -> Option<[u8; 3]> {
    if pane.screen.default_bg != default_bg {
        return Some(pane.screen.default_bg);
    }
    if !pane.session.alt_screen() {
        return None;
    }
    let rows = pane.screen.lines.len() as u16;
    let cols = pane
        .screen
        .lines
        .first()
        .map(|line| line.offsets.len().saturating_sub(1) as u16)
        .unwrap_or(0);
    if rows == 0 || cols == 0 {
        return None;
    }
    let corners = [(0, 0), (cols - 1, 0), (0, rows - 1), (cols - 1, rows - 1)];
    let mut sampled = Vec::with_capacity(4);
    for (x, y) in corners {
        if let Some(bg) = pane
            .screen
            .lines
            .get(y as usize)
            .and_then(|line| explicit_surface_bg(line, x))
        {
            sampled.push(bg);
        }
    }
    sampled
        .iter()
        .copied()
        .find(|candidate| sampled.iter().filter(|bg| *bg == candidate).count() >= 3)
}

pub(crate) fn visual_col(line: &Line, col: usize) -> u16 {
    line.col_starts.get(col).copied().unwrap_or(col as u16)
}

pub(crate) fn cell_paint(
    line: &Line,
    y: u16,
    index: usize,
    col: usize,
    s: &State,
    c: Colors,
) -> (Color, Option<Color>) {
    let pane = &s.panes[index];
    let x = visual_col(line, col);
    let selected = row_selection(pane, y).is_some_and(|(a, b)| x >= a && x < b);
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
}

/// One span per run of equal foreground style. Cell backgrounds paint in the canvas below.
pub(crate) fn line_spans(line: &Line, y: u16, index: usize, s: &State, c: Colors) -> Vec<Span> {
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

pub(crate) fn span(st: RowStyle, fg: Color, start: u32, end: u32) -> Span {
    let mut sp = Span::new(start as usize, end as usize).color(fg);
    if st.bold {
        sp = sp.bold();
    }
    if st.italic {
        sp = sp.italic();
    }
    sp
}

fn private_use(ch: char) -> bool {
    matches!(ch as u32, 0xe000..=0xf8ff | 0xf0000..=0xffffd | 0x100000..=0x10fffd)
}

/// The font for one pinned grid cell. Symbols Nerd Font Mono's glyphs are exactly one em wide,
/// not the text face's ~0.6em, so they scale down to the cell width; single-cell dingbats such
/// as U+2718 come from Menlo, which has them in one cell.
fn cell_font(mut font: TextStyle, glyph: &str, cw: f32, width: u16) -> TextStyle {
    if glyph.chars().next().is_some_and(private_use) {
        font.size = (cw * f32::from(width)).min(font.size);
        font.family = Family::Named("Symbols Nerd Font Mono");
    } else if width == 1
        && glyph.chars().count() == 1
        && glyph
            .chars()
            .next()
            .is_some_and(|c| matches!(c as u32, 0x2700..=0x27bf))
    {
        font.family = Family::Named("Menlo, Apple Symbols");
    }
    font
}

fn block_element(glyph: &str) -> Option<char> {
    let mut chars = glyph.chars();
    match (chars.next(), chars.next()) {
        (Some(ch @ '\u{2580}'..='\u{259f}'), None) => Some(ch),
        _ => None,
    }
}

// Eighths share edges across adjacent cells; font ascenders and leading do not apply.
fn paint_block(mut shape: Shape, ch: char, x: f32, right: f32, height: f32, fg: Color) -> Shape {
    let w = right - x;
    let half = height * 0.5;
    match ch {
        '\u{2580}' => shape.rect([x, 0.0, w, half], fg),
        '\u{2581}'..='\u{2588}' => {
            let top = (0x2588 - ch as u32) as f32 * height / 8.0;
            shape.rect([x, top, w, height - top], fg)
        }
        '\u{2589}'..='\u{258f}' => {
            let width = (0x2590 - ch as u32) as f32 * w / 8.0;
            shape.rect([x, 0.0, width, height], fg)
        }
        '\u{2590}' => shape.rect([x + w * 0.5, 0.0, w * 0.5, height], fg),
        '\u{2591}'..='\u{2593}' => {
            let coverage = (ch as u32 - 0x2590) as f32 * 0.25;
            shape.rect([x, 0.0, w, height], fg.alpha(fg.a * coverage))
        }
        '\u{2594}' => shape.rect([x, 0.0, w, height / 8.0], fg),
        '\u{2595}' => shape.rect([right - w / 8.0, 0.0, w / 8.0, height], fg),
        '\u{2596}'..='\u{259f}' => {
            // Bits in reading order: upper left, upper right, lower left, lower right.
            let mask = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14][ch as usize - 0x2596];
            for i in 0..4 {
                if mask & (1 << i) != 0 {
                    let dx = (i % 2) as f32 * w * 0.5;
                    let dy = (i / 2) as f32 * half;
                    shape = shape.rect([x + dx, dy, w * 0.5, half], fg);
                }
            }
            shape
        }
        _ => shape,
    }
}

/// One row as a fixed-grid base, its spans reindexed to base byte ranges, and the cells that
/// must sit exactly on their columns. Wide glyphs, multi-codepoint cells, symbols and PUA are
/// spaces in the base and draw pinned; narrow alphabetic text stays in the base so it shapes.
#[allow(clippy::type_complexity)]
fn row_parts(
    line: &Line,
    y: u16,
    index: usize,
    s: &State,
    c: Colors,
) -> (String, Vec<Span>, Vec<(u16, u16, String, RowStyle, Color)>) {
    let cols = line.offsets.len().saturating_sub(1);
    let mut base = String::with_capacity(line.text.len());
    let mut spans = Vec::new();
    let mut pins = Vec::new();
    let mut key: Option<SpanKey> = None;
    let mut style = RowStyle::default();
    let mut span_fg = c.fg;
    let mut start = 0u32;
    for col in 0..cols {
        let cell_start = line.offsets[col] as usize;
        let cell_end = line.offsets[col + 1] as usize;
        let glyph = &line.text[cell_start..cell_end];
        let x = visual_col(line, col);
        let width = visual_col(line, col + 1).saturating_sub(x).max(1);
        let st = style_at(line, col);
        let (fg, _) = cell_paint(line, y, index, col, s, c);
        let next = SpanKey {
            fg,
            bold: st.bold,
            italic: st.italic,
        };
        let boundary = base.len() as u32;
        match key {
            Some(last) if last == next => {}
            Some(_) => {
                spans.push(span(style, span_fg, start, boundary));
                key = Some(next);
                style = st;
                span_fg = fg;
                start = boundary;
            }
            None => {
                key = Some(next);
                style = st;
                span_fg = fg;
                start = boundary;
            }
        }
        let pin = width != 1
            || (!glyph.is_ascii()
                && (glyph.chars().count() != 1
                    || glyph.starts_with(|ch: char| !ch.is_alphabetic() || private_use(ch))));
        if pin {
            for _ in 0..width {
                base.push(' ');
            }
            pins.push((x, width, glyph.to_owned(), st, fg));
        } else if glyph.is_empty() {
            base.push(' ');
        } else {
            base.push_str(glyph);
        }
    }
    if key.is_some() {
        spans.push(span(style, span_fg, start, base.len() as u32));
    }
    (base, spans, pins)
}

/// Square cell backgrounds, merged into horizontal runs and painted behind every text row.
pub(crate) fn background_shape(s: &State, index: usize, c: Colors, line_h: f32) -> Shape {
    let pane = &s.panes[index];
    let cw = s.cell[0].max(1.0);
    let mut shape = Shape::new();
    let cwd = pane.session.cwd();
    for (y, line) in pane.screen.lines.iter().enumerate() {
        shape = underline_shape(shape, line, y, index, s, c, cw, line_h);
        if let Some((hover_pane, hover_col, hover_row)) = s.hover_cell
            && hover_pane == index
            && hover_row as usize == y
        {
            let thickness = (line_h * 0.07).clamp(1.0, 2.0);
            for (from, to) in pane.screen.clickable_cols(y as u16, cwd) {
                if hover_col >= from && hover_col < to {
                    shape = shape.rect(
                        [
                            from as f32 * cw,
                            y as f32 * line_h + line_h - 2.0,
                            (to.saturating_sub(from) as f32 * cw).max(1.0),
                            thickness,
                        ],
                        c.fg,
                    );
                }
            }
        }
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

/// Paints every styled underline in one row: straight, double, curly, dotted or dashed, in
/// the cell's underline color when SGR 58 set one.
#[allow(clippy::too_many_arguments)]
fn underline_shape(
    mut shape: Shape,
    line: &Line,
    y: usize,
    index: usize,
    s: &State,
    c: Colors,
    cw: f32,
    line_h: f32,
) -> Shape {
    let cols = line.offsets.len().saturating_sub(1);
    let mut open: Option<(UnderlineStyle, Color, u16, u16)> = None;
    let flush = |shape: Shape, run: (UnderlineStyle, Color, u16, u16)| {
        paint_underline(shape, run, y as f32 * line_h, line_h, cw)
    };
    for col in 0..cols {
        let st = style_at(line, col);
        let x0 = visual_col(line, col);
        let x1 = line
            .col_starts
            .get(col + 1)
            .copied()
            .unwrap_or(x0.saturating_add(1));
        if st.underline == UnderlineStyle::None {
            if let Some(run) = open.take() {
                shape = flush(shape, run);
            }
            continue;
        }
        let (fg, _) = cell_paint(line, y as u16, index, col, s, c);
        let color = st.underline_color.map(color).unwrap_or(fg);
        match open {
            Some((style, open_color, start, end))
                if style == st.underline && open_color == color && end == x0 =>
            {
                open = Some((style, color, start, x1));
            }
            Some(run) => {
                shape = flush(shape, run);
                open = Some((st.underline, color, x0, x1));
            }
            None => open = Some((st.underline, color, x0, x1)),
        }
    }
    if let Some(run) = open.take() {
        shape = flush(shape, run);
    }
    shape
}

fn paint_underline(
    mut shape: Shape,
    (style, color, start, end): (UnderlineStyle, Color, u16, u16),
    top: f32,
    line_h: f32,
    cw: f32,
) -> Shape {
    let x0 = start as f32 * cw;
    let x1 = end as f32 * cw;
    let width = (x1 - x0).max(1.0);
    let thickness = (line_h * 0.07).clamp(1.0, 2.0);
    let base = top + line_h - 2.0;
    match style {
        UnderlineStyle::None => {}
        UnderlineStyle::Single => {
            shape = shape.rect([x0, base, width, thickness], color);
        }
        UnderlineStyle::Double => {
            shape = shape
                .rect([x0, base - 2.0 * thickness, width, thickness], color)
                .rect([x0, base, width, thickness], color);
        }
        UnderlineStyle::Curly => {
            let amplitude = thickness * 1.4;
            let period = (thickness * 5.0).max(5.0);
            let steps = ((width / 2.0).ceil() as usize).max(2);
            let points: Vec<[f32; 2]> = (0..=steps)
                .map(|i| {
                    let x = x0 + width * i as f32 / steps as f32;
                    let phase = (x - x0) / period * std::f32::consts::TAU;
                    [x, base - amplitude * phase.sin()]
                })
                .collect();
            shape = shape.stroke(points, thickness, color);
        }
        UnderlineStyle::Dotted => {
            let step = thickness * 2.5;
            let mut x = x0;
            while x < x1 {
                shape = shape.rect([x, base, thickness, thickness], color);
                x += step;
            }
        }
        UnderlineStyle::Dashed => {
            let dash = thickness * 3.0;
            let gap = thickness * 2.0;
            let mut x = x0;
            while x < x1 {
                let w = dash.min(x1 - x);
                shape = shape.rect([x, base, w, thickness], color);
                x += dash + gap;
            }
        }
    }
    shape
}

pub(crate) fn terminal_line_height(font_size: f32, zoom: f32, line_height: f32) -> f32 {
    CELL_H * zoom * (font_size.clamp(10.0, 24.0) / 13.0) * line_height.clamp(0.8, 2.0)
}

/// The monospace font at the current size, weight and line height. Ligatures stay off so every
/// glyph advances exactly one cell, and the named families fall back to monospace faces that
/// exist on the system when the configured one is missing.
pub(crate) fn font(s: &State) -> TextStyle {
    let family = match s.family {
        Some("JetBrains Mono") => {
            Family::Named("JetBrains Mono, JetBrainsMono Nerd Font Mono, ui-monospace, Menlo")
        }
        Some("SF Mono") => Family::Named("SF Mono, ui-monospace, Menlo"),
        Some(name) => Family::Named(name),
        None => Family::SystemMono,
    };
    TextStyle::new(
        s.config.font_size * s.zoom,
        s.config.font_weight.clamp(100.0, 900.0),
    )
    .family(family)
    .lh(terminal_line_height(
        s.config.font_size,
        s.zoom,
        s.config.line_height,
    ))
    .features("'liga' 0, 'calt' 0, 'dlig' 0")
}

fn image_el(
    index: usize,
    i: usize,
    image: &crate::terminal::screen::ScreenImage,
    cw: f32,
    line_h: f32,
) -> El {
    el().key(format!("img-{index}-{i}"))
        .absolute(image.x * cw, image.y * line_h)
        .size(image.w * cw, image.h * line_h)
        .pixels(&image.pixels)
}

pub(crate) fn visual_cell(line: &Line, x: u16) -> Option<(usize, u16)> {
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
pub(crate) fn pane_grid(s: &State, index: usize, k: &Kit, colors: Colors) -> El {
    let pane = &s.panes[index];
    let font = font(s);
    let line_h = terminal_line_height(s.config.font_size, s.zoom, s.config.line_height);
    let grid = pane.grid;

    let motion_id = pane.motion_id;
    let mut cell = col()
        .key(format!("grid-{index}"))
        .w_full()
        .h_full()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .min_h(0.0)
        .instant_changes()
        .on_layout_tx(move |s: &mut State, rect, tx| s.on_grid_layout(index, motion_id, rect, tx))
        .pointer_buttons([PointerButton::Secondary, PointerButton::Middle])
        .on_any_press(move |s: &mut State, button, ev, tx| s.on_press(index, button, ev, tx))
        .on_pressing_change(move |s: &mut State, pressing, tx| {
            if !pressing {
                s.on_press_up(index, tx);
            }
        })
        .on_drag(move |s: &mut State, drag, tx| s.on_drag(index, drag, tx))
        .on_drag_end(move |s: &mut State, outcome, tx| s.on_drag_end(index, outcome, tx))
        .on_secondary_press_local(move |s: &mut State, ev, tx| {
            s.on_press_up(index, tx);
            if s.panes[index].session.mouse_tracking() {
                return;
            }
            let row = (ev.y / s.cell[1].max(1.0)).floor().max(0.0) as u16;
            if let Some(block_id) =
                crate::ui::terminal::command_blocks::context_block_at(&s.panes[index], row)
            {
                let target = crate::ui::terminal::command_blocks::command_target_id(
                    &s.panes[index],
                    block_id,
                );
                s.open_command_menu(target, ev.window(), tx);
            }
        })
        .on_middle_press(move |s: &mut State, tx: &mut Tx| s.on_press_up(index, tx))
        .on_hover_change(move |s: &mut State, inside, tx| {
            if !inside {
                if s.hover_cell.is_some_and(|(pane, _, _)| pane == index) {
                    s.hover_cell = None;
                    tx.live_only();
                }
                if let Some(pane) = s.panes.get_mut(index) {
                    if pane.hovered_prompt.take().is_none() {
                        tx.live_only();
                    }
                } else {
                    tx.live_only();
                }
            }
        })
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

    let cw = s.cell[0].max(1.0);
    for (i, image) in pane
        .screen
        .images
        .iter()
        .enumerate()
        .filter(|(_, image)| !image.above_text)
    {
        cell = cell.child(image_el(index, i, image, cw, line_h));
    }

    for (y, line) in pane.screen.lines.iter().enumerate() {
        let y16 = y as u16;
        let selection = row_selection(pane, y16);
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
            font,
            cw.to_bits(),
            colors_bits(colors),
        );
        let term_cols = pane.session.cols;
        cell = cell.child(rune::memo(format!("row-{index}-{y}"), version, || {
            if line.text.is_ascii() {
                rich(line.text.clone(), line_spans(line, y16, index, s, colors))
                    .key(format!("row-{index}-{y}"))
                    .nowrap()
                    .font(font)
                    .radius(0.0)
                    .h(line_h)
            } else {
                let (base, spans, pins) = row_parts(line, y16, index, s, colors);
                let mut grid_row = GridRow::new(base, spans, font).byte_order(true);
                let mut blocks = Shape::new();
                for (x, width, glyph, st, fg) in pins {
                    if let Some(ch) = block_element(&glyph) {
                        blocks = paint_block(
                            blocks,
                            ch,
                            f32::from(x) * cw,
                            (f32::from(x) + f32::from(width)) * cw,
                            line_h,
                            fg,
                        );
                        // Rune reconstructs the accessible row from pinned cells, including these blocks.
                        grid_row = grid_row.cell(x, width, glyph, font, fg.alpha(0.0));
                        continue;
                    }
                    let mut pinned = cell_font(font, &glyph, cw, width);
                    if st.bold {
                        pinned.weight = 600.0;
                    }
                    pinned.italic = st.italic;
                    grid_row = grid_row.cell(x, width, glyph, pinned, fg);
                }
                if !blocks.is_empty() {
                    grid_row = grid_row.shape(blocks);
                }
                rune::grid(term_cols, cw, line_h, vec![Rc::new(grid_row)])
                    .key(format!("row-{index}-{y}"))
                    .w_full()
                    .h(line_h)
                    .label(line.text.trim_end().to_owned())
            }
        }));
    }

    for (i, image) in pane
        .screen
        .images
        .iter()
        .enumerate()
        .filter(|(_, image)| image.above_text)
    {
        cell = cell.child(image_el(index, i, image, cw, line_h));
    }

    // An invisible row of repeated glyphs: its laid-out width is the font's advance. Use as
    // many repetitions as this pane can contain so nested narrow panes do not overflow.
    let probe_len = if grid[2] > 2.0 && s.cell[0] > 1.0 {
        ((grid[2] - 2.0) / s.cell[0]).floor() as usize
    } else {
        1
    }
    .clamp(1, PROBE);
    cell = cell.child(
        text("M".repeat(probe_len))
            .key(format!("probe-{index}"))
            .absolute(0.0, 0.0)
            .opacity(0.0)
            .font(font)
            .on_layout_tx(move |s: &mut State, rect, tx| {
                if rect[2] <= 0.0 {
                    tx.live_only();
                    return;
                }
                let next = rect[2] / probe_len as f32;
                if (next - s.cell[0]).abs() < 1e-4 {
                    tx.live_only();
                    return;
                }
                s.cell[0] = next;
                s.fit_all();
            }),
    );

    // Inline history completion sits at the cursor in muted ink; Tab or Right accepts it.
    if index == s.active
        && let Some(suffix) = s.active_suggestion()
        && let Some((x, y)) = pane.screen.cursor
    {
        cell = cell.child(
            text(suffix)
                .key(format!("suggest-{index}"))
                .absolute(x as f32 * cw, y as f32 * line_h)
                .h(line_h)
                .font(font)
                .color(k.c.text_muted.alpha(0.55)),
        );
    }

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
                    let content = if let Some(ch) = block_element(&cell_text) {
                        canvas(paint_block(Shape::new(), ch, 0.0, width, line_h, colors.bg))
                            .size(width, line_h)
                    } else {
                        let caret_font = cell_font(font, &cell_text, cw, width_cells);
                        rich(
                            cell_text,
                            vec![span(st, colors.bg, 0, (end - start) as u32)],
                        )
                        .font(caret_font)
                        .h(line_h)
                    };
                    cell = cell.child(
                        el().key(format!("caret-{index}"))
                            .absolute(x as f32 * cw, y as f32 * line_h)
                            .size(width, line_h)
                            .fill(ink)
                            .clip_x()
                            .live_opacity(&s.caret_opacity)
                            .child(content),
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

    crate::ui::terminal::command_blocks::decorate(cell, s, index, k, line_h)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::scenes::{PI_CONTEXT, PI_EXTENSIONS, PI_FOOTER, PI_MODEL};
    use crate::config::theme::terminal_colors;

    fn footer_state() -> State {
        let mut s = State::new();
        s.panes[0].session.resize(200, 50, 8, 17);
        let footer = format!(
            "{PI_FOOTER}{}{PI_CONTEXT}\r\n{PI_MODEL}\r\n{PI_EXTENSIONS}\r\n",
            " ".repeat(24)
        );
        s.panes[0].session.feed(footer.as_bytes());
        s.refresh();
        s
    }

    fn colors() -> Colors {
        terminal_colors(&rune_kit::Kit::neutral(true), true)
    }

    fn pin<'a>(
        pins: &'a [(u16, u16, String, RowStyle, Color)],
        glyph: &str,
    ) -> Option<&'a (u16, u16, String, RowStyle, Color)> {
        pins.iter().find(|pin| pin.2 == glyph)
    }

    #[test]
    fn block_elements_meet_cell_edges_at_fractional_sizes() {
        let fg = Color::WHITE;
        let draw = |ch| paint_block(Shape::new(), ch, 7.5, 15.0, 17.0, fg);
        for (ch, rect) in [
            ('\u{2580}', [7.5, 0.0, 7.5, 8.5]),
            ('\u{2584}', [7.5, 8.5, 7.5, 8.5]),
            ('\u{2588}', [7.5, 0.0, 7.5, 17.0]),
            ('\u{258f}', [7.5, 0.0, 0.9375, 17.0]),
            ('\u{2595}', [14.0625, 0.0, 0.9375, 17.0]),
        ] {
            assert_eq!(draw(ch).ops, Shape::new().rect(rect, fg).ops, "{ch}");
        }
        assert_eq!(
            draw('\u{259a}').ops,
            Shape::new()
                .rect([7.5, 0.0, 3.75, 8.5], fg)
                .rect([11.25, 8.5, 3.75, 8.5], fg)
                .ops
        );
        assert_eq!(
            draw('\u{2592}').ops,
            Shape::new().rect([7.5, 0.0, 7.5, 17.0], fg.alpha(0.5)).ops
        );
        assert_eq!(block_element("\u{2580}\u{301}"), None);
        assert_eq!(block_element("\u{2500}"), None);
    }

    #[test]
    fn pi_footer_pins_icons_on_their_visual_columns() {
        let s = footer_state();
        let line = &s.panes[0].screen.lines[0];
        let (base, _, pins) = row_parts(line, 0, 0, &s, colors());

        assert_eq!(
            pin(&pins, "\u{f07c}").map(|pin| (pin.0, pin.1)),
            Some((0, 1)),
            "first icon pins at column 0: {pins:?}"
        );
        assert_eq!(
            pin(&pins, "\u{f418}").map(|pin| (pin.0, pin.1)),
            Some((46, 1)),
            "git branch icon at column 46"
        );
        assert_eq!(base.find("main ["), Some(48), "base: {base:?}");
        assert_eq!(
            pin(&pins, "\u{2718}").map(|pin| (pin.0, pin.1)),
            Some((54, 1)),
            "dirty marker immediately follows main ["
        );
        assert_eq!(
            base.as_bytes()[54],
            b' ',
            "pinned cell is a space in the base"
        );
        assert_eq!(base.find("!1"), Some(57), "base: {base:?}");
        assert_eq!(
            pin(&pins, "\u{f0c9}").map(|pin| (pin.0, pin.1)),
            Some((127, 1)),
            "context icon keeps its visual column"
        );
        assert_eq!(
            pin(&pins, "\u{2588}").map(|pin| (pin.0, pin.1)),
            Some((130, 1))
        );
        assert_eq!(
            pin(&pins, "\u{2591}").map(|pin| (pin.0, pin.1)),
            Some((132, 1))
        );
    }

    #[test]
    fn pi_footer_base_spans_are_valid_and_never_mono() {
        let s = footer_state();
        for (y, line) in s.panes[0].screen.lines.iter().take(3).enumerate() {
            let (base, spans, _) = row_parts(line, y as u16, 0, &s, colors());
            let mut previous = 0;
            for sp in &spans {
                assert!(sp.start <= sp.end, "inverted span {sp:?}");
                assert!(sp.end as usize <= base.len(), "span past base end: {sp:?}");
                assert!(base.is_char_boundary(sp.start as usize));
                assert!(base.is_char_boundary(sp.end as usize));
                assert!(sp.start >= previous, "overlapping spans at {sp:?}");
                assert!(!sp.mono, "spans must not override the row font");
                previous = sp.start;
            }
        }
    }

    #[test]
    fn grid_cells_reconstruct_mixed_width_rows() {
        let mut s = State::new();
        s.panes[0].session.resize(80, 24, 8, 17);
        // Narrow ASCII, wide CJK, a combined accent in one cell, then PUA.
        s.panes[0]
            .session
            .feed("ab\u{4e2d}\u{6587}e\u{301}\u{f418}xy\r\n".as_bytes());
        s.refresh();
        let line = &s.panes[0].screen.lines[0];
        let (base, _, pins) = row_parts(line, 0, 0, &s, colors());

        assert_eq!(
            pin(&pins, "\u{4e2d}").map(|pin| (pin.0, pin.1)),
            Some((2, 2)),
            "wide CJK pins two columns: {pins:?}"
        );
        assert_eq!(
            pin(&pins, "\u{6587}").map(|pin| (pin.0, pin.1)),
            Some((4, 2))
        );
        assert_eq!(
            pin(&pins, "e\u{301}").map(|pin| (pin.0, pin.1)),
            Some((6, 1)),
            "the combined grapheme is one pinned cell"
        );
        assert_eq!(
            pin(&pins, "\u{f418}").map(|pin| (pin.0, pin.1)),
            Some((7, 1))
        );
        assert_eq!(&base[..2], "ab");
        assert_eq!(
            &base[8..10],
            "xy",
            "narrow tail stays in the base: {base:?}"
        );

        // Walking the visual columns and preferring pinned glyphs rebuilds the row text.
        let mut rebuilt = String::new();
        let mut x = 0u16;
        while (x as usize) < base.chars().count() {
            if let Some(pin) = pins.iter().find(|pin| pin.0 == x) {
                rebuilt.push_str(&pin.2);
                x += pin.1;
            } else {
                rebuilt.push(base.chars().nth(x as usize).unwrap());
                x += 1;
            }
        }
        assert_eq!(rebuilt.trim_end(), "ab\u{4e2d}\u{6587}e\u{301}\u{f418}xy");
    }

    #[test]
    fn selection_keeps_pinned_cells_and_foregrounds() {
        let mut s = footer_state();
        s.panes[0].selection = Some(crate::app::state::Selection {
            anchor: (0, 0),
            head: (60, 0),
        });
        let (_, _, selected) = row_parts(&s.panes[0].screen.lines[0], 0, 0, &s, colors());
        s.panes[0].selection = None;
        let (_, _, plain) = row_parts(&s.panes[0].screen.lines[0], 0, 0, &s, colors());
        assert_eq!(
            selected
                .iter()
                .map(|pin| (pin.0, pin.1, pin.2.clone(), pin.4))
                .collect::<Vec<_>>(),
            plain
                .iter()
                .map(|pin| (pin.0, pin.1, pin.2.clone(), pin.4))
                .collect::<Vec<_>>(),
            "selection paints backgrounds only; pinned glyphs and ink stay"
        );
    }

    #[test]
    fn font_families_fall_back_and_disable_ligatures() {
        let mut s = State::new();
        assert_eq!(font(&s).family, Family::SystemMono);
        assert_eq!(font(&s).features, "'liga' 0, 'calt' 0, 'dlig' 0");
        s.family = Some("JetBrains Mono");
        assert_eq!(
            font(&s).family,
            Family::Named("JetBrains Mono, JetBrainsMono Nerd Font Mono, ui-monospace, Menlo")
        );
        s.family = Some("SF Mono");
        assert_eq!(
            font(&s).family,
            Family::Named("SF Mono, ui-monospace, Menlo")
        );
        s.family = Some("Menlo");
        assert_eq!(font(&s).family, Family::Named("Menlo"));
    }

    #[test]
    fn cell_font_scales_nerd_font_glyphs_to_the_cell() {
        let s = State::new();
        let font = font(&s);
        let nerd = cell_font(font, "\u{f418}", 8.0, 1);
        assert_eq!(nerd.family, Family::Named("Symbols Nerd Font Mono"));
        assert_eq!(nerd.size, 8.0, "one em fits the one-cell width");
        let wide = cell_font(font, "\u{f418}", 8.0, 2);
        assert_eq!(wide.size, font.size.min(16.0));
        let check = cell_font(font, "\u{2718}", 8.0, 1);
        assert_eq!(check.family, Family::Named("Menlo, Apple Symbols"));
        assert_eq!(check.size, font.size, "dingbats keep the text size");
        let plain = cell_font(font, "a", 8.0, 1);
        assert_eq!(plain, font);
    }
}
