# Keybindings

## Built-in shortcuts

| Keys | Action |
| --- | --- |
| `⌘T` | new tab |
| `⌘W` | close the focused pane |
| `⌘D` / `⌘⇧D` | split the focused pane right / below |
| `⌘1` … `⌘9` | focus tab *n* |
| `⌘⇧[` / `⌘⇧]` | previous / next tab |
| `⌘⇧Enter` (or `⌘⇧M`) | zoom the focused pane, or restore the split |
| `⌘⌥←` / `⌘⌥→` / `⌘⌥↑` / `⌘⌥↓` | focus the neighboring pane |
| `⌘⌃←` / `⌘⌃→` / `⌘⌃↑` / `⌘⌃↓` | resize the focused pane |
| `⌘⌥=` (or `⌘⌥0`) | balance panes |
| `⌘,` | open or focus Settings |
| `⌘⇧P` | command palette |
| `⌘F` | search the scrollback |
| `⌘K` | clear the terminal |
| `⌘=` / `⌘-` / `⌘0` | UI zoom in / out / reset |
| `⌘A`, `⌘C`, `⌘V` | select all, copy, paste |
| `⌘←` / `⌘→` / `⌘⌫` | start of line / end of line / kill to start |
| `⌥←` / `⌥→` / `⌥⌫` / `⌥⌦` | word navigation and deletion |
| `⇧PageUp` / `⇧PageDown` | scroll history by a page |
| `⌘↑` / `⌘↓` / `⇧Home` / `⇧End` | top / bottom of history |
| `⌘`-click | open the link under the pointer |

## Plugin keybindings

Plugins bind keys with `kern.keymaps.bind(binding, target)` where `target` is a
command id or a Lua function. Bindings use the same grammar as Rex:

```lua
kern.keymaps.bind("ctrl+g", "my.command")
kern.keymaps.bind("ctrl+b>c", function() kern.tabs.new() end)
kern.keymaps.bind("resize/left", "my.resize_left")
```

### Chords

A chord is modifiers joined by `+` plus one key:

```text
cmd+shift+g
alt+j
ctrl+b
```

- Modifiers: `cmd` (`command`, `super`, `meta`), `ctrl` (`control`), `alt`
  (`option`, `opt`), `shift`.
- Keys: a single character, `enter`, `escape`, `tab`, `backspace`, `delete`,
  `left`, `right`, `up`, `down`, `home`, `end`, `pageup`, `pagedown`.
- Shifted punctuation is normalized to the unshifted key plus `shift`: the `%`
  key arrives as `shift+5`, `{` as `shift+[`, `!` as `shift+1`. Write the
  normalized form in the binding.

### Sequences

Join chords with `>`:

```lua
kern.keymaps.bind("ctrl+b>c", "my.new_tab")
kern.keymaps.bind("ctrl+b>s", "my.split")
```

While a sequence is pending, the next key continues or cancels it. `Escape`
cancels; an unmatched key cancels and then falls through to the terminal (so it
still reaches the shell), unless the mode is exclusive.

### Modes

A mode is a named keymap layer, declared and entered from Lua:

```lua
kern.keymaps.mode("resize", { exclusive = false })
kern.keymaps.bind("resize/left", "my.shrink")
kern.keymaps.bind("resize/right", "my.grow")
kern.keymaps.bind("resize/escape", "my.leave")

kern.keymaps.enter_mode("resize")
-- … keys are handled by the mode …
kern.keymaps.exit_mode()          -- pop the newest mode
kern.keymaps.exit_all_modes()
```

- Mode names use lowercase letters, digits, `_` and `-`.
- An **exclusive** mode swallows keys that have no binding in it, so nothing
  leaks to the terminal or to global bindings.
- `enter_mode(name, { once = true })` leaves the mode automatically after one
  shortcut runs.
- `kern.keymaps.active_modes()` lists the stack with `name`, `once`, and
  `exclusive`.
- `kern.keymaps.remove_mode(name)` drops a mode from the stack and its
  declaration.
- `kern.keymaps.unbind("resize/left")` removes the binding **and blocks**
  `left` in that mode, so it does not fall back to what it does elsewhere.

Modes are not persistent and are not saved.

### Resolution order

For each key press:

1. A pending sequence, in the mode it started in.
2. Each active mode, newest first.
3. The global plugin keymap.

Within a scope the newest binding wins: an exact match runs, a longer prefix
waits for the next chord. Built-in Kern shortcuts keep precedence for single
chords; sequences and active modes are checked before them.

`kern.keymaps.list()` returns every registered binding with its `binding`,
`mode`, and `command` (when the target is a command id).

Requires the `keybindings` permission. See
[Plugins](../plugins/README.md) and the [API reference](../plugins/api-reference.md#kernkeymaps).
