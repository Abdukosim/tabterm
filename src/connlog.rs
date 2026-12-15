//! What a connection printed while it was being made, kept in memory so that
//! it can be read when a login does not work. Passwords are never written
//! here: the text a script sends is hidden when it is a password, and only
//! the output of the other side is recorded.

use std::time::Instant;

use crate::script::Cleaner;

/// The most output kept, in bytes.
const LIMIT: usize = 48 * 1024;

pub struct ConnLog {
    started: Instant,
    text: String,
    cleaner: Cleaner,
    full: bool,
    /// The last line has no end yet.
    open: bool,
}

impl ConnLog {
    pub fn new() -> Self {
        Self {
            started: Instant::now(),
            text: String::new(),
            cleaner: Cleaner::default(),
            full: false,
            open: false,
        }
    }

    /// A line of our own, with the time since the connection started.
    pub fn event(&mut self, line: &str) {
        self.close_line();
        let t = self.started.elapsed().as_secs_f32();
        self.text.push_str(&format!("[{t:6.1}s] >> {line}\n"));
    }

    /// Output of the other side.
    pub fn output(&mut self, bytes: &[u8]) {
        if self.full {
            return;
        }
        let mut clean = String::new();
        self.cleaner.push(bytes, &mut clean);
        if clean.is_empty() {
            return;
        }
        self.text.push_str(&clean);
        self.open = !clean.ends_with('\n');
        if self.text.len() > LIMIT {
            self.full = true;
            self.close_line();
            self.text
                .push_str(">> the log is full; later output is not kept\n");
        }
    }

    fn close_line(&mut self) {
        if self.open {
            self.text.push('\n');
            self.open = false;
        }
    }

    pub fn text(&self) -> String {
        self.text.clone()
    }
}
