# CLI

The `kern-terminal` binary is both the app and its control client. When the
first argument names a control command it talks to the running app over the
[control socket](ipc.md) and exits; otherwise it launches the terminal.

```sh
kern-terminal <command> [options]
```

The app must already be running for every command except `skill`, `help`, and
the launch itself.

## Commands

| Command | What it does | Options |
| --- | --- | --- |
| `list` / `ls` | list tabs and panes | |
| `split` | split the focused pane | |
| `new-tab` | open a tab | |
| `close [pane]` | close a pane | `--force` to close while a command runs |
| `focus <pane>` | focus a pane | |
| `send [text...]` | write text to a pane; reads stdin when no text is given | `-p` |
| `capture [pane]` | print a pane's visible screen | `-p` |
| `zoom [pane]` | zoom a pane, or restore if it is already zoomed | `-p` |
| `resize <delta>` | grow (`+0.15`) or shrink (`-0.15`) a pane's weight | `-p` |
| `balance` | give every pane in the tab the same weight | |
| `resume [pane]` | run the pane's saved resume command (see [Program resume](../features/program-resume.md)) | `-p` |
| `blocks [pane]` | list command blocks with exit codes and row ranges | `-p` |
| `block <id> [pane]` | print one block's output | `-p` |
| `skill` | print the bundled agent skill | |
| `help` | print the usage text | |

`capture`, `blocks`, and `block` are the read side of the socket; the rest
change the terminal.

## Options

| Option | Meaning |
| --- | --- |
| `-p`, `--pane <n>` | target pane. Default: `$KERN_PANE` if set, else the focused pane |
| `--json` | print the response's JSON data instead of the human summary |
| `--force` | close even when the pane is running a command |
| `-h`, `--help` | print the usage text |

## Examples

```sh
# What is open?
kern-terminal list

# Split, run a build, read it back
kern-terminal split
kern-terminal send -p 1 'cargo test
'
kern-terminal capture -p 1

# Drive from a script
kern-terminal new-tab
printf 'ls\n' | kern-terminal send
kern-terminal block 1 --json

# Pane 2 is waiting on a big log; save the visible screen
kern-terminal capture -p 2 > /tmp/screen.txt
```

## Environment

| Variable | Used for |
| --- | --- |
| `KERN_SOCKET` | the control socket path (default `~/.config/kern/kern.sock`) |
| `KERN_PANE` | default target pane; Kern sets it inside every pane |
| `OSC7577_TOKEN` | the program-resume token; Kern sets it in the first process of a pane |

## Exit codes

| Code | Meaning |
| --- | --- |
| `0` | the command succeeded |
| `1` | the app answered with an error (not running, bad pane, refused close, …) |
| `2` | bad usage: unknown option, missing number or block id |

With `--json`, errors are printed to stdout as `{"ok":false,"error":"…"}`; other
messages still go to stderr.
