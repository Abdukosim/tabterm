//! Looks for a newer release on GitHub.
//!
//! It asks the public releases API once at start (and when the user presses
//! "Check now"), using the system `curl` that Windows 10+ and most Linux
//! systems have. Nothing is sent but the request itself, and nothing is
//! downloaded or installed: the user is only told and can open the page.

use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, channel};

use serde::Deserialize;

const REPO: &str = "Abdukosim/tabterm";
/// Release pages are only opened under this address.
const PAGE_PREFIX: &str = "https://github.com/Abdukosim/tabterm/";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub url: String,
}

#[derive(Deserialize)]
struct Api {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

/// `1.2.3` from `v1.2.3`; anything else is not a version.
fn numbers(text: &str) -> Option<[u64; 3]> {
    let text = text.trim().trim_start_matches(['v', 'V']);
    let mut parts = text.splitn(3, '.');
    let mut out = [0u64; 3];
    for slot in &mut out {
        let part = parts.next()?;
        // `1.2.3-rc1` counts as 1.2.3.
        let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
        *slot = digits.parse().ok()?;
    }
    Some(out)
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    matches!((numbers(latest), numbers(current)), (Some(a), Some(b)) if a > b)
}

/// The newer release in the answer of the API, if there is one.
pub fn parse(json: &str, current: &str) -> Result<Option<Release>, String> {
    let api: Api = serde_json::from_str(json).map_err(|_| "unexpected answer".to_string())?;
    if api.draft || api.prerelease || !is_newer(&api.tag_name, current) {
        return Ok(None);
    }
    let url = if api.html_url.starts_with(PAGE_PREFIX) {
        api.html_url
    } else {
        format!("{PAGE_PREFIX}releases/latest")
    };
    Ok(Some(Release {
        version: api.tag_name.trim_start_matches(['v', 'V']).to_string(),
        url,
    }))
}

fn fetch() -> Result<String, String> {
    let mut command = Command::new("curl");
    command
        .args([
            "--silent",
            "--fail",
            "--location",
            "--max-time",
            "15",
            "--proto",
            "=https",
            "--user-agent",
            concat!("tabterm/", env!("CARGO_PKG_VERSION")),
            "--header",
            "Accept: application/vnd.github+json",
        ])
        .arg(format!(
            "https://api.github.com/repos/{REPO}/releases/latest"
        ))
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let output = command
        .output()
        .map_err(|_| "curl is not installed".to_string())?;
    if !output.status.success() {
        return Err("no release information (offline, or none published)".into());
    }
    String::from_utf8(output.stdout).map_err(|_| "unexpected answer".into())
}

/// Checks in the background; the answer arrives on the channel.
pub fn check(ctx: eframe::egui::Context) -> Receiver<Result<Option<Release>, String>> {
    let (send, receive) = channel();
    std::thread::spawn(move || {
        let result = fetch().and_then(|json| parse(&json, env!("CARGO_PKG_VERSION")));
        let _ = send.send(result);
        ctx.request_repaint();
    });
    receive
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        assert!(is_newer("v0.4.0", "0.3.1"));
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(!is_newer("0.3.1", "0.3.1"));
        assert!(!is_newer("v0.3.0", "0.3.1"));
        assert!(!is_newer("nightly", "0.3.1"));
    }

    #[test]
    fn answers_are_checked() {
        let json = |tag: &str, url: &str, extra: &str| {
            format!(r#"{{"tag_name":"{tag}","html_url":"{url}"{extra}}}"#)
        };
        let good = "https://github.com/Abdukosim/tabterm/releases/tag/v9.0.0";
        let r = parse(&json("v9.0.0", good, ""), "0.3.1").unwrap().unwrap();
        assert_eq!((r.version.as_str(), r.url.as_str()), ("9.0.0", good));
        assert_eq!(parse(&json("v0.1.0", good, ""), "0.3.1").unwrap(), None);
        assert_eq!(
            parse(&json("v9.0.0", good, r#","prerelease":true"#), "0.3.1").unwrap(),
            None
        );
        // A link to another site is replaced by the project's own page.
        let r = parse(&json("v9.0.0", "https://evil.example/x", ""), "0.3.1")
            .unwrap()
            .unwrap();
        assert!(r.url.starts_with(PAGE_PREFIX));
        assert!(parse("<html>", "0.3.1").is_err());
    }
}
