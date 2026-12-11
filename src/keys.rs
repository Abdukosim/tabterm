//! Keyboard to xterm byte sequences.

use alacritty_terminal::term::TermMode;
use eframe::egui::{Key, Modifiers};

/// Returns the bytes for a key press, or `None` if the key is handled
/// as ordinary text input.
pub fn encode(key: Key, mods: Modifiers, mode: TermMode) -> Option<Vec<u8>> {
    let modifier = 1 + u8::from(mods.shift) + 2 * u8::from(mods.alt) + 4 * u8::from(mods.ctrl);

    // Arrows, Home, End: `ESC [ A`, `ESC O A` or `ESC [ 1 ; m A`.
    let cursor = |letter: char| {
        if modifier > 1 {
            format!("\x1b[1;{modifier}{letter}")
        } else if mode.contains(TermMode::APP_CURSOR) {
            format!("\x1bO{letter}")
        } else {
            format!("\x1b[{letter}")
        }
    };
    let tilde = |number: u8| {
        if modifier > 1 {
            format!("\x1b[{number};{modifier}~")
        } else {
            format!("\x1b[{number}~")
        }
    };
    let function = |letter: char| {
        if modifier > 1 {
            format!("\x1b[1;{modifier}{letter}")
        } else {
            format!("\x1bO{letter}")
        }
    };
    let meta = |bytes: &[u8]| {
        let mut out = if mods.alt { vec![0x1b] } else { Vec::new() };
        out.extend_from_slice(bytes);
        out
    };

    let sequence = match key {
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
        Key::F1 => function('P'),
        Key::F2 => function('Q'),
        Key::F3 => function('R'),
        Key::F4 => function('S'),
        Key::F5 => tilde(15),
        Key::F6 => tilde(17),
        Key::F7 => tilde(18),
        Key::F8 => tilde(19),
        Key::F9 => tilde(20),
        Key::F10 => tilde(21),
        Key::F11 => tilde(23),
        Key::F12 => tilde(24),
        Key::Enter => return Some(meta(b"\r")),
        Key::Backspace => return Some(meta(if mods.ctrl { b"\x08" } else { b"\x7f" })),
        Key::Escape => return Some(meta(b"\x1b")),
        Key::Tab if mods.shift => "\x1b[Z".into(),
        Key::Tab => return Some(meta(b"\t")),
        _ => {
            // AltGr arrives as Ctrl+Alt and must stay ordinary text.
            if mods.ctrl && !mods.alt {
                return control(key).map(|b| vec![b]);
            }
            if mods.alt && !mods.ctrl {
                let c = printable(key)?;
                let c = if mods.shift {
                    c.to_ascii_uppercase()
                } else {
                    c
                };
                return Some(vec![0x1b, c as u8]);
            }
            return None;
        }
    };
    Some(sequence.into_bytes())
}

fn printable(key: Key) -> Option<char> {
    let name = key.name();
    match name.as_bytes() {
        [c] if c.is_ascii_alphanumeric() => Some(c.to_ascii_lowercase() as char),
        _ => match key {
            Key::Period => Some('.'),
            Key::Comma => Some(','),
            Key::Minus => Some('-'),
            _ => None,
        },
    }
}

fn control(key: Key) -> Option<u8> {
    match key {
        Key::Space => Some(0),
        Key::OpenBracket => Some(0x1b),
        Key::Backslash => Some(0x1c),
        Key::CloseBracket => Some(0x1d),
        Key::Slash | Key::Minus => Some(0x1f),
        _ => match key.name().as_bytes() {
            [c] if c.is_ascii_alphabetic() => Some(c.to_ascii_uppercase() - b'@'),
            _ => None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequences() {
        let none = Modifiers::NONE;
        let ctrl = Modifiers::CTRL;
        assert_eq!(encode(Key::D, ctrl, TermMode::NONE), Some(vec![4]));
        assert_eq!(
            encode(Key::ArrowUp, none, TermMode::NONE),
            Some(b"\x1b[A".to_vec())
        );
        assert_eq!(
            encode(Key::ArrowUp, none, TermMode::APP_CURSOR),
            Some(b"\x1bOA".to_vec())
        );
        assert_eq!(
            encode(Key::ArrowLeft, ctrl, TermMode::NONE),
            Some(b"\x1b[1;5D".to_vec())
        );
        assert_eq!(
            encode(Key::B, Modifiers::ALT, TermMode::NONE),
            Some(b"\x1bb".to_vec())
        );
        assert_eq!(encode(Key::A, none, TermMode::NONE), None);
        assert_eq!(
            encode(Key::Q, Modifiers::CTRL | Modifiers::ALT, TermMode::NONE),
            None
        );
    }
}
