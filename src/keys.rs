//! What a key press sends to the shell, the way xterm does it.
//!
//! Printable text arrives from egui as `Event::Text` and is sent as is; this module handles the
//! keys that don't produce text (Enter, arrows, function keys) and Ctrl combinations.

use egui::{Key, Modifiers};

/// The bytes for `key`, or `None` if the key isn't for the shell (⌘ shortcuts, plain letters
/// that come as text anyway).
pub fn bytes(key: Key, modifiers: Modifiers, app_cursor: bool) -> Option<Vec<u8>> {
    if modifiers.mac_cmd {
        return None; // ⌘ shortcuts belong to the app
    }
    if modifiers.ctrl
        && let Some(byte) = ctrl_byte(key)
    {
        return Some(if modifiers.alt { vec![0x1b, byte] } else { vec![byte] });
    }

    // xterm's modifier parameter: 1 + Shift + 2×Alt + 4×Ctrl, sent only when not 1.
    let modifier = 1 + u8::from(modifiers.shift) + 2 * u8::from(modifiers.alt) + 4 * u8::from(modifiers.ctrl);
    let cursor = |letter: char| {
        Some(if modifier > 1 {
            format!("\x1b[1;{modifier}{letter}")
        } else if app_cursor {
            format!("\x1bO{letter}")
        } else {
            format!("\x1b[{letter}")
        })
    };
    let tilde = |code: u8| Some(if modifier > 1 { format!("\x1b[{code};{modifier}~") } else { format!("\x1b[{code}~") });
    let ss3 = |letter: char| Some(if modifier > 1 { format!("\x1b[1;{modifier}{letter}") } else { format!("\x1bO{letter}") });
    let plain = |s: &str| Some(s.to_owned());
    let alt_prefixed = |s: &str| Some(if modifiers.alt { format!("\x1b{s}") } else { s.to_owned() });

    let text = match key {
        Key::Enter => alt_prefixed("\r"),
        Key::Backspace if modifiers.ctrl => plain("\x08"),
        Key::Backspace => alt_prefixed("\x7f"),
        Key::Tab if modifiers.shift => plain("\x1b[Z"),
        Key::Tab => plain("\t"),
        Key::Escape => plain("\x1b"),
        Key::ArrowUp => cursor('A'),
        Key::ArrowDown => cursor('B'),
        Key::ArrowRight => cursor('C'),
        Key::ArrowLeft => cursor('D'),
        Key::Home => cursor('H'),
        Key::End => cursor('F'),
        Key::Insert => tilde(2),
        Key::Delete => tilde(3),
        Key::PageUp => tilde(5),
        Key::PageDown => tilde(6),
        Key::F1 => ss3('P'),
        Key::F2 => ss3('Q'),
        Key::F3 => ss3('R'),
        Key::F4 => ss3('S'),
        Key::F5 => tilde(15),
        Key::F6 => tilde(17),
        Key::F7 => tilde(18),
        Key::F8 => tilde(19),
        Key::F9 => tilde(20),
        Key::F10 => tilde(21),
        Key::F11 => tilde(23),
        Key::F12 => tilde(24),
        _ => None,
    };
    text.map(String::into_bytes)
}

/// Ctrl+key as a control byte: Ctrl+A … Ctrl+Z are 1 … 26, Ctrl+[ is Escape, and so on.
fn ctrl_byte(key: Key) -> Option<u8> {
    let name = key.name();
    if name.len() == 1 {
        let c = name.as_bytes()[0].to_ascii_uppercase();
        if c.is_ascii_uppercase() {
            return Some(c - b'A' + 1);
        }
    }
    Some(match key {
        Key::Space | Key::Num2 => 0x00,
        Key::OpenBracket | Key::Num3 => 0x1b,
        Key::Backslash | Key::Num4 => 0x1c,
        Key::CloseBracket | Key::Num5 => 0x1d,
        Key::Num6 => 0x1e,
        Key::Minus | Key::Slash | Key::Num7 => 0x1f,
        Key::Num8 => 0x7f,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send(key: Key, modifiers: Modifiers) -> Option<String> {
        bytes(key, modifiers, false).map(|b| String::from_utf8(b).unwrap())
    }

    #[test]
    fn maps_keys_like_xterm() {
        assert_eq!(send(Key::Enter, Modifiers::NONE).as_deref(), Some("\r"));
        assert_eq!(send(Key::C, Modifiers::CTRL).as_deref(), Some("\x03"));
        assert_eq!(send(Key::ArrowUp, Modifiers::NONE).as_deref(), Some("\x1b[A"));
        assert_eq!(send(Key::ArrowUp, Modifiers::SHIFT).as_deref(), Some("\x1b[1;2A"));
        assert_eq!(send(Key::ArrowLeft, Modifiers::ALT).as_deref(), Some("\x1b[1;3D"));
        assert_eq!(send(Key::F5, Modifiers::NONE).as_deref(), Some("\x1b[15~"));
        assert_eq!(bytes(Key::ArrowUp, Modifiers::NONE, true), Some(b"\x1bOA".to_vec()));
        assert_eq!(send(Key::A, Modifiers::NONE), None);
        assert_eq!(send(Key::T, Modifiers::MAC_CMD), None);
    }
}
