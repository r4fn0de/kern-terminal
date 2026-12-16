use rune::Color;
use rune_kit::{AnsiPalette, Kit};

use crate::screen::RowStyle;

pub(crate) fn color(c: [u8; 3]) -> Color {
    Color {
        r: rune::color::srgb_decode(c[0] as f32 / 255.0),
        g: rune::color::srgb_decode(c[1] as f32 / 255.0),
        b: rune::color::srgb_decode(c[2] as f32 / 255.0),
        a: 1.0,
    }
}

pub(crate) fn color_to_srgb_u8(c: Color) -> [u8; 3] {
    let channel = |v: f32| (rune::color::srgb_encode(v.clamp(0.0, 1.0)) * 255.0).round() as u8;
    [channel(c.r), channel(c.g), channel(c.b)]
}

/// The terminal palette for a kit, with muted bright black held to terminal-text contrast.
pub(crate) fn terminal_palette(k: &Kit) -> AnsiPalette {
    let mut palette = AnsiPalette::from_kit(k);
    palette.colors[8] = rune_kit::legible_on_all(palette.colors[8], &[palette.default_bg], 4.5);
    palette
}

pub(crate) fn terminal_theme_bytes(dark: bool) -> ([u8; 3], [u8; 3], [u8; 3], [[u8; 3]; 16]) {
    let k = Kit::neutral(dark);
    let palette = terminal_palette(&k);
    let ansi = palette.colors.map(color_to_srgb_u8);
    (
        color_to_srgb_u8(palette.default_fg),
        color_to_srgb_u8(palette.default_bg),
        color_to_srgb_u8(palette.default_fg),
        ansi,
    )
}

pub(crate) fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    Color {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: 1.0,
    }
}

/// The terminal palette entries the view adds to the cells' own colors.
#[derive(Clone, Copy)]
pub(crate) struct Colors {
    pub(crate) fg: Color,
    pub(crate) bg: Color,
    pub(crate) sel: Color,
    pub(crate) hit: Color,
    pub(crate) hit_current: Color,
}

pub(crate) fn terminal_colors(k: &Kit) -> Colors {
    let palette = terminal_palette(k);
    let dark = k.dark;
    let bg = palette.default_bg;
    Colors {
        fg: palette.default_fg,
        bg,
        sel: mix(bg, k.c.bg_accent, if dark { 0.34 } else { 0.22 }),
        hit: mix(bg, k.c.warning.fg, if dark { 0.28 } else { 0.20 }),
        hit_current: mix(bg, k.c.warning.fg, if dark { 0.50 } else { 0.40 }),
    }
}

/// Resolves a cell's terminal style, then applies the view's selection, search and cursor.
pub(crate) fn cell_colors(
    st: RowStyle,
    c: Colors,
    selected: bool,
    search_hit: Option<bool>,
    block_cursor: bool,
    cursor_color: Color,
) -> (Color, Option<Color>) {
    let mut fg = st.fg.map(color).unwrap_or(c.fg);
    let mut bg = st.bg.map(color);
    if st.inverse {
        let normal_fg = fg;
        fg = bg.unwrap_or(c.bg);
        bg = Some(normal_fg);
    }
    if st.faint {
        fg = mix(fg, bg.unwrap_or(c.bg), 0.45);
    }
    if st.invisible {
        fg = bg.unwrap_or(c.bg);
    }
    if selected {
        bg = Some(c.sel);
    }
    if let Some(current) = search_hit {
        bg = Some(if current { c.hit_current } else { c.hit });
    }
    if block_cursor {
        fg = c.bg;
        bg = Some(cursor_color);
    }
    (fg, bg)
}

pub(crate) fn color_bits(c: Color) -> [u32; 4] {
    [c.r.to_bits(), c.g.to_bits(), c.b.to_bits(), c.a.to_bits()]
}

pub(crate) fn colors_bits(c: Colors) -> [[u32; 4]; 5] {
    [
        color_bits(c.fg),
        color_bits(c.bg),
        color_bits(c.sel),
        color_bits(c.hit),
        color_bits(c.hit_current),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Session;

    fn contrast_ratio(a: Color, b: Color) -> f32 {
        let (a, b) = (a.luminance(), b.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn terminal_theme_meets_wcag_contrast_in_light_and_dark() {
        for dark in [false, true] {
            let k = Kit::neutral(dark);
            let colors = terminal_colors(&k);
            let bg = colors.bg;
            let fg = colors.fg;
            let (_, _, cursor_bytes, ansi) = terminal_theme_bytes(dark);
            let cursor = color(cursor_bytes);
            let mut ratios = vec![
                ("fg/bg".to_string(), contrast_ratio(fg, bg)),
                ("cursor/bg".to_string(), contrast_ratio(cursor, bg)),
                ("fg/sel".to_string(), contrast_ratio(fg, colors.sel)),
                ("fg/hit".to_string(), contrast_ratio(fg, colors.hit)),
            ];
            for (index, ansi_color) in ansi.iter().enumerate() {
                ratios.push((
                    format!("ansi{index}/bg"),
                    contrast_ratio(color(*ansi_color), bg),
                ));
            }
            eprintln!(
                "theme {}: {}",
                if dark { "dark" } else { "light" },
                ratios
                    .iter()
                    .map(|(name, ratio)| format!("{name}={ratio:.2}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            );
            assert!(
                contrast_ratio(fg, bg) >= 7.0,
                "fg/bg {}",
                contrast_ratio(fg, bg)
            );
            assert!(contrast_ratio(cursor, bg) >= 7.0);
            assert!(contrast_ratio(fg, colors.sel) >= 4.5);
            assert!(contrast_ratio(fg, colors.hit) >= 4.5);
            for index in (1..=6).chain(8..=14) {
                let ratio = contrast_ratio(color(ansi[index]), bg);
                assert!(
                    ratio >= 4.5,
                    "ansi {index} contrast {ratio:.2} in dark={dark}"
                );
            }
        }
    }

    #[test]
    fn session_apply_theme_updates_cursor_and_ansi_palette() {
        let dark = false;
        let (fg, bg, cursor, ansi) = terminal_theme_bytes(dark);
        let mut session = Session::new(80, 24).unwrap();
        session.apply_theme(dark, fg, bg, cursor, ansi);
        session.feed(b"\x1b[32mX");
        let screen = session.snapshot();
        assert_eq!(screen.cursor_color, cursor);
        assert_eq!(screen.default_fg, fg);
        assert_eq!(screen.default_bg, bg);
        assert_ne!(cursor, [240, 240, 240]);
        let green = screen.lines[0]
            .runs
            .iter()
            .find_map(|run| run.style.fg)
            .expect("green ANSI foreground");
        assert_eq!(green, ansi[2]);
    }

    #[test]
    fn inverse_resolves_default_and_explicit_colors() {
        let colors = Colors {
            fg: Color {
                r: 0.8,
                g: 0.8,
                b: 0.8,
                a: 1.0,
            },
            bg: Color {
                r: 0.1,
                g: 0.1,
                b: 0.1,
                a: 1.0,
            },
            sel: Color::WHITE,
            hit: Color::WHITE,
            hit_current: Color::WHITE,
        };
        let inverse = RowStyle {
            inverse: true,
            ..RowStyle::default()
        };
        let (fg, bg) = cell_colors(inverse, colors, false, None, false, Color::WHITE);
        assert_eq!(fg, colors.bg);
        assert_eq!(bg, Some(colors.fg));

        let red = [200, 10, 20];
        let inverse_red = RowStyle {
            fg: Some(red),
            inverse: true,
            ..RowStyle::default()
        };
        let (fg, bg) = cell_colors(inverse_red, colors, false, None, false, Color::WHITE);
        assert_eq!(fg, colors.bg);
        assert_eq!(bg, Some(color(red)));
    }
}
