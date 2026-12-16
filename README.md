# kern

A terminal for macOS: the UI is [Rune](https://github.com/anomalyco/rune), the terminal
emulation is [libghostty-vt](https://github.com/ghostty-org/ghostty) through the `ghostty-vt`
crate.

## Running

```sh
cargo run              # a window with your $SHELL
./scripts/bundle.sh    # builds target/Kern.app (release, ad-hoc signed)
```

The first build compiles Rune, which takes a while. Every dependency is pinned to the Rune
revision in `Cargo.toml`, including the `[patch.crates-io]` table.

## Keys

| Keys | Action |
| --- | --- |
| ⌘T / ⌘W | new tab / close pane |
| ⌘D | split the focused pane |
| ⌘1…⌘9 | focus tab *n* |
| ⌘= / ⌘- / ⌘0 | zoom in / out / reset |
| ⌘A, ⌘C, ⌘V | select all, copy, paste (bracketed when the program asks) |
| ⌘K | clear |
| ⌘F | search: type, ⏎ next, ⇧⏎ previous, esc closes |
| ⇧PageUp / ⇧PageDown / ⇧Home / ⇧End | scroll the history |
| ⌘-click | open the link under the pointer |

Drag to select, double click for a word, triple click for a line. The scrollbar thumb
drags, and the wheel scrolls the history (or goes to programs that asked for mouse input).

## Configuration

`~/.config/kern/config.conf` (or `$XDG_CONFIG_HOME/kern/config.conf`), one `key = value` per
line, `#` for comments:

```
font = "SF Mono"
font_size = 13
zoom = 1.0
shell = /bin/zsh
copy_on_select = false
```

## Layout

- `src/session.rs`: a shell on a pty plus the `ghostty-vt` terminal that interprets it.
- `src/screen.rs`: an owned copy of what the terminal shows, one line at a time.
- `src/keymap.rs`: Rune key events to terminal input.
- `src/config.rs`: the settings file.
- `src/main.rs`: the Rune app, one state and one view of it.

## Scripts

- `scripts/smoke.sh`: headless checks (scenes, wheel, splits, scrollback search).
- `scripts/bundle.sh`: the `.app`, with an icon drawn by `scripts/icon.py`.
- `scripts/wheel.json`: a scripted wheel event for `--script`.
