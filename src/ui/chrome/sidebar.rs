use std::time::Duration;

use rune::{
    Beat, Color, Cursor, Easing, El, LineCap, Path, Phase, ScrollSpec, Sequence, Shape, TextStyle,
    canvas, col, el, icon, row, text,
};
use rune_kit::{Kit, TextInput};

use crate::app::state::{Pane, State, TAB_H};
use crate::config::theme::{ChromePalette, color as rgb, elevate_selected};
use crate::config::{SIDEBAR_MAX_W, SIDEBAR_MIN_W};
use crate::terminal::program_status::{ProgramState, ProgramSummary};
use crate::ui::icons::{plus_icon, sidebar_icon};
use crate::ui::terminal::app_icon::{
    AppKind, app_icon, custom_app_icon, detect_app, pane_app_kind, stacked_icon,
};

const PIN_BACKING: &[Beat] = &[
    Beat::new(0.0),
    Beat::new(0.12),
    Beat::new(0.22).opacity(0.0).easing(Easing::EASE_OUT),
];

const SESSION_GAP: f32 = 6.0;
const SESSION_HEADER_H: f32 = 24.0;
const SESSION_HEADER_GAP: f32 = 2.0;
const TAB_ROW_H: f32 = 32.0;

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

fn status_priority(state: ProgramState) -> u8 {
    match state {
        ProgramState::Blocked => 0,
        ProgramState::Error => 1,
        ProgramState::Working => 2,
        ProgramState::Done => 3,
        ProgramState::Idle => 4,
    }
}

pub(crate) fn group_program_status(s: &State, group: usize) -> Option<ProgramSummary> {
    s.panes
        .iter()
        .filter(|pane| pane.group == group)
        .filter_map(|pane| pane.session.program_status())
        .min_by_key(|status| status_priority(status.state))
}

pub(crate) fn group_app_kind(s: &State, group: usize) -> AppKind {
    let chat_kind = if s.active_group() == group {
        s.tab_title_pane(group)
            .and_then(|pane| pane.chat.as_ref())
            .and_then(|chat| chat.kind)
    } else {
        s.chat_in_group(group).and_then(|chat| chat.kind)
    };
    if let Some(kind) = chat_kind {
        return kind;
    }
    for pane in s.panes.iter().filter(|pane| pane.group == group) {
        let app = pane.session.current_app();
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
    // The command the shell says is running names the program even when the
    // foreground process is an unrecognized wrapper or a shared process group.
    for pane in s.panes.iter().filter(|pane| pane.group == group) {
        let kind = detect_app(None, pane.session.running_command(), "");
        if kind != AppKind::Shell {
            return kind;
        }
    }
    for pane in s.panes.iter().filter(|pane| pane.group == group) {
        let kind = detect_app(None, None, pane.session.icon_title(&pane.title));
        if kind != AppKind::Shell {
            return kind;
        }
    }
    AppKind::Shell
}

pub(crate) fn group_working(s: &State, group: usize) -> bool {
    s.panes
        .iter()
        .filter(|pane| pane.group == group)
        .any(|pane| {
            if crate::ui::terminal::app_icon::pane_app_kind(pane).is_agent() {
                // A recognized agent's recency lives in its own fallback state, so an
                // acknowledged finished agent never keeps a generic ring spinning.
                pane.agent_output.is_some()
            } else {
                pane.session.foreground_command().is_some()
                    && s.tabs
                        .get(&group)
                        .and_then(|meta| meta.last_output)
                        .is_some_and(|at| at.elapsed() < Pane::AGENT_RECENT)
            }
        })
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

pub(crate) fn header_row(_pal: &ChromePalette) -> El {
    row().w_full().h(TAB_H).center_y().gap(8.0)
}

/// Compact CPU/memory label for a pane header or sidebar row.
pub(crate) fn usage_label(cpu: f32, rss_kb: u64) -> String {
    let mem = if rss_kb >= 1024 * 1024 {
        format!("{:.1}G", rss_kb as f32 / (1024.0 * 1024.0))
    } else if rss_kb >= 1024 {
        format!("{:.0}M", rss_kb as f32 / 1024.0)
    } else {
        format!("{rss_kb}K")
    };
    format!("{cpu:.0}% {mem}")
}

pub(crate) fn header_title(name: String, pal: &ChromePalette) -> El {
    text(name)
        .font(TextStyle::new(13.0, 600.0))
        .color(pal.text)
        .truncate()
        .shrink()
        .min_w(0.0)
}

pub(crate) fn header_subtitle(name: String, pal: &ChromePalette) -> El {
    text(name)
        .font(TextStyle::new(12.0, 420.0))
        .color(pal.text_muted)
        .truncate()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
}

/// A pane-specific front icon: a plugin-registered custom icon wins over built-in detection.
pub(crate) fn pane_front_icon(s: &State, pane: &Pane, slot: &str, size: f32, dark: bool) -> El {
    if let Some(kind) = pane.chat.as_ref().and_then(|chat| chat.kind) {
        return app_icon(kind, slot, size, dark);
    }
    let command = pane
        .session
        .foreground_command()
        .map(str::to_string)
        .or_else(|| pane.session.current_app());
    if let Some(reg) = s.plugins.matching_app_icon(command.as_deref(), &pane.title) {
        return custom_app_icon(&reg, slot, size, dark);
    }
    app_icon(pane_app_kind(pane), slot, size, dark)
}

/// The session's front icon: a plugin-registered custom icon wins over built-in detection.
pub(crate) fn group_front_icon(s: &State, group: usize, slot: &str, size: f32, dark: bool) -> El {
    // A reattaching tab keeps the last icon its live host observably reported instead of
    // flashing a shell while the snapshot is still in flight.
    if let Some(kind) = s.reconnecting_tab_icon(group) {
        return app_icon(kind, slot, size, dark);
    }
    let chat_kind = if group == s.active_group() {
        s.tab_title_pane(group)
            .and_then(|pane| pane.chat.as_ref())
            .and_then(|chat| chat.kind)
    } else {
        s.chat_in_group(group).and_then(|chat| chat.kind)
    };
    if let Some(kind) = chat_kind {
        return app_icon(kind, slot, size, dark);
    }
    if group == s.active_group() && s.panes.iter().filter(|pane| pane.group == group).count() > 1 {
        return pane_front_icon(s, &s.panes[s.active], slot, size, dark);
    }

    let first = s.first_in_group(group).map(|i| &s.panes[i]);
    let command = first
        .and_then(|pane| pane.session.foreground_command().map(str::to_string))
        .or_else(|| first.and_then(|pane| pane.session.current_app()));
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

pub(crate) fn rename_input(s: &State, k: &Kit, group: usize) -> El {
    TextInput::new(&s.rename_edit)
        .label("Rename tab")
        .height(24.0)
        .width(None)
        .on_edit(|s: &mut State| &mut s.rename_edit)
        .on_focus_change(move |s: &mut State, focused, _| {
            // In-window blur ends the edit instead of leaving a dead field behind;
            // window deactivation does not fire this, so the draft survives it.
            if !focused && s.renaming_group == Some(group) {
                s.cancel_rename();
            }
        })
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

/// The row shell live and saved session tabs share: one 32pt lane with the selection,
/// hover and keyboard treatment of a sidebar tab.
fn tab_surface(k: &Kit, pal: &ChromePalette, active: bool, label: String) -> El {
    row()
        .w_full()
        .h(TAB_ROW_H)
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
        .label(label.clone())
        .help(label)
        .role("tab")
        .a11y_selected(active)
        .focusable(true)
        .keyboard_focus_only()
        .focus_ring(2.0, -2.0, k.c.border_focus)
}

fn session_row(s: &State, group: usize, k: &Kit, pal: &ChromePalette) -> El {
    // While renaming, the row is a plain input lane: none of the tab's press, drag,
    // menu or hover wiring exists to fight the field's own gestures.
    if s.renaming_group == Some(group) {
        return row()
            .key(format!("sidebar-tab-{group}"))
            .w_full()
            .h(TAB_ROW_H)
            .px(6.0)
            .center_y()
            .child(rename_input(s, k, group));
    }
    let active = group == s.active_group();
    let panes = s.panes.iter().filter(|pane| pane.group == group).count();
    let bell = s.panes.iter().any(|pane| pane.group == group && pane.bell);
    let activity = crate::ui::chrome::tab_activity::group_activity(s, group);
    let meta = s.tabs.get(&group);
    let unread = meta.is_some_and(|meta| meta.unread);
    let pinned = meta.is_some_and(|meta| meta.pinned);
    let title = s.tab_display_title(group);
    let cwd_prefix = s.tab_cwd_prefix(group);
    let mut a11y_title = if panes > 1 {
        format!("{title}, {panes} panes")
    } else {
        title.clone()
    };
    if let Some((signal, heuristic)) = activity {
        let status = crate::ui::chrome::tab_activity::activity_label(signal, heuristic);
        if !status.is_empty() {
            a11y_title.push_str(&format!(", {status}"));
        }
    }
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

    let slot = format!("sidebar-app-icon-{group}");
    let content: El = {
        let mut content_row = row()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .center_y()
            .gap(8.0)
            .child({
                let mut icon = group_icon(s, group, &slot, 18.0, k.dark);
                let knockout = if active {
                    pal.row_selected.alpha(1.0)
                } else {
                    pal.sidebar_bg.alpha(1.0)
                };
                if let Some(dot) = crate::ui::chrome::tab_activity::done_overlay(
                    activity, &slot, 18.0, k.dark, knockout,
                ) {
                    icon = icon.child(dot);
                }
                icon
            })
            .child({
                let weight = if emphasized { 600.0 } else { 440.0 };
                let color = if emphasized { pal.text } else { pal.text_muted };
                let (label, spans) = match cwd_prefix.as_deref() {
                    Some(cwd) => {
                        let start = title.len() + 2;
                        (
                            format!("{title}  {cwd}"),
                            vec![
                                rune::Span::new(0, title.len()).weight(weight).color(color),
                                rune::Span::new(start, start + cwd.len())
                                    .weight(420.0)
                                    .size(12.0)
                                    .color(pal.text_muted),
                            ],
                        )
                    }
                    None => (
                        title.clone(),
                        vec![
                            rune::Span::new(0, usize::MAX >> 1)
                                .weight(weight)
                                .color(color),
                        ],
                    ),
                };
                rune::rich(label, spans)
                    .key(format!("sidebar-tab-label-{group}"))
                    .font(TextStyle::new(13.0, weight))
                    .color(color)
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0)
            })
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
            .children(usage_badge(s, group, pal));
        if pinned {
            content_row = content_row.child(
                crate::ui::icons::pin_icon(12.0, pal.text_muted)
                    .key(format!("sidebar-pin-{group}")),
            );
        }
        let trailing = if s.hovered_tab == Some(crate::app::state::HoveredTab::Live(group))
            && s.can_close_tab()
        {
            Some(tab_close_button(
                format!("sidebar-tab-close-{group}"),
                format!("Close tab {title} in {}", s.session_name),
                pal,
                move |s: &mut State, tx: &mut rune::Tx| {
                    s.close_group_or_confirm(group, tx);
                },
            ))
        } else {
            crate::ui::chrome::tab_activity::live_trailing(s, group, activity, &slot, k, pal)
        };
        if let Some(trailing) = trailing {
            content_row = content_row.child(trailing);
        }
        content_row
    };

    let row_el = tab_surface(k, pal, active, a11y_title)
        .key(format!("sidebar-tab-{group}"))
        .matched(format!("sidebar-session-{}-{group}", s.session_name))
        .matched_crop()
        .motion(rune::tok::motion::SNAPPY)
        .transition(
            rune::Transition::opacity()
                .combined(rune::Transition::offset(0.0, -6.0))
                .hold_layout()
                .springs(rune::tok::motion::pair::SNAP),
        )
        .on_press(move |s: &mut State, _tx: &mut rune::Tx| s.select_group(group))
        .on_hover_change(move |s: &mut State, inside, _tx: &mut rune::Tx| {
            if s.session_drag.is_some() {
                return;
            }
            if inside {
                s.hovered_tab = Some(crate::app::state::HoveredTab::Live(group));
            } else if s.hovered_tab == Some(crate::app::state::HoveredTab::Live(group)) {
                s.hovered_tab = None;
            }
        })
        .on_double_press(move |s: &mut State, _tx: &mut rune::Tx| {
            s.begin_rename_group(group);
        })
        .on_secondary_press_local(move |s: &mut State, ev, tx| {
            crate::ui::chrome::tab_bar::tab_menu(s, group, ev.window(), tx);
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
    let row_el = crate::ui::chrome::reorder::tab_drag_target(row_el, group, true);
    let row_el = if let Some(hint) = crate::ui::chrome::reorder::hint_overlay(
        s,
        crate::ui::chrome::reorder::Item::Tab(group),
        k.c.text_accent,
    ) {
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

/// The hover close button shared by live and saved sidebar rows: one look, one size,
/// with the row's identity in the key and the full label for accessibility.
fn tab_close_button(
    key: String,
    label: String,
    pal: &ChromePalette,
    action: impl Fn(&mut State, &mut rune::Tx) + 'static,
) -> El {
    row()
        .key(key)
        .w(20.0)
        .h(20.0)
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
        .label(label)
        .help("Close tab")
        .on_press(action)
        .child(crate::ui::icons::close_icon(11.0, pal.text_muted))
}

/// One saved-session row shared by real saved tabs and the plain-shell fallback of a
/// session without restorable tabs (`tab` is `None` there).
fn saved_tab_row(
    s: &State,
    session: &str,
    tab: Option<&crate::app::workspace::SavedTab>,
    k: &Kit,
    pal: &ChromePalette,
) -> El {
    let label = tab.map_or("shell", |tab| tab.display_label()).to_owned();
    // The cached kind was captured while the app was observably running; resume
    // records are history, not proof, so a stale record must never resurrect an icon.
    let kind = tab
        .and_then(|tab| tab.icon)
        .unwrap_or(crate::ui::terminal::app_icon::AppKind::Shell);
    let group = tab.map(|tab| tab.id);
    let key = group.map_or_else(|| String::from("shell"), |id| id.to_string());
    let panes = tab.map_or(1, |tab| tab.panes.len());
    let mut a11y = if panes > 1 {
        format!("{label}, {panes} panes")
    } else {
        label.clone()
    };
    let activity = tab.and_then(|tab| tab.activity);
    if let Some(signal) = activity {
        let status = crate::ui::chrome::tab_activity::activity_label(signal, false);
        if !status.is_empty() {
            a11y.push_str(&format!(", {status}"));
        }
    }
    let slot = format!("sidebar-saved-tab-icon-{session}-{key}");
    let session_name = session.to_string();
    let mut content_row = row()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .center_y()
        .gap(8.0)
        .child({
            let mut icon = stacked_icon(
                app_icon(kind, &slot, 18.0, k.dark),
                &slot,
                18.0,
                panes,
                k.dark,
            );
            if let Some(dot) = crate::ui::chrome::tab_activity::done_overlay(
                activity.map(|signal| (signal, false)),
                &slot,
                18.0,
                k.dark,
                pal.sidebar_bg.alpha(1.0),
            ) {
                icon = icon.child(dot);
            }
            icon
        })
        .child(
            text(label.clone())
                .font(TextStyle::new(13.0, 440.0))
                .color(pal.text_muted)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        );
    if tab.is_some_and(|tab| tab.pinned) {
        content_row = content_row.child(
            crate::ui::icons::pin_icon(12.0, pal.text_muted)
                .key(format!("sidebar-saved-pin-{session}-{key}")),
        );
    }
    let hover = crate::app::state::HoveredTab::Saved(session.to_string(), group);
    let hovered = s.hovered_tab.as_ref() == Some(&hover) && s.can_close_tab();
    if !hovered
        && let Some(signal) = activity
        && let Some(trailing) =
            crate::ui::chrome::tab_activity::activity_trailing(signal, &slot, k, pal)
    {
        content_row = content_row.child(trailing);
    }
    if hovered {
        let close_session = session.to_string();
        content_row = content_row.child(tab_close_button(
            format!("sidebar-saved-tab-close-{session}-{key}"),
            format!("Close tab {label} in {session}"),
            pal,
            move |s: &mut State, tx: &mut rune::Tx| {
                s.close_saved_tab_or_confirm(&close_session, group, tx);
            },
        ));
    }
    tab_surface(k, pal, false, a11y.clone())
        .key(format!("sidebar-saved-tab-{session}-{key}"))
        .motion(rune::tok::motion::SNAPPY)
        .transition(
            rune::Transition::opacity()
                .combined(rune::Transition::offset(0.0, -6.0))
                .hold_layout()
                .springs(rune::tok::motion::pair::SNAP),
        )
        .help(format!("{session} — {a11y}"))
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            if let Err(err) = s.switch_session_tab(&session_name, group) {
                s.notify_error(err, tx);
            }
        })
        .on_hover_change(move |s: &mut State, inside, _tx: &mut rune::Tx| {
            if s.session_drag.is_some() {
                return;
            }
            if inside {
                s.hovered_tab = Some(hover.clone());
            } else if s.hovered_tab.as_ref() == Some(&hover) {
                s.hovered_tab = None;
            }
        })
        .child(content_row)
}

/// The full laid-out height of one session's section: header, its gap, the trailing
/// section gap, and one row lane per visible tab. Shared by the drag band measurement.
pub(crate) fn session_extent(s: &State, name: &str) -> f32 {
    let rows = if s.collapsed_sessions.contains(name) {
        0
    } else if name == s.session_name {
        s.tab_order.len()
    } else {
        s.saved_sessions
            .get(name)
            .map_or(1, |tabs| tabs.len().max(1))
    };
    SESSION_HEADER_H + SESSION_HEADER_GAP + SESSION_GAP + TAB_ROW_H * rows as f32
}

/// The tab rows of one session: live groups pinned-first for the active session, cached
/// saved rows otherwise. Shared by the sidebar and the session drag preview, so both
/// render identical rows under identical keys.
fn session_rows(s: &State, k: &Kit, pal: &ChromePalette, name: &str) -> El {
    let mut rows = col()
        .key(format!("sidebar-session-rows-{name}"))
        .w_full()
        .transition(
            rune::Transition::opacity()
                .combined(rune::Transition::offset(0.0, -4.0))
                .hold_layout()
                .springs(rune::tok::motion::pair::SNAP),
        );
    if *name == s.session_name {
        let groups = s.groups();
        let (pinned, unpinned) = groups.split_at(groups.partition_point(|&id| s.group_pinned(id)));
        if !pinned.is_empty() {
            rows = rows.child(
                col()
                    .key("sidebar-section-pinned")
                    .motion(rune::tok::motion::SNAPPY)
                    .transition(rune::Transition::none())
                    .w_full()
                    .children(pinned.iter().map(|group| session_row(s, *group, k, pal))),
            );
        }
        rows = rows.child(
            col()
                .key("sidebar-section-sessions")
                .motion(rune::tok::motion::SNAPPY)
                .transition(rune::Transition::none())
                .w_full()
                .children(unpinned.iter().map(|group| session_row(s, *group, k, pal))),
        );
    } else {
        let tabs = s.saved_sessions.get(name);
        let valid: &[crate::app::workspace::SavedTab] = tabs.map_or(&[], Vec::as_slice);
        if valid.is_empty() {
            // A session with no restorable tabs still opens as one plain shell.
            rows = rows.child(saved_tab_row(s, name, None, k, pal));
        } else {
            for tab in valid {
                rows = rows.child(saved_tab_row(s, name, Some(tab), k, pal));
            }
        }
    }
    rows
}

/// The lifted card that follows the pointer during a session drag: a title-only header
/// over the session's real rows, rounded, keyed and elevated like a floating panel.
fn session_preview(s: &State, name: &str, dark: bool) -> El {
    let theme = s.terminal_theme(dark);
    let (k, pal) = crate::config::theme::app_style(dark, theme.as_ref());
    let mut card = col()
        .w_full()
        .radius(18.0)
        .fill(pal.card_bg)
        .border(1.0, k.c.border_base)
        .clip_rounded(18.0)
        .pb(SESSION_GAP)
        .child(
            row()
                .w_full()
                .h(SESSION_HEADER_H)
                .mb(SESSION_HEADER_GAP)
                .px(10.0)
                .center_y()
                .child(
                    text(name.to_owned())
                        .font(TextStyle::new(11.5, 600.0))
                        .color(pal.text_muted)
                        .truncate()
                        .min_w(0.0)
                        .grow(1.0),
                ),
        );
    if !s.collapsed_sessions.contains(name) {
        card = card.child(session_rows(s, &k, &pal, name));
    }
    crate::config::theme::elevate_card(card, &k, dark)
}

fn sessions_section(s: &State, k: &Kit, pal: &ChromePalette, names: &[String]) -> El {
    let multi = names.len() > 1;
    let dark = k.dark;
    let mut sections = col().key("sidebar-sessions").w_full().grow(1.0);
    for name in names {
        let active = *name == s.session_name;
        let collapsed = s.collapsed_sessions.contains(name);
        let dragging = s.session_drag.as_ref().is_some_and(|d| d.from == *name);
        let toggle_name = name.clone();
        let menu_name = name.clone();
        let new_tab_name = name.clone();
        let needs = if active {
            s.tab_order
                .iter()
                .filter(|group| group_needs_you(s, **group))
                .count()
        } else {
            0
        };
        let header = row()
            .key(format!("sidebar-session-header-{name}"))
            .w_full()
            .h(SESSION_HEADER_H)
            .px(10.0)
            .radius(6.0)
            .gap(5.0)
            .center_y()
            .hover_group()
            .expanded(!collapsed)
            .hover(pal.row_hover)
            .label(format!(
                "{name}, {}session",
                if collapsed { "collapsed " } else { "expanded " }
            ))
            .help(
                if collapsed {
                    format!("{name} — click to expand")
                } else {
                    format!("{name} — click to collapse")
                } + if multi { "; drag to reorder" } else { "" },
            )
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                tx.motion(rune::tok::motion::SNAPPY);
                s.toggle_session_collapsed(&toggle_name);
            })
            .on_secondary_press_local(move |s: &mut State, ev, tx| {
                crate::ui::overlays::session_picker::session_row_menu(
                    s,
                    &menu_name,
                    ev.window(),
                    tx,
                );
            })
            .child(
                icon(k.glyph.chevron_down, 10.0)
                    .key(format!("sidebar-session-chevron-{name}"))
                    .color(pal.text_faint)
                    .icon_rotation(if collapsed {
                        -std::f32::consts::FRAC_PI_2
                    } else {
                        0.0
                    })
                    .motion(rune::tok::motion::SNAPPY)
                    .a11y_hidden(),
            )
            .child(
                text(name.clone())
                    .key(format!("sidebar-session-title-{name}"))
                    .font(TextStyle::new(11.5, 600.0))
                    .color(pal.text_muted)
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0),
            );
        let header = if needs > 0 {
            header.child(
                text(format!("{needs} needs you"))
                    .font(TextStyle::new(10.5, 560.0))
                    .color(pal.attention),
            )
        } else {
            header
        }
        .child(
            row()
                .key(format!("sidebar-session-new-{name}"))
                .w(20.0)
                .h(20.0)
                .center()
                .radius(5.0)
                .group_opacity(0.0, 1.0)
                .hover(pal.row_press)
                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                    s.collapsed_sessions.remove(&new_tab_name);
                    match s.new_tab_in_session(&new_tab_name) {
                        Ok(()) => s.notify_action(format!("New tab in “{new_tab_name}”"), tx),
                        Err(err) => s.notify_error(err, tx),
                    }
                })
                .help(format!("New tab in {name}"))
                .label(format!("New tab in {name}"))
                .child(plus_icon(11.0, pal.text_muted)),
        );
        // Whole-session reordering lifts from the header only; single-session sidebars
        // keep the plain click toggle with no drag behavior at all.
        let header = if multi {
            let preview_name = name.clone();
            crate::ui::chrome::reorder::session_drag_source(header, name)
                .drag_preview(move |s: &State| session_preview(s, &preview_name, dark))
                .drag_preview_opacity(0.94)
        } else {
            header
        };
        let header = if dragging {
            // The dragged session stays mounted as an invisible placeholder that holds
            // the slot's height while the lifted preview card follows the pointer.
            header.layer_opacity(0.0)
        } else {
            header
        };
        // Clip at the moving section edge; keep the gap inside for the selected row's shadow.
        let mut section = col()
            .key(format!("sidebar-session-section-{name}"))
            .w_full()
            .pb(SESSION_GAP)
            .clip_y()
            .motion(rune::tok::motion::SNAPPY)
            .transition(
                rune::Transition::opacity()
                    .combined(rune::Transition::offset(0.0, -6.0))
                    .hold_layout()
                    .springs(rune::tok::motion::pair::SNAP),
            )
            .child(header.mb(SESSION_HEADER_GAP));
        if dragging {
            section = section
                .fill(pal.row_hover)
                .radius(18.0)
                .border(1.0, pal.row_selected_border);
        }
        if !collapsed {
            let rows = session_rows(s, k, pal, name);
            section = section.child(if dragging {
                rows.layer_opacity(0.0)
            } else {
                rows
            });
        }
        sections = sections.child(section);
    }
    crate::ui::chrome::reorder::session_drop_target(sections)
}

pub(crate) fn sidebar(s: &State, k: &Kit, pal: ChromePalette, inset: f32) -> El {
    let mut list = col()
        .key("sidebar-list")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .px(8.0)
        .pt(4.0)
        .pb(8.0 - SESSION_GAP)
        .gap(12.0);
    let mut names = s.session_names();
    if let Some(drag) = &s.session_drag {
        State::place_session(&mut names, &drag.from, &drag.target);
    }
    list = list.child(sessions_section(s, k, &pal, &names));

    let session_count = names.len();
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
                                .on_press(|s: &mut State, _tx: &mut rune::Tx| {
                                    s.new_tab();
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
                .child(row().grow(1.0))
                .child(
                    row()
                        .key("sidebar-new-session")
                        .w(24.0)
                        .h(24.0)
                        .center()
                        .radius(6.0)
                        .hover(pal.row_hover)
                        .press(pal.row_press)
                        .help("New session")
                        .label("New session")
                        .on_press(
                            |s: &mut State, tx: &mut rune::Tx| match s.new_session_auto() {
                                Ok(_) => {}
                                Err(err) => s.notify_error(err, tx),
                            },
                        )
                        .child(plus_icon(13.0, pal.text_muted)),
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
            |s: &mut State, _tx: &mut rune::Tx| {
                s.new_tab();
            },
        ))
        .child(
            col()
                .key("split-chrome-drag")
                .grow(1.0)
                .min_w(0.0)
                .window_drag(),
        )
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

    let badge = group_front_icon(s, group, "header-app-icon", 18.0, dark);
    // Rune's instant_changes still interpolates fills: the badge must match its glyph
    // on the very first frame of a switch, not spring through a gray midpoint.
    let badge = if s.pane_motion_instant.get() {
        badge.motion(rune::Spring::NONE)
    } else {
        badge
    };
    let mut left = row()
        .key("session-header-left")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .center_y()
        .gap(8.0)
        .child(badge)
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

    let mut header = header_row(pal).key("session-header").window_drag();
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
                        .on_press(|s: &mut State, _tx: &mut rune::Tx| {
                            s.new_tab();
                        })
                        .help("New tab (⌘T)")
                        .child(plus_icon(13.5, pal.text_muted)),
                ),
        );
    }

    header = header.child(left);
    let badge_budget = (s.pane_area[2] / 3.0).min(260.0);
    if let Some(badge) = crate::ui::terminal::git_badge::git_badge(s, s.active, pal, badge_budget) {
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
    for button in crate::ui::chrome::pane_card::pane_actions(
        s,
        s.active,
        *pal,
        s.pane_area[2].max(s.panes[s.active].grid[2]),
        false,
    ) {
        header = header.child(button);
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
