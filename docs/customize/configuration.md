# Configuration

Kern reads `~/.config/kern/config.conf` on launch (or
`$XDG_CONFIG_HOME/kern/config.conf`). Settings changed in the Settings window
(`⌘,`) are written back to the same file.

The format is one `key = value` per line. `#` starts a comment, quotes around a
value are optional, and unknown keys are ignored.

```conf
font = "SF Mono"
font_size = 13
theme = system
opacity = 0.95
command_indicators = errors_only
```

## Keys

### Appearance

| Key | Default | Values |
| --- | --- | --- |
| `font` (or `font_family`) | system monospace | a family name, or `system` |
| `font_size` | `13` | `10 … 24` points |
| `font_weight` | `400` | `100 … 900` |
| `line_height` | `1.0` | `0.8 … 2.0` |
| `zoom` | `1.0` | UI zoom factor |
| `theme` | `system` | `system`, `light`, `dark`, `midnight`, `glacier`, `parchment`, `sage`, `blossom`, `lagoon`, `ember`, `nord`, `dracula` |
| `light_theme` | `light` | one of the light palettes: `light`, `glacier`, `parchment`, `sage`, `blossom` |
| `dark_theme` | `dark` | one of the dark palettes: `dark`, `midnight`, `lagoon`, `ember`, `nord`, `dracula` |
| `custom_theme` | none | a theme name registered by a plugin, or `none` |
| `opacity` | `0.95` | `0.60 … 1.00` window opacity |
| `solid_window` | `false` | boolean |
| `cursor_style` | `block` | `block`, `bar`, `underline` |
| `cursor_blink` | `true` | boolean |
| `sidebar` | `true` | show the sidebar |
| `sidebar_width` | `224` | `170 … 380` points |
| `tab_layout` | `sidebar` | `sidebar`, `horizontal` |

The built-in catalog has five light palettes — Kern Light, Glacier, Parchment,
Sage and Blossom — and six dark palettes — Kern Dark, Midnight, Lagoon, Ember,
Nord and Dracula. `light` and `dark` are the default Kern palettes; the other
values are fixed palettes whose cursor, selection and sixteen ANSI colors
replace the terminal defaults, and whose tones tint the whole app: sidebar,
tabs, pane headers, overlays, controls and the Settings window all follow the
palette, while native macOS materials and menus keep following light or dark.

Settings (`⌘,`) → Appearance shows the catalog in Light Mode and Dark Mode
rows. Choosing a card applies that fixed theme immediately and remembers it for
that brightness. The Light and Dark segments switch back to those remembered
palettes; `system` follows macOS and uses the remembered light or dark palette
as the OS appearance changes. `light_theme` and `dark_theme` persist those
choices; values from the wrong brightness group are ignored.

A plugin theme registered through `kern.themes.register` still wins when it is
active and its brightness matches the effective appearance. A plugin theme of
the opposite brightness does not apply.

`solid_window` turns off the background blur and transparency entirely: the
window becomes opaque while the saved `opacity` is left untouched, so turning
solid off restores the translucency exactly as it was. macOS's own Reduce
Transparency preference has the same effect without changing any setting.

A fixed scheme or named palette applies to both the main window
and the Settings window even when it opposes the OS mode: native chrome, menus
and materials follow the choice, and so do the terminal colors. Applications
that subscribe to color scheme notifications (DEC mode 2031) are told live when
the scheme changes. Colors a program explicitly asks for stay its own — Kern
never recolors application output. When a TUI repaints its whole surface (an
alt-screen background or OSC 11), the surrounding frame — card padding and pane
header — adapts to the TUI's own color, even when its brightness opposes the
configured scheme.

### Fonts and glyphs

`font` names the text face for the terminal. `SF Mono` and `JetBrains Mono` fall
back through `ui-monospace` and Menlo when the family is not installed, and
ligatures are always disabled so every glyph advances exactly one cell. Nerd Font
Private Use Area icons (as printed by Pi, starship or lazygit) need no configured
font: Kern bundles [Symbols Nerd Font Mono](https://github.com/ryanoasis/nerd-fonts/tree/v3.4.0/patched-fonts/NerdFontsSymbolsOnly)
from [Nerd Fonts v3.4.0](https://github.com/ryanoasis/nerd-fonts/releases/tag/v3.4.0)
(license in `assets/fonts/SymbolsNerdFontMono-LICENSE.txt`; see the
[Nerd Fonts licenses](https://github.com/ryanoasis/nerd-fonts/tree/v3.4.0#license)
for the component fonts) and falls back to it automatically for those glyphs.

### Behavior

| Key | Default | Meaning |
| --- | --- | --- |
| `shell` | `$SHELL` | the shell to run in new panes |
| `copy_on_select` | `false` | copy a selection to the clipboard as soon as it is made |
| `osc52_clipboard` | `allow` | `allow` or `deny`; `deny` drops OSC 52 clipboard writes from programs |
| `smooth_scrolling` | `true` | trackpad momentum; `false` steps whole lines |
| `scrollback_limit_bytes` | `67108864` (64 MiB) | per-pane scrollback memory budget in bytes, or `unlimited`; whichever of the two limits is reached first prunes the oldest output, one storage page at a time, so retained rows are approximate |
| `scrollback_limit_lines` | `unlimited` | per-pane scrollback row budget, or `unlimited` |
| `scrollback_compression` | `true` | compress idle scrollback in small idle steps to reduce memory use |
| `command_indicators` | `errors_only` | `always`, `errors_only`, or `never`; which finished commands show success/error gutter marks |
| `action_notices` | `true` | show a toast for actions such as splitting or balancing |
| `notifications` | `true` | allow desktop notifications from programs |
| `restore_session` | `true` | save and restore tabs, panes, cwds and resume records |
| `persistent_sessions` | `true` | run new terminals in private local session hosts that survive quitting Kern; reopening reattaches (see [session restore](../features/session-restore.md)); no effect when `restore_session` is off |
| `session_supervisor` | `true` | on macOS, install a launchd agent that resurrects detached shell sessions after a reboot or login |
| `editor` | empty | editor command used when clicking `path:line[:col]` output or `file://` OSC 8 links; empty uses `$VISUAL`/`$EDITOR` |
| `resume_trust` | empty | comma-separated program names that may be resumed |

### Plugins

| Key | Default | Meaning |
| --- | --- | --- |
| `plugins_enabled` | `true` | load plugins at all |
| `plugin_hot_reload` | `true` | reload a plugin when its file changes |

### Window

`window` stores the last frame and is written by Kern:

```conf
window = x, y, width, height, scale, maximized, fullscreen
```

The last two fields are optional. You normally do not edit it.

## Booleans

`true`, `yes`, `1`, and `on` are true; `false`, `no`, `0`, and `off` are false.
Anything else leaves the current value unchanged.

## Related

- [Keybindings](keybindings.md)
- [Plugins](../plugins/README.md)
- [Session restore](../features/session-restore.md)
- [Program resume](../features/program-resume.md)
