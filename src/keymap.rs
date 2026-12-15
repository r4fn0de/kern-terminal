//! Keyboard to pty bytes.
//!
//! Plain text goes out as UTF-8 (what the shell expects for typing), Ctrl folds to the control
//! byte, Option prefixes ESC, and everything else goes through ghostty's key encoder so arrows,
//! function keys, and application-cursor modes match what the running program asked for.

use ghostty_vt::Terminal;
use ghostty_vt::key::{Action, Encoder, Event, Key as VtKey, Mods as VtMods, OptionAsAlt};
use rune::{Key, KeyEvent};

pub struct Keys {
    encoder: Encoder,
}

impl Keys {
    pub fn new() -> Result<Self, ghostty_vt::Error> {
        Ok(Keys {
            encoder: Encoder::new()?,
        })
    }

    /// The bytes to send for `ev`, or `None` when the app (not the shell) owns the chord.
    pub fn encode(&mut self, ev: &KeyEvent, term: &Terminal, out: &mut Vec<u8>) {
        // ⌘ chords are the app's: copy, paste, scroll, clear.
        if ev.mods.cmd || ev.mods.logo {
            return;
        }
        if let Key::Text(text) = &ev.key {
            if ev.mods.ctrl
                && let Some(byte) = control_byte(text)
            {
                out.push(byte);
                return;
            }
            if ev.mods.alt {
                out.push(0x1b);
            }
            if !ev.mods.ctrl {
                out.extend_from_slice(text.as_bytes());
                return;
            }
        }
        let Some((key, text)) = vt_key(&ev.key) else {
            return;
        };
        let mut event = match Event::new() {
            Ok(event) => event,
            Err(_) => return,
        };
        event.set_action(Action::Press);
        event.set_key(key);
        event.set_mods(vt_mods(ev));
        if let Some(text) = text {
            event.set_utf8(Some(text));
        }
        self.encoder
            .set_options_from_terminal(term)
            .set_macos_option_as_alt(OptionAsAlt::True);
        let _ = self.encoder.encode_to_vec(&event, out);
    }
}

/// Ctrl + a printable ASCII character, the classic `^@`..`^_` range.
fn control_byte(text: &str) -> Option<u8> {
    let mut chars = text.chars();
    let c = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    match c {
        ' ' | '@' => Some(0x00),
        'a'..='z' => Some(c as u8 & 0x1f),
        'A'..='Z' => Some(c as u8 & 0x1f),
        '[' | '\\' | ']' | '^' | '_' | '?' => Some(c as u8 & 0x1f),
        _ => None,
    }
}

fn vt_mods(ev: &KeyEvent) -> VtMods {
    let mut mods = VtMods::empty();
    mods.set(VtMods::SHIFT, ev.mods.shift);
    mods.set(VtMods::CTRL, ev.mods.ctrl);
    mods.set(VtMods::ALT, ev.mods.alt);
    mods.set(VtMods::SUPER, ev.mods.cmd);
    mods
}

/// The encoder's key for a rune key, plus the text to report with it.
fn vt_key(key: &Key) -> Option<(VtKey, Option<String>)> {
    let pair = match key {
        Key::Text(text) => (VtKey::Unidentified, Some(text.clone())),
        Key::Enter => (VtKey::Enter, None),
        Key::Backspace => (VtKey::Backspace, None),
        Key::Delete => (VtKey::Delete, None),
        Key::Insert => (VtKey::Insert, None),
        Key::Left => (VtKey::ArrowLeft, None),
        Key::Right => (VtKey::ArrowRight, None),
        Key::Up => (VtKey::ArrowUp, None),
        Key::Down => (VtKey::ArrowDown, None),
        Key::Home => (VtKey::Home, None),
        Key::End => (VtKey::End, None),
        Key::PageUp => (VtKey::PageUp, None),
        Key::PageDown => (VtKey::PageDown, None),
        Key::Tab => (VtKey::Tab, None),
        Key::Escape => (VtKey::Escape, None),
        Key::Function(n) => match n {
            1 => (VtKey::F1, None),
            2 => (VtKey::F2, None),
            3 => (VtKey::F3, None),
            4 => (VtKey::F4, None),
            5 => (VtKey::F5, None),
            6 => (VtKey::F6, None),
            7 => (VtKey::F7, None),
            8 => (VtKey::F8, None),
            9 => (VtKey::F9, None),
            10 => (VtKey::F10, None),
            11 => (VtKey::F11, None),
            12 => (VtKey::F12, None),
            _ => (VtKey::Unidentified, None),
        },
        _ => return None,
    };
    Some(pair)
}
