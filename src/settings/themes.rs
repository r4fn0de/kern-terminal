use rune::tok::Family;
use rune::{Color, El, TextStyle, Tx, col, el, row, text};
use rune_kit::Kit;

use crate::State;
use crate::config::ThemeMode;
use crate::theme::{
    builtin_theme, color, terminal_colors_with_custom, terminal_theme_bytes_with_custom,
};

fn theme_paint(mode: ThemeMode) -> ([u8; 3], [u8; 3], [u8; 3], [[u8; 3]; 16], Color) {
    let dark = mode.resolved_dark(None) == Some(true);
    let custom = builtin_theme(mode);
    let (fg, bg, cursor, ansi) = terminal_theme_bytes_with_custom(dark, custom.as_ref());
    let kit = Kit::neutral(dark);
    let colors = terminal_colors_with_custom(&kit, dark, custom.as_ref());
    (fg, bg, cursor, ansi, colors.sel)
}

fn preview(mode: ThemeMode) -> El {
    let (fg, bg, cursor, ansi, selection) = theme_paint(mode);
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
    for index in 0..8 {
        tile = tile.child(
            el().key(format!("ansi-{index}"))
                .absolute(8.0 + index as f32 * 11.0, 47.0)
                .size(15.5, 15.5)
                .radius(7.75)
                .fill(color(ansi[index]))
                .border(1.3, color(bg))
                .a11y_hidden(),
        );
    }
    tile
}

fn tile(mode: ThemeMode, selected: bool, k: &Kit) -> El {
    let key = format!("settings-theme-{}", mode.as_str());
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
                .label(format!("{} theme", mode.label()))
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
                    s.update_config(|config| config.select_theme(mode));
                    tx.scroll_into_view(press_key.clone());
                })
                .child(preview(mode)),
        )
        .child(
            row().w_full().center().child(
                text(mode.label())
                    .font(TextStyle::new(11.0, if selected { 600.0 } else { 450.0 }))
                    .color(caption_color),
            ),
        )
}

fn group_heading(label: &'static str, k: &Kit) -> El {
    text(label)
        .font(TextStyle::new(10.5, 560.0))
        .color(k.c.text_muted)
}

fn strip(row_key: &'static str, modes: &[ThemeMode], remembered: ThemeMode, k: &Kit) -> El {
    let default = tile(modes[0], modes[0] == remembered, k);
    let builtins = modes[1..]
        .iter()
        .map(|mode| tile(*mode, *mode == remembered, k))
        .collect::<Vec<_>>();
    let content = row()
        .gap(10.0)
        .center_y()
        .child(
            col()
                .w(120.0)
                .gap(3.0)
                .child(group_heading("Default", k))
                .child(default),
        )
        .child(
            el().key(format!("{row_key}-divider"))
                .w(1.0)
                .h(96.0)
                .fill(k.c.border_muted)
                .a11y_hidden(),
        )
        .child(
            col()
                .gap(3.0)
                .child(group_heading("Built-in", k))
                .child(row().gap(10.0).children(builtins)),
        );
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

pub(crate) fn galleries(s: &State, k: &Kit) -> El {
    col()
        .key("settings-theme-galleries")
        .w_full()
        .gap(10.0)
        .child(section(
            !k.dark,
            "Light Mode",
            strip(
                "settings-themes-light",
                &ThemeMode::LIGHT,
                s.config.theme_for(false),
                k,
            ),
            k,
        ))
        .child(section(
            k.dark,
            "Dark Mode",
            strip(
                "settings-themes-dark",
                &ThemeMode::DARK,
                s.config.theme_for(true),
                k,
            ),
            k,
        ))
}
