//! Export and import of the sessions, settings and the KeePass database.
//!
//! Passwords live in the KeePass database. An export can carry that file too
//! (it stays encrypted by its own master password, and the whole export is
//! encrypted again with the export password, which is then required). An
//! import only adds what is missing, so it cannot destroy the current
//! sessions or overwrite a database.

use std::path::Path;

use anyhow::{Context, Result, bail};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};

use crate::config::{Session, Store};
use crate::proxy;
use crate::settings::Settings;
use crate::vault::{Envelope, Vault};

/// Largest file that is read back.
const LIMIT: u64 = 16 * 1024 * 1024;

/// The KDBX signature that every KeePass 2 database starts with.
const KDBX_MAGIC: [u8; 8] = [0x03, 0xd9, 0xa2, 0x9a, 0x67, 0xfb, 0x4b, 0xb5];

#[derive(Serialize, Deserialize)]
struct File {
    tabterm_export: u32,
    /// False when only the KeePass database was exported.
    #[serde(default = "yes")]
    config: bool,
    settings: Settings,
    store: Store,
    #[serde(default)]
    keepass: Option<Blob>,
}

fn yes() -> bool {
    true
}

#[derive(Serialize, Deserialize)]
struct Blob {
    name: String,
    /// The database file, base64.
    data: String,
}

pub struct Backup {
    pub settings: Settings,
    pub store: Store,
    /// Sessions and settings are in the file.
    pub config: bool,
    /// The KeePass database: file name and bytes.
    pub keepass: Option<(String, Vec<u8>)>,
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

/// What to put in an export.
pub struct Parts<'a> {
    /// Sessions, groups, proxies and settings.
    pub config: bool,
    /// The KeePass database file; needs an export password.
    pub keepass: Option<&'a Path>,
}

pub fn export(
    path: &Path,
    store: &Store,
    settings: &Settings,
    parts: Parts,
    password: Option<&str>,
) -> Result<()> {
    if !parts.config && parts.keepass.is_none() {
        bail!("Choose what to export.");
    }
    if parts.keepass.is_some() && password.is_none() {
        bail!("An export with the KeePass database needs a password.");
    }
    let keepass = match parts.keepass {
        Some(db) => {
            let size = std::fs::metadata(db)
                .with_context(|| format!("cannot read the KeePass database {}", db.display()))?
                .len();
            if size > LIMIT {
                bail!("the KeePass database is too large");
            }
            let bytes = std::fs::read(db)?;
            if !bytes.starts_with(&KDBX_MAGIC) {
                bail!("{} is not a KeePass 2 database", db.display());
            }
            Some(Blob {
                name: db
                    .file_name()
                    .map_or_else(|| "passwords.kdbx".into(), |n| n.to_string_lossy().into()),
                data: STANDARD.encode(bytes),
            })
        }
        None => None,
    };
    let file = File {
        tabterm_export: 1,
        config: parts.config,
        settings: if parts.config {
            settings.clone()
        } else {
            Settings::default()
        },
        store: if parts.config {
            Store {
                folders: store.folders.clone(),
                sessions: store.sessions.clone(),
                icons: store.icons.clone(),
                ..Default::default()
            }
        } else {
            Store::default()
        },
        keepass,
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
    let keepass = match file.keepass {
        Some(blob) => {
            let bytes = STANDARD
                .decode(blob.data)
                .context("the KeePass database in the file is damaged")?;
            if !bytes.starts_with(&KDBX_MAGIC) {
                bail!("the file does not hold a KeePass 2 database");
            }
            Some((blob.name, bytes))
        }
        None => None,
    };
    Ok(Backup {
        settings: file.settings,
        store: file.store,
        config: file.config,
        keepass,
    })
}

/// Puts the exported KeePass database into `dir`; it never overwrites a file.
/// When no database is set up yet, it becomes the one in use. Returns where it
/// was written and whether it is now the database in use.
pub fn restore_keepass(
    dir: &Path,
    settings: &mut Settings,
    name: &str,
    bytes: &[u8],
) -> Result<(std::path::PathBuf, bool)> {
    // Only a plain file name: the one in the file is not trusted.
    let stem = Path::new(name)
        .file_stem()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty() && n.chars().all(|c| c.is_alphanumeric() || "-_ .".contains(c)))
        .unwrap_or("passwords");
    std::fs::create_dir_all(dir)?;
    let mut target = dir.join(format!("{stem}.kdbx"));
    let mut n = 1;
    while target.exists() {
        n += 1;
        target = dir.join(format!("{stem}-{n}.kdbx"));
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    use std::io::Write;
    let mut out = options
        .open(&target)
        .with_context(|| format!("cannot write {}", target.display()))?;
    out.write_all(bytes)?;
    out.sync_all()?;
    let adopt = settings.keepass_database.trim().is_empty();
    if adopt {
        settings.keepass_database = target.display().to_string();
    }
    Ok((target, adopt))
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
        config,
        ..
    } = backup;
    if !config {
        return merged;
    }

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
        if session.check().is_err() || store.sessions.iter().any(|s| same(s, &session)) {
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
    for gateway in &theirs.gateways {
        let safe = [&gateway.host, &gateway.sftp_host]
            .iter()
            .all(|h| h.is_empty() || crate::plugin::check_value("host", h).is_ok());
        if safe
            && !gateway.host.is_empty()
            && !settings.gateways.iter().any(|g| g.name == gateway.name)
        {
            settings.gateways.push(gateway.clone());
        }
    }
    if with_settings {
        let proxies = std::mem::take(&mut settings.proxies);
        let gateways = std::mem::take(&mut settings.gateways);
        let (database, key_file) = (
            std::mem::take(&mut settings.keepass_database),
            std::mem::take(&mut settings.keepass_key_file),
        );
        *settings = Settings {
            proxies,
            gateways,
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

    fn config() -> Parts<'static> {
        Parts {
            config: true,
            keepass: None,
        }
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
        export(&plain, &store, &settings, config(), None).unwrap();
        assert!(!is_encrypted(&plain).unwrap());
        let back = import(&plain, "").unwrap();
        assert_eq!(back.store.sessions, store.sessions);
        assert_eq!(back.settings.scheme, "Nord");

        let locked = dir.join("locked.json");
        export(&locked, &store, &settings, config(), Some("export pw 1")).unwrap();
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
            config: true,
            keepass: None,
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

    #[test]
    fn keepass_database_travels_in_an_encrypted_export() {
        let dir = scratch("kdbx");
        let (store, mut settings) = sample();
        let db = dir.join("my passwords.kdbx");
        let mut bytes = KDBX_MAGIC.to_vec();
        bytes.extend_from_slice(b"rest of the database");
        std::fs::write(&db, &bytes).unwrap();
        let parts = || Parts {
            config: false,
            keepass: Some(&db),
        };
        let out = dir.join("out.json");
        // The database never goes out without an export password.
        assert!(export(&out, &store, &settings, parts(), None).is_err());
        export(&out, &store, &settings, parts(), Some("export pw 1")).unwrap();
        let back = import(&out, "export pw 1").unwrap();
        assert!(!back.config && back.store.sessions.is_empty());
        let (name, data) = back.keepass.unwrap();
        assert_eq!(data, bytes);

        settings.keepass_database.clear();
        let (path, adopted) =
            restore_keepass(&dir.join("data"), &mut settings, &name, &data).unwrap();
        assert!(adopted && settings.keepass_database == path.display().to_string());
        // A second restore keeps the first file and the setting.
        let (second, adopted) =
            restore_keepass(&dir.join("data"), &mut settings, &name, &data).unwrap();
        assert!(!adopted && second != path);
        // Something that is not a database is not exported.
        std::fs::write(&db, b"hello").unwrap();
        assert!(
            export(
                &out.with_extension("2"),
                &store,
                &settings,
                parts(),
                Some("export pw 1")
            )
            .is_err()
        );
        // A hostile file name cannot leave the folder.
        let (evil, _) =
            restore_keepass(&dir.join("data"), &mut settings, "../../x.kdbx", &data).unwrap();
        assert!(evil.starts_with(dir.join("data")));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
