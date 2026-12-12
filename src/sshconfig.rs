//! Imports hosts from an OpenSSH client configuration (`~/.ssh/config`).
//! Only plain `Host` blocks are read; patterns (`*`, `?`, `!`) are skipped.

use std::path::Path;

use anyhow::{Context, Result};

use crate::config::{Session, Store};
use crate::ssh;

pub struct Report {
    pub added: usize,
    pub skipped: usize,
}

/// `Key value` or `Key=value`, as ssh accepts both.
fn split(line: &str) -> Option<(String, String)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let at = line.find(|c: char| c.is_whitespace() || c == '=')?;
    let key = line[..at].to_ascii_lowercase();
    let value = line[at..].trim_start_matches(|c: char| c.is_whitespace() || c == '=');
    let value = value.trim().trim_matches('"');
    (!value.is_empty()).then(|| (key, value.to_string()))
}

pub fn parse(text: &str) -> Vec<Session> {
    let mut sessions: Vec<Session> = Vec::new();
    // Names of the current block; options apply to each of them.
    let mut current: Vec<usize> = Vec::new();
    for line in text.lines() {
        let Some((key, value)) = split(line) else {
            continue;
        };
        match key.as_str() {
            "host" => {
                current.clear();
                for name in value.split_whitespace() {
                    if name.contains(['*', '?', '!']) {
                        continue;
                    }
                    current.push(sessions.len());
                    sessions.push(Session {
                        name: name.to_string(),
                        folder: "ssh config".into(),
                        host: name.to_string(),
                        ..Default::default()
                    });
                }
            }
            "match" => current.clear(),
            _ => {
                for &i in &current {
                    let s = &mut sessions[i];
                    // ssh keeps the first value of an option.
                    match key.as_str() {
                        "hostname" if s.host == s.name => s.host = value.clone(),
                        "user" if s.user.is_empty() => s.user = value.clone(),
                        "port" if s.port == 22 => s.port = value.parse().unwrap_or(22),
                        "identityfile" if s.identity_file.is_empty() => {
                            s.identity_file = value.clone()
                        }
                        "proxyjump" if s.jump_host.is_empty() => s.jump_host = value.clone(),
                        "forwardx11" => s.x11 = value.eq_ignore_ascii_case("yes"),
                        "forwardx11trusted" => s.x11_trusted = value.eq_ignore_ascii_case("yes"),
                        _ => {}
                    }
                }
            }
        }
    }
    sessions
}

pub fn default_path() -> Option<std::path::PathBuf> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    Some(Path::new(&home).join(".ssh").join("config"))
}

pub fn import(store: &mut Store, path: &Path) -> Result<Report> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    let mut report = Report {
        added: 0,
        skipped: 0,
    };
    for session in parse(&text) {
        let known = store
            .sessions
            .iter()
            .any(|s| s.name == session.name && s.folder == session.folder);
        // The file is not trusted to hold a safe host name.
        if known || ssh::args(&session).is_err() {
            report.skipped += 1;
            continue;
        }
        if !store.folders.contains(&session.folder) {
            store.folders.push(session.folder.clone());
        }
        store.sessions.push(session);
        report.added += 1;
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
# comment
Host *
    ServerAliveInterval 30

Host web db
    HostName 10.0.0.5
    User admin
    Port=2222
    IdentityFile ~/.ssh/id_ed25519
    ProxyJump jump
    ForwardX11 yes

Host plain
Host evil
    HostName -oProxyCommand=calc
";

    #[test]
    fn hosts_are_read_and_patterns_skipped() {
        let sessions = parse(SAMPLE);
        let names: Vec<_> = sessions.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["web", "db", "plain", "evil"]);
        let web = &sessions[0];
        assert_eq!(
            (web.host.as_str(), web.user.as_str(), web.port),
            ("10.0.0.5", "admin", 2222)
        );
        assert_eq!(web.jump_host, "jump");
        assert!(web.x11);
        assert_eq!(sessions[2].host, "plain");
    }

    #[test]
    fn import_adds_once_and_rejects_unsafe_hosts() {
        let dir = std::env::temp_dir().join(format!("tabterm-sshconfig-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config");
        std::fs::write(&file, SAMPLE).unwrap();
        let mut store = Store::default();
        let first = import(&mut store, &file).unwrap();
        assert_eq!((first.added, first.skipped), (3, 1));
        let second = import(&mut store, &file).unwrap();
        assert_eq!((second.added, second.skipped), (0, 4));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
