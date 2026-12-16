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
        let kitty = term
            .kitty_keyboard_flags()
            .ok()
            .is_some_and(|flags| !flags.is_empty());
        if !kitty && ev.mods.alt && !ev.mods.ctrl && !ev.mods.shift && !ev.mods.cmd {
            match ev.key {
                Key::Left => {
                    out.extend_from_slice(b"\x1bb");
                    return;
                }
                Key::Right => {
                    out.extend_from_slice(b"\x1bf");
                    return;
                }
                Key::Backspace => {
                    out.extend_from_slice(b"\x1b\x7f");
                    return;
                }
                Key::Delete => {
                    out.extend_from_slice(b"\x1bd");
                    return;
                }
                _ => {}
            }
        }
        if let Key::Text(text) = &ev.key {
            if kitty
                && (ev.mods.ctrl || ev.mods.alt)
                && let Some((key, unshifted)) = printable_ascii_key(text)
            {
                let mut event = match Event::new() {
                    Ok(event) => event,
                    Err(_) => return,
                };
                event.set_action(Action::Press);
                event.set_key(key);
                event.set_mods(vt_mods(ev));
                event.set_unshifted_codepoint(unshifted);
                event.set_utf8(Some(text));
                self.encoder
                    .set_options_from_terminal(term)
                    .set_macos_option_as_alt(OptionAsAlt::True);
                let _ = self.encoder.encode_to_vec(&event, out);
                return;
            }
            if ev.mods.ctrl
                && let Some(byte) = control_byte(text)
            {
                out.push(byte);
                return;
            }
            if ev.mods.alt && text.is_ascii() {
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

/// A printable ASCII character as a physical key and its unshifted keycap, as closely as
/// text-only input can approximate the standard US layout.
fn printable_ascii_key(text: &str) -> Option<(VtKey, char)> {
    let mut chars = text.chars();
    let c = chars.next()?;
    if chars.next().is_some() || !c.is_ascii() {
        return None;
    }
    let (key, unshifted) = match c {
        'a'..='z' => (letter_key(c)?, c),
        'A'..='Z' => (letter_key(c.to_ascii_lowercase())?, c.to_ascii_lowercase()),
        '0'..='9' => (digit_key(c)?, c),
        ')' => (VtKey::Digit0, '0'),
        '!' => (VtKey::Digit1, '1'),
        '@' => (VtKey::Digit2, '2'),
        '#' => (VtKey::Digit3, '3'),
        '$' => (VtKey::Digit4, '4'),
        '%' => (VtKey::Digit5, '5'),
        '^' => (VtKey::Digit6, '6'),
        '&' => (VtKey::Digit7, '7'),
        '*' => (VtKey::Digit8, '8'),
        '(' => (VtKey::Digit9, '9'),
        ' ' => (VtKey::Space, ' '),
        '`' => (VtKey::Backquote, '`'),
        '~' => (VtKey::Backquote, '`'),
        '\\' => (VtKey::Backslash, '\\'),
        '|' => (VtKey::Backslash, '\\'),
        '[' => (VtKey::BracketLeft, '['),
        '{' => (VtKey::BracketLeft, '['),
        ']' => (VtKey::BracketRight, ']'),
        '}' => (VtKey::BracketRight, ']'),
        ',' => (VtKey::Comma, ','),
        '<' => (VtKey::Comma, ','),
        '=' => (VtKey::Equal, '='),
        '+' => (VtKey::Equal, '='),
        '-' => (VtKey::Minus, '-'),
        '_' => (VtKey::Minus, '-'),
        '.' => (VtKey::Period, '.'),
        '>' => (VtKey::Period, '.'),
        '\'' => (VtKey::Quote, '\''),
        '"' => (VtKey::Quote, '\''),
        ';' => (VtKey::Semicolon, ';'),
        ':' => (VtKey::Semicolon, ';'),
        '/' => (VtKey::Slash, '/'),
        '?' => (VtKey::Slash, '/'),
        _ => return None,
    };
    Some((key, unshifted))
}

fn letter_key(c: char) -> Option<VtKey> {
    Some(match c {
        'a' => VtKey::A,
        'b' => VtKey::B,
        'c' => VtKey::C,
        'd' => VtKey::D,
        'e' => VtKey::E,
        'f' => VtKey::F,
        'g' => VtKey::G,
        'h' => VtKey::H,
        'i' => VtKey::I,
        'j' => VtKey::J,
        'k' => VtKey::K,
        'l' => VtKey::L,
        'm' => VtKey::M,
        'n' => VtKey::N,
        'o' => VtKey::O,
        'p' => VtKey::P,
        'q' => VtKey::Q,
        'r' => VtKey::R,
        's' => VtKey::S,
        't' => VtKey::T,
        'u' => VtKey::U,
        'v' => VtKey::V,
        'w' => VtKey::W,
        'x' => VtKey::X,
        'y' => VtKey::Y,
        'z' => VtKey::Z,
        _ => return None,
    })
}

fn digit_key(c: char) -> Option<VtKey> {
    Some(match c {
        '0' => VtKey::Digit0,
        '1' => VtKey::Digit1,
        '2' => VtKey::Digit2,
        '3' => VtKey::Digit3,
        '4' => VtKey::Digit4,
        '5' => VtKey::Digit5,
        '6' => VtKey::Digit6,
        '7' => VtKey::Digit7,
        '8' => VtKey::Digit8,
        '9' => VtKey::Digit9,
        _ => return None,
    })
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

#[cfg(test)]
mod tests {
    use super::*;
    use ghostty_vt::terminal::Options;
    use rune::Mods;

    fn term_with(bytes: &[u8]) -> Terminal {
        let mut term = Terminal::new(Options::default()).unwrap();
        term.vt_write(bytes);
        term
    }

    fn encode(key: Key, mods: Mods, term: &Terminal) -> Vec<u8> {
        let mut keys = Keys::new().unwrap();
        let mut out = Vec::new();
        keys.encode(&KeyEvent { key, mods }, term, &mut out);
        out
    }

    #[test]
    fn legacy_text_and_ctrl_are_unchanged() {
        let term = term_with(b"");
        assert_eq!(
            encode(
                Key::Text(String::from("o")),
                Mods {
                    ctrl: true,
                    ..Mods::default()
                },
                &term,
            ),
            [0x0f]
        );
        assert_eq!(
            encode(Key::Text(String::from("a")), Mods::default(), &term),
            b"a"
        );
    }

    #[test]
    fn accented_text_is_utf8_in_legacy_and_kitty_modes() {
        for term in [term_with(b""), term_with(b"\x1b[>1u")] {
            assert_eq!(
                encode(Key::Text(String::from("á")), Mods::default(), &term),
                "á".as_bytes()
            );
            assert_eq!(
                encode(Key::Text(String::from("ç")), Mods::default(), &term),
                "ç".as_bytes()
            );
        }
    }

    #[test]
    fn alt_escapes_only_ascii_text_not_composed_unicode() {
        let term = term_with(b"");
        assert_eq!(
            encode(
                Key::Text(String::from("ç")),
                Mods {
                    alt: true,
                    ..Mods::default()
                },
                &term,
            ),
            "ç".as_bytes()
        );
        assert_eq!(
            encode(
                Key::Text(String::from("b")),
                Mods {
                    alt: true,
                    ..Mods::default()
                },
                &term,
            ),
            b"\x1bb"
        );
    }

    #[test]
    fn legacy_tab_and_shift_tab_are_shell_keys() {
        let term = term_with(b"");
        assert_eq!(encode(Key::Tab, Mods::default(), &term), b"\t");
        assert_eq!(
            encode(
                Key::Tab,
                Mods {
                    shift: true,
                    ..Mods::default()
                },
                &term,
            ),
            b"\x1b[Z"
        );
    }

    #[test]
    fn legacy_alt_word_editing_uses_emacs_bindings() {
        let term = term_with(b"");
        let alt = Mods {
            alt: true,
            ..Mods::default()
        };
        assert_eq!(encode(Key::Left, alt, &term), b"\x1bb");
        assert_eq!(encode(Key::Right, alt, &term), b"\x1bf");
        assert_eq!(encode(Key::Backspace, alt, &term), b"\x1b\x7f");
        assert_eq!(encode(Key::Delete, alt, &term), b"\x1bd");
    }

    #[test]
    fn legacy_ctrl_arrows_use_csi_modifier_encoding() {
        let term = term_with(b"");
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        assert_eq!(encode(Key::Left, ctrl, &term), b"\x1b[1;5D");
        assert_eq!(encode(Key::Right, ctrl, &term), b"\x1b[1;5C");
    }

    #[test]
    fn kitty_alt_arrows_stay_on_the_kitty_encoder() {
        let term = term_with(b"\x1b[>1u");
        let alt = Mods {
            alt: true,
            ..Mods::default()
        };
        let left = encode(Key::Left, alt, &term);
        let right = encode(Key::Right, alt, &term);
        assert_ne!(left, b"\x1bb");
        assert_ne!(right, b"\x1bf");
        assert_eq!(left, b"\x1b[1;3D");
        assert_eq!(right, b"\x1b[1;3C");
    }

    #[test]
    fn kitty_keyboard_encodes_special_and_ctrl_text_as_csi_u() {
        let term = term_with(b"\x1b[>1u");
        assert_eq!(
            encode(
                Key::Enter,
                Mods {
                    shift: true,
                    ..Mods::default()
                },
                &term,
            ),
            b"\x1b[13;2u"
        );
        assert_eq!(
            encode(
                Key::Text(String::from("o")),
                Mods {
                    ctrl: true,
                    ..Mods::default()
                },
                &term,
            ),
            b"\x1b[111;5u"
        );
    }
}
