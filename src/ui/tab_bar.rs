use rune::{Color, El, PopupItem, PopupMenu, TextStyle, col, row, text};
use rune_kit::Kit;

use crate::config::TabLayout;
use crate::program_status::ProgramState;
use crate::state::State;
use crate::theme::{chrome_palette, color, elevate_selected};
use crate::ui::icons::{close_icon, plus_icon, settings_icon};
use crate::ui::sidebar::{
    group_icon, group_osc_progress, group_program_status, group_working, osc_progress_icon,
    program_status_icon, status_icon,
};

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

pub(super) fn tab_menu(
    s: &State,
    group: usize,
    anchor: impl Into<rune::PopupAnchor>,
    tx: &mut rune::Tx,
) {
    let pinned = s.tabs.get(&group).is_some_and(|meta| meta.pinned);
    let active_target = (group == s.active_group())
        .then(|| s.panes.get(s.active))
        .flatten()
        .filter(|pane| pane.group == group);
    let target_motion_id = active_target
        .or_else(|| s.first_in_group(group).map(|index| &s.panes[index]))
        .map(|pane| pane.motion_id);
    let multi = s.panes.iter().filter(|pane| pane.group == group).count() > 1;
    let sidebar_layout = s.tab_layout() == TabLayout::Sidebar;
    let pin_title = match (pinned, sidebar_layout) {
        (true, true) => "Unpin Tab",
        (true, false) => "Unpin from Sidebar",
        (false, true) => "Pin Tab",
        (false, false) => "Pin in Sidebar",
    };
    let close_title = if multi { "Close Pane" } else { "Close Tab" };
    let menu = PopupMenu::new()
        .item(PopupItem::new("pin", pin_title))
        .item(PopupItem::new("rename", "Rename Tab…"))
        .separator()
        .item(PopupItem::new("split-right", "Split Right"))
        .item(PopupItem::new("split-below", "Split Below"))
        .separator()
        .item(PopupItem::new("close", close_title).enabled(s.panes.len() > 1));
    tx.popup_menu(menu, anchor, move |s: &mut State, picked, tx| {
        let Some(picked) = picked else { return };
        if !s.panes.iter().any(|pane| pane.group == group) {
            return;
        }
        match picked {
            "pin" => {
                if s.set_group_pinned(group, !pinned) {
                    tx.animated();
                }
            }
            "rename" => {
                s.begin_rename_group(group);
                tx.focus_when_shown("sidebar-rename-input", false);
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
                    _ => s.close_pane_or_confirm(),
                }
            }
            _ => {}
        }
    });
}

fn horizontal_tab(s: &State, group: usize, tab_count: usize, k: &Kit) -> El {
    let pal = chrome_palette(k.dark);
    let active = group == s.active_group();
    let panes = s.panes.iter().filter(|pane| pane.group == group).count();
    let bell = s.panes.iter().any(|pane| pane.group == group && pane.bell);
    let program = group_program_status(s, group);
    let meta = s.tabs.get(&group);
    let unread = meta.is_some_and(|meta| meta.unread);
    let working = group_working(s, group);
    let display_title = s.tab_display_title(group);
    let a11y_title = if panes > 1 {
        format!("{display_title}, {panes} panes")
    } else {
        display_title.clone()
    };
    let title = compact_tab_title(&display_title).to_string();
    let emphasized = active
        || unread
        || bell
        || program.as_ref().is_some_and(|status| {
            matches!(status.state, ProgramState::Blocked | ProgramState::Error)
        });

    let trailing = if s.hovered_tab == Some(group) && tab_count > 1 {
        Some(
            row()
                .key(format!("tab-close-{group}"))
                .w(16.0)
                .h(16.0)
                .center()
                .radius(4.0)
                .hover(pal.row_press)
                .on_press(move |s: &mut State, _tx: &mut rune::Tx| s.close_group_or_confirm(group))
                .help("Close tab (⌘W)")
                .child(close_icon(11.0, pal.text_muted)),
        )
    } else if let Some((state, percent)) = group_osc_progress(s, group) {
        osc_progress_icon(state, percent, &pal)
    } else if let Some(status) = &program {
        program_status_icon(status, &pal)
    } else {
        status_icon(bell, working, unread, &pal)
    };

    let mut tab = row()
        .key(format!("tab-{group}"))
        .w(150.0)
        .min_w(72.0)
        .shrink()
        .h(30.0)
        .px(8.0)
        .radius(8.0)
        .gap(7.0)
        .center_y()
        .fill(if active {
            if k.dark {
                color([44, 44, 50])
            } else {
                color([255, 255, 255])
            }
        } else {
            Color::TRANSPARENT
        })
        .hover(if active {
            if k.dark {
                color([52, 52, 58])
            } else {
                color([255, 255, 255])
            }
        } else {
            pal.row_hover
        })
        .press(pal.row_press)
        .label(a11y_title.clone())
        .help(a11y_title)
        .on_press(move |s: &mut State, _tx: &mut rune::Tx| s.select_group(group))
        .on_hover_change(move |s: &mut State, inside, _tx: &mut rune::Tx| {
            if inside {
                s.hovered_tab = Some(group);
            } else if s.hovered_tab == Some(group) {
                s.hovered_tab = None;
            }
        })
        .on_secondary_press_local(move |s: &mut State, ev, tx| {
            tab_menu(s, group, ev.window(), tx);
        });
    if s.renaming_group == Some(group) {
        tab = tab.child(crate::ui::sidebar::rename_input(s, k));
    } else {
        tab = tab
            .child(group_icon(
                s,
                group,
                &format!("tab-app-icon-{group}"),
                16.0,
                k.dark,
            ))
            .child(
                text(title)
                    .font(TextStyle::new(12.5, if emphasized { 480.0 } else { 380.0 }))
                    .color(if emphasized { pal.text } else { pal.text_muted })
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0),
            );
        if let Some(trailing) = trailing {
            tab = tab.child(trailing);
        }
    }
    let tab = tab.border(
        1.0,
        if active {
            if k.dark {
                Color::WHITE.alpha(0.18)
            } else {
                Color::BLACK.alpha(0.16)
            }
        } else {
            Color::TRANSPARENT
        },
    );
    let tab = crate::ui::reorder::tab_drag_target(tab, group, false);
    let tab = if let Some(hint) =
        crate::ui::reorder::hint_overlay(s, crate::ui::reorder::Item::Tab(group), k.c.text_accent)
    {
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

fn bar_button(
    key: &'static str,
    help: &'static str,
    glyph: El,
    on_press: impl Fn(&mut State, &mut rune::Tx) + 'static,
    pal: &crate::theme::ChromePalette,
) -> El {
    row()
        .key(key)
        .w(28.0)
        .h(28.0)
        .center()
        .radius(7.0)
        .hover(pal.row_hover)
        .press(pal.row_press)
        .on_press(on_press)
        .help(help)
        .child(glyph)
}

/// The trailing actions of the horizontal tab bar: the focused pane's Git badge when its
/// tab has a single unsplit pane, then the new-tab and settings buttons.
fn horizontal_actions(s: &State, pal: &crate::theme::ChromePalette) -> El {
    let single = s
        .panes
        .iter()
        .filter(|pane| pane.group == s.active_group())
        .nth(1)
        .is_none();
    let mut actions = row()
        .key("horizontal-tab-actions")
        .center_y()
        .gap(4.0)
        .pr(8.0);
    let budget = (s.pane_area[0] / 3.0).min(260.0);
    if single && let Some(badge) = crate::ui::git_badge::git_badge(s, s.active, pal, budget) {
        actions = actions.child(badge);
    }
    actions
}

pub(crate) fn horizontal_tab_bar(s: &State, k: &Kit, dark: bool, traffic_inset: f32) -> El {
    let pal = chrome_palette(dark);
    let groups = s.groups();
    let tab_count = groups.len();
    let mut tabs = row()
        .key("horizontal-tabs")
        .scroll_x()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .center_y()
        .gap(4.0)
        .pr(6.0);
    for group in groups {
        tabs = tabs.child(horizontal_tab(s, group, tab_count, k));
    }

    col()
        .key("horizontal-tab-bar")
        .w_full()
        .h(52.0)
        .pt(11.0)
        .pb(11.0)
        .window_drag()
        .child(
            row()
                .key("horizontal-tab-bar-row")
                .w_full()
                .h(30.0)
                .center_y()
                .child(col().key("traffic-space").w(traffic_inset + 8.0))
                .child(tabs)
                .child(
                    horizontal_actions(s, &pal)
                        .child(bar_button(
                            "tab-new",
                            "New tab (⌘T)",
                            plus_icon(13.5, pal.text_muted),
                            |s: &mut State, tx: &mut rune::Tx| {
                                s.new_tab();
                                s.notify_action("New tab", tx);
                            },
                            &pal,
                        ))
                        .child(bar_button(
                            "tab-settings",
                            "Settings (⌘,)",
                            settings_icon(14.0, pal.text_muted),
                            |s: &mut State, tx: &mut rune::Tx| s.open_settings(tx),
                            &pal,
                        )),
                ),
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
