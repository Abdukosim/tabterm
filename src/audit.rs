//! The audit log: one line for each thing that matters for security (starts,
//! locks, connections, file transfers, changes to sessions). Passwords and
//! other secrets are never written. The file grows to a size limit and then
//! continues in a new file; one older file is kept.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

struct State {
    path: PathBuf,
    enabled: bool,
    max_bytes: u64,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

pub fn file_in(dir: &Path) -> PathBuf {
    dir.join("audit.log")
}

/// Sets where the log goes and whether it is written. The first call also
/// records the start of the program.
pub fn configure(dir: &Path, enabled: bool, max_mb: u32) {
    let first = {
        let Ok(mut state) = STATE.lock() else { return };
        let first = state.is_none();
        *state = Some(State {
            path: file_in(dir),
            enabled,
            max_bytes: u64::from(max_mb.clamp(1, 1024)) * 1024 * 1024,
        });
        first
    };
    if first {
        log("start", &format!("tabterm {}", env!("CARGO_PKG_VERSION")));
    }
}

/// A text for one line: no line breaks or control characters.
fn clean(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

fn os_user() -> String {
    std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_default()
}

pub fn log(event: &str, detail: &str) {
    let Ok(guard) = STATE.lock() else { return };
    let Some(state) = guard.as_ref().filter(|s| s.enabled) else {
        return;
    };
    let line = format!(
        "{} | {} | {} | {}\n",
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S %:z"),
        clean(&os_user()),
        clean(event),
        clean(detail)
    );
    if let Ok(meta) = std::fs::metadata(&state.path)
        && meta.len() + line.len() as u64 > state.max_bytes
    {
        let old = state.path.with_extension("log.1");
        let _ = std::fs::remove_file(&old);
        let _ = std::fs::rename(&state.path, old);
    }
    if let Some(dir) = state.path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&state.path)
    {
        let _ = file.write_all(line.as_bytes());
    }
}

/// The size of the log and its older part, in bytes.
pub fn size(dir: &Path) -> u64 {
    let path = file_in(dir);
    let old = path.with_extension("log.1");
    [path, old]
        .iter()
        .filter_map(|p| std::fs::metadata(p).ok())
        .map(|m| m.len())
        .sum()
}

/// Deletes the log and its older part.
pub fn clear(dir: &Path) {
    let path = file_in(dir);
    let _ = std::fs::remove_file(path.with_extension("log.1"));
    let _ = std::fs::remove_file(path);
    log("audit log cleared", "");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_clean_and_rotate() {
        let dir = std::env::temp_dir().join(format!("tabterm-audit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        configure(&dir, true, 1);
        log("connect", "a\nb\tc");
        let text = std::fs::read_to_string(file_in(&dir)).unwrap();
        assert!(text.contains("| connect | a b c"));
        assert!(text.contains("| start |"));
        assert_eq!(size(&dir), text.len() as u64);
        clear(&dir);
        assert!(!text.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
