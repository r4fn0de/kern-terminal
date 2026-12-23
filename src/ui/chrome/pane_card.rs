//! One independently framed terminal pane in a split layout.

use rune::{Color, El, LineCap, Shape, Spring, TextStyle, Transition, Tx, canvas, col, row, text};
use rune_kit::Kit;

use crate::app::state::{Pane, State};
use crate::config::theme::{ChromePalette, Colors, elevate_card, mix};
use crate::terminal::program_status::ProgramState;
use crate::ui::chat::agent_chat::pane_body;
use crate::ui::chrome::sidebar::{header_row, header_subtitle, header_title, pane_front_icon};
use crate::ui::chrome::tab_bar::compact_tab_title;
use crate::ui::icons::close_icon;
use crate::ui::terminal::app_icon::{AppKind, pane_app_kind};

fn home() -> Option<&'static str> {
    static HOME: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    HOME.get_or_init(|| std::env::var("HOME").ok()).as_deref()
}

pub(crate) fn compact_home(path: &str) -> String {
    if let Some(home) = home() {
        if path == home {
            return String::from("~");
        }
        let prefix = format!("{home}/");
        if let Some(rest) = path.strip_prefix(&prefix) {
            return format!("~/{rest}");
        }
    }
    path.to_string()
}

fn basename(command: &str) -> String {
    let first = command
        .split_whitespace()
        .next()
        .unwrap_or(command)
        .trim_matches(['\'', '"'])
        .trim_end_matches('/');
    first
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(first)
        .to_string()
}

fn display_name(s: &State, pane: &Pane) -> String {
    if pane_app_kind(pane) != AppKind::Shell {
        if let Some(app) = pane.session.program_status().and_then(|status| status.app)
            && !app.trim().is_empty()
        {
            return basename(&app);
        }
        if let Some(command) = pane.session.foreground_command()
            && !command.trim().is_empty()
        {
            return basename(command);
        }
        if !pane.title.trim().is_empty() {
            return pane.title.clone();
        }
    }
    basename(&s.config.shell())
}

fn vector_icon(path: &'static str, color: Color) -> El {
    canvas(
        Shape::new()
            .stroke_svg(path, 1.25, LineCap::Round, color)
            .view_box(14.0, 14.0),
    )
    .w(11.0)
    .h(11.0)
    .a11y_hidden()
}

fn split_right_icon(color: Color) -> El {
    vector_icon("M2.2 2.2 H11.8 V11.8 H2.2 Z M7 2.2 V11.8", color)
}

fn split_below_icon(color: Color) -> El {
    vector_icon("M2.2 2.2 H11.8 V11.8 H2.2 Z M2.2 7 H11.8", color)
}

fn zoom_icon(color: Color) -> El {
    vector_icon(
        "M5.2 5.2 L2.2 2.2 M2.2 5.0 V2.2 H5.0 M8.8 8.8 L11.8 11.8 M11.8 9.0 V11.8 H9.0",
        color,
    )
}

fn restore_icon(color: Color) -> El {
    vector_icon(
        "M2.2 2.2 L5.2 5.2 M5.2 2.4 V5.2 H2.4 M11.8 11.8 L8.8 8.8 M8.8 11.6 V8.8 H11.6",
        color,
    )
}

fn action_button(
    key: String,
    label: &'static str,
    help: &'static str,
    icon: El,
    pal: ChromePalette,
    action: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    row()
        .key(key)
        .w(22.0)
        .h(22.0)
        .center()
        .radius(6.0)
        .border(1.0, pal.card_border)
        .fill(Color::TRANSPARENT)
        .transition(Transition::none())
        .hover(pal.row_hover)
        .press(pal.row_press)
        .role("button")
        .label(label)
        .help(help)
        .on_press(action)
        .child(icon)
}

fn focus_then(index: usize, action: fn(&mut State)) -> impl Fn(&mut State, &mut Tx) {
    move |s: &mut State, _tx: &mut Tx| {
        if index < s.panes.len() {
            s.focus(index);
            action(s);
        }
    }
}

fn status_tooltip(status: &crate::terminal::program_status::ProgramSummary) -> String {
    let label = status.label();
    let detail = status
        .msg
        .as_deref()
        .or(status.title.as_deref())
        .unwrap_or_default();
    if detail.is_empty() {
        label
    } else {
        format!("{label}: {detail}")
    }
}

fn pane_header(s: &State, index: usize, dark: bool, header_pal: ChromePalette) -> El {
    let pane = &s.panes[index];
    let active = index == s.active;
    let first_in_group = pane.slot == 0;
    let compact_title = compact_tab_title(pane.live_title());
    // The first slot speaks for the tab only while it is the focused split — otherwise
    // its header keeps its own live title; a user rename always speaks for the tab.
    let mut name = if first_in_group
        && (active
            || s.tabs
                .get(&pane.group)
                .is_some_and(|meta| meta.custom_name.is_some()))
    {
        s.tab_display_title(pane.group)
    } else {
        compact_title.to_owned()
    };
    if name.trim().is_empty() {
        name = display_name(s, pane);
    }
    let icon = pane_front_icon(
        s,
        pane,
        &format!("pane-app-icon-{}", pane.motion_id),
        18.0,
        dark,
    );

    let has_git = pane
        .session
        .cwd()
        .is_some_and(|cwd| s.git.get(Some(cwd)).is_some());
    let custom_name = s
        .tabs
        .get(&pane.group)
        .is_some_and(|meta| meta.custom_name.is_some());
    let idle = s.group_idle(pane.group);
    let badge_budget = if active {
        (pane.grid[2] - 218.0).clamp(0.0, 220.0)
    } else {
        (pane.grid[2] - 105.0).clamp(0.0, 220.0)
    };
    // With a Git badge competing for header width, drop the directory before letting it
    // squeeze the title into dangling fragments; without a badge behavior is unchanged.
    let show_cwd =
        !has_git || pane.grid[2] > (if active { 160.0 } else { 40.0 }) + badge_budget + 100.0;

    let mut title = row()
        .key(format!("pane-title-{index}"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .center_y()
        .gap(8.0)
        .role("button")
        .label(if active {
            format!("Focused pane, {name}")
        } else {
            format!("Pane, {name}")
        })
        .help("Focus pane")
        .on_press(move |s: &mut State, tx: &mut Tx| {
            if index == s.active || index >= s.panes.len() {
                tx.live_only();
            } else {
                s.focus(index);
            }
        })
        .child(icon);
    if !custom_name
        && idle
        && let Some(cwd) = pane.session.cwd().filter(|_| show_cwd)
    {
        title = title.child(
            header_subtitle(compact_home(cwd), &header_pal)
                .key(format!("pane-cwd-{index}"))
                .help(cwd.to_string()),
        );
    }
    title = title.child(header_title(name.clone(), &header_pal));
    if custom_name || !idle || !show_cwd {
        // Renamed tabs and running processes hide the directory prefix.
    } else if pane.live_title() == pane.title
        && !pane.title.trim().is_empty()
        && compact_title != name
    {
        title = title.child(
            header_subtitle(pane.title.clone(), &header_pal).key(format!("pane-cwd-{index}")),
        );
    }

    if let (Some(cpu), Some(rss)) = (pane.cpu_percent, pane.rss_kb) {
        title = title.child(
            text(crate::ui::chrome::sidebar::usage_label(cpu, rss))
                .key(format!("pane-usage-{index}"))
                .font(TextStyle::new(10.5, 430.0))
                .color(header_pal.text_faint)
                .help("CPU and memory of this pane's process"),
        );
    }

    if let Some(status) = pane.session.program_status()
        && matches!(status.state, ProgramState::Blocked | ProgramState::Error)
    {
        let mut marker = row()
            .key(format!("pane-status-{index}"))
            .w(16.0)
            .h(16.0)
            .center()
            .label(status.label())
            .help(status_tooltip(&status));
        marker = marker.child(crate::ui::chrome::tab_activity::attention_icon(
            status.state == ProgramState::Error,
            &header_pal,
        ));
        title = title.child(marker);
    }

    let title = crate::ui::chrome::reorder::pane_title_drag(title, pane.motion_id)
        .help("Click to focus, drag to move pane");

    let mut header = header_row(&header_pal)
        .key(format!("pane-header-{index}"))
        .px(14.0)
        .child(title);

    if let Some(badge) =
        crate::ui::terminal::git_badge::git_badge(s, index, &header_pal, badge_budget)
    {
        header = header.child(badge);
    }

    if active {
        for button in pane_actions(s, index, header_pal, pane.grid[2], true) {
            header = header.child(button);
        }
    }
    header
}

/// The split, zoom and close controls at the right edge of a pane header.
pub(crate) fn pane_actions(
    s: &State,
    index: usize,
    pal: ChromePalette,
    width: f32,
    allow_zoom: bool,
) -> Vec<El> {
    let mut buttons = Vec::new();
    let show_right = width >= 178.0;
    let show_below = width >= 144.0;
    let show_zoom = allow_zoom && width >= 110.0;
    let ink = pal.text_muted;
    if show_right {
        buttons.push(action_button(
            format!("pane-split-right-{index}"),
            "Split pane right",
            "Split right (⌘D)",
            split_right_icon(ink),
            pal,
            focus_then(index, State::split),
        ));
    }
    if show_below {
        buttons.push(action_button(
            format!("pane-split-below-{index}"),
            "Split pane below",
            "Split below (⌘⇧D)",
            split_below_icon(ink),
            pal,
            focus_then(index, State::split_below),
        ));
    }
    if show_zoom {
        let zoomed = s.zoomed == Some(index);
        buttons.push(action_button(
            format!("pane-zoom-{index}"),
            if zoomed { "Restore pane" } else { "Zoom pane" },
            if zoomed {
                "Restore split (⌘⇧Enter)"
            } else {
                "Zoom pane (⌘⇧Enter)"
            },
            if zoomed {
                restore_icon(ink)
            } else {
                zoom_icon(ink)
            },
            pal,
            focus_then(index, State::toggle_zoom),
        ));
    }
    buttons.push(action_button(
        format!("pane-close-{index}"),
        "Close pane",
        "Close pane (⌘W)",
        close_icon(10.0, ink),
        pal,
        move |s: &mut State, tx: &mut Tx| {
            if index < s.panes.len() {
                s.focus(index);
                s.close_pane_or_confirm(tx);
            }
        },
    ));
    buttons
}

/// A split terminal with its own compact header, surface, hairline and shadow.
pub(crate) fn pane_card(
    s: &State,
    index: usize,
    k: &Kit,
    colors: Colors,
    pal: ChromePalette,
) -> El {
    let dark = k.dark;
    let pane = &s.panes[index];
    let active = index == s.active;
    let opacity = s.config.terminal_opacity();
    let (surface, header_dark) = crate::config::theme::pane_surface(s, pane, colors, dark);
    let inactive = mix(colors.bg, Color::BLACK, if dark { 0.16 } else { 0.04 });
    let base_bg = surface.unwrap_or(if active { colors.bg } else { inactive });
    let header_pal = pal.for_header(dark, header_dark);
    let motion_id = pane.motion_id;
    let card = col()
        .key(format!("pane-card-{}", pane.motion_id))
        .matched(format!("pane-surface-{}", pane.motion_id))
        .matched_crop()
        .motion(rune::tok::motion::SNAPPY)
        .transition(if s.pane_motion_instant.get() {
            Transition::none()
        } else {
            Transition::opacity().combined(Transition::scale(0.97))
        })
        .transition_motion(rune::tok::motion::SNAPPY, Spring::new(0.18, 0.0))
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .radius(9.0)
        .clip_rounded(9.0)
        .fill(base_bg.alpha(opacity))
        .border(
            1.0,
            if dark {
                Color::WHITE.alpha(0.12)
            } else {
                Color::BLACK.alpha(0.10)
            },
        )
        .on_layout_tx(move |s: &mut State, rect, tx| s.on_card_layout(index, motion_id, rect, tx));
    let chat_open = s.chat_for_pane(index).is_some();
    let mut card = card;
    if !chat_open {
        card = card.child(pane_header(s, index, header_dark, header_pal));
    }
    let card = card.child(
        col()
            .w_full()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .min_h(0.0)
            .padding(if chat_open { 0.0 } else { 8.0 })
            .child(pane_body(s, index, k, colors).opacity(if active { 1.0 } else { 0.65 })),
    );
    let card = crate::ui::chrome::reorder::pane_drop_target(card, motion_id);
    let card = if let Some(hint) = crate::ui::chrome::reorder::hint_overlay(
        s,
        crate::ui::chrome::reorder::Item::Pane(motion_id),
        k.c.text_accent,
    ) {
        card.child(hint)
    } else {
        card
    };
    elevate_card(card, k, dark)
}
