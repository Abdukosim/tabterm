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
use alacritty_terminal::grid::{Dimensions, Grid, Scroll};
use alacritty_terminal::term::cell::Cell;
use alacritty_terminal::term::{Config, TermMode};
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

/// The screen and scrollback of an earlier connection, kept on a reconnect.
pub struct History(Grid<Cell>);

impl History {
    fn size(&self) -> Size {
        Size {
            cols: self.0.columns(),
            rows: self.0.screen_lines(),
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
    /// The process id of the program on the pseudo terminal.
    pid: Option<u32>,
    /// When something was last sent to the program.
    last_input: Mutex<std::time::Instant>,
    /// Texts that mean the server ended the session (from the gateway plugin).
    watch: Arc<Mutex<Vec<String>>>,
    closed: Arc<AtomicBool>,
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
        history: Option<History>,
        ctx: egui::Context,
    ) -> Result<Self> {
        Self::spawn_script(program, args, envs, scrollback, log, None, history, ctx)
    }

    /// Like `spawn`, and answers the prompts of `script` as they appear.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_script(
        program: &str,
        args: &[String],
        envs: &[(String, String)],
        scrollback: usize,
        log: Option<LogConfig>,
        script: Option<LoginScript>,
        history: Option<History>,
        ctx: egui::Context,
    ) -> Result<Self> {
        let size = history
            .as_ref()
            .map_or(Size { cols: 80, rows: 24 }, History::size);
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
        let pid = child.process_id();
        let mut terminal = Self::assemble(
            reader,
            writer,
            Some(pair.master),
            Some(killer),
            exit.clone(),
            size,
            scrollback,
            log,
            script,
            history,
            ctx.clone(),
        );

        terminal.pid = pid;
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
        history: Option<History>,
        ctx: egui::Context,
    ) -> Result<Self> {
        let port = line.open()?;
        let reader = port.try_clone()?;
        let size = history
            .as_ref()
            .map_or(Size { cols: 80, rows: 24 }, History::size);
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
            history,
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
        history: Option<History>,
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
        let mut screen = Term::new(config, &size, Listener(input.clone()));
        if let Some(history) = history {
            restore(&mut screen, history, scrollback);
        }
        let term = Arc::new(Mutex::new(screen));

        let stop = Arc::new(AtomicBool::new(false));
        let serial = master.is_none();
        let screen = term.clone();
        let status = exit.clone();
        let halt = stop.clone();
        let answers = input.clone();
        let conn = Arc::new(Mutex::new(ConnLog::new()));
        let record = conn.clone();
        let watch: Arc<Mutex<Vec<String>>> = Arc::default();
        let closed = Arc::new(AtomicBool::new(false));
        let (watching, ended) = (watch.clone(), closed.clone());
        std::thread::spawn(move || {
            let mut cleaner = crate::script::Cleaner::default();
            let mut recent = String::new();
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
                        let words = lock(&watching).clone();
                        if !words.is_empty() {
                            cleaner.push(&buffer[..n], &mut recent);
                            let extra = recent.chars().count().saturating_sub(600);
                            recent = recent.chars().skip(extra).collect();
                            let low = recent.to_lowercase();
                            if words.iter().any(|w| low.contains(&w.to_lowercase())) {
                                if !ended.swap(true, Ordering::Relaxed) {
                                    lock(&record).event("the server ended the session");
                                }
                                recent.clear();
                            }
                        }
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
                                let mut line = if step.send.as_str() == "{otp}" {
                                    match running.otp_code() {
                                        Some(code) => code.as_bytes().to_vec(),
                                        None => {
                                            lock(&record).event(
                                                "no TOTP secret in the KeePass entry: type the code yourself",
                                            );
                                            continue;
                                        }
                                    }
                                } else {
                                    step.send.as_bytes().to_vec()
                                };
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
            pid: None,
            last_input: Mutex::new(std::time::Instant::now()),
            watch,
            closed,
        }
    }

    /// The screen and scrollback, for the next connection of this tab to
    /// show above its own output. Leaves this terminal on its main screen.
    pub fn take_history(&self) -> History {
        let mut term = self.screen();
        if term.mode().contains(TermMode::ALT_SCREEN) {
            // A full-screen program (vim, mc, top) was open: keep what was
            // under it, which is where the scrollback is.
            term.swap_alt();
        }
        History(term.grid().clone())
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

    /// How long nothing has been sent to the program.
    pub fn quiet_for(&self) -> std::time::Duration {
        lock(&self.last_input).elapsed()
    }

    pub fn send(&self, bytes: impl Into<Vec<u8>>) {
        *lock(&self.last_input) = std::time::Instant::now();
        let _ = self.input.send(bytes.into());
    }

    /// Sends a text line by line, `delay_ms` apart, without holding up the window.
    pub fn send_slowly(&self, text: &str, delay_ms: u32) {
        *lock(&self.last_input) = std::time::Instant::now();
        let input = self.input.clone();
        let lines: Vec<String> = text.split_inclusive('\r').map(str::to_string).collect();
        std::thread::spawn(move || {
            for line in lines {
                if input.send(line.into_bytes()).is_err() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(u64::from(delay_ms)));
            }
        });
    }

    pub fn exit_code(&self) -> Option<u32> {
        *lock(&self.exit)
    }

    /// Sets the texts that mean the server ended the session.
    pub fn set_watch(&self, words: Vec<String>) {
        *lock(&self.watch) = words;
    }

    /// The server said it ended the session (and may wait for a key).
    pub fn ended_by_server(&self) -> bool {
        self.closed.load(Ordering::Relaxed)
    }

    /// How long this connection has existed.
    pub fn age(&self) -> std::time::Duration {
        self.started.elapsed()
    }

    pub fn is_running(&self) -> bool {
        self.exit_code().is_none()
    }

    /// A program started from the shell is running in it (an empty prompt is
    /// not worth a question when the tab is closed).
    pub fn has_child_process(&self) -> bool {
        let Some(pid) = self.pid else {
            return true;
        };
        use sysinfo::{Pid, ProcessesToUpdate, System};
        let Ok(mut system) = System::new() else {
            return true;
        };
        system.refresh_processes(ProcessesToUpdate::All, true);
        let shell = Pid::from_u32(pid);
        system
            .processes()
            .values()
            .any(|p| p.parent() == Some(shell))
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

/// Puts an earlier connection's lines into a new screen, with a line that
/// marks where the new connection starts.
fn restore(term: &mut Term<Listener>, history: History, scrollback: usize) {
    let mut grid = history.0;
    grid.update_history(scrollback);
    grid.scroll_display(Scroll::Bottom);
    // Drop the colours and character set the old connection left set.
    let point = grid.cursor.point;
    grid.cursor = Default::default();
    grid.cursor.point = point;
    grid.saved_cursor = grid.cursor.clone();
    let mut text = String::new();
    if point.column.0 > 0 {
        text.push_str("\r\n");
    }
    let time = chrono::Local::now().format("%H:%M:%S");
    text.push_str(&format!(
        "\x1b[2m──── {} {time} ────\x1b[0m\r\n\x1b[J",
        crate::lang::tr("reconnected")
    ));
    *term.grid_mut() = grid;
    let mut parser: Processor = Processor::new();
    parser.advance(term, text.as_bytes());
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.kill();
    }
}
