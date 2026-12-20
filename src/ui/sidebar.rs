use std::time::Duration;

use rune::{
    Beat, Color, Cursor, Easing, El, LineCap, Path, Phase, ScrollSpec, Sequence, Shape, TextStyle,
    canvas, col, el, row, text,
};
use rune_kit::{Kit, TextInput};

use crate::config::{SIDEBAR_MAX_W, SIDEBAR_MIN_W};
use crate::program_status::{ProgramState, ProgramSummary};
use crate::state::{Pane, State, TAB_H};
use crate::theme::{ChromePalette, color as rgb, elevate_selected};
use crate::ui::app_icon::{
    AppKind, app_icon, custom_app_icon, detect_app, pane_app_kind, stacked_icon,
};
use crate::ui::icons::{plus_icon, settings_icon, sidebar_icon};

const PIN_BACKING: &[Beat] = &[
    Beat::new(0.0),
    Beat::new(0.12),
    Beat::new(0.22).opacity(0.0).easing(Easing::EASE_OUT),
];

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

fn circle_path(x: f32, y: f32, radius: f32) -> Path {
    Path::arc([x, y], radius, 0.0, std::f32::consts::TAU)
}

pub(crate) fn status_icon(
    bell: bool,
    working: bool,
    unread: bool,
    pal: &ChromePalette,
) -> Option<El> {
    let shape = if bell {
        let amber = pal.attention;
        Shape::new()
            .stroke_path(&circle_path(7.0, 7.0, 4.8), 1.5, LineCap::Round, amber)
            .rounded_rect([5.3, 5.3, 3.4, 3.4], 1.7, amber)
    } else if working {
        Shape::new().stroke_path(
            &Path::arc([7.0, 7.0], 4.8, -1.3, 4.35),
            1.7,
            LineCap::Round,
            pal.text,
        )
    } else if unread {
        Shape::new()
            .rounded_rect([2.0, 2.0, 10.0, 10.0], 5.0, pal.text)
            .stroke_svg(
                "M4.7 7.1 L6.4 8.8 L9.5 5.3",
                1.35,
                LineCap::Round,
                pal.card_bg,
            )
    } else {
        return None;
    };
    Some(
        canvas(shape.view_box(14.0, 14.0))
            .w(14.0)
            .h(14.0)
            .a11y_hidden(),
    )
}

pub(crate) fn program_status_icon(status: &ProgramSummary, pal: &ChromePalette) -> Option<El> {
    let shape = match status.state {
        ProgramState::Blocked => {
            let amber = pal.attention;
            Shape::new()
                .stroke_path(&circle_path(7.0, 7.0, 4.8), 1.5, LineCap::Round, amber)
                .rounded_rect([5.3, 5.3, 3.4, 3.4], 1.7, amber)
        }
        ProgramState::Error => Shape::new()
            .rounded_rect([2.0, 2.0, 10.0, 10.0], 5.0, pal.danger)
            .stroke_svg(
                "M4.8 4.8 L9.2 9.2 M9.2 4.8 L4.8 9.2",
                1.35,
                LineCap::Round,
                pal.card_bg,
            ),
        ProgramState::Working => Shape::new().stroke_path(
            &Path::arc([7.0, 7.0], 4.8, -1.3, 4.35),
            1.7,
            LineCap::Round,
            pal.text,
        ),
        ProgramState::Done => Shape::new()
            .rounded_rect([2.0, 2.0, 10.0, 10.0], 5.0, pal.text)
            .stroke_svg(
                "M4.7 7.1 L6.4 8.8 L9.5 5.3",
                1.35,
                LineCap::Round,
                pal.card_bg,
            ),
        ProgramState::Idle => return None,
    };
    Some(
        canvas(shape.view_box(14.0, 14.0))
            .w(14.0)
            .h(14.0)
            .a11y_hidden(),
    )
}

fn status_priority(state: ProgramState) -> u8 {
    match state {
        ProgramState::Blocked => 0,
        ProgramState::Error => 1,
        ProgramState::Working => 2,
        ProgramState::Done => 3,
        ProgramState::Idle => 4,
    }
}

/// OSC 9;4 progress reported by a pane in `group`, preferring a failure over running work.
pub(crate) fn group_osc_progress(
    s: &State,
    group: usize,
) -> Option<(ghostty_vt::terminal::ProgressState, Option<u8>)> {
    use ghostty_vt::terminal::ProgressState;
    let rank = |state: ProgressState| match state {
        ProgressState::Error => 0,
        ProgressState::Pause => 1,
        ProgressState::Set => 2,
        ProgressState::Indeterminate => 3,
        ProgressState::Remove => 4,
    };
    s.panes
        .iter()
        .filter(|pane| pane.group == group)
        .filter_map(|pane| pane.session.osc_progress())
        .min_by_key(|(state, _)| rank(*state))
}

pub(crate) fn osc_progress_icon(
    state: ghostty_vt::terminal::ProgressState,
    progress: Option<u8>,
    pal: &ChromePalette,
) -> Option<El> {
    use ghostty_vt::terminal::ProgressState;
    let arc = |from: f32, to: f32, color: Color| {
        Shape::new().stroke_path(
            &Path::arc([7.0, 7.0], 4.8, from, to),
            1.7,
            LineCap::Round,
            color,
        )
    };
    let shape = match state {
        ProgressState::Remove => return None,
        ProgressState::Set => {
            let frac = (progress.unwrap_or(0) as f32 / 100.0).clamp(0.0, 1.0);
            if frac <= 0.0 {
                Shape::new().stroke_path(
                    &circle_path(7.0, 7.0, 4.8),
                    1.2,
                    LineCap::Round,
                    pal.text_muted,
                )
            } else {
                arc(-1.3, -1.3 + 4.35 * frac, pal.text)
            }
        }
        ProgressState::Indeterminate => arc(-1.3, 0.4, pal.text),
        ProgressState::Pause => Shape::new().stroke_path(
            &circle_path(7.0, 7.0, 4.8),
            1.5,
            LineCap::Round,
            pal.text_muted,
        ),
        ProgressState::Error => {
            Shape::new().stroke_path(&circle_path(7.0, 7.0, 4.8), 1.7, LineCap::Round, pal.danger)
        }
    };
    Some(
        canvas(shape.view_box(14.0, 14.0))
            .w(14.0)
            .h(14.0)
            .a11y_hidden(),
    )
}

pub(crate) fn group_program_status(s: &State, group: usize) -> Option<ProgramSummary> {
    s.panes
        .iter()
        .filter(|pane| pane.group == group)
        .filter_map(|pane| pane.session.program_status())
        .min_by_key(|status| status_priority(status.state))
}

fn group_app_kind(s: &State, group: usize) -> AppKind {
    for pane in s.panes.iter().filter(|pane| pane.group == group) {
        let app = pane
            .session
            .program_status()
            .and_then(|summary| summary.app);
        let kind = detect_app(app.as_deref(), None, "");
        if kind != AppKind::Shell {
            return kind;
        }
    }
    for pane in s.panes.iter().filter(|pane| pane.group == group) {
        let kind = detect_app(None, pane.session.foreground_command(), "");
        if kind != AppKind::Shell {
            return kind;
        }
    }
    for pane in s.panes.iter().filter(|pane| pane.group == group) {
        let kind = detect_app(None, None, &pane.title);
        if kind != AppKind::Shell {
            return kind;
        }
    }
    AppKind::Shell
}

pub(crate) fn group_working(s: &State, group: usize) -> bool {
    let running = s
        .panes
        .iter()
        .any(|pane| pane.group == group && pane.session.foreground_command().is_some());
    running
        && s.tabs
            .get(&group)
            .and_then(|meta| meta.last_output)
            .is_some_and(|at| at.elapsed() < Duration::from_secs(4))
}

fn group_needs_you(s: &State, group: usize) -> bool {
    s.panes.iter().any(|pane| pane.group == group && pane.bell)
        || group_program_status(s, group)
            .is_some_and(|status| status.state == ProgramState::Blocked)
}

fn compact_message(message: &str) -> String {
    const LIMIT: usize = 56;
    let mut chars = message.chars();
    let mut out: String = chars.by_ref().take(LIMIT).collect();
    if chars.next().is_some() {
        out.push('…');
    }
    out
}

/// A compact rounded badge pill in one of the plugin tones.
pub(crate) fn badge_pill(
    key: String,
    label: &str,
    tone: &str,
    dark: bool,
    on_click: Option<impl Fn(&mut State, &mut rune::Tx) + 'static>,
) -> El {
    let ink = |base: [u8; 3], light: [u8; 3]| rgb(if dark { base } else { light });
    let (fill, ink) = match tone {
        "info" => (
            rgb([37, 99, 235]).alpha(0.16),
            ink([147, 183, 250], [29, 78, 216]),
        ),
        "success" | "ok" => (
            rgb([22, 163, 74]).alpha(0.16),
            ink([134, 226, 170], [21, 128, 61]),
        ),
        "warning" | "warn" => (
            rgb([217, 119, 6]).alpha(0.18),
            ink([252, 196, 110], [180, 83, 9]),
        ),
        "danger" | "error" => (
            rgb([220, 38, 38]).alpha(0.16),
            ink([252, 150, 150], [185, 28, 28]),
        ),
        _ => (
            if dark {
                Color::WHITE.alpha(0.10)
            } else {
                Color::BLACK.alpha(0.07)
            },
            if dark {
                Color::WHITE.alpha(0.72)
            } else {
                Color::BLACK.alpha(0.60)
            },
        ),
    };
    let mut pill = row()
        .key(key)
        .h(17.0)
        .px(6.0)
        .center()
        .radius(8.5)
        .fill(fill)
        .child(
            text(label.to_string())
                .font(TextStyle::new(10.0, 580.0))
                .color(ink),
        );
    if let Some(on_click) = on_click {
        pill = pill
            .hover(fill.alpha(0.85))
            .label(label.to_string())
            .on_press(move |s: &mut State, tx: &mut rune::Tx| on_click(s, tx));
    } else {
        pill = pill.a11y_hidden();
    }
    pill
}

pub(super) fn header_row(pal: &ChromePalette) -> El {
    row()
        .w_full()
        .h(TAB_H)
        .center_y()
        .gap(8.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], pal.divider)
}

/// Compact CPU/memory label for a pane header or sidebar row.
pub(super) fn usage_label(cpu: f32, rss_kb: u64) -> String {
    let mem = if rss_kb >= 1024 * 1024 {
        format!("{:.1}G", rss_kb as f32 / (1024.0 * 1024.0))
    } else if rss_kb >= 1024 {
        format!("{:.0}M", rss_kb as f32 / 1024.0)
    } else {
        format!("{rss_kb}K")
    };
    format!("{cpu:.0}% {mem}")
}

pub(super) fn header_title(name: String, pal: &ChromePalette) -> El {
    text(name)
        .font(TextStyle::new(13.0, 600.0))
        .color(pal.text)
        .truncate()
        .shrink()
        .min_w(0.0)
}

pub(super) fn header_subtitle(name: String, pal: &ChromePalette) -> El {
    text(name)
        .font(TextStyle::new(12.0, 420.0))
        .color(pal.text_muted)
        .truncate()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
}

/// A pane-specific front icon: a plugin-registered custom icon wins over built-in detection.
pub(super) fn pane_front_icon(s: &State, pane: &Pane, slot: &str, size: f32, dark: bool) -> El {
    let command = pane
        .session
        .foreground_command()
        .map(str::to_string)
        .or_else(|| pane.session.program_status().and_then(|status| status.app));
    if let Some(reg) = s.plugins.matching_app_icon(command.as_deref(), &pane.title) {
        return custom_app_icon(&reg, slot, size, dark);
    }
    app_icon(pane_app_kind(pane), slot, size, dark)
}

/// The session's front icon: a plugin-registered custom icon wins over built-in detection.
pub(crate) fn group_front_icon(s: &State, group: usize, slot: &str, size: f32, dark: bool) -> El {
    if group == s.active_group() && s.panes.iter().filter(|pane| pane.group == group).count() > 1 {
        return pane_front_icon(s, &s.panes[s.active], slot, size, dark);
    }

    let first = s.first_in_group(group).map(|i| &s.panes[i]);
    let command = first
        .and_then(|pane| pane.session.foreground_command().map(str::to_string))
        .or_else(|| first.and_then(|pane| pane.session.program_status().and_then(|p| p.app)));
    let title = s.tab_display_title(group);
    if let Some(reg) = s.plugins.matching_app_icon(command.as_deref(), &title) {
        return custom_app_icon(&reg, slot, size, dark);
    }
    app_icon(group_app_kind(s, group), slot, size, dark)
}

/// The tab icon, stacked when the tab contains several panes.
pub(crate) fn group_icon(s: &State, group: usize, slot: &str, size: f32, dark: bool) -> El {
    let count = s.panes.iter().filter(|pane| pane.group == group).count();
    let front = group_front_icon(s, group, slot, size, dark);
    stacked_icon(front, slot, size, count, dark)
}

fn section_header(title: &'static str, count: usize, needs: usize, pal: &ChromePalette) -> El {
    let mut header = row()
        .w_full()
        .h(22.0)
        .px(10.0)
        .center_y()
        .gap(5.0)
        .child(
            text(title)
                .font(TextStyle::new(11.5, 650.0))
                .color(pal.text_muted),
        )
        .child(
            text(count.to_string())
                .font(TextStyle::new(11.5, 500.0))
                .color(pal.text_faint),
        )
        .child(col().grow(1.0).min_w(0.0));
    if needs > 0 {
        header = header.child(
            text(format!("{needs} needs you"))
                .font(TextStyle::new(11.0, 560.0))
                .color(pal.attention),
        );
    }
    header
}

pub(super) fn rename_input(s: &State, k: &Kit) -> El {
    TextInput::new(&s.rename_edit)
        .label("Rename session")
        .height(24.0)
        .width(None)
        .on_edit(|s: &mut State| &mut s.rename_edit)
        .build(k)
        .key("sidebar-rename-input")
        .grow(1.0)
        .min_w(0.0)
}

/// Aggregate CPU and memory for all panes in one tab.
fn usage_badge(s: &State, group: usize, pal: &ChromePalette) -> Option<El> {
    let mut cpu = 0.0f32;
    let mut rss = 0u64;
    let mut any = false;
    for pane in s.panes.iter().filter(|pane| pane.group == group) {
        if let Some(value) = pane.cpu_percent {
            cpu += value;
            any = true;
        }
        if let Some(value) = pane.rss_kb {
            rss += value;
            any = true;
        }
    }
    any.then(|| {
        text(usage_label(cpu, rss))
            .key(format!("sidebar-usage-{group}"))
            .font(TextStyle::new(10.0, 430.0))
            .color(pal.text_faint)
    })
}

fn session_row(s: &State, group: usize, k: &Kit, pal: &ChromePalette) -> El {
    let active = group == s.active_group();
    let panes = s.panes.iter().filter(|pane| pane.group == group).count();
    let bell = s.panes.iter().any(|pane| pane.group == group && pane.bell);
    let program = group_program_status(s, group);
    let meta = s.tabs.get(&group);
    let unread = meta.is_some_and(|meta| meta.unread);
    let working = group_working(s, group);
    let age = meta
        .map(|meta| format_age(meta.last_activity.elapsed()))
        .unwrap_or_else(|| String::from("now"));
    let title = s.tab_display_title(group);
    let a11y_title = if panes > 1 {
        format!("{title}, {panes} panes")
    } else {
        title.clone()
    };
    let emphasized = active
        || unread
        || bell
        || program.as_ref().is_some_and(|status| {
            matches!(status.state, ProgramState::Blocked | ProgramState::Error)
        });

    let content: El = if s.renaming_group == Some(group) {
        rename_input(s, k)
    } else {
        let mut content_row = row()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .center_y()
            .gap(8.0)
            .child(group_icon(
                s,
                group,
                &format!("sidebar-app-icon-{group}"),
                18.0,
                k.dark,
            ))
            .child(
                text(title)
                    .font(TextStyle::new(13.0, if emphasized { 600.0 } else { 440.0 }))
                    .color(if emphasized { pal.text } else { pal.text_muted })
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0),
            )
            .children(
                s.plugins
                    .sidebar_badges(group)
                    .into_iter()
                    .map(|(badge_id, badge)| {
                        badge_pill(
                            format!("sidebar-badge-{group}-{badge_id}"),
                            &badge.text,
                            &badge.tone,
                            k.dark,
                            None::<fn(&mut State, &mut rune::Tx)>,
                        )
                    })
                    .collect::<Vec<El>>(),
            )
            .children(usage_badge(s, group, pal))
            .child(
                text(age)
                    .font(TextStyle::new(11.0, 430.0))
                    .color(pal.text_faint),
            );
        let trailing = if s.hovered_tab == Some(group) && s.panes.len() > 1 {
            Some(
                row()
                    .key(format!("sidebar-tab-close-{group}"))
                    .w(16.0)
                    .h(16.0)
                    .center()
                    .radius(4.0)
                    .hover(pal.row_press)
                    .on_press(move |s: &mut State, _tx: &mut rune::Tx| {
                        s.close_group_or_confirm(group)
                    })
                    .help("Close tab (⌘W)")
                    .child(crate::ui::icons::close_icon(11.0, pal.text_muted)),
            )
        } else if let Some(status) = &program {
            program_status_icon(status, pal)
        } else {
            status_icon(bell, working, unread, pal)
        };
        if let Some(trailing) = trailing {
            content_row = content_row.child(trailing);
        }
        content_row
    };

    let row_el = row()
        .key(format!("sidebar-tab-{group}"))
        .matched(format!("sidebar-session-{group}"))
        .matched_crop()
        .motion(rune::tok::motion::SNAPPY)
        .transition(rune::Transition::none())
        .w_full()
        .h(32.0)
        .px(10.0)
        .radius(8.0)
        .gap(8.0)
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
                s.hovered_tab = Some(group);
            } else if s.hovered_tab == Some(group) {
                s.hovered_tab = None;
            }
        })
        .on_double_press(move |s: &mut State, tx: &mut rune::Tx| {
            s.begin_rename_group(group);
            tx.focus_when_shown("sidebar-rename-input", false);
        })
        .on_secondary_press_local(move |s: &mut State, ev, tx| {
            crate::ui::tab_bar::tab_menu(s, group, ev.window(), tx);
        });
    let row_el = if meta.is_some_and(|meta| meta.pin_changed) {
        let backing_fill = if active {
            pal.row_selected
        } else {
            pal.sidebar_bg.alpha(1.0)
        };
        row_el
            .child(
                el().key(format!("pin-backing-{group}"))
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .radius(8.0)
                    .fill(backing_fill)
                    .a11y_hidden()
                    .transition(rune::Transition::none())
                    .sequence(Sequence::new(PIN_BACKING)),
            )
            .child(content)
    } else {
        row_el.child(content)
    };
    let row_el = row_el.border(
        1.0,
        if active {
            pal.row_selected_border
        } else {
            Color::TRANSPARENT
        },
    );
    let row_el = crate::ui::reorder::tab_drag_target(row_el, group, true);
    let row_el = if let Some(hint) =
        crate::ui::reorder::hint_overlay(s, crate::ui::reorder::Item::Tab(group), k.c.text_accent)
    {
        row_el.child(hint)
    } else {
        row_el
    };
    if active {
        elevate_selected(row_el, k, k.dark)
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
    pal: &ChromePalette,
) -> El {
    col()
        .key(key)
        .motion(rune::tok::motion::SNAPPY)
        .transition(rune::Transition::none())
        .w_full()
        .gap(3.0)
        .child(
            section_header(title, groups.len(), needs, pal)
                .key(format!("{key}-heading"))
                .motion(rune::tok::motion::SNAPPY)
                .transition(rune::Transition::opacity()),
        )
        .children(groups.iter().map(|group| session_row(s, *group, k, pal)))
}

pub(crate) fn sidebar_resize_handle(pal: ChromePalette) -> El {
    el().key("sidebar-resize-handle")
        .w(6.0)
        .h_full()
        .center()
        .hit()
        .cursor(Cursor::ResizeColumn)
        .fill(Color::TRANSPARENT)
        .hover(pal.row_hover)
        .press(pal.row_press)
        .help("Drag to resize sidebar (double-click to reset)")
        .on_drag(|s: &mut State, drag, tx| match drag.phase {
            Phase::Down => tx.live_only(),
            Phase::Move => {
                let [x, _] = drag.window_point();
                if !s.set_sidebar_width(x) {
                    tx.live_only();
                }
            }
            Phase::Up => {
                s.persist_config();
                tx.live_only();
            }
        })
        .on_drag_end(|s: &mut State, _outcome, tx| {
            s.persist_config();
            tx.live_only();
        })
        .on_double_press(|s: &mut State, _tx: &mut rune::Tx| {
            s.reset_sidebar_width();
        })
}

pub(crate) fn sidebar(s: &State, k: &Kit, pal: ChromePalette, inset: f32) -> El {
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
        .filter(|group| group_needs_you(s, **group))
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
            .filter(|group| group_needs_you(s, **group))
            .count();
        list = list.child(section(
            "sidebar-section-pinned",
            "Pinned",
            &pinned,
            pinned_needs,
            s,
            k,
            &pal,
        ));
    }
    list = list.child(section(
        "sidebar-section-sessions",
        "Sessions",
        &unpinned,
        needs,
        s,
        k,
        &pal,
    ));

    let session_count = groups.len();
    col()
        .key("sidebar")
        .w(s.config.sidebar_width.clamp(SIDEBAR_MIN_W, SIDEBAR_MAX_W))
        .h_full()
        .child(
            row()
                .key("sidebar-top")
                .w_full()
                .pt(6.0)
                .h(46.0)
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
                                .hover(pal.row_hover)
                                .press(pal.row_press)
                                .on_press(|s: &mut State, tx: &mut rune::Tx| s.toggle_sidebar(tx))
                                .help("Hide sidebar (⌘B)")
                                .child(sidebar_icon(14.5, pal.text_muted)),
                        )
                        .child(
                            row()
                                .key("tab-new")
                                .w(28.0)
                                .h(28.0)
                                .center()
                                .radius(7.0)
                                .hover(pal.row_hover)
                                .press(pal.row_press)
                                .on_press(|s: &mut State, tx: &mut rune::Tx| {
                                    s.new_tab();
                                    s.notify_action("New tab", tx);
                                })
                                .help("New tab (⌘T)")
                                .child(plus_icon(13.5, pal.text_muted)),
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
                .border_sides([1.0, 0.0, 0.0, 0.0], pal.divider)
                .child(
                    text(if session_count == 1 {
                        String::from("1 session")
                    } else {
                        format!("{session_count} sessions")
                    })
                    .font(TextStyle::new(11.0, 430.0))
                    .color(pal.text_faint),
                )
                .child(col().grow(1.0).min_w(0.0))
                .child(
                    row()
                        .key("tab-settings")
                        .w(28.0)
                        .h(28.0)
                        .center()
                        .radius(7.0)
                        .hover(pal.row_hover)
                        .press(pal.row_press)
                        .on_press(|s: &mut State, tx: &mut rune::Tx| s.open_settings(tx))
                        .help("Settings (⌘,)")
                        .child(settings_icon(14.0, pal.text_muted)),
                ),
        )
}

/// Window controls needed above split cards when the sidebar is hidden, without repeating
/// the session title each card already carries.
pub(crate) fn split_traffic_chrome(pal: &ChromePalette, traffic_inset: f32) -> El {
    fn chrome_button(
        key: &'static str,
        help: &'static str,
        icon: El,
        pal: &ChromePalette,
        action: impl Fn(&mut State, &mut rune::Tx) + 'static,
    ) -> El {
        row()
            .key(key)
            .w(28.0)
            .h(28.0)
            .center()
            .radius(7.0)
            .hover(pal.row_hover)
            .press(pal.row_press)
            .on_press(action)
            .help(help)
            .child(icon)
    }

    row()
        .key("split-traffic-chrome")
        .w_full()
        .h(TAB_H)
        .center_y()
        .gap(4.0)
        .pr(14.0)
        .window_drag()
        .child(col().key("traffic-space").w((traffic_inset - 4.0).max(0.0)))
        .child(chrome_button(
            "sidebar-toggle",
            "Show sidebar (⌘B)",
            sidebar_icon(14.5, pal.text_muted),
            pal,
            |s: &mut State, tx: &mut rune::Tx| s.toggle_sidebar(tx),
        ))
        .child(chrome_button(
            "tab-new",
            "New tab (⌘T)",
            plus_icon(13.5, pal.text_muted),
            pal,
            |s: &mut State, tx: &mut rune::Tx| {
                s.new_tab();
                s.notify_action("New tab", tx);
            },
        ))
        .child(
            col()
                .key("split-chrome-drag")
                .grow(1.0)
                .min_w(0.0)
                .window_drag(),
        )
        .child(chrome_button(
            "tab-settings",
            "Settings (⌘,)",
            settings_icon(14.0, pal.text_muted),
            pal,
            |s: &mut State, tx: &mut rune::Tx| s.open_settings(tx),
        ))
}

pub(crate) fn session_header(
    s: &State,
    pal: &ChromePalette,
    dark: bool,
    traffic_inset: Option<f32>,
) -> El {
    let group = s.active_group();
    let panes = s.panes.iter().filter(|pane| pane.group == group).count();
    let bell = s.panes.iter().any(|pane| pane.group == group && pane.bell);
    let program = group_program_status(s, group);
    let meta = s.tabs.get(&group);
    let age = meta
        .map(|meta| format_age(meta.last_activity.elapsed()))
        .unwrap_or_else(|| String::from("now"));
    let working = group_working(s, group);
    let status: Option<(String, Color)> = if let Some(program) = program {
        let label = match program.state {
            ProgramState::Working => program
                .progress
                .map(|progress| format!("Working · {progress}%"))
                .unwrap_or_else(|| format!("Working · {age}")),
            ProgramState::Done => format!("Done · {age}"),
            ProgramState::Idle => String::new(),
            ProgramState::Blocked | ProgramState::Error => {
                let label = program.label();
                program
                    .msg
                    .as_deref()
                    .map(|msg| format!("{label} · {}", compact_message(msg)))
                    .unwrap_or(label)
            }
        };
        if program.state == ProgramState::Idle {
            None
        } else {
            let color = match program.state {
                ProgramState::Blocked => pal.attention,
                ProgramState::Error => pal.danger,
                _ => pal.text_muted,
            };
            Some((label, color))
        }
    } else if bell {
        Some((String::from("Needs you"), pal.attention))
    } else if working {
        Some((format!("Working · {age}"), pal.text_muted))
    } else {
        None
    };

    let mut left = row()
        .key("session-header-left")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .center_y()
        .gap(8.0)
        .child(group_front_icon(s, group, "header-app-icon", 18.0, dark))
        .child(header_title(s.tab_display_title(group), pal));
    if let Some(subtitle) = s.tab_subtitle(group) {
        left = left.child(header_subtitle(subtitle, pal));
    }
    if panes > 1 {
        left = left.child(
            row()
                .h(20.0)
                .px(7.0)
                .center()
                .radius(10.0)
                .fill(pal.row_hover)
                .child(
                    text(format!("{panes} panes"))
                        .font(TextStyle::new(10.5, 540.0))
                        .color(pal.text_muted),
                ),
        );
    }

    let mut header = header_row(pal)
        .key("session-header")
        .animated_changes()
        .window_drag();
    if traffic_inset.is_some() {
        header = header.pl(0.0).pr(14.0);
    } else {
        header = header.px(14.0);
    }

    if let Some(inset) = traffic_inset {
        header = header.child(
            row()
                .key("session-header-actions")
                .center_y()
                .gap(4.0)
                // The card starts 6 pt into the window; this puts the first control at x=80,
                // just beyond the traffic lights' 4 pt clearance zone.
                .child(col().key("traffic-space").w((inset - 4.0).max(0.0)))
                .child(
                    row()
                        .key("sidebar-toggle")
                        .w(28.0)
                        .h(28.0)
                        .center()
                        .radius(7.0)
                        .hover(pal.row_hover)
                        .press(pal.row_press)
                        .on_press(|s: &mut State, tx: &mut rune::Tx| s.toggle_sidebar(tx))
                        .help("Show sidebar (⌘B)")
                        .child(sidebar_icon(14.5, pal.text_muted)),
                )
                .child(
                    row()
                        .key("tab-new")
                        .w(28.0)
                        .h(28.0)
                        .center()
                        .radius(7.0)
                        .hover(pal.row_hover)
                        .press(pal.row_press)
                        .on_press(|s: &mut State, tx: &mut rune::Tx| {
                            s.new_tab();
                            s.notify_action("New tab", tx);
                        })
                        .help("New tab (⌘T)")
                        .child(plus_icon(13.5, pal.text_muted)),
                ),
        );
    }

    header = header.child(left);
    let badge_budget = (s.pane_area[0] / 3.0).min(260.0);
    if let Some(badge) = crate::ui::git_badge::git_badge(s, s.active, pal, badge_budget) {
        header = header.child(badge);
    }
    if let Some((label, color)) = status {
        header = header.child(
            text(label.clone())
                .font(TextStyle::new(11.5, 480.0))
                .color(color)
                .shrink()
                .min_w(0.0)
                .truncate()
                .help(label),
        );
    }
    for (badge_id, badge) in s.plugins.header_badges() {
        let id = badge_id.clone();
        let clickable = badge.on_click.is_some();
        let mut pill = badge_pill(
            format!("header-badge-{badge_id}"),
            &badge.text,
            &badge.tone,
            dark,
            if clickable {
                Some(move |s: &mut State, tx: &mut rune::Tx| {
                    s.plugins.click_header_badge(&id);
                    let effects = s.plugins.take_effects();
                    s.apply_plugin_effects(effects, tx);
                })
            } else {
                None
            },
        );
        if !badge.tooltip.is_empty() {
            pill = pill.help(badge.tooltip.clone());
        }
        header = header.child(pill);
    }
    for button in crate::ui::pane_card::pane_actions(
        s,
        s.active,
        *pal,
        s.pane_area[0].max(s.panes[s.active].grid[2]),
        false,
    ) {
        header = header.child(button);
    }
    if traffic_inset.is_some() {
        header = header.child(
            row()
                .key("tab-settings")
                .w(28.0)
                .h(28.0)
                .center()
                .radius(7.0)
                .hover(pal.row_hover)
                .press(pal.row_press)
                .on_press(|s: &mut State, tx: &mut rune::Tx| s.open_settings(tx))
                .help("Settings (⌘,)")
                .child(settings_icon(14.0, pal.text_muted)),
        );
    }
    header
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
