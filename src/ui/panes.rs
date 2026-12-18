//! Flat split-pane strip and its draggable boundaries.
//!
//! The logical layout remains a binary tree, but every card is a direct child of one stable
//! parent. Rune can then move the whole card through nested row/column changes without a
//! reparenting flight that recentres its terminal contents.

use rune::{Cursor, El, Phase, Transition, Tx, el, row};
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

#[derive(Default)]
struct Placement {
    cards: Vec<(usize, [f32; 4])>,
    dividers: Vec<(Axis, usize, usize, [f32; 4])>,
}

fn first_extent(axis: Axis, first: &Layout, second: &Layout, ratio: f32, extent: f32) -> f32 {
    let first_span = first.span(axis);
    let total_span = first_span + second.span(axis);
    if !ratio.is_finite() || extent <= 0.0 || total_span <= f32::EPSILON {
        return 0.0;
    }
    let available = (extent - SEPARATOR).max(0.0);
    let balanced_ratio = first_span / total_span;
    let raw = if (ratio - balanced_ratio).abs() < 0.0001 {
        // Balanced span ratios reserve the separators inside each subtree too, so leaves at
        // different nesting depths end up the same size rather than losing 6 pt per depth.
        let usable = (extent - SEPARATOR * (total_span - 1.0)).max(0.0);
        usable * first_span / total_span + SEPARATOR * (first_span - 1.0)
    } else {
        // A manually dragged or restored ratio keeps the historical meaning: a fraction of
        // this split's extent after its own separator.
        ratio * available
    };
    raw.clamp(0.0, available)
}

fn place_node(
    layout: &Layout,
    indexes: &[usize],
    offset: usize,
    rect: [f32; 4],
    zoom: Option<usize>,
    out: &mut Placement,
) {
    let leaf_count = layout.len();
    if zoom.is_some_and(|zoomed| zoomed < offset || zoomed >= offset + leaf_count) {
        return;
    }
    match layout {
        Layout::Leaf => {
            if zoom.is_none_or(|zoomed| zoomed == offset)
                && let Some(&index) = indexes.get(offset)
            {
                out.cards.push((index, rect));
            }
        }
        Layout::Split {
            axis,
            ratio,
            first,
            second,
        } => {
            let first_len = first.len();
            let boundary = offset + first_len;
            if let Some(zoomed) = zoom {
                let branch = if zoomed < boundary { first } else { second };
                let branch_offset = if zoomed < boundary { offset } else { boundary };
                place_node(branch, indexes, branch_offset, rect, zoom, out);
                return;
            }

            let extent = if *axis == Axis::Columns {
                rect[2]
            } else {
                rect[3]
            };
            let first_extent = first_extent(*axis, first, second, *ratio, extent);
            let separator_end = first_extent + SEPARATOR;
            let second_extent = (extent - separator_end).max(0.0);
            let (first_rect, divider_rect, second_rect) = if *axis == Axis::Columns {
                (
                    [rect[0], rect[1], first_extent, rect[3]],
                    [rect[0] + first_extent, rect[1], SEPARATOR, rect[3]],
                    [rect[0] + separator_end, rect[1], second_extent, rect[3]],
                )
            } else {
                (
                    [rect[0], rect[1], rect[2], first_extent],
                    [rect[0], rect[1] + first_extent, rect[2], SEPARATOR],
                    [rect[0], rect[1] + separator_end, rect[2], second_extent],
                )
            };
            if let Some(&second_index) = indexes.get(boundary) {
                out.dividers
                    .push((*axis, boundary, second_index, divider_rect));
            }
            place_node(first, indexes, offset, first_rect, zoom, out);
            place_node(second, indexes, boundary, second_rect, zoom, out);
        }
    }
}

fn divider(axis: Axis, boundary: usize, index: usize, rect: [f32; 4], k: &Kit) -> El {
    let vertical = axis == Axis::Columns;
    el().key(format!("pane-divider-{index}"))
        .absolute(rect[0], rect[1])
        .size(rect[2], rect[3])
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
                if s.drag_pane_divider(boundary, drag.window_point()) {
                    tx.instant();
                } else {
                    tx.live_only();
                }
            }
        })
        .on_drag_end(|_s: &mut State, _outcome, tx: &mut Tx| tx.live_only())
        .on_double_press(move |s: &mut State, tx: &mut Tx| {
            if !s.reset_pane_divider(boundary) {
                tx.live_only();
            }
        })
}

fn tab_switch_root(s: &State, root: El) -> El {
    if s.pane_motion_instant.get() {
        root.transition(Transition::none())
    } else {
        root
    }
}

/// The single-pane card inside the same stable strip parent used by split panes.
pub(crate) fn single_pane_strip(s: &State, content: El) -> El {
    tab_switch_root(s, panes_root().child(content))
}

fn panes_root() -> El {
    row()
        .key("panes")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .min_h(0.0)
        .on_layout_tx(|s: &mut State, rect, tx| s.on_pane_area_layout(rect, tx))
}

/// The active tab's nested panes, flattened so nested layout changes move whole cards.
pub(crate) fn pane_strip(s: &State, k: &Kit, colors: Colors, pal: ChromePalette, dark: bool) -> El {
    let group = s.active_group();
    let indexes = s.group_local_indexes(group);
    if indexes.len() == 1 {
        return tab_switch_root(s, panes_root().child(pane_grid(s, indexes[0], k, colors)));
    }

    let layout = s.layout_for_group(group);
    let zoom = (s.zoomed == Some(s.active))
        .then(|| indexes.iter().position(|index| *index == s.active))
        .flatten();
    let [width, height] = s.pane_area;
    let mut placement = Placement::default();
    if width > 0.0 && height > 0.0 {
        place_node(
            &layout,
            &indexes,
            0,
            [0.0, 0.0, width, height],
            zoom,
            &mut placement,
        );
    }

    let paint = PanePaint {
        k,
        colors,
        pal,
        dark,
    };
    let mut root = panes_root();
    for (index, rect) in placement.cards {
        root = root.child(
            pane_card(s, index, paint.k, paint.colors, paint.pal, paint.dark)
                .absolute(rect[0], rect[1])
                .size(rect[2], rect[3]),
        );
    }
    for (axis, boundary, index, rect) in placement.dividers {
        root = root.child(divider(axis, boundary, index, rect, paint.k));
    }
    tab_switch_root(s, root)
}
