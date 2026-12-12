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
        args.push(if session.x11_trusted { "-Y" } else { "-X" }.into());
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
    fn x11_flags_only_for_the_shell() {
        let mut s = parse_target("admin@sw1").unwrap();
        s.x11 = true;
        assert!(args(&s).unwrap().contains(&"-X".to_string()));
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
}
