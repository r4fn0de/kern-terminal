//! Declarative plugin modals (`kern.ui.open_modal`): centered elevated overlays in one of
//! four kinds — `list`, `input`, `markdown`, `confirm` — wired back into the owning plugin's
//! Lua callbacks through `State::fire_modal_callback`.

use rune::tok::TextStyle;
use rune::{Color, El, ScrollSpec, col, el, row, text};
use rune_kit::{Button, ControlSize, Kit};

use crate::app::state::State;
use crate::plugins::PluginModalState;

fn close_button(k: &Kit) -> El {
    row()
        .key("plugin-modal-close")
        .w(24.0)
        .h(24.0)
        .center()
        .radius(7.0)
        .hover(k.c.hover)
        .label("Close")
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            s.fire_modal_callback("cancel", serde_json::Value::Null, tx);
        })
        .child(
            text("×")
                .font(TextStyle::new(15.0, 500.0))
                .color(k.c.text_muted),
        )
}

fn list_body(modal: &PluginModalState, k: &Kit) -> El {
    let items = modal.visible_items();
    let filter = modal.filter.as_str();
    let field = row()
        .key("plugin-modal-filter")
        .w_full()
        .h(30.0)
        .px(10.0)
        .center_y()
        .radius(7.0)
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_base)
        .child(
            text(if filter.is_empty() {
                if modal.spec.placeholder.is_empty() {
                    String::from("Filter…")
                } else {
                    modal.spec.placeholder.clone()
                }
            } else {
                filter.to_string()
            })
            .font(TextStyle::new(12.5, 450.0))
            .color(if filter.is_empty() {
                k.c.text_faint
            } else {
                k.c.text_base
            }),
        );

    let mut list = col()
        .key("plugin-modal-list")
        .w_full()
        .h((items.len() as f32 * 30.0 + 8.0).clamp(30.0, 240.0))
        .scroll(ScrollSpec::default())
        .px(2.0)
        .py(2.0)
        .gap(1.0);
    if items.is_empty() {
        list = list.child(
            row().w_full().h(28.0).center().child(
                text("No items")
                    .font(TextStyle::new(12.0, 430.0))
                    .color(k.c.text_muted),
            ),
        );
    } else {
        for (index, item) in items.iter().enumerate() {
            let item_owned = item.to_string();
            let selected = index == modal.selected;
            list = list.child(
                row()
                    .key(format!("plugin-modal-item-{index}"))
                    .w_full()
                    .h(30.0)
                    .px(9.0)
                    .radius(7.0)
                    .center_y()
                    .fill(if selected {
                        k.c.surface_base
                    } else {
                        Color::TRANSPARENT
                    })
                    .hover(k.c.hover)
                    .label(item_owned.clone())
                    .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                        s.fire_modal_callback(
                            "select",
                            serde_json::json!({ "item": item_owned }),
                            tx,
                        );
                    })
                    .child(
                        text(item.to_string())
                            .font(TextStyle::new(12.5, if selected { 560.0 } else { 440.0 }))
                            .color(k.c.text_base)
                            .truncate()
                            .grow(1.0)
                            .min_w(0.0),
                    ),
            );
        }
    }
    col().w_full().gap(8.0).child(field).child(list)
}

fn input_body(modal: &PluginModalState, k: &Kit) -> El {
    let value = modal.input.as_str();
    let mut body = col().w_full().gap(8.0);
    if !modal.spec.body.is_empty() {
        body = body.child(
            text(modal.spec.body.clone())
                .font(TextStyle::new(12.0, 420.0))
                .color(k.c.text_muted)
                .wrap()
                .w_full(),
        );
    }
    body = body.child(
        row()
            .key("plugin-modal-input")
            .w_full()
            .h(30.0)
            .px(10.0)
            .center_y()
            .radius(7.0)
            .fill(k.c.layer_01)
            .border(1.0, k.c.border_base)
            .child(
                text(if value.is_empty() {
                    modal.spec.placeholder.clone()
                } else {
                    value.to_string()
                })
                .font(TextStyle::new(12.5, 450.0))
                .color(if value.is_empty() {
                    k.c.text_faint
                } else {
                    k.c.text_base
                }),
            ),
    );
    body
}

fn markdown_body(modal: &PluginModalState, k: &Kit) -> El {
    col()
        .key("plugin-modal-markdown")
        .w_full()
        .h(220.0)
        .scroll(ScrollSpec::default())
        .child(
            text(modal.spec.body.clone())
                .font(TextStyle::new(12.5, 430.0).lh(18.0))
                .color(k.c.text_base)
                .wrap()
                .w_full(),
        )
}

fn confirm_body(modal: &PluginModalState, k: &Kit) -> El {
    col().w_full().child(
        text(modal.spec.body.clone())
            .font(TextStyle::new(12.5, 430.0).lh(17.0))
            .color(k.c.text_base)
            .wrap()
            .w_full(),
    )
}

/// The centered elevated modal overlay; `width`/`height` are the window's for centering.
pub(crate) fn plugin_modal(s: &State, k: &Kit, width: f32, height: f32) -> El {
    let Some(modal) = &s.plugin_modal else {
        return el().key("plugin-modal-absent").a11y_hidden();
    };
    let kind = modal.spec.kind.as_str();
    let title = if modal.spec.title.is_empty() {
        modal.spec.plugin.clone()
    } else {
        modal.spec.title.clone()
    };

    let mut body = col().w_full().gap(10.0);
    body = body.child(match kind {
        "input" => input_body(modal, k),
        "markdown" => markdown_body(modal, k),
        "confirm" => confirm_body(modal, k),
        _ => list_body(modal, k),
    });

    // Footer buttons per kind.
    let cancel_label = if modal.spec.cancel_label.is_empty() {
        String::from("Cancel")
    } else {
        modal.spec.cancel_label.clone()
    };
    let confirm_label = if modal.spec.confirm_label.is_empty() {
        String::from("OK")
    } else {
        modal.spec.confirm_label.clone()
    };
    let mut footer = row().w_full().gap(8.0).center_y().child(col().grow(1.0));
    match kind {
        "input" => {
            footer = footer
                .child(
                    Button::new("Cancel")
                        .control_size(ControlSize::Small)
                        .on_press(|s: &mut State, tx: &mut rune::Tx| {
                            s.fire_modal_callback("cancel", serde_json::Value::Null, tx);
                        })
                        .build(k),
                )
                .child(
                    Button::new(confirm_label.clone())
                        .control_size(ControlSize::Small)
                        .on_press(|s: &mut State, tx: &mut rune::Tx| {
                            let text = s
                                .plugin_modal
                                .as_ref()
                                .map(|modal| modal.input.clone())
                                .unwrap_or_default();
                            s.fire_modal_callback(
                                "submit",
                                serde_json::json!({ "text": text }),
                                tx,
                            );
                        })
                        .build(k),
                );
        }
        "confirm" => {
            footer = footer
                .child(
                    Button::new(cancel_label.clone())
                        .control_size(ControlSize::Small)
                        .on_press(|s: &mut State, tx: &mut rune::Tx| {
                            s.fire_modal_callback("cancel", serde_json::Value::Null, tx);
                        })
                        .build(k),
                )
                .child(
                    Button::new(confirm_label.clone())
                        .control_size(ControlSize::Small)
                        .on_press(|s: &mut State, tx: &mut rune::Tx| {
                            s.fire_modal_callback("submit", serde_json::Value::Null, tx);
                        })
                        .build(k),
                );
        }
        "markdown" => {
            footer = footer.child(
                Button::new("Close")
                    .control_size(ControlSize::Small)
                    .on_press(|s: &mut State, tx: &mut rune::Tx| {
                        s.fire_modal_callback("cancel", serde_json::Value::Null, tx);
                    })
                    .build(k),
            );
        }
        _ => {}
    }

    let panel_w = (width * 0.55).clamp(320.0, 480.0);
    col()
        .key("plugin-modal")
        .label(format!("plugin-modal-{}", modal.spec.id))
        .absolute(((width - panel_w) / 2.0).max(8.0), (height * 0.22).max(8.0))
        .w(panel_w)
        .gap(10.0)
        .padding(14.0)
        .radius(21.0)
        .fill(k.c.bg_base.alpha(0.98))
        .border(1.0, k.c.border_base)
        .child(
            row()
                .w_full()
                .center_y()
                .child(
                    text(title)
                        .font(TextStyle::new(13.5, 620.0))
                        .color(k.c.text_base)
                        .truncate()
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(close_button(k)),
        )
        .child(body)
        .child(footer)
}
