//! The native agent chat: an ACP agent's conversation drawn in the pane in
//! place of its terminal TUI. Layout and metrics follow opencode's session
//! view: a centered 696 pt transcript column, right-aligned user bubbles, the
//! kit's markdown widget for prose, compact 28 pt tool rows and a docked
//! composer with a send/stop button.

use rune::{
    Color, El, ScrollSpec, Span, TextStyle, Transition, auto_grow, col, el, row, text, text_input,
    tok,
};
use rune_kit::{Kit, Markdown, MarkdownStyle};

use crate::app::state::State;
use crate::chat::{AgentChat, ChatEntry, PendingPermission};
use crate::config::theme::Colors;
use crate::ui::chat::model_picker;
use crate::ui::icons;
use crate::ui::terminal::app_icon::{self, AppKind};

const CONTENT_W: f32 = 696.0;
const DOCK_SIDE: f32 = 12.0;
const BUBBLE_MAX: f32 = 570.5;

const UI: TextStyle = TextStyle::new(13.0, 440.0).lh(16.0);
const UI_MED: TextStyle = TextStyle::new(13.0, 530.0).lh(16.0);
const UI_SMALL: TextStyle = TextStyle::new(12.0, 440.0).lh(16.0);
const MD: TextStyle = TextStyle::new(14.0, 440.0).lh(22.4);
const BUBBLE: TextStyle = TextStyle::new(14.0, 440.0).lh(21.0);
const CODE: TextStyle = TextStyle::new(13.0, 440.0).lh(20.0).mono();
const THOUGHT: TextStyle = TextStyle::new(13.0, 440.0).lh(20.0);
const H1: TextStyle = TextStyle::new(17.0, 600.0).lh(24.0);
const H2: TextStyle = TextStyle::new(15.0, 600.0).lh(24.0);
const H3: TextStyle = TextStyle::new(13.0, 600.0).lh(20.0);
const H4: TextStyle = TextStyle::new(13.0, 550.0).lh(20.0);
pub(crate) fn project_name(s: &State, cwd: &str) -> Option<String> {
    if cwd.is_empty() || cwd == "." || cwd == "/" {
        return None;
    }
    let root = s
        .git
        .get(Some(cwd))
        .map_or(cwd, |status| status.root.as_str());
    root.trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .map(str::to_string)
}

/// The pane's body: the chat when one is bound to it, the terminal otherwise.
pub(crate) fn pane_body(s: &State, index: usize, k: &Kit, colors: Colors) -> El {
    match s.chat_for_pane(index) {
        Some(chat) => agent_chat(
            chat,
            k,
            s.panes[index].motion_id,
            project_name(s, &chat.cwd).as_deref(),
            s.model_picker
                .as_ref()
                .is_some_and(|picker| picker.chat == s.panes[index].motion_id),
        ),
        None => crate::ui::terminal::pane_grid(s, index, k, colors),
    }
}

/// A chat row rising into place as it mounts; `delay` staggers siblings.
fn enter(el: El, delay: f32) -> El {
    let el = el.motion(tok::motion::SNAPPY).transition(
        Transition::opacity()
            .combined(Transition::offset(0.0, 8.0))
            .springs(tok::motion::pair::SNAP),
    );
    if delay > 0.0 {
        el.enter_delay(delay)
    } else {
        el
    }
}

/// A small icon popping into place: the brand badge scales from half size with
/// a little bounce, so the icon itself is part of the chat's entrance.
fn icon_pop(el: El, delay: f32) -> El {
    let el = el.motion(tok::motion::SNAPPY).transition(
        Transition::scale(0.6)
            .allow_small_scale()
            .combined(Transition::opacity())
            .springs(tok::motion::pair::POP),
    );
    if delay > 0.0 {
        el.enter_delay(delay)
    } else {
        el
    }
}

/// The agent's brand badge for a chat avatar; an unidentified agent keeps the
/// tinted terminal glyph.
fn avatar(kind: Option<AppKind>, size: f32, key: &str, k: &Kit) -> El {
    match kind {
        Some(kind) => app_icon::agent_avatar(kind, key, size, k.dark),
        None => {
            let info_fg = rune_kit::legible_on_all(
                k.c.info.fg,
                &[k.c.bg_base, k.c.layer_01, k.c.layer_02],
                4.5,
            );
            col()
                .key(key)
                .w(size)
                .h(size)
                .center()
                .radius(size * 0.26)
                .fill(info_fg.alpha(0.14))
                .child(icons::terminal_icon(size * 0.5, info_fg))
        }
    }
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

fn pill(label: String, fg: Color, k: &Kit) -> El {
    let fg = rune_kit::legible_on_all(fg, &[k.c.bg_base, k.c.layer_01, k.c.layer_02], 4.5);
    row()
        .px(7.0)
        .h(18.0)
        .center()
        .radius(9.0)
        .fill(fg.alpha(0.12))
        .child(
            text(label)
                .font(TextStyle::new(10.5, 560.0).lh(14.0))
                .color(fg),
        )
}

fn markdown_style(k: &Kit) -> MarkdownStyle {
    let c = &k.c;
    MarkdownStyle::from_kit(k)
        .text(c.text_base)
        .muted(c.text_muted)
        .link(c.info.fg)
        .link_underline(Color::TRANSPARENT)
        .inline_code_bg(c.text_base.alpha(0.08))
        .inline_code_font(1.0, 530.0)
        .code_block(c.layer_01, c.border_muted)
        .code_block_text(c.text_base)
        .plain_code_text(c.text_muted)
        .quote(c.layer_03, 2.0, 12.0, c.text_muted)
        .rule(c.border_base)
        .body_font(MD)
        .code_block_font(CODE)
        .heading_font(1, H1)
        .heading_font(2, H2)
        .heading_font(3, H3)
        .heading_font(4, H4)
        .list(32.0, 8.0)
        .list_markers_outside(true)
        .list_nested_indent(16.0, 28.0)
}

/// A user bubble's markdown: body at the bubble font, headings scaled down so
/// they fit the bubble's line grid.
fn bubble_style(md: &MarkdownStyle) -> MarkdownStyle {
    md.clone()
        .body_font(BUBBLE)
        .heading_font(1, TextStyle::new(15.0, 670.0).lh(21.0))
        .heading_font(2, TextStyle::new(14.0, 670.0).lh(21.0))
        .heading_font(3, TextStyle::new(14.0, 600.0).lh(21.0))
        .heading_font(4, TextStyle::new(13.0, 600.0).lh(21.0))
}

fn agent_icon(kind: &str, k: &Kit) -> El {
    let color = k.c.icon_muted;
    match kind {
        "read" => icons::file_icon(14.0, color),
        "edit" => icons::pencil_icon(14.0, color),
        "execute" => icons::terminal_icon(14.0, color),
        "search" => icons::search_icon(14.0, color),
        "fetch" => icons::globe_icon(14.0, color),
        "think" => icons::sparkle_icon(14.0, color),
        _ => icons::sparkle_icon(14.0, color),
    }
}

fn tool_el(index: usize, entry: &ChatEntry, k: &Kit) -> El {
    let fg = tone_color(entry.tone, k);
    let mut line = row()
        .key(format!("agent-chat-line-{index}"))
        .w_full()
        .h(28.0)
        .px(6.0)
        .gap(8.0)
        .center_y()
        .radius(6.0)
        .hover(k.c.hover)
        .child(agent_icon(entry.kind, k))
        .child(
            text(entry.text.clone())
                .font(UI)
                .color(k.c.text_muted)
                .truncate_fade()
                .shrink()
                .min_w(0.0),
        );
    if entry.detail.is_empty() {
        line = line.child(el().grow(1.0));
    } else {
        line = line.child(
            text(entry.detail.clone())
                .font(CODE)
                .color(k.c.text_base)
                .truncate_fade()
                .grow(1.0)
                .min_w(0.0),
        );
    }
    match entry.badge.as_str() {
        "" => {}
        "Done" => line = line.child(icons::check_icon(13.0, k.c.success.fg)),
        "Failed" => line = line.child(icons::close_icon(13.0, k.c.danger.fg)),
        _ => line = line.child(pill(entry.badge.clone(), fg, k)),
    }
    line
}

fn permission_el(
    index: usize,
    entry: &ChatEntry,
    pending: &PendingPermission,
    k: &Kit,
    motion_id: u64,
) -> El {
    let card = col()
        .key(format!("agent-chat-line-{index}"))
        .w_full()
        .gap(10.0)
        .padding(12.0)
        .radius(10.0)
        .fill(k.c.warning.fg.alpha(0.08))
        .border(1.0, k.c.warning.fg.alpha(0.28))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text("Allow?".to_string())
                        .font(UI_MED)
                        .color(k.c.warning.fg),
                )
                .child(
                    text(entry.text.clone())
                        .font(UI)
                        .color(k.c.text_base)
                        .truncate_fade()
                        .grow(1.0)
                        .min_w(0.0),
                ),
        );
    let mut buttons = row().w_full().gap(8.0).flex_wrap();
    for (option_index, option) in pending.options.iter().enumerate() {
        let allow = option.kind == "allow";
        let fg = if allow {
            k.c.success.fg
        } else {
            k.c.text_muted
        };
        let border = if allow {
            k.c.success.fg.alpha(0.45)
        } else {
            k.c.border_base
        };
        buttons = buttons.child(
            row()
                .key(format!("agent-chat-permission-{index}-{option_index}"))
                .h(30.0)
                .px(12.0)
                .center_y()
                .radius(8.0)
                .fill(if allow { fg.alpha(0.12) } else { k.c.layer_01 })
                .border(1.0, border)
                .hover(k.c.hover)
                .label(option.name.clone())
                .on_press(move |s: &mut State, _tx: &mut rune::Tx| {
                    if let Some(chat) = s.chat_mut(motion_id) {
                        chat.answer_permission(option_index);
                    }
                })
                .child(text(option.name.clone()).font(UI_MED).color(if allow {
                    fg
                } else {
                    k.c.text_base
                })),
        );
    }
    card.child(buttons)
}

fn status_el(index: usize, entry: &ChatEntry, k: &Kit) -> El {
    let fg = tone_color(entry.tone, k);
    let mut line = row()
        .key(format!("agent-chat-line-{index}"))
        .w_full()
        .py(2.0)
        .gap(8.0)
        .center_y()
        .justify_center();
    if !entry.badge.is_empty() {
        line = line.child(pill(entry.badge.clone(), fg, k));
    }
    line.child(
        text(entry.text.clone())
            .font(UI_SMALL)
            .color(if entry.tone == "neutral" {
                k.c.text_muted
            } else {
                fg
            })
            .wrap(),
    )
}

fn entry_el(
    index: usize,
    entry: &ChatEntry,
    k: &Kit,
    md: &MarkdownStyle,
    bubble_md: &MarkdownStyle,
    pending: Option<&PendingPermission>,
    motion_id: u64,
) -> El {
    let key = format!("agent-chat-line-{index}");
    let shown = if entry.streaming && entry.role == "thought" {
        format!("{}▍", entry.text)
    } else {
        entry.text.clone()
    };
    let el = match entry.role {
        "user" => row().key(key.clone()).w_full().justify_end().child(
            col()
                .max_w(BUBBLE_MAX)
                .px(14.0)
                .py(10.0)
                .radius(14.0)
                .fill(k.c.layer_02)
                .child(
                    Markdown::new(&shown)
                        .key(format!("{key}-md"))
                        .style(bubble_md.clone())
                        .selectable(true)
                        .wrap_anywhere(true)
                        .build(k),
                ),
        ),
        "agent" => Markdown::new(&shown)
            .key(key)
            .style(md.clone())
            .streaming(entry.streaming)
            .selectable(true)
            .copy_source(true)
            .wrap_anywhere(true)
            .build(k)
            .w_full(),
        "thought" => row()
            .key(key)
            .w_full()
            .gap(8.0)
            .items_start()
            .child(
                row()
                    .pt(3.0)
                    .child(icons::sparkle_icon(13.0, k.c.icon_faint)),
            )
            .child(
                text(shown)
                    .font(THOUGHT)
                    .color(k.c.text_muted)
                    .wrap()
                    .grow(1.0)
                    .min_w(0.0),
            ),
        "tool" => tool_el(index, entry, k),
        "permission" => match pending {
            Some(pending) => permission_el(index, entry, pending, k, motion_id),
            None => status_el(index, entry, k),
        },
        "status" => status_el(index, entry, k),
        _ => row()
            .key(key)
            .w_full()
            .justify_center()
            .child(text(shown).font(UI_SMALL).color(k.c.text_faint).wrap()),
    };
    enter(el, 0.0)
}

/// The chat filling its pane, bound to the pane's motion id by `State::open_agent_chat`.
pub(crate) fn agent_chat(
    chat: &AgentChat,
    k: &Kit,
    motion_id: u64,
    project: Option<&str>,
    picking_model: bool,
) -> El {
    let tone = tone_color(chat.tone, k);
    let md = markdown_style(k);
    let bubble_md = bubble_style(&md);
    let header = row()
        .key("agent-chat-header")
        .w_full()
        .h(48.0)
        .px(16.0)
        .center_y()
        .gap(10.0)
        .motion(tok::motion::SNAPPY)
        .transition(
            Transition::opacity()
                .combined(Transition::offset(0.0, -6.0))
                .springs(tok::motion::pair::SNAP),
        )
        .child(icon_pop(
            avatar(chat.kind, 24.0, "agent-chat-avatar", k),
            0.02,
        ))
        .child(
            text(chat.agent.clone())
                .font(UI_MED)
                .color(k.c.text_base)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(pill(chat.status.clone(), tone, k))
        .child(
            row()
                .key("agent-chat-history")
                .w(28.0)
                .h(28.0)
                .center()
                .radius(7.0)
                .hover(k.c.hover)
                .label("Chat history")
                .on_press(move |s: &mut State, _tx: &mut rune::Tx| {
                    if let Some(chat) = s.chat_mut(motion_id) {
                        chat.toggle_history_menu();
                    }
                })
                .child(icons::history_icon(15.0, k.c.text_muted)),
        )
        .child(
            row()
                .key("agent-chat-close")
                .w(28.0)
                .h(28.0)
                .center()
                .radius(7.0)
                .hover(k.c.hover)
                .label("Close chat")
                .on_press(move |s: &mut State, _tx: &mut rune::Tx| s.close_chat(motion_id))
                .child(icons::close_icon(14.0, k.c.text_muted)),
        );

    // The composer lives inside the centered welcome until the first message, then docks at the bottom.
    let composer = |centered: bool| -> El {
        let value = chat.input.text.as_str();
        let can_send = !chat.busy && !value.trim().is_empty();
        let hint = if chat.busy {
            "Esc closes · Ctrl+C stops"
        } else if value.trim().is_empty() {
            "Enter sends · Esc closes"
        } else {
            "Enter sends · Esc closes · Ctrl+C clears"
        };
        let mut bottom = row().w_full().center_y().gap(8.0).child(
            text(hint.to_string())
                .font(UI_SMALL)
                .color(k.c.text_faint)
                .truncate_fade()
                .grow(1.0)
                .min_w(0.0),
        );
        bottom = bottom.children(model_picker::trigger(chat, k, motion_id, picking_model));
        if chat.busy {
            bottom = bottom.child(
                row()
                    .key("agent-chat-stop")
                    .size(28.0, 28.0)
                    .center()
                    .radius(8.0)
                    .fill(k.c.text_base)
                    .hover(k.c.text_base.alpha(0.85))
                    .label("Stop agent")
                    .on_press(move |s: &mut State, _tx: &mut rune::Tx| {
                        if let Some(chat) = s.chat_mut(motion_id) {
                            chat.cancel();
                        }
                    })
                    .child(icons::stop_icon(14.0, k.c.bg_base)),
            );
        } else {
            bottom = bottom.child(
                row()
                    .key("agent-chat-send")
                    .size(28.0, 28.0)
                    .center()
                    .radius(8.0)
                    .fill(if can_send {
                        k.c.text_base
                    } else {
                        k.c.layer_02
                    })
                    .hover(if can_send {
                        k.c.text_base.alpha(0.85)
                    } else {
                        k.c.layer_02
                    })
                    .label("Send")
                    .on_press(move |s: &mut State, _tx: &mut rune::Tx| {
                        if let Some(chat) = s.chat_mut(motion_id) {
                            chat.submit();
                        }
                    })
                    .child(icons::arrow_up_icon(
                        16.0,
                        if can_send {
                            k.c.bg_base
                        } else {
                            k.c.text_faint
                        },
                    )),
            );
        }

        let input_row = col()
            .key("agent-chat-input")
            .w_full()
            .gap(8.0)
            .px(12.0)
            .pt(10.0)
            .pb(8.0)
            .radius(10.0)
            .fill(if chat.input.focused {
                k.c.layer_02
            } else {
                k.c.layer_01
            })
            .transition_motion(tok::motion::SNAPPY, tok::motion::SNAP)
            .child(auto_grow(
                text_input(&chat.input, MD)
                    .key(format!("agent-chat-field-{motion_id}"))
                    .w_full()
                    .color(k.c.text_base)
                    .placeholder(format!("Ask {}…", chat.agent), k.c.text_faint)
                    .label(format!("Ask {}", chat.agent))
                    .on_edit_opt(rune::edit_access_opt(move |s: &mut State| {
                        s.chat_mut(motion_id).map(|chat| &mut chat.input)
                    })),
                1,
                8,
            ))
            .child(bottom);

        let dock = enter(
            col()
                .key("agent-chat-dock")
                .w_full()
                .items_center()
                .px(DOCK_SIDE)
                .pb(12.0)
                .pt(6.0)
                .child(
                    col()
                        .w_full()
                        .max_w(CONTENT_W + 2.0 * DOCK_SIDE)
                        .child(input_row),
                ),
            0.08,
        );
        if centered {
            dock.pt(20.0).pb(0.0).px(0.0)
        } else {
            dock
        }
    };

    let body = if chat.entries.is_empty() {
        let accent = chat
            .kind
            .and_then(|kind| app_icon::agent_accent(kind, k.dark))
            .unwrap_or(k.c.text_base);
        let title = match project {
            Some(project) => {
                let prefix = "What should we build in ";
                let full = format!("{prefix}{project}?");
                let start = prefix.len();
                let end = start + project.len();
                text(full).font(H1).color(k.c.text_base).spans([
                    Span::new(0, usize::MAX >> 1).color(k.c.text_base),
                    Span::new(start, end)
                        .color(accent)
                        .weight(600.0)
                        .underline(accent),
                ])
            }
            None => text("What should we build?").font(H1).color(k.c.text_base),
        };
        let subtitle = if project.is_some() {
            format!("Ask {} to work in this project", chat.agent)
        } else {
            format!("Ask {} to work on your project", chat.agent)
        };
        let avatar = icon_pop(
            avatar(chat.kind, 40.0, "agent-chat-welcome-avatar", k),
            0.02,
        );
        col()
            .key("agent-chat-welcome")
            .w_full()
            .grow(1.0)
            .shrink()
            .min_h(0.0)
            .center()
            .gap(10.0)
            .padding(24.0)
            .child(avatar)
            .child(enter(title, 0.06))
            .child(enter(
                text(subtitle)
                    .font(UI)
                    .color(k.c.text_muted)
                    .truncate()
                    .max_w(520.0),
                0.10,
            ))
            .child(enter(
                text("Type below · Enter sends · Esc returns to the terminal".to_string())
                    .font(UI_SMALL)
                    .color(k.c.text_faint),
                0.14,
            ))
            .child(composer(true))
    } else {
        let mut lines = col().w_full().max_w(CONTENT_W).gap(12.0);
        for (index, entry) in chat.entries.iter().enumerate() {
            let pending = if entry.role == "permission" {
                chat.permission.as_ref()
            } else {
                None
            };
            lines = lines.child(entry_el(
                index, entry, k, &md, &bubble_md, pending, motion_id,
            ));
        }
        enter(
            col()
                .key("agent-chat-transcript")
                .w_full()
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::stick_bottom())
                .items_center()
                .px(DOCK_SIDE)
                .py(16.0)
                .child(lines),
            0.04,
        )
    };

    let mut root = col()
        .key("agent-chat")
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .on_any_press(move |s: &mut State, _button, ev, _tx| {
            s.focus_chat_at(motion_id, ev.window_x, ev.window_y);
        })
        .child(header)
        .child(body);
    if !chat.entries.is_empty() {
        root = root.child(composer(false));
    }
    root
}
