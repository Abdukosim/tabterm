# tabterm

A tabbed SSH session manager for Windows and Linux, written in Rust.
Sessions are kept in a folder tree on the left, connections open in tabs.

![tabterm: session manager on the left, htop in a tab](docs/screenshot.png)

**Status: early version (0.6.x).**

## About

PuTTY has no tabs, and the author wanted a tabbed session manager with a
SecureCRT-like look for his own daily work. He built tabterm for himself, in
the hope that it is useful to others too. The code was written by Claude
(Anthropic's AI assistant) under his direction and testing. Contributions and
bug reports are welcome.

## Features

- Session Manager with nested groups, a choice of group icons and a filter
- Ctrl/Shift+click to select several sessions, drag them onto a group, or
  right-click for "Group Selected"
- Two pane SFTP window
- Passwords saved in a KeePass database, entered automatically
- Session Manager can be pinned (default) or folded to the left edge
- *Options > Global Options*: one window with a category tree on the left (like
  PuTTY) for paths, master password, KeePass, export/import, appearance,
  SSH options, proxies and updates
- Proxies: HTTP (CONNECT), SOCKS 5 and SOCKS 4/4a, chosen per session
- Hosts in KeePass can be tagged; type an IP or name in "Enter host" and the
  tagged hosts are suggested in a drop-down list
- The master password can also open the KeePass database
- Export and import of sessions, groups, proxies and settings (optionally
  encrypted)
- A notice in the window when a new version has been released
- *Options > SSH > Options*: connect to old SSH servers (old key exchange,
  CBC/3DES ciphers, ssh-rsa/ssh-dss) for all sessions, or per session
- Monospace font and size, colour schemes (Desert, Dark, Light, Solarized,
  Dracula, Nord, Green on Black)
- Optional master password that encrypts the sessions file
- Tabs with connection status, reconnect, Quick Connect
- Uses the system OpenSSH client, so `~/.ssh/config`, agents, jump hosts and
  host key checking work as usual
- Imports saved PuTTY sessions (host, port, user, OpenSSH key path)
- Select to copy; right-click opens a menu (Copy, Paste, split, Rename Tab,
  Session Settings, Reconnect, Connection Log); middle click and Shift+Insert
  paste; confirmation for multi-line pastes (Options > Scrolling: right click
  can paste instead)
- Optional legacy algorithms per session for old network devices, and an
  "Extra SSH options" box (`Name=Value` lines) for odd servers
- Two-factor codes (TOTP) from the KeePass entry, for gateways and for SSH
  servers that ask for a verification code
- Anti-idle (optional, per session): sends a character when the line is quiet
- Keep-alive probes (default every 30 s) and automatic reconnect of SSH tabs
  whose connection was lost (Options > Connection > SSH2 Options)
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

Right-click a tab for Close Tab, Close Other Tabs, Close Tabs to the Right,
Close All Tabs, New Tab (same session) and Reconnect. Several tabs of one
session are numbered: `server 1`, `server 2`, `server 3`. When the tabs do not
fit, use the mouse wheel, the `<` `>` buttons or the list button on the left.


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
answer for the other files".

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

Groups in the Session Manager have a coloured icon: choose the symbol and the colour in the group's "Name and Icon" dialog. You can also use your own pictures: Options > Global > Icons imports PNG or SVG files (up to 1 MB each), one file or a whole folder, by path or by dropping them on the window. Imported icons are copied to an `icons` folder beside the sessions file.

Options > Terminal > Appearance has two sliders: "Interface text" (menus, toolbar, dialogs) and "Session list text".

## Tab colors

So that two servers are never mistaken for each other, each session can have its own colors. Right-click a tab (or the terminal, or a session or group in the Session Manager) and choose **Set Color…**:

- **Theme**: the terminal color scheme for this session.
- **Background**: a background color of its own, over the theme's.
- **Tab color**: the color of the tab. Without one, the tab takes the background color, or the background of the chosen theme.

Colors are saved with the session, so its tabs open in them every time. They can also be set in Session Properties > Colors. A group (Session Manager) can have colors too: its sessions take them unless they have their own, and subgroups take them from their parent.

Drag a tab to move it to another place in the tab bar.

### Where the tabs and the Session Manager are

The tab bar can be at the **top** (the default), the **bottom**, or at the **left** or **right** side, where the tabs are shown as a list (drag its edge to make it wider). The Session Manager can be on the left or the right side. Choose them in View > Tab Bar Position and View > Session Manager Side, in the tab menu, or in Options > Window > Tabs and panels. The choice is saved.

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

File > "Import from ~/.ssh/config" adds the plain `Host` entries (HostName, User, Port, IdentityFile, ProxyJump, ForwardX11) to the group "ssh config". Patterns such as `Host *` are skipped, and hosts already present are not added twice.

## Snippets

Options > Global > Snippets keeps commands you type often. The "Snippets" menu types the chosen one into the active terminal (with Enter, if you set so). A name like `Linux/Disk usage` puts the snippet in a submenu. Snippets are saved as plain text and are part of the exported settings, so do not put passwords in them.

## X11 forwarding

Tick "Forward X11" in the session settings to run graphical programs of the
server on this screen (`ssh -X`; "Trusted forwarding" is `ssh -Y`). Linux needs
nothing more. On Windows start an X server first (VcXsrv or X410); tabterm uses
`localhost:0.0` as the display when `DISPLAY` is not set. SFTP never forwards.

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

### 0.6.16 notes

- Plain paste (Options > Scrolling): pasted text is typed as is, with no highlight, so one Enter runs it. It applies to Shift+Insert, the right-click menu and middle click.
- Options > Appearance: "Import font…" copies a font file (.ttf, .otf, .ttc) into the `fonts` folder next to the sessions file; it is used for terminals only.
- 2FA key import: with "2FA" ticked in a session or a server, paste the key (base32 or an `otpauth://totp/…` link). The kind, such as "TOTP, SHA-1, 6 digits, 30 s", and the current code are shown; the key is saved in the KeePass entry as `TimeOtp-Secret-Base32` (+ length, period, algorithm).

### 0.6.18 notes

- Options > Icons: Browse button; import PNG, SVG, ICO, a ZIP of them, or the icons inside a program or library (`shell32.dll`, `imageres.dll`, an `.exe`; you pick one, or import all). Everything is stored as PNG or SVG in the `icons` folder next to the sessions file.
- The terminal right-click menu can show an icon for each item (Options > Icons).
- The session dialog is wider, scrolls, and lists its check boxes in two columns.

### 0.6.20 notes

- A host key question ("Are you sure you want to continue connecting") has buttons: Yes (trust and save), No, Cancel. Options > SSH shows where `known_hosts` is.
- Pasting several lines: Options > Scrolling can pause between the lines. Dragging a selection past the top or bottom edge scrolls on. The default scrollback is 10000 lines.
- Windows: an installer (`tabterm-<version>-windows-x64-setup.exe`) is built next to the zip; signing is prepared (docs/SIGNING.md).

### 0.6.19 notes

- Options > Appearance > Opacity: the terminal background can be made see-through (20-100 %), so the desktop shows behind the terminal text. Menus and panels stay solid. It needs a compositor; Windows has one.

## Code signing policy

Windows releases are signed with a certificate provided by the
[SignPath Foundation](https://signpath.org) once the project is approved; see
`docs/SIGNING.md`. Only builds made by the GitHub Actions workflow of this
repository from a `v*` tag are signed. tabterm does not send data anywhere except
the connections you start and an optional check of the GitHub releases page for
a newer version.

### 0.6.21 notes

- SFTP: the progress bar shows speed and time left; a small log under it keeps what happened.
- SFTP: Options > Files (SFTP) sets an editor program (for example Notepad++). Double-click or F4 downloads the file to a private temporary folder, starts the program and uploads the file again every time you save it. "Open with…" and "Edit in built-in editor" are in the right-click menu.

### 0.6.22 notes

- SFTP sudo: when the server answers "Permission denied", tabterm asks for the sudo password, reconnects with the file server started through `sudo -A` and repeats the refused action. Remote > Use sudo… does the same by hand; Remote > Stop using sudo ends it. The password goes to the server on the first input line (never on a command line) and stays in memory only.
- Options > Files (SFTP) > "sftp-server (sudo)": the path of the server program on the remote machine (empty: tabterm tries the usual places).

### 0.6.23 notes

- Options tree: groups fold and unfold; only the group of the open page starts open.
- Monokai color scheme; your own themes as files (see docs/THEMES.md).
- Languages: English and Uzbek built in, more as files (see docs/LANGUAGES.md). Most menus, buttons and labels are translated; long dialogs may still be English.
- The terminal right-click menu has built-in icons (an icon chosen in Options > Icons still wins).
- Export / Import has Browse buttons.
- The interface text slider applies the size when you let go (it no longer jitters at small sizes).
- Session properties: "Server system" (RHEL, Oracle Linux, Ubuntu, Debian, FreeBSD, OpenBSD or a custom path) tells where sftp-server is, for SFTP sudo.

### 0.6.24 notes

- Session properties have their own SFTP section: "Server system" (Linux: RHEL, Oracle, Ubuntu, Debian, SUSE, Arch, Alpine; Unix: FreeBSD, OpenBSD, NetBSD, Solaris, AIX, or a custom path) and "Open SFTP": Normal (sudo is offered when access is denied), With sudo (the sudo password is asked when the window opens), Without sudo (never offered by itself).

### 0.6.25 notes

- New application icon (a tab strip with a `>_` prompt): in the exe, the window, the taskbar and the installer.
- Windows: optional tray icon (left click shows or hides the window; menu: Show tabterm, Lock, Quit). Options > Appearance > System tray: "Minimize to tray" and "Close button hides to tray" (both off by default). The tray code was written without a Windows machine to test on, so please report problems.

### 0.6.26 notes

- Toolbar buttons light up under the pointer.
- Options > SSH: "Default login" (user name for sessions and Quick Connect targets that have none), "Terminal type (TERM)" (xterm-256color, xterm, vt100, linux, ... or your own; shown in the status bar) and "Quick Connect history" (last 50 `user@host:port`, no passwords; Quick Connect shows them: click to fill, double-click to connect, x to remove).
- Options > Keyboard: Backspace as Ctrl-H or 127, Home/End in rxvt style, function keys as Xterm R6, VT400, Linux, VT100+ or SCO. Defaults are unchanged.

### 0.6.27 notes

- Fixed: the "Open download page" link of the update notice (and other links) now opens the browser.
- Session Properties has three tabs: General (name, host, user, KeePass password right under the user, key file, options in one column), SFTP, and Advanced (SSH protocol version, jump host, gateway, proxy, TERM type, keyboard, extra SSH options).
- TERM type, Backspace, Home/End and function keys can be set for each host ("Default (global)" uses Options). Old sessions are not changed.

### 0.6.28 notes

- Quick Connect: every target you connect to is also saved as a session in the **History** group, named by its host or IP (host, port and user only, never passwords). Options > SSH > Quick Connect history can switch this off.
- Audit log (Options > Logging): one line for each start and exit, screen lock and unlock, KeePass lock and unlock, master password change, connection and disconnection, file transfer or change in SFTP (also with sudo), session added, changed or deleted, and settings export or import. File `audit.log` next to the settings file; its size is shown in the options, with Open folder and Clear. When it reaches the largest size (default 10 MB) it continues in a new file and keeps one older file. Passwords and keys are never written.

### 0.6.29 notes

- Session Properties: all fields now line up (one label column for Protocol, Name, Host, user, KeePass password, key file and the Advanced tab), and the window keeps its place when you change tabs.

### 0.6.42 notes

- **Themes** (Options > Window): Dark, Light Clean, Light Soft, Midnight, Nord / Slate and Custom (your accent, background and panel colors). A change shows at once. Light themes never use pure white.
- **Frame style**: five styles (thin soft line, card with shadow, two layers, accent line on top, active panel in the session color), thickness and corner radius sliders, automatic or custom color; remembered separately for dark and light themes. It applies to the SFTP cards, banners and the colored frame of a session terminal.
- **Widget style**: Flat, Soft or Curve (gradient sheen on buttons and tabs, relief edges).
- **Soft 3D** icon style (Options > Icons > Icon style): the full set of menu, toolbar and SFTP icons in a soft, lit look.
- Connection state is shown clearly: a colored chip (Connected, Connecting, Aborted, Disconnected, Reconnecting) with a Reconnect button at the top right of the main toolbar and of the SFTP toolbar, and in the status bar. The tab list (▼) shortens long names, has a status dot per tab and shows the full name as a tooltip.
- Session Properties tabs are rounded pills; connection banners are full-width cards.

### 0.6.41 notes

- A running SSH tab that has not printed anything yet shows a **Connecting… N s** banner with Cancel.
- Quick Connect: the list has its own headers: Saved sessions, Recent, Tagged hosts.
- Colored tabs are outlined in the color of their session (soft fill, stronger outline for the tab in use) instead of filled.
- The status bar also shows the session's Session Manager group.

### 0.6.40 notes

- The new look reaches every window: Session Properties, Options and the dialogs use rounded fields and buttons, a soft bluish dark palette, round check boxes with a tick, and small section titles with an accent bar.
- A cut SSH connection shows a banner at the bottom of the terminal: Reconnect and Log, or the count of the automatic reconnect with Now and Stop. A colored session also has a band above its terminal with its name and user@host. Tabs are rounder.
- Quick Connect lists saved sessions and recent connections that fit what you type, above the tagged KeePass hosts.
- SFTP: the right-click menu of a file offers **Resume Upload / Resume Download (N done)** when the other side has a shorter copy (also a `.part` file). The path box no longer pushes the server card out at a narrow width.

### 0.6.39 notes

- Menus: softer, rounder (12 px) with a colored badge behind each icon, no line on top; the hover is a rounded pill with a thin outline; Close / Exit / Delete entries are red. A long session or file name in a menu header ends in `…` and the menu keeps its width.
- Right-click on a tab or the terminal: **Set Color** is a submenu (Green, Red, Orange, Blue, Purple, Teal, Custom…, No Color). The color of a session now also frames its terminal and fills the status chip at the bottom.
- Session Properties: the Colors page is called **Appearance** and sits second.
- SFTP: this computer (client, blue) and the server (amber) are separate cards; the disk of this computer is a drop-down with free room for each disk and Home, Desktop, Downloads, Documents.
- SFTP: when a file on the other side is shorter than the one you send or fetch, the question offers **Resume**: it goes on from where the copy stopped (if the end does not match, it starts again).

### 0.6.38 notes

- Tab groups are gone (the group label, Add Tab to New Group, grouping by Session Manager group and their settings; old settings keys are ignored). Each session keeps its own tab color.
- New menu style everywhere: rounded menus with a blue-to-teal line on top, section headers (New, Import, Panels, Panes, Font, Session, Close, Layout…), a rounded hover with a bar on its left, shortcuts as keycaps, switches instead of ticks, round marks in Tab Bar Position and Session Manager Side, Exit / Close All Tabs / Delete / Disconnect red on hover, and a header in right-click menus with the tab's color, name and user@host (or the file's name, size and rights). View > Font is one row: Smaller | 14 pt | Larger. The open menu's title is a blue pill.
- SFTP: the same style in its menus (Go to, Access, Sort by as one row Name | Size | Date; Transfer, Open, Change), a tool bar with Upload | Download as one pair, and the F-key bar as keycaps, with F3 View and F4 Edit.
- SFTP Transfers panel, Pause, Skip, a clearer overwrite question, and resuming of cut off uploads and downloads (see *Transfers and resuming*).
- Cancelling a transfer no longer closes the SFTP connection.

### 0.6.37 notes

- **Add Tab to New Group** puts only the tabs you pick into the new group. "Group Tabs" is gone from the tab menu; grouping by Session Manager group is now only a choice in Options > Window > Tabs and panels, off by default. Earlier settings are not read, so it starts off again and nothing is grouped on its own.
- Options > Window > Tabs and panels > **Tabs**: a **Tab size** slider (70 to 180 %) that grows or shrinks the tabs, the group label and the text in them; **Tab color** (tabs with no color of their own and in no group) and **Group color** (new groups) are defaults for all tabs, off by default.
- Tabs outside a group keep the color of their session; the group label and the line under it show only for groups you made.

### 0.6.36 notes

- Done in a new group keeps the group open (before, it folded it). An open group shows "▼ Name", a folded one "▶ Name (n)"; the label text sits in the middle of the block, also in the side list.
- Tab groups are made only when you make one (tab menu > Add Tab to New Group). Opening a tab no longer creates a group by itself.
- "Group Tabs" (tab menu, Options > Window > Tabs and panels) is an explicit choice, off by default. Settings files from earlier versions that had it on are not read as on: turn it on again if you want tabs grouped by their Session Manager group.

### 0.6.35 notes

- Tab groups look like tabs: the label of a group is a block as tall as a tab, in the group's color, right before the group's tabs; the tabs of an open group take the group's color and a thin line in that color runs under them. A folded group is just the block, e.g. "▶ Test (3)". Click the block to fold or unfold.
- Group color: besides the ready colors there is **Custom** (a color picker and a `#rrggbb` field), in the group's dialog and in the right-click menu of its label.
- The ▼ list of tabs only has Close All Tabs and Session Manager Side; Tab Bar Position and New Tab Group stay in the tab menu (and View).
- In the Session Manager a session whose tab is in a tab group shows the group's color as a thin bar beside its row (display only: the session's own saved color is not changed).

### 0.6.34 notes

- New tab group: tab menu > Add Tab to New Group (or ▼ list > New Tab Group) creates "Group 1" at once; then click the tabs that belong in it (a tick marks them, click again to take one out). **Done** or Enter finishes: the group stays open, its tabs in the group color with a thin line under them. Click the label to fold it into "▶ Group 1 (3)" and again to open it.
- A folded group hides all its tabs; the tabs of an open group stand together in one frame of the group's color.
- The Session Manager is softer: taller rows, a status dot (filled while connected), the host on the right, colored group headings with a count, and a filter and two buttons of one style.
- The Session Manager is hidden and shown with a thin handle on its edge (click to fold it to a narrow strip, click the strip to open it again). The old pin and close buttons are gone.

### 0.6.33 notes

- Tab groups: right-click a tab > Add Tab to New Group. Each group has a name and a color, shown as a label in the tab bar; click the label to fold or unfold it, right-click it to rename, recolor, ungroup or close the group. Tabs are dragged into a group, out of it, and to any place in the tab bar.
- Group Tabs now makes such tab groups from the Session Manager groups.
- The tab bar can be at the top, bottom, left or right (a list of tabs at the sides), and the Session Manager on the left or right side: View menu, tab menu, or Options > Window > Tabs and panels.

### 0.6.32 notes

- Glossy icons are complete: every entry of the top menus, the toolbar, the tab menu, the terminal menu, the Session Manager menus (session and group) and the file window menus has its own glossy picture, also the toolbar lock button.
- The session menu (Connect, Open SFTP, Properties, Duplicate, Group Selected, Move to, Delete), the group menu and the tab menu now have icons in every style.
- Icons are larger. Options > Window > Icons > "Icon size": Small, **Medium** (the default: 18 in menus, 24 in the toolbar) or Large.
- View > Session Manager, Pin Session Manager, Group Tabs and Show Hidden Files are menu entries with an icon and a tick when on.

### 0.6.31 notes

- Tab colors: Set Color… in the tab menu, the terminal menu and the Session Manager gives a session (or a whole group) its own theme, background and tab color. Session Properties has a new Colors page. Colors are saved and come back each time the session opens.
- Group Tabs (tab menu): tabs are shown under the group of their session, with the group's color; a group can be folded.

### 0.6.30 notes

- Icons in the top menus (File, View, Options, Snippets, Help), in the toolbar and in the right-click menu. Options > Window > Icons > "Icon style": **Lines** (the old look, the default), **Tango** (the Tango icon library, public domain, see `assets/tango/README.txt`) or **Glossy** (drawn for tabterm; entries without a glossy picture use the line icon).
- The same page lists every entry with a preview and a drop-down to pick your own imported icon for it ("Style default" goes back to the style); "Reset all to the style" clears them.
