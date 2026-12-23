use rune::{Color, El, PopupItem, PopupMenu, TextStyle, col, icon, row, text};
use rune_kit::Kit;

use crate::app::state::State;
use crate::config::TabLayout;
use crate::config::theme::{ChromePalette, elevate_selected};
use crate::ui::chrome::sidebar::group_icon;
use crate::ui::icons::{close_icon, pin_icon, plus_icon};

const TAB_WIDTH: f32 = 150.0;
const TAB_GAP: f32 = 4.0;

pub(crate) fn compact_tab_title(raw: &str) -> &str {
    let title = raw.trim();
    if title.is_empty() {
        return "shell";
    }

    let is_path = |value: &str| {
        value == "~" || value == "/" || value.starts_with("~/") || value.starts_with('/')
    };
    let extracted = match title.split_once(':') {
        Some((prefix, suffix))
            if prefix.contains('@')
                && !prefix.chars().any(char::is_whitespace)
                && (suffix.starts_with('~') || suffix.starts_with('/')) =>
        {
            Some(suffix)
        }
        _ if is_path(title) => Some(title),
        _ => None,
    };
    let Some(path) = extracted else {
        return title;
    };
    if !is_path(path) {
        return title;
    }

    let without_trailing = path.trim_end_matches('/');
    let path = if without_trailing.is_empty() {
        "/"
    } else {
        without_trailing
    };
    if path == "~" || path == "/" {
        return path;
    }
    path.rsplit('/')
        .find(|segment| !segment.is_empty())
        .unwrap_or(path)
}

pub(crate) fn tab_menu(
    s: &State,
    group: usize,
    anchor: impl Into<rune::PopupAnchor>,
    tx: &mut rune::Tx,
) {
    let pinned = s.group_pinned(group);
    let active_target = (group == s.active_group())
        .then(|| s.panes.get(s.active))
        .flatten()
        .filter(|pane| pane.group == group);
    let target_motion_id = active_target
        .or_else(|| s.first_in_group(group).map(|index| &s.panes[index]))
        .map(|pane| pane.motion_id);
    let multi = s.panes.iter().filter(|pane| pane.group == group).count() > 1;
    let pin_title = if pinned { "Unpin Tab" } else { "Pin Tab" };
    let close_title = if multi { "Close Pane" } else { "Close Tab" };
    let menu = PopupMenu::new()
        .item(PopupItem::new("pin", pin_title))
        .item(PopupItem::new("rename", "Rename Tab…"))
        .item(
            PopupItem::new("reset-name", "Reset Tab Name").enabled(
                s.tabs
                    .get(&group)
                    .is_some_and(|meta| meta.custom_name.is_some()),
            ),
        )
        .separator()
        .item(PopupItem::new("split-right", "Split Right"))
        .item(PopupItem::new("split-below", "Split Below"))
        .separator()
        .item(PopupItem::new("close", close_title).enabled(if multi {
            s.can_close_pane()
        } else {
            s.can_close_tab()
        }));
    tx.popup_menu(menu, anchor, move |s: &mut State, picked, tx| {
        let Some(picked) = picked else { return };
        if !s.panes.iter().any(|pane| pane.group == group) {
            return;
        }
        match picked {
            "pin" => {
                if s.set_group_pinned(group, !pinned) {
                    tx.animated();
                    if s.tab_layout() == TabLayout::Horizontal {
                        tx.scroll_into_view(format!("tab-{group}"));
                    }
                }
            }
            "rename" => {
                s.begin_rename_group(group);
            }
            "reset-name" => {
                s.tab_meta_mut(group).custom_name = None;
            }
            "split-right" | "split-below" | "close" => {
                let Some(motion_id) = target_motion_id else {
                    return;
                };
                let Some(index) = s
                    .panes
                    .iter()
                    .position(|pane| pane.group == group && pane.motion_id == motion_id)
                else {
                    return;
                };
                s.select(index);
                tx.animated();
                match picked {
                    "split-right" => s.split(),
                    "split-below" => s.split_below(),
                    _ => s.close_pane_or_confirm(tx),
                }
            }
            _ => {}
        }
    });
}

fn horizontal_tab(s: &State, group: usize, k: &Kit, pal: ChromePalette, width: f32) -> El {
    // While renaming, the tab is a plain input lane: none of the tab's press, drag,
    // menu or hover wiring exists to fight the field's own gestures.
    if s.renaming_group == Some(group) {
        return row()
            .key(format!("tab-{group}"))
            .w(width)
            .min_w(width.min(72.0))
            .shrink()
            .h(30.0)
            .px(4.0)
            .center_y()
            .child(crate::ui::chrome::sidebar::rename_input(s, k, group));
    }
    let active = group == s.active_group();
    let panes = s.panes.iter().filter(|pane| pane.group == group).count();
    let bell = s.panes.iter().any(|pane| pane.group == group && pane.bell);
    let activity = crate::ui::chrome::tab_activity::group_activity(s, group);
    let meta = s.tabs.get(&group);
    let unread = meta.is_some_and(|meta| meta.unread);
    let display_title = s.tab_display_title(group);
    let pinned = s.group_pinned(group);
    let mut a11y_title = if panes > 1 {
        format!("{display_title}, {panes} panes")
    } else {
        display_title.clone()
    };
    if pinned {
        a11y_title.push_str(", pinned");
    }
    if let Some((signal, heuristic)) = activity {
        let status = crate::ui::chrome::tab_activity::activity_label(signal, heuristic);
        if !status.is_empty() {
            a11y_title.push_str(&format!(", {status}"));
        }
    }
    let title = compact_tab_title(&display_title).to_string();
    let cwd_prefix = s.tab_cwd_prefix(group);
    let emphasized = active
        || unread
        || bell
        || matches!(
            activity,
            Some((
                crate::terminal::program_status::TabActivity::Blocked
                    | crate::terminal::program_status::TabActivity::Error,
                _
            ))
        );

    let slot = format!("tab-app-icon-{group}");
    let trailing =
        if s.hovered_tab == Some(crate::app::state::HoveredTab::Live(group)) && s.can_close_tab() {
            Some(
                row()
                    .key(format!("tab-close-{group}"))
                    .w(16.0)
                    .h(16.0)
                    .center()
                    .radius(4.0)
                    .hover(pal.row_press)
                    .motion(rune::tok::motion::SNAPPY)
                    .transition(
                        rune::Transition::opacity()
                            .combined(rune::Transition::scale(0.85))
                            .allow_small_scale()
                            .springs(rune::tok::motion::pair::SNAP),
                    )
                    .role("button")
                    .label(format!("Close tab {display_title} in {}", s.session_name))
                    .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                        s.close_group_or_confirm(group, tx);
                    })
                    .help("Close tab")
                    .child(close_icon(11.0, pal.text_muted)),
            )
        } else {
            crate::ui::chrome::tab_activity::live_trailing(s, group, activity, &slot, k, &pal)
        };

    let mut tab = row()
        .key(format!("tab-{group}"))
        .w(width)
        .min_w(width.min(72.0))
        .shrink()
        .h(30.0)
        .px(if width < 72.0 { 4.0 } else { 8.0 })
        .radius(8.0)
        .motion(rune::tok::motion::SNAPPY)
        .transition(
            rune::Transition::opacity()
                .combined(rune::Transition::offset(0.0, -6.0))
                .hold_layout()
                .springs(rune::tok::motion::pair::SNAP),
        )
        .gap(if width < 72.0 {
            3.0
        } else if width < 100.0 {
            4.0
        } else {
            7.0
        })
        .center_y()
        .fill(if active {
            pal.row_selected
        } else {
            Color::TRANSPARENT
        })
        .hover(if active {
            pal.row_selected_hover
        } else {
            pal.row_hover
        })
        .press(if active {
            pal.row_selected
        } else {
            pal.row_press
        })
        .label(a11y_title.clone())
        .help(a11y_title)
        .role("tab")
        .a11y_selected(active)
        .focusable(true)
        .keyboard_focus_only()
        .focus_ring(2.0, -2.0, k.c.border_focus)
        .on_press(move |s: &mut State, _tx: &mut rune::Tx| s.select_group(group))
        .on_hover_change(move |s: &mut State, inside, _tx: &mut rune::Tx| {
            if inside {
                s.hovered_tab = Some(crate::app::state::HoveredTab::Live(group));
            } else if s.hovered_tab == Some(crate::app::state::HoveredTab::Live(group)) {
                s.hovered_tab = None;
            }
        })
        .on_secondary_press_local(move |s: &mut State, ev, tx| {
            tab_menu(s, group, ev.window(), tx);
        });
    {
        tab = tab.child({
            let mut icon = group_icon(s, group, &slot, 16.0, k.dark);
            let knockout = if active {
                pal.row_selected.alpha(1.0)
            } else {
                pal.sidebar_bg.alpha(1.0)
            };
            if let Some(dot) = crate::ui::chrome::tab_activity::done_overlay(
                activity, &slot, 16.0, k.dark, knockout,
            ) {
                icon = icon.child(dot);
            }
            icon
        });
        let title_weight = if active {
            600.0
        } else if emphasized {
            520.0
        } else {
            440.0
        };
        let title_color = if emphasized { pal.text } else { pal.text_muted };
        let (label, spans) = match cwd_prefix {
            Some(cwd) => {
                let start = title.len() + 2;
                (
                    format!("{title}  {cwd}"),
                    vec![
                        rune::Span::new(0, title.len())
                            .weight(title_weight)
                            .color(title_color),
                        rune::Span::new(start, start + cwd.len())
                            .weight(420.0)
                            .size(12.0)
                            .color(pal.text_muted),
                    ],
                )
            }
            None => (
                title,
                vec![
                    rune::Span::new(0, usize::MAX >> 1)
                        .weight(title_weight)
                        .color(title_color),
                ],
            ),
        };
        tab = tab.child(
            rune::rich(label, spans)
                .font(TextStyle::new(12.5, title_weight))
                .color(title_color)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        );
        if pinned {
            tab = tab.child(pin_icon(12.0, pal.text_muted).key(format!("tab-pin-{group}")));
        }
        if let Some(trailing) = trailing {
            tab = tab.child(trailing);
        }
    }
    let tab = tab.border(
        1.0,
        if active {
            pal.row_selected_border
        } else {
            Color::TRANSPARENT
        },
    );
    let tab = crate::ui::chrome::reorder::tab_drag_target(tab, group, false);
    let tab = if let Some(hint) = crate::ui::chrome::reorder::hint_overlay(
        s,
        crate::ui::chrome::reorder::Item::Tab(group),
        k.c.text_accent,
    ) {
        tab.child(hint)
    } else {
        tab
    };
    if active {
        elevate_selected(tab, k, k.dark)
    } else {
        tab
    }
}

const NEW_TAB_SIZE: f32 = 28.0;
const BAR_END_PADDING: f32 = 8.0;

/// The trailing action of the horizontal tab bar: the new-tab button.
fn new_tab_button(pal: &crate::config::theme::ChromePalette) -> El {
    row()
        .key("tab-new")
        .size(NEW_TAB_SIZE, NEW_TAB_SIZE)
        .mr(BAR_END_PADDING)
        .center()
        .radius(7.0)
        .hover(pal.row_hover)
        .press(pal.row_press)
        .on_press(|s: &mut State, _tx: &mut rune::Tx| {
            s.new_tab();
        })
        .help("New tab (⌘T)")
        .child(plus_icon(13.5, pal.text_muted))
}

pub(crate) fn horizontal_tab_bar(
    s: &State,
    k: &Kit,
    pal: ChromePalette,
    traffic_inset: f32,
    window_width: f32,
) -> El {
    let groups = s.groups();
    let (pinned, regular) = groups.split_at(groups.partition_point(|&id| s.group_pinned(id)));
    // Leave room for the traffic lights, trailing actions, padding and optional divider.
    let mixed = !pinned.is_empty() && !regular.is_empty();
    let session_w = (s.session_name.chars().count() as f32 * 7.2 + 44.0).clamp(84.0, 180.0);
    let tab_space = (window_width
        - (traffic_inset + 8.0)
        - NEW_TAB_SIZE
        - BAR_END_PADDING
        - 6.0
        - if mixed { 13.0 } else { 0.0 })
    .max(0.0);
    let compact = tab_space - session_w - 6.0 < if mixed { 150.0 } else { 90.0 };
    let session_w = if compact { 26.0 } else { session_w };
    let available = (tab_space - session_w - 6.0).max(0.0);
    // Keep at least one complete regular tab accessible, even with many pins.
    let pin_limit = if mixed {
        (available * 0.5)
            .max(TAB_WIDTH)
            .min((available - 72.0).max(available * 0.55))
    } else {
        available
    };
    let pinned_width = (pinned.len() as f32 * (TAB_WIDTH + TAB_GAP) - TAB_GAP)
        .max(0.0)
        .min(pin_limit);
    let strip = |key: &'static str, ids: &[usize], lane_w: f32| {
        row()
            .key(key)
            .scroll_x()
            .scroll_x_wheel(true)
            .shrink()
            .h_full()
            .center_y()
            .gap(TAB_GAP)
            .children(
                ids.iter()
                    .map(|&id| horizontal_tab(s, id, k, pal, lane_w.min(TAB_WIDTH)))
                    .collect::<Vec<_>>(),
            )
    };
    let mut tabs = row()
        .key("tab-sections")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .center_y()
        .gap(6.0)
        .pr(6.0);
    if !pinned.is_empty() {
        tabs = tabs.child(
            strip("horizontal-pinned-tabs", pinned, pinned_width)
                .w(pinned_width)
                .min_w(0.0),
        );
        if !regular.is_empty() {
            tabs = tabs.child(
                rune::el()
                    .key("tab-pin-divider")
                    .w(1.0)
                    .h(16.0)
                    .fill(pal.divider)
                    .a11y_hidden(),
            );
        }
    }
    if !regular.is_empty() {
        tabs = tabs.child(
            strip("horizontal-tabs", regular, available - pinned_width)
                .grow(1.0)
                .min_w(0.0),
        );
    }

    col()
        .key("horizontal-tab-bar")
        .w_full()
        .h(52.0)
        .pt(4.0)
        .pb(4.0)
        .window_drag()
        .child(
            row()
                .key("horizontal-tab-bar-row")
                .w_full()
                .h(44.0)
                .center_y()
                .child(col().key("traffic-space").w(traffic_inset + 8.0))
                .child(
                    row()
                        .key("session-selector")
                        .w(session_w)
                        .h(30.0)
                        .px(if compact { 7.5 } else { 10.0 })
                        .mr(6.0)
                        .gap(6.0)
                        .center_y()
                        .radius(8.0)
                        .fill(rune::Color::TRANSPARENT)
                        .hover(pal.row_hover)
                        .press(pal.row_press)
                        .on_press(|s: &mut State, _tx: &mut rune::Tx| {
                            if s.sessions.is_some() {
                                s.sessions = None;
                            } else {
                                s.open_sessions();
                            }
                        })
                        .help("Sessions (⌘⇧S)")
                        .label(format!("Sessions: {}", s.session_name))
                        .children(
                            (!compact)
                                .then(|| {
                                    text(s.session_name.clone())
                                        .font(TextStyle::new(12.5, 550.0))
                                        .color(pal.text)
                                        .truncate()
                                        .grow(1.0)
                                        .min_w(0.0)
                                })
                                .into_iter()
                                .collect::<Vec<_>>(),
                        )
                        .child(icon(k.glyph.chevron_down, 11.0).color(pal.text_muted)),
                )
                .child(tabs)
                .child(new_tab_button(&pal)),
        )
}

#[cfg(test)]
mod tests {
    use super::compact_tab_title;

    #[test]
    fn compact_tab_title_shortens_paths_and_preserves_process_titles() {
        assert_eq!(
            compact_tab_title(
                "rafaelporto@Mac-Pro-de-Rafael:~/Documents/Developer/Desktop/kern-terminal"
            ),
            "kern-terminal"
        );
        assert_eq!(compact_tab_title("user@host:~"), "~");
        assert_eq!(compact_tab_title("user@host:/"), "/");
        assert_eq!(compact_tab_title("~/a/b/"), "b");
        assert_eq!(compact_tab_title("/usr/local/bin"), "bin");
        assert_eq!(compact_tab_title("pi"), "pi");
        assert_eq!(compact_tab_title("nvim src/main.rs"), "nvim src/main.rs");
        assert_eq!(compact_tab_title("cargo test"), "cargo test");
        assert_eq!(compact_tab_title(""), "shell");
        assert_eq!(compact_tab_title("   "), "shell");
    }
}
