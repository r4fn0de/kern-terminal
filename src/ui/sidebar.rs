use std::time::Duration;

use rune::{Color, El, LineCap, Path, ScrollSpec, Shape, TextStyle, canvas, col, row, text};
use rune_kit::{Kit, TextInput};

use crate::state::{State, TAB_H};

pub(crate) const SIDEBAR_W: f32 = 224.0;

pub(crate) fn format_age(elapsed: Duration) -> String {
    let secs = elapsed.as_secs();
    if secs < 60 {
        String::from("now")
    } else if secs < 3600 {
        format!("{}m", secs / 60)
    } else if secs < 86400 {
        format!("{}h", secs / 3600)
    } else {
        format!("{}d", secs / 86400)
    }
}

pub(crate) fn sidebar_glyph(color: Color) -> El {
    let shape = Shape::new()
        .stroke_svg(
            "M1.5 0.75 H12.5 Q13.25 0.75 13.25 1.5 V9.5 Q13.25 10.25 12.5 10.25 H1.5 Q0.75 10.25 0.75 9.5 V1.5 Q0.75 0.75 1.5 0.75 Z M4.75 0.75 V10.25",
            1.15,
            LineCap::Round,
            color,
        )
        .view_box(14.0, 11.0);
    canvas(shape).w(14.0).h(11.0).a11y_hidden()
}

fn circle_path(x: f32, y: f32, radius: f32) -> Path {
    Path::arc([x, y], radius, 0.0, std::f32::consts::TAU)
}

fn status_icon(bell: bool, working: bool, unread: bool, k: &Kit) -> El {
    let shape = if bell {
        let amber = k.c.warning.fg;
        Shape::new()
            .stroke_path(&circle_path(7.0, 7.0, 4.8), 1.5, LineCap::Round, amber)
            .rounded_rect([5.3, 5.3, 3.4, 3.4], 1.7, amber)
    } else if working {
        Shape::new().stroke_path(
            &Path::arc([7.0, 7.0], 4.8, -1.3, 4.35),
            1.7,
            LineCap::Round,
            k.c.text_base,
        )
    } else if unread {
        Shape::new()
            .rounded_rect([2.0, 2.0, 10.0, 10.0], 5.0, k.c.text_base)
            .stroke_svg(
                "M4.7 7.1 L6.4 8.8 L9.5 5.3",
                1.35,
                LineCap::Round,
                k.c.bg_base,
            )
    } else {
        Shape::new().stroke_svg(
            "M3.8 7.2 L6.1 9.4 L10.4 4.7",
            1.35,
            LineCap::Round,
            k.c.text_faint,
        )
    };
    canvas(shape.view_box(14.0, 14.0))
        .w(14.0)
        .h(14.0)
        .a11y_hidden()
}

fn section_header(title: &'static str, count: usize, needs: usize, k: &Kit) -> El {
    let mut header = row()
        .w_full()
        .h(22.0)
        .px(10.0)
        .center_y()
        .gap(5.0)
        .child(
            text(title)
                .font(TextStyle::new(11.5, 650.0))
                .color(k.c.text_faint),
        )
        .child(
            text(count.to_string())
                .font(TextStyle::new(11.5, 500.0))
                .color(k.c.text_faint),
        )
        .child(col().grow(1.0).min_w(0.0));
    if needs > 0 {
        header = header.child(
            text(format!("{needs} needs you"))
                .font(TextStyle::new(11.0, 560.0))
                .color(k.c.warning.fg),
        );
    }
    header
}

fn session_row(s: &State, group: usize, k: &Kit) -> El {
    let active = group == s.active_group();
    let panes = s.panes.iter().filter(|pane| pane.group == group).count();
    let bell = s.panes.iter().any(|pane| pane.group == group && pane.bell);
    let meta = s.tabs.get(&group);
    let unread = meta.is_some_and(|meta| meta.unread);
    let working = meta
        .and_then(|meta| meta.last_output)
        .is_some_and(|at| at.elapsed() < Duration::from_secs(4));
    let age = meta
        .map(|meta| format_age(meta.last_activity.elapsed()))
        .unwrap_or_else(|| String::from("now"));
    let title = if panes > 1 {
        format!("{} ({panes})", s.tab_display_title(group))
    } else {
        s.tab_display_title(group)
    };
    let emphasized = active || unread || bell;

    let content: El = if s.renaming_group == Some(group) {
        TextInput::new(&s.rename_edit)
            .label("Rename session")
            .height(24.0)
            .width(None)
            .on_edit(|s: &mut State| &mut s.rename_edit)
            .build(k)
            .key("sidebar-rename-input")
            .grow(1.0)
            .min_w(0.0)
    } else {
        row()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .center_y()
            .gap(8.0)
            .child(
                text(title)
                    .font(TextStyle::new(13.0, if emphasized { 600.0 } else { 440.0 }))
                    .color(if emphasized {
                        k.c.text_base
                    } else {
                        k.c.text_muted
                    })
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0),
            )
            .child(
                text(age)
                    .font(TextStyle::new(11.0, 430.0))
                    .color(k.c.text_faint),
            )
            .child(status_icon(bell, working, unread, k))
    };

    let row_el = row()
        .key(format!("sidebar-tab-{group}"))
        .w_full()
        .h(32.0)
        .px(10.0)
        .radius(8.0)
        .gap(8.0)
        .center_y()
        .fill(if active {
            if k.dark {
                k.c.surface_base
            } else {
                k.c.bg_base
            }
        } else {
            Color::TRANSPARENT
        })
        .hover(k.c.hover)
        .on_press(move |s: &mut State, _tx: &mut rune::Tx| s.select_group(group))
        .on_double_press(move |s: &mut State, tx: &mut rune::Tx| {
            s.begin_rename_group(group);
            tx.focus_when_shown("sidebar-rename-input", false);
        })
        .on_secondary_press(move |s: &mut State, _press, _tx: &mut rune::Tx| {
            s.toggle_pin_group(group)
        })
        .child(content);
    if active {
        row_el.border(1.0, k.c.border_muted)
    } else {
        row_el
    }
}

fn section(
    key: &'static str,
    title: &'static str,
    groups: &[usize],
    needs: usize,
    s: &State,
    k: &Kit,
) -> El {
    col()
        .key(key)
        .w_full()
        .gap(3.0)
        .child(section_header(title, groups.len(), needs, k))
        .children(groups.iter().map(|group| session_row(s, *group, k)))
}

pub(crate) fn sidebar(s: &State, k: &Kit, inset: f32) -> El {
    let groups = s.groups();
    let pinned: Vec<usize> = groups
        .iter()
        .copied()
        .filter(|group| s.tabs.get(group).is_some_and(|meta| meta.pinned))
        .collect();
    let unpinned: Vec<usize> = groups
        .iter()
        .copied()
        .filter(|group| !s.tabs.get(group).is_some_and(|meta| meta.pinned))
        .collect();
    let needs = unpinned
        .iter()
        .filter(|group| {
            s.panes
                .iter()
                .any(|pane| pane.group == **group && pane.bell)
        })
        .count();

    let mut list = col()
        .key("sidebar-list")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .px(8.0)
        .pt(4.0)
        .pb(8.0)
        .gap(12.0);
    if !pinned.is_empty() {
        let pinned_needs = pinned
            .iter()
            .filter(|group| {
                s.panes
                    .iter()
                    .any(|pane| pane.group == **group && pane.bell)
            })
            .count();
        list = list.child(section(
            "sidebar-section-pinned",
            "Pinned",
            &pinned,
            pinned_needs,
            s,
            k,
        ));
    }
    list = list.child(section(
        "sidebar-section-sessions",
        "Sessions",
        &unpinned,
        needs,
        s,
        k,
    ));

    let session_count = groups.len();
    col()
        .key("sidebar")
        .w(SIDEBAR_W)
        .h_full()
        .child(
            row()
                .key("sidebar-top")
                .w_full()
                .h(TAB_H)
                .pr(8.0)
                .center_y()
                .window_drag()
                .child(col().key("traffic-space").w(inset + 8.0))
                .child(col().grow(1.0).min_w(0.0).window_drag())
                .child(
                    row()
                        .gap(4.0)
                        .center_y()
                        .child(
                            row()
                                .key("sidebar-toggle")
                                .w(28.0)
                                .h(28.0)
                                .center()
                                .radius(7.0)
                                .hover(k.c.hover)
                                .on_press(|s: &mut State, tx: &mut rune::Tx| s.toggle_sidebar(tx))
                                .help("Hide sidebar (⌘B)")
                                .child(sidebar_glyph(k.c.text_muted)),
                        )
                        .child(
                            row()
                                .key("tab-new")
                                .w(28.0)
                                .h(28.0)
                                .center()
                                .radius(7.0)
                                .hover(k.c.hover)
                                .on_press(|s: &mut State, tx: &mut rune::Tx| {
                                    s.new_tab();
                                    s.notify_action("New tab", tx);
                                })
                                .help("New tab (⌘T)")
                                .child(
                                    text("+")
                                        .font(TextStyle::new(13.0, 500.0))
                                        .color(k.c.text_muted),
                                ),
                        ),
                ),
        )
        .child(list)
        .child(
            row()
                .key("sidebar-footer")
                .w_full()
                .h(36.0)
                .px(10.0)
                .center_y()
                .border_sides([1.0, 0.0, 0.0, 0.0], k.c.border_muted)
                .child(
                    text(if session_count == 1 {
                        String::from("1 session")
                    } else {
                        format!("{session_count} sessions")
                    })
                    .font(TextStyle::new(11.0, 430.0))
                    .color(k.c.text_faint),
                )
                .child(col().grow(1.0).min_w(0.0))
                .child(
                    row()
                        .key("tab-settings")
                        .w(28.0)
                        .h(28.0)
                        .center()
                        .radius(7.0)
                        .hover(k.c.hover)
                        .on_press(|s: &mut State, tx: &mut rune::Tx| s.open_settings(tx))
                        .help("Settings (⌘,)")
                        .child(
                            text("⚙")
                                .font(TextStyle::new(13.0, 400.0))
                                .color(k.c.text_muted),
                        ),
                ),
        )
}

pub(crate) fn session_header(s: &State, k: &Kit) -> El {
    let group = s.active_group();
    let panes = s.panes.iter().filter(|pane| pane.group == group).count();
    let bell = s.panes.iter().any(|pane| pane.group == group && pane.bell);
    let meta = s.tabs.get(&group);
    let age = meta
        .map(|meta| format_age(meta.last_activity.elapsed()))
        .unwrap_or_else(|| String::from("now"));
    let working = meta
        .and_then(|meta| meta.last_output)
        .is_some_and(|at| at.elapsed() < Duration::from_secs(4));
    let status = if bell {
        (String::from("Needs you"), k.c.warning.fg)
    } else if working {
        (format!("Working · {age}"), k.c.text_muted)
    } else {
        (format!("Active · {age}"), k.c.text_muted)
    };

    let mut left = row()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .center_y()
        .gap(8.0)
        .child(
            text(s.tab_display_title(group))
                .font(TextStyle::new(13.0, 600.0))
                .color(k.c.text_base),
        );
    if let Some(subtitle) = s.tab_subtitle(group) {
        left = left.child(
            text(subtitle)
                .font(TextStyle::new(12.0, 420.0))
                .color(k.c.text_muted)
                .truncate()
                .shrink()
                .min_w(0.0),
        );
    }
    if panes > 1 {
        left = left.child(
            row()
                .h(20.0)
                .px(7.0)
                .center()
                .radius(10.0)
                .fill(k.c.layer_02)
                .child(
                    text(format!("{panes} panes"))
                        .font(TextStyle::new(10.5, 540.0))
                        .color(k.c.text_muted),
                ),
        );
    }

    row()
        .key("session-header")
        .w_full()
        .h(38.0)
        .px(14.0)
        .center_y()
        .gap(8.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_muted)
        .window_drag()
        .child(left)
        .child(
            text(status.0)
                .font(TextStyle::new(11.5, 480.0))
                .color(status.1),
        )
}

#[cfg(test)]
mod tests {
    use super::format_age;
    use std::time::Duration;

    #[test]
    fn formats_compact_activity_ages() {
        assert_eq!(format_age(Duration::from_secs(0)), "now");
        assert_eq!(format_age(Duration::from_secs(59)), "now");
        assert_eq!(format_age(Duration::from_secs(60)), "1m");
        assert_eq!(format_age(Duration::from_secs(2 * 3600)), "2h");
        assert_eq!(format_age(Duration::from_secs(3 * 86400)), "3d");
    }
}
