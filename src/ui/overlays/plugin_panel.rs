//! Persistent plugin side panel (`kern.ui.open_panel`): a right-docked chat
//! surface with role-styled transcript entries and an optional composer, kept
//! live by the owning plugin through `kern.ui.update_panel` and wired back
//! through `State::fire_panel_callback`.

use rune::tok::TextStyle;
use rune::{Color, El, ScrollSpec, col, el, row, text};
use rune_kit::Kit;

use crate::app::state::State;
use crate::plugins::PanelLine;

fn close_button(k: &Kit) -> El {
    row()
        .key("plugin-panel-close")
        .w(24.0)
        .h(24.0)
        .center()
        .radius(7.0)
        .hover(k.c.hover)
        .label("Close panel")
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            s.fire_panel_callback("close", serde_json::Value::Null, tx);
        })
        .child(
            text("×")
                .font(TextStyle::new(15.0, 500.0))
                .color(k.c.text_muted),
        )
}

fn tone_color(tone: &str, k: &Kit) -> Color {
    match tone {
        "info" => k.c.info.fg,
        "success" => k.c.success.fg,
        "warning" => k.c.warning.fg,
        "danger" => k.c.danger.fg,
        _ => k.c.text_muted,
    }
}

/// One transcript entry, styled by its role: agent prose, a user bubble, a status
/// card with its pill, or a small note.
fn line_el(index: usize, line: &PanelLine, k: &Kit) -> El {
    let key = format!("plugin-panel-line-{index}");
    // A streaming entry ends in a caret so live text reads as live.
    let shown = if line.streaming {
        format!("{}▍", line.text)
    } else {
        line.text.clone()
    };
    match line.role.as_str() {
        "user" => row().w_full().child(
            col()
                .key(key)
                .w_full()
                .padding(8.0)
                .radius(10.0)
                .fill(k.c.layer_01)
                .child(
                    text(line.text.clone())
                        .font(TextStyle::new(12.0, 450.0).lh(17.0))
                        .color(k.c.text_base)
                        .wrap()
                        .w_full(),
                ),
        ),
        "status" => {
            let fg = tone_color(&line.tone, k);
            let mut card = row()
                .key(key)
                .w_full()
                .px(8.0)
                .py(5.0)
                .gap(8.0)
                .center_y()
                .radius(10.0)
                .border(1.0, k.c.border_base)
                .child(
                    text(line.text.clone())
                        .font(TextStyle::new(11.5, 460.0))
                        .color(k.c.text_muted)
                        .truncate()
                        .grow(1.0)
                        .min_w(0.0),
                );
            if !line.badge.is_empty() {
                card = card.child(
                    row()
                        .px(7.0)
                        .h(16.0)
                        .center()
                        .radius(8.0)
                        .fill(fg.alpha(0.16))
                        .child(
                            text(line.badge.clone())
                                .font(TextStyle::new(10.0, 560.0))
                                .color(fg),
                        ),
                );
            }
            card
        }
        "note" => text(shown.clone())
            .key(key)
            .font(TextStyle::new(10.5, 440.0))
            .color(k.c.text_faint)
            .wrap()
            .w_full(),
        _ => text(shown.clone())
            .key(key)
            .font(TextStyle::new(12.0, 430.0).lh(17.0))
            .color(k.c.text_base)
            .wrap()
            .w_full(),
    }
}

/// The docked panel; `width`/`height` are the window's for placement.
pub(crate) fn plugin_panel(s: &State, k: &Kit, width: f32, height: f32) -> El {
    let Some(panel) = &s.plugin_panel else {
        return el().key("plugin-panel-absent").a11y_hidden();
    };
    let panel_w = (width * 0.34).clamp(300.0, 440.0);
    let title = if panel.spec.title.is_empty() {
        panel.spec.plugin.clone()
    } else {
        panel.spec.title.clone()
    };

    let mut transcript = col()
        .key("plugin-panel-transcript")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::stick_bottom())
        .gap(6.0)
        .padding(8.0);
    if panel.spec.lines.is_empty() {
        transcript = transcript.child(
            text("Nothing yet.")
                .font(TextStyle::new(12.0, 430.0))
                .color(k.c.text_faint),
        );
    } else {
        for (index, line) in panel.spec.lines.iter().enumerate() {
            transcript = transcript.child(line_el(index, line, k));
        }
    }

    let mut content = col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(8.0)
        .child(
            row()
                .w_full()
                .center_y()
                .child(
                    text(title)
                        .font(TextStyle::new(13.0, 600.0))
                        .color(k.c.text_base)
                        .truncate()
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(close_button(k)),
        )
        .child(transcript);
    if panel.spec.has_input() {
        let value = panel.input.as_str();
        let focused = panel.focused;
        let mut composer = col().w_full().gap(4.0).child(
            row()
                .key("plugin-panel-input")
                .w_full()
                .h(32.0)
                .px(10.0)
                .center_y()
                .radius(9.0)
                .fill(k.c.layer_01)
                .border(
                    1.0,
                    if focused {
                        k.c.info.fg
                    } else {
                        k.c.border_base
                    },
                )
                .on_press(|s: &mut State, _tx: &mut rune::Tx| {
                    if let Some(panel) = &mut s.plugin_panel {
                        panel.focused = true;
                    }
                })
                .child(
                    text(if value.is_empty() {
                        panel.spec.placeholder.clone()
                    } else {
                        value.to_string()
                    })
                    .font(TextStyle::new(12.5, 450.0))
                    .color(if value.is_empty() {
                        k.c.text_faint
                    } else {
                        k.c.text_base
                    })
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0),
                ),
        );
        if !panel.spec.hint.is_empty() {
            composer = composer.child(
                text(panel.spec.hint.clone())
                    .key("plugin-panel-hint")
                    .font(TextStyle::new(10.5, 430.0))
                    .color(k.c.text_faint)
                    .truncate()
                    .w_full(),
            );
        }
        content = content.child(composer);
    }

    let frame = panel.spec.mode == "frame";
    let root = col()
        .key("plugin-panel")
        .label(format!("plugin-panel-{}", panel.spec.id))
        .padding(if frame { 16.0 } else { 12.0 })
        .radius(if frame { 12.0 } else { 18.0 })
        .fill(k.c.bg_base.alpha(if frame { 1.0 } else { 0.98 }))
        .border(1.0, k.c.border_base)
        .child(content);
    if frame {
        // The terminal frame, not the whole window: the sidebar stays visible.
        let [x, y, w, h] = s.pane_area;
        if w > 0.0 && h > 0.0 {
            root.absolute(x + 6.0, y + 6.0)
                .w((w - 12.0).max(200.0))
                .h((h - 12.0).max(200.0))
        } else {
            root.absolute(8.0, 8.0)
                .w((width - 16.0).max(200.0))
                .h((height - 16.0).max(200.0))
        }
    } else {
        root.absolute((width - panel_w - 8.0).max(8.0), 8.0)
            .w(panel_w)
            .h((height - 16.0).max(200.0))
    }
}
