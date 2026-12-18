# Escape sequences

Kern's terminal emulation comes from libghostty-vt, which handles the standard
set (titles, clipboard via OSC 52, working-directory reports via OSC 7, mouse
and focus reporting, bracketed paste, the Kitty keyboard protocol, color-scheme
reporting via DEC 2031, and so on). This page documents the private sequences
Kern itself acts on.

All of them are OSC strings:

```text
ESC ] <number> ; <body> BEL
ESC ] <number> ; <body> ESC \
```

`BEL` and the two-byte `ESC \` (ST) both terminate. Bodies may be split over any
number of writes; the scanner reassembles them. A body over 8192 bytes is
dropped.

## OSC 133: prompt marks

Used for [command blocks](../features/command-blocks.md).

| Body | Effect |
| --- | --- |
| `A` or `A;…` | a prompt starts; opens a new block |
| `C` or `C;…` | the command runs; the output starts at this row |
| `D` or `D;<code>` | the command finished; `<code>` (first field) is the exit code |

`B` and any other letter are ignored. Fields after the first are ignored.

## OSC 7501: program status

Lets a program tell the terminal what it is doing, so the sidebar and header can
show `Working`, `Needs you`, `Done`, and so on.

### Query

```text
OSC 7501 ; ? ST
```

Kern answers with its feature advertisement:

```text
OSC 7501 ; ? : states=idle,working,done,blocked,error : kinds=permission,question,auth ST
```

The reply is exactly
`\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\`
(the spaces above are only for reading).

### Report

```text
OSC 7501 ; state=working : id=build : progress=42 : app=pi : title=<b64> : msg=<b64> ST
```

| Key | Values |
| --- | --- |
| `state` | `idle`, `working`, `done`, `blocked`, `error`, or `clear` |
| `id` | hierarchical record id, up to 4 segments; each `A-Z a-z 0-9 _ . + -`, at most 32 bytes |
| `kind` | for `blocked`: `permission`, `question`, `auth` |
| `progress` | `0 … 100`, kept only for `working` and `blocked` |
| `app` | the program name (a single valid segment) |
| `title`, `msg` | base64 UTF-8, at most 1024 bytes, no control characters |

- `state` is required; a report without it is ignored.
- `state=clear` removes that record (and its children). `clear` with no `id`
  clears every record.
- An unreported field is dropped: each report replaces the whole record.
- At most 32 records are kept. A report for an existing id replaces it; a new
  id is ignored when the table is full.
- The summary shown in the UI is the highest-priority record: `blocked`, then
  `error`, `working`, `done`, `idle`.
- A shell prompt (`OSC 133;A`) clears `working` and `blocked` records, and
  typing in a pane acknowledges `done`/`error` ones.

## OSC 7577: program resume

See [Program resume](../features/program-resume.md) for the report format, the
token and mac check, the limits, and the trust rules.

## Other private OSC codes

Every `7xxx` code at or above 7000 except 7501 is forwarded to plugins as the
`osc_custom` event (`{pane, tab, code, body}`), including 7577 after Kern has
checked it. Codes below 7000 and 7501 itself are not forwarded. A pane queues at
most 32 custom sequences; more are dropped until plugins catch up.

```lua
kern.events.on("osc_custom", function(e)
    if e.code == 7502 then kern.log.info(e.body) end
end)
```

## Resets

`ESC c` (RIS) resets the terminal and clears the program-status records.
