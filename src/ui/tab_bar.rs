use rune::{Color, El, TextStyle, col, row, text};
use rune_kit::Kit;

use crate::program_status::ProgramState;
use crate::state::State;
use crate::theme::{chrome_palette, elevate_selected};
use crate::ui::sidebar::{
    group_icon, group_program_status, group_working, program_status_icon, sidebar_glyph,
    status_icon,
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

fn horizontal_tab(s: &State, group: usize, tab_count: usize, k: &Kit) -> El {
    let pal = chrome_palette(k.dark);
    let active = group == s.active_group();
    let panes = s.panes.iter().filter(|pane| pane.group == group).count();
    let bell = s.panes.iter().any(|pane| pane.group == group && pane.bell);
    let program = group_program_status(s, group);
    let meta = s.tabs.get(&group);
    let unread = meta.is_some_and(|meta| meta.unread);
    let working = group_working(s, group);
    let full_title = if panes > 1 {
        format!("{} ({panes})", s.tab_display_title(group))
    } else {
        s.tab_display_title(group)
    };
    let title = compact_tab_title(&full_title).to_string();
    let emphasized = active
        || unread
        || bell
        || program.as_ref().is_some_and(|status| {
            matches!(status.state, ProgramState::Blocked | ProgramState::Error)
        });

    let trailing = if s.hovered_tab == Some(group) && tab_count > 1 {
        row()
            .key(format!("tab-close-{group}"))
            .w(16.0)
            .h(16.0)
            .center()
            .radius(4.0)
            .hover(pal.row_press)
            .on_press(move |s: &mut State, _tx: &mut rune::Tx| s.close_group_or_confirm(group))
            .help("Close tab (⌘W)")
            .child(
                text("×")
                    .font(TextStyle::new(13.0, 500.0))
                    .color(pal.text_muted),
            )
    } else if let Some(status) = &program {
        program_status_icon(status, &pal)
    } else {
        status_icon(bell, working, unread, &pal)
    };

    let tab = row()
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
            pal.row_selected
        } else {
            Color::TRANSPARENT
        })
        .hover(if active {
            pal.row_selected_hover
        } else {
            pal.row_hover
        })
        .press(pal.row_press)
        .label(full_title.clone())
        .help(full_title)
        .on_press(move |s: &mut State, _tx: &mut rune::Tx| s.select_group(group))
        .on_hover_change(move |s: &mut State, inside, _tx: &mut rune::Tx| {
            if inside {
                s.hovered_tab = Some(group);
            } else if s.hovered_tab == Some(group) {
                s.hovered_tab = None;
            }
        })
        .child(group_icon(
            s,
            group,
            &format!("tab-app-icon-{group}"),
            16.0,
            k.dark,
        ))
        .child(
            text(title)
                .font(TextStyle::new(12.5, if emphasized { 590.0 } else { 440.0 }))
                .color(if emphasized { pal.text } else { pal.text_muted })
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(trailing);
    let tab = tab.border(
        1.0,
        if active {
            pal.row_selected_border
        } else {
            Color::TRANSPARENT
        },
    );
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

pub(crate) fn horizontal_tab_bar(s: &State, k: &Kit, dark: bool, traffic_inset: f32) -> El {
    let pal = chrome_palette(dark);
    let groups = s.groups();
    let tab_count = groups.len();
    let mut tabs = row()
        .key("horizontal-tabs")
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
        .h(46.0)
        .pt(11.0)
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
                    row()
                        .key("horizontal-tab-actions")
                        .center_y()
                        .gap(4.0)
                        .pr(8.0)
                        .child(bar_button(
                            "tab-new",
                            "New tab (⌘T)",
                            text("+")
                                .font(TextStyle::new(13.0, 500.0))
                                .color(pal.text_muted),
                            |s: &mut State, tx: &mut rune::Tx| {
                                s.new_tab();
                                s.notify_action("New tab", tx);
                            },
                            &pal,
                        ))
                        .child(bar_button(
                            "tab-layout-toggle",
                            "Switch to sidebar layout (⌘⇧B)",
                            sidebar_glyph(pal.text_muted),
                            |s: &mut State, tx: &mut rune::Tx| s.toggle_tab_layout(tx),
                            &pal,
                        ))
                        .child(bar_button(
                            "tab-settings",
                            "Settings (⌘,)",
                            text("⚙")
                                .font(TextStyle::new(13.0, 400.0))
                                .color(pal.text_muted),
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
