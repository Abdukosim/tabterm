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
    /// `x-server`: other places of the program, tried in order when
    /// `program` does not exist.
    pub alternatives: Vec<String>,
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
    /// Empty: adds a protocol (the usual plugin). `login-script`: answers the
    /// prompts after an SSH session has connected; see `docs/PLUGINS.md`.
    pub kind: String,
    /// `login-script`: what to ask for each time the session connects.
    pub fields: Vec<Field>,
    /// `login-script`: the prompts and the answers, in order.
    pub steps: Vec<StepDef>,
    /// `login-script`: seconds to wait for the whole script (default 60).
    pub timeout_secs: u64,
    /// `gateway`: texts the server prints when it ends the session (for
    /// example an idle timeout); the tab then connects again.
    pub reconnect_on: Vec<String>,
}

pub const LOGIN_SCRIPT: &str = "login-script";
pub const GATEWAY: &str = "gateway";
/// The X server for sessions that forward X11; see `src/xserver.rs`.
pub const X_SERVER: &str = "x-server";

/// A value asked for when a session with a login script connects.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Field {
    /// Lower case letters, digits and `_`; used as `{id}` in the steps.
    pub id: String,
    pub label: String,
    pub default: String,
    /// Hidden while typing. Never saved, never logged.
    pub secret: bool,
    /// `keepass-user` or `keepass-password`: filled from the KeePass entry
    /// chosen in the session, so nothing is typed or saved here.
    pub source: String,
    /// A list to choose from instead of free text; the first is the default.
    pub options: Vec<String>,
    /// Only used when another field has a value: `id=value`.
    pub when: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct StepDef {
    /// Text to wait for, in the output that follows the previous step.
    pub expect: String,
    /// What to send, then Enter. `{id}` is replaced by the value of a field.
    pub send: String,
    /// Milliseconds to wait before sending (default 200).
    pub delay_ms: Option<u64>,
    /// The prompt only counts when the output since the last step also has
    /// this text (`{id}` is filled in).
    pub require: String,
    /// Sent instead of `send` when the output does not have `require`.
    pub otherwise: String,
    /// Only when another field has a value: `id=value`.
    pub when: String,
    /// The prompt may not appear; skipped when the next one comes first.
    pub optional: bool,
}

#[derive(Clone, Debug)]
pub struct Plugin {
    pub manifest: Manifest,
    pub dir: PathBuf,
}

/// `text` with `{id}` replaced by the value of that field, in one pass so a
/// value that looks like `{id}` is not filled again.
fn fill(text: &str, fields: &[Field], values: &[zeroize::Zeroizing<String>]) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let close = rest[open..].find('}').map_or(rest.len(), |c| open + c);
        let name = &rest[open + 1..close];
        if let Some(i) = fields.iter().position(|f| f.id == name) {
            out.push_str(values.get(i).map_or("", |v| v.as_str()));
        } else if name == "otp" {
            // The one-time code is made when it is sent, from a secret that
            // plugins never see.
            out.push_str("{otp}");
        }
        rest = rest.get(close + 1..).unwrap_or("");
    }
    out.push_str(rest);
    out
}

/// Whether a condition like `mode=vault` holds; empty always holds.
fn holds(cond: &str, fields: &[Field], values: &[zeroize::Zeroizing<String>]) -> bool {
    let Some((id, want)) = cond.split_once('=') else {
        return true;
    };
    fields
        .iter()
        .position(|f| f.id == id.trim())
        .and_then(|i| values.get(i))
        .is_some_and(|v| v.as_str() == want.trim())
}

impl Plugin {
    /// Whether field `i` is used with these values.
    pub fn field_active(&self, i: usize, values: &[zeroize::Zeroizing<String>]) -> bool {
        self.manifest
            .fields
            .get(i)
            .is_none_or(|f| holds(&f.when, &self.manifest.fields, values))
    }

    pub fn label(&self) -> &str {
        if self.manifest.label.is_empty() {
            &self.manifest.protocol
        } else {
            &self.manifest.label
        }
    }

    pub fn command(&self) -> &Command {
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
        self.is_login_script() || self.is_gateway() || !self.command().program.is_empty()
    }

    pub fn is_login_script(&self) -> bool {
        self.manifest.kind == LOGIN_SCRIPT
    }

    /// A gateway: sessions go through a bastion with its own menu. The steps
    /// may use `{target}` (the host of the session), `{user}` and `{password}`.
    pub fn is_gateway(&self) -> bool {
        self.manifest.kind == GATEWAY
    }

    /// The X server for X11 forwarding (button, Options > X11).
    pub fn is_x_server(&self) -> bool {
        self.manifest.kind == X_SERVER
    }

    /// Whether it adds an entry to the protocol list of the session window.
    pub fn adds_protocol(&self) -> bool {
        !self.is_login_script() && !self.is_gateway() && !self.is_x_server() && self.supported()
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
    let mut manifest = manifest;
    if manifest.kind == GATEWAY {
        if !manifest.fields.is_empty() {
            bail!("a gateway has no `fields`: its steps use {{target}}, {{user}} and {{password}}");
        }
        let field = |id: &str, secret: bool| Field {
            id: id.into(),
            label: id.into(),
            secret,
            ..Field::default()
        };
        manifest.fields = vec![
            field("target", false),
            field("user", false),
            field("password", true),
        ];
    }
    check_script(&manifest)?;
    Ok(manifest)
}

fn check_script(m: &Manifest) -> Result<()> {
    if m.kind.is_empty() {
        if !m.fields.is_empty() || !m.steps.is_empty() {
            bail!("`fields` and `steps` belong to `kind = \"login-script\"` or `\"gateway\"`");
        }
        return Ok(());
    }
    if m.kind == X_SERVER {
        if !m.fields.is_empty() || !m.steps.is_empty() {
            bail!("an x-server plugin has no `fields` or `steps`");
        }
        return Ok(());
    }
    if m.kind != LOGIN_SCRIPT && m.kind != GATEWAY {
        bail!("unknown plugin kind `{}`", m.kind);
    }
    if m.fields.len() > 8 {
        bail!("at most 8 fields");
    }
    if m.steps.is_empty() || m.steps.len() > 16 {
        bail!("a login script needs 1-16 steps");
    }
    let mut ids: Vec<&str> = Vec::new();
    for f in &m.fields {
        let ok = !f.id.is_empty()
            && f.id.len() <= 24
            && f.id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        if !ok {
            bail!("field id `{}`: use a-z, 0-9 and _ (up to 24)", f.id);
        }
        if ids.contains(&f.id.as_str()) {
            bail!("field id `{}` is used twice", f.id);
        }
        ids.push(&f.id);
        if f.options.len() > 8 {
            bail!("field `{}`: at most 8 options", f.id);
        }
    }
    for cond in m
        .fields
        .iter()
        .map(|f| &f.when)
        .chain(m.steps.iter().map(|d| &d.when))
    {
        if cond.is_empty() {
            continue;
        }
        let known = cond
            .split_once('=')
            .is_some_and(|(id, _)| ids.contains(&id.trim()));
        if !known {
            bail!("`when = \"{cond}\"`: use `field_id=value` with an existing field");
        }
    }
    for (n, step) in m.steps.iter().enumerate() {
        let n = n + 1;
        if step.expect.trim().is_empty() || step.expect.chars().count() > 200 {
            bail!("step {n}: `expect` must have 1-200 characters");
        }
        if step.send.chars().count() > 200 || step.send.chars().any(char::is_control) {
            bail!("step {n}: `send` is too long or has control characters");
        }
        let mut rest = step.send.as_str();
        while let Some(open) = rest.find('{') {
            let Some(close) = rest[open..].find('}') else {
                bail!("step {n}: `{{` without `}}`");
            };
            let name = &rest[open + 1..open + close];
            if name == "otp" {
                // The code is made when it is sent: it must be all of `send`.
                if step.send != "{otp}" {
                    bail!("step {n}: `{{otp}}` must be the whole of `send`");
                }
            } else if !ids.contains(&name) {
                bail!("step {n}: `{{{name}}}` is not a field");
            }
            rest = &rest[open + close + 1..];
        }
        for (what, text) in [("require", &step.require), ("otherwise", &step.otherwise)] {
            let mut rest = text.as_str();
            if text.chars().count() > 200 || text.chars().any(char::is_control) {
                bail!("step {n}: `{what}` is too long or has control characters");
            }
            while let Some(open) = rest.find('{') {
                let Some(close) = rest[open..].find('}') else {
                    bail!("step {n}: `{{` without `}}`");
                };
                let name = &rest[open + 1..open + close];
                if !ids.contains(&name) {
                    bail!("step {n}: `{{{name}}}` is not a field");
                }
                rest = &rest[open + close + 1..];
            }
        }
        if step.delay_ms.is_some_and(|d| d > 5000) {
            bail!("step {n}: `delay_ms` is at most 5000");
        }
    }
    if m.timeout_secs > 600 {
        bail!("`timeout_secs` is at most 600");
    }
    Ok(())
}

impl Plugin {
    /// The script for one connection; `values` are in the order of the fields.
    pub fn script(
        &self,
        values: &[zeroize::Zeroizing<String>],
    ) -> Result<crate::script::LoginScript> {
        use crate::script::{LoginScript, Step};
        let m = &self.manifest;
        let mut steps = Vec::new();
        for def in &m.steps {
            if !holds(&def.when, &m.fields, values) {
                continue;
            }
            for (field, value) in m.fields.iter().zip(values) {
                if value.chars().any(char::is_control) {
                    bail!(
                        "{} has characters that are not allowed",
                        field.label_or_id()
                    );
                }
            }
            let send = fill(&def.send, &m.fields, values);
            let require = fill(&def.require, &m.fields, values);
            let otherwise = fill(&def.otherwise, &m.fields, values);
            let secret = def.send.contains("{otp}")
                || m.fields.iter().any(|f| {
                    (f.secret || f.source == "keepass-password")
                        && def.send.contains(&format!("{{{}}}", f.id))
                });
            steps.push(Step {
                expect: def.expect.clone(),
                secret,
                optional: def.optional,
                require,
                otherwise: zeroize::Zeroizing::new(otherwise),
                send: zeroize::Zeroizing::new(send),
                delay: std::time::Duration::from_millis(def.delay_ms.unwrap_or(200)),
            });
        }
        let timeout = if m.timeout_secs == 0 {
            60
        } else {
            m.timeout_secs
        };
        Ok(LoginScript::new(
            steps,
            std::time::Duration::from_secs(timeout),
        ))
    }
}

impl Field {
    pub fn label_or_id(&self) -> &str {
        if self.label.is_empty() {
            &self.id
        } else {
            &self.label
        }
    }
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
    if plugin.is_login_script() || plugin.is_x_server() {
        bail!("`{}` does not add a protocol", plugin.manifest.name);
    }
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
pub const BUNDLED: &[(&str, &str)] = &[("telnet", include_str!("../plugins/telnet/plugin.toml"))];

/// Plugins that come with tabterm and are put in place (and switched on)
/// once, at the first start of a version that has them.
pub const DEFAULTS: &[(&str, &str)] = &[(
    "x11-server",
    include_str!("../plugins/x11-server/plugin.toml"),
)];

/// Writes a default plugin unless its folder is there; true when it was written.
pub fn install_default(dir: &Path, protocol: &str) -> Result<bool> {
    let Some((_, text)) = DEFAULTS.iter().find(|(p, _)| *p == protocol) else {
        bail!("no default plugin `{protocol}`");
    };
    let target = dir.join(protocol);
    if target.join(MANIFEST).exists() {
        return Ok(false);
    }
    parse(text)?;
    std::fs::create_dir_all(&target)?;
    std::fs::write(target.join(MANIFEST), text)?;
    Ok(true)
}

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

    const SCRIPT: &str = r#"
name = "Bastion"
protocol = "bastion"
kind = "login-script"
[[fields]]
id = "ip"
[[fields]]
id = "pw"
secret = true
[[steps]]
expect = "select one:"
send = "{ip}"
[[steps]]
expect = "Password:"
send = "{pw}"
"#;

    #[test]
    fn login_script_fills_the_values() {
        let m = parse(SCRIPT).unwrap();
        let p = Plugin {
            manifest: m,
            dir: PathBuf::new(),
        };
        assert!(p.is_login_script() && !p.adds_protocol());
        let values = [
            zeroize::Zeroizing::new("10.1.1.1".to_string()),
            zeroize::Zeroizing::new("{ip}x".to_string()),
        ];
        let mut script = p.script(&values).unwrap();
        assert_eq!(
            script.feed(b"select one: ").unwrap().send.as_str(),
            "10.1.1.1"
        );
        assert_eq!(script.feed(b"Password: ").unwrap().send.as_str(), "{ip}x");
    }

    #[test]
    fn login_script_is_checked() {
        let unknown = SCRIPT.replace("{pw}", "{nope}");
        assert!(parse(&unknown).is_err());
        let early = SCRIPT.replace("login-script", "other");
        assert!(parse(&early).is_err());
        assert!(parse(&SCRIPT.replace("id = \"pw\"", "id = \"ip\"")).is_err());
    }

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
    fn a_gateway_may_send_the_one_time_code() {
        let text = r#"
name = "Bastion"
protocol = "bastion"
label = "Bastion"
kind = "gateway"
reconnect_on = ["(Session Timeout)"]

[[steps]]
expect = "Enter token"
send = "{otp}"
optional = true

[[steps]]
expect = "select one:"
send = "{target}"
"#;
        let m = parse(text).unwrap();
        assert_eq!(m.reconnect_on, ["(Session Timeout)"]);
        // The code is the whole answer, never part of a longer text.
        assert!(parse(&text.replace("send = \"{otp}\"", "send = \"x{otp}\"")).is_err());
        let plugin = Plugin {
            manifest: m,
            dir: PathBuf::from("/p"),
        };
        let values = vec![
            zeroize::Zeroizing::new("host".to_string()),
            zeroize::Zeroizing::new("u".to_string()),
            zeroize::Zeroizing::new("p".to_string()),
        ];
        let mut script = plugin.script(&values).unwrap();
        let step = script.feed(b"Enter token:").unwrap();
        assert_eq!(step.send.as_str(), "{otp}");
        assert!(step.secret);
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
