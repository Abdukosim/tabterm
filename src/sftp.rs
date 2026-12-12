//! A small SFTP (version 3) client that talks to `ssh -s <host> sftp`,
//! so keys, `~/.ssh/config` and host key checks are the same as for shells.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, anyhow, bail};

const INIT: u8 = 1;
const VERSION: u8 = 2;
const OPEN: u8 = 3;
const CLOSE: u8 = 4;
const READ: u8 = 5;
const WRITE: u8 = 6;
const LSTAT: u8 = 7;
const SETSTAT: u8 = 9;
const OPENDIR: u8 = 11;
const READDIR: u8 = 12;
const REMOVE: u8 = 13;
const MKDIR: u8 = 14;
const RMDIR: u8 = 15;
const REALPATH: u8 = 16;
const STAT: u8 = 17;
const RENAME: u8 = 18;
const STATUS: u8 = 101;
const HANDLE: u8 = 102;
const DATA: u8 = 103;
const NAME: u8 = 104;
const ATTRS: u8 = 105;

const STATUS_OK: u32 = 0;
const STATUS_EOF: u32 = 1;
const STATUS_NO_SUCH_FILE: u32 = 2;

const OPEN_READ: u32 = 0x01;
const OPEN_WRITE: u32 = 0x02;
const OPEN_CREATE: u32 = 0x08;
const OPEN_TRUNCATE: u32 = 0x10;

const CHUNK: u32 = 32 * 1024;
/// Requests in flight, which matters on links with high latency.
const READ_WINDOW: usize = 32;
const WRITE_WINDOW: usize = 16;
const MAX_PACKET: usize = 4 * 1024 * 1024;
const MAX_DEPTH: usize = 32;
/// The largest file that the built-in viewer and editor open.
pub const EDIT_LIMIT: u64 = 2 * 1024 * 1024;

/// A folder for temporary files that only this user can enter.
fn private_temp_dir() -> Result<std::path::PathBuf> {
    use std::sync::atomic::AtomicU64;
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "tabterm-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .create(&dir)
        .with_context(|| format!("cannot create {}", dir.display()))?;
    Ok(dir)
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Attributes {
    pub size: u64,
    pub permissions: u32,
    pub modified: u32,
}

impl Attributes {
    pub fn is_dir(&self) -> bool {
        self.permissions & 0o170000 == 0o040000
    }
    pub fn is_link(&self) -> bool {
        self.permissions & 0o170000 == 0o120000
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub attributes: Attributes,
}

/// Reports bytes moved and lets the user cancel.
pub struct Progress<'a> {
    pub cancel: &'a AtomicBool,
    pub report: &'a mut dyn FnMut(&str, u64, u64),
}

impl Progress<'_> {
    fn check(&self) -> Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            bail!("cancelled");
        }
        Ok(())
    }
}

#[derive(Default)]
struct Packet(Vec<u8>);

impl Packet {
    fn u32(mut self, v: u32) -> Self {
        self.0.extend(v.to_be_bytes());
        self
    }
    fn u64(mut self, v: u64) -> Self {
        self.0.extend(v.to_be_bytes());
        self
    }
    fn bytes(mut self, v: &[u8]) -> Self {
        self = self.u32(v.len() as u32);
        self.0.extend_from_slice(v);
        self
    }
    fn str(self, v: &str) -> Self {
        self.bytes(v.as_bytes())
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if n > self.0.len() {
            bail!("truncated SFTP packet");
        }
        let (head, tail) = self.0.split_at(n);
        self.0 = tail;
        Ok(head)
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into()?))
    }
    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_be_bytes(self.take(8)?.try_into()?))
    }
    fn bytes(&mut self) -> Result<&'a [u8]> {
        let n = self.u32()? as usize;
        self.take(n)
    }
    fn string(&mut self) -> Result<String> {
        Ok(String::from_utf8_lossy(self.bytes()?).into_owned())
    }
    fn attributes(&mut self) -> Result<Attributes> {
        let mut a = Attributes::default();
        let flags = self.u32()?;
        if flags & 0x1 != 0 {
            a.size = self.u64()?;
        }
        if flags & 0x2 != 0 {
            self.take(8)?;
        }
        if flags & 0x4 != 0 {
            a.permissions = self.u32()?;
        }
        if flags & 0x8 != 0 {
            self.u32()?;
            a.modified = self.u32()?;
        }
        if flags & 0x8000_0000 != 0 {
            for _ in 0..self.u32()? {
                self.bytes()?;
                self.bytes()?;
            }
        }
        Ok(a)
    }
}

pub fn join(dir: &str, name: &str) -> String {
    if dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}

pub fn parent(path: &str) -> String {
    match path.trim_end_matches('/').rsplit_once('/') {
        Some(("", _)) | None => "/".into(),
        Some((head, _)) => head.into(),
    }
}

/// A name from the server becomes a local file name only if it cannot
/// point anywhere outside the destination folder.
pub fn safe_local_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end();
    let device = ["CON", "PRN", "AUX", "NUL"]
        .iter()
        .any(|d| stem.eq_ignore_ascii_case(d))
        || (stem.len() == 4
            && stem.is_char_boundary(3)
            && (stem[..3].eq_ignore_ascii_case("COM") || stem[..3].eq_ignore_ascii_case("LPT"))
            && stem.as_bytes()[3].is_ascii_digit());
    let windows_unsafe = cfg!(windows)
        && (device
            || name.ends_with(['.', ' '])
            || name.contains([':', '*', '?', '"', '<', '>', '|']));
    !(name.is_empty()
        || name == "."
        || name == ".."
        || name.contains(['/', '\\'])
        || name.chars().any(char::is_control)
        || windows_unsafe)
}

pub struct Client<R, W> {
    reader: R,
    writer: W,
    next_id: u32,
}

impl<R: Read, W: Write> Client<R, W> {
    pub fn new(reader: R, writer: W) -> Result<Self> {
        let mut client = Self {
            reader,
            writer,
            next_id: 0,
        };
        client.write_packet(INIT, &3u32.to_be_bytes())?;
        let (kind, _) = client.read_packet()?;
        if kind != VERSION {
            bail!("the server does not speak SFTP");
        }
        Ok(client)
    }

    fn write_packet(&mut self, kind: u8, body: &[u8]) -> Result<()> {
        let mut out = Vec::with_capacity(body.len() + 5);
        out.extend((body.len() as u32 + 1).to_be_bytes());
        out.push(kind);
        out.extend_from_slice(body);
        self.writer.write_all(&out)?;
        self.writer.flush()?;
        Ok(())
    }

    fn read_packet(&mut self) -> Result<(u8, Vec<u8>)> {
        let mut head = [0u8; 4];
        self.reader
            .read_exact(&mut head)
            .context("connection closed")?;
        let length = u32::from_be_bytes(head) as usize;
        if length == 0 || length > MAX_PACKET {
            // Usually a login script that prints text on the server.
            bail!("unexpected data from the server");
        }
        let mut data = vec![0; length];
        self.reader.read_exact(&mut data)?;
        let kind = data.remove(0);
        Ok((kind, data))
    }

    fn send(&mut self, kind: u8, packet: Packet) -> Result<u32> {
        self.next_id = self.next_id.wrapping_add(1);
        let mut body = self.next_id.to_be_bytes().to_vec();
        body.extend(packet.0);
        self.write_packet(kind, &body)?;
        Ok(self.next_id)
    }

    /// Next reply as (kind, request id, rest).
    fn receive(&mut self) -> Result<(u8, u32, Vec<u8>)> {
        let (kind, mut data) = self.read_packet()?;
        if data.len() < 4 {
            bail!("truncated SFTP packet");
        }
        let rest = data.split_off(4);
        Ok((
            kind,
            u32::from_be_bytes(data.try_into().unwrap_or_default()),
            rest,
        ))
    }

    fn call(&mut self, kind: u8, packet: Packet) -> Result<(u8, Vec<u8>)> {
        let id = self.send(kind, packet)?;
        loop {
            // A failed transfer leaves replies queued: skip those.
            let (kind, reply_id, data) = self.receive()?;
            if reply_id == id {
                return Ok((kind, data));
            }
        }
    }

    fn status(data: &[u8]) -> Result<(u32, String)> {
        let mut r = Reader(data);
        let code = r.u32()?;
        let message = r.string().unwrap_or_default();
        Ok((code, message))
    }

    fn failure(kind: u8, data: &[u8]) -> anyhow::Error {
        match Self::status(data) {
            Ok((code, message)) if kind == STATUS => anyhow!("{message} (SFTP status {code})"),
            _ => anyhow!("unexpected SFTP reply"),
        }
    }

    fn expect_ok(&mut self, kind: u8, packet: Packet) -> Result<()> {
        let (kind, data) = self.call(kind, packet)?;
        if kind == STATUS && Self::status(&data)?.0 == STATUS_OK {
            return Ok(());
        }
        Err(Self::failure(kind, &data))
    }

    fn expect_handle(&mut self, kind: u8, packet: Packet) -> Result<Vec<u8>> {
        let (kind, data) = self.call(kind, packet)?;
        if kind == HANDLE {
            return Ok(Reader(&data).bytes()?.to_vec());
        }
        Err(Self::failure(kind, &data))
    }

    fn close(&mut self, handle: &[u8]) -> Result<()> {
        self.expect_ok(CLOSE, Packet::default().bytes(handle))
    }

    pub fn real_path(&mut self, path: &str) -> Result<String> {
        let (kind, data) = self.call(REALPATH, Packet::default().str(path))?;
        if kind == NAME {
            let mut r = Reader(&data);
            if r.u32()? >= 1 {
                return r.string();
            }
        }
        Err(Self::failure(kind, &data))
    }

    fn attributes(&mut self, request: u8, path: &str) -> Result<Option<Attributes>> {
        let (kind, data) = self.call(request, Packet::default().str(path))?;
        match kind {
            ATTRS => Ok(Some(Reader(&data).attributes()?)),
            STATUS if Self::status(&data)?.0 == STATUS_NO_SUCH_FILE => Ok(None),
            _ => Err(Self::failure(kind, &data)),
        }
    }

    /// Follows symbolic links.
    pub fn stat(&mut self, path: &str) -> Result<Option<Attributes>> {
        self.attributes(STAT, path)
    }

    pub fn exists(&mut self, path: &str) -> Result<bool> {
        Ok(self.attributes(LSTAT, path)?.is_some())
    }

    pub fn list(&mut self, path: &str) -> Result<Vec<Entry>> {
        let handle = self.expect_handle(OPENDIR, Packet::default().str(path))?;
        let mut entries = Vec::new();
        loop {
            let (kind, data) = self.call(READDIR, Packet::default().bytes(&handle))?;
            if kind == STATUS && Self::status(&data)?.0 == STATUS_EOF {
                break;
            }
            if kind != NAME {
                return Err(Self::failure(kind, &data));
            }
            let mut r = Reader(&data);
            for _ in 0..r.u32()? {
                let name = r.string()?;
                r.bytes()?; // The `ls -l` style line.
                let attributes = r.attributes()?;
                if name != "." && name != ".." {
                    entries.push(Entry { name, attributes });
                }
            }
        }
        self.close(&handle)?;
        Ok(entries)
    }

    pub fn mkdir(&mut self, path: &str) -> Result<()> {
        self.expect_ok(MKDIR, Packet::default().str(path).u32(0))
    }

    pub fn rename(&mut self, from: &str, to: &str) -> Result<()> {
        self.expect_ok(RENAME, Packet::default().str(from).str(to))
    }

    pub fn remove_file(&mut self, path: &str) -> Result<()> {
        self.expect_ok(REMOVE, Packet::default().str(path))
    }

    /// Only removes empty folders.
    pub fn remove_dir(&mut self, path: &str) -> Result<()> {
        self.expect_ok(RMDIR, Packet::default().str(path))
    }

    pub fn set_permissions(&mut self, path: &str, mode: u32) -> Result<()> {
        // Flag 4: only the permissions follow.
        self.expect_ok(SETSTAT, Packet::default().str(path).u32(0x4).u32(mode))
    }

    /// Deletes a file, a link or a folder with everything in it.
    /// Links are removed themselves, never what they point to.
    pub fn remove_all(&mut self, path: &str, progress: &mut Progress) -> Result<()> {
        self.remove_at(path, progress, 0)
    }

    fn remove_at(&mut self, path: &str, progress: &mut Progress, depth: usize) -> Result<()> {
        progress.check()?;
        (progress.report)(path, 0, 0);
        let attributes = self
            .attributes(LSTAT, path)?
            .context("file no longer exists")?;
        if !attributes.is_dir() {
            return self.remove_file(path);
        }
        if depth > MAX_DEPTH {
            bail!("folders are nested too deeply: {path}");
        }
        for entry in self.list(path)? {
            // A name with a slash would lead out of this folder.
            if entry.name.contains('/') {
                bail!("unexpected file name from the server");
            }
            self.remove_at(&join(path, &entry.name), progress, depth + 1)?;
        }
        self.remove_dir(path)
    }

    fn download_file(&mut self, remote: &str, local: &Path, progress: &mut Progress) -> Result<()> {
        let total = self.stat(remote)?.map_or(0, |a| a.size);
        let handle =
            self.expect_handle(OPEN, Packet::default().str(remote).u32(OPEN_READ).u32(0))?;
        let mut part = local.as_os_str().to_owned();
        part.push(".part");
        let part = std::path::PathBuf::from(part);
        let result = self.receive_into(&handle, &part, remote, total, progress);
        if result.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        result?;
        self.close(&handle)?;
        std::fs::rename(&part, local)?;
        Ok(())
    }

    fn receive_into(
        &mut self,
        handle: &[u8],
        part: &Path,
        name: &str,
        total: u64,
        progress: &mut Progress,
    ) -> Result<()> {
        let mut file = std::fs::File::create(part)
            .with_context(|| format!("cannot write {}", part.display()))?;
        let read = |client: &mut Self, offset: u64, length: u32| {
            client.send(
                READ,
                Packet::default().bytes(handle).u64(offset).u32(length),
            )
        };
        let mut pending: HashMap<u32, (u64, u32)> = HashMap::new();
        let (mut next, mut done, mut end) = (0u64, 0u64, false);
        loop {
            progress.check()?;
            while !end && pending.len() < READ_WINDOW {
                let id = read(self, next, CHUNK)?;
                pending.insert(id, (next, CHUNK));
                next += u64::from(CHUNK);
            }
            if pending.is_empty() {
                return Ok(());
            }
            let (kind, id, data) = self.receive()?;
            let (offset, length) = pending.remove(&id).context("unknown SFTP reply")?;
            match kind {
                DATA => {
                    let bytes = Reader(&data).bytes()?;
                    if bytes.is_empty() || bytes.len() > length as usize {
                        bail!("bad data length from the server");
                    }
                    file.seek(SeekFrom::Start(offset))?;
                    file.write_all(bytes)?;
                    done += bytes.len() as u64;
                    (progress.report)(name, done, total);
                    // A short read: ask for the rest of this block.
                    let got = bytes.len() as u32;
                    if got < length {
                        let rest = (offset + u64::from(got), length - got);
                        let id = read(self, rest.0, rest.1)?;
                        pending.insert(id, rest);
                    }
                }
                STATUS if Self::status(&data)?.0 == STATUS_EOF => end = true,
                _ => return Err(Self::failure(kind, &data)),
            }
        }
    }

    fn upload_file(&mut self, local: &Path, remote: &str, progress: &mut Progress) -> Result<()> {
        let mut file = std::fs::File::open(local)
            .with_context(|| format!("cannot read {}", local.display()))?;
        let total = file.metadata()?.len();
        let handle = self.expect_handle(
            OPEN,
            Packet::default()
                .str(remote)
                .u32(OPEN_WRITE | OPEN_CREATE | OPEN_TRUNCATE)
                .u32(0),
        )?;
        let mut buffer = vec![0; CHUNK as usize];
        let mut pending: HashMap<u32, u64> = HashMap::new();
        let (mut offset, mut done, mut end) = (0u64, 0u64, false);
        loop {
            progress.check()?;
            while !end && pending.len() < WRITE_WINDOW {
                let n = file.read(&mut buffer)?;
                if n == 0 {
                    end = true;
                    break;
                }
                let packet = Packet::default()
                    .bytes(&handle)
                    .u64(offset)
                    .bytes(&buffer[..n]);
                pending.insert(self.send(WRITE, packet)?, n as u64);
                offset += n as u64;
            }
            if pending.is_empty() {
                break;
            }
            let (kind, id, data) = self.receive()?;
            let length = pending.remove(&id).context("unknown SFTP reply")?;
            if kind != STATUS || Self::status(&data)?.0 != STATUS_OK {
                return Err(Self::failure(kind, &data));
            }
            done += length;
            (progress.report)(remote, done, total);
        }
        self.close(&handle)
    }

    /// Reads a small file into memory.
    pub fn read_file(
        &mut self,
        remote: &str,
        limit: u64,
        progress: &mut Progress,
    ) -> Result<Vec<u8>> {
        let size = self.stat(remote)?.map_or(0, |a| a.size);
        if size > limit {
            bail!("the file is larger than {} MB", limit / (1024 * 1024));
        }
        let dir = private_temp_dir()?;
        let temp = dir.join("file");
        let result = self
            .download_file(remote, &temp, progress)
            .and_then(|()| std::fs::read(&temp).map_err(Into::into));
        let _ = std::fs::remove_dir_all(&dir);
        result
    }

    /// Replaces the contents of a remote file (its rights stay as they are).
    pub fn write_file(&mut self, remote: &str, data: &[u8], progress: &mut Progress) -> Result<()> {
        let dir = private_temp_dir()?;
        let temp = dir.join("file");
        let result = std::fs::write(&temp, data)
            .map_err(anyhow::Error::from)
            .and_then(|()| self.upload_file(&temp, remote, progress));
        let _ = std::fs::remove_dir_all(&dir);
        result
    }

    /// Downloads a file or a whole folder into `local_dir`.
    /// Returns the number of items skipped (links and unsafe names).
    pub fn download(
        &mut self,
        remote: &str,
        name: &str,
        local_dir: &Path,
        progress: &mut Progress,
    ) -> Result<usize> {
        self.download_at(remote, name, local_dir, progress, 0)
    }

    fn download_at(
        &mut self,
        remote: &str,
        name: &str,
        local_dir: &Path,
        progress: &mut Progress,
        depth: usize,
    ) -> Result<usize> {
        progress.check()?;
        if !safe_local_name(name) || depth > MAX_DEPTH {
            return Ok(1);
        }
        let local = local_dir.join(name);
        let attributes = self.stat(remote)?.context("file no longer exists")?;
        if !attributes.is_dir() {
            self.download_file(remote, &local, progress)?;
            return Ok(0);
        }
        std::fs::create_dir_all(&local)?;
        let mut skipped = 0;
        for entry in self.list(remote)? {
            // Links inside a folder could loop or lead anywhere.
            if entry.attributes.is_link() {
                skipped += 1;
                continue;
            }
            let child = join(remote, &entry.name);
            skipped += self.download_at(&child, &entry.name, &local, progress, depth + 1)?;
        }
        Ok(skipped)
    }

    /// Uploads a file or a whole folder to the path `remote`.
    pub fn upload(&mut self, local: &Path, remote: &str, progress: &mut Progress) -> Result<usize> {
        self.upload_at(local, remote, progress, 0)
    }

    fn upload_at(
        &mut self,
        local: &Path,
        remote: &str,
        progress: &mut Progress,
        depth: usize,
    ) -> Result<usize> {
        progress.check()?;
        if depth > MAX_DEPTH {
            return Ok(1);
        }
        if !local.is_dir() {
            self.upload_file(local, remote, progress)?;
            return Ok(0);
        }
        if self.stat(remote)?.is_none() {
            self.mkdir(remote)?;
        }
        let mut skipped = 0;
        for entry in std::fs::read_dir(local)? {
            let entry = entry?;
            let name = entry.file_name().into_string();
            match name {
                Ok(name) if !entry.file_type()?.is_symlink() => {
                    let to = join(remote, &name);
                    skipped += self.upload_at(&entry.path(), &to, progress, depth + 1)?;
                }
                _ => skipped += 1,
            }
        }
        Ok(skipped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        assert_eq!(join("/", "a"), "/a");
        assert_eq!(join("/x", "a"), "/x/a");
        assert_eq!(parent("/x/a"), "/x");
        assert_eq!(parent("/x"), "/");
        assert_eq!(parent("/"), "/");
    }

    #[test]
    fn hostile_names_are_rejected() {
        for bad in ["", ".", "..", "a/b", "..\\x", "a\nb"] {
            assert!(!safe_local_name(bad), "{bad:?}");
        }
        assert!(safe_local_name("report 2026.txt"));
        assert!(safe_local_name(".bashrc"));
    }

    #[test]
    fn truncated_packets_are_errors() {
        assert!(Reader(&[0, 0, 0, 9, 1]).bytes().is_err());
    }

    /// Runs against OpenSSH's real server when it is installed.
    #[cfg(unix)]
    #[test]
    fn against_openssh_sftp_server() {
        use std::process::{Command, Stdio};

        let server = "/usr/lib/openssh/sftp-server";
        if !Path::new(server).exists() {
            return;
        }
        let root = std::env::temp_dir().join(format!("tabterm-sftp-{}", std::process::id()));
        let (src, remote, back) = (root.join("src"), root.join("remote"), root.join("back"));
        for dir in [&src.join("tree/sub"), &remote, &back] {
            std::fs::create_dir_all(dir).unwrap();
        }
        // Larger than many request windows, with a recognisable pattern.
        let big: Vec<u8> = (0..5_000_000u32).map(|i| (i * 7 % 251) as u8).collect();
        std::fs::write(src.join("tree/big.bin"), &big).unwrap();
        std::fs::write(src.join("tree/sub/empty"), b"").unwrap();

        let mut child = Command::new(server)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut client =
            Client::new(child.stdout.take().unwrap(), child.stdin.take().unwrap()).unwrap();
        let cancel = AtomicBool::new(false);
        let mut report = |_: &str, _: u64, _: u64| {};
        let mut progress = Progress {
            cancel: &cancel,
            report: &mut report,
        };
        let base = remote.to_str().unwrap();
        let tree = join(base, "tree");
        client
            .upload(&src.join("tree"), &tree, &mut progress)
            .unwrap();
        assert_eq!(std::fs::read(remote.join("tree/big.bin")).unwrap(), big);

        let skipped = client
            .download(&tree, "tree", &back, &mut progress)
            .unwrap();
        assert_eq!(skipped, 0);
        assert_eq!(std::fs::read(back.join("tree/big.bin")).unwrap(), big);
        assert_eq!(std::fs::read(back.join("tree/sub/empty")).unwrap(), b"");
        assert!(!back.join("tree/big.bin.part").exists());

        let new = join(base, "new");
        client.mkdir(&new).unwrap();
        let renamed = join(base, "renamed");
        client.rename(&new, &renamed).unwrap();
        assert!(client.exists(&renamed).unwrap());
        assert!(client.remove_dir(&tree).is_err(), "not empty");
        client.remove_dir(&renamed).unwrap();
        assert!(!client.exists(&renamed).unwrap());
        let names: Vec<String> = client
            .list(base)
            .unwrap()
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert_eq!(names, ["tree"]);
        assert!(client.list(&join(base, "missing")).is_err());

        // The viewer and editor: read, replace, refuse big files.
        let note = join(base, "note.txt");
        std::fs::write(remote.join("note.txt"), "one\r\ntwo\r\n").unwrap();
        assert_eq!(
            client.read_file(&note, EDIT_LIMIT, &mut progress).unwrap(),
            b"one\r\ntwo\r\n"
        );
        client
            .write_file(&note, b"changed\n", &mut progress)
            .unwrap();
        assert_eq!(
            std::fs::read(remote.join("note.txt")).unwrap(),
            b"changed\n"
        );
        assert!(
            client
                .read_file(&join(base, "tree/big.bin"), EDIT_LIMIT, &mut progress)
                .is_err()
        );
        assert!(
            std::fs::read_dir(std::env::temp_dir())
                .unwrap()
                .filter_map(Result::ok)
                .all(|e| !e
                    .file_name()
                    .to_string_lossy()
                    .starts_with(&format!("tabterm-{}-", std::process::id()))),
            "temporary files are removed"
        );
        std::fs::remove_file(remote.join("note.txt")).unwrap();

        let file = join(base, "tree/big.bin");
        client.set_permissions(&file, 0o600).unwrap();
        let mode = client.stat(&file).unwrap().unwrap().permissions;
        assert_eq!(mode & 0o7777, 0o600);

        // Deleting a folder takes its contents but not the targets of links.
        std::fs::create_dir_all(remote.join("doomed/sub")).unwrap();
        std::fs::write(remote.join("doomed/sub/f"), b"x").unwrap();
        std::os::unix::fs::symlink(remote.join("tree"), remote.join("doomed/link")).unwrap();
        client
            .remove_all(&join(base, "doomed"), &mut progress)
            .unwrap();
        assert!(!remote.join("doomed").exists());
        assert_eq!(std::fs::read(remote.join("tree/big.bin")).unwrap(), big);

        // A transfer that fails half way must not break the session.
        if Path::new("/dev/full").exists() {
            let big_file = src.join("tree/big.bin");
            assert!(
                client
                    .upload(&big_file, "/dev/full", &mut progress)
                    .is_err()
            );
            assert_eq!(client.list(base).unwrap().len(), 1);
        }

        drop(client);
        child.wait().unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }
}
