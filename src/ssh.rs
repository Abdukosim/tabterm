//! Builds the command line for the system OpenSSH client.

use anyhow::{Result, bail};

use crate::config::Session;

/// Values that start with `-` would be read by `ssh` as options
/// (for example `-oProxyCommand=...`), so they are rejected.
fn check(what: &str, value: &str) -> Result<()> {
    if value.starts_with('-') || value.chars().any(|c| c.is_whitespace() || c.is_control()) {
        bail!("invalid {what}: {value:?}");
    }
    Ok(())
}

/// Old algorithms that servers of 2000-2015 still need:
/// (option, `ssh -Q` kind, algorithms).
const LEGACY: [(&str, &str, &str); 5] = [
    (
        "KexAlgorithms",
        "kex",
        "diffie-hellman-group-exchange-sha1,diffie-hellman-group14-sha1,diffie-hellman-group1-sha1",
    ),
    ("HostKeyAlgorithms", "key", "ssh-rsa,ssh-dss"),
    ("PubkeyAcceptedAlgorithms", "key", "ssh-rsa,ssh-dss"),
    (
        "Ciphers",
        "cipher",
        "aes128-cbc,aes192-cbc,aes256-cbc,3des-cbc",
    ),
    ("MACs", "mac", "hmac-sha1,hmac-md5"),
];

/// Newer OpenSSH versions dropped some of them; naming one that the local
/// `ssh` lacks would make it refuse to start, so only the known ones are used.
fn supported(kind: &str, wanted: &str) -> String {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<String, Option<Vec<String>>>>> = OnceLock::new();
    let mut cache = CACHE.get_or_init(Default::default).lock().unwrap();
    let known = cache.entry(kind.to_string()).or_insert_with(|| {
        let mut command = std::process::Command::new("ssh");
        command.args(["-Q", kind]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let output = command.output().ok().filter(|o| o.status.success())?;
        Some(
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .map(|l| l.trim().to_string())
                .collect(),
        )
    });
    wanted
        .split(',')
        .filter(|n| known.as_ref().is_none_or(|k| k.iter().any(|x| x == n)))
        .collect::<Vec<_>>()
        .join(",")
}

/// Whether the `xauth` program is on the PATH.
fn has_xauth() -> bool {
    use std::sync::OnceLock;
    static FOUND: OnceLock<bool> = OnceLock::new();
    *FOUND.get_or_init(|| {
        let names: &[&str] = if cfg!(windows) {
            &["xauth.exe"]
        } else {
            &["xauth"]
        };
        std::env::var_os("PATH").is_some_and(|path| {
            std::env::split_paths(&path).any(|dir| names.iter().any(|n| dir.join(n).is_file()))
        })
    })
}

/// Options that could run a program or read another file, which a pasted
/// session could abuse. Everything else is the user's own choice.
const FORBIDDEN: [&str; 12] = [
    "proxycommand",
    "localcommand",
    "permitlocalcommand",
    "knownhostscommand",
    "remotecommand",
    "include",
    "match",
    "proxyjump",
    "pkcs11provider",
    "securitykeyprovider",
    "xauthlocation",
    "sendenv",
];

/// Ready-made choices for the "Extra SSH options" box: label and the line.
pub const PRESETS: [(&str, &str); 9] = [
    (
        "Old key exchange (group1 / group14 SHA-1)",
        "KexAlgorithms=+diffie-hellman-group1-sha1,diffie-hellman-group14-sha1",
    ),
    ("Old host key (ssh-rsa)", "HostKeyAlgorithms=+ssh-rsa"),
    (
        "Old login key type (ssh-rsa)",
        "PubkeyAcceptedAlgorithms=+ssh-rsa",
    ),
    (
        "Old ciphers (CBC, 3DES)",
        "Ciphers=+aes128-cbc,aes192-cbc,aes256-cbc,3des-cbc",
    ),
    ("Old MACs (SHA-1)", "MACs=+hmac-sha1,hmac-sha1-96"),
    ("Compression", "Compression=yes"),
    ("IPv4 only", "AddressFamily=inet"),
    (
        "Password only (no key tries)",
        "PreferredAuthentications=password,keyboard-interactive",
    ),
    ("No key from the agent", "IdentitiesOnly=yes"),
];

/// Whether `line` is one of the lines of the options text.
pub fn has_line(text: &str, line: &str) -> bool {
    text.lines().any(|l| l.trim() == line)
}

/// Adds or removes one line of the options text.
pub fn set_line(text: &mut String, line: &str, on: bool) {
    let mut lines: Vec<&str> = text.lines().filter(|l| l.trim() != line).collect();
    if on {
        lines.push(line);
    }
    *text = lines.join("\n");
}

/// The lines of "Extra SSH options" as `Name=Value` arguments for `-o`.
pub fn extra_options(text: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.chars().any(char::is_control) {
            bail!("invalid SSH option: {line:?}");
        }
        let (name, value) = line
            .split_once(['=', ' ', '\t'])
            .map_or((line, ""), |(n, v)| {
                (n, v.trim_start_matches(['=', ' ', '\t']))
            });
        let ok = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric());
        if !ok || value.is_empty() {
            bail!("SSH option must look like Name=Value: {line:?}");
        }
        if FORBIDDEN.contains(&name.to_ascii_lowercase().as_str()) {
            bail!("the SSH option {name} is not allowed here");
        }
        out.push(format!("{name}={value}"));
    }
    Ok(out)
}

pub fn args(session: &Session) -> Result<Vec<String>> {
    if session.host.is_empty() {
        bail!("host name is empty");
    }
    check("host name", &session.host)?;
    check("user name", &session.user)?;
    check("jump host", &session.jump_host)?;

    let mut args = vec!["-p".to_string(), session.port.to_string()];
    if !session.user.is_empty() {
        args.extend(["-l".into(), session.user.clone()]);
    }
    if !session.identity_file.is_empty() {
        args.extend(["-i".into(), session.identity_file.clone()]);
    }
    if !session.jump_host.is_empty() {
        if !session.proxy_command.is_empty() {
            bail!("a jump host and a proxy cannot be used together");
        }
        args.extend(["-J".into(), session.jump_host.clone()]);
    }
    if !session.proxy_command.is_empty() {
        args.extend([
            "-o".into(),
            format!("ProxyCommand={}", session.proxy_command),
        ]);
    }
    if session.x11 {
        // Untrusted forwarding needs `xauth` to make a key, which Windows lacks;
        // without it `ssh -X` gives up on X11, so trusted is used there.
        let trusted = session.x11_trusted || (cfg!(windows) && !has_xauth());
        args.push(if trusted { "-Y" } else { "-X" }.into());
    }
    for option in extra_options(&session.ssh_options)? {
        args.extend(["-o".into(), option]);
    }
    if session.keepalive > 0 {
        args.extend([
            "-o".into(),
            format!("ServerAliveInterval={}", session.keepalive),
            "-o".into(),
            "ServerAliveCountMax=4".into(),
        ]);
    }
    if session.legacy_algorithms {
        // `+` appends to the defaults, modern algorithms stay preferred.
        for (option, kind, names) in LEGACY {
            let names = supported(kind, names);
            if !names.is_empty() {
                args.extend(["-o".into(), format!("{option}=+{names}")]);
            }
        }
    }
    args.extend(["--".into(), session.host.clone()]);
    Ok(args)
}

/// Arguments that start the SFTP subsystem instead of a shell.
pub fn sftp_args(session: &Session) -> Result<Vec<String>> {
    // `ssh` keeps the first value of an option, so no X11 flag may come before.
    let plain = Session {
        x11: false,
        x11_trusted: false,
        ..session.clone()
    };
    let mut args = args(&plain)?;
    let host = args.split_off(args.len() - 2);
    for option in [
        "ForwardAgent=no",
        "ForwardX11=no",
        "ClearAllForwardings=yes",
        "PermitLocalCommand=no",
    ] {
        args.extend(["-o".into(), option.into()]);
    }
    args.push("-s".into());
    args.extend(host);
    args.push("sftp".into());
    Ok(args)
}

/// Where OpenSSH keeps the program that serves the files, on common systems.
const SFTP_SERVERS: &[&str] = &[
    "/usr/lib/openssh/sftp-server",
    "/usr/libexec/openssh/sftp-server",
    "/usr/lib/ssh/sftp-server",
    "/usr/libexec/sftp-server",
    "/usr/lib/sftp-server",
];

/// Wraps a text in single quotes for a POSIX shell.
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// The command that runs the file server of the remote side as root. It reads
/// the sudo password from the first line of its input (so it never appears in
/// a command line), gives it to `sudo` through a one-line askpass helper, and
/// then the SFTP conversation goes on over the same input and output.
pub fn sudo_sftp_command(server: &str) -> String {
    let paths = if server.trim().is_empty() {
        SFTP_SERVERS.join(" ")
    } else {
        quote(server.trim())
    };
    let find = format!(
        "for s in {paths}; do [ -x \"$s\" ] && exec \"$s\"; done; \
         echo 'sftp-server was not found' >&2; exit 127"
    );
    let script = format!(
        "IFS= read -r p || exit 1; \
         a=$(mktemp) || exit 1; chmod 700 \"$a\"; \
         printf '#!/bin/sh\\nprintf \"%%s\\\\n\" \"$TABTERM_P\"\\n' > \"$a\"; \
         TABTERM_P=$p SUDO_ASKPASS=$a sudo -A sh -c {}; r=$?; rm -f \"$a\"; exit $r",
        quote(&find)
    );
    format!("sh -c {}", quote(&script))
}

/// Like `sftp_args`, but the file server runs through `sudo`.
pub fn sftp_sudo_args(session: &Session, server: &str) -> Result<Vec<String>> {
    let plain = Session {
        x11: false,
        x11_trusted: false,
        ..session.clone()
    };
    let mut args = args(&plain)?;
    let host = args.split_off(args.len() - 2);
    for option in [
        "ForwardAgent=no",
        "ForwardX11=no",
        "ClearAllForwardings=yes",
        "PermitLocalCommand=no",
        "RequestTTY=no",
    ] {
        args.extend(["-o".into(), option.into()]);
    }
    args.extend(host);
    args.push(sudo_sftp_command(server));
    Ok(args)
}

/// Parses `[user@]host[:port]`, with `[addr]:port` for IPv6.
pub fn parse_target(text: &str) -> Option<Session> {
    let text = text.trim();
    let (user, rest) = match text.rsplit_once('@') {
        Some((user, rest)) => (user, rest),
        None => ("", text),
    };
    let (host, port) = if let Some(inner) = rest.strip_prefix('[') {
        let (host, tail) = inner.split_once(']')?;
        match tail.strip_prefix(':') {
            Some(port) => (host, port.parse().ok()?),
            None if tail.is_empty() => (host, 22),
            None => return None,
        }
    } else if rest.matches(':').count() == 1 {
        let (host, port) = rest.split_once(':')?;
        (host, port.parse().ok()?)
    } else {
        (rest, 22)
    };
    if host.is_empty() || port == 0 {
        return None;
    }
    Some(Session {
        name: host.to_string(),
        host: host.to_string(),
        user: user.to_string(),
        port,
        ..Default::default()
    })
}

/// The file in which OpenSSH keeps the keys of the servers it has met.
pub fn known_hosts_path() -> String {
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_default();
    let sep = if cfg!(windows) { '\\' } else { '/' };
    format!("{home}{sep}.ssh{sep}known_hosts")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets() {
        let s = parse_target("root@10.0.0.1:2222").unwrap();
        assert_eq!(
            (s.user.as_str(), s.host.as_str(), s.port),
            ("root", "10.0.0.1", 2222)
        );
        assert_eq!(parse_target("fe80::1").unwrap().host, "fe80::1");
        assert_eq!(parse_target("[fe80::1]:23").unwrap().port, 23);
        assert!(parse_target("host:99999").is_none());
        assert!(parse_target("").is_none());
    }

    #[test]
    fn option_injection_is_rejected() {
        let mut s = parse_target("host").unwrap();
        s.host = "-oProxyCommand=calc".into();
        assert!(args(&s).is_err());
        s.host = "host".into();
        s.user = "-x".into();
        assert!(args(&s).is_err());
    }

    #[test]
    fn extra_options_are_checked() {
        let ok = extra_options(
            "# comment\nKexAlgorithms=+diffie-hellman-group1-sha1\nCompression yes\n",
        )
        .unwrap();
        assert_eq!(
            ok,
            [
                "KexAlgorithms=+diffie-hellman-group1-sha1",
                "Compression=yes"
            ]
        );
        assert!(extra_options("ProxyCommand=calc").is_err());
        assert!(extra_options("localcommand = calc").is_err());
        assert!(extra_options("Include=/etc/x").is_err());
        assert!(extra_options("Compression").is_err());
        assert!(extra_options("-oFoo=bar").is_err());
    }

    #[test]
    fn preset_lines_toggle() {
        let mut t = String::from("Compression=yes\nFoo=bar");
        assert!(has_line(&t, "Compression=yes"));
        set_line(&mut t, "Compression=yes", false);
        assert_eq!(t, "Foo=bar");
        set_line(&mut t, "AddressFamily=inet", true);
        assert_eq!(t, "Foo=bar\nAddressFamily=inet");
        for (_, line) in PRESETS {
            assert!(extra_options(line).is_ok(), "{line}");
        }
    }

    #[test]
    fn keepalive_is_added() {
        let mut s = parse_target("host").unwrap();
        assert!(
            !args(&s)
                .unwrap()
                .iter()
                .any(|a| a.starts_with("ServerAlive"))
        );
        s.keepalive = 30;
        assert!(
            args(&s)
                .unwrap()
                .contains(&"ServerAliveInterval=30".to_string())
        );
    }

    #[test]
    fn x11_flags_only_for_the_shell() {
        let mut s = parse_target("admin@sw1").unwrap();
        s.x11 = true;
        // Windows without `xauth` uses trusted forwarding, as -X would fail.
        let untrusted = if cfg!(windows) && !has_xauth() {
            "-Y"
        } else {
            "-X"
        };
        assert!(args(&s).unwrap().contains(&untrusted.to_string()));
        s.x11_trusted = true;
        let shell = args(&s).unwrap();
        assert!(shell.contains(&"-Y".to_string()) && !shell.contains(&"-X".to_string()));
        let sftp = sftp_args(&s).unwrap();
        assert!(!sftp.contains(&"-Y".to_string()));
        assert!(sftp.contains(&"ForwardX11=no".to_string()));
    }

    #[test]
    fn host_comes_last_after_separator() {
        let s = parse_target("admin@sw1").unwrap();
        assert_eq!(args(&s).unwrap(), ["-p", "22", "-l", "admin", "--", "sw1"]);
    }

    /// The root file server: the password goes to `sudo` through the helper, and
    /// what follows on the input reaches the server untouched.
    #[cfg(unix)]
    #[test]
    fn the_sudo_command_passes_the_password_and_then_the_stream() {
        use std::io::Write;
        use std::os::unix::fs::PermissionsExt;
        use std::process::{Command, Stdio};
        let dir = std::env::temp_dir().join(format!("tabterm-sudo-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = |name: &str, text: &str| {
            let path = dir.join(name);
            std::fs::write(&path, text).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        };
        // A `sudo -A` that asks the helper and checks the answer.
        script(
            "sudo",
            "#!/bin/sh\n[ \"$1\" = -A ] || exit 2\nshift\n\
             [ \"$($SUDO_ASKPASS)\" = 'pa ss$word' ] || { echo 'bad password' >&2; exit 1; }\n\
             exec \"$@\"\n",
        );
        let server = script("server", "#!/bin/sh\nread l\necho \"served:$l\"\n");
        let path = format!("{}:{}", dir.display(), std::env::var("PATH").unwrap());
        let run = |password: &str| {
            let mut child = Command::new("sh")
                .arg("-c")
                .arg(sudo_sftp_command(server.to_str().unwrap()))
                .env("PATH", &path)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(format!("{password}\nhello\n").as_bytes())
                .unwrap();
            child.wait_with_output().unwrap()
        };
        let good = run("pa ss$word");
        assert_eq!(String::from_utf8_lossy(&good.stdout), "served:hello\n");
        let bad = run("wrong");
        assert!(!bad.status.success());
        assert!(String::from_utf8_lossy(&bad.stderr).contains("bad password"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
