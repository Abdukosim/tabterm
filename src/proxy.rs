//! Connecting through a proxy server.
//!
//! `ssh` runs tabterm again as its `ProxyCommand`. The helper opens the
//! connection to the proxy, asks it for a tunnel to the real server and then
//! passes bytes between `ssh` (standard input and output) and the proxy.
//! Only HTTP CONNECT, SOCKS 5 and SOCKS 4/4a are offered, so a saved or
//! imported configuration cannot make tabterm run an arbitrary command.

use std::io::{Read, Write};
use std::net::{IpAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use base64::Engine;
use zeroize::Zeroizing;

use crate::config::Session;
use crate::settings::{Proxy, ProxyKind};

/// First argument of the helper process.
pub const HELPER_FLAG: &str = "--tabterm-proxy";

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);

fn plain(what: &str, value: &str) -> Result<()> {
    let ok = !value.is_empty()
        && !value.starts_with('-')
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'));
    if !ok {
        bail!("invalid proxy {what}: {value:?}");
    }
    Ok(())
}

/// Quotes one word for the shell that `ssh` uses for `ProxyCommand`.
fn quote(word: &str) -> String {
    if cfg!(windows) {
        format!("\"{}\"", word.replace('"', ""))
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

/// The `ProxyCommand` value that sends `ssh` through `proxy`.
pub fn command(proxy: &Proxy) -> Result<String> {
    plain("host", &proxy.host)?;
    if proxy.port == 0 {
        bail!("invalid proxy port");
    }
    if !proxy.user.is_empty() {
        let ok = !proxy.user.starts_with('-')
            && proxy
                .user
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '@'));
        if !ok {
            bail!("the proxy user name may only have letters, digits and . - _ @");
        }
    }
    let exe = std::env::current_exe().context("cannot find tabterm itself")?;
    let user = if proxy.user.is_empty() {
        "-"
    } else {
        &proxy.user
    };
    Ok(format!(
        "{} {HELPER_FLAG} {} {} {} {} %h %p",
        quote(&exe.to_string_lossy()),
        proxy
            .kinds()
            .iter()
            .map(|k| k.word())
            .collect::<Vec<_>>()
            .join(","),
        proxy.host,
        proxy.port,
        user
    ))
}

/// Resolves the session's proxy name.
pub fn find<'a>(proxies: &'a [Proxy], session: &Session) -> Result<Option<&'a Proxy>> {
    if session.proxy.is_empty() {
        return Ok(None);
    }
    match proxies.iter().find(|p| p.name == session.proxy) {
        Some(proxy) => Ok(Some(proxy)),
        None => bail!(
            "The proxy \"{}\" of this session does not exist. Choose another one in the \
             session properties.",
            session.proxy
        ),
    }
}

fn http_connect<S: Read + Write>(
    s: &mut S,
    host: &str,
    port: u16,
    auth: Option<(&str, &str)>,
) -> Result<()> {
    let target = if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    let mut request = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n");
    if let Some((user, password)) = auth {
        let token = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{password}"));
        request += &format!("Proxy-Authorization: Basic {token}\r\n");
    }
    request += "\r\n";
    s.write_all(request.as_bytes())?;

    // Byte by byte: whatever follows the headers belongs to the tunnel.
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() > 16 * 1024 {
            bail!("the proxy answered with too much text");
        }
        if s.read(&mut byte)? == 0 {
            bail!("the proxy closed the connection");
        }
        head.push(byte[0]);
    }
    let text = String::from_utf8_lossy(&head);
    let line = text.lines().next().unwrap_or("");
    let status = line.split_whitespace().nth(1).unwrap_or("");
    if !status.starts_with('2') {
        bail!("the proxy refused the connection: {line}");
    }
    Ok(())
}

fn socks5<S: Read + Write>(
    s: &mut S,
    host: &str,
    port: u16,
    auth: Option<(&str, &str)>,
) -> Result<()> {
    s.write_all(if auth.is_some() {
        &[5, 2, 0, 2][..]
    } else {
        &[5, 1, 0][..]
    })?;
    let mut reply = [0u8; 2];
    s.read_exact(&mut reply)?;
    if reply[0] != 5 {
        bail!("this is not a SOCKS 5 proxy");
    }
    match reply[1] {
        0 => {}
        2 => {
            let Some((user, password)) = auth else {
                bail!("the proxy wants a user name and password");
            };
            if user.len() > 255 || password.len() > 255 {
                bail!("the proxy user name or password is too long");
            }
            let mut message = vec![1, user.len() as u8];
            message.extend(user.as_bytes());
            message.push(password.len() as u8);
            message.extend(password.as_bytes());
            s.write_all(&message)?;
            let mut answer = [0u8; 2];
            s.read_exact(&mut answer)?;
            if answer[1] != 0 {
                bail!("the proxy refused the user name or password");
            }
        }
        0xff => bail!("the proxy accepts none of the login methods"),
        other => bail!("the proxy chose an unknown login method ({other})"),
    }

    let mut message = vec![5, 1, 0];
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => {
            message.push(1);
            message.extend(ip.octets());
        }
        Ok(IpAddr::V6(ip)) => {
            message.push(4);
            message.extend(ip.octets());
        }
        Err(_) => {
            if host.len() > 255 {
                bail!("the host name is too long");
            }
            message.push(3);
            message.push(host.len() as u8);
            message.extend(host.as_bytes());
        }
    }
    message.extend(port.to_be_bytes());
    s.write_all(&message)?;

    let mut head = [0u8; 4];
    s.read_exact(&mut head)?;
    if head[1] != 0 {
        let why = match head[1] {
            1 => "general failure",
            2 => "not allowed by the proxy rules",
            3 => "network unreachable",
            4 => "host unreachable",
            5 => "connection refused",
            6 => "TTL expired",
            7 => "command not supported",
            8 => "address type not supported",
            _ => "unknown error",
        };
        bail!("the proxy could not connect: {why}");
    }
    let rest = match head[3] {
        1 => 4,
        4 => 16,
        3 => {
            let mut len = [0u8; 1];
            s.read_exact(&mut len)?;
            usize::from(len[0])
        }
        _ => bail!("the proxy sent an unknown address type"),
    };
    let mut skip = vec![0u8; rest + 2];
    s.read_exact(&mut skip)?;
    Ok(())
}

fn socks4<S: Read + Write>(s: &mut S, host: &str, port: u16, user: &str) -> Result<()> {
    let mut message = vec![4, 1];
    message.extend(port.to_be_bytes());
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => message.extend(ip.octets()),
        Ok(IpAddr::V6(_)) => bail!("SOCKS 4 cannot reach an IPv6 address"),
        // SOCKS 4a: 0.0.0.1 tells the proxy to look the name up.
        Err(_) => message.extend([0, 0, 0, 1]),
    }
    message.extend(user.as_bytes());
    message.push(0);
    if host.parse::<IpAddr>().is_err() {
        message.extend(host.as_bytes());
        message.push(0);
    }
    s.write_all(&message)?;
    let mut reply = [0u8; 8];
    s.read_exact(&mut reply)?;
    if reply[1] != 0x5a {
        bail!("the proxy refused the connection (code {:#x})", reply[1]);
    }
    Ok(())
}

/// Asks an already connected proxy for a tunnel to `host:port`.
pub fn handshake<S: Read + Write>(
    s: &mut S,
    kind: ProxyKind,
    host: &str,
    port: u16,
    user: &str,
    password: &str,
) -> Result<()> {
    let auth = (!user.is_empty()).then_some((user, password));
    match kind {
        ProxyKind::Http => http_connect(s, host, port, auth),
        ProxyKind::Socks5 => socks5(s, host, port, auth),
        ProxyKind::Socks4 => socks4(s, host, port, user),
    }
}

/// The helper process: `<flag> kind proxy-host proxy-port user host port`.
/// Returns the exit code.
pub fn run_helper(args: &[String]) -> i32 {
    match helper(args) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("tabterm proxy: {e:#}");
            1
        }
    }
}

fn helper(args: &[String]) -> Result<()> {
    let [kind, proxy_host, proxy_port, user, host, port] = args else {
        bail!("wrong arguments");
    };
    let kinds = kind
        .split(',')
        .map(|k| ProxyKind::parse(k).context("unknown proxy type"))
        .collect::<Result<Vec<_>>>()?;
    let proxy_port: u16 = proxy_port.parse().context("bad proxy port")?;
    let port: u16 = port.parse().context("bad port")?;
    let user = if user == "-" { "" } else { user.as_str() };
    let password = if user.is_empty() {
        Zeroizing::default()
    } else {
        crate::offer::fetch_proxy_password().unwrap_or_default()
    };

    let address = (proxy_host.as_str(), proxy_port)
        .to_socket_addrs()
        .with_context(|| format!("cannot find the proxy {proxy_host}"))?
        .next()
        .context("the proxy has no address")?;
    // Each protocol gets its own connection: the first one that works wins.
    let mut failures = Vec::new();
    let mut tunnel = None;
    for kind in &kinds {
        let mut stream = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT)
            .with_context(|| format!("cannot reach the proxy {proxy_host}:{proxy_port}"))?;
        stream.set_nodelay(true).ok();
        stream.set_read_timeout(Some(CONNECT_TIMEOUT))?;
        stream.set_write_timeout(Some(CONNECT_TIMEOUT))?;
        match handshake(&mut stream, *kind, host, port, user, &password) {
            Ok(()) => {
                tunnel = Some(stream);
                break;
            }
            Err(e) => failures.push(format!("{}: {e:#}", kind.short())),
        }
    }
    let Some(mut stream) = tunnel else {
        bail!("{}", failures.join("; "));
    };
    stream.set_read_timeout(None)?;
    stream.set_write_timeout(None)?;

    let mut upstream = stream.try_clone()?;
    let writer = std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut upstream);
        let _ = upstream.shutdown(std::net::Shutdown::Write);
    });
    // Standard output is line buffered: flush after every chunk of the tunnel.
    let mut out = std::io::stdout().lock();
    let mut buffer = [0u8; 16 * 1024];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if out
                    .write_all(&buffer[..n])
                    .and_then(|()| out.flush())
                    .is_err()
                {
                    break;
                }
            }
        }
    }
    // `ssh` is finished when the server side closes.
    drop(writer);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// Runs `serve` against one connection and returns what the client did.
    fn fake(serve: impl FnOnce(TcpStream) + Send + 'static) -> TcpStream {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || serve(listener.accept().unwrap().0));
        TcpStream::connect(addr).unwrap()
    }

    #[test]
    fn http_connect_with_login() {
        let mut client = fake(|mut s| {
            let mut got = Vec::new();
            let mut b = [0u8; 1];
            while !got.ends_with(b"\r\n\r\n") {
                s.read_exact(&mut b).unwrap();
                got.push(b[0]);
            }
            let text = String::from_utf8(got).unwrap();
            assert!(text.starts_with("CONNECT srv.example:22 HTTP/1.1\r\n"));
            // "bob:pw" in base64.
            assert!(text.contains("Proxy-Authorization: Basic Ym9iOnB3\r\n"));
            s.write_all(b"HTTP/1.1 200 Connection established\r\nX: y\r\n\r\nSSH-2.0-x")
                .unwrap();
        });
        handshake(&mut client, ProxyKind::Http, "srv.example", 22, "bob", "pw").unwrap();
        // The first bytes of the tunnel were not eaten.
        let mut banner = [0u8; 9];
        client.read_exact(&mut banner).unwrap();
        assert_eq!(&banner, b"SSH-2.0-x");
    }

    #[test]
    fn http_refusal_is_an_error() {
        let mut client = fake(|mut s| {
            let mut b = [0u8; 64];
            let _ = s.read(&mut b);
            s.write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n")
                .unwrap();
        });
        let e = handshake(&mut client, ProxyKind::Http, "h", 22, "", "").unwrap_err();
        assert!(format!("{e}").contains("407"));
    }

    #[test]
    fn socks5_with_password() {
        let mut client = fake(|mut s| {
            let mut hello = [0u8; 4];
            s.read_exact(&mut hello).unwrap();
            assert_eq!(hello, [5, 2, 0, 2]);
            s.write_all(&[5, 2]).unwrap();
            let mut auth = [0u8; 8];
            s.read_exact(&mut auth).unwrap();
            assert_eq!(&auth, &[1, 3, b'b', b'o', b'b', 2, b'p', b'w']);
            s.write_all(&[1, 0]).unwrap();
            let mut request = [0u8; 4 + 1 + 3 + 2];
            s.read_exact(&mut request).unwrap();
            assert_eq!(&request[..5], &[5, 1, 0, 3, 3]);
            assert_eq!(&request[5..8], b"srv");
            assert_eq!(&request[8..], &22u16.to_be_bytes());
            s.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).unwrap();
        });
        handshake(&mut client, ProxyKind::Socks5, "srv", 22, "bob", "pw").unwrap();
    }

    #[test]
    fn socks5_failure_is_reported() {
        let mut client = fake(|mut s| {
            let mut b = [0u8; 3];
            s.read_exact(&mut b).unwrap();
            s.write_all(&[5, 0]).unwrap();
            let mut request = [0u8; 10];
            s.read_exact(&mut request).unwrap();
            s.write_all(&[5, 5, 0, 1, 0, 0, 0, 0, 0, 0]).unwrap();
        });
        let e = handshake(&mut client, ProxyKind::Socks5, "10.0.0.1", 22, "", "").unwrap_err();
        assert!(format!("{e}").contains("refused"));
    }

    #[test]
    fn socks4a_sends_the_name() {
        let mut client = fake(|mut s| {
            let mut head = [0u8; 8];
            s.read_exact(&mut head).unwrap();
            assert_eq!(head, [4, 1, 0, 22, 0, 0, 0, 1]);
            let mut rest = [0u8; 1 + 3 + 1];
            s.read_exact(&mut rest).unwrap();
            assert_eq!(&rest, b"\0srv\0");
            s.write_all(&[0, 0x5a, 0, 0, 0, 0, 0, 0]).unwrap();
        });
        handshake(&mut client, ProxyKind::Socks4, "srv", 22, "", "").unwrap();
    }

    #[test]
    fn command_is_built_only_from_safe_parts() {
        let proxy = Proxy {
            name: "p".into(),
            host: "proxy.example".into(),
            port: 3128,
            ..Default::default()
        };
        let text = command(&proxy).unwrap();
        assert!(text.contains("--tabterm-proxy http proxy.example 3128 - %h %p"));
        for bad in ["-oFoo", "a b", "x;calc", "a'b", ""] {
            let evil = Proxy {
                host: bad.into(),
                ..proxy.clone()
            };
            assert!(command(&evil).is_err(), "{bad}");
        }
        let evil = Proxy {
            user: "a;b".into(),
            ..proxy
        };
        assert!(command(&evil).is_err());
    }
}
