use rune::tok::Family;
use rune::{Color, El, TextStyle, Tx, col, el, row, text};
use rune_kit::Kit;

use crate::State;
use crate::config::ThemeMode;
use crate::config::theme::{
    CustomTheme, builtin_theme, color, terminal_colors_with_custom,
    terminal_theme_bytes_with_custom,
};

/// The preview swatch both built-in and custom file tiles share: text on the terminal
/// background, a selection sample, the cursor accent and eight ANSI dots.
fn preview(dark: bool, custom: Option<&CustomTheme>) -> El {
    let (fg, bg, cursor, ansi) = terminal_theme_bytes_with_custom(dark, custom);
    let selection = terminal_colors_with_custom(&Kit::neutral(dark), dark, custom).sel;
    let cursor = if cursor == fg { ansi[4] } else { cursor };
    let mut tile = el()
        .key("preview")
        .size(112.0, 68.0)
        .radius(12.0)
        .clip_rounded(12.0)
        .fill(color(bg))
        .border(1.0, Color::BLACK.alpha(0.12))
        .child(
            text("Aa")
                .absolute(10.0, 5.0)
                .font(TextStyle::new(19.0, 560.0))
                .color(color(fg))
                .a11y_hidden(),
        )
        .child(
            row()
                .key("shell-chip")
                .absolute(45.0, 9.0)
                .size(34.0, 21.0)
                .center()
                .radius(6.0)
                .fill(selection)
                .child(
                    text("~/")
                        .font(TextStyle::new(11.0, 650.0).family(Family::SystemMono))
                        .color(color(fg))
                        .a11y_hidden(),
                )
                .a11y_hidden(),
        )
        .child(
            el().key("cursor")
                .absolute(84.0, 9.0)
                .size(12.0, 22.0)
                .radius(4.0)
                .fill(color(cursor))
                .a11y_hidden(),
        );
    for (index, entry) in ansi.iter().enumerate().take(8) {
        tile = tile.child(
            el().key(format!("ansi-{index}"))
                .absolute(8.0 + index as f32 * 11.0, 47.0)
                .size(15.5, 15.5)
                .radius(7.75)
                .fill(color(*entry))
                .border(1.3, color(bg))
                .a11y_hidden(),
        );
    }
    tile
}

/// One selectable palette card: a radio with the preview, a focus ring and a caption.
fn tile(
    key: String,
    caption: &str,
    a11y_label: String,
    selected: bool,
    preview: El,
    k: &Kit,
    select: impl Fn(&mut crate::config::Config) + 'static,
) -> El {
    let press_key = key.clone();
    let caption_color = if selected {
        k.c.text_base
    } else {
        k.c.text_muted
    };
    col()
        .key(format!("{key}-tile"))
        .w(120.0)
        .gap(3.0)
        .child(
            el().key(key)
                .role("radio")
                .label(a11y_label)
                .checked(selected)
                .focusable(true)
                .size(120.0, 76.0)
                .center()
                .radius(16.0)
                .border(
                    2.0,
                    if selected {
                        k.c.border_focus
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .focus_ring(2.0, 2.0, k.c.border_focus)
                .focus_ring_radius(16.0)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.update_config(|config| select(config));
                    tx.scroll_into_view(press_key.clone());
                })
                .child(preview),
        )
        .child(
            row().w_full().center().child(
                text(caption)
                    .font(TextStyle::new(11.0, if selected { 600.0 } else { 450.0 }))
                    .color(caption_color)
                    .truncate()
                    .help_when_truncated(caption.to_string()),
            ),
        )
}

fn group_heading(label: &'static str, k: &Kit) -> El {
    text(label)
        .font(TextStyle::new(10.5, 560.0))
        .color(k.c.text_muted)
}

fn divider(row_key: &str, k: &Kit) -> El {
    el().key(format!("{row_key}-divider"))
        .w(1.0)
        .h(96.0)
        .fill(k.c.border_muted)
        .a11y_hidden()
}

/// One horizontally scrolling row of palette cards for a single brightness: the native
/// default, any matching custom theme files, then the named built-ins.
fn strip(
    row_key: &'static str,
    dark: bool,
    modes: &[ThemeMode],
    remembered: ThemeMode,
    files: Vec<(&String, &CustomTheme)>,
    selected_file: Option<&str>,
    k: &Kit,
) -> El {
    let selected_builtin = if selected_file.is_some() {
        None
    } else {
        Some(remembered)
    };
    let default_mode = modes[0];
    let default = tile(
        format!("settings-theme-{}", default_mode.as_str()),
        default_mode.label(),
        format!("{} theme", default_mode.label()),
        selected_builtin == Some(default_mode),
        preview(dark, builtin_theme(default_mode).as_ref()),
        k,
        move |config| config.set_palette(default_mode),
    );
    let mut sections = vec![
        col()
            .w(120.0)
            .gap(3.0)
            .child(group_heading("Default", k))
            .child(default),
    ];
    if !files.is_empty() {
        let custom = files
            .iter()
            .map(|(filename, theme)| {
                tile(
                    format!("settings-theme-file-{filename}"),
                    &theme.name,
                    format!("{} theme from {filename}", theme.name),
                    selected_file == Some(filename.as_str()),
                    preview(dark, Some(theme)),
                    k,
                    {
                        let filename = (*filename).clone();
                        move |config| config.set_theme_file(dark, filename.clone())
                    },
                )
            })
            .collect::<Vec<_>>();
        sections.push(divider(&format!("{row_key}-custom"), k));
        sections.push(
            col()
                .gap(3.0)
                .child(group_heading("Custom", k))
                .child(row().gap(10.0).children(custom)),
        );
    }
    let builtins = modes[1..]
        .iter()
        .map(|mode| {
            tile(
                format!("settings-theme-{}", mode.as_str()),
                mode.label(),
                format!("{} theme", mode.label()),
                selected_builtin == Some(*mode),
                preview(dark, builtin_theme(*mode).as_ref()),
                k,
                {
                    let mode = *mode;
                    move |config| config.set_palette(mode)
                },
            )
        })
        .collect::<Vec<_>>();
    sections.push(divider(row_key, k));
    sections.push(
        col()
            .gap(3.0)
            .child(group_heading("Built-in", k))
            .child(row().gap(10.0).children(builtins)),
    );
    let content = row().gap(10.0).center_y().children(sections);
    col()
        .key(row_key)
        .w_full()
        .min_w(0.0)
        .h(114.0)
        .scroll_x()
        .scroll_x_wheel(true)
        .scroll_edge_fade(12.0)
        .child(content)
}

fn section(active: bool, title: &'static str, strip_el: El, k: &Kit) -> El {
    col()
        .key(format!(
            "settings-theme-section-{}",
            title.replace(' ', "-").to_ascii_lowercase()
        ))
        .w_full()
        .gap(5.0)
        .child(
            row()
                .gap(4.0)
                .center_y()
                .child(
                    text(title)
                        .font(TextStyle::new(12.0, 650.0))
                        .color(k.c.text_base),
                )
                .children(if active {
                    vec![
                        text("— Active")
                            .font(TextStyle::new(11.5, 450.0))
                            .color(k.c.text_muted),
                    ]
                } else {
                    Vec::new()
                }),
        )
        .child(strip_el)
}

/// Theme installation hint and any file problems reported by the catalog.
fn custom_footer(s: &State, k: &Kit) -> El {
    let mut problems: Vec<String> = s.theme_files.errors.clone();
    for (dark, brightness) in [(false, "light"), (true, "dark")] {
        let Some(file) = s.config.theme_file(dark) else {
            continue;
        };
        if s.theme_files.selected(&s.config, dark).is_some() {
            continue;
        }
        if let Some(theme) = s.theme_files.themes.get(file) {
            problems.push(format!(
                "{file} is a {} theme and cannot be used for {brightness} mode.",
                if theme.dark { "dark" } else { "light" }
            ));
        } else if !problems.iter().any(|err| err.starts_with(file)) {
            problems.push(format!("{file} is missing or invalid."));
        }
    }
    let mut footer = col()
        .key("settings-theme-custom-footer")
        .w_full()
        .gap(6.0)
        .pt(4.0)
        .child(
            row()
                .w_full()
                .gap(14.0)
                .center_y()
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(2.0)
                        .child(
                            text("Custom themes")
                                .font(k.ty.ui_medium)
                                .color(k.c.text_base),
                        )
                        .child(
                            text("Add .toml or .json files to the themes folder.")
                                .font(TextStyle::new(11.5, 400.0).lh(15.0))
                                .color(k.c.text_muted)
                                .wrap()
                                .w_full(),
                        ),
                )
                .child(
                    super::open_folder_button()
                        .on_press(|s: &mut State| {
                            if let Some(dir) = crate::config::theme_files::directory() {
                                if !dir.exists()
                                    && let Err(err) =
                                        crate::platform::fsutil::ensure_private_dir(&dir)
                                {
                                    s.theme_files.errors =
                                        vec![format!("Cannot create the themes folder: {err}")];
                                    return;
                                }
                                if dir.is_dir() {
                                    crate::platform::open_path(&dir.to_string_lossy());
                                }
                            }
                        })
                        .build(k)
                        .key("settings-themes-open-folder")
                        .label("Open Folder for custom themes"),
                ),
        );
    for problem in problems {
        footer = footer.child(
            text(problem)
                .font(TextStyle::new(11.5, 450.0).lh(15.0))
                .color(k.c.danger.fg)
                .wrap()
                .w_full(),
        );
    }
    footer
}

pub(crate) fn galleries(s: &State, k: &Kit) -> El {
    let files_for = |dark: bool| {
        s.theme_files
            .themes
            .iter()
            .filter(|(_, theme)| theme.dark == dark)
            .collect::<Vec<_>>()
    };
    let valid_file = |dark: bool| {
        s.config
            .theme_file(dark)
            .filter(|_| s.theme_files.selected(&s.config, dark).is_some())
    };
    col()
        .key("settings-theme-galleries")
        .w_full()
        .gap(10.0)
        .child(section(
            !k.dark,
            "Light Mode",
            strip(
                "settings-themes-light",
                false,
                &ThemeMode::LIGHT,
                s.config.theme_for(false),
                files_for(false),
                valid_file(false),
                k,
            ),
            k,
        ))
        .child(section(
            k.dark,
            "Dark Mode",
            strip(
                "settings-themes-dark",
                true,
                &ThemeMode::DARK,
                s.config.theme_for(true),
                files_for(true),
                valid_file(true),
                k,
            ),
            k,
        ))
        .child(custom_footer(s, k))
}
