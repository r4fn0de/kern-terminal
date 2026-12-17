//! The Settings window: a macOS-style sidebar, grouped preference cards, and live search.

use rune::tok::Family;
use rune::{
    Color, El, Key, KeyEvent, ScrollSpec, SystemMaterial, TextStyle, Tx, col, el, row, text,
};
use rune_kit::{Button, ControlSize, Kit, SegmentedControl, Switch, TextInput};

use crate::State;
use crate::config::{Config, CursorShape, ThemeMode};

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
}

impl SettingsSection {
    const ALL: [Self; 6] = [
        Self::General,
        Self::Appearance,
        Self::Typography,
        Self::Terminal,
        Self::Shortcuts,
        Self::Notifications,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Appearance => "Appearance",
            Self::Typography => "Typography",
            Self::Terminal => "Terminal",
            Self::Notifications => "Notifications",
            Self::Shortcuts => "Shortcuts",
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
        }
    }

    fn badge(self) -> &'static str {
        match self {
            Self::General => "⚙",
            Self::Appearance => "◐",
            Self::Typography => "Aa",
            Self::Terminal => ">_",
            Self::Notifications => "●",
            Self::Shortcuts => "⌘",
        }
    }
}

#[derive(Clone, Copy)]
enum ControlKind {
    ConfigPath,
    Shell,
    Theme,
    Opacity,
    Sidebar,
    FontFamily,
    FontSize,
    FontWeight,
    LineHeight,
    CursorStyle,
    CursorBlink,
    SmoothScrolling,
    CopyOnSelect,
    ActionNotifications,
    DesktopNotifications,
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
        section: SettingsSection::Appearance,
        card: "Theme",
        key: "theme",
        title: "Color scheme",
        description: "Follow macOS appearance or force Light / Dark",
        control: ControlKind::Theme,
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
];

fn row_matches(spec: &RowSpec, query: &str) -> bool {
    spec.title.to_ascii_lowercase().contains(query)
        || spec.description.to_ascii_lowercase().contains(query)
        || spec.section.title().to_ascii_lowercase().contains(query)
        || spec.card.to_ascii_lowercase().contains(query)
}

fn section_matches(section: SettingsSection, query: &str) -> bool {
    !query.is_empty()
        && ROWS
            .iter()
            .any(|spec| spec.section == section && row_matches(spec, query))
}

fn badge(section: SettingsSection, k: &Kit) -> El {
    let (fill, ink) = match section {
        SettingsSection::General | SettingsSection::Shortcuts => (k.c.layer_03, k.c.text_base),
        SettingsSection::Appearance => (k.c.info.bg, k.c.info.fg),
        SettingsSection::Typography => (k.c.bg_accent, k.c.submit_fg),
        SettingsSection::Terminal => (k.c.success.bg, k.c.success.fg),
        SettingsSection::Notifications => (k.c.warning.bg, k.c.warning.fg),
    };
    let size = if matches!(
        section,
        SettingsSection::Typography | SettingsSection::Terminal
    ) {
        9.5
    } else {
        11.0
    };
    row()
        .key("badge")
        .size(22.0, 22.0)
        .center()
        .radius(6.0)
        .fill(fill)
        .child(
            text(section.badge())
                .font(TextStyle::new(size, 650.0).family(Family::SystemMono))
                .color(ink),
        )
        .a11y_hidden()
}

fn nav_row(section: SettingsSection, s: &State, k: &Kit, query: &str) -> El {
    let active = query.is_empty() && s.settings_section == section;
    let matches = section_matches(section, query);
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
        .child(badge(section, k))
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
                .map(|section| nav_row(*section, s, k, &query)),
        )
    };

    col()
        .key("settings-sidebar")
        .w(220.0)
        .h_full()
        .fill(k.c.bg_base.alpha(if dark { 0.45 } else { 0.55 }))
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

fn stepper_value(value: String, minus: El, plus: El, k: &Kit) -> El {
    row()
        .gap(6.0)
        .center_y()
        .child(minus)
        .child(
            row().w(54.0).center().child(
                text(value)
                    .font(TextStyle::new(12.0, 500.0))
                    .color(k.c.text_base),
            ),
        )
        .child(plus)
}

fn step_button(label: &'static str, delta: f32, adjust: fn(&mut Config, f32), k: &Kit) -> El {
    Button::new(label)
        .control_size(ControlSize::Mini)
        .on_press(move |s: &mut State| {
            s.update_config(|config| adjust(config, delta));
        })
        .build(k)
}

fn switch_control(
    label: &'static str,
    on: bool,
    flip: impl Fn(&mut State) + 'static,
    k: &Kit,
) -> El {
    Switch::new(on)
        .label(label)
        .hide_label()
        .on_toggle(move |s: &mut State| flip(s))
        .build(k)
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
            let index = match s.config.theme {
                ThemeMode::System => 0,
                ThemeMode::Light => 1,
                ThemeMode::Dark => 2,
            };
            SegmentedControl::new(&["System", "Light", "Dark"], Some(index))
                .label("Color scheme")
                .fit()
                .on_pick(|s: &mut State, index, _tx| {
                    let theme = match index {
                        1 => ThemeMode::Light,
                        2 => ThemeMode::Dark,
                        _ => ThemeMode::System,
                    };
                    s.update_config(|config| config.theme = theme);
                })
                .build(k)
        }
        ControlKind::Opacity => {
            let opacity = (s.config.opacity * 100.0).round() as i32;
            stepper_value(
                format!("{opacity}%"),
                step_button(
                    "−",
                    -5.0,
                    |config, delta| {
                        config.opacity = ((config.opacity * 100.0).round() + delta) / 100.0;
                    },
                    k,
                ),
                step_button(
                    "+",
                    5.0,
                    |config, delta| {
                        config.opacity = ((config.opacity * 100.0).round() + delta) / 100.0;
                    },
                    k,
                ),
                k,
            )
        }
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
            SegmentedControl::new(&["System", "SF Mono", "Menlo", "JetBrains"], Some(index))
                .label("Font family")
                .fit()
                .on_pick(|s: &mut State, index, _tx| {
                    let font = match index {
                        1 => Some(String::from("SF Mono")),
                        2 => Some(String::from("Menlo")),
                        3 => Some(String::from("JetBrains Mono")),
                        _ => None,
                    };
                    s.update_config(|config| config.font = font);
                })
                .build(k)
        }
        ControlKind::FontSize => {
            let size = s.config.font_size.round() as i32;
            stepper_value(
                format!("{size} pt"),
                step_button(
                    "−",
                    -1.0,
                    |config, delta| config.font_size = config.font_size.round() + delta,
                    k,
                ),
                step_button(
                    "+",
                    1.0,
                    |config, delta| config.font_size = config.font_size.round() + delta,
                    k,
                ),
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
            SegmentedControl::new(
                &["Light", "Regular", "Medium", "Semibold", "Bold"],
                Some(index),
            )
            .label("Font weight")
            .fit()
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
            .build(k)
        }
        ControlKind::LineHeight => {
            let value = format!("{:.2}×", s.config.line_height);
            stepper_value(
                value,
                step_button(
                    "−",
                    -5.0,
                    |config, delta| {
                        config.line_height = ((config.line_height * 100.0).round() + delta) / 100.0;
                    },
                    k,
                ),
                step_button(
                    "+",
                    5.0,
                    |config, delta| {
                        config.line_height = ((config.line_height * 100.0).round() + delta) / 100.0;
                    },
                    k,
                ),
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
    }
}

fn setting_row(spec: &RowSpec, s: &State, k: &Kit) -> El {
    row()
        .key(format!("settings-row-{}", spec.key))
        .w_full()
        .min_h(52.0)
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
                    text(spec.title)
                        .font(TextStyle::new(13.0, 500.0))
                        .color(k.c.text_base),
                )
                .child(
                    text(spec.description)
                        .font(TextStyle::new(11.5, 400.0).lh(15.0))
                        .color(k.c.text_muted)
                        .wrap()
                        .w_full(),
                ),
        )
        .child(control_for(spec, s, k))
}

fn card(key: &str, title: &str, rows: Vec<El>, k: &Kit) -> El {
    let mut inner = col()
        .key(format!("{key}-card"))
        .w_full()
        .fill(k.c.bg_base)
        .radius(10.0)
        .border(1.0, k.c.border_base);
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
                                .color(k.c.text_muted),
                        ),
                )
                .child(
                    Button::new("Reset defaults")
                        .control_size(ControlSize::Mini)
                        .on_press(|s: &mut State, tx: &mut rune::Tx| {
                            s.reset_config();
                            s.notify_action("Defaults restored", tx);
                        })
                        .build(k),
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
                shortcut_row("split-pane", "Split pane", "⌘D", k),
                shortcut_row("close-pane", "Close pane", "⌘W", k),
                shortcut_row("switch-tab", "Switch tab", "⌘⇧[ / ⌘⇧]", k),
                shortcut_row("jump-tab", "Jump to tab", "⌘1–9", k),
                shortcut_row("toggle-sidebar", "Toggle sidebar", "⌘B", k),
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
                shortcut_row("zoom", "Zoom", "⌘+ / ⌘- / ⌘0", k),
                shortcut_row("settings", "Open Settings", "⌘,", k),
            ],
            k,
        ),
    ]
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
    }
}

fn search_content(s: &State, k: &Kit, query: &str) -> Vec<El> {
    let matches: Vec<&RowSpec> = ROWS
        .iter()
        .filter(|spec| row_matches(spec, query))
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
        .pb(20.0)
        .gap(16.0)
        .children(children)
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
        .fill(k.c.page.alpha(0.96))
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
pub fn window_spec() -> rune::SharedWindowSpec<State> {
    rune::SharedWindowSpec::new("settings", "Settings", (760.0, 520.0), window_view)
        .min_size((640.0, 440.0))
        .centered()
        .options(rune::WindowOptions::default().transparent(true))
        .titlebar(rune::Titlebar::new(44.0).traffic_lights(16.0, 16.0))
        .poll(settings_poll)
        .on_key_capture(on_settings_key)
        .on_key(on_settings_key)
        .on_close(on_settings_close)
}

/// The native Settings window: sidebar navigation beside grouped preference cards.
pub fn window_view(s: &State, cx: &mut rune::Cx<State>) -> El {
    let system_dark = cx.system_dark();
    s.system_dark.set(Some(system_dark));
    let dark = s.effective_dark(system_dark);
    s.observed_dark.set(Some(dark));
    let k = Kit::neutral(dark);
    row()
        .key("settings-window")
        .w_full()
        .h_full()
        .system_material(SystemMaterial::Sidebar)
        .fill(k.c.page.alpha(if dark { 0.86 } else { 0.90 }))
        .child(sidebar(s, &k, dark))
        .child(
            el().key("settings-sidebar-divider")
                .w(1.0)
                .h_full()
                .fill(k.c.border_base)
                .a11y_hidden(),
        )
        .child(content_pane(s, &k))
}
