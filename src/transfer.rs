//! Runs one SFTP connection on its own thread.

use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use eframe::egui;

use crate::config::Session;
use crate::offer::{self, Offer};
use crate::sftp::{self, Client, Entry, Progress};
use crate::ssh;

#[derive(Clone)]
pub enum Request {
    /// `None` opens the home folder.
    List(Option<String>),
    Download {
        /// (remote path, name)
        items: Vec<(String, String)>,
        to: PathBuf,
        overwrite: bool,
    },
    Upload {
        files: Vec<PathBuf>,
        to: String,
        overwrite: bool,
    },
    Mkdir(String),
    Rename(String, String),
    /// Folders go with everything in them.
    Delete(Vec<String>),
    Chmod(Vec<String>, u32),
    /// The contents of a small file, for the viewer and editor.
    Read(String),
    /// New contents for a file.
    Write(String, Vec<u8>),
}

pub enum Reply {
    Listing(String, Vec<Entry>),
    Progress(String, u64, u64),
    Content(String, Vec<u8>),
    /// These targets exist; send the request again to overwrite them.
    Exists(Vec<String>, Request),
    Finished(String),
    Failed(String),
    Disconnected(String),
}

pub struct Connection {
    requests: Sender<Request>,
    pub replies: Receiver<Reply>,
    pub cancel: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
    _offer: Option<Offer>,
}

fn command(session: &Session, offer: Option<&Offer>, sudo: Option<&str>) -> Result<Command> {
    let mut command = Command::new("ssh");
    let args = match sudo {
        Some(server) => ssh::sftp_sudo_args(session, server)?,
        None => ssh::sftp_args(session)?,
    };
    command
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // There is no terminal, so passwords are asked in a window.
    match offer {
        Some(offer) => command.envs(offer.envs().iter().cloned()),
        None => command.envs(offer::window_prompts()),
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    Ok(command)
}

type Sftp = Client<ChildStdout, ChildStdin>;

impl Connection {
    /// `sudo`: the sudo password and the path of the remote file server (empty:
    /// find it); the files are then served by a root process. `first` are the
    /// requests to send at the start (none: list the home folder).
    pub fn open(
        session: &Session,
        offer: Option<Offer>,
        ctx: egui::Context,
        sudo: Option<(&str, &str)>,
        first: Vec<Request>,
    ) -> Result<Self> {
        let mut child = command(session, offer.as_ref(), sudo.map(|(_, server)| server))?
            .spawn()
            .context("cannot start `ssh`")?;
        let mut stdin = child.stdin.take().context("no stdin")?;
        if let Some((password, _)) = sudo {
            use std::io::Write;
            if password.contains(['\n', '\r']) {
                bail!("the password cannot hold a line break");
            }
            // The first line of the input is the password; `sudo` never sees it
            // on a command line.
            writeln!(stdin, "{password}").context("cannot start sudo")?;
        }
        let stdout = child.stdout.take().context("no stdout")?;
        let mut stderr = child.stderr.take().context("no stderr")?;

        let errors = Arc::new(Mutex::new(String::new()));
        let collected = errors.clone();
        let log = std::thread::spawn(move || {
            use std::io::Read;
            let mut buffer = [0u8; 1024];
            while let Ok(n @ 1..) = stderr.read(&mut buffer) {
                let mut text = collected.lock().unwrap_or_else(|e| e.into_inner());
                text.push_str(&String::from_utf8_lossy(&buffer[..n]));
                // Keep only the end.
                while text.len() > 2000 {
                    text.remove(0);
                }
            }
        });

        let (requests, queue) = channel::<Request>();
        let (sender, replies) = channel::<Reply>();
        let cancel = Arc::new(AtomicBool::new(false));
        let child = Arc::new(Mutex::new(Some(child)));

        let flag = cancel.clone();
        let process = child.clone();
        std::thread::spawn(move || {
            let send = |reply: Reply| {
                let _ = sender.send(reply);
                ctx.request_repaint();
            };
            let result = Client::new(stdout, stdin).and_then(|mut client| {
                for request in queue {
                    flag.store(false, Ordering::Relaxed);
                    match handle(&mut client, request, &flag, &send) {
                        Ok(()) => {}
                        // Replies may be half read: the connection is unusable.
                        Err(e) if flag.load(Ordering::Relaxed) => return Err(e),
                        Err(e) => send(Reply::Failed(format!("{e:#}"))),
                    }
                }
                Ok(())
            });
            if let Err(e) = result {
                if let Some(mut child) = process.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                let _ = log.join();
                let ssh = errors.lock().unwrap_or_else(|e| e.into_inner()).clone();
                send(Reply::Disconnected(format!("{e:#}\n{}", ssh.trim())));
            }
        });

        let connection = Self {
            requests,
            replies,
            cancel,
            child,
            _offer: offer,
        };
        if first.is_empty() {
            connection.send(Request::List(None))?;
        }
        for request in first {
            connection.send(request)?;
        }
        Ok(connection)
    }

    pub fn send(&self, request: Request) -> Result<()> {
        self.requests
            .send(request)
            .map_err(|_| anyhow!("not connected"))
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(mut child) = self.child.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn handle(
    client: &mut Sftp,
    request: Request,
    cancel: &AtomicBool,
    send: &dyn Fn(Reply),
) -> Result<()> {
    let mut last = Instant::now();
    let mut report = |name: &str, done: u64, total: u64| {
        if last.elapsed() > Duration::from_millis(100) {
            last = Instant::now();
            send(Reply::Progress(name.to_string(), done, total));
        }
    };
    let mut progress = Progress {
        cancel,
        report: &mut report,
    };
    let summary = |what: &str, count: usize, skipped: usize| {
        let mut text = format!("{what} {count} item(s)");
        if skipped > 0 {
            text += &format!(", skipped {skipped} link(s) or unsafe name(s)");
        }
        Reply::Finished(text)
    };

    match request {
        Request::List(path) => {
            let path = client.real_path(path.as_deref().unwrap_or("."))?;
            let mut entries = client.list(&path)?;
            // Show a link to a folder as a folder.
            for entry in &mut entries {
                if entry.attributes.is_link()
                    && let Ok(Some(target)) = client.stat(&sftp::join(&path, &entry.name))
                {
                    entry.attributes = target;
                }
            }
            entries.sort_by_key(|e| (!e.attributes.is_dir(), e.name.to_lowercase()));
            send(Reply::Listing(path, entries));
        }
        Request::Download {
            items,
            to,
            overwrite,
        } => {
            let existing: Vec<String> = items
                .iter()
                .filter(|(_, name)| sftp::safe_local_name(name) && to.join(name).exists())
                .map(|(_, name)| name.clone())
                .collect();
            if !overwrite && !existing.is_empty() {
                let again = Request::Download {
                    items,
                    to,
                    overwrite: true,
                };
                send(Reply::Exists(existing, again));
                return Ok(());
            }
            let mut skipped = 0;
            for (path, name) in &items {
                skipped += client.download(path, name, &to, &mut progress)?;
            }
            send(summary("Downloaded", items.len(), skipped));
        }
        Request::Upload {
            files,
            to,
            overwrite,
        } => {
            let mut targets = Vec::new();
            for file in &files {
                let name = file
                    .file_name()
                    .and_then(|n| n.to_str())
                    .context("file name is not valid text")?;
                targets.push((file.clone(), name.to_string(), sftp::join(&to, name)));
            }
            if !overwrite {
                let mut existing = Vec::new();
                for (_, name, target) in &targets {
                    if client.exists(target)? {
                        existing.push(name.clone());
                    }
                }
                if !existing.is_empty() {
                    let again = Request::Upload {
                        files,
                        to,
                        overwrite: true,
                    };
                    send(Reply::Exists(existing, again));
                    return Ok(());
                }
            }
            let mut skipped = 0;
            for (file, _, target) in &targets {
                skipped += client.upload(file, target, &mut progress)?;
            }
            send(summary("Uploaded", targets.len(), skipped));
        }
        Request::Mkdir(path) => {
            client.mkdir(&path)?;
            send(Reply::Finished("Folder created".into()));
        }
        Request::Rename(from, to) => {
            client.rename(&from, &to)?;
            send(Reply::Finished("Renamed".into()));
        }
        Request::Delete(items) => {
            for path in &items {
                client.remove_all(path, &mut progress)?;
            }
            send(summary("Deleted", items.len(), 0));
        }
        Request::Read(path) => {
            let data = client.read_file(&path, sftp::EDIT_LIMIT, &mut progress)?;
            send(Reply::Content(path, data));
        }
        Request::Write(path, data) => {
            client.write_file(&path, &data, &mut progress)?;
            send(Reply::Finished(format!("Saved {path}")));
        }
        Request::Chmod(paths, mode) => {
            for path in &paths {
                client.set_permissions(path, mode)?;
            }
            send(summary("Changed permissions of", paths.len(), 0));
        }
    }
    Ok(())
}
