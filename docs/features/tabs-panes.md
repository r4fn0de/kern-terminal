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
  **Pin Tab** pins the tab in both layouts: pinned tabs cluster at the start —
  the top of the sidebar or a separate scrollable lane at the left of the
  horizontal strip, set apart by a thin divider — and keep their own drag
  order. A pinned horizontal tab shows a small pin next to its title. Pins are
  shared across layouts, and **Unpin Tab** returns the tab to the regular
  section.
- Agents and programs report progress through the terminal: three animated
  dots while work is ongoing, a real percentage ring when the program reports
  one (OSC 7501 `progress` or OSC 9;4), and a small blue dot on the tab's app
  icon when work finishes. The completion dot clears once you look at the tab —
  selecting it or typing into it acknowledges the notification. Blocked prompts
  and errors keep their amber and red glyphs, which always outrank progress.
  For agents that report nothing explicit, Kern falls back to a recency hint:
  a recognized agent producing output shows the working dots, and output you
  have not seen — or a finished agent — leaves the blue dot labeled "New agent
  output" rather than a definitive completion. Because the heuristic only
  watches output, it cannot know when work truly ends: the dot appears after
  four seconds of quiet, or when the agent process actually exits. The fallback
  never invents percentages, never fires for ordinary shell commands, and
  explicit OSC sequences always override it.

## Sessions in the sidebar

The sidebar lists every named session at once, each with all of its tabs:
the live session renders its real rows, and every other session renders the
tabs it saved — pinned tabs first, exactly like the live ones. Click a tab to
switch directly into its session with that tab focused (split-aware, so the
right pane is active). Icons reflect live host reports, not saved resume
commands. On macOS, Kern checks the terminal's foreground process when an
older host doesn't report an icon. Titles update the instant output or a
foreground change arrives; without an explicit title the tab follows the live
process and then the OSC 7 working directory. Inactive sessions are resampled
in the background every half second. Session headers collapse and expand
their group, and the hover `+` opens a new tab in that session.

Hover over a tab in any session and click its `×` to close the whole tab,
including all splits. Closing a background tab leaves focus where it is. Kern
asks first if a command is running or the tab belongs to a detached persistent
session. Closing the last tab in a session removes that session. The last tab
across all sessions has no `×` and cannot be closed.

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

## Dragging tabs and panes

Tabs reorder by dragging: sidebar rows vertically, horizontal pills sideways. A
thin accent line shows where the tab will land; in either layout, pinned tabs only
reorder among themselves. Panes move inside their tab by dragging the pane
header title onto another pane: dropping on the center swaps their positions,
dropping near an edge splits the target in that direction with the dragged pane
inside it. Neither operation restarts anything — the shell processes, scrollback
and focus stay exactly where they are; only the visual order changes. The new
order is saved with the workspace.

Drag a session header to move all its tabs together. The other sessions slide
aside to show where it will land. Drop to save the order, or press Escape or
release outside the list to cancel. Clicking a header still expands or collapses
it.

## Process usage

Each pane header shows the pane process's CPU and resident memory, sampled
every two seconds in the background via `ps`; the sidebar aggregates the same
figures per tab. Programs spawned directly as a pane's argv are measured the
same way.

## Git status

When a pane's working directory is inside a Git repository, its header (or the
session header and horizontal tab strip for single panes) shows a compact badge
with the branch — followed by the worktree name for linked worktrees — the
number of changed files, and how many commits the branch is ahead of or behind
its upstream. Long branch names truncate; in narrow headers the badge degrades
to just its branch icon, and hovering it (or opening its menu) still shows the
counts and full status. Outside a repository the badge is hidden entirely.

The status is collected by a background worker directly from `git` and refreshes
every three seconds without blocking the terminal. Kern never fetches: ahead and
behind counts reflect the last fetch the user made. Clicking the badge opens a
menu to copy the branch name (disabled on a detached HEAD) or to open the
repository root in Finder.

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
kern zoom 2
kern resize -0.15 -p 2
kern balance
```

From Lua:

```lua
kern.panes.zoom()        -- focused pane
kern.panes.zoom(2)       -- pane 2
kern.panes.resize(0.15, 2)
kern.panes.balance()
```

`kern.panes.list()` returns each pane's `weight` and whether it is `zoomed`.
