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


## Login scripts

A plugin with `kind = "login-script"` does not add a protocol. It answers the
prompts that come **after** an SSH session has connected, for example the menu
of a bastion host that asks which machine to open and then for its login and
password. In the session window choose it under **After login**.

Every time the session connects, tabterm asks for the `fields` and then plays
the `steps`: each step waits for its `expect` text in the output that follows
the previous step, then sends `send` and Enter. Only the current step is
watched, so a later prompt cannot fire a step early.

```toml
name = "Bastion menu"
protocol = "bastion"
kind = "login-script"
timeout_secs = 60            # whole script, default 60

[[fields]]
id = "target"                # used as {target} in the steps
label = "Machine IP"

[[fields]]
id = "login"
label = "Login"
default = "root"

[[fields]]
id = "pass"
label = "Password"
secret = true                # hidden, never saved, never shown in logs

[[steps]]
expect = "select one:"       # not case sensitive
send = "{target}"

[[steps]]
expect = "Username:"
send = "{login}"

[[steps]]
expect = "Password:"
send = "{pass}"
delay_ms = 300               # optional, default 200
```

When a script is chosen under *After login* in the session window, a settings
box appears there: plain fields (like the target) are saved with the session,
and no window is shown when connecting. A field can take its value from a
KeePass entry chosen in that box, so nothing is typed or saved:

```toml
[[fields]]
id = "login"
source = "keepass-user"      # the entry's user name

[[fields]]
id = "pass"
secret = true
source = "keepass-password"  # the entry's password, kept in memory only
```

If a value is missing (for example a secret field with no `source`), the
window asks for it when connecting, as before.

Values typed in the window live only in memory and are wiped when the script
ends or after `timeout_secs`. Values that are not secret are remembered until
tabterm closes. A script cannot run programs: it only types into the one tab it
belongs to. Plugin ids must not be `ssh`, `serial` or `local`.

### Choices and optional steps

A field with `options = ["a", "b"]` is a drop-down (the first is the default).
A field or a step with `when = "field_id=value"` is only used when that field
has that value. A step with `optional = true` may not appear at all: it is
skipped when the prompt of the step after it comes first.

## Gateways

`kind = "gateway"` is a login script for a bastion server (a PAM) that has a
menu of its own. Sessions go through it: in the session properties the
*Through* list names a server from *Options > Connection > <plugin name>*
(address, port, login and password from KeePass, and a separate address, port
and login for files). The session itself holds the machine: its host, user and
KeePass password. A gateway has no `fields`; the steps may use `{target}` (the
host of the session), `{user}` and `{password}`:

```toml
kind = "gateway"

[[steps]]
expect = "select one:"
send = "{target}"

[[steps]]                    # an account menu that only some machines have
expect = "select one:"
require = "{user}"           # the menu must list the user ...
send = "{user}"
otherwise = "M"              # ... else this is sent
optional = true

[[steps]]
expect = "Username:"
send = "{user}"
optional = true

[[steps]]
expect = "Password:"
send = "{password}"
optional = true
```

Change the password of the gateway once in KeePass and every session follows.
A group can be sent through a gateway at once: right click it > *Gateway for
All Sessions...*.

### One-time codes (2FA)

A step may send `{otp}`, the current one-time code (TOTP, RFC 6238). It is only
sent when *2FA* is ticked for the server and the KeePass entry of its login has
a custom field `TimeOtp-Secret-Base32` (KeePass also reads `TimeOtp-Length`,
`TimeOtp-Period` and `TimeOtp-Algorithm`). The secret stays in tabterm's memory:
the plugin only says where the code goes. Without a secret nothing is sent and
the log says so.

```toml
[[steps]]
expect = "Enter token"
send = "{otp}"
optional = true
```

For ordinary SSH servers that ask `Verification code:` (for example Google
Authenticator PAM), tick *2FA* in the session properties: the code is typed in
for you, at most three times per connection.

Keeping the secret in the same KeePass database as the password makes both
factors depend on one file; that is your decision.

### When the gateway ends the session

`reconnect_on = ["(Session Timeout)"]` lists texts the gateway prints when it
closes a session by itself. When one appears, the tab connects again (the login
script, the code and the menu choices run again), like after a lost connection.
It stops after 5 tries in a row. Switch it off with *Options > Connection > SSH
> Connect again when a connection ... is lost*.

## When a login script does not work

*View > Connection Log* (or right click a tab) shows what the server printed while connecting and which steps were found. Passwords are never written there. Reconnect, new tabs of the same session and split panes run the script too.


## X server

A plugin with `kind = "x-server"` does not add a protocol either. It tells
tabterm which X server to start for sessions that forward X11 (Windows), and
with which arguments. While it is on, the toolbar has the X server button at
the top right (▶ start, ■ stop, a green dot while a server runs) and Options
has the X11 page. Off, both are gone; `ssh -X` still works with an X server
started by hand.

tabterm comes with one, **X11 server (VcXsrv)** (`plugins/x11-server`). It is
put in the `plugins` folder and switched on at the first start; after that
switching it off or removing it is kept. It never starts the server by itself:
that is chosen on the X11 page. When none of its programs exists, the X
server button offers to download VcXsrv from its release page and install it.

```toml
name = "X11 server (VcXsrv)"
protocol = "x11-server"
kind = "x-server"

[windows]
program = "{programfiles}/VcXsrv/vcxsrv.exe"   # the first that exists is used
alternatives = ["{app}/xserver/vcxsrv.exe", "{dir}/vcxsrv.exe"]
args = [":{display}", "{options}"]
```

In `program` and `alternatives`: `{app}` (folder of tabterm.exe), `{dir}` (the
plugin's folder), `{programfiles}`, `{programfiles86}`, `{localappdata}`. In
`args`: `{display}` is the display number, and an argument that is just
`{options}` becomes the choices of the X11 page (mode, clipboard, OpenGL, DPI,
remote access, extra arguments). A program chosen on the X11 page wins over
the plugin's.
