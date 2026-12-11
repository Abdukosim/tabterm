# tabterm

A tabbed SSH session manager for Windows and Linux, written in Rust.
Sessions are kept in a folder tree on the left, connections open in tabs.

**Status: early version (0.3.1).**

## Features

- Session Manager with nested groups, a choice of group icons and a filter
- Ctrl/Shift+click to select several sessions, drag them onto a group, or
  right-click for "Group Selected"
- Two pane SFTP window in the style of WinSCP
- Passwords saved in a KeePass database, entered automatically
- Session Manager can be pinned (default) or folded to the left edge
- *Options > SSH Options*: connect to old SSH servers (old key exchange,
  CBC/3DES ciphers, ssh-rsa/ssh-dss) for all sessions, or per session
- Monospace font and size, colour schemes (Desert, Dark, Light, Solarized,
  Dracula, Nord, Green on Black)
- Optional master password that encrypts the sessions file
- Tabs with connection status, reconnect, Quick Connect
- Uses the system OpenSSH client, so `~/.ssh/config`, agents, jump hosts and
  host key checking work as usual
- Imports saved PuTTY sessions (host, port, user, OpenSSH key path)
- Select to copy, right-click to paste, confirmation for multi-line pastes
- Optional legacy algorithms per session for old network devices
- No telemetry. Passwords are kept only in your KeePass database.

## Requirements

- The OpenSSH client (`ssh`) in `PATH`. On Windows it is the optional feature
  "OpenSSH Client".

## Build

Rust 1.95 or newer.

    cargo build --release

On Debian or Ubuntu the window system libraries are needed at run time
(`libxkbcommon-x11-0` for X11) as well as a Vulkan or OpenGL driver.

## Keys

| Keys | Action |
|---|---|
| Ctrl+Tab / Ctrl+Shift+Tab | Next / previous tab |
| Ctrl+Shift+W | Close tab |
| Ctrl+Shift+C / Ctrl+Shift+V | Copy / paste |
| Shift+Insert | Paste |
| Shift+PageUp / PageDown | Scroll back |

## SFTP

Menus (Local, Mark, Files, Commands, Remote), sortable Name / Size / Changed /
Rights columns, right-click menu, and drag and drop between the panes or from
the desktop.

| Keys | Action |
|---|---|
| Tab | Other pane |
| Up / Down, Shift to extend | Move the selection |
| Enter / Backspace | Open folder / parent folder |
| F5 | Upload or download |
| F2 / F7 | Rename / new folder |
| F8 or Delete | Delete |
| F9 | Permissions (server) |
| Ctrl+A / Ctrl+R / Ctrl+T | Select all / refresh / terminal |

Deleting on the server removes folders with their contents and cannot be
undone. Deleting on this computer moves to the recycle bin. Cancelling a
transfer closes the connection; use Reconnect. There is no built-in editor or
folder synchronisation yet.

SFTP runs over the same `ssh` client. When it needs a password, passphrase or
host key confirmation, tabterm shows a small window (`SSH_ASKPASS`, which needs
OpenSSH 8.4 or newer).

## Passwords and KeePass

1. *Options > KeePass Database*: unlock an existing `.kdbx`, or create one.
2. In *Session Properties*, type a password to save it, or pick an entry that
   is already in the database.
3. When connecting, tabterm asks for the database password once and then logs
   in by itself, for shells and SFTP.

New entries go into the group `tabterm`. The password reaches `ssh` through a
one time local connection, and only for the password prompt of that session's
own user and host. Jump hosts, key passphrases and one time codes are asked as
usual. If a saved password is wrong, you are asked for it.

Before writing, tabterm re-reads the file, checks the new version, and keeps
the previous one as `<name>.kdbx.bak` (it contains the old passwords). Only
KDBX 4 can be written; KDBX 3 is read only. Writing uses the
[`keepass`](https://crates.io/crates/keepass) library, whose authors call it
experimental, so **keep your own backup** of an important database. Close
unsaved edits in KeePassXC before saving a password from tabterm.

## Master password

*Options > Master Password* encrypts `sessions.json` with Argon2id and
XChaCha20-Poly1305. **There is no recovery** if you forget it. Appearance
settings (`settings.json`) are not encrypted.

## Files

Sessions are stored as JSON:

- Linux: `~/.config/tabterm/sessions.json`
- Windows: `%APPDATA%\tabterm\config\sessions.json`

Set `TABTERM_CONFIG` to use another file.

## Not yet

Mouse reporting to remote programs, saving logs, sending a command to all
tabs, button bar, serial and Telnet, `.ppk` keys (convert them with
PuTTYgen).

## License

MIT or Apache-2.0, at your option.
