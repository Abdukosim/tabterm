//! Export and import of the sessions and settings.
//!
//! Passwords are not in the file: they live in the KeePass database. An
//! export can be encrypted with its own password, and an import only adds
//! what is missing, so it cannot destroy the current sessions.

use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::config::{Session, Store};
use crate::settings::Settings;
use crate::vault::{Envelope, Vault};
use crate::{proxy, ssh};

/// Largest file that is read back.
const LIMIT: u64 = 16 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct File {
    tabterm_export: u32,
    settings: Settings,
    store: Store,
}

pub struct Backup {
    pub settings: Settings,
    pub store: Store,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct Merged {
    pub sessions: usize,
    pub skipped: usize,
    pub proxies: usize,
}

pub fn is_encrypted(path: &Path) -> Result<bool> {
    let text = read(path)?;
    let value: serde_json::Value =
        serde_json::from_str(&text).context("this is not a tabterm file")?;
    Ok(value.get("tabterm_encrypted").is_some())
}

fn read(path: &Path) -> Result<String> {
    let size = std::fs::metadata(path)
        .with_context(|| format!("cannot read {}", path.display()))?
        .len();
    if size > LIMIT {
        bail!("the file is too large");
    }
    std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))
}

pub fn export(
    path: &Path,
    store: &Store,
    settings: &Settings,
    password: Option<&str>,
) -> Result<()> {
    let file = File {
        tabterm_export: 1,
        settings: settings.clone(),
        store: Store {
            folders: store.folders.clone(),
            sessions: store.sessions.clone(),
            icons: store.icons.clone(),
            ..Default::default()
        },
    };
    let plain = serde_json::to_vec_pretty(&file)?;
    let text = match password {
        Some(password) => {
            let vault = Vault::create(password)?;
            serde_json::to_string_pretty(&vault.encrypt(&plain)?)?
        }
        None => String::from_utf8(plain)?,
    };
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    // The file lists servers and user names: keep it private.
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    use std::io::Write;
    let mut out = options
        .open(path)
        .with_context(|| format!("cannot write {}", path.display()))?;
    out.write_all(text.as_bytes())?;
    out.sync_all()?;
    Ok(())
}

pub fn import(path: &Path, password: &str) -> Result<Backup> {
    let text = read(path)?;
    let value: serde_json::Value =
        serde_json::from_str(&text).context("this is not a tabterm file")?;
    let plain = if value.get("tabterm_encrypted").is_some() {
        let envelope: Envelope =
            serde_json::from_value(value).context("this is not a tabterm file")?;
        Vault::open(&envelope, password)
            .map_err(|_| anyhow::anyhow!("wrong password, or the file is damaged"))?
            .1
    } else {
        text.into_bytes()
    };
    let file: File = serde_json::from_slice(&plain).context("this is not a tabterm export")?;
    if file.tabterm_export != 1 {
        bail!("this export is from a newer tabterm");
    }
    Ok(Backup {
        settings: file.settings,
        store: file.store,
    })
}

fn same(a: &Session, b: &Session) -> bool {
    (&a.folder, &a.name, &a.host, a.port, &a.user) == (&b.folder, &b.name, &b.host, b.port, &b.user)
}

/// Adds what is missing. Program settings are replaced only on request, and
/// the location of the KeePass database always stays as it is here.
pub fn merge(
    store: &mut Store,
    settings: &mut Settings,
    backup: Backup,
    with_settings: bool,
) -> Merged {
    let mut merged = Merged::default();
    let Backup {
        settings: theirs,
        store: other,
    } = backup;

    for folder in other.folders {
        if !store.folders.contains(&folder) {
            store.folders.push(folder);
        }
    }
    for (folder, icon) in other.icons {
        store.icons.entry(folder).or_insert(icon);
    }
    for mut session in other.sessions {
        session.proxy_command.clear();
        // A file from elsewhere is not trusted to hold a safe host name.
        if ssh::args(&session).is_err() || store.sessions.iter().any(|s| same(s, &session)) {
            merged.skipped += 1;
        } else {
            if !session.folder.is_empty() && !store.folders.contains(&session.folder) {
                store.folders.push(session.folder.clone());
            }
            store.sessions.push(session);
            merged.sessions += 1;
        }
    }
    for proxy in &theirs.proxies {
        if proxy::command(proxy).is_ok() && !settings.proxies.iter().any(|p| p.name == proxy.name) {
            settings.proxies.push(proxy.clone());
            merged.proxies += 1;
        }
    }
    if with_settings {
        let proxies = std::mem::take(&mut settings.proxies);
        let (database, key_file) = (
            std::mem::take(&mut settings.keepass_database),
            std::mem::take(&mut settings.keepass_key_file),
        );
        *settings = Settings {
            proxies,
            keepass_database: database,
            keepass_key_file: key_file,
            font_size: theirs.font_size.clamp(8.0, 32.0),
            ..theirs
        };
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Proxy;

    fn sample() -> (Store, Settings) {
        let store = Store {
            folders: vec!["Office".into()],
            sessions: vec![Session {
                name: "web".into(),
                folder: "Office".into(),
                host: "10.0.0.5".into(),
                user: "root".into(),
                keepass_entry: "id-1".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let settings = Settings {
            scheme: "Nord".into(),
            keepass_database: "/other/pc.kdbx".into(),
            proxies: vec![Proxy {
                name: "corp".into(),
                host: "proxy.example".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        (store, settings)
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("tabterm-backup-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn plain_and_encrypted_round_trip() {
        let dir = scratch("rt");
        let (store, settings) = sample();
        let plain = dir.join("plain.json");
        export(&plain, &store, &settings, None).unwrap();
        assert!(!is_encrypted(&plain).unwrap());
        let back = import(&plain, "").unwrap();
        assert_eq!(back.store.sessions, store.sessions);
        assert_eq!(back.settings.scheme, "Nord");

        let locked = dir.join("locked.json");
        export(&locked, &store, &settings, Some("export pw 1")).unwrap();
        assert!(is_encrypted(&locked).unwrap());
        assert!(
            !std::fs::read_to_string(&locked)
                .unwrap()
                .contains("10.0.0.5")
        );
        assert!(import(&locked, "wrong").is_err());
        assert_eq!(
            import(&locked, "export pw 1").unwrap().store.sessions,
            store.sessions
        );
        std::fs::write(dir.join("bad.json"), "{\"a\":1}").unwrap();
        assert!(import(&dir.join("bad.json"), "").is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn merge_adds_only_what_is_missing_and_is_careful() {
        let (theirs_store, theirs_settings) = sample();
        let mut store = Store::default();
        let mut settings = Settings {
            keepass_database: "/mine.kdbx".into(),
            ..Default::default()
        };
        let backup = || Backup {
            store: Store {
                folders: theirs_store.folders.clone(),
                sessions: {
                    let mut s = theirs_store.sessions.clone();
                    s.push(Session {
                        name: "evil".into(),
                        host: "-oProxyCommand=calc".into(),
                        ..Default::default()
                    });
                    s
                },
                ..Default::default()
            },
            settings: theirs_settings.clone(),
        };
        let first = merge(&mut store, &mut settings, backup(), true);
        assert_eq!(
            first,
            Merged {
                sessions: 1,
                skipped: 1,
                proxies: 1
            }
        );
        assert_eq!(settings.scheme, "Nord");
        assert_eq!(settings.keepass_database, "/mine.kdbx");
        assert_eq!(settings.proxies.len(), 1);
        // Importing twice does not duplicate anything.
        let second = merge(&mut store, &mut settings, backup(), false);
        assert_eq!((second.sessions, second.proxies), (0, 0));
        assert_eq!(store.sessions.len(), 1);
    }
}
