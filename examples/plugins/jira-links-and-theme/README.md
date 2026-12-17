# Jira Links & Kern Midnight

A structured kern plugin showcasing three decorative surfaces at once:

- **Link matcher**: any `PROJ-123` ticket in the terminal becomes ⌘-clickable and
  opens in your browser. The base URL comes from the plugin's configuration
  (`base_url` in `plugins.toml`), defaulting to the example Atlassian domain.
- **Custom theme**: registers and applies **Kern Midnight**, a deep-blue dark theme.
- **Custom app icon**: panes whose command or title mentions `jira` get a sparkle
  icon in the sidebar and session header.
- **Apply Kern Midnight Theme** in the Command Palette re-applies the theme.

## Install

```sh
cp -r examples/plugins/jira-links-and-theme ~/.config/kern/plugins/
```

## Configuration

`~/.config/kern/plugins.toml`:

```toml
[plugins.jira-links-and-theme.config]
base_url = "https://your-team.atlassian.net/browse/"
```

## Permissions

| Permission     | Why                                                        |
| -------------- | ---------------------------------------------------------- |
| `themes`       | Registers and applies Kern Midnight.                       |
| `icons`        | Registers the custom app icon.                             |
| `links`        | Registers the ticket link matcher.                         |
| `ui`           | Toasts when a browser fails to open.                       |
| `commands`     | Registers the palette command.                             |
| `process.exec` | Opens the ticket URL in the browser (`open`).              |

## Regex note

Link patterns are **Rust regexes**, not Lua patterns. Inside a Lua string a
backslash must be escaped: write `'PROJ-\\d+'` for regex `PROJ-\d+`.
