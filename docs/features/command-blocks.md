# Command blocks

Kern groups the output of each shell command into a **block**, using the OSC
133 prompt marks that shell integrations emit. A block records where its output
starts and ends in the history, and what the command exited with.

## The marks

| Sequence | Meaning for blocks |
| --- | --- |
| `OSC 133;A` | a prompt is starting: close the previous block if it never ended, and open a new one |
| `OSC 133;C` | the command is running: this row is where its output starts |
| `OSC 133;D` / `OSC 133;D;<code>` | the command finished: this row is the end, and `<code>` is the exit code |

`OSC 133;B` is ignored. Kern does not synthesize
the marks: the shell (or a shell integration such as a prompt hook) has to emit
them. Without OSC 133 there are no blocks.

## Reading blocks

```sh
kern-terminal blocks            # focused pane
kern-terminal blocks -p 2       # pane 2
kern-terminal block 3           # the output of block 3
kern-terminal blocks --json
```

`blocks` returns one entry per block:

```json
{
  "id": 3,
  "cwd": "/Users/me/project",
  "start": 412,
  "end": 431,
  "exit": 0,
  "running": false
}
```

- `start` and `end` are **absolute history rows** (row 0 is the oldest row in
  the scrollback), so they stay meaningful while the viewport scrolls.
- `end` is `null` and `running` is `true` for the block still in progress.
- `exit` is the code the shell reported, or `null` when it reported none.

`block <id>` reads that row range back from the scrollback and prints the text.

The same data is available on the control socket:

```json
{"cmd":"blocks","args":{"pane":2}}
{"cmd":"block","args":{"pane":2,"id":3}}
```

## Limits

- A session keeps the newest **128 finished blocks** plus the running one;
  older ones are dropped.
- Block ids are per session and start at 1. Closing and reopening a pane starts
  a new session, so the ids restart.
- Blocks live only in memory. They are not saved in `workspace.json` and do not
  survive a restart.
- Reading output is bounded by the scrollback budget (8 MiB of line storage), so
  a very old block can no longer be read even if its metadata is still listed.
