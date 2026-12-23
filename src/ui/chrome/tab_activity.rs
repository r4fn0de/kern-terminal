//! Shared tab-activity presentation for the sidebar, the horizontal tab bar and saved
//! session rows: one decision — explicit OSC 7501 / 9;4 reports first, the agent recency
//! fallback second — rendered as animated working dots, a determinate progress ring, or
//! a blue completion dot on the app icon. Blocked and error keep their amber/danger
//! glyphs; ordinary shell activity stays a separate concern of `status_icon`.

use rune::{Color, Cycle, DotCycle, DotCycleDot, El, LineCap, Path, Shape, canvas, el};
use rune_kit::Kit;

use crate::app::state::State;
use crate::config::theme::{ChromePalette, color as rgb};
use crate::terminal::program_status::TabActivity;

const fn dot(x: f32, phase: f32) -> DotCycleDot {
    DotCycleDot {
        x,
        y: 6.25,
        size: 3.5,
        radius: 1.75,
        still: 0.78,
        cycle: Some(Cycle {
            period: 0.9,
            phase,
            stops: &[(0.0, 1.0), (0.5, 0.28), (1.0, 1.0)],
            still: 0.78,
            fps: 30.0,
        }),
    }
}

const DOTS: &[DotCycleDot] = &[dot(1.0, 0.0), dot(6.25, 1.0 / 3.0), dot(11.5, 2.0 / 3.0)];

fn circle_path(x: f32, y: f32, radius: f32) -> Path {
    Path::arc([x, y], radius, 0.0, std::f32::consts::TAU)
}

/// The amber blocked prompt or red error cross shared by tab rows and pane headers.
pub(crate) fn attention_icon(error: bool, pal: &ChromePalette) -> El {
    let shape = if error {
        Shape::new()
            .rounded_rect([2.0, 2.0, 10.0, 10.0], 5.0, pal.danger)
            .stroke_svg(
                "M4.8 4.8 L9.2 9.2 M9.2 4.8 L4.8 9.2",
                1.35,
                LineCap::Round,
                pal.card_bg,
            )
    } else {
        let amber = pal.attention;
        Shape::new()
            .stroke_path(&circle_path(7.0, 7.0, 4.8), 1.5, LineCap::Round, amber)
            .rounded_rect([5.3, 5.3, 3.4, 3.4], 1.7, amber)
    };
    canvas(shape.view_box(14.0, 14.0))
        .w(14.0)
        .h(14.0)
        .a11y_hidden()
}

/// One group's activity signal across its panes: the highest-priority live report wins,
/// so ongoing work in one split is never hidden by a sibling's completion.
pub(crate) fn group_activity(s: &State, group: usize) -> Option<(TabActivity, bool)> {
    s.panes
        .iter()
        .filter(|pane| pane.group == group)
        .filter_map(|pane| pane.activity())
        .min_by_key(|(activity, _)| activity.priority())
}

/// The accessible status wording appended to a tab's label and help, never its only
/// signal: the heuristic quiet dot says "New agent output", not a definitive finish.
pub(crate) fn activity_label(activity: TabActivity, heuristic: bool) -> String {
    match activity {
        TabActivity::Working(Some(percent)) => format!("Working, {percent}%"),
        TabActivity::Working(None) => String::from("Working"),
        TabActivity::Done if heuristic => String::from("New agent output"),
        TabActivity::Done => String::from("Work finished"),
        TabActivity::Blocked => String::from("Waiting for input"),
        TabActivity::Error => String::from("Error"),
        TabActivity::Paused => String::from("Paused"),
        TabActivity::Idle => String::new(),
    }
}

/// The trailing status visual for one tab: animated dots for indeterminate work, a
/// determinate ring for real percentages, attention glyphs for blocked/error/paused.
/// Completion renders on the app icon instead (`done_dot`), so it survives hover.
pub(crate) fn activity_trailing(
    activity: TabActivity,
    slot: &str,
    k: &Kit,
    pal: &ChromePalette,
) -> Option<El> {
    match activity {
        TabActivity::Working(None) => Some(
            el().key(format!("{slot}-working"))
                .size(16.0, 16.0)
                .pixel_snap(false)
                .dot_cycle(DotCycle {
                    view: 16.0,
                    color: pal.text,
                    fps: 30.0,
                    dots: DOTS,
                    essential: false,
                })
                .a11y_hidden(),
        ),
        TabActivity::Working(Some(percent)) => Some(
            rune_kit::ProgressCircle::new(f32::from(percent) / 100.0)
                .size(16.0)
                .thickness(1.75)
                .color(k.c.info.fg)
                .label("Working")
                .build(k)
                .key(format!("{slot}-progress"))
                .a11y_hidden(),
        ),
        TabActivity::Blocked => Some(attention_icon(false, pal).key(format!("{slot}-blocked"))),
        TabActivity::Error => Some(attention_icon(true, pal).key(format!("{slot}-error"))),
        TabActivity::Paused => {
            let shape = Shape::new().stroke_path(
                &circle_path(7.0, 7.0, 4.8),
                1.5,
                LineCap::Round,
                pal.text_muted,
            );
            Some(
                canvas(shape.view_box(14.0, 14.0))
                    .key(format!("{slot}-paused"))
                    .w(14.0)
                    .h(14.0)
                    .a11y_hidden(),
            )
        }
        TabActivity::Done | TabActivity::Idle => None,
    }
}

/// The completion notification: a blue dot overlapping the app icon's upper right, with
/// an opaque 1pt knockout in the row's fill so it reads crisply over any glyph.
pub(crate) fn done_dot(slot: &str, icon_size: f32, dark: bool, knockout: Color) -> El {
    el().key(format!("{slot}-done"))
        .absolute(icon_size - 5.0, -3.0)
        .size(8.0, 8.0)
        .radius(4.0)
        .fill(if dark {
            rgb([82, 166, 255])
        } else {
            rgb([0, 112, 224])
        })
        .border(1.0, knockout)
        .a11y_hidden()
        .transition(rune::Transition::none())
}

/// Icon child overlay when the group's activity is a completion; `None` otherwise.
pub(crate) fn done_overlay(
    activity: Option<(TabActivity, bool)>,
    slot: &str,
    icon_size: f32,
    dark: bool,
    knockout: Color,
) -> Option<El> {
    matches!(activity, Some((TabActivity::Done, _)))
        .then(|| done_dot(slot, icon_size, dark, knockout))
}

/// The one trailing-status decision shared by both live tab layouts. Explicit activity
/// owns the trailing edge outright: a completion or explicit idle never falls through
/// to the generic unread check or static shell-work ring — only a bell, which is an
/// independent attention signal, may accompany them.
pub(crate) fn live_trailing(
    s: &State,
    group: usize,
    activity: Option<(TabActivity, bool)>,
    slot: &str,
    k: &Kit,
    pal: &ChromePalette,
) -> Option<El> {
    let bell = s.panes.iter().any(|pane| pane.group == group && pane.bell);
    match activity {
        Some((TabActivity::Done | TabActivity::Idle, _)) => {
            bell.then(|| attention_icon(false, pal))
        }
        Some((signal, _)) => activity_trailing(signal, slot, k, pal),
        None => super::sidebar::status_icon(
            bell,
            super::sidebar::group_working(s, group),
            s.tabs.get(&group).is_some_and(|meta| meta.unread),
            pal,
        )
        .map(|icon| icon.key(format!("{slot}-generic"))),
    }
}
