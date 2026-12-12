//! Writing what a session shows to a log file.
//!
//! The output of the server is turned into plain text (colour and cursor
//! codes are removed, backspaces are applied) and written line by line with
//! the time. A file is closed when it reaches the size limit and the next one
//! is started; files older than the chosen number of days are deleted.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use chrono::{DateTime, Local};

#[derive(Clone)]
pub struct LogConfig {
    pub dir: PathBuf,
    /// Shown in the file name and the first line.
    pub title: String,
    pub max_bytes: u64,
    pub keep_days: u32,
}

/// A file name part made of harmless characters only.
fn clean_name(title: &str) -> String {
    let name: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '.') {
                c
            } else {
                '_'
            }
        })
        .take(60)
        .collect();
    let name = name.trim_matches(['.', '_']);
    if name.is_empty() {
        "session".into()
    } else {
        name.to_string()
    }
}

/// `..._2026-12-12_10-15-03.log` or `..._2026-12-12_10-15-03_002.log`.
fn is_ours(file: &str) -> bool {
    let Some(stem) = file.strip_suffix(".log") else {
        return false;
    };
    let stem = match stem.rsplit_once('_') {
        Some((head, tail)) if tail.len() == 3 && tail.bytes().all(|b| b.is_ascii_digit()) => head,
        _ => stem,
    };
    let b = stem.as_bytes();
    if b.len() < 20 {
        return false;
    }
    let t = &b[b.len() - 19..];
    t.iter().enumerate().all(|(i, c)| match i {
        4 | 7 | 13 | 16 => *c == b'-',
        10 => *c == b'_',
        _ => c.is_ascii_digit(),
    }) && b[b.len() - 20] == b'_'
}

/// Deletes tabterm's log files that are older than `days`. Returns how many.
pub fn clean_old(dir: &Path, days: u32) -> usize {
    let Some(limit) = SystemTime::now().checked_sub(Duration::from_secs(u64::from(days) * 86_400))
    else {
        return 0;
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let old = entry
            .metadata()
            .ok()
            .filter(|m| m.is_file())
            .and_then(|m| m.modified().ok())
            .is_some_and(|t| t < limit);
        if old && is_ours(&name) && std::fs::remove_file(entry.path()).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Escape {
    None,
    /// After ESC.
    Start,
    /// Inside `ESC [`.
    Csi,
    /// Inside `ESC ]` (until BEL or ESC \).
    Osc,
    /// ESC inside an OSC.
    OscEnd,
    /// After `ESC (` and similar: one more byte.
    Charset,
}

pub struct Logger {
    config: LogConfig,
    started: DateTime<Local>,
    file: Option<File>,
    written: u64,
    part: u32,
    line: Vec<u8>,
    escape: Escape,
    failed: bool,
}

impl Logger {
    pub fn new(config: LogConfig) -> Self {
        let _ = std::fs::create_dir_all(&config.dir);
        clean_old(&config.dir, config.keep_days);
        Self {
            config,
            started: Local::now(),
            file: None,
            written: 0,
            part: 0,
            line: Vec::new(),
            escape: Escape::None,
            failed: false,
        }
    }

    fn path(&self) -> PathBuf {
        let stamp = self.started.format("%Y-%m-%d_%H-%M-%S");
        let name = clean_name(&self.config.title);
        let file = if self.part == 0 {
            format!("{name}_{stamp}.log")
        } else {
            format!("{name}_{stamp}_{:03}.log", self.part)
        };
        self.config.dir.join(file)
    }

    fn open(&mut self) -> std::io::Result<()> {
        let mut options = OpenOptions::new();
        options.create_new(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(self.path())?;
        let header = format!(
            "--- tabterm log: {} (part {}) started {} ---\n",
            self.config.title,
            self.part + 1,
            Local::now().format("%Y-%m-%d %H:%M:%S")
        );
        file.write_all(header.as_bytes())?;
        self.written = header.len() as u64;
        self.file = Some(file);
        Ok(())
    }

    fn write_line(&mut self) {
        if self.failed {
            self.line.clear();
            return;
        }
        let text = String::from_utf8_lossy(&self.line).trim_end().to_string();
        self.line.clear();
        let stamp = Local::now().format("%H:%M:%S");
        let entry = format!("{stamp} {text}\n");
        let limit = self.config.max_bytes.max(1024);
        if self.file.is_some() && self.written + entry.len() as u64 > limit {
            self.file = None;
            self.part += 1;
        }
        if self.file.is_none() && self.open().is_err() {
            // A log that cannot be written must not disturb the session.
            self.failed = true;
            return;
        }
        if let Some(file) = &mut self.file {
            if file.write_all(entry.as_bytes()).is_ok() {
                self.written += entry.len() as u64;
            } else {
                self.failed = true;
            }
        }
    }

    /// Takes the next piece of output from the server.
    pub fn feed(&mut self, bytes: &[u8]) {
        for &b in bytes {
            match self.escape {
                Escape::None => match b {
                    0x1b => self.escape = Escape::Start,
                    b'\n' => self.write_line(),
                    0x08 | 0x7f => {
                        // Remove the last character, not half of one.
                        while self.line.pop().is_some_and(|c| (c & 0xC0) == 0x80) {}
                    }
                    b'\t' => self.line.push(b'\t'),
                    b if b < 0x20 => {}
                    b => self.line.push(b),
                },
                Escape::Start => {
                    self.escape = match b {
                        b'[' => Escape::Csi,
                        b']' => Escape::Osc,
                        b'(' | b')' | b'*' | b'+' | b'#' => Escape::Charset,
                        _ => Escape::None,
                    }
                }
                Escape::Csi => {
                    if (0x40..=0x7e).contains(&b) {
                        self.escape = Escape::None;
                    }
                }
                Escape::Osc => match b {
                    0x07 => self.escape = Escape::None,
                    0x1b => self.escape = Escape::OscEnd,
                    _ => {}
                },
                Escape::OscEnd => self.escape = Escape::None,
                Escape::Charset => self.escape = Escape::None,
            }
            if self.line.len() > 64 * 1024 {
                self.write_line();
            }
        }
    }

    /// Writes the unfinished line, when the session ends.
    pub fn finish(&mut self) {
        if !self.line.is_empty() {
            self.write_line();
        }
        if let Some(file) = &mut self.file {
            let _ = file.flush();
        }
    }
}

impl Drop for Logger {
    fn drop(&mut self) {
        self.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tabterm-log-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn config(dir: &Path, max: u64) -> LogConfig {
        LogConfig {
            dir: dir.to_path_buf(),
            title: "web 1/prod".into(),
            max_bytes: max,
            keep_days: 7,
        }
    }

    fn read_all(dir: &Path) -> Vec<(String, String)> {
        let mut out: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| {
                (
                    e.file_name().to_string_lossy().into_owned(),
                    std::fs::read_to_string(e.path()).unwrap(),
                )
            })
            .collect();
        out.sort();
        out
    }

    #[test]
    fn output_becomes_plain_lines() {
        let dir = scratch("plain");
        let mut log = Logger::new(config(&dir, 5 * 1024 * 1024));
        log.feed(b"user@h:~$ ls\r\n");
        log.feed(b"\x1b[01;34mdir\x1b[0m  file\x1b]0;title\x07\r\n");
        log.feed(b"typo\x08\x08po \xc3\xa4\x08x\r\n");
        log.feed(b"no newline yet");
        drop(log);
        let files = read_all(&dir);
        assert_eq!(files.len(), 1);
        let (name, text) = &files[0];
        assert!(name.starts_with("web_1_prod_") && is_ours(name), "{name}");
        let lines: Vec<&str> = text.lines().skip(1).map(|l| &l[9..]).collect();
        assert_eq!(
            lines,
            ["user@h:~$ ls", "dir  file", "typo x", "no newline yet"]
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn files_are_limited_in_size() {
        let dir = scratch("size");
        let mut log = Logger::new(config(&dir, 2048));
        for i in 0..200 {
            log.feed(format!("line number {i} with some text\n").as_bytes());
        }
        drop(log);
        let files = read_all(&dir);
        assert!(files.len() >= 3, "{}", files.len());
        for (name, text) in &files {
            assert!(text.len() <= 2048, "{name} has {}", text.len());
            assert!(is_ours(name));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_old_log_files_of_ours_are_deleted() {
        let dir = scratch("old");
        let old = |name: &str| {
            let path = dir.join(name);
            std::fs::write(&path, "x").unwrap();
            let file = File::options().write(true).open(&path).unwrap();
            file.set_modified(SystemTime::now() - Duration::from_secs(10 * 86_400))
                .unwrap();
        };
        old("a_2026-01-01_10-00-00.log");
        old("a_2026-01-01_10-00-00_001.log");
        old("notes.log");
        old("report_2026-01-01.txt");
        std::fs::write(dir.join("b_2026-12-12_10-00-00.log"), "new").unwrap();
        assert_eq!(clean_old(&dir, 7), 2);
        let left: Vec<String> = read_all(&dir).into_iter().map(|f| f.0).collect();
        assert_eq!(
            left,
            [
                "b_2026-12-12_10-00-00.log",
                "notes.log",
                "report_2026-01-01.txt"
            ]
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
