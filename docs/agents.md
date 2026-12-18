# Driving Kern from an agent

Kern is a good terminal for an agent because the agent does not need to own the
pty: a running Kern instance exposes its panes over a Unix socket, and the
`kern-terminal` CLI is a thin client for it. An agent can start work in a pane,
watch it, and read structured results without parsing escape codes.

The bundled skill lives at [`skills/kern/SKILL.md`](../skills/kern/SKILL.md)
and is printed by `kern-terminal skill`, so an agent can load it without the app
running.

## Find the terminal

| Signal | Meaning |
| --- | --- |
| `KERN_SOCKET` | the control socket; the CLI reads it automatically |
| `KERN_PANE` | the pane the current shell is in; commands default to it, then to the focused pane |

`kern-terminal list` shows every tab and pane with its id, title, cwd, weight,
and whether it is active or zoomed. `--json` returns the raw response.

## Read

```sh
kern-terminal capture          # visible screen of the focused pane
kern-terminal blocks           # id, cwd, row range, exit code per block
kern-terminal block 12         # the output of block 12
```

Prefer `capture` over scraping scrollback, and `blocks` over guessing where a
command's output ends. Blocks need the shell to emit OSC 133 marks; when it does
not, `capture` is the fallback.

## Write and arrange

```sh
kern-terminal send 'cargo test
'     # also accepts stdin
kern-terminal split
kern-terminal new-tab
kern-terminal focus 2
kern-terminal close 2 --force
kern-terminal zoom 2
kern-terminal resize -0.15 -p 2
kern-terminal balance
```

`send` writes the text verbatim. Check the pane with `capture` before sending
anything destructive, and expect to send the newline yourself.

## Resume

A program can report a resume command with OSC 7577. When the user asks,
`kern-terminal resume [pane]` runs it in a new tab, but only if the program is
in `resume_trust`. See [Program resume](features/program-resume.md).

## Rules of thumb

- One action at a time, then read the result: `send`, wait, `capture`.
- Use `--json` when the result feeds another step; exit codes are `0` success,
  `1` error, `2` usage.
- Do not close a pane with a running job unless the user asked; `close` refuses
  without `--force`.
- Never resume a program the user has not trusted, and never edit
  `workspace.json` to add one.
