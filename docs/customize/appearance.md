# Themes and window appearance

Open **Settings** (`⌘,`) → **Appearance**. Use **Color scheme** to choose
when Kern switches between light and dark. Use the cards to choose what each
mode looks like. Kern saves both choices, even if you only use one of them.

## Choose a palette for each mode

1. Select **System** to follow macOS, or **Light** or **Dark** to keep Kern
   in that mode regardless of the desktop appearance.
2. Pick a card in **Light Mode** and another in **Dark Mode**. Scroll each row
   horizontally to see more palettes. The preview shows text on the terminal
   background, a selection sample, a cursor accent and eight ANSI swatches.
3. Look for **Active** beside the row heading. Both rows outline their saved
   card, but only the active row changes the app immediately. Picking a card
   never switches modes or turns off **System**.

For example, if macOS is dark and Kern uses **System**, choose **Lagoon**
for dark mode and then **Parchment** for light mode. Kern stays on Lagoon.
The next time macOS switches to light, Kern uses Parchment. Select **Light**
to see it now, then **System** to resume following macOS.

![Appearance with System selected, Parchment saved for light mode and Lagoon active in dark mode](../../assets/appearance.png)

Cards expose their names and checked state as radio buttons. Keyboard focus
has a separate ring, so you can tell which card has focus without changing
your selection.

## Built-in palettes

| Row | Default | Other palettes |
| --- | --- | --- |
| Light Mode | Kern Light (`light`) | Glacier, Parchment, Sage, Blossom |
| Dark Mode | Kern Dark (`dark`) | Midnight, Lagoon, Ember, Nord, Dracula |

To restore the original pairing, pick **Kern Light** and **Kern Dark**, then
select **System**. This leaves your other preferences alone.

## Configure themes in a file

Settings writes to `~/.config/kern/config.conf` or, if set,
`$XDG_CONFIG_HOME/kern/config.conf`. Kern reads manual edits at launch.
This example reproduces the pairing above:

```conf
theme = system
light_theme = parchment
dark_theme = lagoon
solid_window = false
opacity = 0.95
```

Use a lowercase palette name for `light_theme` or `dark_theme`. Kern ignores
values from the wrong row. To pin one palette, set `theme = lagoon` instead
of `theme = system`. A fixed `theme` takes precedence over the corresponding
row in the file. For example, `theme = dark` pins **Kern Dark**, whereas the
**Dark** button in Settings selects the remembered dark palette. See the
[configuration reference](configuration.md#appearance) for all values.

## Adjust blur and opacity

- **Solid window** removes the background blur and makes both the main window
  and Settings opaque. **Background opacity** shows **100% (solid)**. Turn
  **Solid window** off to restore your previous opacity.
- **Background opacity** adjusts the terminal pane backgrounds from 60% to
  100% in five-point steps. At 100% the panes are opaque, but the surrounding
  window can still show blur. Use **Solid window** to remove it everywhere.
- If you enable **Reduce transparency** in macOS, Kern uses an opaque window
  background without changing your saved preferences.

## What follows the theme

The window background, sidebar, tabs, pane headers, Settings, command palette,
search and dialogs use the active palette. The window tint sits above the
macOS blur so the theme stays visible with transparency on. Native menus and
materials follow the light or dark appearance rather than the exact palette.

In both [tab layouts](../features/tabs-panes.md#tabs), the selected tab has
an opaque fill, a fine border, a subtle shadow and a heavier title. Tabs expose
their selected state to assistive technology and show a keyboard focus ring.

Existing and new panes use the palette's default foreground, background,
cursor, selection and 16 ANSI colors. Programs that subscribe to DEC mode 2031
receive color scheme reports. Explicit RGB colors stay as the program set
them. If a full-screen program paints its own background on the alternate
screen or sets it with OSC 11, the pane padding and header can match that
background, even when its brightness differs from the rest of Kern.

If a palette seems to have no effect, check the **Active** row first. A
[plugin theme](../plugins/events-and-ui.md#custom-themes) also takes priority
when its light or dark setting matches the active mode. Your built-in choices
remain saved.
