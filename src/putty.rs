//! Imports saved sessions from PuTTY: the registry on Windows,
//! `~/.putty/sessions` elsewhere.

use std::collections::HashMap;

use anyhow::Result;

use crate::config::{Session, Store};

pub struct Report {
    pub added: usize,
    pub skipped: usize,
    /// Sessions that used a `.ppk` key, which OpenSSH cannot read.
    pub ppk: usize,
}

/// PuTTY stores session names with `%XX` escapes.
fn unescape(name: &str) -> String {
    let bytes = name.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes.get(i + 1..i + 3).and_then(|h| {
            std::str::from_utf8(h)
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        });
        match (bytes[i], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
            }
            (byte, _) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

type Raw = (String, HashMap<String, String>);

fn convert(name: &str, values: &HashMap<String, String>) -> Option<(Session, bool)> {
    let get = |key: &str| values.get(key).map(String::as_str).unwrap_or("").trim();
    if !matches!(get("Protocol"), "" | "ssh") || get("HostName").is_empty() {
        return None;
    }
    let (user, host) = match get("HostName").rsplit_once('@') {
        Some((user, host)) => (user, host),
        None => (get("UserName"), get("HostName")),
    };
    let key = get("PublicKeyFile");
    let ppk = key.to_ascii_lowercase().ends_with(".ppk");
    let session = Session {
        name: unescape(name),
        folder: "PuTTY".into(),
        host: host.into(),
        port: get("PortNumber")
            .parse()
            .ok()
            .filter(|p| *p != 0)
            .unwrap_or(22),
        user: user.into(),
        identity_file: if ppk { String::new() } else { key.into() },
        ..Default::default()
    };
    // Reject anything `ssh` would not accept safely.
    crate::ssh::args(&session).ok()?;
    Some((session, ppk))
}

#[cfg(windows)]
fn read_all() -> Result<Vec<Raw>> {
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};

    let root =
        RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Software\SimonTatham\PuTTY\Sessions")?;
    let mut out = Vec::new();
    for name in root.enum_keys().filter_map(|k| k.ok()) {
        let key = root.open_subkey(&name)?;
        let mut values = HashMap::new();
        for field in ["HostName", "UserName", "Protocol", "PublicKeyFile"] {
            if let Ok(value) = key.get_value::<String, _>(field) {
                values.insert(field.to_string(), value);
            }
        }
        if let Ok(port) = key.get_value::<u32, _>("PortNumber") {
            values.insert("PortNumber".into(), port.to_string());
        }
        out.push((name, values));
    }
    Ok(out)
}

#[cfg(not(windows))]
fn read_all() -> Result<Vec<Raw>> {
    use anyhow::Context;

    let home = directories::BaseDirs::new().context("no home directory")?;
    let dir = home.home_dir().join(".putty/sessions");
    let entries =
        std::fs::read_dir(&dir).with_context(|| format!("cannot read {}", dir.display()))?;
    let mut out = Vec::new();
    for entry in entries.filter_map(|e| e.ok()) {
        let Ok(text) = std::fs::read_to_string(entry.path()) else {
            continue;
        };
        let values = text
            .lines()
            .filter_map(|line| line.split_once('='))
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        out.push((entry.file_name().to_string_lossy().into_owned(), values));
    }
    Ok(out)
}

fn merge(store: &mut Store, mut raw: Vec<Raw>) -> Report {
    raw.sort_by(|a, b| a.0.cmp(&b.0));
    let mut report = Report {
        added: 0,
        skipped: 0,
        ppk: 0,
    };
    for (name, values) in raw {
        match convert(&name, &values) {
            Some((session, ppk))
                if !store
                    .sessions
                    .iter()
                    .any(|s| s.folder == session.folder && s.name == session.name) =>
            {
                store.sessions.push(session);
                report.added += 1;
                report.ppk += usize::from(ppk);
            }
            _ => report.skipped += 1,
        }
    }
    report
}

pub fn import(store: &mut Store) -> Result<Report> {
    Ok(merge(store, read_all()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(name: &str, pairs: &[(&str, &str)]) -> Raw {
        let values = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        (name.into(), values)
    }

    #[test]
    fn imports_ssh_only_and_only_once() {
        let data = || {
            vec![
                raw(
                    "web%2001",
                    &[
                        ("HostName", "root@web"),
                        ("Protocol", "ssh"),
                        ("PublicKeyFile", r"C:\k.PPK"),
                    ],
                ),
                raw("console", &[("HostName", "x"), ("Protocol", "serial")]),
                raw("Default%20Settings", &[("HostName", "")]),
                raw("bad", &[("HostName", "-oProxyCommand=x")]),
            ]
        };
        let mut store = Store::default();
        let first = merge(&mut store, data());
        assert_eq!((first.added, first.skipped, first.ppk), (1, 3, 1));
        assert_eq!(store.sessions[0].name, "web 01");
        assert_eq!(store.sessions[0].user, "root");
        assert_eq!(merge(&mut store, data()).added, 0);
    }
}
