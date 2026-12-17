# Git Status Badge

A structured kern plugin that mirrors the current git branch into the terminal's
header as a clickable badge:

- **green** branch name when the worktree is clean, **amber with ●** when dirty.
- Follows the active shell across directories through `cwd_change` events, and
  re-checks on every fresh prompt (`prompt_start`).
- Click the badge to refresh it on demand, or run **Refresh Git Badge** from the
  Command Palette (⌘⇧P).

## Install

```sh
cp -r examples/plugins/git-status-badge ~/.config/kern/plugins/
```

Then reload plugins from the Command Palette or toggle it in Settings → Plugins.

## Permissions

| Permission     | Why                                                        |
| -------------- | ---------------------------------------------------------- |
| `process.exec` | Runs `git rev-parse` / `git status` off the UI thread.     |
| `events`       | Subscribes to `cwd_change` and `prompt_start`.             |
| `ui`           | Draws the header badge.                                    |
| `commands`     | Registers the manual refresh command.                      |

`process.exec` is a sensitive permission: structured local plugins are trusted
(they are your own installs), while Git-installed copies would need approval in
Settings → Plugins.
