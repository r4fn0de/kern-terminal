//! The Settings window: a macOS-style sidebar, grouped preference cards, and live search.

use rune::tok::Family;
use rune::{
    Color, El, Key, KeyEvent, PopupItem, PopupMenu, ScrollSpec, Shadow, Spring, TextStyle, Tx, col,
    el, icon, row, text,
};
use rune_kit::{
    Button, ButtonMetrics, ButtonVariant, IconButton, IconButtonMetrics, Kit, SegmentedControl,
    SegmentedMetrics, Switch, SwitchLook, SwitchMetrics, TextInput, glyphs,
};

use crate::State;
use crate::config::theme::color;
use crate::config::{CommandIndicators, Config, CursorShape, TabLayout, ThemeMode};
use crate::ui::icons::{
    bell_icon, command_icon, palette_icon, puzzle_icon, sliders_icon, terminal_icon, text_icon,
};
use crate::ui::terminal::app_icon::badge_surface;

mod themes;

/// The height every push and icon button in Settings shares, so action rows line up.
const ACTION_HEIGHT: f32 = 30.0;

/// The themes/plugins folder opener: a labelled button with the folder glyph.
fn open_folder_button() -> Button {
    Button::new("Open Folder").icon(&glyphs::FOLDER_OPEN)
}

/// The top-level pages in Settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsSection {
    #[default]
    General,
    Appearance,
    Typography,
    Terminal,
    Notifications,
    Shortcuts,
    Plugins,
    Agents,
}

impl SettingsSection {
    const ALL: [Self; 8] = [
        Self::General,
        Self::Appearance,
        Self::Typography,
        Self::Terminal,
        Self::Shortcuts,
        Self::Notifications,
        Self::Plugins,
        Self::Agents,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Appearance => "Appearance",
            Self::Typography => "Typography",
            Self::Terminal => "Terminal",
            Self::Notifications => "Notifications",
            Self::Shortcuts => "Shortcuts",
            Self::Plugins => "Plugins",
            Self::Agents => "Agents",
        }
    }

    fn slug(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Appearance => "appearance",
            Self::Typography => "typography",
            Self::Terminal => "terminal",
            Self::Notifications => "notifications",
            Self::Shortcuts => "shortcuts",
            Self::Plugins => "plugins",
            Self::Agents => "agents",
        }
    }
}

#[derive(Clone, Copy)]
enum ControlKind {
    ConfigPath,
    Shell,
    Theme,
    SolidWindow,
    Opacity,
    TabLayout,
    Sidebar,
    FontFamily,
    FontSize,
    FontWeight,
    LineHeight,
    CursorStyle,
    CursorBlink,
    SmoothScrolling,
    ShellIntegration,
    RestoreSession,
    PersistentSessions,
    CommandIndicators,
    CopyOnSelect,
    ActionNotifications,
    DesktopNotifications,
    ScrollbackBytes,
    ScrollbackLines,
    ScrollbackCompression,
    AgentLaunch,
}

struct RowSpec {
    section: SettingsSection,
    card: &'static str,
    key: &'static str,
    title: &'static str,
    description: &'static str,
    control: ControlKind,
}

const ROWS: &[RowSpec] = &[
    RowSpec {
        section: SettingsSection::General,
        card: "Configuration",
        key: "config-path",
        title: "Config file",
        description: "Where Kern persists your preferences",
        control: ControlKind::ConfigPath,
    },
    RowSpec {
        section: SettingsSection::General,
        card: "Configuration",
        key: "shell",
        title: "Shell",
        description: "The shell new tabs and panes launch",
        control: ControlKind::Shell,
    },
    RowSpec {
        section: SettingsSection::General,
        card: "Configuration",
        key: "restore-session",
        title: "Restore session",
        description: "Reopen your tabs and panes when Kern starts",
        control: ControlKind::RestoreSession,
    },
    RowSpec {
        section: SettingsSection::General,
        card: "Configuration",
        key: "persistent-sessions",
        title: "Persistent sessions",
        description: "Keep new terminals running after quitting Kern",
        control: ControlKind::PersistentSessions,
    },
    RowSpec {
        section: SettingsSection::Appearance,
        card: "Theme",
        key: "theme",
        title: "Color scheme",
        description: "Follow macOS or choose a fixed appearance",
        control: ControlKind::Theme,
    },
    RowSpec {
        section: SettingsSection::Appearance,
        card: "Theme",
        key: "solid-window",
        title: "Solid window",
        description: "Turn off background blur and transparency",
        control: ControlKind::SolidWindow,
    },
    RowSpec {
        section: SettingsSection::Appearance,
        card: "Theme",
        key: "opacity",
        title: "Background opacity",
        description: "Translucency of the terminal surface",
        control: ControlKind::Opacity,
    },
    RowSpec {
        section: SettingsSection::Appearance,
        card: "Layout",
        key: "tab-layout",
        title: "Tab layout",
        description: "Show tabs in a sidebar or a horizontal tab bar",
        control: ControlKind::TabLayout,
    },
    RowSpec {
        section: SettingsSection::Appearance,
        card: "Layout",
        key: "sidebar",
        title: "Sidebar",
        description: "Show the session sidebar",
        control: ControlKind::Sidebar,
    },
    RowSpec {
        section: SettingsSection::Typography,
        card: "Font",
        key: "font-family",
        title: "Font family",
        description: "Monospace family used in all panes",
        control: ControlKind::FontFamily,
    },
    RowSpec {
        section: SettingsSection::Typography,
        card: "Font",
        key: "font-size",
        title: "Font size",
        description: "Base point size before zoom",
        control: ControlKind::FontSize,
    },
    RowSpec {
        section: SettingsSection::Typography,
        card: "Font",
        key: "font-weight",
        title: "Font weight",
        description: "Stroke weight of terminal text",
        control: ControlKind::FontWeight,
    },
    RowSpec {
        section: SettingsSection::Typography,
        card: "Font",
        key: "line-height",
        title: "Line height",
        description: "Vertical rhythm between terminal rows",
        control: ControlKind::LineHeight,
    },
    RowSpec {
        section: SettingsSection::Terminal,
        card: "Cursor",
        key: "cursor-style",
        title: "Cursor style",
        description: "Default caret shape for new and active shells",
        control: ControlKind::CursorStyle,
    },
    RowSpec {
        section: SettingsSection::Terminal,
        card: "Cursor",
        key: "cursor-blink",
        title: "Blink cursor",
        description: "Pulse the cursor while the terminal is focused",
        control: ControlKind::CursorBlink,
    },
    RowSpec {
        section: SettingsSection::Terminal,
        card: "Scrolling & Selection",
        key: "smooth-scrolling",
        title: "Smooth scrolling",
        description: "Line-by-line trackpad glide with momentum",
        control: ControlKind::SmoothScrolling,
    },
    RowSpec {
        section: SettingsSection::Terminal,
        card: "Shell",
        key: "shell-integration",
        title: "Shell integration",
        description: "Track commands and directories in new Zsh, Bash and Fish sessions",
        control: ControlKind::ShellIntegration,
    },
    RowSpec {
        section: SettingsSection::Terminal,
        card: "Shell",
        key: "command-indicators",
        title: "Command indicators",
        description: "Show status marks beside commands",
        control: ControlKind::CommandIndicators,
    },
    RowSpec {
        section: SettingsSection::Terminal,
        card: "Scrolling & Selection",
        key: "copy-on-select",
        title: "Copy on select",
        description: "Copy highlighted text automatically on release",
        control: ControlKind::CopyOnSelect,
    },
    RowSpec {
        section: SettingsSection::Notifications,
        card: "Action Feedback",
        key: "action-notifications",
        title: "Action notifications",
        description: "Show brief toasts for copy, paste, zoom, tabs, and splits",
        control: ControlKind::ActionNotifications,
    },
    RowSpec {
        section: SettingsSection::Notifications,
        card: "Programs",
        key: "desktop-notifications",
        title: "Desktop notifications",
        description: "Notify when background programs finish, fail, or need input",
        control: ControlKind::DesktopNotifications,
    },
    RowSpec {
        section: SettingsSection::Terminal,
        card: "Scrollback",
        key: "scrollback-bytes",
        title: "Memory limit",
        description: "Per pane. Lower limits can discard older output.",
        control: ControlKind::ScrollbackBytes,
    },
    RowSpec {
        section: SettingsSection::Terminal,
        card: "Scrollback",
        key: "scrollback-lines",
        title: "Line limit",
        description: "Approximate number of rows kept per pane",
        control: ControlKind::ScrollbackLines,
    },
    RowSpec {
        section: SettingsSection::Terminal,
        card: "Scrollback",
        key: "scrollback-compression",
        title: "Compress scrollback",
        description: "Reduce memory use when the terminal is idle",
        control: ControlKind::ScrollbackCompression,
    },
    RowSpec {
        section: SettingsSection::Agents,
        card: "Coding agents",
        key: "agent-launch",
        title: "Start agents in",
        description: "Open coding agents in the native chat GUI or their terminal TUI. kern acp <agent> always opens the chat.",
        control: ControlKind::AgentLaunch,
    },
];

fn row_matches(spec: &RowSpec, query: &str, s: &State) -> bool {
    spec.title.to_ascii_lowercase().contains(query)
        || spec.description.to_ascii_lowercase().contains(query)
        || spec.section.title().to_ascii_lowercase().contains(query)
        || spec.card.to_ascii_lowercase().contains(query)
        || (matches!(spec.control, ControlKind::Theme)
            && (std::iter::once(ThemeMode::System)
                .chain(ThemeMode::LIGHT)
                .chain(ThemeMode::DARK)
                .any(|theme| {
                    theme.label().to_ascii_lowercase().contains(query)
                        || theme.as_str().contains(query)
                })
                || "custom themes".contains(query)
                || s.theme_files.themes.iter().any(|(file, theme)| {
                    file.to_ascii_lowercase().contains(query)
                        || theme.name.to_ascii_lowercase().contains(query)
                })))
}

fn section_matches(section: SettingsSection, query: &str, s: &State) -> bool {
    !query.is_empty()
        && ROWS
            .iter()
            .any(|spec| spec.section == section && row_matches(spec, query, s))
}

fn badge(section: SettingsSection, dark: bool) -> El {
    let (fill, ink) = match section {
        SettingsSection::General => (color([90, 98, 112]), Color::WHITE),
        SettingsSection::Appearance => (color([48, 106, 219]), Color::WHITE),
        SettingsSection::Typography => (color([242, 241, 237]), color([20, 20, 22])),
        SettingsSection::Terminal => (color([29, 131, 87]), Color::WHITE),
        SettingsSection::Shortcuts => (color([39, 41, 48]), Color::WHITE),
        SettingsSection::Notifications => (color([245, 168, 48]), color([35, 23, 10])),
        SettingsSection::Plugins => (color([198, 71, 65]), Color::WHITE),
        SettingsSection::Agents => (color([142, 88, 220]), Color::WHITE),
    };
    let light = matches!(
        section,
        SettingsSection::Typography | SettingsSection::Notifications
    );
    badge_surface(
        row().key("badge").size(22.0, 22.0).center().radius(6.5),
        fill,
        false,
        light,
        dark,
    )
    .child(match section {
        SettingsSection::General => sliders_icon(12.5, ink),
        SettingsSection::Appearance => palette_icon(12.5, ink),
        SettingsSection::Typography => text_icon(12.5, ink),
        SettingsSection::Terminal => terminal_icon(12.5, ink),
        SettingsSection::Notifications => bell_icon(12.5, ink),
        SettingsSection::Shortcuts => command_icon(12.5, ink),
        SettingsSection::Plugins => puzzle_icon(12.5, ink),
        SettingsSection::Agents => command_icon(12.5, ink),
    })
    .a11y_hidden()
}

fn nav_row(section: SettingsSection, s: &State, k: &Kit, query: &str, dark: bool) -> El {
    let active = query.is_empty() && s.settings_section == section;
    let matches = section_matches(section, query, s);
    row()
        .key(format!("settings-nav-{}", section.slug()))
        .w_full()
        .h(32.0)
        .px(8.0)
        .radius(7.0)
        .gap(9.0)
        .center_y()
        .fill(if active {
            k.c.surface_base
        } else {
            Color::TRANSPARENT
        })
        .hover(if active { k.c.surface_base } else { k.c.hover })
        .label(section.title())
        .focusable(true)
        .on_press(move |s: &mut State| {
            s.settings_section = section;
            if !s.settings_edit.text.is_empty() {
                s.settings_edit.replace_text("");
                s.settings_query.clear();
            }
        })
        .child(badge(section, dark))
        .child(
            text(section.title())
                .font(TextStyle::new(
                    13.0,
                    if active || matches { 560.0 } else { 430.0 },
                ))
                .color(if active {
                    k.c.text_base
                } else if matches {
                    k.c.text_accent
                } else {
                    k.c.text_muted
                })
                .a11y_hidden(),
        )
}

fn sidebar(s: &State, k: &Kit, dark: bool) -> El {
    let query = s.settings_query.to_ascii_lowercase();
    let search = TextInput::new(&s.settings_edit)
        .label("Search Settings")
        .placeholder("Search Settings")
        .height(28.0)
        .width(None)
        .on_edit(|s: &mut State| &mut s.settings_edit)
        .on_change(|s: &mut State, _tx| {
            s.settings_query = s.settings_edit.text.clone();
        })
        .build(k);

    let nav = |sections: &[SettingsSection]| {
        col().w_full().gap(2.0).children(
            sections
                .iter()
                .map(|section| nav_row(*section, s, k, &query, dark)),
        )
    };

    col()
        .key("settings-sidebar")
        .w(220.0)
        .h_full()
        .child(
            el().key("settings-sidebar-drag")
                .w_full()
                .h(44.0)
                .window_drag()
                .a11y_hidden(),
        )
        .child(
            col()
                .key("settings-sidebar-nav")
                .w_full()
                .grow(1.0)
                .shrink()
                .px(10.0)
                .pb(12.0)
                .gap(6.0)
                .child(search)
                .child(el().h(4.0).a11y_hidden())
                .child(nav(&SettingsSection::ALL[..1]))
                .child(el().h(6.0).a11y_hidden())
                .child(nav(&SettingsSection::ALL[1..3]))
                .child(el().h(6.0).a11y_hidden())
                .child(nav(&SettingsSection::ALL[3..])),
        )
}

fn stepper_value(
    spec: &RowSpec,
    value: String,
    step: f32,
    adjust: fn(&mut Config, f32),
    k: &Kit,
) -> El {
    let button = |increase: bool| {
        let (glyph, verb, delta) = if increase {
            (&glyphs::PLUS, "Increase", step)
        } else {
            (&glyphs::MINUS, "Decrease", -step)
        };
        let label = format!("{verb} {}", spec.title.to_ascii_lowercase());
        IconButton::new(glyph)
            .label(label.clone())
            .press_on_return(true)
            .on_press(move |s: &mut State| s.update_config(|config| adjust(config, delta)))
            .build(k)
            .key(format!(
                "settings-{}-{}",
                spec.key,
                verb.to_ascii_lowercase()
            ))
            .help(label)
    };
    row()
        .gap(6.0)
        .center_y()
        .child(button(false))
        .child(
            row()
                .w(54.0)
                .center()
                .child(text(value).font(k.ty.ui_medium).color(k.c.text_base)),
        )
        .child(button(true))
}

fn switch_control(
    label: impl Into<String>,
    on: bool,
    flip: impl Fn(&mut State) + 'static,
    k: &Kit,
) -> El {
    // Keep the knob white in both positions; adjust only the local track colours.
    let mut k = k.clone();
    let mut sizes = SwitchMetrics::NS_SWITCH;
    sizes.mini = SwitchMetrics {
        track_width: 36.0,
        track_height: 20.0,
        knob_width: 16.0,
        knob_height: 16.0,
        inset: 2.0,
    };
    k.metrics.switch = Some(sizes);
    k.metrics.switch_look = Some(SwitchLook::flat(&k));
    k.c.knob = Color::WHITE;
    k.c.knob_on = k.c.knob;
    let surfaces = [k.c.bg_base, k.c.knob];
    // Leave room for the dark hover overlay against dark cards.
    k.c.layer_04 = rune_kit::legible_on_all(k.c.layer_04, &surfaces, 3.4);
    k.c.bg_accent = rune_kit::legible_on_all(k.c.bg_accent, &surfaces, 3.1);
    k.c.hover = Color::BLACK.alpha(0.045);
    k.c.contrast_hover = k.c.hover;
    k.elevation.switch_off.clear();
    k.elevation.switch_on.clear();
    k.elevation.elements = vec![
        Shadow {
            y: 1.0,
            blur: 2.0,
            color: Color::BLACK.alpha(0.22),
            ..Shadow::default()
        },
        Shadow {
            blur: 0.5,
            color: Color::BLACK.alpha(0.14),
            ..Shadow::default()
        },
    ];
    k.motion.control = Spring::new(0.18, 0.0);
    Switch::new(on)
        .label(label)
        .hide_label()
        .on_toggle(flip)
        .build(&k)
        .min_h(28.0)
}

fn thousands(value: usize) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn bytes_title(value: usize) -> String {
    if value.is_multiple_of(1024 * 1024) {
        format!("{} MiB", value / (1024 * 1024))
    } else {
        format!("{} B", thousands(value))
    }
}

const MIB: usize = 1024 * 1024;
const MIB_PRESETS: [usize; 5] = [16 * MIB, 32 * MIB, 64 * MIB, 128 * MIB, 256 * MIB];
const LINE_PRESETS: [usize; 5] = [10_000, 25_000, 50_000, 100_000, 250_000];

/// A picker button opening a native menu for one scrollback limit, with the current value
/// checked. Custom values from the config file keep their raw display and stay pickable.
fn scrollback_limit_control(
    key: &'static str,
    a11y: &'static str,
    current: Option<usize>,
    presets: &'static [usize],
    title_of: fn(usize) -> String,
    apply: fn(&mut Config, Option<usize>),
    k: &Kit,
) -> El {
    let label = current.map_or_else(|| String::from("Unlimited"), title_of);
    let accessible = format!("{a11y}: {label}");
    Button::new(label)
        .trailing(icon(k.glyph.chevron_down, 13.0).color(k.c.text_muted))
        .on_press(move |_: &mut State, tx: &mut Tx| {
            let mut menu = PopupMenu::new();
            if let Some(value) = current
                && !presets.contains(&value)
            {
                menu = menu.item(PopupItem::new("custom", title_of(value)).checked(true));
            }
            for &value in presets {
                menu = menu.item(
                    PopupItem::new(format!("preset-{value}"), title_of(value))
                        .checked(Some(value) == current),
                );
            }
            menu = menu.item(PopupItem::new("unlimited", "Unlimited").checked(current.is_none()));
            tx.popup_menu(menu, key, move |s: &mut State, picked, _tx| {
                let value = match picked {
                    Some("unlimited") => None,
                    Some("custom") => return,
                    Some(id) => {
                        let Some(value) = presets
                            .iter()
                            .copied()
                            .find(|v| format!("preset-{v}") == id)
                        else {
                            return;
                        };
                        Some(value)
                    }
                    None => return,
                };
                s.update_config(|config| apply(config, value));
            });
        })
        .build(k)
        .key(key)
        .min_w(112.0)
        .label(accessible)
}
/// The width at which a segmented control's labels all read whole: with
/// `Kit::segments_fit_labels` the kit then sizes each segment to its label instead of cutting
/// long ones in narrow windows, where an equal share would not fit the widest label.
fn segmented_width(labels: &[&str], k: &Kit) -> f32 {
    let metrics = SegmentedMetrics::kit(k);
    let font = TextStyle {
        line_height: k.text_size(13.0),
        ..k.ty.ui
    };
    let text: f32 = labels
        .iter()
        .map(|label| rune::text::measure(label, &[], font, None).0)
        .sum();
    let count = labels.len().max(1) as f32;
    text + 2.0 * metrics.padding_x * count + 2.0 * metrics.inset + metrics.gap * (count - 1.0) + 2.0
}

fn control_for(spec: &RowSpec, s: &State, k: &Kit) -> El {
    match spec.control {
        ControlKind::ConfigPath => text("~/.config/kern/config.conf")
            .font(TextStyle::new(11.5, 450.0).family(Family::SystemMono))
            .color(k.c.text_muted),
        ControlKind::Shell => text(s.config.shell())
            .font(TextStyle::new(11.5, 450.0).family(Family::SystemMono))
            .color(k.c.text_muted),
        ControlKind::Theme => {
            let index = match s.config.theme.resolved_dark(None) {
                Some(false) => 1,
                Some(true) => 2,
                None => 0,
            };
            let labels = ["System", "Light", "Dark"];
            let mut fit_k = k.clone();
            fit_k.segments_fit_labels = true;
            let width = segmented_width(&labels, &fit_k);
            SegmentedControl::new(&labels, Some(index))
                .label("Color scheme")
                .width(Some(width))
                .on_pick(|s: &mut State, index, _tx| {
                    s.update_config(|config| {
                        let theme = match index {
                            1 => config.theme_for(false),
                            2 => config.theme_for(true),
                            _ => ThemeMode::System,
                        };
                        config.select_theme(theme);
                    });
                })
                .build(&fit_k)
        }
        ControlKind::SolidWindow => switch_control(
            "Solid window",
            s.config.solid_window,
            |s| s.update_config(|config| config.solid_window = !config.solid_window),
            k,
        )
        .key("solid-window"),
        ControlKind::Opacity if s.config.solid_window => text("100% (solid)")
            .font(TextStyle::new(12.0, 500.0))
            .color(k.c.text_muted),
        ControlKind::Opacity => {
            let opacity = (s.config.opacity * 100.0).round() as i32;
            stepper_value(
                spec,
                format!("{opacity}%"),
                5.0,
                |config, delta| {
                    config.opacity = ((config.opacity * 100.0).round() + delta) / 100.0;
                },
                k,
            )
        }
        ControlKind::TabLayout => {
            let index = match s.config.tab_layout {
                TabLayout::Sidebar => 0,
                TabLayout::Horizontal => 1,
            };
            SegmentedControl::new(&["Sidebar", "Horizontal"], Some(index))
                .label("Tab layout")
                .fit()
                .on_pick(|s: &mut State, index, tx| {
                    let layout = match index {
                        1 => TabLayout::Horizontal,
                        _ => TabLayout::Sidebar,
                    };
                    s.set_tab_layout(layout, tx);
                })
                .build(k)
        }
        ControlKind::AgentLaunch => {
            let index = if s.config.agents_as_chat { 0 } else { 1 };
            SegmentedControl::new(&["Native chat", "Terminal TUI"], Some(index))
                .label("Start agents in")
                .fit()
                .on_pick(|s: &mut State, index, _tx| {
                    s.update_config(|config| config.agents_as_chat = index == 0);
                })
                .build(k)
        }
        ControlKind::RestoreSession => switch_control(
            "Restore session",
            s.config.restore_session,
            |s| s.update_config(|config| config.restore_session = !config.restore_session),
            k,
        )
        .key("restore-session"),
        ControlKind::PersistentSessions => switch_control(
            "Persistent sessions",
            s.config.restore_session && s.config.persistent_sessions,
            |s| {
                s.update_config(|config| {
                    config.persistent_sessions =
                        !(config.restore_session && config.persistent_sessions);
                    // Persistence without restore is pointless for the automatic flow:
                    // turning it on re-enables the workspace save that carries the ids.
                    if config.persistent_sessions {
                        config.restore_session = true;
                    }
                });
            },
            k,
        )
        .key("persistent-sessions"),
        ControlKind::Sidebar => switch_control(
            "Sidebar",
            s.config.sidebar,
            |s| s.update_config(|config| config.sidebar = !config.sidebar),
            k,
        ),
        ControlKind::FontFamily => {
            let index = match s.config.font.as_deref() {
                Some("SF Mono") => 1,
                Some("Menlo") => 2,
                Some("JetBrains Mono") => 3,
                _ => 0,
            };
            let labels = ["System", "SF Mono", "Menlo", "JetBrains"];
            let mut fit_k = k.clone();
            fit_k.segments_fit_labels = true;
            let width = segmented_width(&labels, &fit_k);
            SegmentedControl::new(&labels, Some(index))
                .label("Font family")
                .width(Some(width))
                .on_pick(|s: &mut State, index, _tx| {
                    let font = match index {
                        1 => Some(String::from("SF Mono")),
                        2 => Some(String::from("Menlo")),
                        3 => Some(String::from("JetBrains Mono")),
                        _ => None,
                    };
                    s.update_config(|config| config.font = font);
                })
                .build(&fit_k)
        }
        ControlKind::FontSize => {
            let size = s.config.font_size.round() as i32;
            stepper_value(
                spec,
                format!("{size} pt"),
                1.0,
                |config, delta| config.font_size = config.font_size.round() + delta,
                k,
            )
        }
        ControlKind::FontWeight => {
            let index = match s.config.font_weight.round() as i32 {
                300 => 0,
                500 => 2,
                600 => 3,
                700 => 4,
                _ => 1,
            };
            let labels = ["Light", "Regular", "Medium", "Semibold", "Bold"];
            let mut fit_k = k.clone();
            fit_k.segments_fit_labels = true;
            let width = segmented_width(&labels, &fit_k);
            SegmentedControl::new(&labels, Some(index))
                .label("Font weight")
                .width(Some(width))
                .on_pick(|s: &mut State, index, _tx| {
                    let weight = match index {
                        0 => 300.0,
                        2 => 500.0,
                        3 => 600.0,
                        4 => 700.0,
                        _ => 400.0,
                    };
                    s.update_config(|config| config.font_weight = weight);
                })
                .build(&fit_k)
        }
        ControlKind::LineHeight => {
            let value = format!("{:.2}×", s.config.line_height);
            stepper_value(
                spec,
                value,
                5.0,
                |config, delta| {
                    config.line_height = ((config.line_height * 100.0).round() + delta) / 100.0;
                },
                k,
            )
        }
        ControlKind::CursorStyle => {
            let index = match s.config.cursor_style {
                CursorShape::Block => 0,
                CursorShape::Bar => 1,
                CursorShape::Underline => 2,
            };
            SegmentedControl::new(&["Block", "Bar", "Underline"], Some(index))
                .label("Cursor style")
                .fit()
                .on_pick(|s: &mut State, index, _tx| {
                    let style = match index {
                        1 => CursorShape::Bar,
                        2 => CursorShape::Underline,
                        _ => CursorShape::Block,
                    };
                    s.update_config(|config| config.cursor_style = style);
                })
                .build(k)
        }
        ControlKind::CursorBlink => switch_control(
            "Blink cursor",
            s.config.cursor_blink,
            |s| s.update_config(|config| config.cursor_blink = !config.cursor_blink),
            k,
        ),
        ControlKind::SmoothScrolling => switch_control(
            "Smooth scrolling",
            s.config.smooth_scrolling,
            |s| s.update_config(|config| config.smooth_scrolling = !config.smooth_scrolling),
            k,
        ),
        ControlKind::ShellIntegration => switch_control(
            "Shell integration",
            s.config.shell_integration,
            |s| s.update_config(|config| config.shell_integration = !config.shell_integration),
            k,
        ),
        ControlKind::CommandIndicators => {
            let index = match s.config.command_indicators {
                CommandIndicators::Always => 0,
                CommandIndicators::ErrorsOnly => 1,
                CommandIndicators::Never => 2,
            };
            SegmentedControl::new(&["Always", "Errors only", "Never"], Some(index))
                .label("Command indicators")
                .fit()
                .on_pick(|s: &mut State, index, _tx| {
                    s.update_config(|config| {
                        config.command_indicators = match index {
                            0 => CommandIndicators::Always,
                            2 => CommandIndicators::Never,
                            _ => CommandIndicators::ErrorsOnly,
                        };
                    });
                })
                .build(k)
        }
        ControlKind::CopyOnSelect => switch_control(
            "Copy on select",
            s.config.copy_on_select,
            |s| s.update_config(|config| config.copy_on_select = !config.copy_on_select),
            k,
        ),
        ControlKind::ActionNotifications => switch_control(
            "Action notifications",
            s.config.action_notices,
            |s| s.update_config(|config| config.action_notices = !config.action_notices),
            k,
        ),
        ControlKind::DesktopNotifications => switch_control(
            "Desktop notifications",
            s.config.notifications,
            |s| s.update_config(|config| config.notifications = !config.notifications),
            k,
        ),
        ControlKind::ScrollbackBytes => scrollback_limit_control(
            "scrollback-bytes",
            "Scrollback memory limit",
            s.config.scrollback_limit_bytes,
            &MIB_PRESETS,
            bytes_title,
            |config, value| config.scrollback_limit_bytes = value,
            k,
        ),
        ControlKind::ScrollbackLines => scrollback_limit_control(
            "scrollback-lines",
            "Scrollback line limit",
            s.config.scrollback_limit_lines,
            &LINE_PRESETS,
            thousands,
            |config, value| config.scrollback_limit_lines = value,
            k,
        ),
        ControlKind::ScrollbackCompression => switch_control(
            "Compress scrollback",
            s.config.scrollback_compression,
            |s| {
                s.update_config(|config| {
                    config.scrollback_compression = !config.scrollback_compression;
                });
            },
            k,
        )
        .key("scrollback-compression"),
    }
}

fn setting_row(spec: &RowSpec, s: &State, k: &Kit) -> El {
    if matches!(spec.control, ControlKind::Theme) {
        return col()
            .key("settings-row-theme")
            .w_full()
            .px(14.0)
            .py(10.0)
            .gap(10.0)
            .child(
                row()
                    .key("settings-theme-header")
                    .w_full()
                    .center_y()
                    .child(
                        col().grow(1.0).child(
                            text(spec.title)
                                .font(TextStyle::new(13.0, 500.0))
                                .color(k.c.text_base),
                        ),
                    )
                    .child(control_for(spec, s, k)),
            )
            .child(themes::galleries(s, k));
    }
    let labels = col()
        .gap(2.0)
        .child(
            text(spec.title)
                .font(TextStyle::new(13.0, 500.0))
                .color(k.c.text_base)
                .wrap()
                .w_full(),
        )
        .child(
            text(spec.description)
                .font(TextStyle::new(11.5, 400.0).lh(15.0))
                .color(k.c.text_muted)
                .wrap()
                .w_full(),
        );
    let layout = if matches!(
        spec.control,
        ControlKind::FontFamily | ControlKind::FontWeight
    ) {
        col().gap(8.0).child(labels.w_full())
    } else {
        row()
            .gap(14.0)
            .center_y()
            .child(labels.grow(1.0).shrink().min_w(0.0))
    };
    layout
        .key(format!("settings-row-{}", spec.key))
        .w_full()
        .min_h(52.0)
        .px(14.0)
        .py(10.0)
        .child(control_for(spec, s, k))
}

fn card(key: &str, title: &str, rows: Vec<El>, k: &Kit) -> El {
    let mut inner = col()
        .key(format!("{key}-card"))
        .w_full()
        .fill(k.c.bg_base)
        .radius(10.0)
        .border(1.0, k.c.border_base)
        .clip_rounded(10.0);
    let count = rows.len();
    for (index, row_el) in rows.into_iter().enumerate() {
        if index > 0 {
            inner = inner.child(
                el().key(format!("{key}-divider-{index}"))
                    .w_full()
                    .h(1.0)
                    .fill(k.c.border_muted)
                    .a11y_hidden(),
            );
        }
        inner = inner.child(row_el);
    }
    if count == 0 {
        inner = inner.child(el().h(1.0).a11y_hidden());
    }
    col()
        .key(format!("settings-card-{key}"))
        .w_full()
        .gap(6.0)
        .child(
            text(title.to_string())
                .font(TextStyle::new(12.0, 600.0))
                .color(k.c.text_muted)
                .ml(4.0),
        )
        .child(inner)
}

fn specs_card(
    key: &str,
    title: &str,
    section: SettingsSection,
    card_title: &str,
    s: &State,
    k: &Kit,
) -> El {
    let rows = ROWS
        .iter()
        .filter(|spec| spec.section == section && spec.card == card_title)
        .map(|spec| setting_row(spec, s, k))
        .collect();
    card(key, title, rows, k)
}

fn general_content(s: &State, k: &Kit) -> Vec<El> {
    let summary = card(
        "general-summary",
        "Application",
        vec![
            row()
                .key("settings-row-app-summary")
                .w_full()
                .min_h(58.0)
                .px(14.0)
                .py(10.0)
                .gap(14.0)
                .center_y()
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(2.0)
                        .child(
                            text("Kern Terminal")
                                .font(TextStyle::new(13.0, 600.0))
                                .color(k.c.text_base),
                        )
                        .child(
                            text("GPU-accelerated native terminal · Rune + libghostty-vt")
                                .font(TextStyle::new(11.5, 400.0).lh(15.0))
                                .color(k.c.text_muted)
                                .wrap()
                                .w_full(),
                        ),
                )
                .child(
                    Button::new("Reset defaults")
                        .on_press(|s: &mut State, _tx: &mut rune::Tx| {
                            s.reset_config();
                        })
                        .build(k)
                        .key("settings-reset-defaults"),
                ),
        ],
        k,
    );
    vec![
        summary,
        specs_card(
            "general-configuration",
            "Configuration",
            SettingsSection::General,
            "Configuration",
            s,
            k,
        ),
    ]
}

fn typography_content(s: &State, k: &Kit) -> Vec<El> {
    let preview = card(
        "font-preview",
        "Preview",
        vec![
            col()
                .key("settings-font-preview")
                .w_full()
                .padding(14.0)
                .child(
                    text("➜  kern-terminal git:(main) ✗")
                        .font(crate::font(s))
                        .color(k.c.text_base),
                ),
        ],
        k,
    );
    vec![
        specs_card(
            "typography-font",
            "Font",
            SettingsSection::Typography,
            "Font",
            s,
            k,
        ),
        preview,
    ]
}

fn keycap(keys: &str, k: &Kit) -> El {
    row()
        .key("keycap")
        .h(22.0)
        .px(7.0)
        .center()
        .radius(5.0)
        .fill(k.c.layer_02)
        .border(1.0, k.c.border_base)
        .child(
            text(keys.to_string())
                .font(TextStyle::new(11.0, 550.0).family(Family::SystemMono))
                .color(k.c.text_base),
        )
        .a11y_hidden()
}

fn shortcut_row(key: &str, action: &str, keys: &str, k: &Kit) -> El {
    row()
        .key(format!("shortcut-{key}"))
        .w_full()
        .min_h(34.0)
        .px(14.0)
        .py(7.0)
        .center_y()
        .gap(12.0)
        .child(
            col().grow(1.0).child(
                text(action.to_string())
                    .font(TextStyle::new(12.5, 450.0))
                    .color(k.c.text_base),
            ),
        )
        .child(keycap(keys, k))
}

fn shortcut_card(key: &str, title: &str, rows: Vec<El>, k: &Kit) -> El {
    card(key, title, rows, k)
}

fn shortcuts_content(k: &Kit) -> Vec<El> {
    vec![
        shortcut_card(
            "shortcuts-tabs",
            "Tabs & Panes",
            vec![
                shortcut_row("new-tab", "New tab", "⌘T", k),
                shortcut_row("split-pane", "Split right / below", "⌘D / ⌘⇧D", k),
                shortcut_row("focus-pane", "Focus pane", "⌘⌥← / → / ↑ / ↓", k),
                shortcut_row("resize-pane", "Resize pane", "⌘⌃← / → / ↑ / ↓", k),
                shortcut_row("zoom-pane", "Zoom pane", "⌘⇧Enter", k),
                shortcut_row("balance-pane", "Balance panes", "⌘⌥=", k),
                shortcut_row("close-pane", "Close pane", "⌘W", k),
                shortcut_row("switch-tab", "Switch tab", "⌘⇧[ / ⌘⇧]", k),
                shortcut_row("jump-tab", "Jump to tab", "⌘1–9", k),
                shortcut_row("toggle-sidebar", "Toggle sidebar", "⌘B", k),
                shortcut_row("toggle-tab-layout", "Switch tab layout", "⌘⇧B", k),
                shortcut_row("rename-session", "Rename session", "⌘R", k),
            ],
            k,
        ),
        shortcut_card(
            "shortcuts-editing",
            "Editing & Clipboard",
            vec![
                shortcut_row("copy", "Copy / Interrupt", "⌘C", k),
                shortcut_row("paste", "Paste", "⌘V", k),
                shortcut_row("select-all", "Select all", "⌘A", k),
                shortcut_row("clear", "Clear terminal", "⌘K", k),
                shortcut_row("word-jump", "Previous / next word", "⌥← / ⌥→", k),
                shortcut_row("delete-word", "Delete word", "⌥⌫", k),
                shortcut_row("line-edges", "Start / end of line", "⌘← / ⌘→", k),
                shortcut_row("clear-line", "Clear line", "⌘⌫", k),
            ],
            k,
        ),
        shortcut_card(
            "shortcuts-navigation",
            "Navigation & Search",
            vec![
                shortcut_row("find", "Find in scrollback", "⌘F", k),
                shortcut_row("jump-command", "Previous / next command", "⌘↑ / ⌘↓", k),
                shortcut_row("zoom", "Zoom", "⌘+ / ⌘- / ⌘0", k),
                shortcut_row("settings", "Open Settings", "⌘,", k),
            ],
            k,
        ),
    ]
}

// ---------------------------------------------------------------------------
// Plugins

fn plugin_pill(label: &str, fill: rune::Color, ink: rune::Color, key: String) -> El {
    row()
        .key(key)
        .h(17.0)
        .px(6.0)
        .center()
        .radius(8.5)
        .fill(fill)
        .child(
            text(label.to_string())
                .font(TextStyle::new(10.0, 580.0))
                .color(ink),
        )
        .a11y_hidden()
}

fn plugin_status_pill(status: &crate::plugins::PluginStatus, k: &Kit, key: String) -> El {
    use crate::plugins::PluginStatus;
    let (fill, ink) = match status {
        PluginStatus::Active => (k.c.success.bg, k.c.success.fg),
        PluginStatus::Disabled => (k.c.layer_03, k.c.text_muted),
        PluginStatus::PendingApproval => (k.c.warning.bg, k.c.warning.fg),
        PluginStatus::Error(_) | PluginStatus::Faulted(_) => (k.c.danger.bg, k.c.danger.fg),
    };
    plugin_pill(&status.label(), fill, ink, key)
}

fn plugin_row_label(title: &str, detail: &str, k: &Kit) -> El {
    col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(1.0)
        .child(
            text(title.to_string())
                .font(TextStyle::new(12.5, 500.0))
                .color(k.c.text_base),
        )
        .child(
            text(detail.to_string())
                .font(TextStyle::new(11.0, 400.0).lh(15.0))
                .color(k.c.text_muted)
                .wrap()
                .w_full(),
        )
}

fn toggle_plugin_details(id: String) -> impl Fn(&mut State) + 'static {
    move |s: &mut State| {
        if s.plugin_expanded.as_deref() == Some(id.as_str()) {
            s.plugin_expanded = None;
        } else {
            s.plugin_expanded = Some(id.clone());
        }
    }
}

fn plugin_permission_row(
    plugin: &str,
    perm: crate::plugins::Permission,
    granted: bool,
    k: &Kit,
) -> El {
    let plugin = plugin.to_string();
    let mut label = row().grow(1.0).gap(6.0).center_y().child(
        text(perm.to_string())
            .font(TextStyle::new(12.0, 480.0))
            .color(k.c.text_base),
    );
    if perm.is_sensitive() {
        label = label.child(
            text("Sensitive")
                .font(TextStyle::new(10.0, 500.0))
                .color(k.c.text_faint),
        );
    }
    row()
        .key(format!("plugin-perm-{plugin}-{perm}"))
        .w_full()
        .min_h(28.0)
        .center_y()
        .gap(10.0)
        .child(label)
        .child(switch_control(
            format!("{perm} permission"),
            granted,
            move |s: &mut State| {
                if granted {
                    s.plugins.deny_permission(&plugin, perm);
                } else {
                    s.plugins.approve_permission(&plugin, perm);
                }
            },
            k,
        ))
}

fn plugin_card(info: &crate::plugins::PluginInfo, s: &State, k: &Kit) -> El {
    let id = info.id.clone();
    let key = format!("plugin-{}", info.id);
    let enabled = !matches!(info.status, crate::plugins::PluginStatus::Disabled);
    let expanded = s.plugin_expanded.as_deref() == Some(info.id.as_str());
    let description = if info.description.is_empty() {
        info.id.clone()
    } else {
        info.description.clone()
    };

    let mut title_line = row().gap(6.0).center_y().child(
        text(info.name.clone())
            .font(TextStyle::new(13.0, 600.0))
            .color(k.c.text_base),
    );
    if !info.version.is_empty() {
        title_line = title_line.child(
            text(format!("v{}", info.version))
                .font(TextStyle::new(11.0, 450.0))
                .color(k.c.text_muted),
        );
    }
    title_line = title_line.child(plugin_status_pill(&info.status, k, format!("{key}-status")));

    let header = row()
        .key(format!("{key}-row"))
        .w_full()
        .px(12.0)
        .gap(10.0)
        .center_y()
        .hover(k.c.hover)
        .child(
            col()
                .w(28.0)
                .h(28.0)
                .center()
                .radius(7.0)
                .fill(k.c.layer_02)
                .child(puzzle_icon(14.0, k.c.text_muted)),
        )
        .child(
            col()
                .key(format!("{key}-header"))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .py(10.0)
                .role("button")
                .label(format!("Toggle {} details", info.name))
                .on_press(toggle_plugin_details(id.clone()))
                .child(title_line)
                .child(
                    text(description)
                        .font(TextStyle::new(11.5, 400.0))
                        .color(k.c.text_muted)
                        .truncate(),
                ),
        )
        .child({
            let id_switch = id.clone();
            switch_control(
                format!("Enable {}", info.name),
                enabled,
                move |s: &mut State| {
                    s.plugins.set_enabled(&id_switch, !enabled);
                },
                k,
            )
        })
        .child(
            row()
                .key(format!("{key}-chevron"))
                .w(22.0)
                .h(22.0)
                .center()
                .radius(5.0)
                .role("button")
                .label(if expanded {
                    format!("Collapse {}", info.name)
                } else {
                    format!("Expand {}", info.name)
                })
                .on_press(toggle_plugin_details(id.clone()))
                .child(
                    icon(
                        if expanded {
                            &glyphs::CHEVRON_DOWN
                        } else {
                            &glyphs::CARET_RIGHT
                        },
                        11.0,
                    )
                    .color(k.c.text_muted),
                ),
        );

    let mut block = col()
        .key(format!("settings-plugin-{}", info.id))
        .w_full()
        .child(header);

    if !expanded {
        return block;
    }

    let mut details = col()
        .key(format!("{key}-details"))
        .w_full()
        .pb(12.0)
        .pl(50.0)
        .pr(12.0)
        .gap(10.0);

    // Meta line: version, source, author, install path.
    let mut bits = Vec::new();
    if !info.version.is_empty() {
        bits.push(format!("v{}", info.version));
    }
    bits.push(if info.is_git {
        String::from("Git")
    } else {
        String::from("Local")
    });
    if !info.author.is_empty() {
        bits.push(info.author.clone());
    }
    bits.push(if info.single_file {
        String::from("single-file script")
    } else {
        info.dir.clone()
    });
    details = details.child(
        text(bits.join(" · "))
            .font(TextStyle::new(11.0, 420.0))
            .color(k.c.text_faint)
            .truncate(),
    );

    // Actions: Reload / Update / Remove.
    let mut actions = row()
        .key(format!("{key}-actions"))
        .gap(6.0)
        .center_y()
        .child({
            let id_reload = id.clone();
            Button::new("Reload")
                .on_press(move |s: &mut State| {
                    s.plugins.reload_plugin(&id_reload);
                })
                .build(k)
        });
    if info.is_git {
        let id_update = id.clone();
        actions = actions.child(
            Button::new("Update")
                .on_press(move |s: &mut State| {
                    s.plugins.update_git_async(&id_update);
                    s.plugin_install_status = Some(String::from("Updating…"));
                })
                .build(k),
        );
    }
    actions = actions
        .child(el().grow(1.0).min_w(0.0).a11y_hidden())
        .child({
            let id_remove = id.clone();
            Button::new("Remove")
                .variant(ButtonVariant::Danger)
                .on_press(move |s: &mut State| {
                    s.plugins.remove(&id_remove);
                })
                .build(k)
        });
    details = details.child(actions);

    // Permissions: everything the plugin asked for or holds, in stable order.
    let shown: Vec<crate::plugins::Permission> = crate::plugins::Permission::ALL
        .iter()
        .copied()
        .filter(|perm| {
            info.requested.contains(perm)
                || info.granted.contains(perm)
                || info.denied.contains(perm)
        })
        .collect();
    if shown.is_empty() {
        details = details.child(
            row()
                .key(format!("{key}-perms-none"))
                .w_full()
                .min_h(24.0)
                .center_y()
                .child(
                    text("No extra permissions requested")
                        .font(TextStyle::new(11.0, 420.0))
                        .color(k.c.text_muted),
                ),
        );
    } else {
        details = details.child(
            text("Permissions")
                .font(TextStyle::new(11.0, 550.0))
                .color(k.c.text_muted),
        );
        for perm in shown {
            let granted = info.granted.contains(&perm) && !info.denied.contains(&perm);
            details = details.child(plugin_permission_row(&info.id, perm, granted, k));
        }
    }

    // Logs toggle + entries.
    let logs_open = s.plugin_expanded_logs.contains(&info.id);
    let log_count = s.plugins.logs(&info.id).len();
    details = details.child({
        let id_logs = id.clone();
        row()
            .key(format!("{key}-logs-toggle"))
            .w_full()
            .min_h(26.0)
            .gap(6.0)
            .center_y()
            .hover(k.c.hover)
            .role("button")
            .label("Toggle plugin logs")
            .on_press(move |s: &mut State| {
                if logs_open {
                    s.plugin_expanded_logs.remove(&id_logs);
                } else {
                    s.plugin_expanded_logs.insert(id_logs.clone());
                }
            })
            .child(
                icon(
                    if logs_open {
                        &glyphs::CHEVRON_DOWN
                    } else {
                        &glyphs::CARET_RIGHT
                    },
                    10.0,
                )
                .color(k.c.text_muted),
            )
            .child(
                text("Logs")
                    .font(TextStyle::new(12.0, 500.0))
                    .color(k.c.text_base),
            )
            .child(
                text(format!("{log_count}"))
                    .font(TextStyle::new(10.5, 450.0))
                    .color(k.c.text_muted),
            )
    });
    if logs_open {
        let entries = s.plugins.logs(&info.id);
        let mut logs_col = col().key(format!("{key}-logs")).w_full().gap(3.0);
        if entries.is_empty() {
            logs_col = logs_col.child(
                text("No log entries yet")
                    .font(TextStyle::new(11.0, 420.0))
                    .color(k.c.text_muted),
            );
        } else {
            for entry in entries.iter().rev().take(30) {
                let (tag, ink) = match entry.level {
                    crate::plugins::LogLevel::Info => ("info", k.c.text_muted),
                    crate::plugins::LogLevel::Warn => ("warn", k.c.warning.fg),
                    crate::plugins::LogLevel::Error => ("error", k.c.danger.fg),
                };
                let age = crate::ui::chrome::sidebar::format_age(entry.at.elapsed());
                logs_col = logs_col.child(
                    text(format!("[{tag}] {age} · {}", entry.message))
                        .font(TextStyle::new(10.5, 440.0).family(Family::SystemMono))
                        .color(ink)
                        .wrap()
                        .w_full(),
                );
            }
        }
        details = details.child(logs_col);
    }

    // Last error line for faulted/errored plugins.
    if let crate::plugins::PluginStatus::Error(message)
    | crate::plugins::PluginStatus::Faulted(message) = &info.status
    {
        details = details.child(
            row().key(format!("{key}-error")).w_full().child(
                text(message.clone())
                    .font(TextStyle::new(10.5, 440.0).family(Family::SystemMono))
                    .color(k.c.danger.fg)
                    .wrap()
                    .w_full(),
            ),
        );
    }

    block = block.child(details);
    block
}

fn plugins_content(s: &State, k: &Kit) -> Vec<El> {
    // Install from Git.
    let install_row = row()
        .key("plugins-install-row")
        .w_full()
        .min_h(52.0)
        .px(14.0)
        .py(10.0)
        .gap(10.0)
        .center_y()
        .child(
            TextInput::new(&s.plugin_git_url_edit)
                .label("Repository URL")
                .placeholder("owner/repo or https://…")
                .height(ACTION_HEIGHT)
                .width(None)
                .on_edit(|s: &mut State| &mut s.plugin_git_url_edit)
                .build(k)
                .key("plugins-git-input")
                .grow(1.0)
                .min_w(0.0),
        )
        .child(
            Button::new("Install")
                .variant(ButtonVariant::Contrast)
                .on_press(|s: &mut State, tx: &mut rune::Tx| {
                    let input = s.plugin_git_url_edit.text.clone();
                    match s.plugins.install_git_async(input.trim()) {
                        Ok(()) => {
                            s.plugin_install_status = Some(format!("Installing {input}…"));
                        }
                        Err(err) => {
                            s.plugin_install_status = Some(format!("Cannot install: {err}"));
                            s.notify_error("Invalid repository", tx);
                        }
                    }
                })
                .build(k),
        );
    let mut install_rows = vec![install_row];
    let status_line = s.plugin_install_status.clone().or_else(|| {
        s.plugins
            .last_install
            .as_ref()
            .map(|(plugin, error)| match error {
                Some(err) => format!("{plugin}: {err}"),
                None => format!("{plugin} installed"),
            })
    });
    if let Some(line) = status_line {
        install_rows.push(
            row()
                .key("plugins-install-status")
                .w_full()
                .min_h(28.0)
                .px(14.0)
                .pb(6.0)
                .child(
                    text(line)
                        .font(TextStyle::new(11.0, 440.0))
                        .color(k.c.text_muted)
                        .wrap()
                        .w_full(),
                ),
        );
    }
    let install_card = card("plugins-install", "Install from Git", install_rows, k);

    // Controls.
    let controls = card(
        "plugins-controls",
        "Plugin Controls",
        vec![
            row()
                .key("plugins-controls-actions")
                .w_full()
                .min_h(44.0)
                .px(14.0)
                .py(8.0)
                .gap(8.0)
                .center_y()
                .child(plugin_row_label(
                    "Plugin folder",
                    "~/.config/kern/plugins",
                    k,
                ))
                .child(
                    Button::new("Reload All")
                        .on_press(|s: &mut State, _tx: &mut rune::Tx| {
                            s.plugins.reload_all();
                        })
                        .build(k),
                )
                .child(
                    open_folder_button()
                        .on_press(|_s: &mut State| {
                            if let Some(dir) = crate::plugins::manifest::plugins_dir() {
                                // The folder is created on first use: revealing a missing
                                // one would only make the file manager complain.
                                let _ = crate::platform::fsutil::ensure_private_dir(&dir);
                                crate::platform::open_path(&dir.to_string_lossy());
                            }
                        })
                        .build(k)
                        .key("settings-plugins-open-folder")
                        .label("Open Folder for plugins"),
                ),
            row()
                .key("plugins-controls-enabled")
                .w_full()
                .min_h(40.0)
                .px(14.0)
                .center_y()
                .child(plugin_row_label(
                    "Enable plugins",
                    "Run Lua plugins from the plugins folder",
                    k,
                ))
                .child(switch_control(
                    "Enable plugins",
                    s.config.plugins_enabled,
                    |s: &mut State| {
                        let enabled = !s.config.plugins_enabled;
                        s.update_config(move |config| config.plugins_enabled = enabled);
                    },
                    k,
                )),
            row()
                .key("plugins-controls-hot-reload")
                .w_full()
                .min_h(40.0)
                .px(14.0)
                .center_y()
                .child(plugin_row_label(
                    "Auto-reload on save",
                    "Watch the plugins folder and reload on change",
                    k,
                ))
                .child(switch_control(
                    "Auto-reload on save",
                    s.config.plugin_hot_reload,
                    |s: &mut State| {
                        let on = !s.config.plugin_hot_reload;
                        s.update_config(move |config| config.plugin_hot_reload = on);
                        if on {
                            s.plugins.start_watcher();
                        } else {
                            s.plugins.stop_watcher();
                        }
                    },
                    k,
                )),
        ],
        k,
    );

    let mut out = vec![install_card, controls];

    // Installed plugins: one compact row each, details expanded on demand.
    let infos = s.plugins.plugin_infos();
    if infos.is_empty() {
        out.push(card(
            "plugins-empty",
            "Installed",
            vec![
                col()
                    .key("plugins-empty-state")
                    .w_full()
                    .px(14.0)
                    .py(16.0)
                    .gap(4.0)
                    .child(
                        text("No plugins installed yet")
                            .font(TextStyle::new(12.5, 550.0))
                            .color(k.c.text_base),
                    )
                    .child(
                        text("Drop a .lua file or a plugin folder into ~/.config/kern/plugins/ — or install one from Git above.")
                            .font(TextStyle::new(11.5, 400.0).lh(15.0))
                            .color(k.c.text_muted)
                            .wrap()
                            .w_full(),
                    ),
            ],
            k,
        ));
    } else {
        let rows: Vec<El> = infos.iter().map(|info| plugin_card(info, s, k)).collect();
        out.push(card("plugins-installed", "Installed", rows, k));
    }
    out
}

fn section_content(s: &State, k: &Kit) -> Vec<El> {
    match s.settings_section {
        SettingsSection::General => general_content(s, k),
        SettingsSection::Appearance => vec![
            specs_card(
                "appearance-theme",
                "Theme",
                SettingsSection::Appearance,
                "Theme",
                s,
                k,
            ),
            specs_card(
                "appearance-layout",
                "Layout",
                SettingsSection::Appearance,
                "Layout",
                s,
                k,
            ),
        ],
        SettingsSection::Typography => typography_content(s, k),
        SettingsSection::Terminal => vec![
            specs_card(
                "terminal-cursor",
                "Cursor",
                SettingsSection::Terminal,
                "Cursor",
                s,
                k,
            ),
            specs_card(
                "terminal-scrolling",
                "Scrolling & Selection",
                SettingsSection::Terminal,
                "Scrolling & Selection",
                s,
                k,
            ),
            specs_card(
                "terminal-shell",
                "Shell",
                SettingsSection::Terminal,
                "Shell",
                s,
                k,
            ),
            specs_card(
                "terminal-scrollback",
                "Scrollback",
                SettingsSection::Terminal,
                "Scrollback",
                s,
                k,
            ),
        ],
        SettingsSection::Notifications => vec![specs_card(
            "notifications-actions",
            "Action Feedback",
            SettingsSection::Notifications,
            "Action Feedback",
            s,
            k,
        )],
        SettingsSection::Shortcuts => shortcuts_content(k),
        SettingsSection::Plugins => plugins_content(s, k),
        SettingsSection::Agents => vec![specs_card(
            "agents-launch",
            "Coding agents",
            SettingsSection::Agents,
            "Coding agents",
            s,
            k,
        )],
    }
}

fn search_content(s: &State, k: &Kit, query: &str) -> Vec<El> {
    let matches: Vec<&RowSpec> = ROWS
        .iter()
        .filter(|spec| row_matches(spec, query, s))
        .collect();
    if matches.is_empty() {
        return vec![
            col()
                .key("settings-no-results")
                .w_full()
                .pt(70.0)
                .center()
                .gap(6.0)
                .child(
                    text("No matching settings")
                        .font(TextStyle::new(15.0, 560.0))
                        .color(k.c.text_base),
                )
                .child(
                    text("Try a different search term.")
                        .font(TextStyle::new(12.0, 400.0))
                        .color(k.c.text_muted),
                ),
        ];
    }

    let mut cards = Vec::new();
    let mut start = 0;
    while start < matches.len() {
        let first = matches[start];
        let mut end = start + 1;
        while end < matches.len()
            && matches[end].section == first.section
            && matches[end].card == first.card
        {
            end += 1;
        }
        let rows = matches[start..end]
            .iter()
            .map(|spec| setting_row(spec, s, k))
            .collect();
        let key = format!(
            "search-{}-{}",
            first.section.slug(),
            first.card.to_ascii_lowercase().replace(' ', "-")
        );
        let title = format!("{} — {}", first.section.title(), first.card);
        cards.push(card(&key, &title, rows, k));
        start = end;
    }
    cards
}

fn content_body(s: &State, k: &Kit) -> El {
    let query = s.settings_query.trim().to_ascii_lowercase();
    let children = if query.is_empty() {
        section_content(s, k)
    } else {
        search_content(s, k, &query)
    };
    col()
        .key("settings-scroll")
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .px(20.0)
        .pt(16.0)
        .child(col().w_full().gap(16.0).pb(20.0).children(children))
}

fn content_pane(s: &State, k: &Kit) -> El {
    let title = if s.settings_query.trim().is_empty() {
        s.settings_section.title()
    } else {
        "Search Results"
    };
    col()
        .key("settings-content")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .fill(k.c.page)
        .child(
            row()
                .key("settings-header")
                .w_full()
                .h(48.0)
                .px(20.0)
                .center_y()
                .border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_muted)
                .window_drag()
                .child(
                    text(title)
                        .font(TextStyle::new(16.0, 600.0))
                        .color(k.c.text_base),
                )
                .child(el().grow(1.0).window_drag().a11y_hidden()),
        )
        .child(content_body(s, k))
}

fn on_settings_close(s: &mut State, _tx: &mut Tx) {
    s.settings_window = None;
    s.theme_files_watch = None;
}

/// Keys the Settings window owns after its focused controls had their chance.
pub(crate) fn on_settings_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.is_command(',') || ev.is_command('w') {
        tx.close_window();
        return true;
    }
    if matches!(ev.key, Key::Escape) {
        if !s.settings_query.is_empty() {
            s.settings_edit.replace_text("");
            s.settings_query.clear();
        } else {
            tx.close_window();
        }
        return true;
    }
    false
}

fn settings_poll(s: &mut State, _t: f64, _tx: &mut Tx) -> bool {
    if s.settings_query == s.settings_edit.text {
        return false;
    }
    s.settings_query = s.settings_edit.text.clone();
    true
}

/// The shared secondary native window Settings lives in.
pub fn window_spec(solid_window: bool) -> rune::SharedWindowSpec<State> {
    rune::SharedWindowSpec::new("settings", "Settings", (760.0, 520.0), window_view)
        .min_size((640.0, 440.0))
        .centered()
        .options(rune::WindowOptions::default().transparent(!solid_window))
        .titlebar(rune::Titlebar::new(44.0).traffic_lights(16.0, 16.0))
        .poll(settings_poll)
        .on_key_capture(on_settings_key)
        .on_key(on_settings_key)
        .on_close(on_settings_close)
}

/// The native Settings window: sidebar navigation beside grouped preference cards.
pub fn window_view(s: &State, cx: &mut rune::Cx<State>) -> El {
    // The main window alone records the OS appearance; this secondary view only reads it.
    let system_dark = cx.system_dark();
    let dark = s.effective_dark(system_dark);
    let (mut k, pal) = crate::config::theme::app_style(dark, s.terminal_theme(dark).as_ref());
    let mut buttons = ButtonMetrics::kit(&k);
    buttons.regular = ButtonMetrics {
        height: ACTION_HEIGHT,
        padding_x: 12.0,
        radius: 7.0,
        icon: 16.0,
    };
    k.metrics.button = Some(buttons);
    let mut icons = IconButtonMetrics::kit(&k);
    icons.regular = IconButtonMetrics {
        size: ACTION_HEIGHT,
        radius: 7.0,
        icon: 18.0,
    };
    k.metrics.icon_button = Some(icons);
    let solid = s.config.solid_window || cx.system_reduced_transparency();
    let root = row()
        .key("settings-window")
        .w_full()
        .h_full()
        .child(sidebar(s, &k, dark))
        .child(
            el().key("settings-sidebar-divider")
                .w(1.0)
                .h_full()
                .fill(k.c.border_base)
                .a11y_hidden(),
        )
        .child(content_pane(s, &k));
    crate::config::theme::window_surface(root, pal.sidebar_bg, solid)
}
