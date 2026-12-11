# tabterm

A tabbed SSH session manager for Windows and Linux, written in Rust.
Sessions are kept in a folder tree on the left, connections open in tabs.

**Status: early version (0.1).**

## Features

- Session Manager with nested folders and a filter
- Tabs with connection status, reconnect, Quick Connect
- Uses the system OpenSSH client, so `~/.ssh/config`, agents, jump hosts and
  host key checking work as usual
- Imports saved PuTTY sessions (host, port, user, OpenSSH key path)
- Select to copy, right-click to paste, confirmation for multi-line pastes
- Optional legacy algorithms per session for old network devices
- No telemetry. Passwords are never stored.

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

## Files

Sessions are stored as JSON:

- Linux: `~/.config/tabterm/sessions.json`
- Windows: `%APPDATA%\tabterm\config\sessions.json`

Set `TABTERM_CONFIG` to use another file.

## Not yet

Mouse reporting to remote programs, saving logs, sending a command to all
tabs, button bar, SFTP, serial and Telnet, `.ppk` keys (convert them with
PuTTYgen).

## License

MIT or Apache-2.0, at your option.
