//! Gets the X server when it is first needed, so that the packages of tabterm
//! stay small: the latest 64-bit VcXsrv installer from its own release page,
//! installed by itself (`/S`). Windows asks once for permission, as for any
//! program installed into Program Files.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

use serde::Deserialize;

const API: &str = "https://api.github.com/repos/marchaesen/vcxsrv/releases/latest";
/// Downloads are taken only from the project's own release files.
const ASSET_PREFIX: &str = "https://github.com/marchaesen/vcxsrv/releases/download/";
pub const PAGE: &str = "https://github.com/marchaesen/vcxsrv/releases/latest";

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Idle,
    /// Asking which file is the latest.
    Looking,
    Downloading {
        got: u64,
        total: u64,
    },
    /// The installer runs (Windows asks for permission first).
    Installing,
    Done(PathBuf),
    Failed(String),
}

static STATE: Mutex<State> = Mutex::new(State::Idle);

fn set(state: State) {
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = state;
}

pub fn state() -> State {
    STATE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Back to the start, after a result was shown.
pub fn reset() {
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if matches!(*guard, State::Done(_) | State::Failed(_)) {
        *guard = State::Idle;
    }
}

pub fn busy() -> bool {
    matches!(
        state(),
        State::Looking | State::Downloading { .. } | State::Installing
    )
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize, Debug, PartialEq)]
struct Asset {
    name: String,
    size: u64,
    browser_download_url: String,
}

/// The 64-bit installer of a release, if it has one from the right place.
fn installer(json: &str) -> Result<(String, Asset), String> {
    let release: Release =
        serde_json::from_str(json).map_err(|_| "unexpected answer from GitHub".to_string())?;
    let asset = release
        .assets
        .into_iter()
        .find(|a| {
            a.name.starts_with("vcxsrv-64.")
                && a.name.ends_with(".installer.exe")
                && a.browser_download_url.starts_with(ASSET_PREFIX)
        })
        .ok_or_else(|| format!("release {} has no 64-bit installer", release.tag_name))?;
    Ok((release.tag_name, asset))
}

fn hidden(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    let _ = command;
}

fn output(mut command: Command) -> Result<String, String> {
    hidden(&mut command);
    let out = command.output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let err = err.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
        return Err(format!(
            "exit code {}: {}",
            out.status.code().unwrap_or(-1),
            err.chars().take(200).collect::<String>()
        ));
    }
    String::from_utf8(out.stdout).map_err(|_| "unexpected answer".into())
}

/// PowerShell with the system proxy and certificates, as on a work PC.
fn powershell(body: &str) -> Command {
    let script = format!(
        "$ProgressPreference = 'SilentlyContinue'; \
         [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; \
         $p = [System.Net.WebRequest]::GetSystemWebProxy(); \
         $p.Credentials = [System.Net.CredentialCache]::DefaultCredentials; \
         [System.Net.WebRequest]::DefaultWebProxy = $p; {body}"
    );
    let mut command = Command::new("powershell.exe");
    command.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
    command
}

fn agent() -> String {
    format!("tabterm/{}", env!("CARGO_PKG_VERSION"))
}

fn latest() -> Result<String, String> {
    let mut curl = Command::new("curl");
    curl.args(["-sSfL", "--max-time", "30", "--proto", "=https", "-A"])
        .arg(agent())
        .args(["-H", "Accept: application/vnd.github+json", API]);
    output(curl).or_else(|first| {
        output(powershell(&format!(
            "(Invoke-WebRequest -UseBasicParsing -TimeoutSec 30 -Headers @{{'User-Agent'='{}'}} -Uri '{API}').Content",
            agent()
        )))
        .map_err(|second| format!("curl: {first}; PowerShell: {second}"))
    })
}

/// Runs a download, telling how much has arrived.
fn fetch(
    mut command: Command,
    file: &std::path::Path,
    total: u64,
    ctx: &egui::Context,
) -> Result<(), String> {
    hidden(&mut command);
    command.stdout(Stdio::null()).stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            if status.success() {
                return Ok(());
            }
            let mut err = String::new();
            if let Some(mut stderr) = child.stderr.take() {
                use std::io::Read;
                let _ = stderr.read_to_string(&mut err);
            }
            let line = err.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
            return Err(format!(
                "exit code {}: {}",
                status.code().unwrap_or(-1),
                line.chars().take(200).collect::<String>()
            ));
        }
        let got = std::fs::metadata(file).map_or(0, |m| m.len());
        set(State::Downloading { got, total });
        ctx.request_repaint();
        std::thread::sleep(Duration::from_millis(300));
    }
}

fn download(url: &str, file: &std::path::Path, total: u64, ctx: &egui::Context) -> Result<(), String> {
    let mut curl = Command::new("curl");
    curl.args(["-sSfL", "--proto", "=https", "--retry", "2", "-A"])
        .arg(agent())
        .arg("-o")
        .arg(file)
        .arg(url);
    fetch(curl, file, total, ctx).or_else(|first| {
        let _ = std::fs::remove_file(file);
        let target = file.display().to_string().replace('\'', "''");
        let ps = powershell(&format!(
            "Invoke-WebRequest -UseBasicParsing -Headers @{{'User-Agent'='{}'}} -Uri '{url}' -OutFile '{target}'",
            agent()
        ));
        fetch(ps, file, total, ctx).map_err(|second| format!("curl: {first}; PowerShell: {second}"))
    })
}

/// Runs the installer without questions; Windows asks for permission.
fn install(file: &std::path::Path) -> Result<(), String> {
    let path = file.display().to_string().replace('\'', "''");
    let out = output(powershell(&format!(
        "$p = Start-Process -FilePath '{path}' -ArgumentList '/S' -Verb RunAs -Wait -PassThru; exit $p.ExitCode"
    )));
    match out {
        Ok(_) => Ok(()),
        Err(e) if e.contains("canceled") || e.contains("cancelled") => {
            Err("the installation was not allowed (Windows asked for permission)".into())
        }
        Err(e) => Err(format!("the installer failed: {e}")),
    }
}

/// Where the installer puts the server.
fn installed() -> Option<PathBuf> {
    ["ProgramFiles", "ProgramW6432"]
        .iter()
        .filter_map(std::env::var_os)
        .map(|dir| PathBuf::from(dir).join("VcXsrv").join("vcxsrv.exe"))
        .find(|p| p.is_file())
}

fn run(ctx: &egui::Context) -> Result<PathBuf, String> {
    if !cfg!(windows) {
        return Err("only needed on Windows".into());
    }
    set(State::Looking);
    ctx.request_repaint();
    let (tag, asset) = installer(&latest()?)?;
    let dir = std::env::temp_dir().join("tabterm-xserver");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = dir.join(&asset.name);
    let _ = std::fs::remove_file(&file);
    download(&asset.browser_download_url, &file, asset.size, ctx)?;
    let got = std::fs::metadata(&file).map_or(0, |m| m.len());
    if got != asset.size {
        let _ = std::fs::remove_file(&file);
        return Err(format!(
            "the download of {tag} is incomplete ({got} of {} bytes)",
            asset.size
        ));
    }
    set(State::Installing);
    ctx.request_repaint();
    let result = install(&file);
    let _ = std::fs::remove_file(&file);
    result?;
    let program =
        installed().ok_or("the installer ran, but vcxsrv.exe was not found in Program Files")?;
    crate::audit::log(
        "x server installed",
        &format!("{tag} {}", program.display()),
    );
    Ok(program)
}

/// Starts the download and installation in the background.
pub fn start(ctx: egui::Context) {
    if busy() {
        return;
    }
    set(State::Looking);
    std::thread::spawn(move || {
        let result = run(&ctx);
        set(match result {
            Ok(program) => State::Done(program),
            Err(e) => State::Failed(e),
        });
        ctx.request_repaint();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_installer_is_picked_from_the_release() {
        let json = r#"{"tag_name":"21.1.16.1","assets":[
            {"name":"vcxsrv.21.1.16.1.installer.exe","size":1,"browser_download_url":"https://github.com/marchaesen/vcxsrv/releases/download/21.1.16.1/vcxsrv.21.1.16.1.installer.exe"},
            {"name":"vcxsrv-64.21.1.16.1.installer.exe","size":42,"browser_download_url":"https://github.com/marchaesen/vcxsrv/releases/download/21.1.16.1/vcxsrv-64.21.1.16.1.installer.exe"}]}"#;
        let (tag, asset) = installer(json).unwrap();
        assert_eq!((tag.as_str(), asset.size), ("21.1.16.1", 42));
        // A file from anywhere else is not taken.
        let bad = json.replace("https://github.com/marchaesen", "https://evil.example");
        assert!(installer(&bad).is_err());
        assert!(installer("<html>").is_err());
    }
}
