# Writing and installing plugins

A plugin adds a protocol to tabterm (RDP, Telnet, VNC viewer, your own tool).
It does **not** run code inside tabterm. When you open a session of the plugin's
protocol, tabterm opens a tab and starts the program that the plugin names. The
host, port and user of the session are put into the program's arguments. A
graphical program (an RDP client, say) opens its own window; the tab shows its
text output and stays until the program exits.

## Layout

A plugin is a folder with a file `plugin.toml`. It may hold up to 20 more plain
files (scripts and so on; no sub folders, 5 MB in all).

```
rdp/
  plugin.toml
  helper.sh        (optional)
```

## plugin.toml

```toml
name = "RDP (Remote Desktop)"        # required, shown in Options > Plugins
description = "Opens the Remote Desktop client."
version = "1.0"
author = "you"
protocol = "rdp"                      # required, see below
label = "RDP"                         # name in the Protocol list of a session
default_port = 3389                   # used when a session has no port

[linux]                               # one table per system
program = "xfreerdp"
args = ["/v:{host}:{port}", "/u:{user}", "/cert:ignore"]

[windows]
program = "mstsc"
args = ["/v:{host}:{port}"]

# [macos] is the same; [default] is used by a system with no table of its own.
```

**protocol** is the short id stored in sessions: 1 to 32 characters from `a-z`,
`0-9`, `-` and `_`. `ssh` and `serial` are reserved. Two plugins cannot use the
same protocol. Do not change it after people have made sessions with it.

### Placeholders

Written in `program` and in `args`:

| Placeholder | Is replaced by |
|---|---|
| `{host}` | host of the session |
| `{port}` | port of the session, or `default_port` |
| `{user}` | user of the session |
| `{name}` | name of the session |
| `{dir}`  | folder of the plugin (to start your own script: `program = "{dir}/helper.sh"`) |

* Every element of `args` is one argument. There is **no shell**, so spaces and
  quotes in a value cannot add arguments.
* An argument that contains `{user}` is left out when the session has no user.
* A host or user that starts with `-` or `/`, or holds a space or a control
  character, is refused.
* Passwords are not passed to plugins. The program asks for the password itself
  (the tab is a real terminal, so a prompt works).

## Installing

Options > Plugins:

* **Install** takes a plugin folder or a lone `plugin.toml`: type the path, or
  drop it on the window. It is copied to the `plugins` folder beside the
  sessions file (Options > Global > Paths shows where that is).
* **Install examples** adds a bundled Telnet plugin, to see how a plugin looks.
* Or copy the folder into `plugins` yourself and reopen Options.

A new plugin is **off**. Tick its checkbox to switch it on; its protocol then
appears in the Protocol list of the session dialog. **Remove** deletes it (not
while sessions still use it).

## Safety

A plugin starts programs on your computer with your rights. Install only plugins
you have read: `plugin.toml` is short. tabterm checks the values it puts into the
arguments but cannot judge the program you named.

## Sharing

A plugin is its folder: zip it, publish it, and tell people to unzip it and use
Options > Plugins > Install.
