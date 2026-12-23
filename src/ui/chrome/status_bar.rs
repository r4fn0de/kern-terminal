use rune::{El, row};

use crate::app::state::State;
use crate::ui::chrome::sidebar::badge_pill;

/// Plugin-defined status bar segments, pinned to the bottom of the window.
/// Returns `None` while no plugin has registered one.
pub(crate) fn status_bar(s: &State, dark: bool) -> Option<El> {
    let items = s.plugins.status_items();
    if items.is_empty() {
        return None;
    }
    let mut left = row().gap(6.0).center_y();
    let mut right = row().gap(6.0).center_y();
    for (id, item) in items {
        let click_id = id.clone();
        let clickable = item.on_click.is_some();
        let mut pill = badge_pill(
            format!("status-{id}"),
            &item.text,
            &item.tone,
            dark,
            if clickable {
                Some(move |s: &mut State, tx: &mut rune::Tx| {
                    s.plugins.click_status_item(&click_id);
                    let effects = s.plugins.take_effects();
                    s.apply_plugin_effects(effects, tx);
                })
            } else {
                None
            },
        );
        if !item.tooltip.is_empty() {
            pill = pill.help(item.tooltip.clone());
        }
        if item.align == "right" {
            right = right.child(pill);
        } else {
            left = left.child(pill);
        }
    }
    Some(
        row()
            .key("status-bar")
            .w_full()
            .h(24.0)
            .px(10.0)
            .gap(6.0)
            .center_y()
            .child(left)
            .child(row().grow(1.0))
            .child(right),
    )
}
