# Tabs & panes

Kern arranges terminals in tabs, and each tab in a horizontal strip of panes.
Every pane owns a shell session, a title, a working directory, and a width
weight.

## Tabs

- `⌘T` opens a tab; `⌘W` closes the focused pane (the tab closes with its last
  pane).
- `⌘1` … `⌘9` focus a tab by position; `⌘⇧[` / `⌘⇧]` move to the previous or
  next one.
- Panes can be listed, created, focused, and closed from the
  [CLI](../reference/cli.md) (focusing a pane focuses its tab); plugins can
  rename and pin tabs through `kern.tabs`.
- `tab_layout = sidebar` (the default) shows tabs in the sidebar;
  `tab_layout = horizontal` shows them in the titlebar strip.

## Splitting

`⌘D` splits the focused pane, opening the new one to its right. `⌘W` closes it.
A tab is a group of panes; closing the last pane closes the tab.

Each split has a **weight**, `1.0` by default. A pane's width is its share of
its tab's total weight, so a pane with weight `2.0` is twice as wide as one
with `1.0`. Weights are clamped to `0.2 … 8.0`.

## Zoom, resize, balance

| Keys | Action |
| --- | --- |
| `⌘⇧M` | zoom the focused pane to fill the tab, or restore the split |
| `⌘⌥←` / `⌘⌥→` | shrink / grow the focused pane by `0.15` weight |
| `⌘⌥0` | give every pane in the tab the same weight |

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
