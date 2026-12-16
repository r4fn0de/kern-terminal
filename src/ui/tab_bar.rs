use rune::{Color, El, TextStyle, Tx, col, row, text};
use rune_kit::Kit;

use crate::state::{State, TAB_H};
use crate::ui::sidebar::sidebar_glyph;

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

pub(crate) fn tab_bar(s: &State, k: &Kit, inset: f32) -> El {
    let mut bar = row()
        .key("tabs")
        .w_full()
        .h(TAB_H)
        .pt(8.0)
        .pb(4.0)
        .pr(6.0)
        .gap(6.0)
        .center_y()
        .window_drag()
        // Room for the traffic lights, so the first control starts after them.
        .child(col().key("traffic-space").w(inset + 12.0))
        .child(
            row()
                .key("sidebar-toggle")
                .w(28.0)
                .h(28.0)
                .center()
                .radius(7.0)
                .hover(k.c.hover)
                .on_press(|s: &mut State, tx: &mut Tx| s.toggle_sidebar(tx))
                .help("Show sidebar (⌘B)")
                .child(sidebar_glyph(k.c.text_muted)),
        );
    for group in s.groups() {
        let active = group == s.active_group();
        let pane = s.panes.iter().find(|pane| pane.group == group);
        let full_title = pane.map(|pane| pane.title.clone()).unwrap_or_default();
        let bell = s.panes.iter().any(|pane| pane.group == group && pane.bell);
        let panes = s.panes.iter().filter(|pane| pane.group == group).count();
        let label = s.tab_display_title(group);
        let help = if !full_title.is_empty() && full_title != label {
            full_title.clone()
        } else {
            String::from("Switch tab")
        };
        bar = bar.child(
            row()
                .key(format!("tab-{group}"))
                .w(150.0)
                .min_w(72.0)
                .shrink()
                .h(28.0)
                .px(10.0)
                .center_y()
                .clip_x()
                .radius(7.0)
                .fill(if active {
                    k.c.bg_base
                } else {
                    Color::TRANSPARENT
                })
                .border(
                    1.0,
                    if active {
                        k.c.border_base
                    } else {
                        k.c.border_muted
                    },
                )
                .on_press(move |s: &mut State, _tx: &mut Tx| s.select_group(group))
                .help(help)
                .child(
                    text(if bell {
                        format!("{label} •")
                    } else if panes > 1 {
                        format!("{label} ({panes})")
                    } else {
                        label
                    })
                    .font(TextStyle::new(12.0, 500.0))
                    .truncate()
                    .color(if active {
                        k.c.text_base
                    } else {
                        k.c.text_muted
                    }),
                ),
        );
    }
    bar = bar.child(
        row()
            .key("tab-new")
            .h(28.0)
            .w(28.0)
            .center()
            .radius(7.0)
            .on_press(|s: &mut State, tx: &mut Tx| {
                s.new_tab();
                s.notify_action("New tab", tx);
            })
            .help("New tab (⌘T)")
            .child(
                text("+")
                    .font(TextStyle::new(13.0, 500.0))
                    .color(k.c.text_muted),
            ),
    );
    bar = bar
        .child(col().key("tab-trailing").grow(1.0).min_w(0.0).window_drag())
        .child(
            row()
                .key("tab-settings")
                .h(28.0)
                .w(28.0)
                .center()
                .radius(7.0)
                .on_press(|s: &mut State, tx: &mut Tx| {
                    s.open_settings(tx);
                })
                .help("Settings (⌘,)")
                .child(
                    text("⚙")
                        .font(TextStyle::new(13.0, 400.0))
                        .color(k.c.text_muted),
                ),
        );
    bar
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
