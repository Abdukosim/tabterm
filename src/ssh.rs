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
        args.extend(["-J".into(), session.jump_host.clone()]);
    }
    if session.legacy_algorithms {
        // `+` appends to the defaults, modern algorithms stay preferred.
        for option in [
            "KexAlgorithms=+diffie-hellman-group14-sha1,diffie-hellman-group1-sha1",
            "HostKeyAlgorithms=+ssh-rsa",
            "PubkeyAcceptedAlgorithms=+ssh-rsa",
            "Ciphers=+aes128-cbc,aes256-cbc,3des-cbc",
        ] {
            args.extend(["-o".into(), option.into()]);
        }
    }
    args.extend(["--".into(), session.host.clone()]);
    Ok(args)
}

/// Arguments that start the SFTP subsystem instead of a shell.
pub fn sftp_args(session: &Session) -> Result<Vec<String>> {
    let mut args = args(session)?;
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
    fn host_comes_last_after_separator() {
        let s = parse_target("admin@sw1").unwrap();
        assert_eq!(args(&s).unwrap(), ["-p", "22", "-l", "admin", "--", "sw1"]);
    }
}
