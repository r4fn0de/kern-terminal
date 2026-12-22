# API reference

Every plugin sees a global `kern` table. Permission-gated calls that are denied
return `nil, "permission denied: <perm>"` and log a warning; they never raise.
Other validation failures (bad regex, bad chord) also return `nil, err`.

`kern.version` is the host version string; `kern.dark` is a boolean reflecting
the current light/dark appearance.

## kern.commands

Register palette commands.

```lua
kern.commands.register({
    id = "my.cmd",            -- required, unique per plugin
    title = "Do a Thing",     -- shown in the palette
    description = "…",        -- optional palette tooltip
    category = "Mine",        -- optional grouping
    shortcut = "cmd+shift+g", -- optional, displayed as a pill
    run = function(args)      -- required
        kern.ui.toast("done")
    end,
})
kern.commands.unregister("my.cmd")
kern.commands.run("my.cmd", { any = "json value" })
```

`register` and `unregister` require `commands`. `run` dispatches asynchronously
through the host like a palette activation.

## kern.keymaps

```lua
kern.keymaps.bind("ctrl+g", "my.cmd")          -- a command id…
kern.keymaps.bind("alt+j", function() end)     -- …or a function
kern.keymaps.bind("ctrl+b>c", "my.cmd")       -- a sequence
kern.keymaps.bind("resize/left", "my.shrink") -- inside a mode
kern.keymaps.unbind("ctrl+g")
```

Chords are `cmd`, `shift`, `alt`, `ctrl` modifiers joined with `+` plus a single
key: `"cmd+shift+g"`, `"alt+j"`, `"ctrl+k"`. Join chords with `>` for a
sequence. Prefix a binding with `mode/` to put it in a named mode. Invalid
chords return `nil, err`. Plugin keybindings never override Kern's own
shortcuts (e.g. ⌘,) unless they are part of a sequence or an active mode.
Requires `keybindings`.

```lua
kern.keymaps.mode("resize", { exclusive = false })
kern.keymaps.enter_mode("resize", { once = false })
kern.keymaps.exit_mode()          -- pops one mode, returns its name
kern.keymaps.exit_all_modes()
kern.keymaps.active_modes()       -- { { name, once, exclusive }, … }
kern.keymaps.remove_mode("resize")
kern.keymaps.list()               -- { { binding, mode?, command? }, … }
```

Mode names use lowercase letters, digits, `_` and `-`. An exclusive mode
swallows keys with no binding in it. `once` leaves the mode after one shortcut
runs. `unbind("resize/left")` also blocks `left` in that mode, so it does not
fall back to what it does elsewhere. Resolution is: pending sequence, then each
active mode newest first, then the global keymap; inside a scope the newest
binding wins. See [Keybindings](../customize/keybindings.md) for the full
syntax.

## kern.tabs

Tab indices are integers. All mutating calls require `commands` and apply
asynchronously; the read calls are free.

```lua
local tabs = kern.tabs.list()
-- { { id = 0, title = "zsh", pinned = false, active = true }, … }
local active = kern.tabs.active()          -- integer
kern.tabs.new()
kern.tabs.focus(tab)
kern.tabs.rename(tab, "deploy")
kern.tabs.pin(tab, true)
kern.tabs.close(tab)
```

## kern.panes

```lua
local pane = kern.panes.active()           -- integer or nil
local panes = kern.panes.list()
-- { { id = 0, tab = 0, title = "zsh", active = true, weight = 1.0, zoomed = false }, … }
kern.panes.split()                         -- commands
kern.panes.close(pane)                     -- commands
kern.panes.zoom(pane)                      -- commands; toggles
kern.panes.resize(delta, pane)             -- commands; e.g. -0.15
kern.panes.balance()                       -- commands
kern.panes.send_text(pane, "ls\n")         -- pty.write
kern.panes.paste(pane, "multi\nline")      -- pty.write
local screen = kern.panes.screen_text(pane) -- pty.read → string or nil
local sel = kern.panes.selection(pane)      -- pty.read → string or nil
local cwd = kern.panes.cwd(pane)            -- pty.read → string or nil
local activity = kern.panes.activity(pane)
-- { state = "working"|"done"|"blocked"|"error"|"paused"|"idle",
--   progress = 42,          -- only when the program reported a percentage
--   heuristic = false }     -- true when inferred from output recency
local program = kern.panes.program_status(pane)
-- { state = "Waiting for answer", app = "pi", title = "…", msg = "…" } or nil
```

`send_text` writes raw bytes to the PTY (include `\n` to execute);
`paste` uses the bracketed-paste path.

## kern.events

```lua
local sub = kern.events.on("cwd_change", function(e)
    kern.log.info("pane " .. e.pane .. " now in " .. e.cwd)
end)
kern.events.off(sub)
```

Requires `events`. See [events-and-ui.md](events-and-ui.md) for every event and
its payload table.

## kern.ui

```lua
kern.ui.toast("saved")                              -- ui
kern.ui.notify("Build finished", "12 warnings")     -- notifications

kern.ui.set_header_badge("git", {                   -- ui
    text = "main ●",
    tone = "warning",        -- neutral | info | success | warning | danger
    tooltip = "dirty",
    on_click = function() end, -- optional; omit for a static badge
})
kern.ui.remove_header_badge("git")

kern.ui.set_sidebar_badge(tab, "ci", { text = "3", tone = "info" })
kern.ui.clear_sidebar_badge(tab, "ci")

kern.ui.set_status("clock", {                       -- ui
    text = "12:00",
    tone = "neutral",        -- neutral | info | success | warning | danger
    tooltip = "Local time",
    align = "right",         -- left (default) | right
    on_click = function() end, -- optional
})
kern.ui.clear_status("clock")

kern.ui.open_palette()
kern.ui.open_modal({ … })    -- see events-and-ui.md
kern.ui.close_modal()
kern.ui.open_panel({ … })    -- see events-and-ui.md
kern.ui.update_panel({ title = "…", lines = { … }, append = { … } })
kern.ui.close_panel()

-- Callback-shaped sugar over open_modal:
kern.ui.input({ title = "Rename", value = "old" }, function(e) end) -- e.text
kern.ui.pick({ title = "Pick", items = { "a", "b" } }, function(e) end) -- e.item
```

`input` options: `id`, `title`, `placeholder`, `value`, `confirm_label`,
`cancel_label`, `on_submit`, `on_cancel`. `pick` options: `id`, `title`,
`items`, `on_select`, `on_cancel`.

## kern.themes

```lua
kern.themes.register("Kern Midnight", {
    dark = true,
    fg = "#d6ddf0", bg = "#101425",
    cursor = "#d6ddf0", selection = "#2a3a6e",
    ansi = {
        "#1b2040", "#f26d6d", "#5ad68b", "#f0c674",
        "#6d8ef2", "#c792ea", "#5ac8d6", "#d6ddf0",
        "#3a4170", "#ff8585", "#7aeaa5", "#ffd98a",
        "#8aa5ff", "#dba8f5", "#7adce8", "#ffffff",
    },
})
kern.themes.apply("Kern Midnight")
```

You need the `themes` permission to register and apply themes. Colors are
`#rrggbb` strings. Set `dark = false` for a light palette (the default is
`true`). Provide all 16 ANSI entries; missing slots are black.

`kern.themes.apply(name)` queues a request. Calling `kern.themes.current()`
immediately afterward can still return the previous plugin theme name or
`nil`. It never returns a built-in palette name. The plugin palette
[only applies in its matching mode](events-and-ui.md#custom-themes).

## kern.icons

```lua
kern.icons.register_app_icon({
    id = "jira",
    match_commands = { "jira" },          -- pane foreground command matches
    match_titles = { "jira" },            -- …or the pane title
    svg_path = "M7 1 L13 7 L7 13 L1 7 Z", -- path in a 14×14 viewbox
    color = "#ffffff",                    -- glyph color
    bg = "#2a3a9e",                       -- badge background
})
```

Requires `icons`. Matching panes show this icon in the sidebar and session
header instead of the auto-detected one. Registering the same `id` again
replaces it.

## kern.links

```lua
kern.links.register_matcher({
    id = "jira-ticket",
    pattern = "PROJ-\\d+",
    on_click = function(e)
        kern.log.info("clicked " .. e.text)
    end,
})
```

Requires `links`. **Patterns are Rust regexes, not Lua patterns**, and inside a
Lua string backslashes must be escaped, so regex `PROJ-\d+` is written
`'PROJ-\\d+'`. An invalid regex returns `nil, "invalid regex: …"`. Matches are
highlighted; ⌘-clicking one fires `on_click` with `{ text = "<match>" }`. Plugin
matchers win over Kern's built-in URL detection.

## kern.clipboard

```lua
kern.clipboard.write("text")                      -- clipboard
kern.clipboard.read(function(e)                   -- clipboard
    kern.log.info("clipboard: " .. (e.text or ""))
end)
```

Reading is asynchronous; the callback receives `{ text = "…" }`.

## kern.storage

Per-plugin persistent key/value store at
`~/.config/kern/plugin-data/<id>/store.json`. Requires `storage`.

```lua
kern.storage.set("last", { when = "today", count = 3 })
local v = kern.storage.get("last")   -- table, or nil if absent
kern.storage.delete("last")
```

Values must be JSON-serializable (nil, booleans, numbers, strings, plain
tables); anything else returns `nil, "value is not serializable"`.

## kern.config

```lua
local base = kern.config.get("base_url", "https://example.com/")
```

Reads the plugin's own configuration from `[plugins.<id>.config]` in
`plugins.toml`. No permission required. Returns `default` when unset.

## kern.timers

```lua
local t = kern.timers.set_timeout(1000, function() end)    -- ms, one-shot
local i = kern.timers.set_interval(5000, function() end)   -- ms, repeating
kern.timers.clear(t)
```

Callbacks fire on Kern's main loop with the usual 50 ms budget. Timers are
cancelled automatically when the plugin is unloaded.

## kern.process

```lua
kern.process.exec("git", { "status", "--porcelain" },
    { cwd = "/repo", timeout_ms = 5000 },           -- opts optional
    function(result)
        -- result = { ok, stdout, stderr, code }
    end)

-- A long-running child you keep talking to (an ACP agent, a REPL):
local handle = kern.process.spawn("omp", { "acp" }, { cwd = "/repo" }, {
    on_line = function(e) end,   -- e = { handle, stream, line }; stream is
                                -- "stdout" or "stderr", one line at a time
    on_exit = function(e) end,   -- e = { handle, code }; runs after every line
})
kern.process.write(handle, '{"jsonrpc":"2.0","id":0,"method":"initialize"}\n')
kern.process.close_stdin(handle) -- the child sees EOF
kern.process.kill(handle)
```

All of these require `process.exec`. `exec` runs off the UI thread; its
callback fires on the main loop with a 15 s default timeout (minimum 100 ms).
A timeout kills the process and yields `ok = false` with
`stderr = "process timed out"`; `ok` is the exit status, so a non-zero exit
means `ok = false` with output intact. `spawn`'s reader threads deliver lines
through the same callback queue, so the exit callback never overtakes output.
A spawned child is killed when its plugin unloads.

## kern.http

```lua
kern.http.request({
    method = "POST",                    -- default "GET"
    url = "https://api.example.com/x",  -- required
    headers = { ["content-type"] = "application/json" },
    body = '{"a":1}',
    timeout_ms = 10000,                 -- default 15000
}, function(res)
    -- res = { ok, status, body, error }
end)
```

Requires `net.http`. Runs off the UI thread. `ok` is true for 2xx/3xx statuses;
on transport errors `status` is 0 and `error` describes the failure.

## kern.json

```lua
local text = kern.json.encode({ a = 1 })   -- '{"a":1}'
local value = kern.json.decode(text)       -- table
local empty = kern.json.array({})          -- encodes as [], not {}
```

`decode` raises on invalid JSON, so wrap it in `pcall` for untrusted input.

## kern.log

```lua
kern.log.info("ready")
kern.log.warn("odd")
kern.log.error("broken")
```

Entries land in the plugin's 100-entry ring buffer, visible in
Settings → Plugins → your plugin → **Logs**.
