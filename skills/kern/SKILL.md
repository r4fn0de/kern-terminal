---
name: kern-terminal
description: Drive a running Kern terminal from an agent. Use when a task needs to inspect or control terminal panes, send input, capture output, read command blocks, or resume a saved program in Kern.
---

# Kern terminal

Kern is a native macOS GPU terminal. A running Kern instance listens on a Unix
socket and exposes its panes through the `kern-terminal` CLI, so an agent can
read and drive the terminal without owning a pty itself.

## Find the terminal

- `KERN_SOCKET` is the socket path; the CLI reads it automatically.
- `KERN_PANE` is the pane the current shell runs in; commands default to it,
  then to the focused pane.
- `kern-terminal list` shows tabs and panes with ids, titles, cwd and the
  active/zoomed pane. Add `--json` for the raw response.

## Read

- `kern-terminal capture [pane]` prints a pane's visible screen.
- `kern-terminal blocks [pane]` lists command blocks: id, cwd, start/end rows,
  exit code, and whether one is still running.
- `kern-terminal block <id> [pane]` prints the output range of one block.

## Write and arrange

- `kern-terminal send "text"` writes to a pane (stdin is read when no text is
  given). `send` acknowledges the pane's program status first.
- `kern-terminal split`, `new-tab`, `focus <pane>`, `close [pane]` (`--force`
  when a command is running), `zoom [pane]`, `resize <delta>`, `balance`.

## Resume

A program can report an OSC 7577 resume command; Kern verifies the report's
token and keeps the command with the pane. `kern-terminal resume [pane]` runs it
in a new tab, but only when the program's name is listed in `resume_trust` in
the Kern config. Records survive a restart with session restore.

## Rules

- Prefer `capture` over scraping scrollback, and `blocks` over guessing where a
  command's output ends.
- Never `send` destructive input without checking the pane first with
  `capture`.
- Exit codes: 0 success, 1 error, 2 usage. `--json` makes failures
  machine-readable.
