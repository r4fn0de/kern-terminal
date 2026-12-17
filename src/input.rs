use rune::{Key, KeyEvent, Mods, PointerButton, Tx};

use crate::state::{Search, State};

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

fn write_active(s: &mut State, bytes: &[u8]) {
    let session = &mut s.pane_mut().session;
    session.acknowledge_program_status();
    session.write(bytes);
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
    if ev.is_command(',') {
        s.open_settings(tx);
        return true;
    }
    on_key(s, ev, tx)
}

pub(crate) fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if matches!(&ev.key, Key::Modifier { .. }) {
        return false;
    }
    if ev.is_command(',') {
        s.open_settings(tx);
        return true;
    }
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
    if s.confirm_close.is_some() {
        match &ev.key {
            Key::Escape => s.confirm_close = None,
            Key::Enter => s.confirm_close_pane(),
            _ if ev.is_command('w') => s.confirm_close_pane(),
            _ => {}
        }
        return true;
    }
    if s.search.is_some() && !ev.mods.cmd {
        match &ev.key {
            Key::Escape => s.search = None,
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
    if ev.mods.cmd {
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
                Key::Up | Key::Home => {
                    s.pane_mut().session.scroll_to(0);
                    s.refresh();
                    return true;
                }
                Key::Down | Key::End => {
                    s.pane_mut().session.scroll_to(usize::MAX);
                    s.refresh();
                    return true;
                }
                _ => {}
            }
        }
        if ev.is_command('b') {
            s.toggle_sidebar(tx);
            return true;
        }
        if ev.is_command('r') && s.config.sidebar {
            s.begin_rename_group(s.active_group());
            tx.focus_when_shown("sidebar-rename-input", false);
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
                s.sel_anchor = None;
                s.notify_action("Copied", tx);
            } else {
                write_active(s, &[0x03]);
            }
            return true;
        }
        if ev.is_command('v') {
            tx.read_clipboard(|s: &mut State, content, tx| {
                let text = content.text();
                if !text.is_empty() {
                    paste_active(s, text);
                    s.notify_action("Pasted", tx);
                }
            });
            return true;
        }
        if ev.is_command('k') {
            write_active(s, b"\x0c");
            s.notify_action("Terminal cleared", tx);
            return true;
        }
        if ev.is_command('a') {
            s.select_all();
            s.notify_action("Selected all", tx);
            return true;
        }
        if ev.is_command('t') {
            s.new_tab();
            s.notify_action("New tab", tx);
            return true;
        }
        if ev.is_command('d') {
            s.split();
            s.notify_action("Pane split", tx);
            return true;
        }
        if ev.is_command('w') {
            s.close_pane_or_confirm();
            return true;
        }
        if ev.is_command('=') || ev.is_command('+') {
            s.set_zoom(s.zoom + 0.1);
            s.notify_action(format!("Zoom {}%", (s.zoom * 100.0).round() as u32), tx);
            return true;
        }
        if ev.is_command('-') {
            s.set_zoom(s.zoom - 0.1);
            s.notify_action(format!("Zoom {}%", (s.zoom * 100.0).round() as u32), tx);
            return true;
        }
        if ev.is_command('0') {
            s.set_zoom(1.0);
            s.notify_action(format!("Zoom {}%", (s.zoom * 100.0).round() as u32), tx);
            return true;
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
    write_active(s, &bytes);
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
