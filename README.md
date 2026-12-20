# Kern

A native GPU-accelerated terminal for macOS built with [Rune](https://github.com/anomalyco/rune)
(`rune-kit` + `wgpu`) and [libghostty-vt](https://github.com/ghostty-org/ghostty) via the
`ghostty-vt` crate.

![The Kern terminal with the Command Palette open](assets/screenshot.png)

## Features

- **Native macOS UI**: tinted blur or a solid window, native traffic lights,
  compact standard-width tabs with full-path tooltips, and split panes.
- **Native Settings window (`⌘,`)**: dedicated secondary macOS window (`SharedWindowSpec`)
  sharing live state with the terminal: full-bleed sidebar, live search, grouped preference
  cards, and instant preview without blocking the terminal.
- **Full TUI & coding-agent compatibility**: SGR mouse tracking (`1000`/`1002`/`1003`/`1006`),
  window focus reporting (`DEC 1004`), Kitty keyboard protocol (`CSI u`), OSC 52 clipboard,
  bracketed paste, and `DEC 2031` light/dark color-scheme reporting.
- **Accents & IME**: macOS dead keys (`´`, `~`, `^`, `` ` ``, `¨`) and inline preedit via
  `on_ime` + `.ime_cursor()`.
- **[Themes](docs/customize/appearance.md)**: five light and six dark palettes for the whole
  app, plus your own [.toml/.json theme files](docs/customize/appearance.md#custom-theme-files).
  Pick one for each mode and follow macOS or keep a fixed appearance.
- **Smooth & crisp scrolling**: configurable smooth trackpad scrolling with momentum or
  discrete line stepping, plus draggable scrollbar thumb.
- **Low-overhead rendering**: `rune::memo` row caching, `Live<f32>` cursor blink without tree
  commits, and off-thread config persistence.

## Running and development

Requires macOS and the Rust toolchain pinned by `rust-toolchain.toml`.

```sh
cargo run              # launch a terminal window with your $SHELL
./scripts/bundle.sh    # build target/Kern.app (release, ad-hoc signed)
```

To put the `kern` command on your `PATH` (cargo installs into `~/.cargo/bin`):

```sh
cargo install --path . --locked --bin kern
kern help
```

After a dev build the same client runs directly as `./target/debug/kern help`.

The first build compiles Rune, which takes a while. Every dependency is pinned to the Rune
revision in `Cargo.toml`, including the `[patch.crates-io]` table. `[profile.dev.package."*"]`
enables `opt-level = 2` so dev builds stay responsive.

### Verification

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
./scripts/smoke.sh
```

Headless inspection scenes (for visual and chrome checks):

```sh
cargo run -- --scene demo --chrome --snap target/kern-demo.png
cargo run -- --scene settings --window settings --chrome --snap target/kern-settings.png
```

## Keys

| Keys | Action |
| --- | --- |
| `⌘T` / `⌘W` | New tab / close pane |
| `⌘D` / `⌘⇧D` | Split the focused pane right / below |
| `⌘⌥←` / `⌘⌥→` / `⌘⌥↑` / `⌘⌥↓` | Focus the neighboring pane |
| `⌘⌃←` / `⌘⌃→` / `⌘⌃↑` / `⌘⌃↓` | Resize the focused pane |
| `⌘⇧Enter` (or `⌘⇧M`) | Zoom the focused pane / restore the split |
| `⌘⌥=` (or `⌘⌥0`) | Balance panes |
| `⌘1`…`⌘9` | Focus tab *n* |
| `⌘⇧[` / `⌘⇧]` | Previous / next tab |
| `⌘,` | Open or focus **Kern → Settings…** |
| `⌘=` / `⌘-` / `⌘0` | Zoom in / out / reset |
| `⌘A`, `⌘C`, `⌘V` | Select all, copy, paste (bracketed when requested) |
| `⌘K` | Clear terminal |
| `⌘F` | Search: type, `⏎` next, `⇧⏎` previous, `Esc` closes |
| `⌘⇧P` | Open the Command Palette (built-in and plugin commands) |
| `⌘←` / `⌘→` / `⌘⌫` | Start of line / end of line / kill to start of line |
| `⌥←` / `⌥→` / `⌥⌫` / `⌥⌦` | Word navigation & deletion (`ESC b`/`f`/`DEL`/`d` in legacy mode) |
| `⇧PageUp` / `⇧PageDown` | Scroll history by page |
| `⌘↑` / `⌘↓` | Jump to the previous / next command prompt |
| `⇧Home` / `⇧End` | Jump to top / bottom of history |
| `⌘`-click | Open the link under the pointer |

Drag to select, double-click for a word, triple-click for a line. The scrollbar thumb drags,
and the wheel scrolls history (or forwards mouse events to programs with mouse tracking enabled).

## Shell integration

Kern automatically enables shell integration for new interactive Zsh, Bash, and Fish sessions.
It uses temporary startup environment and shell hooks; nothing is written to your dotfiles.
The integration reports command boundaries, command text, exit codes, and the working directory.

That metadata powers command blocks in scrollback, accurate working-directory inheritance for
new tabs and splits, workspace restore, `⌘↑` / `⌘↓` prompt navigation, and the Command Palette
actions for copying the last command or its output. Finished commands can show a small green
success dot or red failure dash in the gutter: **Settings → Terminal → Command indicators**
chooses Always, Errors only (the default), or Never. Commands lasting at least two seconds show their duration
when there is empty space on the prompt row. Hover a command prompt or right-click inside its
output for **Copy Command**, **Copy Output**, **Select Output**, and **Run Again…**; Run Again
only inserts text at an idle shell prompt so you can review it before pressing Return. In a
background tab, commands lasting at least ten seconds can post a generic completion notification
when notifications are enabled. These annotations are hidden while an alternate-screen or
mouse-aware terminal application owns the grid. Set this in the configuration to turn it off:

```conf
shell_integration = false
```

## Persistent sessions

New terminals run inside small per-session host processes, so quitting or
updating Kern no longer kills your shells or the agents running in them:
reopening reattaches to the very same sessions. Closing a pane still ends its
session — or detach it by hand and reattach later:

```sh
kern detach                # close the pane, keep the session running
kern sessions              # list live sessions, even while Kern is closed
kern attach <id>           # mirror a running session again
```

See [Session restore and persistent sessions](docs/features/session-restore.md)
for how it works and how to turn it off.

## Plugins

Kern is scriptable in **Lua 5.4**. Plugins register palette commands and keybindings, react to
terminal events (output, cwd, prompts, bells), draw header/sidebar badges, open declarative
modals, apply custom themes, register app icons, and make text `⌘`-clickable. Sensitive
capabilities (`pty.write`, `pty.read`, `clipboard`, `process.exec`, `net.http`, …) are
permission-gated and reviewed per plugin in **Settings → Plugins**, which also installs
plugins straight from Git (`owner/repo` or HTTPS/SSH URLs).

Drop single-file `.lua` scripts or structured `plugin.toml` + `init.lua` directories into
`~/.config/kern/plugins/` and hit **⌘⇧P → Reload Plugins**, or enable auto-reload and just
save. See [docs/plugins/README.md](docs/plugins/README.md) for the quickstart, full API
reference, sandbox rules, and LuaLS type definitions, and
[examples/plugins/](examples/plugins/) for three ready-to-copy examples (snippet picker,
git status badge, Jira links + custom theme).

## Configuration

Persisted at `~/.config/kern/config.conf` (or `$XDG_CONFIG_HOME/kern/config.conf`), one
`key = value` per line (`#` for comments), and editable live from **Settings (`⌘,`)**:

```conf
font = "SF Mono"
font_size = 13
zoom = 1.0
shell = /bin/zsh
theme = system           # follow macOS, or pin a palette such as midnight
light_theme = parchment  # used when System is light
dark_theme = lagoon      # used when System is dark
solid_window = false     # true disables blur and preserves the saved opacity
opacity = 0.95           # terminal pane background, 0.60..1.00
cursor_style = block     # block | bar | underline
cursor_blink = true
smooth_scrolling = true
scrollback_limit_bytes = 67108864   # per-pane memory budget, or "unlimited"
scrollback_limit_lines = unlimited  # per-pane row budget, or a row count
scrollback_compression = true       # compress idle scrollback to save memory
shell_integration = true
command_indicators = errors_only   # always | errors_only | never
copy_on_select = false
notifications = true
osc52_clipboard = allow     # allow | deny: whether programs may write the clipboard
restore_session = true
persistent_sessions = true   # keep terminals running when Kern quits
resume_trust = claude,nvim   # programs allowed to resume
```

Full documentation lives in [docs/](docs/README.md): features, configuration,
keybindings, the CLI and control socket, escape sequences, and the plugin API.

## Project structure

```text
kern-terminal/
├── Cargo.toml           # Crate config, pinned Rune rev & [patch.crates-io], dev opt-level
├── rust-toolchain.toml  # Pinned Rust toolchain
├── assets/
│   ├── icons/           # Program icons (claude, git, neovim, docker, …) as SVG
│   └── ui/              # Chrome glyphs used by the app itself
├── docs/                # User, plugin, and reference documentation
├── examples/plugins/    # Ready-to-copy Lua plugins
├── skills/kern/         # Agent skill printed by `kern skill`
├── scripts/
│   ├── bundle.sh        # Builds and ad-hoc signs target/Kern.app
│   ├── icon.py          # Generates the macOS app icon
│   ├── smoke.sh         # Headless smoke checks (scenes, wheel, splits, scrollback search)
│   └── wheel.json       # Scripted wheel input fixture for --script
└── src/
    ├── main.rs          # Entry point: module wiring, setup, menu handlers, main()
    ├── view.rs          # Root view: material, sidebar/horizontal layouts, overlays
    ├── poll.rs          # Per-frame poll: IPC, pty drains, plugin events, search, timers
    ├── scenes.rs        # AppSpec, headless scenes, and deterministic demo fixtures
    ├── state.rs         # Core app state (State, Pane, Selection, Search), tabs/splits,
    │                    # scrolling, mouse/selection lifecycle, and async config updates
    ├── session.rs       # PTY lifecycle + ghostty-vt wrapper (parsing, snapshots, mouse/focus,
    │                    # theme palette & DEC color scheme)
    ├── session/persistent.rs # Mirror side of persistent sessions: delegates the pty to a host
    ├── screen.rs        # Owned immutable screen snapshot (Screen, Line, Run, RowStyle, Caret)
    ├── pane_layout.rs   # Binary split trees for the panes inside one tab
    ├── keymap.rs        # Rune KeyEvent -> terminal bytes (legacy shell bindings & Kitty CSI u)
    ├── input.rs         # Keyboard capture/routing, macOS shortcuts, IME preedit/commit, mods
    ├── theme.rs         # Built-in palettes, window tint, rune-kit colors and contrast tests
    ├── config.rs        # Config schema, defaults, parser, serializer, and file persistence
    ├── platform.rs      # macOS integration helpers (notifications, opening URLs)
    ├── program_status.rs # OSC 7501 program-status records for the sidebar and header
    ├── resume.rs        # OSC 7577 resume records: token check, validation, trust
    ├── workspace.rs     # workspace.json save and restore of tabs, panes, cwds, resume records
    ├── history.rs       # Shell history read for inline completion
    ├── git_status.rs    # Read-only local Git status probe and background worker
    ├── fsutil.rs        # Owner-only filesystem permissions for config, socket, and state
    ├── ipc.rs           # Control socket server and `kern` CLI client (one JSON per line)
    ├── settings.rs      # Native secondary Settings window (SharedWindowSpec), sidebar, live
    │                    # search, and grouped preference sections
    ├── settings/themes.rs # Light and dark preview cards and per-mode selection
    ├── persistence/
    │   ├── mod.rs       # Persistent-session protocol: framing, handshake, session listing
    │   ├── host.rs      # Session-host subprocess owning one persistent pty
    │   └── client.rs    # Client half of the session-host connection (worker-thread handshake)
    ├── plugins/
    │   ├── mod.rs       # The Lua 5.4 plugin subsystem: discovery, UI state, host effects
    │   ├── api.rs       # The `kern.*` Lua API
    │   ├── runtime.rs   # Sandboxed Lua VM, watchdog, callback registry
    │   ├── manifest.rs  # plugin.toml and single-file metadata headers
    │   ├── permissions.rs # Permission model and per-plugin approvals
    │   ├── installer.rs # Install and update plugins from Git
    │   └── watcher.rs   # Hot reload when a plugin file changes
    ├── shell_integration/
    │   └── mod.rs       # Startup hooks for zsh, bash, and fish (scripts beside it)
    ├── ui/
    │   ├── mod.rs       # UI submodules
    │   ├── terminal.rs  # Pane grid, memoized rows, square cell backgrounds, Live<f32> cursor,
    │   │                # IME anchor, and scrollbar thumb
    │   ├── panes.rs     # Flat split-pane strip and draggable boundaries
    │   ├── pane_card.rs # One independently framed terminal pane in a split layout
    │   ├── reorder.rs   # In-app drag and drop for tabs and panes
    │   ├── sidebar.rs   # Sidebar tab list, session header, and status badges
    │   ├── tab_bar.rs   # Titlebar tab strip, compact_tab_title, new-tab action
    │   ├── command_blocks.rs # Shell-command annotations over the terminal grid
    │   ├── git_badge.rs # Git badge in pane chrome (branch, dirty, divergence, menu)
    │   ├── status_bar.rs # Plugin-defined status bar segments
    │   ├── palette.rs   # The Command Palette overlay (⌘⇧P)
    │   ├── plugin_modal.rs # Declarative plugin modals (list, input, markdown, confirm)
    │   ├── icons.rs     # Shared SVG icon set
    │   └── app_icon.rs  # Per-pane program icons (`app_icon/detect.rs` maps commands)
    └── tests/
        ├── mod.rs       # Shared test helpers and module wiring
        ├── input.rs     # Keys, IME, scrolling, pane focus/resize shortcuts
        ├── sidebar.rs   # Sidebar, session header, tab menus, sidebar resize, OSC 7501
        ├── settings.rs  # Settings window and preference sections
        ├── panes.rs     # Split layout, pane cards, drag/reorder, workspace layout
        ├── pane_motion.rs # Pane card and divider animation behavior
        ├── git.rs       # Git badge rendering and menus
        ├── commands.rs  # Command blocks, prompt actions, output selection, poll state
        ├── plugins.rs   # Palette, plugin modals, badges, icons, status bar
        ├── ipc.rs       # Control socket, resume, scrollback search
        ├── workspace.rs # Workspace save/restore and session ids
        └── persistence.rs # Persistent-session attach/detach and workspace integration
```

### Data flow

1. **PTY → Snapshot**: `session.rs` reads bytes from the PTY into `ghostty-vt` and wakes the
   Rune event loop; `poll()` in `poll.rs` drains sessions and updates `Pane::screen` (`screen.rs`).
2. **State → View**: `view()` (`view.rs`) composes `ui::tab_bar` and `ui::terminal` from
   `State` (`state.rs`) and `Colors` (`theme.rs`). Terminal rows are memoized per row and cursor
   blinking updates a `Live<f32>` opacity handle without triggering view commits.
3. **Input → PTY / App**: `input.rs` intercepts keys via `on_key_capture` (preserving `Tab` for
   shells), encodes terminal input via `keymap.rs`, routes IME composition via `on_ime`, and
   dispatches shortcuts/scroll/mouse handlers on `State`.
4. **Settings ↔ Terminal**: `settings.rs` opens as a shared secondary native window
   (`Tx::open_shared_window`) reading and mutating the same `State`, updating the terminal live
   while saving `config.rs` off the UI thread.

## Contributing

Issues and pull requests are welcome. [CONTRIBUTING.md](CONTRIBUTING.md) covers the build,
the checks to run before a pull request, and the code and docs conventions.
[CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) applies to every space around the project.

Report security problems privately, per [SECURITY.md](SECURITY.md).

## License

MIT. See [LICENSE](LICENSE).
