//! Recursive split-pane strip and its draggable boundaries.

use rune::{Cursor, El, Phase, Tx, col, el, row};
use rune_kit::Kit;

use crate::pane_layout::{Axis, Layout, SEPARATOR};
use crate::state::State;
use crate::theme::{ChromePalette, Colors};
use crate::ui::pane_card::pane_card;
use crate::ui::terminal::pane_grid;

#[derive(Clone, Copy)]
struct PanePaint<'a> {
    k: &'a Kit,
    colors: Colors,
    pal: ChromePalette,
    dark: bool,
}

fn wrapper(child: El, share: f32) -> El {
    el().w_full()
        .h_full()
        .flex_basis(0.0)
        .grow(share.max(0.001))
        .shrink()
        .min_w(0.0)
        .min_h(0.0)
        .child(child)
}

fn divider(axis: Axis, boundary: usize, index: usize, k: &Kit) -> El {
    let vertical = axis == Axis::Columns;
    let mut hit = el()
        .key(format!("pane-divider-{index}"))
        .center()
        .hit()
        .cursor(if vertical {
            Cursor::ResizeColumn
        } else {
            Cursor::ResizeRow
        })
        .fill(rune::Color::TRANSPARENT)
        .role("separator")
        .role_description_static("pane split")
        .hover(k.c.text_accent.alpha(0.10))
        .press(k.c.text_accent.alpha(0.16))
        .label(if vertical {
            "Resize vertical pane split"
        } else {
            "Resize horizontal pane split"
        })
        .help("Drag to resize panes (double-click to reset)")
        .on_background_press(|_s: &mut State, tx: &mut Tx| tx.live_only())
        .on_drag(move |s: &mut State, drag, tx| match drag.phase {
            Phase::Down | Phase::Up => tx.live_only(),
            Phase::Move => {
                if !s.drag_pane_divider(boundary, drag.window_point()) {
                    tx.live_only();
                }
            }
        })
        .on_drag_end(|_s: &mut State, _outcome, tx: &mut Tx| tx.live_only())
        .on_double_press(move |s: &mut State, tx: &mut Tx| {
            if !s.reset_pane_divider(boundary) {
                tx.live_only();
            }
        });
    hit = if vertical {
        hit.w(SEPARATOR).h_full()
    } else {
        hit.w_full().h(SEPARATOR)
    };
    hit
}

fn build_node(
    s: &State,
    layout: &Layout,
    indexes: &[usize],
    offset: usize,
    paint: PanePaint<'_>,
) -> El {
    match layout {
        Layout::Leaf => pane_card(
            s,
            indexes[offset],
            paint.k,
            paint.colors,
            paint.pal,
            paint.dark,
        ),
        Layout::Split {
            axis,
            ratio,
            first,
            second,
        } => {
            let first_len = first.len();
            let boundary = offset + first_len;
            let second_index = indexes[boundary];
            let first_el = build_node(s, first, indexes, offset, paint);
            let second_el = build_node(s, second, indexes, boundary, paint);
            let mut out = if *axis == Axis::Columns {
                row().w_full().h_full()
            } else {
                col().w_full().h_full()
            };
            out = out
                .key(format!("pane-split-{boundary}"))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .min_h(0.0)
                .child(wrapper(first_el, *ratio))
                .child(divider(*axis, boundary, second_index, paint.k))
                .child(wrapper(second_el, 1.0 - *ratio));
            out
        }
    }
}

/// The active tab's nested panes, or the zoomed pane alone.
pub(crate) fn pane_strip(s: &State, k: &Kit, colors: Colors, pal: ChromePalette, dark: bool) -> El {
    let group = s.active_group();
    let indexes = s.group_local_indexes(group);
    let split = indexes.len() > 1;
    if s.zoomed == Some(s.active) {
        let content = if split {
            pane_card(s, s.active, k, colors, pal, dark)
        } else {
            pane_grid(s, s.active, k, colors)
        };
        return row()
            .key("panes")
            .w_full()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .min_h(0.0)
            .child(content);
    }
    if indexes.len() == 1 {
        return row()
            .key("panes")
            .w_full()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .min_h(0.0)
            .child(pane_grid(s, indexes[0], k, colors));
    }
    let layout = s.layout_for_group(group);
    let paint = PanePaint {
        k,
        colors,
        pal,
        dark,
    };
    row()
        .key("panes")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .min_h(0.0)
        .child(build_node(s, &layout, &indexes, 0, paint))
}
