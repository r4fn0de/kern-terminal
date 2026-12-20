# Session restore and persistent sessions

With `restore_session = true` (the default), Kern saves its tab and pane
layout when the app closes and rebuilds it on the next launch.

With `persistent_sessions = true` (also the default), each new terminal
additionally runs inside a small per-session host process that survives Kern
itself. Quitting Kern — `⌘Q`, closing the window, or updating the app — does
not kill your shells or the agents running in them: reopening Kern reattaches
to the very same sessions, with their scrollback and screen state intact.

Closing a pane inside Kern is different from quitting the app: it still ends
the session, exactly as before. To close a pane but keep its session alive,
detach it instead — see below.

## How persistence works

Each persistent terminal is owned by one private session-host subprocess of
the same binary. The host holds the pty and the authoritative terminal state;
the Kern window is a live mirror that reattaches over a versioned local Unix
socket. Sockets live in a private, owner-only directory under `/tmp` — one per
session, one attached client at a time, never any network access. Nothing
terminal-related is written to disk beyond the workspace file: no output, no
scrollback, no tokens.

Because the mirror reattaches to live state rather than replaying history,
the terminal you see after reopening is the exact terminal the host kept
running. Snapshots are capped at 256 MiB: a terminal whose state exceeds the
cap cannot be mirrored, and the attach fails with a readable error instead of
dropping data. Command blocks on the alternate screen are not restored (the
screen contents are).

## What comes back

- Tabs, in their visible (drag) order, including pinned state, and the panes
  inside each tab in their visual order.
- The tab's nested row/column split tree, each pane's compatibility `weight`,
  and its saved working directory (`cwd`).
- The active pane (and therefore the active tab).
- OSC 7577 resume records attached to panes, so a program can still be resumed
  after the restart.

## What does not

- Zoom, selections, and search state.
- Processes themselves across a machine reboot: session hosts die with the
  login session. Shell sessions are respawned with their saved launch spec
  (shell and working directory) when Kern opens, and on macOS a launchd agent
  (`session_supervisor`) brings them back at login. There is no remote access
  either — persistence is local to this machine and this user.
- Sessions from before this feature existed, or from panes started while it
  was disabled: those fall back to a fresh shell in the saved directory,
  exactly as older versions did.
- Very old hosts after an incompatible update: the wire protocol is versioned
  and private, so an update that changes it cannot reattach. An incompatible
  or busy host is reported as an error in the pane — Kern does not silently
  start a fallback shell over it.

A session whose host died while Kern was closed (a crash, `kill`, a reboot)
is resurrected from its saved spec when Kern opens: shells come back as fresh
login shells in their saved working directory, and detached live sessions are
attached automatically. Programs started with an explicit argv are never
silently re-executed.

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
[program resume](program-resume.md) support. Each pane may also carry an
optional `session_id` — the persistent session host it was mirroring — which
is what reopening uses to reattach instead of starting over. The file is not
meant to be edited while Kern runs: it is overwritten on exit.

## Detaching and reattaching by hand

Detaching closes the pane but leaves the session running in its host:

```sh
kern detach          # the focused pane, or a pane number
kern sessions        # list live sessions — works even when Kern is closed
kern attach <id>     # open a pane mirroring that session again
```

The Command Palette offers the same pair: *Detach Session* for the focused
pane, *Reattach Last Detached Session* for the session detached most recently
in this window. Detaching the only pane first opens a fresh replacement tab,
so the window is never left empty. A detached session does not come back with
the workspace on the next launch — reattach it explicitly.

## Turning it off

```conf
persistent_sessions = false   # new panes are ordinary direct shells again
restore_session = false       # no workspace save/restore at all
```

Turning persistence off does not kill sessions that are already running —
they live on until their panes close or their shells exit, and they can still
be reattached with `kern attach`. `persistent_sessions` has no effect
when `restore_session` is off, because the workspace is what carries the
session ids across a quit; enabling persistence in Settings re-enables restore
for the same reason.

## Resource trade-offs

Every persistent terminal keeps one extra lightweight process alive and
mirrors its terminal state in two places (host and window). Idle scrollback
compression applies in both. Hosts exit the moment their shell or program
exits — even while detached — so they do not accumulate; `kern
sessions` probes every socket it finds and lists the hosts that answer.
