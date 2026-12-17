# Manifest & permissions

## Structured plugins: `plugin.toml`

```toml
id = "git-status-badge"          # required: ASCII alphanumeric, - or _; single path segment
name = "Git Status Badge"        # display name (falls back to id)
version = "1.0.0"
description = "Branch in the header"
author = "you"
entry = "init.lua"               # optional, default "init.lua"
min_kern_version = "0.1.0"       # optional
permissions = ["process.exec", "events", "ui", "commands"]

# Optional settings schema; values live in plugins.toml under
# [plugins.<id>.config] and are read with kern.config.get(key, default).
[settings.base_url]
type = "string"
default = "https://example.com/"
description = "Base URL"
```

`entry` may reference further modules with `require`, confined to the plugin
directory (see sandbox rules below).

## Single-file plugins

Any `<name>.lua` file directly inside the plugins directory is a plugin. Optional
metadata is read from header line comments:

```lua
-- @kern-name: Quick Snippets
-- @kern-description: A palette of handy shell snippets.
-- @kern-version: 1.0.0
-- @kern-permissions: pty.write ui commands

...
```

`-- @kern-permissions:` accepts comma- and/or whitespace-separated permission
strings. Single-file plugins are the user's own automation, so they are
additionally granted `pty.write` and `clipboard` by default.

## Permissions

| Permission     | String          | Sensitive | Gates |
| -------------- | --------------- | --------- | ----- |
| Commands       | `commands`      | no  | `kern.commands`, tab/pane management |
| Keybindings    | `keybindings`   | no  | `kern.keymaps` |
| Events         | `events`        | no  | `kern.events` |
| Ui             | `ui`            | no  | `kern.ui` (toasts, modals, badges, palette) |
| Themes         | `themes`        | no  | `kern.themes` |
| Icons          | `icons`         | no  | `kern.icons` |
| Links          | `links`         | no  | `kern.links` |
| Storage        | `storage`       | no  | `kern.storage` |
| PtyWrite       | `pty.write`     | yes | `kern.panes.send_text`, `kern.panes.paste` |
| PtyRead        | `pty.read`      | yes | `kern.panes.screen_text`, `selection`, `cwd` |
| Clipboard      | `clipboard`     | yes | `kern.clipboard` |
| Notifications  | `notifications` | yes | `kern.ui.notify` |
| FsRead         | `fs.read`       | yes | reserved |
| FsWrite        | `fs.write`      | yes | reserved |
| FsReadAny      | `fs.read_any`   | yes | reserved |
| ProcessExec    | `process.exec`  | yes | `kern.process.exec` |
| NetHttp        | `net.http`      | yes | `kern.http.request` |

The non-sensitive permissions are granted automatically to every local plugin.
A denied sensitive call does not crash the plugin: the API returns
`nil, "permission denied: <perm>"` and appends a warning to the plugin log.

### How sensitive permissions get granted

- **Single-file `.lua` scripts** — trusted user automation; their requested set
  is granted outright.
- **Local structured plugins** (copied into the plugins directory by hand) —
  their manifest requests are honored.
- **Git-installed plugins** — sensitive permissions require explicit approval.
  Until then the plugin shows as **Pending Approval** in Settings → Plugins and
  nothing executes. Approving the last missing permission activates it
  immediately; revoking reloads it without that capability.

Individual permissions can be approved or revoked at any time with the switches
in Settings → Plugins, persisted in `~/.config/kern/plugins.toml`:

```toml
[plugins.git-status-badge]
enabled = true
approved_permissions = ["process.exec"]
denied_permissions = []

[plugins.git-status-badge.config]
some_key = "value"
```

## Sandbox

Each plugin runs in a sandboxed Lua 5.4 VM:

- Only `table`, `string`, `math`, `utf8`, `coroutine`, and a trimmed `package`
  library are loaded.
- `os`, `io`, `debug`, `dofile`, `loadfile`, `package.loadlib`,
  `package.cpath`, and `package.path` are removed.
- `require` is confined to the plugin's own canonicalized directory — `..`
  segments and absolute paths that escape it are rejected.
- Each plugin gets an isolated `_ENV`; plugins cannot see or clobber each
  other's globals.
- Plugins may either return a module table with `setup(ctx)` / `teardown()`
  functions, or simply register everything at the top level.

### Watchdog

Lua cannot preempt kern's UI thread:

- `setup()` gets a **500 ms** instruction budget.
- Interactive callbacks (events, commands, modal handlers, timers) get **50 ms**.

A plugin that exceeds the budget is aborted with a timeout error, which appears
in its log in Settings → Plugins; the terminal keeps running.

## Installing from Git

Settings → Plugins → **Install from Git** accepts:

- `owner/repo` shorthand (expands to `https://github.com/owner/repo.git`)
- full `https://…` URLs
- `git@…` SSH URLs

`file://` URLs, empty input, whitespace, leading `-` flags, and empty/dot path
segments are rejected. kern clones with `git clone --depth 1 -- <url>` into a
sibling temp directory inside the plugins folder, validates `plugin.toml` and
the entrypoint, then atomically renames it into place. The `.git` directory is
kept so **Update** can run `git pull --ff-only` later.
