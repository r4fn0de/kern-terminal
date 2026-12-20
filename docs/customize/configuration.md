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
| `theme` | `system` | `system`, `light`, `dark` |
| `custom_theme` | none | a theme name registered by a plugin, or `none` |
| `opacity` | `0.95` | `0.60 … 1.00` window opacity |
| `cursor_style` | `block` | `block`, `bar`, `underline` |
| `cursor_blink` | `true` | boolean |
| `sidebar` | `true` | show the sidebar |
| `sidebar_width` | `224` | `170 … 380` points |
| `tab_layout` | `sidebar` | `sidebar`, `horizontal` |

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
