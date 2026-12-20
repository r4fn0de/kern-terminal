# Control socket

Kern listens on a Unix socket at `$KERN_SOCKET`, or
`~/.config/kern/kern.sock` when that is unset. The [CLI](cli.md) is a client for
it, and any program that speaks the protocol can be one too.

The socket is created when the app starts and removed when it exits. A socket
left behind by a crash is reclaimed only if nothing answers on it; a second
Kern instance then runs without a control socket instead of stealing the
first one's.

## Protocol

One JSON object per line in each direction, UTF-8.

Request:

```json
{"cmd": "list", "args": {}}
```

Response:

```json
{"ok": true, "data": { … }}
```

or

```json
{"ok": false, "error": "no pane 7"}
```

`args` may be omitted or `null`; commands that take no arguments ignore it. A
line that is not valid JSON, or has no `cmd`, answers with an error and the
connection stays open for the next line. One connection can send many requests;
each is answered in order.

## Commands

Panes are numbered `0 … n-1`. Omitting `pane` targets the focused pane. Any
command accepting `pane` also accepts `session_id` — the stable id of a pane's
persistent session — which keeps resolving to the same pane across reorders,
splits, and workspace restores where pane numbers do not.

| `cmd` | `args` | `data` |
| --- | --- | --- |
| `list` | | `{panes, tabs, active, zoomed}` |
| `split` | | `{active, message}` |
| `new_tab` | | `{active, message}` |
| `close` | `{pane?, force?}` | `{closed, message}` |
| `focus` | `{pane}` | `{active, message}` |
| `send` | `{pane?, text}` | `{pane, bytes}` |
| `capture` | `{pane?}` | `{pane, text}` |
| `zoom` | `{pane?}` | `{pane, zoomed, message}` |
| `resize` | `{pane?, delta}` | `{pane, weight}` |
| `balance` | | `{message}` |
| `resume` | `{pane?}` | `{pane, message}` |
| `blocks` | `{pane?}` | `{pane, blocks}` |
| `block` | `{id, pane?}` | `{pane, id, text}` |
| `detach` | `{pane?}` | `{session_id, message}` |
| `attach` | `{session_id}` | `{pane, session_id, message}` |

### `list`

```json
{
  "panes": [
    {"id": 0, "tab": 0, "title": "zsh", "active": true,
     "weight": 1.0, "zoomed": false, "cwd": "/Users/me",
     "session_id": "3f9a1c2e4b5d60718293a4b5", "connected": true, "connecting": false}
  ],
  "tabs": [{"id": 0, "title": "zsh", "active": true}],
  "active": 0,
  "zoomed": null
}
```

`session_id`, `connected`, and `connecting` are the pane's persistent-session
state: the id it mirrors (or will start as), whether the mirror is live, and
whether a connect is still in flight. Transient panes report `null`/`false`.

### `close`

Refuses the last pane, and refuses a pane with a foreground command unless
`force` is true.

### `send`

Writes the text to the pane's PTY verbatim (include `\n` to run it). It also
acknowledges the pane's finished program status, the same as typing at the
prompt.

### `detach` and `attach`

`detach` closes the pane without ending its session; the answer's `session_id`
is the handle for `attach` and `kern-terminal sessions`. It refuses transient
panes, panes whose mirror has not connected yet, and panes with a pending close
confirmation. `attach` opens a new tab mirroring the session — never spawning a
shell — or selects the pane that already mirrors it. The answer only means the
connect started; the CLI verifies the connection before exiting zero.

### `blocks` and `block`

See [Command blocks](../features/command-blocks.md).

## Writing a client

```sh
printf '%s\n' '{"cmd":"list","args":{}}' | nc -U "$KERN_SOCKET"
```

From a program, connect to the socket path, write one request line, and read one
response line. The [CLI](cli.md) source is a small reference client.
