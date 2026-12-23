//! Binary split trees for the panes inside one tab.
//!
//! Leaves carry no identity: their ordinal is their position among the group's panes. That
//! keeps the tree small while insertion and removal rewrite the same order the UI traverses.

use serde::{Deserialize, Serialize};

use crate::app::state::State;

/// The transparent gap shared by neighboring pane cards and their drag target.
pub(crate) const SEPARATOR: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Axis {
    Columns,
    Rows,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Direction {
    Left,
    Right,
    Up,
    Down,
}

impl Direction {
    pub(crate) fn axis(self) -> Axis {
        match self {
            Self::Left | Self::Right => Axis::Columns,
            Self::Up | Self::Down => Axis::Rows,
        }
    }

    fn grow_delta(self) -> f32 {
        match self {
            Self::Left | Self::Up => -0.12,
            Self::Right | Self::Down => 0.12,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) enum Layout {
    #[default]
    Leaf,
    Split {
        axis: Axis,
        ratio: f32,
        first: Box<Layout>,
        second: Box<Layout>,
    },
}

fn span(node: &Layout, axis: Axis) -> f32 {
    match node {
        Layout::Leaf => 1.0,
        Layout::Split {
            axis: node_axis,
            first,
            second,
            ..
        } if *node_axis == axis => span(first, axis) + span(second, axis),
        Layout::Split { first, second, .. } => span(first, axis).max(span(second, axis)),
    }
}

fn ratio_bounds(axis: Axis, first: &Layout, second: &Layout) -> (f32, f32) {
    // Keep every leaf large enough to remain usable. The limit is expressed per unit of
    // same-axis span so nested splits do not collapse their descendants to zero.
    const MIN_LEAF_SHARE: f32 = 0.08;
    let first_span = span(first, axis);
    let second_span = span(second, axis);
    let total = first_span + second_span;
    if total <= f32::EPSILON {
        return (0.08, 0.92);
    }
    let min = MIN_LEAF_SHARE * first_span;
    let max = 1.0 - MIN_LEAF_SHARE * second_span;
    if min < max { (min, max) } else { (0.08, 0.92) }
}

fn clamp_split_ratio(axis: Axis, first: &Layout, second: &Layout, ratio: f32) -> f32 {
    let (min, max) = ratio_bounds(axis, first, second);
    ratio.clamp(min, max)
}

fn remove_rec(node: &mut Layout, ordinal: &mut usize) -> bool {
    match node {
        Layout::Leaf => *ordinal == 0,
        Layout::Split { first, second, .. } => {
            let first_len = first.len();
            let remove_first = *ordinal < first_len;
            let removed = if remove_first {
                remove_rec(first, ordinal)
            } else {
                *ordinal -= first_len;
                remove_rec(second, ordinal)
            };
            if removed {
                let sibling = if remove_first { second } else { first };
                let replacement = std::mem::take(sibling);
                *node = *replacement;
                false
            } else {
                false
            }
        }
    }
}

fn resize_rec(node: &mut Layout, ordinal: usize, axis: Axis, delta: f32) -> bool {
    let Layout::Split {
        axis: node_axis,
        ratio,
        first,
        second,
    } = node
    else {
        return false;
    };
    let first_len = first.len();
    let in_first = ordinal < first_len;
    let child_ordinal = if in_first {
        ordinal
    } else {
        ordinal - first_len
    };
    if resize_rec(
        if in_first { first } else { second },
        child_ordinal,
        axis,
        delta,
    ) {
        return true;
    }
    if *node_axis != axis {
        return false;
    }
    let sign = if in_first { 1.0 } else { -1.0 };
    *ratio = clamp_split_ratio(axis, first, second, *ratio + delta * sign);
    true
}

fn entirely_axis(node: &Layout, axis: Axis) -> bool {
    match node {
        Layout::Leaf => true,
        Layout::Split {
            axis: node_axis,
            first,
            second,
            ..
        } => *node_axis == axis && entirely_axis(first, axis) && entirely_axis(second, axis),
    }
}

/// Scales the target leaf by `factor` and renormalizes each ancestor split. The returned
/// factor is the relative size change of the whole subtree before clamping.
fn adjust_weighted_rec(node: &mut Layout, ordinal: usize, factor: f32) -> Option<f32> {
    match node {
        Layout::Leaf if ordinal == 0 => Some(factor),
        Layout::Leaf => None,
        Layout::Split {
            axis,
            ratio,
            first,
            second,
        } => {
            let first_len = first.len();
            if ordinal < first_len {
                let child = adjust_weighted_rec(first, ordinal, factor)?;
                let total = *ratio * child + (1.0 - *ratio);
                if total.is_finite() && total > f32::EPSILON {
                    *ratio = clamp_split_ratio(*axis, first, second, *ratio * child / total);
                }
                Some(total)
            } else {
                let child = adjust_weighted_rec(second, ordinal - first_len, factor)?;
                let total = *ratio + (1.0 - *ratio) * child;
                if total.is_finite() && total > f32::EPSILON {
                    *ratio = clamp_split_ratio(*axis, first, second, *ratio / total);
                }
                Some(total)
            }
        }
    }
}

fn balance_rec(node: &mut Layout) {
    let Layout::Split {
        axis,
        ratio,
        first,
        second,
    } = node
    else {
        return;
    };
    balance_rec(first);
    balance_rec(second);
    let first_span = span(first, *axis);
    let total = first_span + span(second, *axis);
    if total > f32::EPSILON {
        *ratio = clamp_split_ratio(*axis, first, second, first_span / total);
    }
}

fn legacy_range(weights: &[f32]) -> Layout {
    if weights.len() <= 1 {
        return Layout::Leaf;
    }
    let middle = weights.len() / 2;
    let first_weight: f32 = weights[..middle].iter().sum();
    let total: f32 = weights.iter().sum();
    let first = Box::new(legacy_range(&weights[..middle]));
    let second = Box::new(legacy_range(&weights[middle..]));
    let mut ratio = if total > f32::EPSILON {
        first_weight / total
    } else {
        0.5
    };
    ratio = clamp_split_ratio(Axis::Columns, &first, &second, ratio);
    Layout::Split {
        axis: Axis::Columns,
        ratio,
        first,
        second,
    }
}

fn valid_rec(node: &Layout, leaves: &mut usize) -> bool {
    match node {
        Layout::Leaf => {
            *leaves += 1;
            true
        }
        Layout::Split {
            ratio,
            first,
            second,
            ..
        } => {
            ratio.is_finite()
                && *ratio > 0.0
                && *ratio < 1.0
                && valid_rec(first, leaves)
                && valid_rec(second, leaves)
        }
    }
}

fn boundary_info_rec(
    node: &Layout,
    offset: usize,
    boundary: usize,
) -> Option<(Axis, usize, usize)> {
    let Layout::Split {
        axis,
        first,
        second,
        ..
    } = node
    else {
        return None;
    };
    let first_len = first.len();
    let own = offset + first_len;
    if own == boundary {
        return Some((*axis, offset, offset + first_len + second.len()));
    }
    boundary_info_rec(first, offset, boundary).or_else(|| boundary_info_rec(second, own, boundary))
}

fn set_ratio_rec(node: &mut Layout, offset: usize, boundary: usize, ratio: f32) -> bool {
    let Layout::Split {
        axis,
        ratio: current,
        first,
        second,
    } = node
    else {
        return false;
    };
    let first_len = first.len();
    let own = offset + first_len;
    if own == boundary {
        *current = clamp_split_ratio(*axis, first, second, ratio);
        return true;
    }
    set_ratio_rec(first, offset, boundary, ratio) || set_ratio_rec(second, own, boundary, ratio)
}

impl Layout {
    /// The number of leaf slots this subtree spans along `axis`, accounting for nested gaps.
    pub(crate) fn span(&self, axis: Axis) -> f32 {
        span(self, axis)
    }

    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Leaf => 1,
            Self::Split { first, second, .. } => first.len() + second.len(),
        }
    }

    /// Replaces the leaf at `ordinal` with a half-and-half split whose second leaf is new.
    pub(crate) fn split(&mut self, ordinal: usize, axis: Axis) -> bool {
        match self {
            Self::Leaf if ordinal == 0 => {
                *self = Self::Split {
                    axis,
                    ratio: 0.5,
                    first: Box::new(Self::Leaf),
                    second: Box::new(Self::Leaf),
                };
                true
            }
            Self::Leaf => false,
            Self::Split { first, second, .. } => {
                let first_len = first.len();
                if ordinal < first_len {
                    first.split(ordinal, axis)
                } else {
                    second.split(ordinal - first_len, axis)
                }
            }
        }
    }

    /// Removes the leaf at `ordinal`, collapsing its parent into the sibling subtree.
    pub(crate) fn remove(&mut self, ordinal: usize) -> bool {
        if ordinal >= self.len() {
            return false;
        }
        let mut ordinal = ordinal;
        remove_rec(self, &mut ordinal);
        true
    }

    pub(crate) fn balance(&mut self) {
        balance_rec(self);
    }

    /// Converts legacy flat column weights into a balanced-depth tree preserving their sums.
    pub(crate) fn legacy(weights: &[f32]) -> Layout {
        legacy_range(weights)
    }

    pub(crate) fn valid(&self, count: usize) -> bool {
        let mut leaves = 0;
        valid_rec(self, &mut leaves) && leaves == count
    }

    /// The split starting its second subtree at leaf boundary `boundary`, plus the whole
    /// subtree's half-open leaf range.
    pub(crate) fn boundary_info(&self, boundary: usize) -> Option<(Axis, usize, usize)> {
        boundary_info_rec(self, 0, boundary)
    }

    pub(crate) fn set_ratio(&mut self, boundary: usize, ratio: f32) -> bool {
        ratio.is_finite() && set_ratio_rec(self, 0, boundary, ratio)
    }

    /// Resizes the nearest ancestor of `ordinal` whose split axis matches. Positive `delta`
    /// grows the target leaf along that axis.
    pub(crate) fn resize_leaf(&mut self, ordinal: usize, axis: Axis, delta: f32) -> bool {
        delta.is_finite() && resize_rec(self, ordinal, axis, delta)
    }
}

impl State {
    /// A tab's pane indexes in visual (slot) order — the order the split tree's leaf
    /// ordinals refer to.
    pub(crate) fn group_local_indexes(&self, group: usize) -> Vec<usize> {
        let mut indexes: Vec<usize> = self
            .panes
            .iter()
            .enumerate()
            .filter_map(|(index, pane)| (pane.group == group).then_some(index))
            .collect();
        indexes.sort_by_key(|index| self.panes[*index].slot);
        indexes
    }

    pub(crate) fn group_ordinal(&self, index: usize) -> Option<usize> {
        self.panes.get(index).map(|pane| pane.slot)
    }

    pub(crate) fn layout_for_group(&self, group: usize) -> Layout {
        let count = self.group_local_indexes(group).len();
        self.layouts
            .get(&group)
            .filter(|layout| layout.valid(count))
            .cloned()
            .unwrap_or_else(|| {
                let weights: Vec<f32> = self
                    .group_local_indexes(group)
                    .iter()
                    .map(|index| self.panes[*index].weight)
                    .collect();
                Layout::legacy(&weights)
            })
    }

    fn materialize_layout(&mut self, group: usize) -> Option<&mut Layout> {
        let count = self.group_local_indexes(group).len();
        if count <= 1 {
            self.layouts.remove(&group);
            return None;
        }
        if !self
            .layouts
            .get(&group)
            .is_some_and(|layout| layout.valid(count))
        {
            let weights: Vec<f32> = self
                .group_local_indexes(group)
                .iter()
                .map(|index| self.panes[*index].weight)
                .collect();
            self.layouts.insert(group, Layout::legacy(&weights));
        }
        self.layouts.get_mut(&group)
    }

    pub(crate) fn split_focused(&mut self, axis: Axis) {
        let group = self.active_group();
        let cwd = self
            .panes
            .get(self.active)
            .and_then(|pane| pane.session.cwd())
            .map(str::to_owned);
        self.open_pane_axis(group, cwd.as_deref(), axis);
    }

    /// Directional focus over actual laid-out pane rectangles. Overlapping orthogonally is
    /// required; facing-edge distance wins, then perpendicular centre distance.
    pub(crate) fn focus_direction(&mut self, direction: Direction) -> bool {
        if self.zoomed.is_some() {
            return false;
        }
        let group = self.active_group();
        let indexes = self.group_local_indexes(group);
        if indexes.len() < 2 {
            return false;
        }
        let [ax, ay, aw, ah] = self.panes[self.active].grid;
        if aw <= 0.0 || ah <= 0.0 {
            return false;
        }
        let (ar, ab, acx, acy) = (ax + aw, ay + ah, ax + aw / 2.0, ay + ah / 2.0);
        let overlap = |a0: f32, a1: f32, b0: f32, b1: f32| a1.min(b1) - a0.max(b0) > 0.5;
        let mut best: Option<(f32, f32, usize)> = None;
        for index in indexes {
            if index == self.active {
                continue;
            }
            let [x, y, w, h] = self.panes[index].grid;
            if w <= 0.0 || h <= 0.0 {
                continue;
            }
            let (right, bottom, cx, cy) = (x + w, y + h, x + w / 2.0, y + h / 2.0);
            let (facing, perpendicular, orthogonal) = match direction {
                Direction::Left => (ax - right, (cy - acy).abs(), overlap(ay, ab, y, bottom)),
                Direction::Right => (x - ar, (cy - acy).abs(), overlap(ay, ab, y, bottom)),
                Direction::Up => (ay - bottom, (cx - acx).abs(), overlap(ax, ar, x, right)),
                Direction::Down => (y - ab, (cx - acx).abs(), overlap(ax, ar, x, right)),
            };
            if !orthogonal || facing < -0.5 {
                continue;
            }
            let candidate = (facing.max(0.0), perpendicular, index);
            if best.is_none_or(|old| {
                candidate.0 < old.0 - 0.01
                    || ((candidate.0 - old.0).abs() <= 0.01 && candidate.1 < old.1)
            }) {
                best = Some(candidate);
            }
        }
        if let Some((_, _, index)) = best {
            self.focus(index);
            true
        } else {
            false
        }
    }

    pub(crate) fn resize_direction(&mut self, direction: Direction) -> bool {
        if self.zoomed.is_some() {
            return false;
        }
        let group = self.active_group();
        let Some(ordinal) = self.group_ordinal(self.active) else {
            return false;
        };
        let Some(layout) = self.materialize_layout(group) else {
            return false;
        };
        layout.resize_leaf(ordinal, direction.axis(), direction.grow_delta())
    }

    pub(crate) fn resize_tree_pane(&mut self, index: usize, old_weight: f32, new_weight: f32) {
        if !old_weight.is_finite()
            || !new_weight.is_finite()
            || old_weight <= 0.0
            || new_weight <= 0.0
        {
            return;
        }
        let Some(group) = self.panes.get(index).map(|pane| pane.group) else {
            return;
        };
        let Some(ordinal) = self.group_ordinal(index) else {
            return;
        };
        let Some(layout) = self.materialize_layout(group) else {
            return;
        };
        if entirely_axis(layout, Axis::Columns) {
            adjust_weighted_rec(layout, ordinal, new_weight / old_weight);
        } else {
            let delta = (new_weight - old_weight) / (2.0 * (new_weight + old_weight));
            if !layout.resize_leaf(ordinal, Axis::Columns, delta) {
                layout.resize_leaf(ordinal, Axis::Rows, delta);
            }
        }
    }

    pub(crate) fn drag_pane_divider(&mut self, boundary: usize, point: [f32; 2]) -> bool {
        let group = self.active_group();
        let indexes = self.group_local_indexes(group);
        let layout = self.layout_for_group(group);
        let Some((axis, start, end)) = layout.boundary_info(boundary) else {
            return false;
        };
        let mut outer = [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ];
        for ordinal in start..end {
            let Some(index) = indexes.get(ordinal).copied() else {
                return false;
            };
            let [x, y, w, h] = self.panes[index].card_rect;
            if w <= 0.0 || h <= 0.0 {
                return false;
            }
            outer[0] = outer[0].min(x);
            outer[1] = outer[1].min(y);
            outer[2] = outer[2].max(x + w);
            outer[3] = outer[3].max(y + h);
        }
        let (position, origin, extent) = match axis {
            Axis::Columns => (point[0], outer[0], outer[2] - outer[0]),
            Axis::Rows => (point[1], outer[1], outer[3] - outer[1]),
        };
        if extent <= SEPARATOR + 2.0 {
            return false;
        }
        let ratio = ((position - SEPARATOR / 2.0 - origin) / (extent - SEPARATOR)).clamp(0.0, 1.0);
        self.materialize_layout(group)
            .is_some_and(|layout| layout.set_ratio(boundary, ratio))
    }

    pub(crate) fn reset_pane_divider(&mut self, boundary: usize) -> bool {
        let group = self.active_group();
        self.materialize_layout(group)
            .is_some_and(|layout| layout.set_ratio(boundary, 0.5))
    }

    /// Moves a pane within its tab by drag. `edge` `None` swaps the two panes' positions
    /// without touching the split tree; an edge reparents the dragged leaf beside the target
    /// along that direction. Physical pane indexes, processes, focus and zoom never change.
    pub(crate) fn move_pane(&mut self, from: u64, target: u64, edge: Option<Direction>) -> bool {
        if self.zoomed.is_some() {
            return false;
        }
        let group = self.active_group();
        let mut order = self.group_local_indexes(group);
        let motion = |index: usize| self.panes[index].motion_id;
        let Some(src) = order.iter().position(|index| motion(*index) == from) else {
            return false;
        };
        let Some(dst) = order.iter().position(|index| motion(*index) == target) else {
            return false;
        };
        if src == dst {
            return false;
        }
        match edge {
            None => {
                order.swap(src, dst);
            }
            Some(direction) => {
                let mut tree = self.layout_for_group(group);
                let at = dst - usize::from(src < dst);
                if !tree.remove(src)
                    || !tree.split(at, direction.axis())
                    || !tree.valid(order.len())
                {
                    return false;
                }
                let item = order.remove(src);
                order.insert(
                    at + usize::from(matches!(direction, Direction::Right | Direction::Down)),
                    item,
                );
                self.layouts.insert(group, tree);
            }
        }
        for (slot, index) in order.into_iter().enumerate() {
            self.panes[index].slot = slot;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{Axis, Layout};

    fn ratios(layout: &Layout, out: &mut Vec<(Axis, f32)>) {
        if let Layout::Split {
            axis,
            ratio,
            first,
            second,
        } = layout
        {
            out.push((*axis, *ratio));
            ratios(first, out);
            ratios(second, out);
        }
    }

    #[test]
    fn nested_split_resize_remove_and_balance() {
        let mut layout = Layout::Leaf;
        assert!(layout.split(0, Axis::Columns));
        assert!(layout.split(1, Axis::Rows));
        assert_eq!(layout.len(), 3);
        assert!(layout.valid(3));

        assert!(layout.resize_leaf(1, Axis::Rows, 0.2));
        assert!(layout.resize_leaf(0, Axis::Columns, 0.2));
        assert!(!layout.resize_leaf(2, Axis::Rows, -1.0) || layout.valid(3));

        layout.balance();
        let mut found = Vec::new();
        ratios(&layout, &mut found);
        let columns = found
            .iter()
            .find(|(axis, _)| *axis == Axis::Columns)
            .map(|(_, ratio)| *ratio)
            .unwrap();
        let rows = found
            .iter()
            .find(|(axis, _)| *axis == Axis::Rows)
            .map(|(_, ratio)| *ratio)
            .unwrap();
        assert!((columns - 0.5).abs() < 0.001, "columns ratio {columns}");
        assert!((rows - 0.5).abs() < 0.001, "rows ratio {rows}");

        let mut wide = Layout::Leaf;
        wide.split(0, Axis::Columns);
        wide.split(0, Axis::Columns);
        if let Layout::Split { ratio, .. } = &mut wide {
            *ratio = 0.01;
        }
        assert!(wide.set_ratio(2, 0.01));
        if let Layout::Split { ratio, .. } = &wide {
            assert!(
                *ratio >= 0.16,
                "descendant leaves keep usable shares: {ratio}"
            );
        }

        assert!(layout.remove(1));
        assert_eq!(layout.len(), 2);
        assert!(layout.valid(2));
        assert!(layout.remove(0));
        assert_eq!(layout.len(), 1);
    }

    #[test]
    fn legacy_weights_preserve_contiguous_proportions() {
        let layout = Layout::legacy(&[1.0, 2.0, 1.0]);
        assert!(layout.valid(3));
        let mut found = Vec::new();
        ratios(&layout, &mut found);
        assert_eq!(found.len(), 2);
        assert!(
            (found[0].1 - 0.25).abs() < 0.001,
            "root sum ratio {:?}",
            found
        );
        assert!(
            (found[1].1 - 2.0 / 3.0).abs() < 0.001,
            "nested sum ratio {:?}",
            found
        );
    }

    #[test]
    fn invalid_ratios_and_leaf_counts_are_rejected() {
        let mut layout = Layout::legacy(&[1.0, 1.0]);
        assert!(layout.valid(2));
        assert!(!layout.valid(3));
        if let Layout::Split { ratio, .. } = &mut layout {
            *ratio = f32::NAN;
        }
        assert!(!layout.valid(2));
    }

    #[test]
    fn boundary_ratios_are_addressed_by_second_subtree_start() {
        let mut layout = Layout::Leaf;
        layout.split(0, Axis::Columns);
        layout.split(1, Axis::Rows);
        assert_eq!(layout.boundary_info(1).unwrap().0, Axis::Columns);
        assert_eq!(layout.boundary_info(2).unwrap().0, Axis::Rows);
        assert!(layout.set_ratio(1, 0.65));
        assert!(layout.set_ratio(2, 0.35));
        let mut found = Vec::new();
        ratios(&layout, &mut found);
        assert!(found.iter().any(|(_, ratio)| (*ratio - 0.65).abs() < 0.001));
        assert!(found.iter().any(|(_, ratio)| (*ratio - 0.35).abs() < 0.001));
    }
}
