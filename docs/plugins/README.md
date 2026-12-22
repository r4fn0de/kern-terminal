# Plugins

Kern is scriptable in **Lua 5.4**. Plugins can register Command Palette commands
and keybindings, react to terminal events, draw header/sidebar badges, open
declarative modals, apply custom themes, register app icons, make text
⌘-clickable, persist state, and (with your approval) write to the PTY, spawn
processes, and make HTTP requests.

## Layout

```
~/.config/kern/
├── plugins.toml            # registry: enabled flags, approvals, per-plugin config
├── plugins/                # your plugins live here
│   ├── quick-snippets.lua  # single-file plugin
│   └── git-status-badge/   # structured plugin
│       ├── plugin.toml
│       └── init.lua
└── plugin-data/
    └── <plugin-id>/
        └── store.json      # kern.storage persistence
```

## Quickstart (2 minutes)

### Single-file plugin

Drop a `.lua` file into `~/.config/kern/plugins/`:

```lua
-- @kern-name: Hello
-- @kern-description: My first plugin
-- @kern-version: 1.0.0

kern.commands.register({
    id = "hello.say-hi",
    title = "Say Hi",
    category = "Demo",
    run = function()
        kern.ui.toast("hello from lua!")
    end,
})
```

Press **⌘⇧P**, choose **Reload Plugins**, then run **Say Hi** from the palette.

Single-file plugins support optional metadata header comments
(`-- @kern-name:`, `-- @kern-description:`, `-- @kern-version:`,
`-- @kern-permissions:`). They are trusted automation: the safe permission set
plus `pty.write` and `clipboard` are granted automatically.

### Structured plugin

For anything larger, use a directory with a manifest:

```
~/.config/kern/plugins/my-plugin/
├── plugin.toml
└── init.lua
```

```toml
# plugin.toml
id = "my-plugin"
name = "My Plugin"
version = "1.0.0"
description = "Does a thing"
author = "you"
entry = "init.lua"          # optional, this is the default
permissions = ["events", "ui", "commands"]
```

See [`manifest-and-permissions.md`](manifest-and-permissions.md) for the full schema.

## The Command Palette

**⌘⇧P** opens the palette. It lists the built-in Kern commands plus every
command registered by active plugins; type to filter, `↑`/`↓` to move, `Enter`
to run, `Esc` to close. Plugins can also open it themselves with
`kern.ui.open_palette()`.

## Settings → Plugins

Open Settings (⌘,) and pick **Plugins** (⊕) to:

- **Install from Git**: paste `owner/repo` or a full HTTPS/SSH URL.
- Toggle plugins on/off, reload them, update Git copies, or remove them.
- Review and approve/revoke **sensitive permissions** per plugin.
- Inspect per-plugin logs and the last error.

Git-installed plugins that request sensitive permissions stay inert
(*Pending Approval*) until you approve them here.

## Documentation

- [`manifest-and-permissions.md`](manifest-and-permissions.md): plugin.toml schema,
  metadata headers, the permission model, sandbox rules, Git installs.
- [`api-reference.md`](api-reference.md): every `kern.*` namespace with
  signatures, payloads, and snippets.
- [`events-and-ui.md`](events-and-ui.md): events, modals, badges, themes,
  icons, link matchers.
- [`troubleshooting.md`](troubleshooting.md): hot reload, logs, watchdog,
  common errors.

## Examples

Ready-to-copy plugins live in [`examples/plugins/`](../../examples/plugins/):

- **`quick-snippets.lua`**: single-file; a snippet picker modal feeding the shell.
- **`git-status-badge/`**: structured; branch + dirty state as a clickable header badge.
- **`jira-links-and-theme/`**: structured; ⌘-clickable ticket links, custom theme, app icon.
- **`agent-console/`**: structured; one console for the CLI coding agents (Pi, OMP,
  Codex, Claude Code): an attention badge in the header, a filtered agent list,
  and a chat. Running an agent opens its chat; when the agent speaks ACP
  (Agent Client Protocol) the chat is a native full-frame GUI driving the agent
  itself, otherwise it is a dock over the terminal.

## Editor autocomplete (LuaLS)

Type definitions ship in [`types/kern.lua`](types/kern.lua). Point the Lua
Language Server at them from your plugin workspace:

```jsonc
// .luarc.json
{
  "workspace.library": ["/path/to/kern-terminal/docs/plugins/types"],
  "runtime.version": "Lua 5.4"
}
```

Then `-- kern` globals get completion, inline docs, and diagnostics in
VS Code, Neovim, and Zed.
