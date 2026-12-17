//! Keyboard to xterm byte sequences.

use alacritty_terminal::term::TermMode;
use eframe::egui::{Key, Modifiers};
use serde::{Deserialize, Serialize};
use std::sync::Mutex;

/// How the function keys are sent (the choices of PuTTY).
#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FunctionKeys {
    /// xterm R6: F1-F4 as `ESC O P`..`S`, F5 and up as `ESC [ n ~`.
    #[default]
    Xterm,
    /// `ESC [ n ~` for all (F1 = `ESC [ 11 ~`).
    Vt400,
    /// Linux console: F1-F5 as `ESC [ [ A`..`E`.
    Linux,
    /// VT100+: F1-F4 as `ESC O P`..`S`, F5-F12 as `ESC O t`...
    Vt100Plus,
    /// SCO: `ESC [ M`..`X`.
    Sco,
}

impl FunctionKeys {
    pub fn key(self) -> &'static str {
        match self {
            Self::Xterm => "xterm",
            Self::Vt400 => "vt400",
            Self::Linux => "linux",
            Self::Vt100Plus => "vt100plus",
            Self::Sco => "sco",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.iter().map(|(f, _)| *f).find(|f| f.key() == key)
    }

    pub const ALL: [(Self, &'static str); 5] = [
        (Self::Xterm, "Xterm R6"),
        (Self::Vt400, "VT400 (ESC [ n ~)"),
        (Self::Linux, "Linux"),
        (Self::Vt100Plus, "VT100+"),
        (Self::Sco, "SCO"),
    ];
}

/// The choices of the Keyboard page. The default is what tabterm always sent.
#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    /// Backspace sends Ctrl-H (8) instead of 127.
    pub backspace_ctrl_h: bool,
    /// Home and End send `ESC [ 1 ~` and `ESC [ 4 ~` (rxvt) instead of `ESC [ H` and `ESC [ F`.
    pub rxvt_home_end: bool,
    pub function: FunctionKeys,
}

impl Layout {
    /// The global layout with the choices of one session on top; an empty
    /// or unknown choice keeps the global one.
    pub fn with_session(mut self, backspace: &str, home_end: &str, function: &str) -> Self {
        match backspace {
            "del" => self.backspace_ctrl_h = false,
            "ctrl_h" => self.backspace_ctrl_h = true,
            _ => {}
        }
        match home_end {
            "std" => self.rxvt_home_end = false,
            "rxvt" => self.rxvt_home_end = true,
            _ => {}
        }
        if let Some(f) = FunctionKeys::from_key(function) {
            self.function = f;
        }
        self
    }
}

static LAYOUT: Mutex<Layout> = Mutex::new(Layout {
    backspace_ctrl_h: false,
    rxvt_home_end: false,
    function: FunctionKeys::Xterm,
});

pub fn set_layout(layout: Layout) {
    if let Ok(mut l) = LAYOUT.lock() {
        *l = layout;
    }
}

/// Returns the bytes for a key press, or `None` if the key is handled
/// as ordinary text input.
pub fn encode(key: Key, mods: Modifiers, mode: TermMode) -> Option<Vec<u8>> {
    let layout = LAYOUT.lock().map(|l| *l).unwrap_or_default();
    encode_with(key, mods, mode, &layout)
}

pub fn encode_with(key: Key, mods: Modifiers, mode: TermMode, layout: &Layout) -> Option<Vec<u8>> {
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

    // Other function key styles (without modifiers; with them xterm style is kept).
    if modifier == 1 {
        let n = match key {
            Key::F1 => Some(1),
            Key::F2 => Some(2),
            Key::F3 => Some(3),
            Key::F4 => Some(4),
            Key::F5 => Some(5),
            Key::F6 => Some(6),
            Key::F7 => Some(7),
            Key::F8 => Some(8),
            Key::F9 => Some(9),
            Key::F10 => Some(10),
            Key::F11 => Some(11),
            Key::F12 => Some(12),
            _ => None,
        };
        if let Some(n) = n {
            let text = match layout.function {
                FunctionKeys::Xterm => None,
                FunctionKeys::Vt400 => {
                    let code = [11, 12, 13, 14, 15, 17, 18, 19, 20, 21, 23, 24][n - 1];
                    Some(format!("\x1b[{code}~"))
                }
                FunctionKeys::Linux if n <= 5 => {
                    Some(format!("\x1b[[{}", (b'A' + (n as u8 - 1)) as char))
                }
                FunctionKeys::Linux => None,
                FunctionKeys::Vt100Plus if n <= 4 => None,
                FunctionKeys::Vt100Plus => {
                    // F5..F10: ESC O t, u, v, l, w, x; F11, F12: ESC [ 2 3 ~ style as xterm.
                    let c = ["t", "u", "v", "l", "w", "x"].get(n - 5);
                    c.map(|c| format!("\x1bO{c}"))
                }
                FunctionKeys::Sco => Some(format!("\x1b[{}", (b'M' + (n as u8 - 1)) as char)),
            };
            if let Some(text) = text {
                return Some(text.into_bytes());
            }
        }
    }

    let sequence = match key {
        Key::ArrowUp => cursor('A'),
        Key::ArrowDown => cursor('B'),
        Key::ArrowRight => cursor('C'),
        Key::ArrowLeft => cursor('D'),
        Key::Home if layout.rxvt_home_end && modifier == 1 => "\x1b[1~".into(),
        Key::End if layout.rxvt_home_end && modifier == 1 => "\x1b[4~".into(),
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
        Key::Backspace => {
            let ctrl_h = mods.ctrl != layout.backspace_ctrl_h;
            return Some(meta(if ctrl_h { b"\x08" } else { b"\x7f" }));
        }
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
        let rxvt = Layout {
            backspace_ctrl_h: true,
            rxvt_home_end: true,
            function: FunctionKeys::Linux,
        };
        let enc = |k| encode_with(k, none, TermMode::NONE, &rxvt);
        assert_eq!(enc(Key::Backspace), Some(vec![8]));
        let host = Layout::default().with_session("ctrl_h", "rxvt", "sco");
        assert!(host.backspace_ctrl_h && host.rxvt_home_end);
        assert!(host.function == FunctionKeys::Sco);
        assert!(Layout::default().with_session("", "?", "nope") == Layout::default());
        assert_eq!(enc(Key::Home), Some(b"\x1b[1~".to_vec()));
        assert_eq!(enc(Key::F1), Some(b"\x1b[[A".to_vec()));
        assert_eq!(enc(Key::F6), Some(b"\x1b[17~".to_vec()));
        assert_eq!(
            encode_with(Key::F1, none, TermMode::NONE, &Layout::default()),
            Some(b"\x1bOP".to_vec())
        );
        assert_eq!(
            encode(Key::Q, Modifiers::CTRL | Modifiers::ALT, TermMode::NONE),
            None
        );
    }
}
