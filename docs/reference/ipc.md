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

Panes are numbered `0 … n-1`. Omitting `pane` targets the focused pane.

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

### `list`

```json
{
  "panes": [
    {"id": 0, "tab": 0, "title": "zsh", "active": true,
     "weight": 1.0, "zoomed": false, "cwd": "/Users/me"}
  ],
  "tabs": [{"id": 0, "title": "zsh", "active": true}],
  "active": 0,
  "zoomed": null
}
```

### `close`

Refuses the last pane, and refuses a pane with a foreground command unless
`force` is true.

### `send`

Writes the text to the pane's PTY verbatim (include `\n` to run it). It also
acknowledges the pane's finished program status, the same as typing at the
prompt.

### `blocks` and `block`

See [Command blocks](../features/command-blocks.md).

## Writing a client

```sh
printf '%s\n' '{"cmd":"list","args":{}}' | nc -U "$KERN_SOCKET"
```

From a program, connect to the socket path, write one request line, and read one
response line. The [CLI](cli.md) source is a small reference client.
