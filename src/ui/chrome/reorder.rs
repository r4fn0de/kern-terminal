//! In-app drag and drop for reordering tabs and moving panes inside their tab. Drags only
//! ever change visual order (`State::tab_order` and each pane's `slot`); pane processes,
//! indexes, focus and zoom stay exactly where they are.

use rune::{Color, El, Tx, el};

use crate::app::pane_layout::Direction;
use crate::app::state::State;

/// A dragged or targeted entity: a tab group, or a pane by its stable motion id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Item {
    Tab(usize),
    Pane(u64),
}

/// The live insertion hint, in target-local coordinates. Only the matching target renders it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DropHint {
    pub(crate) target: Item,
    pub(crate) rect: [f32; 4],
}

/// Whether a tab drop at `(x, y)` inside a `w`x`h` target lands after it. Sidebar rows use
/// the vertical half, horizontal pills the horizontal one.
fn tab_after(x: f32, y: f32, w: f32, h: f32, vertical: bool, src_before_dst: bool) -> bool {
    let (position, extent) = if vertical { (y, h) } else { (x, w) };
    let half = extent / 2.0;
    if (position - half).abs() < 0.5 {
        // A center release moves past the target in the direction of travel: dropping on a
        // later neighbor still swaps the two tabs.
        return src_before_dst;
    }
    position > half
}

/// The insertion line for a tab hint: a thin accent strip on the edge the drop inserts at.
fn tab_hint_rect(w: f32, h: f32, vertical: bool, after: bool) -> [f32; 4] {
    const LINE: f32 = 2.5;
    if vertical {
        let y = if after { h - LINE } else { 0.0 };
        [2.0, y, (w - 4.0).max(0.0), LINE]
    } else {
        let x = if after { w - LINE } else { 0.0 };
        [x, 3.0, LINE, (h - 6.0).max(0.0)]
    }
}

/// Where a pane drop lands: the middle half swaps the two panes, the outer quarter on the
/// nearest side reparents the dragged pane beside the target along that direction.
fn pane_zone(nx: f32, ny: f32) -> Option<Direction> {
    if (0.25..=0.75).contains(&nx) && (0.25..=0.75).contains(&ny) {
        return None;
    }
    let distances = [
        (nx, Direction::Left),
        (1.0 - nx, Direction::Right),
        (ny, Direction::Up),
        (1.0 - ny, Direction::Down),
    ];
    distances
        .into_iter()
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, direction)| direction)
}

/// The hint rect for a pane drop: a wash over the whole card for a swap, or over the
/// destination half for an edge insert.
fn pane_hint_rect(w: f32, h: f32, zone: Option<Direction>) -> [f32; 4] {
    match zone {
        None => [0.0, 0.0, w, h],
        Some(Direction::Left) => [0.0, 0.0, w / 2.0, h],
        Some(Direction::Right) => [w / 2.0, 0.0, w / 2.0, h],
        Some(Direction::Up) => [0.0, 0.0, w, h / 2.0],
        Some(Direction::Down) => [0.0, h / 2.0, w, h / 2.0],
    }
}

fn src_before_dst(s: &State, src: usize, dst: usize) -> bool {
    // Within one pin section the raw order is the visible order, so no sort or clone is
    // needed on every hover.
    let order = &s.tab_order;
    let at = |group: usize| order.iter().position(|candidate| *candidate == group);
    at(src).zip(at(dst)).is_some_and(|(a, b)| a < b)
}

fn accepts_tab(s: &State, target: usize, from: usize) -> bool {
    s.can_reorder_tab(from, target)
}

/// Can the pane card `target` accept a pane drag? Both panes must live in the active tab,
/// distinct, with no zoom hiding the rest of the layout.
fn accepts_pane(s: &State, target: u64, from: u64) -> bool {
    if from == target || s.zoomed.is_some() {
        return false;
    }
    let group = s.active_group();
    let in_group = |motion: u64| {
        s.panes
            .iter()
            .any(|pane| pane.group == group && pane.motion_id == motion)
    };
    in_group(from) && in_group(target)
}

/// Stores a new hint only when it actually changed, so a steady pointer never repaints.
fn update_hint(s: &mut State, target: Item, next: Option<DropHint>, tx: &mut Tx) {
    let next = next.filter(|hint| hint.target == target);
    if s.drop_hint != next {
        s.drop_hint = next;
        tx.instant();
    } else {
        tx.live_only();
    }
}

fn clear_hint(s: &mut State, target: Item, tx: &mut Tx) {
    // Drops clear the hint before the terminal Leave arrives, so this never overrides the
    // drop animation; a genuine leave for empty space repaints the hint away.
    if s.drop_hint.is_some_and(|hint| hint.target == target) {
        s.drop_hint = None;
        tx.instant();
    } else {
        tx.live_only();
    }
}

/// Drag source + drop target behavior for one tab, in the sidebar (`vertical`) or the
/// horizontal strip. Covers the whole row or pill; child buttons keep their own presses.
pub(crate) fn tab_drag_target(tab: El, group: usize, vertical: bool) -> El {
    let item = Item::Tab(group);
    tab.on_drag_payload(move |s: &State| {
        s.renaming_group
            .is_none()
            .then(|| rune::DragPayload::new(item))
    })
    .drag_threshold(5.0)
    .on_payload_drag_end(|s: &mut State, _, _| s.drop_hint = None)
    .accepts_payload(move |s: &State, payload| {
        payload.downcast_ref::<Item>().is_some_and(
            |dragged| matches!(dragged, Item::Tab(from) if accepts_tab(s, group, *from)),
        )
    })
    .on_payload_hover(move |s: &mut State, hover, tx| {
        if hover.left() {
            clear_hint(s, item, tx);
            return;
        }
        let next = hover.point().and_then(|point| {
            let from = match hover.downcast_ref::<Item>() {
                Some(Item::Tab(from)) => *from,
                _ => return None,
            };
            let before = src_before_dst(s, from, group);
            let after = tab_after(point.x, point.y, point.w, point.h, vertical, before);
            Some(DropHint {
                target: item,
                rect: tab_hint_rect(point.w, point.h, vertical, after),
            })
        });
        update_hint(s, item, next, tx);
    })
    .on_payload_drop_as(move |s: &mut State, from: &Item, point, tx| {
        let Item::Tab(from) = *from else { return };
        let before = src_before_dst(s, from, group);
        let after = tab_after(point.x, point.y, point.w, point.h, vertical, before);
        s.drop_hint = None;
        if s.reorder_tab(from, group, after) {
            tx.animated();
        } else {
            tx.live_only();
        }
    })
}

/// Drag source behavior for a pane's header title. The pane moves within its tab by motion
/// id, so index shifts never redirect a live drag.
pub(crate) fn pane_title_drag(title: El, motion_id: u64) -> El {
    title
        .on_drag_payload(move |s: &State| {
            s.zoomed
                .is_none()
                .then(|| rune::DragPayload::new(Item::Pane(motion_id)))
        })
        .drag_threshold(5.0)
        .on_payload_drag_end(|s: &mut State, _, _| s.drop_hint = None)
}

/// Drop target behavior for a whole pane card. The title stays a drag source; the card only
/// ever accepts drops, so clicking, selecting and resizing are untouched.
pub(crate) fn pane_drop_target(card: El, motion_id: u64) -> El {
    let item = Item::Pane(motion_id);
    card.accepts_payload(move |s: &State, payload| {
        payload.downcast_ref::<Item>().is_some_and(
            |dragged| matches!(dragged, Item::Pane(from) if accepts_pane(s, motion_id, *from)),
        )
    })
    .on_payload_hover(move |s: &mut State, hover, tx| {
        if hover.left() {
            clear_hint(s, item, tx);
            return;
        }
        let next = hover.point().map(|point| {
            let nx = (point.x / point.w.max(1.0)).clamp(0.0, 1.0);
            let ny = (point.y / point.h.max(1.0)).clamp(0.0, 1.0);
            DropHint {
                target: item,
                rect: pane_hint_rect(point.w, point.h, pane_zone(nx, ny)),
            }
        });
        update_hint(s, item, next, tx);
    })
    .on_payload_drop_as(move |s: &mut State, from: &Item, point, tx| {
        let Item::Pane(from) = *from else { return };
        let nx = (point.x / point.w.max(1.0)).clamp(0.0, 1.0);
        let ny = (point.y / point.h.max(1.0)).clamp(0.0, 1.0);
        let edge = pane_zone(nx, ny);
        s.drop_hint = None;
        if s.move_pane(from, motion_id, edge) {
            tx.animated();
        } else {
            tx.live_only();
        }
    })
}

/// The rendered hint for `item`, or `None` when no drag hovers it: an accent insertion line
/// for tabs, a translucent wash with an accent border for panes. Noninteractive and hidden
/// from accessibility so it never changes hit-testing or the tree.
pub(crate) fn hint_overlay(s: &State, item: Item, accent: Color) -> Option<El> {
    let hint = s.drop_hint?;
    if hint.target != item {
        return None;
    }
    let [x, y, w, h] = hint.rect;
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let is_tab = matches!(item, Item::Tab(_));
    let mut overlay = el()
        .key("reorder-hint")
        .absolute(x, y)
        .size(w, h)
        .a11y_hidden()
        .transition(rune::Transition::none());
    overlay = if is_tab {
        overlay.fill(accent).radius(1.5)
    } else {
        overlay
            .fill(accent.alpha(0.14))
            .border(1.5, accent.alpha(0.7))
            .radius(7.0)
    };
    Some(overlay)
}

/// A whole-session drag: the canonical order plus the insertion midpoints of the
/// non-dragged sibling sections, measured once when the drag lifts. Omitting the source
/// keeps the bands independent of its height and of the projected order — a tall card
/// never has to cross its own height to move, and the displayed slot is exactly where
/// the pointer means it: the n-1 midpoints delimit the n destinations.
pub(crate) struct SessionPayload {
    from: String,
    order: Vec<String>,
    midpoints: Vec<f32>,
}

/// The live whole-session drag, projected into the sidebar order but never committed
/// until the drop. `grab_y` is the pointer's offset inside the source header, so the
/// slot follows the card's top rather than the pointer itself.
pub(crate) struct SessionDrag {
    pub(crate) from: String,
    pub(crate) target: String,
    pub(crate) grab_y: f32,
}

impl SessionPayload {
    /// The insertion slot for the card's top edge: the first sibling whose midpoint is
    /// still below it.
    fn target(&self, top: f32) -> &str {
        &self.order[self.midpoints.partition_point(|&mid| top >= mid)]
    }
}

/// Drag source behavior for a session header. The payload snapshots the section bands at
/// the moment the drag lifts; clicks under the threshold still toggle the disclosure.
pub(crate) fn session_drag_source(header: El, name: &str) -> El {
    let source = name.to_owned();
    header
        .on_drag_payload(move |s: &State| {
            let names = s.session_names();
            if names.len() < 2 || s.renaming_group.is_some() || !names.contains(&source) {
                return None;
            }
            let mut top = 0.0;
            let midpoints = names
                .iter()
                .filter(|n| **n != source)
                .map(|n| {
                    let height = crate::ui::chrome::sidebar::session_extent(s, n);
                    let mid = top + height / 2.0;
                    top += height;
                    mid
                })
                .collect();
            Some(rune::DragPayload::new(SessionPayload {
                from: source.clone(),
                order: names,
                midpoints,
            }))
        })
        .drag_threshold(5.0)
        .on_payload_drag_start(|s: &mut State, payload, tx| {
            let Some(session) = payload.downcast_ref::<SessionPayload>() else {
                return;
            };
            s.session_drag = Some(SessionDrag {
                from: session.from.clone(),
                target: session.from.clone(),
                grab_y: tx
                    .active_app_drag()
                    .map_or(0.0, |drag| drag.grab_offset()[1]),
            });
            s.hovered_tab = None;
            tx.instant();
        })
        .on_payload_drag_end(|s: &mut State, _, tx| {
            // A drop clears the drag first; cancel, Escape and outside releases land here
            // with the projection still up, so the placeholder glides back to its order.
            if s.session_drag.take().is_some() {
                tx.motion(rune::tok::motion::SNAPPY);
            }
        })
}

/// Drop target behavior for the whole `sidebar-sessions` column. One fixed target for the
/// list — not the moving headers, which would oscillate as they slide — with local-band hit
/// testing; rows and descendants bubble up to it.
pub(crate) fn session_drop_target(list: El) -> El {
    list.accepts_payload(|s: &State, payload| {
        payload
            .downcast_ref::<SessionPayload>()
            .is_some_and(|p| s.session_drag.as_ref().is_some_and(|d| d.from == p.from))
    })
    .on_payload_hover(|s: &mut State, hover, tx| {
        let Some(session) = hover.downcast_ref::<SessionPayload>() else {
            return;
        };
        let Some(drag) = &mut s.session_drag else {
            return;
        };
        // Off the list (no point) the slot returns to the dragged session's own place.
        let target = match hover.point() {
            Some(point) => session.target(point.y - drag.grab_y),
            None => &session.from,
        };
        if drag.target != target {
            target.clone_into(&mut drag.target);
            tx.motion(rune::tok::motion::SNAPPY);
        } else if hover.over() {
            tx.live_only();
        }
    })
    .on_payload_drop_as(|s: &mut State, p: &SessionPayload, point, tx| {
        // The real release position decides; a stale source or target is a no-op.
        let Some(drag) = s.session_drag.take() else {
            return;
        };
        let target = p.target(point.y - drag.grab_y);
        if s.reorder_session(&p.from, target) {
            tx.motion(rune::tok::motion::SNAPPY);
        }
    })
}
