//! Interface languages. English is the text in the program; every other
//! language is a file of `"English text" = "translation"` lines. Uzbek is
//! built in; more files (or a changed `uz.toml`) go into the `lang` folder
//! next to the sessions file.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use serde::Deserialize;

/// Built-in languages: code and file text.
const BUILTIN: &[(&str, &str)] = &[("uz", include_str!("../lang/uz.toml"))];

static TABLE: RwLock<Option<HashMap<String, String>>> = RwLock::new(None);

#[derive(Deserialize, Default)]
struct File {
    #[serde(default)]
    name: String,
    #[serde(default)]
    strings: HashMap<String, String>,
}

pub fn dir_of(sessions: &Path) -> PathBuf {
    sessions.with_file_name("lang")
}

/// The text in the chosen language; the English text when it is not translated.
pub fn tr(text: &str) -> String {
    if let Ok(guard) = TABLE.read()
        && let Some(table) = guard.as_ref()
        && let Some(found) = table.get(text)
        && !found.is_empty()
    {
        return found.clone();
    }
    text.to_string()
}

fn read(text: &str) -> Option<File> {
    toml::from_str(text).ok()
}

/// Languages that can be chosen: code and name. A file in `dir` wins over a
/// built-in language of the same code.
pub fn available(dir: &Path) -> Vec<(String, String)> {
    let mut list = vec![("en".to_string(), "English".to_string())];
    let mut add = |code: &str, name: String| {
        let name = if name.is_empty() {
            code.to_string()
        } else {
            name
        };
        if let Some(old) = list.iter_mut().find(|(c, _)| c == code) {
            old.1 = name;
        } else {
            list.push((code.to_string(), name));
        }
    };
    for (code, text) in BUILTIN {
        add(code, read(text).map(|f| f.name).unwrap_or_default());
    }
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "toml") {
            continue;
        }
        let code = path
            .file_stem()
            .map(|s| s.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if code == "en" || code.is_empty() {
            continue;
        }
        if let Some(file) = std::fs::read_to_string(&path).ok().and_then(|t| read(&t)) {
            add(&code, file.name);
        }
    }
    list
}

/// Switches to a language. Returns a problem with its file, if any.
pub fn select(code: &str, dir: &Path) -> Option<String> {
    let mut table = HashMap::new();
    let mut problem = None;
    if code != "en" {
        if let Some((_, text)) = BUILTIN.iter().find(|(c, _)| *c == code)
            && let Some(file) = read(text)
        {
            table = file.strings;
        }
        let path = dir.join(format!("{code}.toml"));
        if let Ok(text) = std::fs::read_to_string(&path) {
            match read(&text) {
                // The file adds to the built-in text and wins over it.
                Some(file) => table.extend(file.strings.into_iter().filter(|(_, v)| !v.is_empty())),
                None => problem = Some(format!("{} cannot be read.", path.display())),
            }
        }
    }
    if let Ok(mut guard) = TABLE.write() {
        *guard = Some(table);
    }
    problem
}

/// A file with every English text, to translate into a new language.
pub fn template() -> String {
    let mut keys: Vec<String> = BUILTIN
        .iter()
        .filter_map(|(_, text)| read(text))
        .flat_map(|f| f.strings.into_keys())
        .collect();
    keys.sort();
    keys.dedup();
    let mut out = String::from("name = \"My language\"\n\n[strings]\n");
    for key in keys {
        let quoted = toml::Value::String(key).to_string();
        out.push_str(&format!("{quoted} = \"\"\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untranslated_text_stays_english_and_uzbek_is_built_in() {
        let dir = Path::new("/nonexistent");
        assert!(select("uz", dir).is_none());
        assert_eq!(tr("Cancel"), "Bekor qilish");
        assert_eq!(tr("no such text"), "no such text");
        select("en", dir);
        assert_eq!(tr("Cancel"), "Cancel");
        assert!(available(dir).iter().any(|(c, _)| c == "uz"));
    }
}
