# Getting started

## Requirements

- macOS
- The Rust toolchain pinned by `rust-toolchain.toml`
- The Xcode command line tools (Rust uses their linker)
- A shell (`$SHELL`, or the one set as `shell` in the config)

## Build and run

```sh
cargo run              # open a terminal window running your $SHELL
./scripts/bundle.sh    # build and ad-hoc sign target/Kern.app
```

To install the `kern` command onto your `PATH` (cargo uses `~/.cargo/bin`):

```sh
cargo install --path . --locked --bin kern
kern help
```

After a dev build the same client is `./target/debug/kern help`.

The first build compiles Rune and takes a while. Every Rune crate is pinned to
one revision in `Cargo.toml`, including the `[patch.crates-io]` entries, so the
first build also needs network access to GitHub.

## First window

Kern opens one tab with one pane running a login shell. From there:

| Keys | Action |
| --- | --- |
| `⌘T` | new tab |
| `⌘D` / `⌘⇧D` | split the focused pane right / below |
| `⌘W` | close the focused pane |
| `⌘⇧P` | command palette |
| `⌘F` | search the scrollback |
| `⌘,` | Settings |

Drag to select text, double-click for a word, triple-click for a line.
`⌘`-click opens a link: web URLs and OSC 8 hyperlinks open in the browser,
and `path:line[:col]` references in compiler output open at that line in the
configured `editor`. The scrollbar thumb drags, and the wheel scrolls
history unless the running program has enabled mouse tracking.

## Where things live

| Path | Contents |
| --- | --- |
| `~/.config/kern/config.conf` | settings (or `$XDG_CONFIG_HOME/kern/config.conf`) |
| `~/.config/kern/workspace.json` | saved tabs, panes, cwds, and resume records |
| `~/.config/kern/sessions/` | launch specs for persistent shell sessions |
| `~/.config/kern/kern.sock` | the control socket (override with `$KERN_SOCKET`) |
| `~/.config/kern/plugins/` | installed plugins |
| `~/.config/kern/plugin-data/<id>/store.json` | per-plugin storage |

## Next steps

- Choose [themes and window appearance](customize/appearance.md) or edit the [configuration file](customize/configuration.md).
- Learn the keys: [Keybindings](customize/keybindings.md).
- Script it: [Plugins](plugins/README.md) or the
  [CLI](reference/cli.md).
