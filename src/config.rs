//! Saved sessions. Passwords are not kept here: see `keystore`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::vault::{Envelope, Vault};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Session {
    pub name: String,
    /// Folder path separated by `/`, empty for the root.
    pub folder: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub identity_file: String,
    pub jump_host: String,
    /// Allow old algorithms for old switches and appliances.
    pub legacy_algorithms: bool,
    /// Id of the KeePass entry that holds the password, empty for none.
    pub keepass_entry: String,
    /// Name of a proxy from the settings, empty for a direct connection.
    pub proxy: String,
    /// Forward X11 (X.Org) so that graphical programs of the server open here.
    pub x11: bool,
    /// Trusted forwarding (`ssh -Y`): needed by some programs, but the server
    /// then has full access to the local X server.
    pub x11_trusted: bool,
    /// Empty for SSH, `serial`, or the protocol of an enabled plugin.
    pub protocol: String,
    /// Serial line: port, speed and framing (see `serial.rs`).
    pub serial_port: String,
    /// Local shell: the program to run (empty = the default shell).
    pub command: String,
    pub baud: u32,
    pub data_bits: u8,
    pub parity: String,
    pub stop_bits: u8,
    pub flow: String,
    /// SSH: the login-script plugin that answers prompts after connecting.
    pub login_script: String,
    /// Settings of that login script: the values that are not secret.
    pub script_values: BTreeMap<String, String>,
    /// KeePass entry that gives the login script its user name and password.
    pub script_entry: String,
    /// Name of the gateway (Options > Connection) the session goes through.
    pub gateway: String,
    /// Extra `ssh -o` options, one `Name=Value` per line.
    pub ssh_options: String,
    /// Sends something now and then, so that the server's idle timeout does not end the session.
    pub anti_idle: bool,
    /// Answers a one-time code prompt from the KeePass entry's TOTP secret.
    pub totp: bool,
    /// The system of the server, which tells where its `sftp-server` is (for
    /// sudo in the SFTP window): empty = the default of the Options,
    /// `rhel`, `oracle`, `ubuntu`, `debian`, `freebsd`, `openbsd` or `custom`.
    pub server_os: String,
    /// The path of `sftp-server` when `server_os` is `custom`.
    pub sftp_server: String,
    /// How the SFTP window starts: empty = normally (sudo is offered when
    /// access is denied), `sudo` = asks for the sudo password at once,
    /// `plain` = never offers sudo by itself.
    pub sftp_mode: String,
    /// TERM for this host; empty = the global setting (Options > SSH).
    pub term_type: String,
    /// Keyboard of this host; each empty = the global setting. Backspace:
    /// `del` (127) or `ctrl_h` (8); Home/End: `std` or `rxvt`; function keys:
    /// the key of a `keys::FunctionKeys`.
    pub key_backspace: String,
    pub key_home_end: String,
    pub key_function: String,
    /// Colours of this session's tabs; empty fields come from its group.
    pub style: TabStyle,
    /// Set when connecting: seconds between keep-alive probes (0 = off).
    #[serde(skip)]
    pub keepalive: u32,
    /// Set when connecting: the `ProxyCommand` for `proxy`. Never saved.
    #[serde(skip)]
    pub proxy_command: String,
}

/// Servers whose `sftp-server` has a known place: key, name, path. The
/// Linux entries come first, then the other Unix systems.
pub const SERVER_SYSTEMS: &[(&str, &str, &str)] = &[
    (
        "rhel",
        "RHEL / Rocky / Alma / CentOS",
        "/usr/libexec/openssh/sftp-server",
    ),
    ("oracle", "Oracle Linux", "/usr/libexec/openssh/sftp-server"),
    ("ubuntu", "Ubuntu", "/usr/lib/openssh/sftp-server"),
    ("debian", "Debian", "/usr/lib/openssh/sftp-server"),
    ("suse", "SUSE / openSUSE", "/usr/lib/ssh/sftp-server"),
    ("arch", "Arch Linux", "/usr/lib/ssh/sftp-server"),
    ("alpine", "Alpine Linux", "/usr/lib/ssh/sftp-server"),
    ("freebsd", "FreeBSD", "/usr/libexec/sftp-server"),
    ("openbsd", "OpenBSD", "/usr/libexec/sftp-server"),
    ("netbsd", "NetBSD", "/usr/libexec/sftp-server"),
    ("solaris", "Solaris / illumos", "/usr/lib/ssh/sftp-server"),
    ("aix", "AIX", "/usr/sbin/sftp-server"),
];

/// The TERM values offered in the lists.
pub const TERM_TYPES: &[&str] = &[
    "xterm-256color",
    "xterm",
    "xterm-color",
    "screen-256color",
    "tmux-256color",
    "linux",
    "vt220",
    "vt100",
    "ansi",
];

/// How many of `SERVER_SYSTEMS` are Linux; the rest are other Unix systems.
pub const LINUX_SYSTEMS: usize = 7;

impl Session {
    /// The path of the `sftp-server` program for this server; `default` (the
    /// one of the Options, maybe empty) when the system is not chosen.
    pub fn sftp_server_path<'a>(&'a self, default: &'a str) -> &'a str {
        if self.server_os == "custom" {
            return self.sftp_server.trim();
        }
        SERVER_SYSTEMS
            .iter()
            .find(|(key, _, _)| *key == self.server_os)
            .map_or(default, |(_, _, path)| path)
    }

    pub fn is_ssh(&self) -> bool {
        self.protocol.is_empty()
    }

    pub fn is_serial(&self) -> bool {
        self.protocol == "serial"
    }

    pub fn is_local(&self) -> bool {
        self.protocol == "local"
    }

    /// Whether the data is safe to use, whatever protocol the session has.
    /// Plugin sessions only need a clean host; the plugin is checked on use.
    pub fn check(&self) -> anyhow::Result<()> {
        if self.is_ssh() {
            crate::ssh::args(self).map(|_| ())
        } else if self.is_local() {
            if self.command.chars().any(char::is_control) {
                anyhow::bail!("the command has characters that are not allowed");
            }
            Ok(())
        } else if self.is_serial() {
            crate::serial::SerialLine::from_session(self).map(|_| ())
        } else {
            crate::plugin::check_value("host name", &self.host)?;
            crate::plugin::check_value("user name", &self.user)
        }
    }
}

impl Default for Session {
    fn default() -> Self {
        Self {
            name: String::new(),
            folder: String::new(),
            host: String::new(),
            port: 22,
            user: String::new(),
            identity_file: String::new(),
            jump_host: String::new(),
            legacy_algorithms: false,
            keepass_entry: String::new(),
            proxy: String::new(),
            x11: false,
            x11_trusted: false,
            protocol: String::new(),
            serial_port: String::new(),
            command: String::new(),
            baud: 9600,
            data_bits: 8,
            parity: "none".into(),
            stop_bits: 1,
            flow: "none".into(),
            login_script: String::new(),
            script_values: BTreeMap::new(),
            script_entry: String::new(),
            gateway: String::new(),
            ssh_options: String::new(),
            anti_idle: false,
            totp: false,
            server_os: String::new(),
            sftp_server: String::new(),
            sftp_mode: String::new(),
            term_type: String::new(),
            key_backspace: String::new(),
            key_home_end: String::new(),
            key_function: String::new(),
            style: TabStyle::default(),
            keepalive: 0,
            proxy_command: String::new(),
        }
    }
}

/// The colours of a session or a group: so that tabs of different servers
/// cannot be mistaken for each other. An empty field is inherited: from the
/// group of the session, then from the parent group, then from the Options.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct TabStyle {
    /// Name of a terminal colour scheme.
    pub theme: String,
    /// Background of the terminal, `#rrggbb`: it replaces the theme's.
    pub background: String,
    /// Colour of the tab, `#rrggbb`.
    pub tab: String,
}

impl TabStyle {
    pub fn is_empty(&self) -> bool {
        self.theme.is_empty() && self.background.is_empty() && self.tab.is_empty()
    }

    /// This style, with its empty fields taken from `base`. A theme chosen
    /// here is not given the background of `base`.
    pub fn or(&self, base: &TabStyle) -> TabStyle {
        let pick = |own: &String, other: &String| {
            if own.is_empty() {
                other.clone()
            } else {
                own.clone()
            }
        };
        TabStyle {
            theme: pick(&self.theme, &base.theme),
            // A theme chosen here comes with its own background.
            background: if self.theme.is_empty() {
                pick(&self.background, &base.background)
            } else {
                self.background.clone()
            },
            tab: pick(&self.tab, &base.tab),
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Store {
    /// Password of the KeePass database, kept only in the encrypted file so
    /// that the master password opens both. Never exported.
    pub keepass_password: String,
    /// Folders are listed so that empty ones survive a restart.
    pub folders: Vec<String>,
    pub sessions: Vec<Session>,
    /// Folder path to icon character.
    pub icons: BTreeMap<String, String>,
    /// Folder path to the colours its sessions inherit.
    pub group_styles: BTreeMap<String, TabStyle>,
}

/// The sessions file as found on disk.
pub enum Loaded {
    Plain(Store),
    Locked(Envelope),
}

pub fn write_atomic(path: &Path, text: &str) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, text)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

/// Trims each part of a folder path and drops empty parts.
pub fn normalize_folder(path: &str) -> String {
    path.split('/')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("/")
}

impl Store {
    pub fn default_path() -> PathBuf {
        if let Some(path) = std::env::var_os("TABTERM_CONFIG") {
            return path.into();
        }
        directories::ProjectDirs::from("", "", "tabterm")
            .map(|d| d.config_dir().join("sessions.json"))
            .unwrap_or_else(|| "tabterm-sessions.json".into())
    }

    pub fn load(path: &Path) -> Result<Loaded> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Loaded::Plain(Self::default()));
            }
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        };
        let context = || format!("cannot parse {}", path.display());
        let value: serde_json::Value = serde_json::from_str(&text).with_context(context)?;
        if value.get("tabterm_encrypted").is_some() {
            let envelope = serde_json::from_value(value).with_context(context)?;
            Ok(Loaded::Locked(envelope))
        } else {
            let store = serde_json::from_value(value).with_context(context)?;
            Ok(Loaded::Plain(store))
        }
    }

    pub fn unlock(envelope: &Envelope, password: &str) -> Result<(Self, Vault)> {
        let (vault, plain) = Vault::open(envelope, password)?;
        Ok((serde_json::from_slice(&plain)?, vault))
    }

    /// Writes to a temporary file first so a crash cannot truncate the list.
    /// With a vault the file is encrypted.
    pub fn save(&self, path: &Path, vault: Option<&Vault>) -> Result<()> {
        let text = match vault {
            Some(vault) => {
                serde_json::to_string_pretty(&vault.encrypt(&serde_json::to_vec(self)?)?)?
            }
            None => {
                // Without a master password the file is readable by anyone:
                // the database password must not be in it.
                let mut value = serde_json::to_value(self)?;
                if let Some(object) = value.as_object_mut() {
                    object.remove("keepass_password");
                }
                serde_json::to_string_pretty(&value)?
            }
        };
        write_atomic(path, &text)
    }

    /// The colours a group gives its sessions: its own, then its parents'.
    pub fn group_style(&self, folder: &str) -> TabStyle {
        let mut style = TabStyle::default();
        let mut path = folder;
        while !path.is_empty() {
            if let Some(own) = self.group_styles.get(path) {
                style = style.or(own);
            }
            path = path.rsplit_once('/').map_or("", |(up, _)| up);
        }
        style
    }

    /// The colours of a session's tabs, with what its groups give it.
    pub fn style_of(&self, session: &Session) -> TabStyle {
        session.style.or(&self.group_style(&session.folder))
    }

    /// Sets the colours of a group; an empty style removes them.
    pub fn set_group_style(&mut self, folder: &str, style: TabStyle) {
        if style.is_empty() {
            self.group_styles.remove(folder);
        } else {
            self.group_styles.insert(folder.to_string(), style);
        }
    }

    /// Every folder that exists, including parents of nested ones.
    pub fn all_folders(&self) -> Vec<String> {
        let mut out = std::collections::BTreeSet::new();
        let used = self.sessions.iter().map(|s| &s.folder);
        for path in self.folders.iter().chain(used) {
            let mut prefix = String::new();
            for part in path.split('/').filter(|p| !p.is_empty()) {
                if !prefix.is_empty() {
                    prefix.push('/');
                }
                prefix.push_str(part);
                out.insert(prefix.clone());
            }
        }
        out.into_iter().collect()
    }

    /// Renames or moves a folder together with everything inside it.
    pub fn rename_folder(&mut self, from: &str, to: &str) {
        let to = normalize_folder(to);
        if from.is_empty() || to.is_empty() {
            return;
        }
        let moved = |path: &str| -> Option<String> {
            if path == from {
                Some(to.clone())
            } else {
                path.strip_prefix(from)
                    .and_then(|rest| rest.strip_prefix('/'))
                    .map(|rest| format!("{to}/{rest}"))
            }
        };
        for folder in &mut self.folders {
            if let Some(new) = moved(folder) {
                *folder = new;
            }
        }
        for session in &mut self.sessions {
            if let Some(new) = moved(&session.folder) {
                session.folder = new;
            }
        }
        self.icons = std::mem::take(&mut self.icons)
            .into_iter()
            .map(|(path, icon)| (moved(&path).unwrap_or(path), icon))
            .collect();
        self.group_styles = std::mem::take(&mut self.group_styles)
            .into_iter()
            .map(|(path, style)| (moved(&path).unwrap_or(path), style))
            .collect();
        self.folders.sort();
        self.folders.dedup();
    }

    /// Moves sessions into a folder (`""` is the root). Folders left empty stay.
    pub fn move_sessions(&mut self, indices: &[usize], folder: &str) {
        for &i in indices {
            let Some(session) = self.sessions.get_mut(i) else {
                continue;
            };
            let old = std::mem::replace(&mut session.folder, folder.to_string());
            if !old.is_empty() && !self.folders.contains(&old) {
                self.folders.push(old);
            }
        }
    }

    pub fn folder_is_empty(&self, folder: &str) -> bool {
        let prefix = format!("{folder}/");
        !self
            .sessions
            .iter()
            .any(|s| s.folder == folder || s.folder.starts_with(&prefix))
    }

    pub fn remove_folder(&mut self, folder: &str) {
        let prefix = format!("{folder}/");
        self.folders
            .retain(|f| f != folder && !f.starts_with(&prefix));
        self.icons
            .retain(|f, _| f != folder && !f.starts_with(&prefix));
        self.group_styles
            .retain(|f, _| f != folder && !f.starts_with(&prefix));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(folder: &str) -> Session {
        Session {
            folder: folder.into(),
            ..Default::default()
        }
    }

    #[test]
    fn rename_moves_children_but_not_lookalikes() {
        let mut store = Store {
            folders: vec!["a".into(), "a/b".into(), "ab".into()],
            sessions: vec![session("a/b"), session("ab")],
            icons: [("a/b".to_string(), "x".to_string())].into(),
            ..Default::default()
        };
        store.rename_folder("a", "z");
        assert_eq!(store.folders, ["ab", "z", "z/b"]);
        assert_eq!(store.sessions[0].folder, "z/b");
        assert_eq!(store.sessions[1].folder, "ab");
        assert!(store.icons.contains_key("z/b"));
    }

    #[test]
    fn styles_are_inherited_from_groups() {
        let style = |theme: &str, tab: &str| TabStyle {
            theme: theme.into(),
            tab: tab.into(),
            ..Default::default()
        };
        let mut store = Store {
            group_styles: [
                ("prod".to_string(), style("Monokai", "#ff0000")),
                ("prod/db".to_string(), style("", "#00ff00")),
            ]
            .into(),
            ..Default::default()
        };
        let mut s = session("prod/db");
        assert_eq!(store.style_of(&s), style("Monokai", "#00ff00"));
        s.style.theme = "Nord".into();
        assert_eq!(store.style_of(&s), style("Nord", "#00ff00"));
        store.group_styles.get_mut("prod").unwrap().background = "#200000".into();
        assert_eq!(store.style_of(&s).background, "");
        s.style.theme.clear();
        assert_eq!(store.style_of(&s).background, "#200000");
        assert_eq!(store.style_of(&session("test")), TabStyle::default());
        store.rename_folder("prod", "live");
        assert_eq!(store.group_style("live/db").theme, "Monokai");
        store.remove_folder("live");
        assert!(store.group_styles.is_empty());
    }

    #[test]
    fn parents_are_listed() {
        let store = Store {
            sessions: vec![session("x/y/z")],
            ..Default::default()
        };
        assert_eq!(store.all_folders(), ["x", "x/y", "x/y/z"]);
    }

    fn plain(loaded: Loaded) -> Store {
        match loaded {
            Loaded::Plain(store) => store,
            Loaded::Locked(_) => panic!("encrypted"),
        }
    }

    #[test]
    fn save_and_load_plain_and_encrypted() {
        let dir = std::env::temp_dir().join(format!("tabterm-test-{}", std::process::id()));
        let path = dir.join("sessions.json");
        let store = Store {
            folders: vec!["f".into()],
            sessions: vec![session("secret-folder")],
            ..Default::default()
        };
        store.save(&path, None).unwrap();
        assert_eq!(plain(Store::load(&path).unwrap()).sessions, store.sessions);

        let vault = Vault::create("pw").unwrap();
        store.save(&path, Some(&vault)).unwrap();
        assert!(!fs::read_to_string(&path).unwrap().contains("secret-folder"));
        let Loaded::Locked(envelope) = Store::load(&path).unwrap() else {
            panic!("not encrypted");
        };
        assert_eq!(
            Store::unlock(&envelope, "pw").unwrap().0.sessions,
            store.sessions
        );

        fs::write(&path, "not json").unwrap();
        assert!(Store::load(&path).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn moving_keeps_emptied_folders() {
        let mut store = Store {
            sessions: vec![session("old")],
            ..Default::default()
        };
        store.move_sessions(&[0, 9], "new");
        assert_eq!(store.all_folders(), ["new", "old"]);
    }
}
