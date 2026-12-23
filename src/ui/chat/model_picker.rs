//! The chat's model and thinking picker: the composer chip, and the popover above it
//! with a search field, recent and per-provider model lists and a segmented thinking
//! control.

use rune::{
    Align, Color, El, Key, KeyEvent, ScrollSpec, Side, TextStyle, Tx, col, hairline, icon, row,
    text,
};
use rune_kit::{Kit, TextInput};

use crate::app::state::State;
use crate::chat::{AgentChat, ChatOption, ChatValue};
use crate::ui::icons;
use crate::ui::terminal::app_icon::{self, AppKind};

const SEARCH_KEY: &str = "model-picker-search";
const WIDTH: f32 = 360.0;
const LIST_MAX_H: f32 = 260.0;
const ROW_H: f32 = 30.0;

const ROW_TEXT: TextStyle = TextStyle::new(13.0, 440.0).lh(16.0);
const SMALL: TextStyle = TextStyle::new(12.0, 440.0).lh(16.0);
const SMALL_MED: TextStyle = TextStyle::new(12.0, 560.0).lh(16.0);
const HEADING: TextStyle = TextStyle::new(11.0, 560.0).lh(14.0);

/// The open picker: which pane's chat it belongs to and the highlighted row.
pub(crate) struct ModelPicker {
    pub(crate) chat: u64,
    pub(crate) active: usize,
}

struct Section<'a> {
    title: String,
    /// Recent rows come from different providers, so each names its own.
    names_provider: bool,
    values: Vec<&'a ChatValue>,
}

fn matches(value: &ChatValue, terms: &[String]) -> bool {
    let haystack = format!(
        "{} {} {}",
        value.label,
        value.value,
        value.provider().unwrap_or_default()
    )
    .to_lowercase();
    terms.iter().all(|term| haystack.contains(term.as_str()))
}

/// The list as drawn: "Recent" (hidden while searching), then one section per
/// provider in the agent's order.
fn sections<'a>(
    option: &'a ChatOption,
    recent: &[String],
    query: &str,
    fallback: &str,
) -> Vec<Section<'a>> {
    let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let mut out = Vec::new();
    if terms.is_empty() {
        let values: Vec<&ChatValue> = recent
            .iter()
            .filter_map(|id| option.values.iter().find(|value| value.value == *id))
            .collect();
        if !values.is_empty() {
            out.push(Section {
                title: String::from("Recent"),
                names_provider: true,
                values,
            });
        }
    }
    let first_provider = out.len();
    // Recent rows are shortcuts; don't list the same model twice in the open list.
    let recent_ids: &[String] = if terms.is_empty() { recent } else { &[] };
    for value in option.values.iter().filter(|value| matches(value, &terms)) {
        if recent_ids.contains(&value.value) {
            continue;
        }
        let title = value.provider().unwrap_or(fallback);
        match out[first_provider..]
            .iter_mut()
            .find(|section| section.title == title)
        {
            Some(section) => section.values.push(value),
            None => out.push(Section {
                title: title.to_string(),
                names_provider: false,
                values: vec![value],
            }),
        }
    }
    out
}

/// A provider id as a heading or row suffix shows it: "openai" reads "OpenAI".
fn provider_label(id: &str) -> String {
    match id {
        "openai" => String::from("OpenAI"),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect(),
                None => String::new(),
            }
        }
    }
}

fn option<'a>(chat: &'a AgentChat, category: &str) -> Option<&'a ChatOption> {
    chat.options
        .iter()
        .find(|option| option.category == category)
}

/// The picker's chat, only while its pane is the focused one.
fn target(s: &State) -> Option<&AgentChat> {
    let picker = s.model_picker.as_ref()?;
    let pane = s.pane();
    (pane.motion_id == picker.chat)
        .then_some(pane.chat.as_ref())
        .flatten()
}

fn visible_values<'a>(s: &State, chat: &'a AgentChat) -> Vec<&'a ChatValue> {
    let Some(models) = option(chat, "model") else {
        return Vec::new();
    };
    sections(
        models,
        &chat.recent_models,
        &s.model_query.text,
        &chat.agent,
    )
    .into_iter()
    .flat_map(|section| section.values)
    .collect()
}

fn trigger_key(motion_id: u64) -> String {
    format!("agent-chat-model-{motion_id}")
}

fn open(s: &mut State, motion_id: u64, tx: &mut Tx) {
    let Some(index) = s.panes.iter().position(|pane| pane.motion_id == motion_id) else {
        return;
    };
    s.focus(index);
    // Focusing the pane queues the composer's focus, which would steal the search field's.
    s.pending_chat_focus = None;
    s.palette = None;
    s.history_search = None;
    s.agent_center = None;
    s.sessions = None;
    s.model_query.clear();
    s.model_query.focused = true;
    s.model_picker = Some(ModelPicker {
        chat: motion_id,
        active: 0,
    });
    if let Some(chat) = s.chat_mut(motion_id) {
        chat.input.focused = false;
        chat.close_history_menu();
    }
    let active = target(s).and_then(|chat| {
        let current = &option(chat, "model")?.current;
        visible_values(s, chat)
            .iter()
            .position(|value| value.value == *current)
    });
    if let Some(picker) = &mut s.model_picker {
        picker.active = active.unwrap_or(0);
    }
    tx.focus_when_shown(SEARCH_KEY, false);
    if let Some(active) = active {
        tx.scroll_into_view(format!("model-picker-row-{active}"));
    }
}

/// Closes the picker and hands the keyboard back to the composer.
pub(crate) fn close(s: &mut State, tx: &mut Tx) {
    let Some(picker) = s.model_picker.take() else {
        return;
    };
    s.model_query.focused = false;
    if s.pane().motion_id == picker.chat
        && let Some(chat) = s.chat_mut(picker.chat)
    {
        chat.input.focused = true;
        tx.focus(format!("agent-chat-field-{}", picker.chat), false);
    }
}

fn choose_model(s: &mut State, value: &str, tx: &mut Tx) {
    if let Some(motion_id) = s.model_picker.as_ref().map(|picker| picker.chat)
        && let Some(chat) = s.chat_mut(motion_id)
        && let Some(id) = option(chat, "model").map(|models| models.id.clone())
    {
        chat.select_option(&id, value);
    }
    close(s, tx);
}

fn choose_thinking(s: &mut State, value: &str) {
    if let Some(motion_id) = s.model_picker.as_ref().map(|picker| picker.chat)
        && let Some(chat) = s.chat_mut(motion_id)
        && let Some(id) = option(chat, "thought_level").map(|levels| levels.id.clone())
    {
        chat.select_option(&id, value);
    }
}

fn step(len: usize, from: usize, back: bool) -> usize {
    if len == 0 {
        0
    } else if back {
        (from.min(len - 1) + len - 1) % len
    } else {
        (from + 1) % len
    }
}

fn navigates(key: &Key) -> bool {
    matches!(
        key,
        Key::Escape | Key::Enter | Key::Up | Key::Down | Key::Tab
    )
}

/// Chords the search field edits with; every other ⌘ chord belongs to the app.
fn edits_text(ev: &KeyEvent) -> bool {
    matches!(ev.key, Key::Left | Key::Right | Key::Backspace)
        || ['a', 'c', 'v', 'x', 'z'].into_iter().any(|c| {
            ev.is_command(c)
                || matches!(&ev.key, Key::Text(t) if t.eq_ignore_ascii_case(&c.to_string()))
        })
}

/// Whether the search field must see `ev` before any app shortcut does.
pub(crate) fn field_owns(s: &State, ev: &KeyEvent) -> bool {
    target(s).is_some()
        && if ev.mods.cmd {
            edits_text(ev)
        } else {
            !navigates(&ev.key)
        }
}

/// Keyboard routing while the picker is open. Returns true when consumed.
pub(crate) fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(chat) = target(s) else {
        s.model_picker = None;
        return false;
    };
    if ev.mods.cmd {
        close(s, tx);
        return false;
    }
    let active = s.model_picker.as_ref().map_or(0, |picker| picker.active);
    match ev.key {
        Key::Escape => close(s, tx),
        Key::Up | Key::Down => {
            let count = visible_values(s, chat).len();
            let next = step(count, active, matches!(ev.key, Key::Up));
            if let Some(picker) = &mut s.model_picker {
                picker.active = next;
            }
            tx.scroll_into_view(format!("model-picker-row-{next}"));
        }
        Key::Enter => {
            if let Some(value) = visible_values(s, chat)
                .get(active)
                .map(|value| value.value.clone())
            {
                choose_model(s, &value, tx);
            }
        }
        Key::Tab => {
            if let Some(levels) = option(chat, "thought_level") {
                let from = levels
                    .values
                    .iter()
                    .position(|level| level.value == levels.current)
                    .unwrap_or(0);
                let next = step(levels.values.len(), from, ev.mods.shift);
                if let Some(value) = levels.values.get(next).map(|level| level.value.clone()) {
                    choose_thinking(s, &value);
                }
            }
        }
        _ => {}
    }
    true
}

/// The brand behind a model, so each row is recognizable at a glance.
fn maker(value: &ChatValue, chat: &AgentChat) -> Option<AppKind> {
    let name = format!("{} {}", value.value, value.label).to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| name.contains(word));
    if has(&["claude", "anthropic", "sonnet", "opus", "haiku"]) {
        Some(AppKind::ClaudeCode)
    } else if has(&["gpt", "openai", "codex"]) {
        Some(AppKind::Codex)
    } else if has(&["gemini", "google"]) {
        Some(AppKind::Gemini)
    } else {
        // These agents only run their own maker's models.
        chat.kind
            .filter(|kind| matches!(kind, AppKind::ClaudeCode | AppKind::Codex))
    }
}

/// The composer chip: current model and thinking level. `None` when the agent
/// offers neither.
pub(crate) fn trigger(chat: &AgentChat, k: &Kit, motion_id: u64, open_now: bool) -> Option<El> {
    let model = option(chat, "model").map(ChatOption::current_label);
    let thinking = option(chat, "thought_level").map(ChatOption::current_label);
    if model.is_none() && thinking.is_none() {
        return None;
    }
    let spoken = [model.as_deref(), thinking.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ");
    let mut chip = row()
        .key(trigger_key(motion_id))
        .h(28.0)
        .max_w(260.0)
        .shrink()
        .min_w(0.0)
        .px(8.0)
        .gap(6.0)
        .center_y()
        .radius(8.0)
        .hover(k.c.hover)
        .label(format!("Model and thinking: {spoken}"))
        .on_press(move |s: &mut State, tx: &mut Tx| open(s, motion_id, tx));
    if open_now {
        chip = chip.fill(k.c.hover);
    }
    if let Some(model) = model {
        chip = chip.child(
            text(model)
                .font(SMALL_MED)
                .color(k.c.text_base)
                .truncate_fade()
                .shrink()
                .min_w(0.0),
        );
    }
    if let Some(thinking) = thinking {
        chip = chip.child(text(thinking).font(SMALL).color(k.c.text_muted));
    }
    Some(chip.child(icon(k.glyph.chevron_down, 11.0).color(k.c.icon_muted)))
}

fn model_row(
    index: usize,
    value: &ChatValue,
    provider: Option<&str>,
    chat: &AgentChat,
    current: bool,
    active: bool,
    k: &Kit,
) -> El {
    let glyph = match maker(value, chat) {
        Some(kind) => {
            app_icon::agent_avatar(kind, &format!("model-picker-icon-{index}"), 16.0, k.dark)
        }
        None => row()
            .size(16.0, 16.0)
            .center()
            .child(icons::sparkle_icon(13.0, k.c.icon_muted)),
    };
    let mut name = row()
        .gap(6.0)
        .center_y()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .child(
            text(value.short_label().to_string())
                .font(ROW_TEXT)
                .color(k.c.text_base)
                .truncate_fade()
                .shrink()
                .min_w(0.0),
        );
    if let Some(provider) = provider {
        name = name.child(
            text(format!("·  {}", provider_label(provider)))
                .font(ROW_TEXT)
                .color(k.c.text_faint)
                .truncate_fade()
                .shrink()
                .min_w(0.0),
        );
    }
    let picked = value.value.clone();
    let mut line = row()
        .key(format!("model-picker-row-{index}"))
        .w_full()
        .h(ROW_H)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(6.0)
        .fill(if active {
            k.c.hover
        } else {
            Color::TRANSPARENT
        })
        .label(value.short_label().to_string())
        .checked(current)
        .on_press(move |s: &mut State, tx: &mut Tx| choose_model(s, &picked, tx))
        .on_hover_change(move |s: &mut State, inside, _tx: &mut Tx| {
            if inside && let Some(picker) = &mut s.model_picker {
                picker.active = index;
            }
        })
        .child(glyph)
        .child(name);
    if current {
        line = line.child(icons::check_icon(13.0, k.c.text_base));
    }
    line
}

fn model_list(s: &State, chat: &AgentChat, models: &ChatOption, active: usize, k: &Kit) -> El {
    let mut list = col()
        .key("model-picker-list")
        .w_full()
        .max_h(LIST_MAX_H)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .px(6.0)
        .pb(6.0);
    let sections = sections(
        models,
        &chat.recent_models,
        &s.model_query.text,
        &chat.agent,
    );
    if sections.is_empty() {
        return list.child(
            row()
                .w_full()
                .h(48.0)
                .center()
                .child(text("No models found").font(SMALL).color(k.c.text_muted)),
        );
    }
    let mut index = 0;
    for (number, section) in sections.into_iter().enumerate() {
        list = list.child(
            row()
                .key(format!("model-picker-heading-{number}"))
                .w_full()
                .h(28.0)
                .px(8.0)
                .pb(4.0)
                .items_end()
                .child(
                    text(provider_label(&section.title))
                        .font(HEADING)
                        .color(k.c.text_muted)
                        .truncate_fade(),
                ),
        );
        for value in section.values {
            let provider = section.names_provider.then(|| value.provider()).flatten();
            list = list.child(model_row(
                index,
                value,
                provider,
                chat,
                value.value == models.current,
                index == active,
                k,
            ));
            index += 1;
        }
    }
    list
}

fn thinking_bar(levels: &ChatOption, k: &Kit) -> El {
    let mut track = row()
        .w_full()
        .padding(2.0)
        .gap(2.0)
        .radius(8.0)
        .fill(k.c.layer_01);
    for (index, level) in levels.values.iter().enumerate() {
        let on = level.value == levels.current;
        let picked = level.value.clone();
        let mut segment = row()
            .key(format!("model-picker-level-{index}"))
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .h(24.0)
            .px(4.0)
            .center()
            .radius(6.0)
            .label(level.label.clone())
            .checked(on)
            .on_press(move |s: &mut State, _tx: &mut Tx| choose_thinking(s, &picked))
            .child(
                text(level.label.clone())
                    .font(if on { SMALL_MED } else { SMALL })
                    .color(if on { k.c.text_base } else { k.c.text_muted })
                    .truncate_fade()
                    .shrink()
                    .min_w(0.0),
            );
        segment = if on {
            segment.fill(k.c.bg_base).border(1.0, k.c.border_base)
        } else {
            segment.hover(k.c.hover)
        };
        track = track.child(segment);
    }
    col()
        .key("model-picker-thinking")
        .w_full()
        .px(8.0)
        .pt(6.0)
        .pb(8.0)
        .gap(6.0)
        .child(
            row().w_full().px(4.0).center_y().child(
                text(levels.name.clone())
                    .font(HEADING)
                    .color(k.c.text_muted)
                    .grow(1.0),
            ),
        )
        .child(track)
}

/// The open popover, mounted at the window root so the pane can't clip it.
pub(crate) fn model_picker(s: &State, k: &Kit, width: f32) -> Option<El> {
    let picker = s.model_picker.as_ref()?;
    let chat = target(s)?;
    let mut panel = col()
        .key("model-picker")
        .role("dialog")
        .label("Choose model and thinking")
        .anchored_fit(trigger_key(picker.chat), Side::Top, Align::End, 8.0)
        .modal_tx(true, close)
        .w(WIDTH.min(width - 16.0))
        .radius(12.0)
        .fill(k.c.bg_base)
        .border(1.0, k.c.border_base);
    if let Some(models) = option(chat, "model") {
        let search = TextInput::new(&s.model_query)
            .label("Search models")
            .placeholder("Search models")
            .height(32.0)
            .width(None)
            .leading_icon(k.glyph.search)
            .leading_icon_size(14.0)
            .on_edit(|s: &mut State| &mut s.model_query)
            .on_change(|s: &mut State, tx: &mut Tx| {
                if let Some(picker) = &mut s.model_picker {
                    picker.active = 0;
                }
                tx.scroll_to_y("model-picker-list", 0.0);
            })
            .build(k)
            .key(SEARCH_KEY);
        panel = panel
            .child(row().w_full().padding(8.0).pb(2.0).child(search))
            .child(model_list(s, chat, models, picker.active, k));
    }
    if let Some(levels) = option(chat, "thought_level") {
        if option(chat, "model").is_some() {
            panel = panel.child(hairline(k.c.border_muted).w_full());
        }
        panel = panel.child(thinking_bar(levels, k));
    }
    Some(panel)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn models(ids: &[&str]) -> ChatOption {
        ChatOption {
            id: String::from("model"),
            name: String::from("Model"),
            category: String::from("model"),
            current: String::new(),
            values: ids.iter().map(|id| ChatValue::new(*id, *id)).collect(),
            legacy_model: false,
        }
    }

    fn shape(sections: &[Section<'_>]) -> Vec<(String, Vec<String>)> {
        sections
            .iter()
            .map(|section| {
                let names = section
                    .values
                    .iter()
                    .map(|value| value.short_label().to_string())
                    .collect();
                (section.title.clone(), names)
            })
            .collect()
    }

    #[test]
    fn models_group_by_provider_with_recent_first() {
        let option = models(&["anthropic/sonnet", "openai/gpt", "anthropic/opus", "local"]);
        let recent = [String::from("openai/gpt"), String::from("gone/model")];
        let owned = |title: &str, names: &[&str]| {
            (
                title.to_string(),
                names.iter().map(|name| name.to_string()).collect(),
            )
        };
        assert_eq!(
            shape(&sections(&option, &recent, "", "Pi")),
            vec![
                owned("Recent", &["gpt"]),
                owned("anthropic", &["sonnet", "opus"]),
                owned("Pi", &["local"]),
            ]
        );
        assert_eq!(
            shape(&sections(&option, &recent, "OPUS anthro", "Pi")),
            vec![owned("anthropic", &["opus"])],
            "every term must match and Recent hides while searching"
        );
        assert!(sections(&option, &recent, "nothing", "Pi").is_empty());
    }
}
