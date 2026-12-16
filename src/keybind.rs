//! Keyboard shortcuts that can be changed in Options > Terminal > Keyboard.
//!
//! A shortcut is stored as text such as `ctrl+shift+t`. An action without an
//! entry uses its default; `none` switches the shortcut off.

use std::collections::BTreeMap;

use eframe::egui::{Key, Modifiers};

/// Id, name in Options, default shortcut.
pub const ACTIONS: [(&str, &str, &str); 7] = [
    ("new_local", "New local terminal", "ctrl+shift+t"),
    ("lock", "Lock tabterm", "ctrl+shift+l"),
    ("close_tab", "Close tab", "ctrl+shift+w"),
    ("next_tab", "Next tab", "ctrl+tab"),
    ("prev_tab", "Previous tab", "ctrl+shift+tab"),
    ("copy", "Copy selected text", "ctrl+shift+c"),
    ("paste", "Paste", "ctrl+shift+v"),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Combo {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: Key,
}

/// The shortcuts that the terminal view needs; kept in the egui memory.
#[derive(Clone, Copy, Default)]
pub struct ViewKeys {
    pub copy: Option<Combo>,
    pub paste: Option<Combo>,
    /// Right click pastes instead of opening the menu.
    pub right_paste: bool,
    /// Paste without markers, and without the last line break.
    pub plain_paste: bool,
    /// Pause between the lines of a pasted text, in milliseconds.
    pub paste_delay: u32,
}

impl Combo {
    pub fn parse(text: &str) -> Option<Self> {
        let mut combo = Combo {
            ctrl: false,
            shift: false,
            alt: false,
            key: Key::A,
        };
        let mut key = None;
        for part in text.split('+') {
            match part.trim().to_lowercase().as_str() {
                "ctrl" | "control" => combo.ctrl = true,
                "shift" => combo.shift = true,
                "alt" => combo.alt = true,
                "" => return None,
                name => {
                    if key.is_some() {
                        return None;
                    }
                    key = Key::ALL
                        .iter()
                        .copied()
                        .find(|k| k.name().to_lowercase() == name);
                    key?;
                }
            }
        }
        combo.key = key?;
        Some(combo)
    }

    /// What is stored in the settings.
    pub fn text(&self) -> String {
        let mut parts = Vec::new();
        if self.ctrl {
            parts.push("ctrl".to_string());
        }
        if self.shift {
            parts.push("shift".into());
        }
        if self.alt {
            parts.push("alt".into());
        }
        parts.push(self.key.name().to_lowercase());
        parts.join("+")
    }

    /// What is shown to the user.
    pub fn label(&self) -> String {
        let mut parts = Vec::new();
        if self.ctrl {
            parts.push("Ctrl");
        }
        if self.shift {
            parts.push("Shift");
        }
        if self.alt {
            parts.push("Alt");
        }
        parts.push(self.key.name());
        parts.join("+")
    }

    pub fn modifiers(&self) -> Modifiers {
        Modifiers {
            ctrl: self.ctrl,
            shift: self.shift,
            alt: self.alt,
            ..Modifiers::NONE
        }
    }

    pub fn matches(&self, mods: Modifiers, key: Key) -> bool {
        key == self.key
            && mods.ctrl == self.ctrl
            && mods.shift == self.shift
            && mods.alt == self.alt
    }

    fn weight(&self) -> usize {
        usize::from(self.ctrl) + usize::from(self.shift) + usize::from(self.alt)
    }
}

pub fn default_of(id: &str) -> &'static str {
    ACTIONS
        .iter()
        .find(|(a, _, _)| *a == id)
        .map_or("none", |(_, _, d)| d)
}

/// The shortcut of an action, or `None` when it is switched off.
pub fn combo(keys: &BTreeMap<String, String>, id: &str) -> Option<Combo> {
    let text = keys.get(id).map_or(default_of(id), String::as_str);
    Combo::parse(text)
}

/// The other action that already uses this shortcut.
pub fn taken_by(keys: &BTreeMap<String, String>, id: &str, new: &Combo) -> Option<&'static str> {
    ACTIONS
        .iter()
        .filter(|(a, _, _)| *a != id)
        .find(|(a, _, _)| combo(keys, a) == Some(*new))
        .map(|(_, name, _)| *name)
}

/// Orders shortcuts so that those with more modifiers are tried first;
/// otherwise Ctrl+Tab would also take Ctrl+Shift+Tab.
pub fn by_weight(list: &mut [(&'static str, Combo)]) {
    list.sort_by_key(|(_, c)| std::cmp::Reverse(c.weight()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_round_trips() {
        for (id, _, default) in ACTIONS {
            let combo = Combo::parse(default).unwrap_or_else(|| panic!("{id} does not parse"));
            assert_eq!(combo.text(), default);
        }
        assert_eq!(
            Combo::parse("Ctrl+Shift+T").unwrap().label(),
            "Ctrl+Shift+T"
        );
        assert!(Combo::parse("ctrl+").is_none());
        assert!(Combo::parse("ctrl+t+x").is_none());
        assert!(Combo::parse("none").is_none());
        assert!(Combo::parse("ctrl+nonsense").is_none());
    }

    #[test]
    fn defaults_can_be_changed_and_switched_off() {
        let mut keys = BTreeMap::new();
        assert_eq!(combo(&keys, "lock").unwrap().text(), "ctrl+shift+l");
        keys.insert("lock".into(), "ctrl+alt+l".into());
        assert_eq!(combo(&keys, "lock").unwrap().text(), "ctrl+alt+l");
        keys.insert("lock".into(), "none".into());
        assert!(combo(&keys, "lock").is_none());
        let t = Combo::parse("ctrl+shift+t").unwrap();
        assert_eq!(taken_by(&keys, "lock", &t), Some("New local terminal"));
        assert_eq!(taken_by(&keys, "new_local", &t), None);
    }

    #[test]
    fn more_modifiers_come_first() {
        let mut list = vec![
            ("next", Combo::parse("ctrl+tab").unwrap()),
            ("prev", Combo::parse("ctrl+shift+tab").unwrap()),
        ];
        by_weight(&mut list);
        assert_eq!(list[0].0, "prev");
    }
}
