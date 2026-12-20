# Kern documentation

Kern is a native, GPU-rendered terminal for macOS, built with Rune and
libghostty-vt. It is also scriptable: Lua plugins, a control socket, and a CLI
let programs inspect and drive its panes.

## Getting started

- [Getting started](getting-started.md): build, launch, and find your way
  around.

## Features

- [Tabs & panes](features/tabs-panes.md): nested splits, zoom, resizing, and balance.
- [Command blocks](features/command-blocks.md): exit codes and output ranges
  from OSC 133 marks.
- [Session restore](features/session-restore.md): what comes back after a
  restart, and the `workspace.json` format.
- [Program resume](features/program-resume.md): OSC 7577 reports, the token
  trust model, and resuming a saved command.

## Customize

- [Themes and window appearance](customize/appearance.md): choose light and dark palettes, adjust opacity, or turn off blur.
- [Configuration](customize/configuration.md): every key in `config.conf`.
- [Keybindings](customize/keybindings.md): built-in shortcuts, key sequences,
  and named modes.
- [Plugins](plugins/README.md): the Lua plugin system, its API, events, UI,
  manifest, permissions, and troubleshooting.

## Reference

- [CLI](reference/cli.md): every `kern` command and flag.
- [Control socket](reference/ipc.md): the JSON request/response protocol.
- [Escape sequences](reference/escape-sequences.md): OSC 133, OSC 7501, OSC
  7577, and the other sequences Kern understands.

## Agents

- [Driving Kern from an agent](agents.md): the bundled skill and safe
  automation patterns.
