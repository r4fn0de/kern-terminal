//! The Agent Center overlay (⌘⇧A): every pane reporting OSC 7501 state, across tabs.

use rune::tok::TextStyle;
use rune::{Color, El, ScrollSpec, col, row, text};
use rune_kit::Kit;

use crate::app::state::{AgentEntry, State};
use crate::terminal::program_status::ProgramState;

fn state_color(state: ProgramState, k: &Kit) -> Color {
    match state {
        ProgramState::Blocked => k.c.warning.fg,
        ProgramState::Error => k.c.danger.fg,
        ProgramState::Done => k.c.success.fg,
        ProgramState::Working => k.c.info.fg,
        ProgramState::Idle => k.c.text_muted,
    }
}

fn agent_row(index: usize, entry: &AgentEntry, selected: bool, k: &Kit) -> El {
    let status = &entry.status;
    let mut row_el = row()
        .key(format!("agent-row-{index}"))
        .w_full()
        .h(36.0)
        .px(10.0)
        .radius(4.0)
        .gap(8.0)
        .center_y()
        .fill(if selected {
            k.c.surface_base
        } else {
            Color::TRANSPARENT
        })
        .hover(k.c.hover)
        .label(format!("{}: {}", entry.project, status.label()))
        .child(
            text(format!("Tab {} · Pane {}", entry.tab, entry.pane))
                .font(TextStyle::new(10.5, 450.0))
                .color(k.c.text_muted),
        )
        .child(
            text(entry.project.clone())
                .font(TextStyle::new(12.5, if selected { 560.0 } else { 440.0 }))
                .color(k.c.text_base)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(
            text(status.label())
                .font(TextStyle::new(11.0, 560.0))
                .color(state_color(status.state, k)),
        );
    if let Some(progress) = status.progress {
        row_el = row_el.child(
            text(format!("{progress}%"))
                .font(TextStyle::new(10.5, 450.0))
                .color(k.c.text_muted),
        );
    }
    if let Some(msg) = &status.msg {
        row_el = row_el.child(
            text(msg.clone())
                .font(TextStyle::new(11.0, 430.0))
                .color(k.c.text_muted)
                .truncate()
                .max_w(220.0),
        );
    }
    row_el
}

/// The centered floating Agent Center; `width`/`height` are the window's.
pub(crate) fn agent_center(s: &State, k: &Kit, width: f32, height: f32) -> El {
    let Some(center) = &s.agent_center else {
        return col();
    };
    let entries = s.agent_entries();
    let selected = center.selected.min(entries.len().saturating_sub(1));

    let header = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            text("Agent Center".to_string())
                .font(TextStyle::new(13.0, 600.0))
                .color(k.c.text_base),
        )
        .child(row().grow(1.0))
        .child(
            text("↑↓ select · ↵ open pane · Tab next attention · Esc close".to_string())
                .font(TextStyle::new(10.5, 450.0))
                .color(k.c.text_faint),
        );

    let mut list = col()
        .w_full()
        .h((entries.len() as f32 * 36.0 + 8.0).clamp(36.0, 280.0))
        .scroll(ScrollSpec::default())
        .px(4.0)
        .py(4.0)
        .gap(2.0);
    if entries.is_empty() {
        list = list.child(
            row().w_full().h(34.0).center().child(
                text("No agents reporting status (OSC 7501)")
                    .font(TextStyle::new(12.0, 430.0))
                    .color(k.c.text_muted),
            ),
        );
    } else {
        for (index, entry) in entries.iter().enumerate() {
            list = list.child(agent_row(index, entry, index == selected, k));
        }
    }

    col()
        .key("agent-center")
        .absolute(((width - 620.0) / 2.0).max(8.0), (height * 0.15).max(8.0))
        .w(620.0_f32.min(width - 16.0).max(300.0))
        .gap(8.0)
        .padding(10.0)
        .radius(18.0)
        .fill(k.c.bg_base.alpha(0.98))
        .border(1.0, k.c.border_base)
        .child(header)
        .child(list)
}
