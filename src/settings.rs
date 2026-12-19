//! Program settings, without secrets. Kept apart from the sessions so that
//! they apply before the master password is entered.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyKind {
    #[default]
    Http,
    Socks5,
    Socks4,
}

impl ProxyKind {
    pub const ALL: [Self; 3] = [Self::Http, Self::Socks5, Self::Socks4];

    pub fn label(self) -> &'static str {
        match self {
            Self::Http => "HTTP / HTTPS (CONNECT)",
            Self::Socks5 => "SOCKS 5",
            Self::Socks4 => "SOCKS 4/4a",
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            Self::Http => "HTTP/HTTPS",
            Self::Socks5 => "SOCKS5",
            Self::Socks4 => "SOCKS4",
        }
    }

    /// Word used on the helper's command line.
    pub fn word(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Socks5 => "socks5",
            Self::Socks4 => "socks4",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.word() == word)
    }

    pub fn default_port(self) -> u16 {
        match self {
            Self::Http => 8080,
            Self::Socks5 | Self::Socks4 => 1080,
        }
    }
}

/// A saved command that can be sent to the active terminal.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Snippet {
    pub name: String,
    pub text: String,
    /// Press Enter after the text.
    pub enter: bool,
}

impl Default for Snippet {
    fn default() -> Self {
        Self {
            name: String::new(),
            text: String::new(),
            enter: true,
        }
    }
}

/// A gateway (a bastion with its own menu, from a gateway plugin) that
/// sessions can be reached through.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Gateway {
    pub name: String,
    /// The `protocol` of the gateway plugin that knows its menu.
    pub plugin: String,
    pub host: String,
    pub port: u16,
    /// Empty: the user name of the KeePass entry.
    pub user: String,
    /// KeePass entry that holds the login (and the password) for the gateway.
    pub keepass_entry: String,
    /// Where files are fetched through the gateway; empty: same as `host`.
    pub sftp_host: String,
    pub sftp_port: u16,
    /// Login for files; `{user}` and `{target}` are filled in. Empty: the
    /// user of the session.
    pub sftp_user: String,
    /// Empty: the entry of the gateway.
    pub sftp_entry: String,
    /// The gateway asks for a one-time code: use the TOTP secret of the login entry.
    pub totp: bool,
}

impl Default for Gateway {
    fn default() -> Self {
        Self {
            name: String::new(),
            plugin: String::new(),
            host: String::new(),
            port: 22,
            user: String::new(),
            keepass_entry: String::new(),
            sftp_host: String::new(),
            sftp_port: 22,
            sftp_user: String::new(),
            sftp_entry: String::new(),
            totp: false,
        }
    }
}

/// A proxy server that sessions can go through.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Proxy {
    pub name: String,
    pub kind: ProxyKind,
    /// More ways to talk to the same proxy: they are tried one after another.
    pub more_kinds: Vec<ProxyKind>,
    pub host: String,
    pub port: u16,
    pub user: String,
    /// KeePass entry that holds the proxy password.
    pub keepass_entry: String,
}

impl Proxy {
    /// Every protocol to try, in order.
    pub fn kinds(&self) -> Vec<ProxyKind> {
        let mut out = vec![self.kind];
        for k in &self.more_kinds {
            if !out.contains(k) {
                out.push(*k);
            }
        }
        out
    }

    pub fn kinds_label(&self) -> String {
        self.kinds()
            .iter()
            .map(|k| k.short())
            .collect::<Vec<_>>()
            .join(" + ")
    }

    /// Sets the protocols from a selection (at least one stays).
    pub fn set_kinds(&mut self, chosen: &[ProxyKind]) {
        let chosen: Vec<ProxyKind> = ProxyKind::ALL
            .into_iter()
            .filter(|k| chosen.contains(k))
            .collect();
        if let Some((first, rest)) = chosen.split_first() {
            self.kind = *first;
            self.more_kinds = rest.to_vec();
        }
    }
}

impl Default for Proxy {
    fn default() -> Self {
        Self {
            name: String::new(),
            kind: ProxyKind::Http,
            more_kinds: Vec::new(),
            host: String::new(),
            port: 8080,
            user: String::new(),
            keepass_entry: String::new(),
        }
    }
}

/// A side of the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    #[default]
    Top,
    Bottom,
    Left,
    Right,
}

impl Side {
    pub const ALL: [Side; 4] = [Side::Top, Side::Bottom, Side::Left, Side::Right];

    pub fn name(self) -> &'static str {
        match self {
            Side::Top => "Top",
            Side::Bottom => "Bottom",
            Side::Left => "Left",
            Side::Right => "Right",
        }
    }

    /// Left and right hold a list from top to bottom.
    pub fn is_vertical(self) -> bool {
        matches!(self, Side::Left | Side::Right)
    }
}

/// How frames look (Options > Window > Frame style).
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FrameLook {
    /// 1..=5.
    pub style: u8,
    pub thickness: f32,
    pub radius: f32,
    /// `#rrggbb`, empty: automatic.
    pub color: String,
}

impl Default for FrameLook {
    fn default() -> Self {
        Self {
            style: 1,
            thickness: 1.0,
            radius: 10.0,
            color: String::new(),
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Monospace family name, empty for the built-in font.
    pub font: String,
    pub font_size: f32,
    pub scheme: String,
    /// Size of the tabs: 1.0 is the usual size, set in Options > Tabs and panels.
    pub tab_size: f32,
    /// Color for tabs that have none of their own (`#rrggbb`); empty keeps
    /// them plain. (Tab groups and their settings went in 0.6.38: their old
    /// keys are ignored.)
    pub tab_color: String,
    /// Interface language: `en`, `uz`, or the name of a file in the lang folder.
    pub language: String,
    /// Windows: minimizing hides the window in the tray.
    pub tray_minimize: bool,
    /// Windows: closing the window hides it in the tray instead of quitting.
    pub tray_close: bool,
    pub dark_interface: bool,
    /// Interface theme: `dark`, `light_clean`, `light_soft`, `midnight`,
    /// `nord` or `custom`. Empty (old settings): taken from `dark_interface`.
    pub ui_theme: String,
    /// Colours of the Custom theme (`#rrggbb`).
    pub custom_accent: String,
    pub custom_background: String,
    pub custom_panel: String,
    /// Frames of cards and terminals, one set for dark and one for light themes.
    pub frame_dark: FrameLook,
    pub frame_light: FrameLook,
    /// `flat`, `soft` or `curve`.
    pub widget_style: String,
    /// Path of the KeePass database with the passwords, empty for none.
    pub keepass_database: String,
    pub keepass_key_file: String,
    /// Session Manager stays open (pinned) or slides in from the edge.
    pub sidebar_pinned: bool,
    /// Where the tabs are: along the top or bottom, or in a list at a side.
    pub tab_bar: Side,
    /// The Session Manager is at the right side of the window.
    pub manager_right: bool,
    /// Old key exchange, ciphers and host keys for every session.
    pub legacy_ssh: bool,
    /// Seconds between keep-alive probes of SSH sessions (0 = off).
    pub keepalive: u32,
    /// User name for sessions and Quick Connect targets that have none; empty: the system user.
    pub default_user: String,
    /// Quick Connect: remember the last targets (`user@host:port`, never passwords).
    pub quick_history_on: bool,
    pub quick_history: Vec<String>,
    /// Also save each Quick Connect target as a session in the History group.
    pub quick_history_group: bool,
    /// The Keyboard page: Backspace, Home/End and function keys.
    pub keyboard: crate::keys::Layout,
    /// TERM sent to remote and local shells.
    pub term_type: String,
    /// Connect again when an SSH connection is lost.
    pub auto_reconnect: bool,
    /// Seconds of quiet before an anti-idle character is sent.
    pub anti_idle_secs: u32,
    /// What the anti-idle sends (`\\0`, `\\e`, `\\r`, `\\n`, `\\b`, `\\t`, `\\xNN` are understood).
    pub anti_idle_text: String,
    /// Right click pastes instead of opening the menu.
    pub right_click_paste: bool,
    /// Paste without bracketed paste markers and without the last line break.
    pub plain_paste: bool,
    /// Pause between the lines of a pasted text, in milliseconds (0 = none).
    pub paste_delay_ms: u32,
    pub proxies: Vec<Proxy>,
    pub gateways: Vec<Gateway>,
    /// Commands for the Snippets menu. Saved as plain text: no passwords here.
    pub snippets: Vec<Snippet>,
    /// Protocols of the plugins that are switched on.
    pub plugins_enabled: Vec<String>,
    /// Program of local terminals; empty = cmd.exe on Windows, `$SHELL` elsewhere.
    pub local_shell: String,
    /// Key that starts a pane command, like tmux: `ctrl+b`, `ctrl+a`, `ctrl+space` or `off`.
    pub pane_prefix: String,
    /// Tag given to passwords saved by tabterm and searched by "Enter host".
    pub keepass_tag: String,
    /// Try the master password on the KeePass database too.
    pub master_opens_keepass: bool,
    /// Look for a new version on GitHub at start.
    pub check_updates: bool,
    /// Write what each session shows to a log file.
    pub log_sessions: bool,
    /// The audit log (security events, no secrets) and its size limit in MB.
    pub audit_on: bool,
    pub audit_max_mb: u32,
    /// Folder of the log files; empty means `logs` beside the sessions file.
    pub log_dir: String,
    pub log_max_mb: u32,
    pub log_keep_days: u32,
    /// Lines of history kept on screen per tab.
    pub scrollback: u32,
    /// Changed keyboard shortcuts: action id to text like `ctrl+shift+t`, or `none`.
    pub keys: std::collections::BTreeMap<String, String>,
    /// How solid the terminal background is, in percent (100 = opaque). Below
    /// that the desktop shows through the window.
    pub terminal_opacity: u8,
    /// Program that edits files from the SFTP window (empty: the built-in editor).
    pub sftp_editor: String,
    /// Path of the file server on the remote side for sudo (empty: look for it).
    pub sftp_server_path: String,
    /// Extensions (comma separated) opened in that program; empty means all files.
    pub sftp_editor_extensions: String,
    /// Icons of the items of the terminal menu: item name to icon file.
    /// The style of the menu and toolbar icons: `line`, `tango` or `glossy`.
    pub icon_style: String,
    /// The size of the menu and toolbar icons: `small`, `medium` or `large`.
    pub icon_size: String,
    pub menu_icons: std::collections::BTreeMap<String, String>,
    /// Lock the screen after this many idle minutes (0 = never).
    pub lock_minutes: u32,
    /// Size of the text of menus, toolbar and dialogs.
    pub ui_font_size: f32,
    /// Size of the text in the Session Manager.
    pub list_font_size: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            font: String::new(),
            font_size: 14.0,
            scheme: "Dark".into(),
            tab_size: 1.0,
            tab_color: String::new(),
            language: "en".into(),
            tray_minimize: false,
            tray_close: false,
            dark_interface: false,
            ui_theme: String::new(),
            custom_accent: "#3daee9".into(),
            custom_background: "#20263a".into(),
            custom_panel: "#1b2030".into(),
            frame_dark: FrameLook::default(),
            frame_light: FrameLook::default(),
            widget_style: "flat".into(),
            keepass_database: String::new(),
            keepass_key_file: String::new(),
            sidebar_pinned: true,
            tab_bar: Side::Top,
            manager_right: false,
            legacy_ssh: false,
            keepalive: 30,
            default_user: String::new(),
            quick_history_on: true,
            quick_history: Vec::new(),
            quick_history_group: true,
            keyboard: crate::keys::Layout::default(),
            term_type: "xterm-256color".into(),
            auto_reconnect: true,
            anti_idle_secs: 120,
            anti_idle_text: "\\0".into(),
            right_click_paste: false,
            plain_paste: true,
            paste_delay_ms: 0,
            proxies: Vec::new(),
            gateways: Vec::new(),
            snippets: Vec::new(),
            plugins_enabled: Vec::new(),
            local_shell: String::new(),
            pane_prefix: "ctrl+b".into(),
            keepass_tag: "tabterm".into(),
            master_opens_keepass: true,
            check_updates: true,
            log_sessions: true,
            audit_on: true,
            audit_max_mb: 10,
            log_dir: String::new(),
            log_max_mb: 5,
            log_keep_days: 7,
            scrollback: 10000,
            lock_minutes: 0,
            keys: Default::default(),
            icon_style: "line".into(),
            icon_size: "medium".into(),
            menu_icons: Default::default(),
            sftp_editor: String::new(),
            sftp_server_path: String::new(),
            sftp_editor_extensions: String::new(),
            terminal_opacity: 100,
            ui_font_size: 13.0,
            list_font_size: 13.0,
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
        if settings.ui_theme.is_empty() {
            settings.ui_theme = if settings.dark_interface {
                "dark".into()
            } else {
                "light_clean".into()
            };
        }
        settings
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        crate::config::write_atomic(path, &serde_json::to_string_pretty(self)?)
    }
}

#[cfg(test)]
mod look_tests {
    use super::*;

    #[test]
    fn an_old_settings_file_gets_a_theme_from_the_dark_flag() {
        let dir = std::env::temp_dir().join(format!("tabterm-look-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, r#"{"dark_interface": true}"#).unwrap();
        assert_eq!(Settings::load(&path).ui_theme, "dark");
        std::fs::write(&path, r#"{"dark_interface": false}"#).unwrap();
        let s = Settings::load(&path);
        assert_eq!(s.ui_theme, "light_clean");
        assert_eq!(s.frame_light.style, 1);
        std::fs::remove_dir_all(&dir).ok();
    }
}
