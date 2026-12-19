# Session restore

With `restore_session = true` (the default), Kern saves its tab and pane
layout when the app closes and rebuilds it on the next launch. Each pane gets a
fresh shell in the saved working directory.

## What comes back

- Tabs, in their visible (drag) order, including pinned state, and the panes
  inside each tab in their visual order.
- The tab's nested row/column split tree, each pane's compatibility `weight`,
  and its saved working directory (`cwd`).
- The active pane (and therefore the active tab).
- OSC 7577 resume records attached to panes, so a program can still be resumed
  after the restart.

## What does not

- Scrollback and screen contents.
- Running processes: every pane starts a new shell.
- Zoom, selections, search state, and pending command blocks.

## The file

The layout is stored as JSON at
`~/.config/kern/workspace.json` (or `$XDG_CONFIG_HOME/kern/workspace.json`):

```json
{
  "tabs": [
    {
      "id": 0,
      "panes": [
        { "cwd": "/Users/me/project", "weight": 1.0 },
        {
          "cwd": "/Users/me/logs",
          "weight": 1.5,
          "resume": {
            "argv": ["nvim", "-S", "/Users/me/.local/state/nvim/session.vim"],
            "cwd": "/Users/me/project",
            "pid": 4242,
            "time": 1795543200
          }
        }
      ],
      "layout": {
        "Split": {
          "axis": "Columns",
          "ratio": 0.5,
          "first": "Leaf",
          "second": "Leaf"
        }
      }
    }
  ],
  "active_pane": 1
}
```

`layout` is optional for compatibility with older files; missing or invalid
trees are rebuilt from pane weights. `resume` is optional and is written by the
[program resume](program-resume.md) support. The file is not meant to be edited
while Kern runs: it is overwritten on exit.

## Turning it off

```conf
restore_session = false
```

With it off, Kern neither saves nor restores the workspace, and starts with one
tab and one pane in the launch directory.
