//! Plugins add protocols (RDP, Telnet, ...) by starting a program.
//!
//! A plugin is a folder with a `plugin.toml`; see `docs/PLUGINS.md`.
//! It never runs code inside tabterm: a session of the plugin's protocol opens
//! a tab that runs the program named in the manifest, with the host, port and
//! user put into its arguments one by one (no shell, so nothing is parsed).

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use crate::config::Session;

const MANIFEST: &str = "plugin.toml";
const MAX_FILES: usize = 20;
const MAX_BYTES: u64 = 5 * 1024 * 1024;

/// The program for one operating system.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Command {
    pub program: String,
    pub args: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Manifest {
    pub name: String,
    pub description: String,
    pub version: String,
    pub author: String,
    /// Short id kept in sessions: lower case letters, digits, `-` and `_`.
    pub protocol: String,
    /// Name in the protocol list, for example "RDP".
    pub label: String,
    pub default_port: u16,
    pub linux: Command,
    pub macos: Command,
    pub windows: Command,
    /// For any system that has no table of its own.
    pub default: Command,
}

#[derive(Clone, Debug)]
pub struct Plugin {
    pub manifest: Manifest,
    pub dir: PathBuf,
}

impl Plugin {
    pub fn label(&self) -> &str {
        if self.manifest.label.is_empty() {
            &self.manifest.protocol
        } else {
            &self.manifest.label
        }
    }

    fn command(&self) -> &Command {
        let own = if cfg!(windows) {
            &self.manifest.windows
        } else if cfg!(target_os = "macos") {
            &self.manifest.macos
        } else {
            &self.manifest.linux
        };
        if own.program.is_empty() {
            &self.manifest.default
        } else {
            own
        }
    }

    /// Whether it can run on this system.
    pub fn supported(&self) -> bool {
        !self.command().program.is_empty()
    }
}

/// Folder of the plugins, beside the sessions file.
pub fn dir_of(sessions: &Path) -> PathBuf {
    sessions.with_file_name("plugins")
}

fn valid_protocol(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 32
        && id != "ssh"
        && id != "serial"
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

pub fn parse(text: &str) -> Result<Manifest> {
    let manifest: Manifest = toml::from_str(text).context("plugin.toml is not valid")?;
    if manifest.name.trim().is_empty() {
        bail!("the plugin needs a name");
    }
    if !valid_protocol(&manifest.protocol) {
        bail!(
            "protocol must be 1-32 characters: a-z, 0-9, - and _ \
             (and not `ssh` or `serial`)"
        );
    }
    Ok(manifest)
}

/// Reads every plugin folder; broken ones are returned as messages.
pub fn load(dir: &Path) -> (Vec<Plugin>, Vec<String>) {
    let mut plugins: Vec<Plugin> = Vec::new();
    let mut problems = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (plugins, problems);
    };
    let mut folders: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join(MANIFEST).is_file())
        .collect();
    folders.sort();
    for folder in folders {
        let shown = folder
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let manifest = std::fs::read_to_string(folder.join(MANIFEST))
            .map_err(anyhow::Error::from)
            .and_then(|text| parse(&text));
        match manifest {
            Ok(manifest)
                if plugins
                    .iter()
                    .any(|p| p.manifest.protocol == manifest.protocol) =>
            {
                problems.push(format!(
                    "{shown}: protocol `{}` is already used",
                    manifest.protocol
                ))
            }
            Ok(manifest) => plugins.push(Plugin {
                manifest,
                dir: folder,
            }),
            Err(e) => problems.push(format!("{shown}: {e:#}")),
        }
    }
    (plugins, problems)
}

/// A value that goes into the arguments of a program.
pub fn check_value(what: &str, value: &str) -> Result<()> {
    if value.starts_with(['-', '/']) || value.chars().any(|c| c.is_control() || c == ' ') {
        bail!("{what} has characters that are not allowed");
    }
    Ok(())
}

/// The program and arguments for a session of this plugin.
pub fn command_for(plugin: &Plugin, session: &Session) -> Result<(String, Vec<String>)> {
    let command = plugin.command();
    if command.program.is_empty() {
        bail!(
            "plugin `{}` does not support this system",
            plugin.manifest.name
        );
    }
    if session.host.is_empty() {
        bail!("host name is empty");
    }
    check_value("host name", &session.host)?;
    check_value("user name", &session.user)?;
    let port = if session.port == 0 {
        plugin.manifest.default_port
    } else {
        session.port
    };
    let dir = plugin.dir.display().to_string();
    let fill = |text: &str| {
        text.replace("{host}", &session.host)
            .replace("{port}", &port.to_string())
            .replace("{user}", &session.user)
            .replace("{name}", &session.name)
            .replace("{dir}", &dir)
    };
    let mut args = Vec::new();
    for arg in &command.args {
        // An argument that names the user is left out when there is none.
        if arg.contains("{user}") && session.user.is_empty() {
            continue;
        }
        args.push(fill(arg));
    }
    Ok((fill(&command.program), args))
}

/// Copies a plugin folder (or a lone `plugin.toml`) into `plugins`.
/// Returns the name of the plugin.
pub fn install(dir: &Path, source: &Path) -> Result<String> {
    let (folder, manifest_path) = if source.is_dir() {
        (Some(source), source.join(MANIFEST))
    } else {
        (None, source.to_path_buf())
    };
    let text = std::fs::read_to_string(&manifest_path)
        .with_context(|| format!("cannot read {}", manifest_path.display()))?;
    let manifest = parse(&text)?;
    let target = dir.join(&manifest.protocol);
    std::fs::create_dir_all(&target)?;
    std::fs::write(target.join(MANIFEST), text)?;
    if let Some(folder) = folder {
        let (mut count, mut bytes) = (0, 0);
        for entry in std::fs::read_dir(folder)?.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            // Plain files only; no links, no sub folders.
            let meta = std::fs::symlink_metadata(&path)?;
            if !meta.is_file() || name == MANIFEST {
                continue;
            }
            count += 1;
            bytes += meta.len();
            if count > MAX_FILES || bytes > MAX_BYTES {
                let _ = std::fs::remove_dir_all(&target);
                bail!("a plugin may have up to {MAX_FILES} files and 5 MB");
            }
            std::fs::copy(&path, target.join(&name))?;
        }
    }
    Ok(manifest.name)
}

pub fn remove(dir: &Path, protocol: &str) {
    if valid_protocol(protocol) {
        let _ = std::fs::remove_dir_all(dir.join(protocol));
    }
}

/// Plugins shipped inside the program, offered as examples.
pub const BUNDLED: &[(&str, &str)] = &[
    ("rdp", include_str!("../plugins/rdp/plugin.toml")),
    ("telnet", include_str!("../plugins/telnet/plugin.toml")),
];

pub fn install_bundled(dir: &Path) -> Result<usize> {
    let mut count = 0;
    for (protocol, text) in BUNDLED {
        let target = dir.join(protocol);
        if target.join(MANIFEST).exists() {
            continue;
        }
        parse(text)?;
        std::fs::create_dir_all(&target)?;
        std::fs::write(target.join(MANIFEST), text)?;
        count += 1;
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
name = "Test"
protocol = "test"
default_port = 1234
[default]
program = "tool"
args = ["-h", "{host}", "-p", "{port}", "--user={user}"]
"#;

    fn plugin() -> Plugin {
        Plugin {
            manifest: parse(SAMPLE).unwrap(),
            dir: PathBuf::from("/p"),
        }
    }

    #[test]
    fn manifests_are_checked() {
        assert!(parse(SAMPLE).is_ok());
        assert!(parse("protocol = \"x\"").is_err());
        assert!(parse("name = \"a\"\nprotocol = \"ssh\"").is_err());
        assert!(parse("name = \"a\"\nprotocol = \"A b\"").is_err());
        for (_, text) in BUNDLED {
            assert!(parse(text).is_ok());
        }
    }

    #[test]
    fn arguments_are_filled_one_by_one() {
        let mut s = Session {
            host: "10.0.0.1".into(),
            port: 0,
            ..Default::default()
        };
        let (program, args) = command_for(&plugin(), &s).unwrap();
        assert_eq!(program, "tool");
        assert_eq!(args, ["-h", "10.0.0.1", "-p", "1234"]);
        s.user = "bob".into();
        s.port = 99;
        let (_, args) = command_for(&plugin(), &s).unwrap();
        assert_eq!(args.last().unwrap(), "--user=bob");
        assert_eq!(args[3], "99");
        for bad in ["-oEvil", "/x", "a b", "a\nb"] {
            s.host = bad.into();
            assert!(command_for(&plugin(), &s).is_err());
        }
    }

    #[test]
    fn install_copies_and_loads() {
        let base = std::env::temp_dir().join(format!("tabterm-plugin-{}", std::process::id()));
        let src = base.join("src");
        let dir = base.join("plugins");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("plugin.toml"), SAMPLE).unwrap();
        std::fs::write(src.join("run.sh"), "#!/bin/sh\n").unwrap();
        assert_eq!(install(&dir, &src).unwrap(), "Test");
        assert!(dir.join("test/run.sh").is_file());
        let (plugins, problems) = load(&dir);
        assert_eq!((plugins.len(), problems.len()), (1, 0));
        assert_eq!(install_bundled(&dir).unwrap(), BUNDLED.len());
        assert_eq!(load(&dir).0.len(), 1 + BUNDLED.len());
        remove(&dir, "test");
        assert!(!dir.join("test").exists());
        let _ = std::fs::remove_dir_all(&base);
    }
}
