//! One tab: a child process on a pseudo terminal and the emulated screen.

use std::io::{Read, Write};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::sessionlog::{LogConfig, Logger};
use alacritty_terminal::Term;
use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::Config;
use alacritty_terminal::vte::ansi::Processor;
use anyhow::{Result, anyhow};
use eframe::egui;
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub cols: usize,
    pub rows: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

impl Size {
    fn pty(self) -> PtySize {
        PtySize {
            rows: self.rows as u16,
            cols: self.cols as u16,
            pixel_width: 0,
            pixel_height: 0,
        }
    }
}

/// Passes the emulator's replies (cursor reports and so on) back to the PTY.
#[derive(Clone)]
pub struct Listener(Sender<Vec<u8>>);

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        // Clipboard requests from the server are deliberately ignored.
        if let Event::PtyWrite(text) = event {
            let _ = self.0.send(text.into_bytes());
        }
    }
}

pub struct Terminal {
    term: Arc<Mutex<Term<Listener>>>,
    input: Sender<Vec<u8>>,
    master: Box<dyn MasterPty + Send>,
    killer: Box<dyn ChildKiller + Send + Sync>,
    exit: Arc<Mutex<Option<u32>>>,
    size: Size,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl Terminal {
    pub fn spawn(
        program: &str,
        args: &[String],
        envs: &[(String, String)],
        scrollback: usize,
        log: Option<LogConfig>,
        ctx: egui::Context,
    ) -> Result<Self> {
        let size = Size { cols: 80, rows: 24 };
        let pair = native_pty_system().openpty(size.pty())?;
        let mut command = CommandBuilder::new(program);
        command.args(args);
        command.env("TERM", "xterm-256color");
        for (name, value) in envs {
            command.env(name, value);
        }
        let mut child = pair
            .slave
            .spawn_command(command)
            .map_err(|e| anyhow!("cannot start `{program}`: {e}"))?;
        drop(pair.slave);

        let killer = child.clone_killer();
        let mut reader = pair.master.try_clone_reader()?;
        let mut writer = pair.master.take_writer()?;

        // Writing on its own thread keeps a large paste from freezing the UI.
        let (input, queue) = channel::<Vec<u8>>();
        std::thread::spawn(move || {
            for bytes in queue {
                if writer
                    .write_all(&bytes)
                    .and_then(|_| writer.flush())
                    .is_err()
                {
                    break;
                }
            }
        });

        let config = Config {
            scrolling_history: scrollback,
            ..Default::default()
        };
        let term = Arc::new(Mutex::new(Term::new(
            config,
            &size,
            Listener(input.clone()),
        )));

        let screen = term.clone();
        let repaint = ctx.clone();
        std::thread::spawn(move || {
            let mut parser: Processor = Processor::new();
            let mut logger = log.map(Logger::new);
            let mut buffer = [0u8; 8192];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if let Some(logger) = &mut logger {
                            logger.feed(&buffer[..n]);
                        }
                        parser.advance(&mut *lock(&screen), &buffer[..n]);
                        repaint.request_repaint();
                    }
                }
            }
        });

        // The reader does not always see EOF on Windows, so wait separately.
        let exit = Arc::new(Mutex::new(None));
        let status = exit.clone();
        std::thread::spawn(move || {
            let code = child.wait().map(|s| s.exit_code()).unwrap_or(1);
            *lock(&status) = Some(code);
            ctx.request_repaint();
        });

        Ok(Self {
            term,
            input,
            master: pair.master,
            killer,
            exit,
            size,
        })
    }

    pub fn screen(&self) -> MutexGuard<'_, Term<Listener>> {
        lock(&self.term)
    }

    pub fn send(&self, bytes: impl Into<Vec<u8>>) {
        let _ = self.input.send(bytes.into());
    }

    pub fn exit_code(&self) -> Option<u32> {
        *lock(&self.exit)
    }

    pub fn is_running(&self) -> bool {
        self.exit_code().is_none()
    }

    pub fn size(&self) -> Size {
        self.size
    }

    pub fn resize(&mut self, size: Size) {
        if size != self.size {
            self.size = size;
            self.screen().resize(size);
            let _ = self.master.resize(size.pty());
        }
    }

    pub fn kill(&mut self) {
        if self.is_running() {
            let _ = self.killer.kill();
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.kill();
    }
}
