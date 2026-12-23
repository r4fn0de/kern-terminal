//! The session switcher (⌘⇧S): pick, create or rename a named session.

use rune::tok::TextStyle;
use rune::{Color, El, PopupItem, PopupMenu, ScrollSpec, col, icon, row, text};
use rune_kit::{Kit, TextInput};

use crate::app::state::{SessionChoice, State};

fn shortcut_pill(keys: String, k: &Kit) -> El {
    row()
        .h(18.0)
        .px(5.0)
        .center()
        .radius(4.0)
        .fill(k.c.layer_02)
        .border(1.0, k.c.border_base)
        .child(
            text(keys)
                .font(TextStyle::new(10.5, 550.0))
                .color(k.c.text_muted),
        )
        .a11y_hidden()
}

fn picker_row(
    index: usize,
    choice: &SessionChoice,
    selected: bool,
    current: &str,
    names: &[String],
    k: &Kit,
) -> El {
    let (label, is_current, shortcut, action) = match choice {
        SessionChoice::Session(name) => (
            name.clone(),
            name == current,
            names
                .iter()
                .position(|n| n == name)
                .filter(|i| *i < 9)
                .map(|i| format!("⌘⌥{}", i + 1)),
            (0u8, name.clone()),
        ),
        SessionChoice::Create(name) => (
            format!("Create session “{name}”"),
            false,
            None,
            (2u8, name.clone()),
        ),
        SessionChoice::New => (
            String::from("New Session"),
            false,
            Some(String::from("⌘N")),
            (1u8, String::new()),
        ),
    };
    let mut el = row()
        .key(format!("session-row-{index}"))
        .w_full()
        .h(34.0)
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
        .label(label.clone())
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            let (kind, name) = action.clone();
            s.sessions = None;
            let result = match kind {
                0 => s.switch_session(&name).map(|()| name.clone()),
                1 => s.new_session_auto(),
                _ => s.new_session(&name).map(|()| name.clone()),
            };
            match result {
                Ok(name) => s.notify_action(format!("Session “{name}”"), tx),
                Err(err) => s.notify_error(err, tx),
            }
        })
        .child(
            text(label)
                .font(TextStyle::new(13.0, if selected { 560.0 } else { 440.0 }))
                .color(k.c.text_base)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        );
    if is_current {
        el = el.child(icon(k.glyph.check, k.text_size(13.0)).color(k.c.text_muted));
    }
    if let Some(keys) = shortcut {
        el = el.child(shortcut_pill(keys, k));
    }
    el
}

/// Right-click menu for a session row.
pub(crate) fn session_row_menu(
    s: &State,
    name: &str,
    anchor: impl Into<rune::PopupAnchor>,
    tx: &mut rune::Tx,
) {
    let names = s.session_names();
    let index = names.iter().position(|n| n == name).unwrap_or(0);
    let menu = PopupMenu::new()
        .item(PopupItem::new("new-tab", "New Tab in Session"))
        .item(PopupItem::new("rename", "Rename Session…"))
        .separator()
        .item(PopupItem::new("move-up", "Move Session Up").enabled(index > 0))
        .item(PopupItem::new("move-down", "Move Session Down").enabled(index + 1 < names.len()))
        .separator()
        .item(PopupItem::new("close", "Close Session").enabled(names.len() > 1));
    let name = name.to_string();
    tx.popup_menu(menu, anchor, move |s: &mut State, picked, tx| {
        let Some(picked) = picked else { return };
        match picked {
            "new-tab" => {
                s.sessions = None;
                match s.new_tab_in_session(&name) {
                    Ok(()) => s.notify_action(format!("New tab in “{name}”"), tx),
                    Err(err) => s.notify_error(err, tx),
                }
            }
            "rename" => {
                s.open_rename_session(Some(name.clone()));
            }
            "move-up" => s.move_session(&name, -1),
            "move-down" => s.move_session(&name, 1),
            "close" => {
                s.sessions = None;
                match s.close_session(&name) {
                    Ok(()) => s.notify_action(format!("Session “{name}” closed"), tx),
                    Err(err) => s.notify_error(err, tx),
                }
            }
            _ => {}
        }
    });
}

/// The floating session switcher panel.
pub(crate) fn session_picker(s: &State, k: &Kit, width: f32, _height: f32) -> El {
    let Some(picker) = &s.sessions else {
        return col();
    };
    let placeholder = if picker.rename {
        "Session name"
    } else {
        "Filter or create…"
    };

    let field = TextInput::new(&s.session_edit)
        .label(if picker.rename {
            "Rename session"
        } else {
            "Filter or create a session"
        })
        .placeholder(placeholder)
        .height(36.0)
        .width(None)
        .on_edit(|s: &mut State| &mut s.session_edit)
        .on_change(|s: &mut State, _| {
            if let Some(picker) = &mut s.sessions {
                picker.selected = 0;
                picker.mouse_active = false;
            }
        });
    let field = if picker.rename {
        field
    } else {
        field.leading_icon(k.glyph.search).leading_icon_size(14.0)
    };
    let field = field.build(k).key("session-picker-input");

    let panel_w = 360.0_f32.min(width - 16.0).max(260.0);
    let mut panel = col()
        .key("session-picker")
        .absolute(16.0, 56.0)
        .w(panel_w)
        .gap(8.0)
        .padding(10.0)
        .radius(18.0)
        .fill(k.c.bg_base.alpha(0.98))
        .border(1.0, k.c.border_base)
        // Padding and hint clicks keep the picker open and hand focus back to the field.
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            if s.sessions.is_some() {
                s.session_edit.focused = true;
                tx.focus("session-picker-input", false);
            }
        })
        .child(field);

    if picker.rename {
        panel = panel.child(
            row().w_full().h(24.0).px(8.0).center_y().child(
                text("↵ rename · Esc cancel".to_string())
                    .font(TextStyle::new(10.5, 450.0))
                    .color(k.c.text_faint),
            ),
        );
        return panel;
    }

    let choices = s.session_choices();
    let names = s.session_names();
    let selected = if picker.mouse_active {
        usize::MAX
    } else {
        picker.selected.min(choices.len().saturating_sub(1))
    };
    let mut list = col()
        .key("session-picker-list")
        .w_full()
        .h((choices.len() as f32 * 34.0 + 8.0).clamp(34.0, 300.0))
        .scroll(ScrollSpec::default())
        .px(4.0)
        .py(4.0)
        .gap(2.0);
    for (index, choice) in choices.iter().enumerate() {
        let mut row_el = picker_row(index, choice, index == selected, &s.session_name, &names, k);
        row_el = row_el.on_hover_change(|s: &mut State, inside, _tx: &mut rune::Tx| {
            if inside && let Some(picker) = &mut s.sessions {
                picker.mouse_active = true;
            }
        });
        if let SessionChoice::Session(name) = choice {
            let name = name.clone();
            row_el = row_el.on_secondary_press_local(move |s: &mut State, ev, tx| {
                session_row_menu(s, &name, ev.window(), tx);
            });
        }
        list = list.child(row_el);
    }
    panel.child(list)
}
