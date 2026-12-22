# Events & UI

## Events

Subscribe with `kern.events.on(name, fn) -> sub_id`, unsubscribe with
`kern.events.off(sub_id)`. Handlers receive a single payload table.

| Event            | Fires when                                        | Payload |
| ---------------- | ------------------------------------------------- | ------- |
| `output`         | terminal output is written to a pane              | `{ pane, tab, text }` |
| `title_change`   | the pane title changes                            | `{ pane, tab, title }` |
| `cwd_change`     | the shell's working directory changes             | `{ pane, tab, cwd }` |
| `bell`           | the terminal rings the bell                       | `{ pane, tab }` |
| `prompt_start`   | a shell prompt is about to be drawn               | `{ pane, tab }` |
| `command_start`  | a shell command started (OSC 133;C)               | `{ pane, tab, command, cwd }` |
| `tab_open`       | a tab is created                                  | `{ id }` |
| `tab_close`      | a tab is closed                                   | `{ id }` |
| `pane_focus`     | focus moves to another pane                       | `{ pane, tab }` |
| `program_status` | a program-status notification fires               | `{ pane, tab, state, title, app, msg }` |
| `osc_custom`     | a custom OSC sequence arrives (e.g. `OSC 7502`)   | `{ pane, tab, code, body }` |
| `theme_change`   | Kern applies the current appearance or palette    | `{ dark }` |

Notes:

- `output` can be high-volume; keep handlers cheap and remember the 50 ms
  watchdog budget.
- `output` additionally requires the `pty.read` permission, since the terminal's
  text can contain secrets; subscribing with only `events` receives every other
  event but never this one.
- `prompt_start` doesn't carry the cwd; track it from `cwd_change` if you need
  both (the `git-status-badge` example does exactly this).
- `tab_open`/`tab_close` payload `id` is the tab index.
- Switching from Lagoon to Midnight can emit `theme_change` even though
  `dark` stays `true`. Editing the inactive palette does not emit the event.

## Declarative modals

`kern.ui.open_modal(spec)` shows a centered overlay. One modal at a time:
opening replaces. All four kinds close with `Esc` (fires `on_cancel` if set,
receiving `nil`).

```lua
kern.ui.open_modal({
    id = "picker", title = "Pick one", kind = "list",
    items = { "alpha", "beta", "gamma" },
    placeholder = "Filter…",
    on_select = function(e) end,   -- e.item is the picked string, nil if dismissed
})

kern.ui.open_modal({
    id = "rename", title = "Rename", kind = "input",
    body = "New name for the tab:",
    placeholder = "type here…",
    confirm_label = "Rename", cancel_label = "Cancel",
    on_submit = function(e) end,   -- e.text is the input
    on_cancel = function() end,
})

kern.ui.open_modal({
    id = "notes", title = "Notes", kind = "markdown",
    body = "Long explanatory text…",   -- rendered as wrapping text
})

kern.ui.open_modal({
    id = "sure", title = "Are you sure?", kind = "confirm",
    body = "This cannot be undone.",
    confirm_label = "Delete", cancel_label = "Keep",
    on_submit = function() end,    -- confirm pressed (nil payload)
    on_cancel = function() end,
})
```

In a `list` modal the user can type to filter, `↑`/`↓` to move, `Enter` or click
to select. In an `input` modal typing goes to the field and `Enter` submits.

## Persistent panels

`kern.ui.open_panel(spec)` docks a right-side panel that stays open while you
keep working: a transcript the plugin can keep appending to, plus an optional
input row. One panel at a time - opening replaces - and `Esc` closes it, firing
`on_close`.

```lua
kern.ui.open_panel({
    id = "chat", title = "Codex · pane 0",
    lines = {
        { text = "Codex · pane 0", role = "note" },
        { text = "Installing dependencies", role = "status",
          tone = "info", badge = "Running" },
        "plain agent prose",                      -- a bare string is an agent line
        { text = "fix the failing test", role = "user" },
    },
    placeholder = "Ask Codex…",                   -- omit for a read-only panel
    hint = "Enter sends · Esc closes",
    on_submit = function(e) end, -- e.text; the input clears and the panel stays
    on_close = function() end,
})

-- Stream more entries in without reopening:
kern.ui.update_panel({ title = "Codex · Working", append = { "compiling…" } })
kern.ui.update_panel({ lines = { { text = "replaces everything", role = "note" } } })
kern.ui.close_panel()
```

An entry's `role` styles it: `agent` (default prose), `user` (a bubble),
`status` (a card with a pill showing `badge` in the `tone` color: `neutral`,
`info`, `success`, `warning` or `danger`) or `note` (small muted text).
`streaming = true` marks a live entry with a trailing caret until it settles.

`mode = "frame"` makes the panel fill the content area instead of docking on the
right - the shape for a chat that replaces the terminal view. `passive = true`
keeps the keyboard in the terminal until the user clicks the input row, so a
panel opened by an event never steals keys from a running TUI.

While the panel has an input row, typing edits it and `Enter` submits.
Everything else - and the whole keyboard when the panel is read-only or
passive - still goes to the terminal.

## Badges

**Header badges** sit next to the session status in the sidebar header:

```lua
kern.ui.set_header_badge("git", {
    text = "main ●", tone = "warning", tooltip = "2 dirty files",
    on_click = function() end,   -- optional; makes the pill clickable
})
kern.ui.remove_header_badge("git")
```

**Sidebar badges** attach to a specific tab row:

```lua
kern.ui.set_sidebar_badge(tab, "ci", { text = "✓", tone = "success" })
kern.ui.clear_sidebar_badge(tab, "ci")
```

`tone` is one of `neutral`, `info`, `success`, `warning`, `danger`
(anything else renders neutral). Re-setting the same id replaces the badge.

**Status bar items** pin pills to a slim bar along the bottom of the window,
grouped left or right:

```lua
kern.ui.set_status("clock", {
    text = "12:00", tone = "neutral", align = "right",
    tooltip = "Local time", on_click = function() end,
})
kern.ui.clear_status("clock")
```

The bar stays hidden while no plugin has registered an item. Items are sorted by
id within each side, so a plugin's own layout is stable across redraws.

## Custom themes

Register a palette with `kern.themes.register(name, palette)` and activate it
with `kern.themes.apply(name)`. The `dark` field matches a mode; it does not
force Kern into that mode. A dark plugin theme takes precedence in dark mode,
while light mode still uses the saved light palette. The same rule applies in
reverse for a light plugin theme.

The palette supplies terminal defaults and tints the interface. If the
foreground and background brightness contradict `dark`, Kern uses neutral
interface colors for that mode. See the [API reference](api-reference.md#kernthemes)
and [appearance guide](../customize/appearance.md).

## Custom app icons

Panes whose foreground command or title matches a registered icon show it in the
sidebar and header instead of the built-in detection. `svg_path` is SVG path
data drawn in a 14×14 viewbox (the same mini-format Kern's own icons use);
`color` is the glyph, `bg` the rounded-square badge behind it.

## Link matchers

Plugin-registered regexes are scanned before Kern's built-in URL detection, so a
ticket matcher can claim `PROJ-123` even where it appears inside other text.
Matches underline on hover and ⌘-click fires `on_click` with `{ text }`. The
[`jira-links-and-theme`](../../examples/plugins/jira-links-and-theme/) example
opens tickets in the browser this way.
