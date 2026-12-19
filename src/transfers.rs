//! What an SFTP transfer is doing, file by file: for the Transfers panel,
//! the ring on the tab and the status bar. Files that were cut off are kept
//! in a small list on disk, so that they can be resumed later, also after
//! tabterm was closed.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::sftp::{FileEvent, Job, Outcome};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Queued,
    Running,
    Done,
    Skipped,
    Interrupted,
    Failed,
}

impl State {
    /// Can go on from where it stopped.
    pub fn resumable(self) -> bool {
        matches!(self, State::Skipped | State::Interrupted)
    }
}

/// A line of the Transfers panel: a chosen file or folder, or a file inside
/// a folder that did not get through.
#[derive(Clone, Debug)]
pub struct Row {
    /// As shown: the name, or `folder/file` inside a folder.
    pub name: String,
    pub local: PathBuf,
    pub remote: String,
    pub folder: bool,
    /// `None` for a folder whose size is not known.
    pub size: Option<u64>,
    pub done: u64,
    pub state: State,
    pub error: String,
    pub took: Option<Duration>,
    started: Option<Instant>,
    /// Inside a folder: the file being moved now.
    pub current: String,
    pub files_done: usize,
    /// A file inside a folder (shown under it).
    pub child: bool,
}

impl Row {
    pub fn new(
        name: &str,
        local: PathBuf,
        remote: String,
        folder: bool,
        size: Option<u64>,
    ) -> Self {
        Self {
            name: name.to_string(),
            local,
            remote,
            folder,
            size,
            done: 0,
            state: State::Queued,
            error: String::new(),
            took: None,
            started: None,
            current: String::new(),
            files_done: 0,
            child: false,
        }
    }

    pub fn fraction(&self) -> f32 {
        match self.size {
            Some(0) => 1.0,
            Some(size) => (self.done as f64 / size as f64).clamp(0.0, 1.0) as f32,
            None => 0.0,
        }
    }
}

/// The file being moved now.
#[derive(Clone, Debug)]
struct Current {
    row: usize,
    job: Job,
    done: u64,
    /// Bytes of it that were there before (resumed).
    from: u64,
}

/// One upload or download of some files and folders.
pub struct Transfer {
    pub upload: bool,
    /// Where from and where to: `This computer /home/demo`, `demo-server /home/admin`.
    pub from: String,
    pub to: String,
    pub server: String,
    pub rows: Vec<Row>,
    pub started: Instant,
    /// Time of day it started, `13:15:41`.
    pub started_at: String,
    pub ended: Option<Instant>,
    pub paused: bool,
    /// Bytes of files that are over.
    finished_bytes: u64,
    /// Sizes known: of files, and of folders when they were measured.
    known: u64,
    /// Bytes really moved this time (resumed parts not counted), for the speed.
    moved: u64,
    current: Option<Current>,
    window_start: Instant,
    window_bytes: u64,
    /// Bytes per second, smoothed.
    pub speed: f64,
    /// The panel shows only its head.
    pub folded: bool,
}

impl Transfer {
    pub fn new(upload: bool, from: String, to: String, server: String, rows: Vec<Row>) -> Self {
        let now = Instant::now();
        let known = rows.iter().filter_map(|r| r.size).sum();
        Self {
            upload,
            from,
            to,
            server,
            rows,
            started: now,
            started_at: chrono::Local::now().format("%H:%M:%S").to_string(),
            ended: None,
            paused: false,
            finished_bytes: 0,
            known,
            moved: 0,
            current: None,
            window_start: now,
            window_bytes: 0,
            speed: 0.0,
            folded: false,
        }
    }

    pub fn is_running(&self) -> bool {
        self.ended.is_none()
    }

    /// The row of a file: the row of that file, or of the folder it is in.
    fn row_of(&self, job: &Job) -> Option<(usize, bool)> {
        if let Some(i) = self
            .rows
            .iter()
            .position(|r| !r.folder && !r.child && r.local == job.local && r.remote == job.remote)
        {
            return Some((i, false));
        }
        self.rows
            .iter()
            .position(|r| {
                r.folder
                    && !r.child
                    && if job.upload {
                        job.local.starts_with(&r.local)
                    } else {
                        job.remote
                            .starts_with(&format!("{}/", r.remote.trim_end_matches('/')))
                    }
            })
            .map(|i| (i, true))
    }

    /// The name of a file inside a folder, from the folder on: `configs/nginx.conf`.
    fn inner_name(&self, row: usize, job: &Job) -> String {
        let r = &self.rows[row];
        if job.upload {
            let inner = job.local.strip_prefix(&r.local).unwrap_or(&job.local);
            format!("{}/{}", r.name, inner.to_string_lossy().replace('\\', "/"))
        } else {
            let inner = job.remote[r.remote.len()..].trim_start_matches('/');
            format!("{}/{inner}", r.name)
        }
    }

    pub fn event(&mut self, event: FileEvent) -> Option<(Job, State, u64)> {
        match event {
            FileEvent::Start(job, from) => {
                let (row, inside) = self.row_of(&job)?;
                // A folder before it is over once the next item starts.
                for i in 0..self.rows.len() {
                    if i != row && self.rows[i].folder && self.rows[i].state == State::Running {
                        self.close_folder(i);
                    }
                }
                let name = self.inner_name(row, &job);
                let r = &mut self.rows[row];
                if r.state == State::Queued {
                    r.started = Some(Instant::now());
                }
                r.state = State::Running;
                if inside {
                    r.current = name;
                    if r.size.is_none() {
                        self.known += job.size;
                    }
                } else {
                    if r.size.is_none() {
                        self.known += job.size;
                    }
                    r.size = Some(job.size);
                    r.done = from;
                }
                self.current = Some(Current {
                    row,
                    job,
                    done: from,
                    from,
                });
                None
            }
            FileEvent::End(job, outcome) => {
                let current = self.current.take().filter(|c| c.job == job);
                let done = current.as_ref().map_or(0, |c| c.done);
                let state = match &outcome {
                    Outcome::Done => State::Done,
                    Outcome::Skipped => State::Skipped,
                    Outcome::Interrupted => State::Interrupted,
                    Outcome::Failed(_) => State::Failed,
                };
                self.finished_bytes += if state == State::Done { job.size } else { done };
                let Some((row, inside)) = self.row_of(&job) else {
                    return Some((job, state, done));
                };
                let error = match outcome {
                    Outcome::Failed(e) => e,
                    _ => String::new(),
                };
                if inside {
                    if self.rows[row].state == State::Queued {
                        self.rows[row].state = State::Running;
                        self.rows[row].started = Some(Instant::now());
                    }
                    if state == State::Done {
                        self.rows[row].files_done += 1;
                        self.rows[row].done += job.size;
                    } else {
                        self.rows[row].done += done;
                        let name = self.inner_name(row, &job);
                        let mut child = Row::new(
                            &name,
                            job.local.clone(),
                            job.remote.clone(),
                            false,
                            Some(job.size),
                        );
                        child.child = true;
                        child.state = state;
                        child.done = done;
                        child.error = error;
                        // After the folder and the files of it shown already.
                        let at = self.rows[row + 1..]
                            .iter()
                            .position(|r| !r.child)
                            .map_or(self.rows.len(), |n| row + 1 + n);
                        self.rows.insert(at, child);
                    }
                } else {
                    let r = &mut self.rows[row];
                    r.state = state;
                    r.done = if state == State::Done { job.size } else { done };
                    r.error = error;
                    r.took = r.started.map(|s| s.elapsed());
                }
                Some((job, state, done))
            }
        }
    }

    pub fn progress(&mut self, done: u64) {
        let Some(current) = &mut self.current else {
            return;
        };
        let delta = done.saturating_sub(current.done.max(current.from));
        current.done = done;
        if let Some(row) = self.rows.get_mut(current.row)
            && !row.folder
        {
            row.done = done;
        }
        self.moved += delta;
        self.window_bytes += delta;
        let elapsed = self.window_start.elapsed().as_secs_f64();
        if elapsed >= 0.5 {
            let now = self.window_bytes as f64 / elapsed;
            self.speed = if self.speed == 0.0 {
                now
            } else {
                self.speed * 0.6 + now * 0.4
            };
            self.window_start = Instant::now();
            self.window_bytes = 0;
        }
    }

    /// The transfer is over. `cut`: it was cancelled or the connection went;
    /// what had not started yet is kept to resume.
    pub fn finish(&mut self, cut: bool) -> Vec<Row> {
        self.current = None;
        self.ended = Some(Instant::now());
        self.paused = false;
        let mut left = Vec::new();
        if !cut {
            for i in 0..self.rows.len() {
                if self.rows[i].folder && self.rows[i].state == State::Running {
                    self.close_folder(i);
                }
            }
        }
        for r in &mut self.rows {
            match r.state {
                State::Running if r.folder && !cut => {
                    r.state = State::Done;
                    r.took = r.started.map(|s| s.elapsed());
                }
                State::Running | State::Queued if cut => {
                    r.state = State::Interrupted;
                    left.push(r.clone());
                }
                // Left out on purpose (the file was there and kept).
                State::Queued => r.state = State::Skipped,
                _ => {}
            }
        }
        left
    }

    /// A folder is over: done, or failed when files of it did not get through.
    fn close_folder(&mut self, i: usize) {
        let missed = self.rows[i + 1..]
            .iter()
            .take_while(|r| r.child)
            .filter(|r| r.state != State::Done)
            .count();
        let r = &mut self.rows[i];
        r.took = r.started.map(|s| s.elapsed());
        if missed == 0 {
            r.state = State::Done;
        } else {
            r.state = State::Failed;
            r.error = crate::lang::tr("{n} file(s) did not get through")
                .replace("{n}", &missed.to_string());
        }
    }

    /// Bytes so far, of all files.
    pub fn done_bytes(&self) -> u64 {
        self.finished_bytes + self.current.as_ref().map_or(0, |c| c.done)
    }

    pub fn total_bytes(&self) -> u64 {
        self.known.max(self.done_bytes())
    }

    pub fn fraction(&self) -> f32 {
        let total = self.total_bytes();
        if total == 0 {
            return if self.ended.is_some() { 1.0 } else { 0.0 };
        }
        (self.done_bytes() as f64 / total as f64).clamp(0.0, 1.0) as f32
    }

    /// Seconds still to go, when the speed is known.
    pub fn eta(&self) -> Option<u64> {
        if self.speed < 1.0 || self.paused {
            return None;
        }
        let left = self.total_bytes().saturating_sub(self.done_bytes());
        Some((left as f64 / self.speed).ceil() as u64)
    }

    /// Average speed over the whole transfer.
    pub fn average(&self) -> f64 {
        let end = self.ended.unwrap_or_else(Instant::now);
        let seconds = end.duration_since(self.started).as_secs_f64();
        if seconds < 0.05 {
            0.0
        } else {
            self.moved as f64 / seconds
        }
    }

    pub fn elapsed(&self) -> Duration {
        self.ended
            .unwrap_or_else(Instant::now)
            .duration_since(self.started)
    }

    /// The row of the file being moved now.
    pub fn current_row(&self) -> Option<&Row> {
        self.current.as_ref().and_then(|c| self.rows.get(c.row))
    }

    /// The name of the file being moved now (inside a folder: its own name).
    pub fn current_name(&self) -> String {
        match self.current_row() {
            Some(r) if r.folder && !r.current.is_empty() => r.current.clone(),
            Some(r) => r.name.clone(),
            None => String::new(),
        }
    }

    /// (bytes done, size) of the file being moved now.
    pub fn current_file(&self) -> Option<(u64, u64)> {
        self.current.as_ref().map(|c| (c.done, c.job.size))
    }

    /// Top lines: how many are through, and how many in all.
    pub fn counts(&self) -> (usize, usize) {
        let top = self.rows.iter().filter(|r| !r.child);
        let all = top.clone().count();
        let done = top.filter(|r| r.state == State::Done).count();
        (done, all)
    }

    /// Files and folders that did not get through.
    pub fn errors(&self) -> usize {
        self.rows
            .iter()
            .filter(|r| r.state == State::Failed && !r.folder)
            .count()
    }
}

/// A file that was cut off, kept on disk to resume.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Saved {
    /// `user@host:port` of the server.
    pub host: String,
    pub upload: bool,
    pub local: PathBuf,
    pub remote: String,
    pub folder: bool,
    pub size: u64,
    pub done: u64,
    /// When it was cut off, `2026-12-19 13:15`.
    pub when: String,
}

/// The files that were cut off, of all servers.
#[derive(Default, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Store {
    pub entries: Vec<Saved>,
}

impl Store {
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) {
        let text = serde_json::to_string_pretty(self).unwrap_or_default();
        if self.entries.is_empty() {
            let _ = std::fs::remove_file(path);
        } else {
            let _ = crate::config::write_atomic(path, &text);
        }
    }

    /// Keeps one entry for each file (the newest).
    pub fn add(&mut self, saved: Saved) {
        self.forget(&saved.host, &saved.local, &saved.remote);
        self.entries.push(saved);
        // Not more than a screenful per server stays.
        while self.entries.len() > 200 {
            self.entries.remove(0);
        }
    }

    pub fn forget(&mut self, host: &str, local: &Path, remote: &str) {
        self.entries
            .retain(|e| !(e.host == host && e.local == local && e.remote == remote));
    }

    pub fn of(&self, host: &str) -> Vec<Saved> {
        self.entries
            .iter()
            .filter(|e| e.host == host)
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(local: &str, remote: &str, size: u64) -> Job {
        Job {
            local: local.into(),
            remote: remote.into(),
            upload: true,
            size,
        }
    }

    #[test]
    fn files_and_folders_are_followed() {
        let rows = vec![
            Row::new(
                "a.txt",
                "/l/a.txt".into(),
                "/r/a.txt".into(),
                false,
                Some(10),
            ),
            Row::new("conf", "/l/conf".into(), "/r/conf".into(), true, None),
            Row::new(
                "b.txt",
                "/l/b.txt".into(),
                "/r/b.txt".into(),
                false,
                Some(30),
            ),
        ];
        let mut t = Transfer::new(true, String::new(), String::new(), String::new(), rows);
        assert_eq!(t.total_bytes(), 40);
        t.event(FileEvent::Start(job("/l/a.txt", "/r/a.txt", 10), 4));
        assert_eq!(t.rows[0].state, State::Running);
        assert_eq!(t.done_bytes(), 4, "a resumed file starts at its part");
        t.progress(10);
        t.event(FileEvent::End(
            job("/l/a.txt", "/r/a.txt", 10),
            Outcome::Done,
        ));
        assert_eq!(t.rows[0].state, State::Done);
        assert_eq!(t.done_bytes(), 10);

        let inner = job("/l/conf/nginx.conf", "/r/conf/nginx.conf", 5);
        t.event(FileEvent::Start(inner.clone(), 0));
        assert_eq!(t.rows[1].current, "conf/nginx.conf");
        assert_eq!(
            t.total_bytes(),
            45,
            "files of an unmeasured folder count as they come"
        );
        t.event(FileEvent::End(
            inner,
            Outcome::Failed("Permission denied".into()),
        ));
        assert_eq!(t.rows[2].name, "conf/nginx.conf");
        assert!(t.rows[2].child);
        assert_eq!(t.rows[2].state, State::Failed);

        t.event(FileEvent::Start(job("/l/b.txt", "/r/b.txt", 30), 0));
        assert_eq!(
            t.rows[1].state,
            State::Failed,
            "the folder is over, with a file missing"
        );
        t.progress(12);
        let left = t.finish(true);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].name, "b.txt");
        assert_eq!(t.rows[3].state, State::Interrupted);
        assert_eq!(t.counts(), (1, 3));
        assert_eq!(t.errors(), 1, "the folder is not counted, its file is");
    }

    #[test]
    fn the_store_keeps_one_entry_per_file() {
        let dir = std::env::temp_dir().join(format!("tabterm-resume-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("interrupted.json");
        let saved = Saved {
            host: "admin@demo-server:22".into(),
            upload: false,
            local: "/home/demo/big.iso".into(),
            remote: "/srv/big.iso".into(),
            folder: false,
            size: 100,
            done: 40,
            when: String::new(),
        };
        let mut store = Store::default();
        store.add(saved.clone());
        store.add(Saved {
            done: 60,
            ..saved.clone()
        });
        assert_eq!(store.entries.len(), 1);
        assert_eq!(store.entries[0].done, 60);
        store.save(&path);
        assert_eq!(Store::load(&path), store);
        assert_eq!(store.of("admin@demo-server:22").len(), 1);
        assert!(store.of("other").is_empty());
        store.forget(&saved.host, &saved.local, &saved.remote);
        store.save(&path);
        assert!(!path.exists(), "an empty list leaves no file");
        let _ = std::fs::remove_dir_all(dir);
    }
}
