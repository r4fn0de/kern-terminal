//! User settings: `$XDG_CONFIG_HOME/kern/config.conf` (or `~/.config/kern/config.conf`),
//! one `key = value` per line, `#` for comments. Unknown keys are ignored.

use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Config {
    /// Font family; the system's monospace font when absent.
    pub font: Option<String>,
    /// Terminal font size in points.
    pub font_size: f32,
    /// Initial zoom factor.
    pub zoom: f32,
    /// Shell to run; `$SHELL` when absent.
    pub shell: Option<String>,
    /// Copy the selection to the clipboard as soon as the drag ends.
    pub copy_on_select: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            font: None,
            font_size: 13.0,
            zoom: 1.0,
            shell: None,
            copy_on_select: false,
        }
    }
}

impl Config {
    pub fn path() -> Option<PathBuf> {
        let dir = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
        Some(dir.join("kern").join("config.conf"))
    }

    pub fn load() -> Self {
        let mut config = Config::default();
        let Some(path) = Self::path() else {
            return config;
        };
        let Ok(text) = std::fs::read_to_string(path) else {
            return config;
        };
        config.apply(&text);
        config
    }

    fn apply(&mut self, text: &str) {
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or("").trim();
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim().trim_matches(['"', '\'']);
            match key.trim() {
                "font" | "font_family" => self.font = Some(value.to_string()),
                "font_size" => self.font_size = value.parse().unwrap_or(self.font_size),
                "zoom" => self.zoom = value.parse().unwrap_or(self.zoom),
                "shell" => self.shell = Some(value.to_string()),
                "copy_on_select" => self.copy_on_select = matches!(value, "true" | "yes" | "1"),
                _ => {}
            }
        }
    }

    /// The shell to run: the configured one, else `$SHELL`, else `/bin/sh`.
    pub fn shell(&self) -> String {
        self.shell
            .clone()
            .or_else(|| std::env::var("SHELL").ok())
            .unwrap_or_else(|| String::from("/bin/sh"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_keys_comments_and_quotes() {
        let mut config = Config::default();
        config.apply("# kern\nfont = \"SF Mono\"\nfont_size = 15\noops\ncopy_on_select = yes\n");
        assert_eq!(config.font.as_deref(), Some("SF Mono"));
        assert_eq!(config.font_size, 15.0);
        assert!(config.copy_on_select);
    }
}
