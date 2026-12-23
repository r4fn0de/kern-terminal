use rune::{Key, KeyEvent, Mods, PointerButton, Tx};

use crate::app::pane_layout::Direction;
use crate::app::state::{HistoryResult, HistorySearch, Search, State};
use crate::config::TabLayout;
use crate::plugins::CommandPaletteState;
use crate::ui::chat::model_picker;

/// One row in the Command Palette: a native kern action or a plugin command.
pub(crate) enum PaletteEntry {
    Native(&'static str, NativeAction),
    Workspace(String),
    Plugin {
        id: String,
        title: String,
        plugin: String,
        description: String,
        shortcut: Option<String>,
    },
}

#[derive(Clone, Copy)]
pub(crate) enum NativeAction {
    NewTab,
    SplitPane,
    SplitBelow,
    ClosePane,
    ToggleSidebar,
    OpenSettings,
    ReloadPlugins,
    ClearTerminal,
    TogglePaneZoom,
    BalancePanes,
    ResizePaneLeft,
    ResizePaneRight,
    ResizePaneUp,
    ResizePaneDown,
    FocusPaneLeft,
    FocusPaneRight,
    FocusPaneUp,
    FocusPaneDown,
    ResumeProgram,
    JumpPrevPrompt,
    JumpNextPrompt,
    CopyLastOutput,
    CopyLastCommand,
    CommandActions,
    DetachSession,
    ReattachSession,
    OpenSessions,
    NewSession,
    RenameSession,
}

const NATIVE_COMMANDS: &[(&str, NativeAction)] = &[
    ("New Tab", NativeAction::NewTab),
    ("Split Right", NativeAction::SplitPane),
    ("Split Below", NativeAction::SplitBelow),
    ("Close Pane", NativeAction::ClosePane),
    ("Toggle Sidebar", NativeAction::ToggleSidebar),
    ("Open Settings", NativeAction::OpenSettings),
    ("Reload Plugins", NativeAction::ReloadPlugins),
    ("Clear Terminal", NativeAction::ClearTerminal),
    ("Toggle Pane Zoom", NativeAction::TogglePaneZoom),
    ("Balance Panes", NativeAction::BalancePanes),
    ("Focus Pane Left", NativeAction::FocusPaneLeft),
    ("Focus Pane Right", NativeAction::FocusPaneRight),
    ("Focus Pane Up", NativeAction::FocusPaneUp),
    ("Focus Pane Down", NativeAction::FocusPaneDown),
    ("Resize Pane Left", NativeAction::ResizePaneLeft),
    ("Resize Pane Right", NativeAction::ResizePaneRight),
    ("Resize Pane Up", NativeAction::ResizePaneUp),
    ("Resize Pane Down", NativeAction::ResizePaneDown),
    ("Resume Saved Program", NativeAction::ResumeProgram),
    ("Jump to Previous Command", NativeAction::JumpPrevPrompt),
    ("Jump to Next Command", NativeAction::JumpNextPrompt),
    ("Copy Last Command Output", NativeAction::CopyLastOutput),
    ("Copy Last Command", NativeAction::CopyLastCommand),
    ("Last Command Actions", NativeAction::CommandActions),
    ("Detach Session", NativeAction::DetachSession),
    (
        "Reattach Last Detached Session",
        NativeAction::ReattachSession,
    ),
    ("Switch Session", NativeAction::OpenSessions),
    ("New Session", NativeAction::NewSession),
    ("Rename Session", NativeAction::RenameSession),
];

/// The palette rows surviving the query: native commands first, then plugin commands.
pub(crate) fn palette_entries(s: &State) -> Vec<PaletteEntry> {
    let Some(palette) = &s.palette else {
        return Vec::new();
    };
    let needle = palette.query.to_lowercase();
    let matches = |label: &str| needle.is_empty() || label.to_lowercase().contains(&needle);
    let mut out = Vec::new();
    for (label, action) in NATIVE_COMMANDS {
        // Session actions only exist when they can act: detach needs a connected mirror in
        // the focused pane, reattach needs a session detached earlier in this window.
        let available = match action {
            NativeAction::DetachSession => s
                .panes
                .get(s.active)
                .is_some_and(|pane| pane.session.persistent_connected()),
            NativeAction::ReattachSession => s.last_detached_session.is_some(),
            _ => true,
        };
        if available && matches(label) {
            out.push(PaletteEntry::Native(label, *action));
        }
    }
    for name in crate::app::workspace::Workspace::list_named() {
        let label = format!("Open Workspace: {name}");
        if matches(&label) {
            out.push(PaletteEntry::Workspace(name));
        }
    }
    for (plugin, id, title, _category, description, shortcut) in s.plugins.command_list() {
        let label = if title.is_empty() {
            id.clone()
        } else {
            title.clone()
        };
        if matches(&label) || matches(&plugin) {
            out.push(PaletteEntry::Plugin {
                id,
                title: label,
                plugin,
                description,
                shortcut,
            });
        }
    }
    out
}

pub(crate) fn run_palette_entry(s: &mut State, index: usize, tx: &mut Tx) {
    let entries = palette_entries(s);
    let Some(entry) = entries.get(index) else {
        return;
    };
    enum Todo {
        Native(NativeAction),
        Workspace(String),
        Plugin(String),
    }
    let todo = match entry {
        PaletteEntry::Native(_, action) => Todo::Native(*action),
        PaletteEntry::Workspace(name) => Todo::Workspace(name.clone()),
        PaletteEntry::Plugin { id, .. } => Todo::Plugin(id.clone()),
    };
    s.palette = None;
    match todo {
        Todo::Native(NativeAction::NewTab) => {
            s.new_tab();
        }
        Todo::Native(NativeAction::SplitPane) => {
            s.split();
        }
        Todo::Native(NativeAction::SplitBelow) => {
            s.split_below();
        }
        Todo::Native(NativeAction::ClosePane) => s.close_pane_or_confirm(tx),
        Todo::Native(NativeAction::ToggleSidebar) => s.toggle_sidebar(tx),
        Todo::Native(NativeAction::OpenSettings) => s.open_settings(tx),
        Todo::Native(NativeAction::ReloadPlugins) => {
            s.plugins.reload_all();
        }
        Todo::Workspace(name) => match s.open_named_workspace(&name) {
            Ok(()) => {}
            Err(err) => s.notify_error(err, tx),
        },
        Todo::Native(NativeAction::ClearTerminal) => {
            write_active(s, b"\x0c");
        }
        Todo::Native(NativeAction::TogglePaneZoom) => {
            s.toggle_zoom();
        }
        Todo::Native(NativeAction::BalancePanes) => {
            s.balance_panes();
        }
        Todo::Native(NativeAction::ResizePaneLeft) => {
            s.resize_direction(Direction::Left);
        }
        Todo::Native(NativeAction::ResizePaneRight) => {
            s.resize_direction(Direction::Right);
        }
        Todo::Native(NativeAction::ResizePaneUp) => {
            s.resize_direction(Direction::Up);
        }
        Todo::Native(NativeAction::ResizePaneDown) => {
            s.resize_direction(Direction::Down);
        }
        Todo::Native(NativeAction::FocusPaneLeft) => {
            s.focus_direction(Direction::Left);
        }
        Todo::Native(NativeAction::FocusPaneRight) => {
            s.focus_direction(Direction::Right);
        }
        Todo::Native(NativeAction::FocusPaneUp) => {
            s.focus_direction(Direction::Up);
        }
        Todo::Native(NativeAction::FocusPaneDown) => {
            s.focus_direction(Direction::Down);
        }
        Todo::Native(NativeAction::DetachSession) => match s.detach_pane(s.active) {
            Ok(_) => {}
            Err(err) => s.notify_error(err, tx),
        },
        Todo::Native(NativeAction::ReattachSession) => {
            let Some(id) = s.last_detached_session.clone() else {
                return;
            };
            match s.attach_session(&id) {
                Ok(_) => {
                    s.last_detached_session = None;
                }
                Err(err) => s.notify_error(err, tx),
            }
        }
        Todo::Native(NativeAction::ResumeProgram) => match s.resume_pane(s.active) {
            Ok(_) => {}
            Err(err) => s.notify_error(err, tx),
        },
        Todo::Native(NativeAction::JumpPrevPrompt) => {
            s.jump_prompt(-1);
        }
        Todo::Native(NativeAction::JumpNextPrompt) => {
            s.jump_prompt(1);
        }
        Todo::Native(NativeAction::CopyLastOutput) => {
            if let Some(text) = s.last_command_output() {
                tx.copy(text);
            }
        }
        Todo::Native(NativeAction::CopyLastCommand) => {
            if let Some(text) = s.last_command_text() {
                tx.copy(text);
            }
        }
        Todo::Native(NativeAction::CommandActions) => s.open_last_command_menu(tx),
        Todo::Native(NativeAction::OpenSessions) => s.open_sessions(),
        Todo::Native(NativeAction::NewSession) => match s.new_session_auto() {
            Ok(name) => s.notify_action(format!("Session “{name}”"), tx),
            Err(err) => s.notify_error(err, tx),
        },
        Todo::Native(NativeAction::RenameSession) => s.open_rename_session(None),
        Todo::Plugin(id) => {
            s.refresh_plugin_snapshot();
            s.plugins.run_command(&id, None);
            let effects = s.plugins.take_effects();
            s.apply_plugin_effects(effects, tx);
        }
    }
}

/// Keyboard routing while the command history search is open. Returns true when consumed.
fn history_search_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let count = s.history_entries().len();
    if ev.mods.cmd && !ev.mods.shift && !ev.mods.alt && !ev.mods.ctrl && command_text(ev, 'c') {
        if let Some(entry) = s.history_entries().get(
            s.history_search
                .as_ref()
                .map(|search| search.selected)
                .unwrap_or(0),
        ) {
            tx.copy(entry.command.clone());
        }
        return true;
    }
    if ev.mods.cmd && !ev.mods.shift && !ev.mods.alt && !ev.mods.ctrl && command_text(ev, 'd') {
        if let Some(search) = &mut s.history_search {
            search.all_dirs = !search.all_dirs;
            search.selected = 0;
        }
        return true;
    }
    if ev.mods.cmd && !ev.mods.shift && !ev.mods.alt && !ev.mods.ctrl && command_text(ev, 'r') {
        if let Some(search) = &mut s.history_search {
            search.result = match search.result {
                HistoryResult::All => HistoryResult::Success,
                HistoryResult::Success => HistoryResult::Error,
                HistoryResult::Error => HistoryResult::All,
            };
            search.selected = 0;
        }
        return true;
    }
    match &ev.key {
        Key::Escape => s.history_search = None,
        Key::Enter => {
            let selected = s
                .history_search
                .as_ref()
                .map(|search| search.selected)
                .unwrap_or(0);
            let command = s
                .history_entries()
                .into_iter()
                .nth(selected)
                .map(|entry| entry.command);
            s.history_search = None;
            if let Some(command) = command {
                if !s.pane().session.typed_line().is_empty() {
                    write_active(s, b"\x15");
                }
                type_active(s, command.as_bytes());
            }
        }
        Key::Tab => {
            if let Some(search) = &mut s.history_search {
                search.preview = !search.preview;
            }
        }
        Key::Up => {
            if let Some(search) = &mut s.history_search {
                search.selected = search.selected.saturating_sub(1);
            }
        }
        Key::Down => {
            if let Some(search) = &mut s.history_search {
                search.selected = (search.selected + 1).min(count.saturating_sub(1));
            }
        }
        Key::Backspace => {
            if let Some(search) = &mut s.history_search {
                search.query.pop();
                search.selected = 0;
            }
        }
        Key::Text(text) if !ev.mods.cmd => {
            if let Some(search) = &mut s.history_search {
                search.query.push_str(text);
                search.selected = 0;
            }
        }
        _ => return false,
    }
    true
}

/// Keyboard routing while the Agent Center is open. Returns true when consumed.
fn agent_center_key(s: &mut State, ev: &KeyEvent, _tx: &mut Tx) -> bool {
    let entries = s.agent_entries();
    let selected = s
        .agent_center
        .as_ref()
        .map(|center| center.selected)
        .unwrap_or(0);
    match &ev.key {
        Key::Escape => s.agent_center = None,
        Key::Enter => {
            let pane = entries.get(selected).map(|entry| entry.pane);
            s.agent_center = None;
            if let Some(pane) = pane {
                s.select(pane);
            }
        }
        Key::Up => {
            if let Some(center) = &mut s.agent_center {
                center.selected = center.selected.saturating_sub(1);
            }
        }
        Key::Down => {
            if let Some(center) = &mut s.agent_center {
                center.selected = (center.selected + 1).min(entries.len().saturating_sub(1));
            }
        }
        Key::Tab => {
            s.agent_center = None;
            s.focus_next_attention();
        }
        _ => return false,
    }
    true
}

/// Handle session picker navigation and submission; the text field owns editing.
fn session_picker_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) {
    let rename = s.sessions.as_ref().is_some_and(|p| p.rename);
    let selected = s.sessions.as_ref().map(|p| p.selected).unwrap_or(0);
    match &ev.key {
        Key::Escape => s.sessions = None,
        Key::Enter => {
            if rename {
                let name = s.session_edit.text.trim().to_owned();
                let target = s
                    .sessions
                    .as_ref()
                    .and_then(|picker| picker.rename_target.clone());
                let result = match target {
                    Some(old) => s.rename_named_session(&old, &name),
                    None => s.rename_session(&name),
                };
                match result {
                    Ok(()) => {
                        s.sessions = None;
                        s.notify_action(format!("Session “{name}”"), tx);
                    }
                    // The draft, target and focus stay put so the user can fix the name.
                    Err(err) => s.notify_error(err, tx),
                }
            } else {
                let choices = s.session_choices();
                let choice = choices.get(selected).map(|choice| match choice {
                    crate::app::state::SessionChoice::Session(name) => (0, name.clone()),
                    crate::app::state::SessionChoice::New => (1, String::new()),
                    crate::app::state::SessionChoice::Create(name) => (2, name.clone()),
                });
                s.sessions = None;
                if let Some((kind, name)) = choice {
                    let result = match kind {
                        0 => s.switch_session(&name).map(|()| name.clone()),
                        1 => s.new_session_auto(),
                        _ => s.new_session(&name).map(|()| name.clone()),
                    };
                    match result {
                        Ok(name) => s.notify_action(format!("Session “{name}”"), tx),
                        Err(err) => s.notify_error(err, tx),
                    }
                }
            }
        }
        Key::Up if !rename && ev.mods == Mods::default() => {
            if let Some(picker) = &mut s.sessions {
                picker.selected = picker.selected.saturating_sub(1);
                picker.mouse_active = false;
            }
        }
        Key::Down if !rename && ev.mods == Mods::default() => {
            let choices = s.session_choices();
            if let Some(picker) = &mut s.sessions {
                picker.selected = (picker.selected + 1).min(choices.len().saturating_sub(1));
                picker.mouse_active = false;
            }
        }
        _ => {}
    }
}

/// Keyboard routing while the Command Palette is open. Returns true when consumed.
fn palette_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let count = palette_entries(s).len();
    match &ev.key {
        Key::Escape => s.palette = None,
        Key::Enter => {
            let selected = s.palette.as_ref().map(|p| p.selected).unwrap_or(0);
            run_palette_entry(s, selected, tx);
        }
        Key::Up => {
            if let Some(palette) = &mut s.palette {
                palette.selected = palette.selected.saturating_sub(1);
            }
        }
        Key::Down => {
            if let Some(palette) = &mut s.palette {
                palette.selected = (palette.selected + 1).min(count.saturating_sub(1));
            }
        }
        Key::Backspace => {
            if let Some(palette) = &mut s.palette {
                palette.query.pop();
                palette.selected = 0;
            }
        }
        Key::Text(text) if !ev.mods.cmd => {
            if let Some(palette) = &mut s.palette {
                palette.query.push_str(text);
                palette.selected = 0;
            }
        }
        _ => return false,
    }
    true
}

/// Keyboard routing while a plugin modal is open. Returns true when consumed.
fn plugin_modal_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let is_list = s
        .plugin_modal
        .as_ref()
        .is_some_and(|modal| modal.spec.kind == "list");
    match &ev.key {
        Key::Escape => {
            s.fire_modal_callback("cancel", serde_json::Value::Null, tx);
        }
        Key::Enter => {
            let (kind, value) = {
                let Some(modal) = &s.plugin_modal else {
                    return true;
                };
                if modal.spec.kind == "list" {
                    let items = modal.visible_items();
                    let picked = items
                        .get(modal.selected.min(items.len().saturating_sub(1)))
                        .map(|item| item.to_string());
                    ("select", serde_json::json!({ "item": picked }))
                } else if modal.spec.kind == "input" {
                    ("submit", serde_json::json!({ "text": modal.input }))
                } else {
                    ("submit", serde_json::Value::Null)
                }
            };
            s.fire_modal_callback(kind, value, tx);
        }
        Key::Up if is_list => {
            if let Some(modal) = &mut s.plugin_modal {
                modal.selected = modal.selected.saturating_sub(1);
            }
        }
        Key::Down if is_list => {
            if let Some(modal) = &mut s.plugin_modal {
                let count = modal.visible_items().len();
                modal.selected = (modal.selected + 1).min(count.saturating_sub(1));
            }
        }
        Key::Backspace => {
            if let Some(modal) = &mut s.plugin_modal {
                if modal.spec.kind == "input" {
                    modal.input.pop();
                } else {
                    modal.filter.pop();
                    modal.selected = 0;
                }
            }
        }
        Key::Text(text) if !ev.mods.cmd => {
            if let Some(modal) = &mut s.plugin_modal {
                if modal.spec.kind == "input" {
                    modal.input.push_str(text);
                } else if modal.spec.kind == "list" {
                    modal.filter.push_str(text);
                    modal.selected = 0;
                }
            }
        }
        _ => return false,
    }
    true
}

/// Keyboard routing for the plugin side panel: Escape closes it, and while it has
/// an input row, typing edits it and Enter submits. Everything else falls through
/// to the terminal, so a read-only panel never steals the keys.
fn plugin_panel_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(panel) = &s.plugin_panel else {
        return false;
    };
    // A passive panel never takes keys: the agent's own TUI keeps them until the
    // user clicks the input row.
    if !panel.focused {
        return false;
    }
    let has_input = panel.spec.has_input();
    match &ev.key {
        Key::Escape => {
            s.fire_panel_callback("close", serde_json::Value::Null, tx);
        }
        Key::Enter if has_input => {
            let text = s
                .plugin_panel
                .as_ref()
                .map(|panel| panel.input.clone())
                .unwrap_or_default();
            s.fire_panel_callback("submit", serde_json::json!({ "text": text }), tx);
        }
        Key::Backspace if has_input => {
            if let Some(panel) = &mut s.plugin_panel {
                panel.input.pop();
            }
        }
        Key::Text(text) if has_input && !ev.mods.cmd => {
            if let Some(panel) = &mut s.plugin_panel {
                panel.input.push_str(text);
            }
        }
        _ => return false,
    }
    true
}

/// The native agent chat owns the keyboard while it is open: plain keys edit the
/// composer, Enter sends, Escape closes. Command shortcuts stay global.
fn agent_chat_key(s: &mut State, ev: &KeyEvent) -> bool {
    if ev.mods.cmd {
        return false;
    }
    if ev.mods.ctrl && matches!(&ev.key, Key::Text(text) if text == "c") {
        let close = s.pane_mut().chat.as_mut().is_some_and(|chat| chat.ctrl_c());
        if close {
            s.pane_mut().chat = None;
        }
        return true;
    }
    // The chat's own history dropdown: ↑/↓ walk it, Return picks, Esc closes it
    // (before the second Esc closes the chat).
    if s.pane_mut()
        .chat
        .as_ref()
        .is_some_and(|chat| chat.history_menu)
    {
        let Some(chat) = s.pane_mut().chat.as_mut() else {
            return false;
        };
        match &ev.key {
            Key::Escape => chat.close_history_menu(),
            Key::Up => chat.history_menu_move(-1),
            Key::Down => chat.history_menu_move(1),
            Key::Enter if !ev.mods.shift => chat.history_menu_activate(),
            _ => {
                chat.close_history_menu();
                return false;
            }
        }
        return true;
    }
    if matches!(&ev.key, Key::Escape) {
        s.pane_mut().chat = None;
        return true;
    }
    if matches!(&ev.key, Key::Enter) && !ev.mods.shift {
        if let Some(chat) = &mut s.pane_mut().chat {
            chat.submit();
        }
        return true;
    }
    // Plain ↑/↓ walk the composer's prompt history; with history exhausted (or
    // absent) they fall through to the field for multiline caret moves.
    if matches!(&ev.key, Key::Up | Key::Down) {
        let up = matches!(&ev.key, Key::Up);
        if s.pane_mut()
            .chat
            .as_mut()
            .is_some_and(|chat| chat.history_recall(up))
        {
            return true;
        }
    }
    // Everything else belongs to the focused composer field (caret, selection, paste,
    // undo, Shift+Return newline).
    false
}

pub(crate) fn mouse_button(button: PointerButton) -> Option<ghostty_vt::mouse::Button> {
    match button {
        PointerButton::Primary => Some(ghostty_vt::mouse::Button::Left),
        PointerButton::Secondary => Some(ghostty_vt::mouse::Button::Right),
        PointerButton::Middle => Some(ghostty_vt::mouse::Button::Middle),
        _ => None,
    }
}

pub(crate) fn vt_mods(mods: Mods) -> ghostty_vt::key::Mods {
    let mut out = ghostty_vt::key::Mods::empty();
    out.set(ghostty_vt::key::Mods::SHIFT, mods.shift);
    out.set(ghostty_vt::key::Mods::CTRL, mods.ctrl);
    out.set(ghostty_vt::key::Mods::ALT, mods.alt);
    out.set(ghostty_vt::key::Mods::SUPER, mods.cmd);
    out
}

/// A ⇧⌘ chord: macOS sends `Key::Command(c)` for real key presses, while synthetic and
/// text-producing events arrive as `Key::Text`. Both forms are accepted.
fn command_shift(ev: &KeyEvent, c: char) -> bool {
    ev.mods.cmd
        && ev.mods.shift
        && !ev.mods.alt
        && !ev.mods.ctrl
        && (ev.is_command(c)
            || matches!(&ev.key, Key::Text(text) if text.eq_ignore_ascii_case(&c.to_string())))
}

fn command_text(ev: &KeyEvent, c: char) -> bool {
    ev.is_command(c)
        || matches!(&ev.key, Key::Text(text) if text.eq_ignore_ascii_case(&c.to_string()))
}

/// The plain ⌘N new-session chord, in either real or synthetic key form.
fn new_session_shortcut(ev: &KeyEvent) -> bool {
    ev.mods.cmd && !ev.mods.shift && !ev.mods.alt && !ev.mods.ctrl && command_text(ev, 'n')
}

fn write_active(s: &mut State, bytes: &[u8]) {
    let session = &mut s.pane_mut().session;
    session.acknowledge_program_status();
    session.write(bytes);
}

fn type_active(s: &mut State, bytes: &[u8]) {
    let session = &mut s.pane_mut().session;
    session.acknowledge_program_status();
    session.type_input(bytes);
}

fn paste_active(s: &mut State, text: &str) {
    let session = &mut s.pane_mut().session;
    session.acknowledge_program_status();
    session.paste(text);
}

pub(crate) fn on_key_capture(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if matches!(&ev.key, Key::Modifier { .. }) {
        return false;
    }
    // A pending close confirmation is keyboard-operated through its focused Rune
    // button: Enter, Space and Tab reach it instead of any shortcut here, so a
    // focused Cancel can never confirm. on_key keeps Escape, ⌘W and the Enter
    // fallback for when no button holds focus.
    if s.confirm_close.is_some() {
        if matches!(ev.key, Key::Enter | Key::Tab) || matches!(&ev.key, Key::Text(t) if t == " ") {
            return false;
        }
        return on_key(s, ev, tx);
    }
    if ev.is_command(',') {
        s.open_settings(tx);
        return true;
    }
    // While the session switcher is open its real input field edits first: only the
    // picker's own navigation, toggle and dismiss keys are settled here in capture.
    if let Some(picker) = &s.sessions {
        let list_navigation =
            !picker.rename && matches!(ev.key, Key::Up | Key::Down) && ev.mods == Mods::default();
        if !matches!(ev.key, Key::Enter | Key::Escape | Key::Tab)
            && !list_navigation
            && !command_shift(ev, 's')
            && (picker.rename || !new_session_shortcut(ev))
        {
            return false;
        }
    }
    if model_picker::field_owns(s, ev) {
        return false;
    }
    on_key(s, ev, tx)
}

pub(crate) fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if matches!(&ev.key, Key::Modifier { .. }) {
        return false;
    }
    // A pending close confirmation settles before any competing overlay shortcut.
    // Tab falls through to Rune so keyboard navigation inside the dialog works.
    if s.confirm_close.is_some() {
        match &ev.key {
            Key::Escape => s.confirm_close = None,
            Key::Enter => s.confirm_close_target(tx),
            Key::Tab => return false,
            _ if ev.is_command('w') => s.confirm_close_target(tx),
            _ => {}
        }
        return true;
    }
    if ev.is_command(',') {
        s.open_settings(tx);
        return true;
    }
    // A tab rename in progress owns the keyboard: confirm and cancel settle here,
    // every other key falls through to the focused input instead of the shell or
    // a competing overlay.
    if s.renaming_group.is_some() {
        match ev.key {
            Key::Enter => {
                s.commit_rename();
                return true;
            }
            Key::Escape => {
                s.cancel_rename();
                return true;
            }
            _ => return false,
        }
    }
    if s.model_picker.is_some() && model_picker::on_key(s, ev, tx) {
        return true;
    }
    if command_shift(ev, 's') {
        if s.sessions.is_some() {
            s.sessions = None;
        } else {
            s.open_sessions();
        }
        return true;
    }
    if new_session_shortcut(ev) && !s.sessions.as_ref().is_some_and(|p| p.rename) {
        match s.new_session_auto() {
            Ok(name) => s.notify_action(format!("Session “{name}”"), tx),
            Err(err) => s.notify_error(err, tx),
        }
        return true;
    }
    // Keep unhandled keys inside the picker instead of sending them to the terminal.
    if s.sessions.is_some() {
        session_picker_key(s, ev, tx);
        return true;
    }
    // ⌘⇧P toggles the Command Palette.
    if command_shift(ev, 'p') {
        s.palette = if s.palette.is_some() {
            None
        } else {
            s.history_search = None;
            Some(CommandPaletteState::default())
        };
        return true;
    }
    if command_shift(ev, 'h') {
        s.history_search = if s.history_search.is_some() {
            None
        } else {
            s.palette = None;
            Some(HistorySearch::default())
        };
        return true;
    }
    if command_shift(ev, 'a') {
        s.agent_center = if s.agent_center.is_some() {
            None
        } else {
            s.palette = None;
            s.history_search = None;
            Some(crate::app::state::AgentCenter::default())
        };
        return true;
    }
    if command_shift(ev, 'j') {
        s.focus_next_attention();
        return true;
    }
    if s.palette.is_some() {
        palette_key(s, ev, tx);
        return true;
    }
    if s.agent_center.is_some() {
        agent_center_key(s, ev, tx);
        return true;
    }
    if s.history_search.is_some() {
        history_search_key(s, ev, tx);
        return true;
    }
    if s.plugin_modal.is_some() {
        plugin_modal_key(s, ev, tx);
        return true;
    }
    if s.plugin_panel.is_some() && plugin_panel_key(s, ev, tx) {
        return true;
    }
    if s.chat_for_pane(s.active).is_some() {
        if agent_chat_key(s, ev) {
            return true;
        }
        // Keys the chat doesn't settle belong to the focused composer field, not the shell.
        return false;
    }
    if s.search.is_some() && !ev.mods.cmd {
        match &ev.key {
            Key::Escape => {
                s.search = None;
                s.matches.clear();
            }
            Key::Enter => s.next_match(!ev.mods.shift),
            Key::Backspace => {
                if let Some(search) = &mut s.search {
                    search.query.pop();
                    search.current = 0;
                }
                s.find_matches();
            }
            Key::Text(t) => {
                if let Some(search) = &mut s.search {
                    search.query.push_str(t);
                    search.current = 0;
                }
                s.find_matches();
            }
            _ => {}
        }
        if matches!(
            &ev.key,
            Key::Text(_) | Key::Backspace | Key::Enter | Key::Escape
        ) {
            return true;
        }
    }
    // Sequences and modes own their keys before native shortcuts. Single-chord plugin
    // bindings keep the old precedence: native shortcuts first, plugins after.
    let mut keymap_checked = false;
    if s.config.plugins_enabled && s.plugins.keymap_wants_first(ev) {
        s.refresh_plugin_snapshot();
        keymap_checked = true;
        if s.plugins.handle_keymap(ev) {
            let effects = s.plugins.take_effects();
            s.apply_plugin_effects(effects, tx);
            return true;
        }
    }
    if ev.mods.cmd {
        if !ev.mods.shift && !ev.mods.alt && !ev.mods.ctrl && command_text(ev, 'd') {
            s.split();
            return true;
        }
        if ev.mods.shift && !ev.mods.alt && !ev.mods.ctrl && command_text(ev, 'd') {
            s.split_below();
            return true;
        }
        if !ev.mods.shift
            && ev.mods.alt
            && !ev.mods.ctrl
            && matches!(ev.key, Key::Left | Key::Right | Key::Up | Key::Down)
        {
            let direction = match ev.key {
                Key::Left => Direction::Left,
                Key::Right => Direction::Right,
                Key::Up => Direction::Up,
                Key::Down => Direction::Down,
                _ => unreachable!(),
            };
            s.focus_direction(direction);
            return true;
        }
        if !ev.mods.shift
            && !ev.mods.alt
            && ev.mods.ctrl
            && matches!(ev.key, Key::Left | Key::Right | Key::Up | Key::Down)
        {
            let direction = match ev.key {
                Key::Left => Direction::Left,
                Key::Right => Direction::Right,
                Key::Up => Direction::Up,
                Key::Down => Direction::Down,
                _ => unreachable!(),
            };
            s.resize_direction(direction);
            return true;
        }
        if ev.mods.shift && !ev.mods.alt && !ev.mods.ctrl && ev.key == Key::Enter {
            s.toggle_zoom();
            return true;
        }
        if !ev.mods.shift && ev.mods.alt && !ev.mods.ctrl && command_text(ev, '=') {
            s.balance_panes();
            return true;
        }
        if ev.mods.shift
            && !ev.mods.alt
            && !ev.mods.ctrl
            && let Key::Text(text) = &ev.key
        {
            match text.as_str() {
                "[" | "{" => {
                    s.select_relative_group(-1);
                    return true;
                }
                "]" | "}" => {
                    s.select_relative_group(1);
                    return true;
                }
                _ => {}
            }
        }
        if !ev.mods.shift && !ev.mods.alt && !ev.mods.ctrl {
            match ev.key {
                Key::Left => {
                    write_active(s, b"\x01");
                    return true;
                }
                Key::Right => {
                    write_active(s, b"\x05");
                    return true;
                }
                Key::Backspace => {
                    write_active(s, b"\x15");
                    return true;
                }
                Key::Up => {
                    if !s.jump_prompt(-1) {
                        s.pane_mut().session.scroll_to(0);
                        s.refresh();
                    }
                    return true;
                }
                Key::Home => {
                    s.pane_mut().session.scroll_to(0);
                    s.refresh();
                    return true;
                }
                Key::Down => {
                    if !s.jump_prompt(1) {
                        s.pane_mut().session.scroll_to(usize::MAX);
                        s.refresh();
                    }
                    return true;
                }
                Key::End => {
                    s.pane_mut().session.scroll_to(usize::MAX);
                    s.refresh();
                    return true;
                }
                _ => {}
            }
        }
        if ev.mods.shift
            && !ev.mods.alt
            && !ev.mods.ctrl
            && (matches!(&ev.key, Key::Text(text) if text.eq_ignore_ascii_case("b"))
                || matches!(&ev.key, Key::Command('b')))
        {
            s.toggle_tab_layout(tx);
            return true;
        }
        if ev.is_command('b') {
            s.toggle_sidebar(tx);
            return true;
        }
        if ev.is_command('r') && s.config.tab_layout == TabLayout::Sidebar && s.config.sidebar {
            s.begin_rename_group(s.active_group());
            return true;
        }
        if ev.is_command('f') {
            s.search = if s.search.is_some() {
                None
            } else {
                Some(Search::default())
            };
            s.matches.clear();
            return true;
        }
        if ev.is_command('c') {
            let text = s.selected_text();
            if !text.is_empty() {
                tx.copy(text);
                s.pane_mut().selection = None;
                s.pane_mut().block_selection = None;
                s.sel_anchor = None;
            } else {
                write_active(s, &[0x03]);
            }
            return true;
        }
        if ev.is_command('v') {
            tx.read_clipboard(|s: &mut State, content, _tx| {
                let text = content.text();
                if !text.is_empty() {
                    paste_active(s, text);
                }
            });
            return true;
        }
        if ev.is_command('k') {
            write_active(s, b"\x0c");
            return true;
        }
        if ev.is_command('a') {
            s.select_all();
            return true;
        }
        if ev.is_command('t') {
            s.new_tab();
            return true;
        }
        if ev.is_command('w') {
            s.close_pane_or_confirm(tx);
            return true;
        }
        if ev.mods.cmd
            && ev.mods.shift
            && !ev.mods.alt
            && !ev.mods.ctrl
            && (matches!(&ev.key, Key::Text(text) if text.eq_ignore_ascii_case("m"))
                || matches!(&ev.key, Key::Command('m')))
        {
            s.toggle_zoom();
            return true;
        }
        if ev.is_command('0') && ev.mods.alt && !ev.mods.shift && !ev.mods.ctrl {
            s.balance_panes();
            return true;
        }
        if ev.is_command('=') || ev.is_command('+') {
            s.set_zoom(s.zoom + 0.1);
            return true;
        }
        if ev.is_command('-') {
            s.set_zoom(s.zoom - 0.1);
            return true;
        }
        if ev.is_command('0') && !ev.mods.alt {
            s.set_zoom(1.0);
            return true;
        }
        if ev.mods.alt && !ev.mods.shift && !ev.mods.ctrl {
            for (i, digit) in ('1'..='9').enumerate() {
                if command_text(ev, digit) {
                    let names = s.session_names();
                    if let Some(name) = names.get(i).cloned() {
                        match s.switch_session(&name) {
                            Ok(()) => s.notify_action(format!("Session “{name}”"), tx),
                            Err(err) => s.notify_error(err, tx),
                        }
                    }
                    return true;
                }
            }
        }
        if let Key::Text(digits) = &ev.key
            && let Some(digit) = digits.chars().next().and_then(|c| c.to_digit(10))
        {
            let group = s.groups().get(digit.saturating_sub(1) as usize).copied();
            if let Some(group) = group {
                s.select_group(group);
            }
            return true;
        }
    }
    if ev.mods.shift && !ev.mods.cmd && !ev.mods.ctrl && !ev.mods.alt {
        match ev.key {
            Key::PageUp => {
                s.scroll(-(s.rows() as isize));
                return true;
            }
            Key::PageDown => {
                s.scroll(s.rows() as isize);
                return true;
            }
            Key::Home => {
                s.pane_mut().session.scroll_to(0);
                s.refresh();
                return true;
            }
            Key::End => {
                s.pane_mut().session.scroll_to(usize::MAX);
                s.refresh();
                return true;
            }
            _ => {}
        }
    }
    if s.config.plugins_enabled && !keymap_checked {
        s.refresh_plugin_snapshot();
        if s.plugins.handle_keymap(ev) {
            let effects = s.plugins.take_effects();
            s.apply_plugin_effects(effects, tx);
            return true;
        }
    }
    if !ev.mods.cmd
        && !ev.mods.alt
        && !ev.mods.ctrl
        && !ev.mods.shift
        && matches!(ev.key, Key::Tab | Key::Right)
        && let Some(suffix) = s.active_suggestion()
    {
        type_active(s, suffix.as_bytes());
        return true;
    }
    let mut bytes = Vec::new();
    let State {
        keys,
        panes,
        active,
        ..
    } = s;
    keys.encode(ev, panes[*active].session.terminal(), &mut bytes);
    if bytes.is_empty() {
        return false;
    }
    type_active(s, &bytes);
    true
}

/// Input-method events for text the terminal draws itself: dead keys and IME composition are
/// marked while open, then committed either to search or to the shell.
pub(crate) fn on_ime(s: &mut State, ime: &rune::Ime, _tx: &mut Tx) -> bool {
    match ime {
        rune::Ime::Preedit(text, _, _) => {
            s.ime_preedit = (!text.is_empty()).then(|| text.clone());
            true
        }
        rune::Ime::Commit(text) => {
            s.ime_preedit = None;
            if !text.is_empty() {
                if let Some(search) = &mut s.search {
                    search.query.push_str(text);
                    s.refresh();
                } else {
                    write_active(s, text.as_bytes());
                }
            }
            true
        }
        rune::Ime::Disabled => {
            s.ime_preedit = None;
            true
        }
        rune::Ime::Enabled => true,
        _ => false,
    }
}
