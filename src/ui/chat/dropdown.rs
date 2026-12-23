//! The project's own dropdown menu: a small anchored panel of rows that the
//! chat's history uses instead of the host popup menu, so its rows can carry a
//! label plus an age hint and a check mark for the active item.

use std::rc::Rc;

use rune::tok::TextStyle;
use rune::{Align, Color, El, ScrollSpec, Side, Tx, col, row, text};
use rune_kit::Kit;

use crate::app::state::State;
use crate::ui::icons;

/// One selectable row.
pub(crate) struct DropdownItem {
    pub(crate) id: String,
    pub(crate) label: String,
    /// Muted right-aligned text (an age, a count); empty hides it.
    pub(crate) hint: String,
    /// The current entry: a leading check mark.
    pub(crate) checked: bool,
    /// Leading glyph that takes the check mark's slot (a "New chat" plus).
    pub(crate) lead: Option<El>,
    /// Trailing control shown instead of `hint` while the row is hovered.
    pub(crate) trailing: Option<El>,
}

impl DropdownItem {
    pub(crate) fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            hint: String::new(),
            checked: false,
            lead: None,
            trailing: None,
        }
    }

    pub(crate) fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = hint.into();
        self
    }

    pub(crate) fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub(crate) fn lead(mut self, lead: El) -> Self {
        self.lead = Some(lead);
        self
    }

    pub(crate) fn trailing(mut self, trailing: El) -> Self {
        self.trailing = Some(trailing);
        self
    }
}

/// An anchored dropdown below a keyed element, ending at its right edge.
pub(crate) struct Dropdown {
    key: String,
    anchor: String,
    width: f32,
    max_h: f32,
    items: Vec<DropdownItem>,
    selected: usize,
    on_hover: Option<Rc<dyn Fn(&mut State, &str, bool)>>,
}

impl Dropdown {
    pub(crate) fn new(key: impl Into<String>, anchor: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            anchor: anchor.into(),
            width: 300.0,
            max_h: 300.0,
            items: Vec::new(),
            selected: 0,
            on_hover: None,
        }
    }

    /// Hover changes per row, keyed by the item id, so a row can reveal a control.
    pub(crate) fn on_hover(mut self, f: impl Fn(&mut State, &str, bool) + 'static) -> Self {
        self.on_hover = Some(Rc::new(f));
        self
    }

    pub(crate) fn item(mut self, item: DropdownItem) -> Self {
        self.items.push(item);
        self
    }

    /// The row keyboard navigation starts on.
    pub(crate) fn selected(mut self, selected: usize) -> Self {
        self.selected = selected;
        self
    }

    /// Renders the panel; mount it at the view's root so it escapes any clipping
    /// ancestor. Rows press `on_pick(id)` then `on_close`; nothing else here owns
    /// open/close state, the caller does.
    pub(crate) fn build(
        self,
        k: &Kit,
        on_pick: impl Fn(&mut State, &str, &mut Tx) + 'static,
        on_close: impl Fn(&mut State, &mut Tx) + 'static,
    ) -> El {
        type PickFn = Rc<dyn Fn(&mut State, &str, &mut Tx)>;
        type CloseFn = Rc<dyn Fn(&mut State, &mut Tx)>;
        let on_pick: PickFn = Rc::new(on_pick);
        let on_close: CloseFn = Rc::new(on_close);
        let on_hover = self.on_hover;
        let mut list = col().w_full().gap(2.0);
        for (index, item) in self.items.into_iter().enumerate() {
            let pick = Rc::clone(&on_pick);
            let close = Rc::clone(&on_close);
            let id = item.id.clone();
            let highlighted = index == self.selected;
            let mut row_el = row()
                .key(format!("{}-row-{}", self.key, index))
                .w_full()
                .h(32.0)
                .px(10.0)
                .radius(6.0)
                .gap(8.0)
                .center_y()
                .fill(if highlighted {
                    k.c.hover
                } else {
                    Color::TRANSPARENT
                })
                .hover(k.c.hover)
                .label(item.label.clone())
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    pick(s, &id, tx);
                    close(s, tx);
                })
                .child(match item.lead {
                    Some(lead) => lead,
                    None if item.checked => icons::check_icon(13.0, k.c.text_muted),
                    None => row().w(13.0),
                })
                .child(
                    text(item.label)
                        .font(TextStyle::new(13.0, 440.0))
                        .color(k.c.text_base)
                        .truncate_fade()
                        .grow(1.0)
                        .min_w(0.0),
                );
            if let Some(on_hover) = &on_hover {
                let hover = Rc::clone(on_hover);
                let hover_id = item.id.clone();
                row_el = row_el.on_hover_change(move |s: &mut State, inside, _tx: &mut Tx| {
                    hover(s, &hover_id, inside);
                });
            }
            if let Some(trailing) = item.trailing {
                row_el = row_el.child(trailing);
            } else if !item.hint.is_empty() {
                row_el = row_el.child(
                    text(item.hint)
                        .font(TextStyle::new(11.5, 400.0))
                        .color(k.c.text_faint),
                );
            }
            list = list.child(row_el);
        }
        col()
            .key(self.key)
            .anchored_fit(self.anchor, Side::Bottom, Align::End, 6.0)
            .w(self.width)
            .max_h(self.max_h)
            .padding(6.0)
            .radius(12.0)
            .fill(k.c.bg_base)
            .border(1.0, k.c.border_base)
            .scroll(ScrollSpec::default())
            .child(list)
    }
}

/// The chat history dropdown: "New chat" plus every saved conversation for the
/// agent and its working directory, newest first.
pub(crate) fn chat_history(chat: &crate::chat::AgentChat, k: &Kit) -> El {
    let active = chat.active_history();
    let mut menu = Dropdown::new("agent-chat-history-menu", "agent-chat-history")
        .selected(chat.history_selected)
        .item(DropdownItem::new("new", "New chat").lead(icons::plus_icon(13.0, k.c.text_muted)));
    for (index, session) in chat.history_sessions().into_iter().enumerate() {
        let path = session.path.to_string_lossy().to_string();
        let age = session.age();
        let checked = active.as_deref() == Some(path.as_str());
        let title = session.title.clone();
        let mut item = DropdownItem::new(path.clone(), title.clone())
            .hint(age)
            .checked(checked);
        if chat.history_hover.as_deref() == Some(path.as_str()) {
            let target = session.path.clone();
            item = item.trailing(
                row()
                    .key(format!("agent-chat-history-delete-{index}"))
                    .w(20.0)
                    .h(20.0)
                    .center()
                    .radius(4.0)
                    .hover(k.c.border_base)
                    .role("button")
                    .label(format!("Delete chat {title}"))
                    .help("Delete chat")
                    .on_press(move |s: &mut State, _tx: &mut Tx| {
                        if let Some(chat) = s.pane_mut().chat.as_mut() {
                            chat.delete_history(&target);
                        }
                    })
                    .child(icons::trash_icon(12.0, k.c.text_muted)),
            );
        }
        menu = menu.item(item);
    }
    menu.on_hover(|s: &mut State, id: &str, inside| {
        if let Some(chat) = s.pane_mut().chat.as_mut() {
            chat.set_history_hover(id, inside);
        }
    })
    .build(
        k,
        |s: &mut State, picked: &str, _tx: &mut Tx| {
            if let Some(chat) = s.pane_mut().chat.as_mut() {
                if picked == "new" {
                    chat.start_new_session();
                } else {
                    chat.open_history(std::path::Path::new(picked));
                }
            }
        },
        |s: &mut State, _tx: &mut Tx| {
            if let Some(chat) = s.pane_mut().chat.as_mut() {
                chat.close_history_menu();
            }
        },
    )
}
