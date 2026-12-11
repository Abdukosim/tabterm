//! Program settings, without secrets. Kept apart from the sessions so that
//! they apply before the master password is entered.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Monospace family name, empty for the built-in font.
    pub font: String,
    pub font_size: f32,
    pub scheme: String,
    pub dark_interface: bool,
    /// Path of the KeePass database with the passwords, empty for none.
    pub keepass_database: String,
    pub keepass_key_file: String,
    /// Session Manager stays open (pinned) or slides in from the left edge.
    pub sidebar_pinned: bool,
    /// Old key exchange, ciphers and host keys for every session.
    pub legacy_ssh: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            font: String::new(),
            font_size: 14.0,
            scheme: "Dark".into(),
            dark_interface: false,
            keepass_database: String::new(),
            keepass_key_file: String::new(),
            sidebar_pinned: true,
            legacy_ssh: false,
        }
    }
}

impl Settings {
    pub fn path_for(sessions: &Path) -> PathBuf {
        sessions.with_file_name("settings.json")
    }

    pub fn load(path: &Path) -> Self {
        let mut settings: Self = std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        settings.font_size = settings.font_size.clamp(8.0, 32.0);
        settings
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        crate::config::write_atomic(path, &serde_json::to_string_pretty(self)?)
    }
}
