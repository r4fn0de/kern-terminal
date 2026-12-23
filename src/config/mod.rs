//! User settings: `$XDG_CONFIG_HOME/kern/config.conf` (or `~/.config/kern/config.conf`),
//! one `key = value` per line, `#` for comments. Unknown keys are ignored.

pub(crate) mod theme;
pub(crate) mod theme_files;

use std::path::PathBuf;
use std::str::FromStr;

pub(crate) const SIDEBAR_DEFAULT_W: f32 = 224.0;
pub(crate) const SIDEBAR_MIN_W: f32 = 170.0;
pub(crate) const SIDEBAR_MAX_W: f32 = 380.0;
pub(crate) const ZOOM_MIN: f32 = 0.5;
pub(crate) const ZOOM_MAX: f32 = 3.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
    Midnight,
    Glacier,
    Parchment,
    Sage,
    Blossom,
    Lagoon,
    Ember,
    Nord,
    Dracula,
}

impl ThemeMode {
    pub(crate) const LIGHT: [Self; 5] = [
        Self::Light,
        Self::Glacier,
        Self::Parchment,
        Self::Sage,
        Self::Blossom,
    ];
    pub(crate) const DARK: [Self; 6] = [
        Self::Dark,
        Self::Midnight,
        Self::Lagoon,
        Self::Ember,
        Self::Nord,
        Self::Dracula,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Kern Light",
            Self::Dark => "Kern Dark",
            Self::Midnight => "Midnight",
            Self::Glacier => "Glacier",
            Self::Parchment => "Parchment",
            Self::Sage => "Sage",
            Self::Blossom => "Blossom",
            Self::Lagoon => "Lagoon",
            Self::Ember => "Ember",
            Self::Nord => "Nord",
            Self::Dracula => "Dracula",
        }
    }

    /// The native window appearance the mode asks of the OS layer.
    pub(crate) fn native_scheme(self) -> rune::ColorScheme {
        match self.resolved_dark(None) {
            Some(true) => rune::ColorScheme::Dark,
            Some(false) => rune::ColorScheme::Light,
            None => rune::ColorScheme::System,
        }
    }

    /// The effective brightness: fixed for explicit modes, the OS appearance for System.
    pub(crate) fn resolved_dark(self, system_dark: Option<bool>) -> Option<bool> {
        match self {
            Self::System => system_dark,
            mode if Self::DARK.contains(&mode) => Some(true),
            _ => Some(false),
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
            Self::Midnight => "midnight",
            Self::Glacier => "glacier",
            Self::Parchment => "parchment",
            Self::Sage => "sage",
            Self::Blossom => "blossom",
            Self::Lagoon => "lagoon",
            Self::Ember => "ember",
            Self::Nord => "nord",
            Self::Dracula => "dracula",
        }
    }
}

impl FromStr for ThemeMode {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let value = value.trim();
        std::iter::once(ThemeMode::System)
            .chain(ThemeMode::LIGHT)
            .chain(ThemeMode::DARK)
            .find(|mode| mode.as_str().eq_ignore_ascii_case(value))
            .ok_or(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TabLayout {
    #[default]
    Sidebar,
    Horizontal,
}

impl TabLayout {
    fn as_str(self) -> &'static str {
        match self {
            Self::Sidebar => "sidebar",
            Self::Horizontal => "horizontal",
        }
    }
}

impl FromStr for TabLayout {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "sidebar" => Ok(Self::Sidebar),
            "horizontal" => Ok(Self::Horizontal),
            _ => Err(()),
        }
    }
}

/// Which finished commands show a status mark beside their prompt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CommandIndicators {
    Always,
    #[default]
    ErrorsOnly,
    Never,
}

impl CommandIndicators {
    fn as_str(self) -> &'static str {
        match self {
            Self::Always => "always",
            Self::ErrorsOnly => "errors_only",
            Self::Never => "never",
        }
    }
}

impl FromStr for CommandIndicators {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "always" => Ok(Self::Always),
            "errors_only" => Ok(Self::ErrorsOnly),
            "never" => Ok(Self::Never),
            _ => Err(()),
        }
    }
}

/// Whether programs may write the system clipboard through OSC 52.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClipboardWrite {
    /// Programs write the clipboard as the sequence intends.
    #[default]
    Allow,
    /// Clipboard writes are dropped; nothing reaches the system clipboard.
    Deny,
}

impl ClipboardWrite {
    fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Deny => "deny",
        }
    }
}

impl FromStr for ClipboardWrite {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "allow" => Ok(Self::Allow),
            "deny" => Ok(Self::Deny),
            _ => Err(()),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CursorShape {
    #[default]
    Block,
    Bar,
    Underline,
}

impl CursorShape {
    fn as_str(self) -> &'static str {
        match self {
            Self::Block => "block",
            Self::Bar => "bar",
            Self::Underline => "underline",
        }
    }
}

impl FromStr for CursorShape {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "block" => Ok(Self::Block),
            "bar" => Ok(Self::Bar),
            "underline" => Ok(Self::Underline),
            _ => Err(()),
        }
    }
}

/// Where the window was last left: position and content size in physical pixels, the
/// display's scale, and the maximized/full-screen flags.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WindowFrame {
    pub position: (i32, i32),
    pub content_size: (u32, u32),
    pub scale: f64,
    pub maximized: bool,
    pub full_screen: bool,
}

#[derive(Debug, Clone)]
pub struct Config {
    /// Font family; the system's monospace font when absent.
    pub font: Option<String>,
    /// Terminal font size in points.
    pub font_size: f32,
    /// Font weight (100..=900); 400 is regular.
    pub font_weight: f32,
    /// Line height as a multiple of the font's own row height.
    pub line_height: f32,
    /// The window's last frame, so it reopens where it was left.
    pub window: Option<WindowFrame>,
    /// Initial zoom factor.
    pub zoom: f32,
    /// Shell to run; `$SHELL` when absent.
    pub shell: Option<String>,
    /// Copy the selection to the clipboard as soon as the drag ends.
    pub copy_on_select: bool,
    /// The terminal and chrome appearance.
    pub theme: ThemeMode,
    /// The remembered light palette System and the Light segment use.
    pub light_theme: ThemeMode,
    /// The remembered dark palette System and the Dark segment use.
    pub dark_theme: ThemeMode,
    /// The custom theme file picked for light mode, by exact file name in the themes folder.
    pub light_theme_file: Option<String>,
    /// The custom theme file picked for dark mode, by exact file name in the themes folder.
    pub dark_theme_file: Option<String>,
    /// Opacity of the terminal card's base fill.
    pub opacity: f32,
    /// An opaque window without background blur; the saved `opacity` is kept for when
    /// solid is turned off again.
    pub solid_window: bool,
    /// The cursor shape programs return to when they reset their cursor style.
    pub cursor_style: CursorShape,
    /// Whether the cursor blinks.
    pub cursor_blink: bool,
    /// Whether copy, paste, tab and zoom actions show a compact confirmation.
    pub action_notices: bool,
    /// Whether background programs may send desktop notifications.
    pub notifications: bool,
    /// Whether programs may write the system clipboard through OSC 52.
    pub osc52_clipboard: ClipboardWrite,
    /// Whether trackpad and wheel scrolling glides line by line with momentum.
    pub smooth_scrolling: bool,
    /// Scrollback memory budget per pane in bytes; `None` is unlimited.
    pub scrollback_limit_bytes: Option<usize>,
    /// Scrollback row budget per pane; `None` is unlimited.
    pub scrollback_limit_lines: Option<usize>,
    /// Whether idle scrollback is compressed to reduce memory use.
    pub scrollback_compression: bool,
    /// Whether supported shells report commands and working directories.
    pub shell_integration: bool,
    /// Which finished commands show a success or failure mark.
    pub command_indicators: CommandIndicators,
    /// Whether tabs are shown in the sidebar or in a horizontal tab bar.
    pub tab_layout: TabLayout,
    /// Whether the session sidebar is shown.
    pub sidebar: bool,
    /// Width of the session sidebar in points.
    pub sidebar_width: f32,
    /// Whether the Lua plugin system is enabled.
    pub plugins_enabled: bool,
    /// Whether saving a plugin file reloads it without a restart.
    pub plugin_hot_reload: bool,
    /// The plugin-registered custom theme applied over the terminal palette, by name.
    pub custom_theme: Option<String>,
    /// Whether tabs, panes and their working directories come back on the next launch.
    pub restore_session: bool,
    pub persistent_sessions: bool,
    /// Installs a launchd agent on macOS that keeps detached shell hosts alive across reboots.
    pub session_supervisor: bool,
    /// Agents open in the native chat GUI instead of their terminal TUI.
    pub agents_as_chat: bool,
    /// Program names the OSC 7577 resume action may run.
    pub resume_trust: Vec<String>,
    /// Editor command for file links; `None` uses `$VISUAL`/`$EDITOR` and falls back to the system opener.
    pub editor: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            font: None,
            font_size: 13.0,
            font_weight: 400.0,
            line_height: 1.0,
            window: None,
            zoom: 1.0,
            shell: None,
            copy_on_select: false,
            theme: ThemeMode::System,
            light_theme: ThemeMode::Light,
            dark_theme: ThemeMode::Dark,
            light_theme_file: None,
            dark_theme_file: None,
            opacity: 0.95,
            solid_window: false,
            cursor_style: CursorShape::Block,
            cursor_blink: true,
            action_notices: true,
            notifications: true,
            osc52_clipboard: ClipboardWrite::Allow,
            smooth_scrolling: true,
            scrollback_limit_bytes: Some(DEFAULT_SCROLLBACK_BYTES),
            scrollback_limit_lines: None,
            scrollback_compression: true,
            shell_integration: true,
            command_indicators: CommandIndicators::ErrorsOnly,
            tab_layout: TabLayout::Sidebar,
            sidebar: true,
            sidebar_width: SIDEBAR_DEFAULT_W,
            plugins_enabled: true,
            plugin_hot_reload: true,
            custom_theme: None,
            restore_session: true,
            persistent_sessions: true,
            session_supervisor: true,
            agents_as_chat: true,
            resume_trust: Vec::new(),
            editor: None,
        }
    }
}

/// Default scrollback memory budget per pane, in bytes of line storage.
pub(crate) const DEFAULT_SCROLLBACK_BYTES: usize = 64 * 1024 * 1024;

/// Parses a scrollback limit: a positive integer, or `unlimited` for none. Invalid,
/// zero and overflowing values keep the previous setting.
fn parse_limit(value: &str, previous: Option<usize>) -> Option<usize> {
    if value.eq_ignore_ascii_case("unlimited") {
        None
    } else {
        value
            .parse::<usize>()
            .ok()
            .filter(|&v| v > 0 && v < usize::MAX)
            .or(previous)
    }
}

fn limit_string(value: Option<usize>) -> String {
    value.map_or_else(|| String::from("unlimited"), |v| v.to_string())
}

/// Parses a float setting, rejecting non-finite values (`NaN`, `inf`) before clamping:
/// `f32::clamp` passes NaN through, so a non-finite parse keeps the previous value.
fn parse_bounded(value: &str, min: f32, max: f32) -> Option<f32> {
    value
        .parse::<f32>()
        .ok()
        .filter(|v| v.is_finite())
        .map(|v| v.clamp(min, max))
}

/// Clamps a float setting into range, falling back to `fallback` for non-finite values.
fn bounded(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

fn bool_value(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "yes" | "1" | "on" => Some(true),
        "false" | "no" | "0" | "off" => Some(false),
        _ => None,
    }
}

fn quoted(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Parses `window = x, y, w, h, scale, maximized, fullscreen`; the last two are optional.
fn window_value(value: &str) -> Option<WindowFrame> {
    let parts: Vec<&str> = value.split(',').map(str::trim).collect();
    if parts.len() < 5 {
        return None;
    }
    Some(WindowFrame {
        position: (parts[0].parse().ok()?, parts[1].parse().ok()?),
        content_size: (parts[2].parse().ok()?, parts[3].parse().ok()?),
        scale: parts[4].parse().ok()?,
        maximized: parts
            .get(5)
            .and_then(|part| bool_value(part))
            .unwrap_or(false),
        full_screen: parts
            .get(6)
            .and_then(|part| bool_value(part))
            .unwrap_or(false),
    })
}

impl Config {
    pub fn path() -> Option<PathBuf> {
        #[cfg(test)]
        {
            Some(std::env::temp_dir().join("kern-terminal-test-config.conf"))
        }
        #[cfg(not(test))]
        {
            let dir = std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .or_else(|| {
                    std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config"))
                })?;
            Some(dir.join("kern").join("config.conf"))
        }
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
                "font" | "font_family" => {
                    self.font = (!value.is_empty() && !value.eq_ignore_ascii_case("system"))
                        .then(|| value.to_string());
                }
                "font_size" => {
                    self.font_size = parse_bounded(value, 10.0, 24.0).unwrap_or(self.font_size);
                }
                "font_weight" => {
                    self.font_weight =
                        parse_bounded(value, 100.0, 900.0).unwrap_or(self.font_weight);
                }
                "line_height" => {
                    self.line_height = parse_bounded(value, 0.8, 2.0).unwrap_or(self.line_height);
                }
                "window" => {
                    self.window = window_value(value).or(self.window);
                }
                "zoom" => {
                    self.zoom = parse_bounded(value, ZOOM_MIN, ZOOM_MAX).unwrap_or(self.zoom);
                }
                "shell" => {
                    self.shell = (!value.is_empty()).then(|| value.to_string());
                }
                "restore_session" => {
                    self.restore_session = bool_value(value).unwrap_or(self.restore_session);
                }
                "persistent_sessions" => {
                    self.persistent_sessions =
                        bool_value(value).unwrap_or(self.persistent_sessions);
                }
                "session_supervisor" => {
                    self.session_supervisor = bool_value(value).unwrap_or(self.session_supervisor);
                }
                "agents_as_chat" => {
                    self.agents_as_chat = bool_value(value).unwrap_or(self.agents_as_chat);
                }
                "editor" => {
                    self.editor = (!value.is_empty()).then(|| value.to_string());
                }
                "resume_trust" => {
                    self.resume_trust = value
                        .split(',')
                        .map(str::trim)
                        .filter(|name| !name.is_empty())
                        .map(str::to_string)
                        .collect();
                }
                "copy_on_select" => {
                    self.copy_on_select = bool_value(value).unwrap_or(self.copy_on_select);
                }
                "theme" => {
                    self.theme = ThemeMode::from_str(value).unwrap_or(self.theme);
                }
                "light_theme" => {
                    if let Ok(theme) = ThemeMode::from_str(value)
                        && ThemeMode::LIGHT.contains(&theme)
                    {
                        self.light_theme = theme;
                    }
                }
                "dark_theme" => {
                    if let Ok(theme) = ThemeMode::from_str(value)
                        && ThemeMode::DARK.contains(&theme)
                    {
                        self.dark_theme = theme;
                    }
                }
                "light_theme_file" => {
                    if value.is_empty() || value.eq_ignore_ascii_case("none") {
                        self.light_theme_file = None;
                    } else if crate::config::theme_files::valid_filename(value) {
                        self.light_theme_file = Some(value.to_string());
                    }
                }
                "dark_theme_file" => {
                    if value.is_empty() || value.eq_ignore_ascii_case("none") {
                        self.dark_theme_file = None;
                    } else if crate::config::theme_files::valid_filename(value) {
                        self.dark_theme_file = Some(value.to_string());
                    }
                }
                "opacity" => {
                    self.opacity = parse_bounded(value, 0.60, 1.00).unwrap_or(self.opacity);
                }
                "solid_window" => {
                    self.solid_window = bool_value(value).unwrap_or(self.solid_window);
                }
                "cursor_style" => {
                    self.cursor_style = CursorShape::from_str(value).unwrap_or(self.cursor_style);
                }
                "cursor_blink" => {
                    self.cursor_blink = bool_value(value).unwrap_or(self.cursor_blink);
                }
                "action_notices" => {
                    self.action_notices = bool_value(value).unwrap_or(self.action_notices);
                }
                "notifications" => {
                    self.notifications = bool_value(value).unwrap_or(self.notifications);
                }
                "osc52_clipboard" => {
                    self.osc52_clipboard =
                        ClipboardWrite::from_str(value).unwrap_or(self.osc52_clipboard);
                }
                "smooth_scrolling" => {
                    self.smooth_scrolling = bool_value(value).unwrap_or(self.smooth_scrolling);
                }
                "scrollback_limit_bytes" => {
                    self.scrollback_limit_bytes = parse_limit(value, self.scrollback_limit_bytes);
                }
                "scrollback_limit_lines" => {
                    self.scrollback_limit_lines = parse_limit(value, self.scrollback_limit_lines);
                }
                "scrollback_compression" => {
                    self.scrollback_compression =
                        bool_value(value).unwrap_or(self.scrollback_compression);
                }
                "shell_integration" => {
                    self.shell_integration = bool_value(value).unwrap_or(self.shell_integration);
                }
                "command_indicators" => {
                    self.command_indicators =
                        CommandIndicators::from_str(value).unwrap_or(self.command_indicators);
                }
                "tab_layout" => {
                    self.tab_layout = TabLayout::from_str(value).unwrap_or(self.tab_layout);
                }
                "sidebar" => {
                    self.sidebar = bool_value(value).unwrap_or(self.sidebar);
                }
                "sidebar_width" => {
                    if let Ok(width) = value.parse::<f32>()
                        && width.is_finite()
                    {
                        self.sidebar_width = width.clamp(SIDEBAR_MIN_W, SIDEBAR_MAX_W);
                    }
                }
                "plugins_enabled" => {
                    self.plugins_enabled = bool_value(value).unwrap_or(self.plugins_enabled);
                }
                "plugin_hot_reload" => {
                    self.plugin_hot_reload = bool_value(value).unwrap_or(self.plugin_hot_reload);
                }
                "custom_theme" => {
                    self.custom_theme = (!value.is_empty() && !value.eq_ignore_ascii_case("none"))
                        .then(|| value.to_string());
                }
                _ => {}
            }
        }
    }

    pub fn format(&self) -> String {
        let mut out = String::from("# kern terminal settings\n");
        out.push_str(&format!("theme = {}\n", self.theme.as_str()));
        out.push_str(&format!(
            "light_theme = {}\n",
            self.theme_for(false).as_str()
        ));
        out.push_str(&format!("dark_theme = {}\n", self.theme_for(true).as_str()));
        match &self.light_theme_file {
            Some(file) => out.push_str(&format!("light_theme_file = {}\n", quoted(file))),
            None => out.push_str("light_theme_file = none\n"),
        }
        match &self.dark_theme_file {
            Some(file) => out.push_str(&format!("dark_theme_file = {}\n", quoted(file))),
            None => out.push_str("dark_theme_file = none\n"),
        }
        out.push_str(&format!(
            "opacity = {:.2}\n",
            bounded(self.opacity, 0.60, 1.00, 0.95)
        ));
        out.push_str(&format!("solid_window = {}\n", self.solid_window));
        out.push_str(&format!("cursor_style = {}\n", self.cursor_style.as_str()));
        out.push_str(&format!("cursor_blink = {}\n", self.cursor_blink));
        out.push_str(&format!("action_notices = {}\n", self.action_notices));
        out.push_str(&format!("notifications = {}\n", self.notifications));
        out.push_str(&format!(
            "osc52_clipboard = {}\n",
            self.osc52_clipboard.as_str()
        ));
        out.push_str(&format!("smooth_scrolling = {}\n", self.smooth_scrolling));
        out.push_str(&format!(
            "scrollback_limit_bytes = {}\n",
            limit_string(self.scrollback_limit_bytes)
        ));
        out.push_str(&format!(
            "scrollback_limit_lines = {}\n",
            limit_string(self.scrollback_limit_lines)
        ));
        out.push_str(&format!(
            "scrollback_compression = {}\n",
            self.scrollback_compression
        ));
        out.push_str(&format!("shell_integration = {}\n", self.shell_integration));
        out.push_str(&format!(
            "command_indicators = {}\n",
            self.command_indicators.as_str()
        ));
        out.push_str(&format!("tab_layout = {}\n", self.tab_layout.as_str()));
        out.push_str(&format!("sidebar = {}\n", self.sidebar));
        out.push_str(&format!(
            "sidebar_width = {:.0}\n",
            bounded(
                self.sidebar_width,
                SIDEBAR_MIN_W,
                SIDEBAR_MAX_W,
                SIDEBAR_DEFAULT_W
            )
        ));
        match &self.font {
            Some(font) => out.push_str(&format!("font = {}\n", quoted(font))),
            None => out.push_str("font = system\n"),
        }
        out.push_str(&format!(
            "font_size = {:.0}\n",
            bounded(self.font_size, 10.0, 24.0, 13.0)
        ));
        out.push_str(&format!(
            "font_weight = {:.0}\n",
            bounded(self.font_weight, 100.0, 900.0, 400.0)
        ));
        out.push_str(&format!(
            "line_height = {:.2}\n",
            bounded(self.line_height, 0.8, 2.0, 1.0)
        ));
        if let Some(window) = &self.window {
            out.push_str(&format!(
                "window = {}, {}, {}, {}, {}, {}, {}\n",
                window.position.0,
                window.position.1,
                window.content_size.0,
                window.content_size.1,
                window.scale,
                u8::from(window.maximized),
                u8::from(window.full_screen),
            ));
        }
        out.push_str(&format!(
            "zoom = {:.2}\n",
            bounded(self.zoom, ZOOM_MIN, ZOOM_MAX, 1.0)
        ));
        if let Some(shell) = &self.shell {
            out.push_str(&format!("shell = {}\n", quoted(shell)));
        }
        out.push_str(&format!("copy_on_select = {}\n", self.copy_on_select));
        out.push_str(&format!("restore_session = {}\n", self.restore_session));
        out.push_str(&format!(
            "persistent_sessions = {}\n",
            self.persistent_sessions
        ));
        out.push_str(&format!(
            "session_supervisor = {}\n",
            self.session_supervisor
        ));
        out.push_str(&format!("agents_as_chat = {}\n", self.agents_as_chat));
        if let Some(editor) = &self.editor {
            out.push_str(&format!("editor = {}\n", quoted(editor)));
        }
        if !self.resume_trust.is_empty() {
            out.push_str(&format!("resume_trust = {}\n", self.resume_trust.join(",")));
        }
        out.push_str(&format!("plugins_enabled = {}\n", self.plugins_enabled));
        out.push_str(&format!("plugin_hot_reload = {}\n", self.plugin_hot_reload));
        match &self.custom_theme {
            Some(theme) => out.push_str(&format!("custom_theme = {}\n", quoted(theme))),
            None => out.push_str("custom_theme = none\n"),
        }
        out
    }

    pub fn save(&self) -> std::io::Result<()> {
        let Some(path) = Self::path() else {
            return Ok(());
        };
        crate::platform::fsutil::write_private_file(&path, self.format())
    }

    /// Clamps the float preferences into their supported ranges, restoring defaults for
    /// non-finite values so degenerate settings never reach the terminal geometry.
    pub(crate) fn sanitize(&mut self) {
        self.font_size = bounded(self.font_size, 10.0, 24.0, 13.0);
        self.font_weight = bounded(self.font_weight, 100.0, 900.0, 400.0);
        self.line_height = bounded(self.line_height, 0.8, 2.0, 1.0);
        self.opacity = bounded(self.opacity, 0.60, 1.00, 0.95);
        self.zoom = bounded(self.zoom, ZOOM_MIN, ZOOM_MAX, 1.0);
        self.sidebar_width = bounded(
            self.sidebar_width,
            SIDEBAR_MIN_W,
            SIDEBAR_MAX_W,
            SIDEBAR_DEFAULT_W,
        );
    }

    /// The opacity terminals render with: a solid window is fully opaque while the saved
    /// opacity preference is left untouched for when solid is turned off again.
    pub(crate) fn terminal_opacity(&self) -> f32 {
        if self.solid_window {
            1.0
        } else {
            bounded(self.opacity, 0.60, 1.00, 0.95)
        }
    }

    /// The palette effective for one brightness, honoring an explicit matching-brightness
    /// override and otherwise the remembered per-appearance choice.
    pub(crate) fn theme_for(&self, dark: bool) -> ThemeMode {
        if self.theme.resolved_dark(None) == Some(dark) {
            self.theme
        } else if dark {
            self.dark_theme
        } else {
            self.light_theme
        }
    }

    /// The custom theme file picked for one brightness, if any.
    pub(crate) fn theme_file(&self, dark: bool) -> Option<&str> {
        if dark {
            self.dark_theme_file.as_deref()
        } else {
            self.light_theme_file.as_deref()
        }
    }

    /// Picks a custom theme file for one brightness without touching the other row.
    pub(crate) fn set_theme_file(&mut self, dark: bool, file: String) {
        if dark {
            self.dark_theme_file = Some(file);
        } else {
            self.light_theme_file = Some(file);
        }
    }

    /// Edits one palette without changing System or switching to the opposite appearance.
    pub(crate) fn set_palette(&mut self, palette: ThemeMode) {
        let Some(dark) = palette.resolved_dark(None) else {
            return;
        };
        // A built-in card replaces the row's custom file; the other row's file is untouched.
        if dark {
            self.dark_theme = palette;
            self.dark_theme_file = None;
        } else {
            self.light_theme = palette;
            self.light_theme_file = None;
        }
        if self.theme.resolved_dark(None) == Some(dark) {
            self.theme = palette;
        }
    }

    /// Selects a theme and remembers explicit choices in their brightness's palette slot.
    pub(crate) fn select_theme(&mut self, mode: ThemeMode) {
        for choice in [self.theme, mode] {
            match choice.resolved_dark(None) {
                Some(true) => self.dark_theme = choice,
                Some(false) => self.light_theme = choice,
                None => {}
            }
        }
        self.theme = mode;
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
        assert_eq!(config.command_indicators, CommandIndicators::ErrorsOnly);
    }

    #[test]
    fn scrollback_limits_parse_and_keep_previous_on_invalid_values() {
        let mut config = Config::default();
        config.apply("scrollback_limit_bytes = 33554432\nscrollback_limit_lines = 25000\n");
        assert_eq!(config.scrollback_limit_bytes, Some(32 * 1024 * 1024));
        assert_eq!(config.scrollback_limit_lines, Some(25_000));

        config.apply("scrollback_limit_bytes = unlimited\nscrollback_limit_lines = Unlimited\n");
        assert_eq!(config.scrollback_limit_bytes, None);
        assert_eq!(config.scrollback_limit_lines, None);

        config.apply("scrollback_limit_bytes = 1000\nscrollback_limit_lines = 500\n");
        assert_eq!(config.scrollback_limit_bytes, Some(1000));
        assert_eq!(config.scrollback_limit_lines, Some(500));
        for bad in ["0", "-5", "abc", "99999999999999999999999999999"] {
            config.apply(&format!(
                "scrollback_limit_bytes = {bad}\nscrollback_limit_lines = {bad}\n"
            ));
            assert_eq!(
                config.scrollback_limit_bytes,
                Some(1000),
                "bytes keep previous for {bad}"
            );
            assert_eq!(
                config.scrollback_limit_lines,
                Some(500),
                "lines keep previous for {bad}"
            );
        }

        let mut quoted = Config::default();
        quoted.apply("scrollback_limit_bytes = \"unlimited\"\n");
        assert_eq!(quoted.scrollback_limit_bytes, None);

        let mut compression = Config::default();
        compression.apply("scrollback_compression = no\n");
        assert!(!compression.scrollback_compression);
    }

    #[test]
    fn command_indicators_parse_and_invalid_values_keep_the_default() {
        let mut config = Config::default();
        config.apply("command_indicators = always\n");
        assert_eq!(config.command_indicators, CommandIndicators::Always);
        config.apply("command_indicators = never\n");
        assert_eq!(config.command_indicators, CommandIndicators::Never);
        let mut invalid = Config::default();
        invalid.apply("command_indicators = nonsense\n");
        assert_eq!(invalid.command_indicators, CommandIndicators::ErrorsOnly);

        let config = Config::default();
        assert_eq!(config.command_indicators, CommandIndicators::ErrorsOnly);
    }

    #[test]
    fn explicit_theme_slugs_round_trip_through_format_and_apply() {
        for theme in ThemeMode::LIGHT.into_iter().chain(ThemeMode::DARK) {
            let mut config = Config::default();
            config.apply(&format!("theme = {}\n", theme.as_str()));
            assert_eq!(config.theme, theme);
            let mut reparsed = Config::default();
            reparsed.apply(&config.format());
            assert_eq!(reparsed.theme, theme);
            assert!(
                config
                    .format()
                    .contains(&format!("theme = {}\n", theme.as_str())),
                "{} slug serializes",
                theme.as_str()
            );
        }
    }

    #[test]
    fn light_and_dark_theme_preferences_round_trip_and_reject_wrong_brightness() {
        let mut config = Config::default();
        config.apply("light_theme = parchment\ndark_theme = lagoon\n");
        assert_eq!(config.light_theme, ThemeMode::Parchment);
        assert_eq!(config.dark_theme, ThemeMode::Lagoon);
        let mut reparsed = Config::default();
        reparsed.apply(&config.format());
        assert_eq!(reparsed.light_theme, ThemeMode::Parchment);
        assert_eq!(reparsed.dark_theme, ThemeMode::Lagoon);

        config.apply("light_theme = dracula\ndark_theme = sage\nlight_theme = unknown\n");
        assert_eq!(config.light_theme, ThemeMode::Parchment);
        assert_eq!(config.dark_theme, ThemeMode::Lagoon);
    }

    #[test]
    fn select_theme_remembers_explicit_choices_by_brightness() {
        let mut config = Config::default();
        config.select_theme(ThemeMode::Parchment);
        assert_eq!(config.theme, ThemeMode::Parchment);
        assert_eq!(config.light_theme, ThemeMode::Parchment);
        config.select_theme(ThemeMode::Lagoon);
        assert_eq!(config.dark_theme, ThemeMode::Lagoon);
        assert_eq!(config.light_theme, ThemeMode::Parchment);
        config.select_theme(ThemeMode::System);
        assert_eq!(config.theme, ThemeMode::System);
        assert_eq!(config.theme_for(false), ThemeMode::Parchment);
        assert_eq!(config.theme_for(true), ThemeMode::Lagoon);
    }

    #[test]
    fn palette_edits_keep_the_explicit_brightness_and_remember_the_other_row() {
        let mut c = Config::default();
        c.apply("theme = midnight\n");
        c.set_palette(ThemeMode::Parchment);
        assert_eq!(c.theme, ThemeMode::Midnight);
        c.set_palette(ThemeMode::Lagoon);
        assert_eq!(c.theme, ThemeMode::Lagoon);
        c.select_theme(c.theme_for(false));
        assert_eq!(c.theme, ThemeMode::Parchment);
        c.set_palette(ThemeMode::Nord);
        assert_eq!(c.theme, ThemeMode::Parchment);
        let mut loaded = Config::default();
        loaded.apply(&c.format());
        assert_eq!(loaded.theme, ThemeMode::Parchment);
        assert_eq!(loaded.theme_for(true), ThemeMode::Nord);
    }

    #[test]
    fn palette_edits_never_leave_system() {
        let mut c = Config::default();
        c.set_palette(ThemeMode::Parchment);
        assert_eq!(c.theme, ThemeMode::System);
        assert_eq!(c.light_theme, ThemeMode::Parchment);
        c.set_palette(ThemeMode::Lagoon);
        assert_eq!(c.theme, ThemeMode::System);
        assert_eq!(c.dark_theme, ThemeMode::Lagoon);
    }

    #[test]
    fn format_round_trips_every_terminal_setting() {
        let mut config = Config {
            font: Some(String::from("JetBrains Mono")),
            font_size: 18.0,
            font_weight: 600.0,
            line_height: 1.25,
            window: Some(WindowFrame {
                position: (120, 80),
                content_size: (1200, 800),
                scale: 2.0,
                maximized: false,
                full_screen: true,
            }),
            zoom: 1.2,
            shell: Some(String::from("/bin/zsh")),
            copy_on_select: true,
            editor: None,
            theme: ThemeMode::System,
            light_theme: ThemeMode::Parchment,
            dark_theme: ThemeMode::Lagoon,
            light_theme_file: None,
            dark_theme_file: Some(String::from("harbor.toml")),
            opacity: 0.82,
            solid_window: true,
            cursor_style: CursorShape::Bar,
            cursor_blink: false,
            action_notices: false,
            notifications: false,
            osc52_clipboard: ClipboardWrite::Deny,
            smooth_scrolling: false,
            scrollback_limit_bytes: Some(128 * 1024 * 1024),
            scrollback_limit_lines: Some(50_000),
            scrollback_compression: false,
            shell_integration: false,
            command_indicators: CommandIndicators::Never,
            tab_layout: TabLayout::Horizontal,
            sidebar: false,
            sidebar_width: 300.0,
            plugins_enabled: false,
            plugin_hot_reload: false,
            custom_theme: Some(String::from("midnight")),
            restore_session: false,
            persistent_sessions: false,
            session_supervisor: false,
            agents_as_chat: false,
            resume_trust: vec![String::from("claude")],
        };
        let formatted = config.format();
        let mut round_trip = Config::default();
        round_trip.apply(&formatted);
        assert_eq!(round_trip.font, config.font);
        assert_eq!(round_trip.font_size, config.font_size);
        assert_eq!(round_trip.font_weight, config.font_weight);
        assert_eq!(round_trip.line_height, config.line_height);
        assert_eq!(round_trip.window, config.window);
        assert_eq!(round_trip.zoom, config.zoom);
        assert_eq!(round_trip.shell, config.shell);
        assert_eq!(round_trip.copy_on_select, config.copy_on_select);
        assert_eq!(round_trip.theme, config.theme);
        assert_eq!(round_trip.light_theme, config.light_theme);
        assert_eq!(round_trip.dark_theme, config.dark_theme);
        assert_eq!(round_trip.light_theme_file, config.light_theme_file);
        assert_eq!(round_trip.dark_theme_file, config.dark_theme_file);
        assert_eq!(round_trip.persistent_sessions, config.persistent_sessions);
        assert_eq!(round_trip.agents_as_chat, config.agents_as_chat);
        assert_eq!(round_trip.opacity, config.opacity);
        assert_eq!(round_trip.solid_window, config.solid_window);
        assert_eq!(round_trip.cursor_style, config.cursor_style);
        assert_eq!(round_trip.cursor_blink, config.cursor_blink);
        assert_eq!(round_trip.action_notices, config.action_notices);
        assert_eq!(round_trip.notifications, config.notifications);
        assert_eq!(round_trip.osc52_clipboard, config.osc52_clipboard);
        assert_eq!(round_trip.smooth_scrolling, config.smooth_scrolling);
        assert_eq!(
            round_trip.scrollback_limit_bytes,
            config.scrollback_limit_bytes
        );
        assert_eq!(
            round_trip.scrollback_limit_lines,
            config.scrollback_limit_lines
        );
        assert_eq!(
            round_trip.scrollback_compression,
            config.scrollback_compression
        );
        assert_eq!(round_trip.shell_integration, config.shell_integration);
        assert_eq!(round_trip.command_indicators, config.command_indicators);
        assert_eq!(round_trip.tab_layout, config.tab_layout);
        assert_eq!(round_trip.sidebar, config.sidebar);
        assert_eq!(round_trip.sidebar_width, config.sidebar_width);
        assert_eq!(round_trip.plugins_enabled, config.plugins_enabled);
        assert_eq!(round_trip.plugin_hot_reload, config.plugin_hot_reload);
        assert_eq!(round_trip.custom_theme, config.custom_theme);
        assert_eq!(round_trip.restore_session, config.restore_session);
        assert_eq!(round_trip.resume_trust, config.resume_trust);

        config.font = None;
        config.font_size = 30.0;
        config.opacity = 0.2;
        let mut clamped = Config::default();
        clamped.apply(&config.format());
        assert_eq!(clamped.font, None);
        assert_eq!(clamped.font_size, 24.0);
        assert_eq!(clamped.opacity, 0.60);

        config.custom_theme = None;
        config.plugins_enabled = true;
        let mut round_trip2 = Config::default();
        round_trip2.apply(&config.format());
        assert_eq!(round_trip2.custom_theme, None);
        assert!(round_trip2.plugins_enabled);
    }

    #[test]
    fn parses_plugin_keys() {
        let mut config = Config::default();
        config.apply("plugins_enabled = no\nplugin_hot_reload = off\ncustom_theme = \"dracula\"\n");
        assert!(!config.plugins_enabled);
        assert!(!config.plugin_hot_reload);
        assert_eq!(config.custom_theme.as_deref(), Some("dracula"));
    }

    #[test]
    fn non_finite_floats_keep_the_previous_value() {
        let mut config = Config::default();
        config.apply(
            "font_size = 15\nfont_weight = 600\nline_height = 1.25\nopacity = 0.8\nzoom = 2\n",
        );
        for bad in ["NaN", "nan", "inf", "-inf", "infinity", "1e40"] {
            config.apply(&format!(
                "font_size = {bad}\nfont_weight = {bad}\nline_height = {bad}\nopacity = {bad}\nzoom = {bad}\n"
            ));
            assert!(config.font_size.is_finite(), "font_size for {bad}");
            assert!(config.font_weight.is_finite(), "font_weight for {bad}");
            assert!(config.line_height.is_finite(), "line_height for {bad}");
            assert!(config.opacity.is_finite(), "opacity for {bad}");
            assert!(config.zoom.is_finite(), "zoom for {bad}");
        }
        assert_eq!(config.font_size, 15.0);
        assert_eq!(config.font_weight, 600.0);
        assert_eq!(config.line_height, 1.25);
        assert_eq!(config.opacity, 0.8);
        assert_eq!(config.zoom, 2.0);
    }

    #[test]
    fn zoom_is_clamped_to_the_supported_range() {
        let mut config = Config::default();
        config.apply("zoom = 0\n");
        assert_eq!(config.zoom, ZOOM_MIN);
        config.apply("zoom = 0.01\n");
        assert_eq!(config.zoom, ZOOM_MIN);
        config.apply("zoom = 42\n");
        assert_eq!(config.zoom, ZOOM_MAX);
        config.apply("zoom = 1.5\n");
        assert_eq!(config.zoom, 1.5);
        let mut defaults = Config::default();
        defaults.apply("zoom = NaN\n");
        assert_eq!(defaults.zoom, 1.0);
    }

    #[test]
    fn sanitize_restores_defaults_for_non_finite_values() {
        let mut config = Config {
            font_size: f32::NAN,
            font_weight: f32::INFINITY,
            line_height: f32::NAN,
            opacity: f32::NEG_INFINITY,
            zoom: f32::NAN,
            sidebar_width: f32::NAN,
            ..Config::default()
        };
        config.sanitize();
        assert_eq!(config.font_size, 13.0);
        assert_eq!(config.font_weight, 400.0);
        assert_eq!(config.line_height, 1.0);
        assert_eq!(config.opacity, 0.95);
        assert_eq!(config.zoom, 1.0);
        assert_eq!(config.sidebar_width, SIDEBAR_DEFAULT_W);
        // A sanitized config never persists non-finite values.
        assert!(!config.format().contains("NaN"));
        assert!(!config.format().contains("inf"));
        assert!(config.terminal_opacity().is_finite());
    }
    #[test]
    fn theme_files_round_trip_with_spaces_and_validate_names() {
        let mut config = Config::default();
        config.apply("light_theme_file = \"My Linen.json\"\ndark_theme_file = harbor.toml\n");
        assert_eq!(config.light_theme_file.as_deref(), Some("My Linen.json"));
        assert_eq!(config.dark_theme_file.as_deref(), Some("harbor.toml"));
        let mut reparsed = Config::default();
        reparsed.apply(&config.format());
        assert_eq!(reparsed.light_theme_file.as_deref(), Some("My Linen.json"));
        assert_eq!(reparsed.dark_theme_file.as_deref(), Some("harbor.toml"));

        // Invalid or unsafe names are ignored; `none` clears.
        config.apply("light_theme_file = \"bad/name.toml\"\ndark_theme_file = none\n");
        assert_eq!(config.light_theme_file.as_deref(), Some("My Linen.json"));
        assert_eq!(config.dark_theme_file, None);
    }

    #[test]
    fn palette_edits_clear_only_their_row_file_and_modes_retain_files() {
        let mut c = Config::default();
        c.set_theme_file(false, String::from("linen.json"));
        c.set_theme_file(true, String::from("harbor.toml"));
        // System and fixed switches never drop the remembered files.
        c.select_theme(ThemeMode::System);
        assert_eq!(c.theme_file(false), Some("linen.json"));
        c.select_theme(ThemeMode::Midnight);
        assert_eq!(c.theme_file(true), Some("harbor.toml"));
        assert_eq!(c.theme_file(false), Some("linen.json"));
        // Picking a built-in clears only its own row's file.
        c.set_palette(ThemeMode::Parchment);
        assert_eq!(c.theme_file(false), None);
        assert_eq!(c.theme_file(true), Some("harbor.toml"));
    }
}
