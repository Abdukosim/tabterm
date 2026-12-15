//! One tab: a child process on a pseudo terminal and the emulated screen.

use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::connlog::ConnLog;
use crate::script::LoginScript;
use crate::serial::SerialLine;
use crate::sessionlog::{LogConfig, Logger};
use alacritty_terminal::Term;
use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::Config;
use alacritty_terminal::vte::ansi::Processor;
use anyhow::{Result, anyhow};
use eframe::egui;
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use zeroize::Zeroize;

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
    master: Option<Box<dyn MasterPty + Send>>,
    killer: Option<Box<dyn ChildKiller + Send + Sync>>,
    stop: Arc<AtomicBool>,
    exit: Arc<Mutex<Option<u32>>>,
    size: Size,
    conn: Arc<Mutex<ConnLog>>,
    started: std::time::Instant,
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
        Self::spawn_script(program, args, envs, scrollback, log, None, ctx)
    }

    /// Like `spawn`, and answers the prompts of `script` as they appear.
    pub fn spawn_script(
        program: &str,
        args: &[String],
        envs: &[(String, String)],
        scrollback: usize,
        log: Option<LogConfig>,
        script: Option<LoginScript>,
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
        let reader = pair.master.try_clone_reader()?;
        let writer = pair.master.take_writer()?;
        let exit = Arc::new(Mutex::new(None));
        let first = script
            .as_ref()
            .and_then(|s| s.expected().map(str::to_string));
        let terminal = Self::assemble(
            reader,
            writer,
            Some(pair.master),
            Some(killer),
            exit.clone(),
            size,
            scrollback,
            log,
            script,
            ctx.clone(),
        );

        terminal.note(&format!("started: {program} {}", args.join(" ")));
        if let Some(first) = first {
            terminal.note(&format!("login script: waiting for \"{first}\""));
        }
        let record = terminal.conn.clone();
        // The reader does not always see EOF on Windows, so wait separately.
        std::thread::spawn(move || {
            let code = child.wait().map(|s| s.exit_code()).unwrap_or(1);
            lock(&record).event(&format!("the program ended with code {code}"));
            *lock(&exit) = Some(code);
            ctx.request_repaint();
        });
        Ok(terminal)
    }

    /// A serial line instead of a program: the port is the "process".
    pub fn spawn_serial(
        line: &SerialLine,
        scrollback: usize,
        log: Option<LogConfig>,
        ctx: egui::Context,
    ) -> Result<Self> {
        let port = line.open()?;
        let reader = port.try_clone()?;
        let size = Size { cols: 80, rows: 24 };
        let exit = Arc::new(Mutex::new(None));
        Ok(Self::assemble(
            Box::new(reader),
            Box::new(port),
            None,
            None,
            exit,
            size,
            scrollback,
            log,
            None,
            ctx,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn assemble(
        mut reader: Box<dyn Read + Send>,
        mut writer: Box<dyn Write + Send>,
        master: Option<Box<dyn MasterPty + Send>>,
        killer: Option<Box<dyn ChildKiller + Send + Sync>>,
        exit: Arc<Mutex<Option<u32>>>,
        size: Size,
        scrollback: usize,
        log: Option<LogConfig>,
        mut script: Option<LoginScript>,
        ctx: egui::Context,
    ) -> Self {
        // Writing on its own thread keeps a large paste from freezing the UI.
        let (input, queue) = channel::<Vec<u8>>();
        std::thread::spawn(move || {
            for mut bytes in queue {
                let sent = writer.write_all(&bytes).and_then(|_| writer.flush());
                // What was typed may be a password.
                bytes.zeroize();
                if sent.is_err() {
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

        let stop = Arc::new(AtomicBool::new(false));
        let serial = master.is_none();
        let screen = term.clone();
        let status = exit.clone();
        let halt = stop.clone();
        let answers = input.clone();
        let conn = Arc::new(Mutex::new(ConnLog::new()));
        let record = conn.clone();
        std::thread::spawn(move || {
            let mut parser: Processor = Processor::new();
            let mut logger = log.map(Logger::new);
            let mut buffer = [0u8; 8192];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Err(e)
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted
                        ) =>
                    {
                        // A quiet serial line: look whether we were closed.
                        if halt.load(Ordering::Relaxed) {
                            break;
                        }
                    }
                    Err(_) => break,
                    Ok(n) => {
                        lock(&record).output(&buffer[..n]);
                        if let Some(logger) = &mut logger {
                            logger.feed(&buffer[..n]);
                        }
                        parser.advance(&mut *lock(&screen), &buffer[..n]);
                        if let Some(running) = &mut script {
                            let next = running.feed(&buffer[..n]);
                            for skipped in running.take_skipped() {
                                lock(&record)
                                    .event(&format!("\"{skipped}\" did not appear, skipped"));
                            }
                            if let Some(step) = next {
                                lock(&record).event(&format!(
                                    "found \"{}\", sending {}",
                                    step.expect,
                                    if step.secret {
                                        "(hidden)".to_string()
                                    } else {
                                        format!("\"{}\"", step.send.as_str())
                                    }
                                ));
                                std::thread::sleep(step.delay);
                                let mut line = step.send.as_bytes().to_vec();
                                line.push(b'\r');
                                let _ = answers.send(line);
                            }
                            if running.is_over() {
                                lock(&record).event(match running.expected() {
                                    Some(_) => "the login script ran out of time",
                                    None => "the login script is finished",
                                });
                                if let Some(wanted) = running.expected() {
                                    lock(&record)
                                        .event(&format!("it was waiting for \"{wanted}\""));
                                }
                                script = None;
                            }
                        }
                        ctx.request_repaint();
                    }
                }
            }
            lock(&record).event("the connection closed");
            if serial {
                *lock(&status) = Some(0);
                ctx.request_repaint();
            }
        });

        Self {
            term,
            input,
            master,
            killer,
            stop,
            exit,
            size,
            conn,
            started: std::time::Instant::now(),
        }
    }

    /// What the connection printed so far, for the connection log.
    pub fn connection_log(&self) -> String {
        lock(&self.conn).text()
    }

    pub fn note(&self, line: &str) {
        lock(&self.conn).event(line);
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

    /// How long this connection has existed.
    pub fn age(&self) -> std::time::Duration {
        self.started.elapsed()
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
            if let Some(master) = &self.master {
                let _ = master.resize(size.pty());
            }
        }
    }

    pub fn kill(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(killer) = &mut self.killer
            && self.exit.lock().is_ok_and(|e| e.is_none())
        {
            let _ = killer.kill();
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.kill();
    }
}
