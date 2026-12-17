# Troubleshooting

## Hot reload

With **Auto-reload on save** enabled (default), kern polls the plugins directory
every second and reloads any plugin whose `.lua` or `plugin.toml` mtime changed.
Reloading drops all of the plugin's commands, keymaps, badges, timers, event
subscriptions, and link matchers, then re-runs its entrypoint. If that fails,
the plugin enters the **Error** state — the previous registrations stay gone
until it loads cleanly again.

Manually: **⌘⇧P → Reload Plugins** or the Reload buttons in Settings → Plugins.

## Reading logs

Settings → Plugins → your plugin → **Logs** shows the last 100 `kern.log.*`
entries with ages, plus the error message when the plugin is in the Error state.
`print()` is not wired anywhere — use `kern.log`.

## Watchdog timeouts

```
plugin timed out after 50ms
```

An interactive callback (event handler, command, modal action) exceeded its
50 ms budget. Typical causes: `while … do` loops waiting for state, string
processing over the entire `output` event text, or accidental recursion. Move
heavy work out of the hot path: `kern.process.exec` and `kern.http` already run
off-thread, and `kern.timers.set_timeout(0 or 1, …)` defers work to a later
tick.

`setup()` gets a more generous 500 ms — if even that trips, the entrypoint is
doing something pathological at load time.

## Permission errors

A call returning `nil` when you expect a value? Capture the second return:

```lua
local ok, err = kern.panes.send_text(0, "ls\n")
if not ok then kern.log.error(err) end   -- "permission denied: pty.write"
```

Then:

1. Declare the permission in `plugin.toml` / the `-- @kern-permissions:` header.
2. For Git-installed plugins, approve it in Settings → Plugins — the plugin
   stays **Pending Approval** until every sensitive permission it requests is
   approved.
3. Reload the plugin after editing the manifest.

Remember the permission is *both* requested and granted — the manifest request
alone doesn't grant anything for Git installs, and approval without a manifest
request does nothing either.

## Common pitfalls

- **Link patterns are Rust regexes.** `'PROJ-\d+'` in Lua is the string
  `PROJ-d+` — write `'PROJ-\\d+'`. Invalid regexes return `nil, "invalid regex"`.
- **`require` is confined.** `require("util")` loads `util.lua` from your plugin
  directory; `require("../shared")` is rejected. Absolute paths outside the
  plugin directory are too.
- **Pane/tab ids are indices.** They shift as panes close; look them up fresh
  with `kern.panes.active()` / `kern.panes.list()` instead of caching.
- **Modals are one-at-a-time.** Opening a second modal replaces the first.
- **`send_text` doesn't press Return for you.** Append `\n` to execute a command.
- **`output` is fire-hose data.** Don't parse the world in it; prefer
  `prompt_start`/`cwd_change` when you can.
- **Timers stop on reload.** Re-create them in your entrypoint, not in response
  to other callbacks, or they'll multiply across reloads (kern drops them, but
  subscriptions created twice inside one session still fire twice).

## Debugging workflow

1. Edit, save — hot reload picks it up.
2. Check the plugin card in Settings → Plugins for Error state and logs.
3. Add `kern.log.info` breadcrumbs; they accept any string.
4. Worst case, strip the entrypoint to a single `kern.log.info("loaded")` and
   build back up — if even that fails, check for Lua syntax errors, which are
   reported verbatim in the Error state.
