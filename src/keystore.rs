//! Passwords live in a KeePass database (`.kdbx`), never in tabterm's files.
//!
//! The database usually holds more than server passwords, so every write
//! starts from the file as it is on disk now, is checked by reading it back,
//! keeps the previous file as `.bak` and replaces the original in one step.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use keepass::config::{DatabaseConfig, KdfConfig};
use keepass::db::{EntryId, GroupRef};
use keepass::{Database, DatabaseKey, DatabaseVersion};
use zeroize::Zeroizing;

/// Group that receives the entries created by tabterm.
const GROUP: &str = "tabterm";

/// One entry, without its password.
pub struct Found {
    pub id: String,
    pub title: String,
    pub user: String,
    /// Group path inside the database.
    pub group: String,
    pub url: String,
    pub tags: Vec<String>,
}

impl Found {
    pub fn has_tag(&self, tag: &str) -> bool {
        !tag.is_empty() && self.tags.iter().any(|t| t.eq_ignore_ascii_case(tag))
    }

    /// Host and port the entry stands for: its URL, else its title.
    pub fn target(&self) -> Option<(String, u16)> {
        let url = self.url.trim();
        let text = if url.is_empty() {
            self.title.trim()
        } else {
            url
        };
        let text = text.split_once("://").map_or(text, |(_, rest)| rest);
        let text = text.split(['/', '?', '#']).next().unwrap_or("");
        let text = text.rsplit_once('@').map_or(text, |(_, rest)| rest);
        let (host, port) = if let Some(inner) = text.strip_prefix('[') {
            let (host, tail) = inner.split_once(']')?;
            (
                host,
                tail.strip_prefix(':')
                    .map_or(Some(22), |p| p.parse().ok())?,
            )
        } else if text.matches(':').count() == 1 {
            let (host, port) = text.split_once(':')?;
            (host, port.parse().ok()?)
        } else {
            (text, 22)
        };
        let valid = !host.is_empty()
            && port != 0
            && !host.starts_with('-')
            && host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'));
        valid.then(|| (host.to_string(), port))
    }
}

/// An unlocked database.
pub struct KeePass {
    path: PathBuf,
    password: Zeroizing<String>,
    /// Empty for a database without a key file.
    key_file: String,
    db: Database,
    /// The file as last read or written.
    image: Vec<u8>,
}

fn key(password: &str, key_file: &str) -> Result<DatabaseKey> {
    let mut key = DatabaseKey::new();
    // An empty password with a key file means "key file only".
    if !password.is_empty() || key_file.is_empty() {
        key = key.with_password(password);
    }
    if !key_file.is_empty() {
        let mut file =
            fs::File::open(key_file).with_context(|| format!("cannot read {key_file}"))?;
        key = key.with_keyfile(&mut file)?;
    }
    Ok(key)
}

fn parse(data: &[u8], password: &str, key_file: &str) -> Result<Database> {
    Database::parse(data, key(password, key_file)?)
        .map_err(|e| anyhow!("cannot open the database (wrong password or key file?): {e}"))
}

fn read(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).with_context(|| format!("cannot read {}", path.display()))
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

fn id_of(text: &str) -> Option<EntryId> {
    uuid::Uuid::parse_str(text).ok().map(EntryId::from_uuid)
}

/// Writes a private file and flushes it to disk.
fn write_new(path: &Path, data: &[u8]) -> Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .with_context(|| format!("cannot write {}", path.display()))?;
    file.write_all(data)?;
    file.sync_all()?;
    Ok(())
}

impl KeePass {
    pub fn open(path: &Path, password: &str, key_file: &str) -> Result<Self> {
        let image = read(path)?;
        let db = parse(&image, password, key_file)?;
        Ok(Self {
            path: path.to_path_buf(),
            password: Zeroizing::new(password.to_string()),
            key_file: key_file.to_string(),
            db,
            image,
        })
    }

    /// Makes a new database. An existing file is never overwritten.
    pub fn create(path: &Path, password: &str) -> Result<Self> {
        if path.exists() {
            bail!("{} already exists", path.display());
        }
        let mut config = DatabaseConfig::default();
        // The library's default is much too cheap to attack.
        if let KdfConfig::Argon2 { version, .. } = config.kdf_config {
            config.kdf_config = KdfConfig::Argon2id {
                iterations: 10,
                memory: 64 * 1024 * 1024,
                parallelism: 2,
                version,
            };
        }
        let mut db = Database::with_config(config);
        db.root_mut().name = "Passwords".into();
        let mut image = Vec::new();
        db.save(&mut image, key(password, "")?)?;
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            fs::create_dir_all(dir)?;
        }
        write_new(path, &image)?;
        Self::open(path, password, "")
    }

    /// The password the database was opened with.
    pub fn database_password(&self) -> &str {
        &self.password
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Older formats can be read but not saved.
    pub fn writable(&self) -> bool {
        matches!(self.db.config.version, DatabaseVersion::KDB4(_))
    }

    /// Picks up changes made by another program, such as KeePassXC.
    pub fn refresh(&mut self) -> Result<()> {
        let image = read(&self.path)?;
        if image != self.image {
            self.db = parse(&image, &self.password, &self.key_file)?;
            self.image = image;
        }
        Ok(())
    }

    /// Entries outside the recycle bin, sorted by title.
    pub fn entries(&self) -> Vec<Found> {
        fn walk(group: GroupRef<'_>, path: &str, bin: Option<uuid::Uuid>, out: &mut Vec<Found>) {
            for entry in group.entries() {
                out.push(Found {
                    id: entry.id().uuid().to_string(),
                    title: entry.get_title().unwrap_or_default().to_string(),
                    user: entry.get_username().unwrap_or_default().to_string(),
                    group: path.to_string(),
                    url: entry.get_url().unwrap_or_default().to_string(),
                    tags: entry.tags.clone(),
                });
            }
            for child in group.groups() {
                if Some(child.id().uuid()) != bin {
                    let path = if path.is_empty() {
                        child.name.clone()
                    } else {
                        format!("{path}/{}", child.name)
                    };
                    walk(child, &path, bin, out);
                }
            }
        }
        let bin = self.db.recycle_bin().map(|g| g.id().uuid());
        let mut out = Vec::new();
        walk(self.db.root(), "", bin, &mut out);
        out.sort_by_key(|f| f.title.to_lowercase());
        out
    }

    pub fn password(&self, id: &str) -> Option<Zeroizing<String>> {
        let entry = self.db.entry(id_of(id)?)?;
        entry.get_password().map(|p| Zeroizing::new(p.to_string()))
    }

    /// The one-time code generator of an entry (its `TimeOtp-Secret-Base32`
    /// field, and `TimeOtp-Length`, `TimeOtp-Period`, `TimeOtp-Algorithm`).
    pub fn otp(&self, id: &str) -> Option<crate::totp::Totp> {
        let entry = self.db.entry(id_of(id)?)?;
        let field = |name: &str| entry.get(name).unwrap_or_default();
        crate::totp::Totp::new(
            field("TimeOtp-Secret-Base32"),
            field("TimeOtp-Length"),
            field("TimeOtp-Period"),
            field("TimeOtp-Algorithm"),
        )
    }

    /// Changes the password of `existing`, or adds an entry if there is none.
    /// Returns the id of the entry.
    pub fn store(
        &mut self,
        existing: &str,
        title: &str,
        user: &str,
        url: &str,
        password: &str,
        tag: &str,
    ) -> Result<String> {
        let (before, mut db) = self.writable_copy()?;

        let found = id_of(existing).filter(|&id| db.entry(id).is_some());
        let id = match found {
            Some(id) => {
                // The old password stays in the entry's history.
                if let Some(mut entry) = db.entry_mut(id) {
                    entry.edit_tracking(|e| e.set_protected("Password", password));
                }
                id
            }
            None => {
                let mut root = db.root_mut();
                let group = match root.as_ref().group_by_name(GROUP).map(|g| g.id()) {
                    Some(id) => id,
                    None => {
                        let mut group = root.add_group();
                        group.name = GROUP.into();
                        group.id()
                    }
                };
                let mut group = db.group_mut(group).context("group disappeared")?;
                let mut entry = group.add_entry();
                entry.set_unprotected("Title", title);
                entry.set_unprotected("UserName", user);
                entry.set_unprotected("URL", url);
                entry.set_protected("Password", password);
                if !tag.is_empty() {
                    entry.tags = vec![tag.to_string()];
                }
                entry.id()
            }
        };
        self.commit(before, db, id, Some(password))
    }

    /// Adds or removes a tag on an entry, keeping its other tags.
    /// Writes the one-time code key into an entry.
    pub fn set_otp(&mut self, id: &str, key: &crate::totp::Import) -> Result<()> {
        let (before, mut db) = self.writable_copy()?;
        let entry_id = id_of(id)
            .filter(|&i| db.entry(i).is_some())
            .context("the entry no longer exists")?;
        if let Some(mut entry) = db.entry_mut(entry_id) {
            entry.edit_tracking(|e| {
                for (name, value) in key.fields() {
                    if name == "TimeOtp-Secret-Base32" {
                        e.set_protected(name, value);
                    } else {
                        e.set_unprotected(name, value);
                    }
                }
            });
        }
        self.commit(before, db, entry_id, None).map(|_| ())
    }

    pub fn set_tag(&mut self, id: &str, tag: &str, on: bool) -> Result<()> {
        let (before, mut db) = self.writable_copy()?;
        let entry_id = id_of(id)
            .filter(|&i| db.entry(i).is_some())
            .context("the entry no longer exists")?;
        if let Some(mut entry) = db.entry_mut(entry_id) {
            entry.edit_tracking(|e| {
                e.tags
                    .retain(|t| !t.eq_ignore_ascii_case(tag) && !t.is_empty());
                if on {
                    e.tags.push(tag.to_string());
                }
            });
        }
        self.commit(before, db, entry_id, None).map(|_| ())
    }

    /// The file as it is now, parsed. Never build on a stale copy: that would
    /// undo other changes.
    fn writable_copy(&self) -> Result<(Vec<u8>, Database)> {
        let before = read(&self.path)?;
        let db = parse(&before, &self.password, &self.key_file)?;
        if !matches!(db.config.version, DatabaseVersion::KDB4(_)) {
            bail!(
                "tabterm can only write KDBX 4 databases. In KeePassXC: \
                 Database > Database Settings > Security, choose KDBX 4."
            );
        }
        Ok((before, db))
    }

    /// Verifies, backs up and replaces the file with `db`.
    fn commit(
        &mut self,
        before: Vec<u8>,
        mut db: Database,
        id: EntryId,
        password: Option<&str>,
    ) -> Result<String> {
        // The library saves KDBX 4.1 only; a 4.0 file (KeePassXC's default for
        // older databases) is raised to it first. Only the minor version moves.
        db.upgrade()
            .context("cannot raise the database to KDBX 4.1")?;
        let mut image = Vec::new();
        db.save(&mut image, key(&self.password, &self.key_file)?)?;

        // Read the result back before it replaces anything.
        let check = parse(&image, &self.password, &self.key_file)
            .context("the new database cannot be read back; nothing was changed")?;
        let stored = check
            .entry(id)
            .and_then(|e| e.get_password().map(str::to_string));
        let password_differs = password.is_some_and(|password| {
            stored.map(Zeroizing::new).as_deref().map(String::as_str) != Some(password)
        });
        if password_differs
            || check.num_entries() != db.num_entries()
            || check.num_groups() != db.num_groups()
            || check.num_attachments() != db.num_attachments()
        {
            bail!("the new database did not verify; nothing was changed");
        }

        let temporary = with_suffix(&self.path, ".tabterm-new");
        write_new(&temporary, &image)?;
        let replaced = (|| {
            if read(&self.path)? != before {
                bail!("another program changed the database just now; try again");
            }
            write_new(&with_suffix(&self.path, ".bak"), &before)?;
            // Keep the permissions the owner chose.
            fs::set_permissions(&temporary, fs::metadata(&self.path)?.permissions())?;
            // A link stays a link: replace the file it points to.
            let target = fs::canonicalize(&self.path)?;
            fs::rename(&temporary, target)
                .context("cannot replace the database (is another program holding it?)")
        })();
        if replaced.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        replaced?;

        self.db = check;
        self.image = image;
        Ok(id.uuid().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tabterm-kp-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Runs `keepassxc-cli` if it is installed and returns its output.
    fn keepassxc(password: &str, args: &[&str]) -> Option<String> {
        use std::process::{Command, Stdio};
        let mut child = Command::new("keepassxc-cli")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .ok()?;
        writeln!(child.stdin.take().unwrap(), "{password}").unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        Some(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    #[test]
    fn the_totp_secret_is_read_from_the_entry() {
        let dir = scratch("otp");
        let mut kp = KeePass::create(&dir.join("pw.kdbx"), "database pw").unwrap();
        let id = kp.store("", "pam", "me", "", "pw", "").unwrap();
        assert!(kp.otp(&id).is_none());
        let uuid = id_of(&id).unwrap();
        kp.db
            .entry_mut(uuid)
            .unwrap()
            .set_protected("TimeOtp-Secret-Base32", "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
        assert!(kp.otp(&id).is_some());
        assert!(kp.otp("no such entry").is_none());
    }

    #[test]
    fn an_imported_key_is_saved_and_survives_reopening() {
        let dir = scratch("otp import");
        let path = dir.join("pw.kdbx");
        let mut kp = KeePass::create(&path, "database pw").unwrap();
        let id = kp.store("", "pam", "me", "", "pw", "").unwrap();
        let key = crate::totp::Import::parse(
            "otpauth://totp/x?secret=GEZDGNBVGY3TQOJQ&digits=8&period=60",
        )
        .unwrap();
        kp.set_otp(&id, &key).unwrap();
        let again = KeePass::open(&path, "database pw", "").unwrap();
        assert!(again.otp(&id).is_some());
        assert_eq!(
            again.password(&id).as_deref().map(String::as_str),
            Some("pw")
        );
    }

    #[test]
    fn tags_are_set_kept_and_found() {
        let dir = scratch("tags");
        let path = dir.join("pw.kdbx");
        let mut kp = KeePass::create(&path, "database pw").unwrap();
        let a = kp
            .store("", "web1", "root", "ssh://10.1.2.3:2200", "x", "tabterm")
            .unwrap();
        let b = kp.store("", "other", "u", "", "y", "").unwrap();
        kp.set_tag(&b, "work", true).unwrap();
        kp.set_tag(&b, "tabterm", true).unwrap();
        kp.set_tag(&a, "tabterm", false).unwrap();
        let again = KeePass::open(&path, "database pw", "").unwrap();
        let found = again.entries();
        let get = |t: &str| found.iter().find(|f| f.title == t).unwrap();
        assert!(!get("web1").has_tag("tabterm"));
        assert!(get("other").has_tag("TabTerm") && get("other").has_tag("work"));
        assert_eq!(get("web1").target(), Some(("10.1.2.3".into(), 2200)));
        assert_eq!(get("other").target(), Some(("other".into(), 22)));
    }

    #[test]
    fn targets_of_entries() {
        let entry = |title: &str, url: &str| Found {
            id: String::new(),
            title: title.into(),
            user: String::new(),
            group: String::new(),
            url: url.into(),
            tags: Vec::new(),
        };
        assert_eq!(
            entry("x", "https://u@h.example:8022/path?q").target(),
            Some(("h.example".into(), 8022))
        );
        assert_eq!(
            entry("[fe80::1]:23", "").target(),
            Some(("fe80::1".into(), 23))
        );
        assert_eq!(entry("my server", "").target(), None);
        assert_eq!(entry("-oProxyCommand=x", "").target(), None);
    }

    #[test]
    fn create_store_update_and_reopen() {
        let dir = scratch("basic");
        let path = dir.join("pw.kdbx");
        let mut kp = KeePass::create(&path, "database pw").unwrap();
        assert!(KeePass::create(&path, "x").is_err(), "must not overwrite");
        assert!(KeePass::open(&path, "wrong", "").is_err());

        let id = kp
            .store("", "web1", "admin", "ssh://web1:22", "one ü", "")
            .unwrap();
        assert_eq!(kp.password(&id).unwrap().as_str(), "one ü");
        let same = kp.store(&id, "web1", "admin", "", "two", "").unwrap();
        assert_eq!(same, id);

        let again = KeePass::open(&path, "database pw", "").unwrap();
        assert_eq!(again.password(&id).unwrap().as_str(), "two");
        let found = again.entries();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].user.as_str(), found[0].group.as_str()),
            ("admin", GROUP)
        );
        assert!(with_suffix(&path, ".bak").exists());
        assert!(!with_suffix(&path, ".tabterm-new").exists());

        if let Some(shown) = keepassxc(
            "database pw",
            &[
                "show",
                "-q",
                "-s",
                "-a",
                "Password",
                path.to_str().unwrap(),
                "tabterm/web1",
            ],
        ) {
            assert_eq!(shown.trim_end(), "two");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    /// Entries added by KeePassXC while tabterm has the database open survive.
    #[test]
    fn changes_by_another_program_are_kept() {
        let dir = scratch("shared");
        let path = dir.join("pw.kdbx");
        let mut first = KeePass::create(&path, "pw").unwrap();
        let mut second = KeePass::open(&path, "pw", "").unwrap();
        second.store("", "theirs", "", "", "a", "").unwrap();
        first.store("", "ours", "", "", "b", "").unwrap();
        let titles: Vec<String> = first.entries().into_iter().map(|f| f.title).collect();
        assert_eq!(titles, ["ours", "theirs"]);
        second.refresh().unwrap();
        assert_eq!(second.entries().len(), 2);
        fs::remove_dir_all(dir).unwrap();
    }

    /// KeePassXC's command line makes KDBX 3 databases: read them, never
    /// write them.
    #[test]
    fn old_format_is_read_only() {
        let dir = scratch("old");
        let (path, key_file) = (dir.join("old.kdbx"), dir.join("key.bin"));
        fs::write(&key_file, [7u8; 64]).unwrap();
        let (db, keys) = (path.to_str().unwrap(), key_file.to_str().unwrap());
        // `db-create` asks for the password twice.
        let args = ["db-create", "-q", "-p", "--set-key-file", keys, db];
        if keepassxc("pw\npw", &args).is_some() {
            assert!(KeePass::open(&path, "pw", "").is_err(), "needs the key");
            let mut kp = KeePass::open(&path, "pw", keys).unwrap();
            assert!(!kp.writable());
            let before = fs::read(&path).unwrap();
            assert!(kp.store("", "x", "", "", "y", "").is_err());
            assert_eq!(fs::read(&path).unwrap(), before);
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn key_file_database_can_be_written() {
        let dir = scratch("keyfile");
        let (path, key_file) = (dir.join("k.kdbx"), dir.join("key.bin"));
        fs::write(&key_file, [7u8; 64]).unwrap();
        let (db, keys) = (path.to_str().unwrap(), key_file.to_str().unwrap());
        let mut image = Vec::new();
        let mut empty = Database::new();
        empty.config.kdf_config = KdfConfig::Aes { rounds: 100 };
        empty.save(&mut image, key("pw", keys).unwrap()).unwrap();
        fs::write(&path, image).unwrap();

        let mut kp = KeePass::open(&path, "pw", keys).unwrap();
        assert!(kp.writable());
        kp.store("", "ours", "u", "", "secret", "").unwrap();
        if let Some(list) = keepassxc("pw", &["ls", "-q", "-R", "-k", keys, db]) {
            assert!(list.contains("ours"), "{list}");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_damaged_file_is_left_alone() {
        let dir = scratch("damaged");
        let path = dir.join("pw.kdbx");
        let mut kp = KeePass::create(&path, "pw").unwrap();
        fs::write(&path, b"not a database").unwrap();
        assert!(kp.store("", "x", "", "", "y", "").is_err());
        assert_eq!(fs::read(&path).unwrap(), b"not a database");
        fs::remove_dir_all(dir).unwrap();
    }
}
