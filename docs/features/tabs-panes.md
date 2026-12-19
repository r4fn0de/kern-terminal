# Tabs & panes

Kern arranges terminals in tabs, and each tab in a recursive grid of rows and
columns. Every pane owns a shell session, a title, and a working directory.

## Tabs

- `⌘T` opens a tab; `⌘W` closes the focused pane (the tab closes with its last
  pane).
- `⌘1` … `⌘9` focus a tab by position; `⌘⇧[` / `⌘⇧]` move to the previous or
  next one.
- Panes can be listed, created, focused, and closed from the
  [CLI](../reference/cli.md) (focusing a pane focuses its tab); plugins can
  rename and pin tabs through `kern.tabs`.
- `tab_layout = sidebar` (the default) shows tabs in the sidebar;
  `tab_layout = horizontal` shows them in the titlebar strip. A tab with
  several panes stacks blank backplates behind its app icon instead of adding a
  visible pane count to the title; the count remains in accessibility text.
- Right-clicking a tab opens a menu for pinning, renaming, splitting, or
  closing it; opening or dismissing the menu does not change the session.

## Splitting

`⌘D` splits the focused pane to its right, and `⌘⇧D` splits it below. Splits
can nest. New splits and closes automatically balance the affected tab,
accounting for the 6 pt separators so equally deep and nested panes land on the
same size. Dragging a separator makes that split manual until the next split or
close; double-click a separator to reset it. `⌘W` closes the focused pane. A
tab is a group of panes; closing the last pane closes the tab.

Nested splits store ratios in the workspace. Pane **weights** remain part of
the CLI and plugin API for compatibility and are used to reconstruct older
saved layouts; they are clamped to `0.2 … 8.0`.

## Zoom, resize, balance

| Keys | Action |
| --- | --- |
| `⌘⇧Enter` (or `⌘⇧M`) | zoom the focused pane to fill the tab, or restore the split |
| `⌘⌥←` / `⌘⌥→` / `⌘⌥↑` / `⌘⌥↓` | focus the neighboring pane |
| `⌘⌃←` / `⌘⌃→` / `⌘⌃↑` / `⌘⌃↓` | resize the focused pane |
| `⌘⌥=` (or `⌘⌥0`) | balance panes |

Zoom is a view state: the zoomed pane fills the tab while the others keep
their sessions. Focusing another pane, closing a pane, or selecting another tab
clears it. These actions are also in the command palette and over the control
socket:

```sh
kern-terminal zoom 2
kern-terminal resize -0.15 -p 2
kern-terminal balance
```

From Lua:

```lua
kern.panes.zoom()        -- focused pane
kern.panes.zoom(2)       -- pane 2
kern.panes.resize(0.15, 2)
kern.panes.balance()
```

`kern.panes.list()` returns each pane's `weight` and whether it is `zoomed`.
