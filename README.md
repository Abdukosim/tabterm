# tabterm

A tabbed SSH session manager for Windows and Linux, written in Rust.
Sessions are kept in a folder tree on the left, connections open in tabs.

![tabterm: session manager on the left, htop in a tab](docs/screenshot.png)

**Status: early version (0.6.39).**

## About

The author wanted a tabbed SSH client with a session manager for his own daily
work, so he built tabterm for himself, in the hope that it is useful to others
too. The code was written by Claude
(Anthropic's AI assistant) under his direction and testing. Contributions and
bug reports are welcome.

## Features

- **Tabs** with connection status, reconnect, Quick Connect, and a tab bar at the
  top, bottom, left or right
- **Session Manager** with nested groups (folders), group icons, a filter, and
  multi-select (Ctrl/Shift+click, drag onto a group, or "Group Selected"); it
  sits on the left or the right and can be folded to a thin strip
- **Session colors**: a theme, a background and a tab color for each session
  or Session Manager group, so two servers are never mistaken for each other
- **SFTP** window with separate client (this computer) and server panels,
  disk selection, transfers panel, overwrite question, pause, skip and resume
- **KeePass**: passwords saved in a KeePass database and entered automatically;
  hosts can be tagged and suggested in "Enter host"; TOTP codes
- **Master password** that encrypts the sessions file, and a lock for the window
- **Icon styles**: Lines (default), Tango and Glossy, in three sizes, with your
  own icons possible; modern rounded menus with section headers
- **Split panes** in one tab (tmux-like keys), local terminal, serial ports and
  plugins (for example Telnet)
- **Proxies** (HTTP CONNECT, SOCKS 5, SOCKS 4/4a), jump hosts and gateways,
  chosen per session
- **Old servers**: optional legacy algorithms (old key exchange, CBC/3DES
  ciphers, ssh-rsa/ssh-dss) for all sessions or per session, and an
  "Extra SSH options" box
- **Logs**: a text log per session and an `audit.log` of what happened in
  tabterm itself
- Monospace font and size, color schemes (Desert, Dark, Light, Solarized,
  Dracula, Nord, Monokai, Green on Black), your own themes, English and Uzbek
- Export and import of sessions, groups, proxies and settings (optionally
  encrypted); import of saved PuTTY sessions and of `~/.ssh/config`
- Select to copy; right-click opens a menu (Copy, Paste, split, Rename Tab,
  Set Color, Session Settings, Reconnect, Connection Log); middle click and
  Shift+Insert paste; confirmation for multi-line pastes
- Anti-idle (optional, per session) and keep-alive probes (default every 30 s)
  with automatic reconnect of SSH tabs whose connection was lost
- Uses the system OpenSSH client, so `~/.ssh/config`, agents, jump hosts and
  host key checking work as usual
- No telemetry. The only network request of tabterm itself is the optional
  check for a new version (see below). Passwords are kept only in your KeePass
  database.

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

Right-click a tab for Set Color, Close Tab, Close Other Tabs, Close Tabs to the
Right, Close All Tabs, New Tab (same session) and Reconnect. Several tabs of one
session are numbered: `server 1`, `server 2`, `server 3`. When the tabs do not
fit, use the mouse wheel, the `<` `>` buttons or the list button on the left.
Drag a tab to move it to another place in the tab bar.


## SFTP

This computer (client, blue) and the server (amber) are two separate panels.
The disk of this computer is a drop-down that shows the free room of each disk,
with Home, Desktop, Downloads and Documents. There are menus (Go to, Access,
Sort by, Transfer, Open, Change), sortable Name / Size / Changed / Rights
columns, a right-click menu with a header (name, size, rights), and drag and
drop between the panels or from the desktop.

| Keys | Action |
|---|---|
| Tab | Other pane |
| Up / Down, Shift to extend | Move the selection |
| Enter / Backspace | Open folder / parent folder |
| F5 | Upload or download |
| F2 / F7 | Rename / new folder |
| F8 or Delete | Delete |
| F3 / F4 | View (read-only) / edit a text file |
| F9 | Permissions (server) |
| Ctrl+A / Ctrl+R / Ctrl+T | Select all / refresh / terminal |

Double-click on a file (or F4) opens it in the built-in editor: UTF-8 text up to
2 MB, on the server or on this computer. Ctrl+S saves it back, with its line
ends and rights kept. F3 opens it read-only.

Deleting on the server removes folders with their contents and cannot be
undone. Deleting on this computer moves to the recycle bin. There is no folder
synchronisation yet.

### Transfers and resuming

While files are copied, the **Transfers** panel at the bottom shows the file
being moved with a large bar, the percentage, its size, the speed, the time
left and where it goes (*This computer /home/demo → demo-server /home/admin*),
and under it every file with its state: done, moving, queued, skipped,
interrupted or failed. A file that fails does not stop the others. **Pause**
holds the transfer and goes on from the same byte; **Skip** (on the file being
moved) leaves that file for later and goes on with the next; **Cancel** stops it
and keeps what is not through yet. The SFTP tab shows a small ring with the
percentage, and the status bar of the window shows the transfer from any tab.
When it is over a card sums it up: how many files, size, time, average speed
and errors, with **History** for the log.

A file that is already there is shown on both sides with its size and date
(the newer one marked): **Overwrite**, **Skip** or **Cancel**, and "the same
answer for the other files". When the file on the other side is shorter than
the one you send or fetch, the question also offers **Resume**.

Transfers resume: a download is written to `name.part` and an upload to
`name.part` on the server, and the part takes the place of the file only when
it is complete. When a file is copied again and its part is there, tabterm
reads the last 64 KB of the part again from the other side; if they are the
same it goes on from there, otherwise it starts again from the beginning.
Files that were cut off (cancel, skip, lost connection, tabterm closed) are
listed under **Interrupted** in the SFTP window of that server, also after a
restart, each with **Continue**; the list is kept in `interrupted.json` beside
the sessions file. An uploaded file keeps the rights of the file it replaces.

SFTP runs over the same `ssh` client. When it needs a password, passphrase or
host key confirmation, tabterm shows a small window (`SSH_ASKPASS`, which needs
OpenSSH 8.4 or newer).

## Passwords and KeePass

1. *Options > Global Options > Credentials (KeePass)*: unlock an existing `.kdbx`, or create one.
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

### Tags and "Enter host"

New entries saved by tabterm get the tag `tabterm` (changeable). In the
Credentials page you can tick the tag for any entry of the database. When you
type part of an IP address, host name or entry title in the "Enter host" box
of the toolbar, the tagged entries that fit are listed; pick one with the
mouse or the arrow keys and Enter, and tabterm connects with that entry's
host, port, user and password. The host comes from the entry's URL (for
example `ssh://10.0.0.5:2222`), or from its title if the URL is empty.

### One login for many sessions

Create one KeePass entry (for example your PAM or domain account) and pick it in
the sessions, leaving *User* empty: its user name is used. To set it on many
sessions at once, right click a group > *Login for All Sessions...*. Change the
password once in that entry and every session follows.

## Master password

*Global Options > Master Password* encrypts `sessions.json` with Argon2id and
XChaCha20-Poly1305. **There is no recovery** if you forget it. Appearance
settings (`settings.json`) are not encrypted.

If the KeePass database has the same password, tabterm opens it right after
the master password is entered (this can be switched off in the Credentials
page). Using one password for both means that anyone who learns it gets both,
so use a long one.

## Proxies

*Options > SSH > Proxies* holds named proxy servers (HTTP CONNECT,
SOCKS 5, SOCKS 4/4a). Choose one in the *Session Properties*. tabterm starts
itself as the `ProxyCommand` of `ssh`, so shells and SFTP both go through it.
A proxy with a user name can take its password from a KeePass entry. A
session cannot use a jump host and a proxy together. Free-form
`ProxyCommand`s are deliberately not offered, so an imported file cannot make
tabterm run a command.

## Export and import

*Global Options > Export / Import* writes sessions, groups, proxies and
settings and/or the KeePass database (the passwords) to one JSON file. Both
boxes are ticked by default. A file that contains the database always needs an
export password and is encrypted with it; the KeePass key file is not included.
On import the database is restored into a `keepass` folder next to the sessions
file and never overwrites an existing file. Import only adds what is missing and
skips entries with unsafe host names.

## Split panes (like tmux)

One tab can hold several terminals. Press the prefix key (default Ctrl+B), release it, then:

| Key | Does |
|---|---|
| `%` | split side by side |
| `"` | split one above the other |
| arrow keys, `o` | move to another pane |
| `x` | close the pane |
| `z` | zoom the pane / go back |
| `c` | new local terminal tab |
| `n` / `p`, `1`-`9` | next / previous tab, go to tab |
| prefix again | send the prefix key itself to the program |

The same commands are in the View menu, and the dividers can be dragged. A new pane starts the same session again (for SSH: a new connection). If you use real tmux on the servers, change the prefix to Ctrl+A or Ctrl+Space (or switch it off) in Options > Terminal > Keyboard.

## Memory and graphics

The window is drawn with OpenGL, which needs much less memory than DirectX 12 or Vulkan. If OpenGL cannot start (for example in a remote desktop session) tabterm starts itself again with the DirectX 12/Vulkan renderer. To choose by hand set the environment variable `TABTERM_RENDERER` to `glow` (OpenGL) or `wgpu`.

## Local terminal

File > New Local Terminal (or Ctrl+Shift+T, or the first toolbar button) opens a shell of this computer in a tab: `$SHELL` on Linux, `cmd.exe` on Windows. Options > Profiles > Command sets another program (PowerShell, WSL, zsh...). A saved session with the Protocol "Local shell" can have its own command.

## Serial ports

A session can use the Protocol "Serial" instead of SSH: choose the port (COM3, `/dev/ttyUSB0`; the "Found" list shows what exists), speed, data bits, parity, stop bits and flow control. It opens in a tab like any other session and can be logged. On Linux your user must be allowed to use the port (group `dialout` or `uucp`).

## Plugins

Plugins add protocols such as Telnet or your own tool by starting a program in a tab. They are switched on in Options > Plugins. How to write and install one: [docs/PLUGINS.md](docs/PLUGINS.md).

## Icons and font size

Options > Window > Icons > **Icon style** chooses Lines (default), Tango or Glossy for menus and the toolbar; **Icon size** is Small, Medium or Large, and single icons can be replaced in a table (with "Reset all"). Menus have a colored badge behind each icon and Close / Exit / Delete entries turn red; a long session or file name in a menu header ends in `…`.

Groups in the Session Manager have a coloured icon: choose the symbol and the colour in the group's "Name and Icon" dialog. You can also use your own pictures: Options > Global > Icons imports PNG or SVG files (up to 1 MB each), one file or a whole folder, by path or by dropping them on the window. Imported icons are copied to an `icons` folder beside the sessions file.

Options > Terminal > Appearance has two sliders: "Interface text" (menus, toolbar, dialogs) and "Session list text".

## Session colors

So that two servers are never mistaken for each other, each session can have its own colors. Right-click a tab (or the terminal, or a session or group in the Session Manager) and choose **Set Color**: a ready color (Green, Red, Orange, Blue, Purple, Teal), **Custom…** or **No Color**. In Session Properties > Appearance the colors are set in full:

- **Theme**: the terminal color scheme for this session.
- **Background**: a background color of its own, over the theme's.
- **Tab color**: the color of the tab. Without one, the tab takes the background color, or the background of the chosen theme.

The color of a session also frames its terminal and fills the status chip at the bottom. Colors are saved with the session, so its tabs open in them every time. A Session Manager group can have colors too: its sessions take them unless they have their own, and subgroups take them from their parent.

### Where the tabs and the Session Manager are

The tab bar can be at the **top** (the default), the **bottom**, or at the **left** or **right** side, where the tabs are shown as a list (drag its edge to make it wider). The Session Manager can be on the left or the right side; the thin handle on its edge folds it to a narrow strip and opens it again. Choose them in View > Tab Bar Position and View > Session Manager Side, in the tab menu, or in Options > Window > Tabs and panels. The choice is saved. Options > Window > Tabs and panels also has a **Tab size** slider.

## Lock

The idle time is set with a slider in *Options > Lock*. Shortcuts can be changed in *Options > Keyboard*.

The padlock in the toolbar (or Ctrl+Shift+L, or Options > Lock tabterm) hides
every tab behind the master password. The connections keep running. Options >
Session > Lock sets a time after which tabterm locks itself when you do not
touch the keyboard or the mouse. Locking needs a master password.

## SSH keys

The key file must be in **OpenSSH format** (the file starts with
`-----BEGIN OPENSSH PRIVATE KEY-----` or `-----BEGIN RSA PRIVATE KEY-----`).
PuTTY `.ppk` keys do not work: open the key in PuTTYgen and choose
Conversions > Export OpenSSH key. Use **Browse...** in the session window to
pick the file.

## Import from ~/.ssh/config

File > "Import from ~/.ssh/config" adds the plain `Host` entries (HostName, User, Port, IdentityFile, ProxyJump) to the group "ssh config". Patterns such as `Host *` are skipped, and hosts already present are not added twice.

## Snippets

Options > Global > Snippets keeps commands you type often. The "Snippets" menu types the chosen one into the active terminal (with Enter, if you set so). A name like `Linux/Disk usage` puts the snippet in a submenu. Snippets are saved as plain text and are part of the exported settings, so do not put passwords in them.

## Session logs

Every session writes a plain-text log (no colours, one timestamp per line) to a `logs` folder beside the sessions file. A file is limited to 5 MB and continues in a new part; files older than 7 days are deleted. Folder, size, days and scrollback can be changed under Options > Terminal > Logging. Logs contain what the server printed, so keep the folder private (files are created readable by you only).

## Updates

At start (switchable) tabterm asks the GitHub releases API for the latest
version, using the system `curl` (on Windows PowerShell is tried next, which
follows the company proxy), and shows a notice if there is a newer one. It looks
again every 6 hours and *Check for Updates* shows why a check failed.
It never downloads or installs anything by itself. *Global Options > Check for
Updates* has a "Check now" button and the switch.

## Files

Sessions are stored as JSON:

- Linux: `~/.config/tabterm/sessions.json`
- Windows: `%APPDATA%\tabterm\config\sessions.json`

Set `TABTERM_CONFIG` to use another file.

## Not yet

Mouse reporting to remote programs, sending a command to all
tabs, button bar, serial and Telnet, `.ppk` keys (convert them with
PuTTYgen).

## License

MIT or Apache-2.0, at your option.

## Building on Windows

Install [Rust](https://rustup.rs) (the MSVC toolchain, it asks for the Visual
Studio Build Tools) and run `cargo build --release` in the project folder; the
program is `target\release\tabterm.exe`. An exe built on the same computer is
usually accepted by Windows Smart App Control, unlike a downloaded unsigned
one. The GitHub workflow in `.github/workflows/build.yml` builds with MSVC on
every push and attaches the zip to releases for tags like `v0.4.0`.

## More options

- Plain paste (Options > Scrolling): pasted text is typed as is, with no highlight, so one Enter runs it. Pasting several lines can pause between the lines. Dragging a selection past the top or bottom edge scrolls on. The default scrollback is 10000 lines.
- Options > Appearance: "Import font…" copies a font file (.ttf, .otf, .ttc) into the `fonts` folder next to the sessions file; it is used for terminals only. **Opacity** (20-100 %) makes the terminal background see-through (needs a compositor; Windows has one).
- 2FA key import: with "2FA" ticked in a session or a server, paste the key (base32 or an `otpauth://totp/…` link). The kind, such as "TOTP, SHA-1, 6 digits, 30 s", and the current code are shown; the key is saved in the KeePass entry as `TimeOtp-Secret-Base32` (+ length, period, algorithm).
- A host key question ("Are you sure you want to continue connecting") has buttons: Yes (trust and save), No, Cancel. Options > SSH shows where `known_hosts` is.
- Options > Icons: import PNG, SVG, ICO, a ZIP of them, or the icons inside a program or library (`shell32.dll`, `imageres.dll`, an `.exe`).
- The Options tree folds and unfolds. Your own color themes are files (see docs/THEMES.md); more languages too (see docs/LANGUAGES.md).
- Options > SSH: "Default login", "Terminal type (TERM)" (also per host in Session Properties) and "Quick Connect history" (last 50 `user@host:port`, no passwords). Every Quick Connect target is also saved in the **History** group (host, port and user only); this can be switched off.
- Options > Keyboard: Backspace as Ctrl-H or 127, Home/End in rxvt style, function keys as Xterm R6, VT400, Linux, VT100+ or SCO, also per host. Shortcuts can be changed.
- Windows: optional tray icon (left click shows or hides the window; menu: Show tabterm, Lock, Quit). Options > Appearance > System tray has "Minimize to tray" and "Close button hides to tray" (both off by default).
- Toolbar buttons light up under the pointer.

### Session Properties

Session Properties has the tabs **General** (name, host, user, KeePass password, key file), **Appearance** (theme, background and tab color), **SFTP** and **Advanced** (SSH protocol version, jump host, gateway, proxy, TERM type, keyboard, extra SSH options). The SFTP tab has "Server system" (Linux: RHEL, Oracle, Ubuntu, Debian, SUSE, Arch, Alpine; Unix: FreeBSD, OpenBSD, NetBSD, Solaris, AIX, or a custom path), which tells where `sftp-server` is, and "Open SFTP": Normal (sudo is offered when access is denied), With sudo (the sudo password is asked when the window opens) or Without sudo.

### SFTP editor and sudo

- Options > Files (SFTP) sets an editor program (for example Notepad++). Double-click or F4 downloads the file to a private temporary folder, starts the program and uploads the file again every time you save it. "Open with…" and "Edit in built-in editor" are in the right-click menu.
- When the server answers "Permission denied", tabterm asks for the sudo password, reconnects with the file server started through `sudo -A` and repeats the refused action. Remote > Use sudo… does the same by hand; Remote > Stop using sudo ends it. The password goes to the server on the first input line (never on a command line) and stays in memory only. Options > Files (SFTP) > "sftp-server (sudo)" sets the path of the server program on the remote machine (empty: tabterm tries the usual places).

### Audit log

Options > Logging writes one line for each start and exit, screen lock and unlock, KeePass lock and unlock, master password change, connection and disconnection, file transfer or change in SFTP (also with sudo), session added, changed or deleted, and settings export or import, to `audit.log` next to the settings file. Its size is shown in the options, with Open folder and Clear. When it reaches the largest size (default 10 MB) it continues in a new file and keeps one older file. Passwords and keys are never written.

## Code signing policy

Windows releases are signed with a certificate provided by the
[SignPath Foundation](https://signpath.org) once the project is approved; see
`docs/SIGNING.md`. Only builds made by the GitHub Actions workflow of this
repository from a `v*` tag are signed. tabterm does not send data anywhere except
the connections you start and an optional check of the GitHub releases page for
a newer version.
