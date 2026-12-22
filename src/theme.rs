use rune::{Color, El, Shadow};
use rune_kit::{AnsiPalette, Kit, PaletteFocus, PaletteSeed};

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

pub(crate) fn contrast_ratio(a: Color, b: Color) -> f32 {
    let (a, b) = (a.luminance(), b.luminance());
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Perceptual mix in OKLab so tinted surfaces keep a palette's warmth without going muddy.
fn tone(a: Color, b: Color, amount: f32) -> Color {
    let a = a.to_oklab();
    let b = b.to_oklab();
    Color::from_oklab(std::array::from_fn(|i| a[i] + (b[i] - a[i]) * amount))
}

/// The window backdrop: on macOS a native material replaces the fill of its own element, so
/// the material sits on a static underlay while the content above carries the theme tint.
/// Solid windows skip the material entirely and paint opaque.
pub(crate) fn window_surface(content: El, tint: Color, solid: bool) -> El {
    let base = rune::el().w_full().h_full().fill(tint.alpha(1.0));
    let base = if solid {
        base
    } else {
        base.system_material(rune::SystemMaterial::Sidebar)
    };
    base.child(
        content
            .w_full()
            .h_full()
            .fill(if solid { tint.alpha(1.0) } else { tint }),
    )
}

#[derive(Clone, Copy)]
pub(crate) struct ChromePalette {
    pub(crate) sidebar_bg: Color,
    pub(crate) card_bg: Color,
    pub(crate) card_border: Color,
    pub(crate) row_selected: Color,
    pub(crate) row_selected_hover: Color,
    pub(crate) row_selected_border: Color,
    pub(crate) row_hover: Color,
    pub(crate) row_press: Color,
    pub(crate) divider: Color,
    pub(crate) text: Color,
    pub(crate) text_muted: Color,
    pub(crate) text_faint: Color,
    pub(crate) attention: Color,
    pub(crate) danger: Color,
}

impl ChromePalette {
    /// Falls back to the neutral scheme when a full-surface TUI forces the opposite brightness.
    pub(crate) fn for_header(self, dark: bool, header_dark: bool) -> Self {
        if dark == header_dark {
            self
        } else {
            chrome_palette(header_dark)
        }
    }
}

pub(crate) fn chrome_palette(dark: bool) -> ChromePalette {
    if dark {
        ChromePalette {
            sidebar_bg: color([20, 20, 24]).alpha(0.86),
            card_bg: color([35, 35, 40]),
            card_border: Color::WHITE.alpha(0.06),
            row_selected: color([44, 44, 50]),
            row_selected_hover: color([52, 52, 58]),
            row_selected_border: Color::WHITE.alpha(0.08),
            row_hover: Color::WHITE.alpha(0.05),
            row_press: Color::WHITE.alpha(0.08),
            divider: Color::WHITE.alpha(0.07),
            text: color([236, 236, 240]),
            text_muted: color([169, 169, 180]),
            text_faint: color([158, 158, 170]),
            attention: color([240, 163, 58]),
            danger: color([255, 105, 97]),
        }
    } else {
        ChromePalette {
            sidebar_bg: color([236, 238, 244]).alpha(0.88),
            card_bg: color([255, 255, 255]),
            card_border: Color::BLACK.alpha(0.06),
            row_selected: color([255, 255, 255]),
            row_selected_hover: color([255, 255, 255]),
            row_selected_border: Color::BLACK.alpha(0.13),
            row_hover: Color::BLACK.alpha(0.04),
            row_press: Color::BLACK.alpha(0.07),
            divider: Color::BLACK.alpha(0.06),
            text: color([29, 29, 31]),
            text_muted: color([98, 98, 108]),
            text_faint: color([88, 88, 98]),
            attention: color([194, 123, 15]),
            danger: color([217, 58, 53]),
        }
    }
}

/// The whole-app chrome derived from the terminal palette in effect. Native Light and Dark
/// keep the exact neutral chrome; named built-ins and matching plugin themes tint the Kit and
/// the app-specific navigation palette together.
pub(crate) fn app_style(dark: bool, theme: Option<&CustomTheme>) -> (Kit, ChromePalette) {
    let Some(theme) = theme.filter(|theme| theme.dark == dark) else {
        return (Kit::neutral(dark), chrome_palette(dark));
    };
    let bg = color(theme.bg);
    let fg = color(theme.fg);
    // Plugin metadata may disagree with the palette; keep Kit and the native appearance in sync.
    if (fg.luminance() > bg.luminance()) != dark {
        return (Kit::neutral(dark), chrome_palette(dark));
    }

    let accent = color(theme.accent());
    let accent = rune_kit::legible_on_all(accent, &[bg], 4.5);
    let mut kit = Kit::from_palette_focus(PaletteSeed { bg, fg, accent }, PaletteFocus::Accent);

    // Coherent elevation steps mixed perceptually from the palette itself: the base sits
    // behind everything, the panel carries cards, and selected rows lift a step further.
    let base = if dark {
        tone(bg, Color::BLACK, 0.16)
    } else {
        tone(bg, fg, 0.085)
    };
    let panel = if dark {
        tone(bg, fg, 0.048)
    } else {
        tone(bg, Color::WHITE, 0.46)
    };
    let selected = if dark {
        tone(bg, fg, 0.135)
    } else {
        tone(bg, Color::WHITE, 0.76)
    };
    let selected_hover = if dark {
        tone(selected, fg, 0.042)
    } else {
        tone(selected, accent, 0.035)
    };
    // Layers step away from the palette bg toward its ink, like the chrome above: the
    // palette-derived layers keep the ink's full chroma at near-white lightness, which
    // turns light themes into a saturated wash.
    let layer_01 = if dark {
        tone(bg, fg, 0.04)
    } else {
        tone(bg, fg, 0.05)
    };
    let layer_02 = if dark {
        tone(bg, fg, 0.07)
    } else {
        tone(bg, fg, 0.08)
    };
    let layer_03 = if dark {
        tone(bg, fg, 0.10)
    } else {
        tone(bg, fg, 0.11)
    };
    let layer_04 = if dark {
        tone(bg, fg, 0.13)
    } else {
        tone(bg, fg, 0.15)
    };
    kit.c.page = if dark { bg } else { tone(bg, fg, 0.035) };
    kit.c.bg_deep = base;
    kit.c.bg_base = panel;
    kit.c.surface_base = selected;
    kit.c.layer_01 = layer_01;
    kit.c.layer_02 = layer_02;
    kit.c.layer_03 = layer_03;
    kit.c.layer_04 = layer_04;
    kit.c.surface_weak = layer_01;
    kit.c.surface_raised = layer_01;
    kit.c.surface_raised_base = layer_01;
    kit.c.surface_raised_hover = layer_03;
    kit.c.surface_disabled = layer_02;
    kit.c.bg_button_neutral = layer_01;
    // The switch thumb sits on the accent track when on: white, or the deep background when
    // that reads better on a bright accent.
    kit.c.knob_on = if contrast_ratio(Color::WHITE, accent) >= contrast_ratio(bg, accent) {
        Color::WHITE
    } else {
        bg
    };
    // The default depth sheen is pure white, which reads as a harsh gradient on saturated
    // palettes; keep it a barely visible lift instead.
    kit.c.depth_top = Color::WHITE.alpha(0.12);

    let surfaces = [
        base,
        panel,
        bg,
        selected,
        selected_hover,
        kit.c.page,
        layer_01,
        layer_02,
        layer_03,
    ];
    kit.c.text_muted = rune_kit::legible_on_all(kit.c.text_muted, &surfaces, 4.5);
    let faint_surfaces = [panel, bg, kit.c.page, layer_01, layer_02, layer_03];
    kit.c.text_faint = rune_kit::legible_on_all(kit.c.text_faint, &faint_surfaces, 4.5);
    kit.c.icon_muted = kit.c.text_muted;
    kit.c.icon_faint = kit.c.text_faint;
    let c = &kit.c;
    let status_surfaces = [bg, base];
    let pal = ChromePalette {
        sidebar_bg: base.alpha(if dark { 0.64 } else { 0.68 }),
        card_bg: bg,
        card_border: c.border_base,
        row_selected: selected,
        row_selected_hover: selected_hover,
        row_selected_border: fg.alpha(if dark { 0.14 } else { 0.13 }),
        row_hover: c.hover,
        row_press: c.pressed,
        divider: c.border_base,
        text: c.text_base,
        text_muted: c.text_muted,
        text_faint: rune_kit::legible_on_all(c.text_faint, &surfaces, 4.5),
        attention: rune_kit::legible_on_all(color(theme.ansi[3]), &status_surfaces, 4.5),
        danger: rune_kit::legible_on_all(color(theme.ansi[1]), &status_surfaces, 4.5),
    };
    (kit, pal)
}

fn shadow(x: f32, y: f32, blur: f32, spread: f32, color: Color, inset: bool) -> Shadow {
    Shadow {
        x,
        y,
        blur,
        spread,
        color,
        inset,
    }
}

pub(crate) fn elevate_card(el: El, k: &Kit, dark: bool) -> El {
    if dark {
        k.elevate(
            el,
            &[
                shadow(0.0, 2.0, 12.0, 0.0, Color::BLACK.alpha(0.34), false),
                shadow(0.0, 6.0, 24.0, -4.0, Color::BLACK.alpha(0.22), false),
            ],
        )
    } else {
        k.elevate(
            el,
            &[
                shadow(0.0, 1.0, 4.0, 0.0, Color::BLACK.alpha(0.10), false),
                shadow(0.0, 4.0, 14.0, -2.0, Color::BLACK.alpha(0.06), false),
            ],
        )
    }
}

pub(crate) fn elevate_selected(el: El, k: &Kit, dark: bool) -> El {
    let (near, far) = if dark { (0.16, 0.10) } else { (0.06, 0.035) };
    k.elevate(
        el,
        &[
            shadow(0.0, 1.0, 2.0, 0.0, Color::BLACK.alpha(near), false),
            shadow(0.0, 2.0, 5.0, 0.0, Color::BLACK.alpha(far), false),
        ],
    )
}

/// The terminal palette on the card surface, tuned from Kero and held to terminal-text contrast.
pub(crate) fn terminal_palette(dark: bool) -> AnsiPalette {
    let default_fg = if dark {
        color([230, 230, 234])
    } else {
        color([29, 29, 31])
    };
    let default_bg = if dark {
        color([35, 35, 40])
    } else {
        color([255, 255, 255])
    };
    let mut colors = if dark {
        [
            [58, 58, 64],
            [255, 107, 100],
            [79, 209, 122],
            [242, 193, 78],
            [107, 155, 255],
            [208, 124, 240],
            [76, 201, 224],
            [201, 201, 207],
            [108, 108, 120],
            [255, 138, 132],
            [116, 227, 151],
            [255, 212, 121],
            [143, 179, 255],
            [224, 156, 247],
            [127, 220, 236],
            [245, 245, 247],
        ]
    } else {
        [
            [29, 29, 31],
            [211, 48, 47],
            [34, 134, 58],
            [176, 136, 0],
            [47, 91, 216],
            [160, 51, 196],
            [15, 129, 153],
            [142, 142, 147],
            [95, 95, 102],
            [239, 68, 68],
            [47, 168, 79],
            [212, 160, 23],
            [59, 130, 246],
            [192, 78, 224],
            [20, 163, 191],
            [180, 180, 187],
        ]
    }
    .map(color);
    for index in (1..=6).chain(8..=14) {
        colors[index] = rune_kit::legible_on_all(colors[index], &[default_bg], 4.5);
    }
    AnsiPalette {
        colors,
        default_fg,
        default_bg,
        dim_alpha: 0.62,
    }
}

pub(crate) fn terminal_theme_bytes(dark: bool) -> ([u8; 3], [u8; 3], [u8; 3], [[u8; 3]; 16]) {
    let palette = terminal_palette(dark);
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

pub(crate) fn terminal_colors(k: &Kit, dark: bool) -> Colors {
    debug_assert_eq!(k.dark, dark);
    let palette = terminal_palette(dark);
    let chrome = chrome_palette(dark);
    let bg = palette.default_bg;
    Colors {
        fg: palette.default_fg,
        bg,
        sel: if dark {
            color([47, 65, 112])
        } else {
            color([207, 220, 251])
        },
        hit: mix(bg, chrome.attention, if dark { 0.16 } else { 0.20 }),
        hit_current: mix(bg, chrome.attention, if dark { 0.24 } else { 0.40 }),
    }
}

/// Whether the TUI's own surface color extends over the pane's padded card and headers,
/// and the brightness the header chrome should use. When a TUI repaints its whole surface
/// (alt screen or OSC 11) the frame adapts to the TUI's own color, even when its brightness
/// opposes the configured scheme. The cells' own explicit colors are unaffected either way.
pub(crate) fn pane_surface(
    s: &crate::state::State,
    pane: &crate::state::Pane,
    colors: Colors,
    dark: bool,
) -> (Option<Color>, bool) {
    // The chat draws in the app's theme, not the terminal's TUI surface it replaced.
    if s.agent_chat
        .as_ref()
        .and_then(|chat| chat.pane.as_ref())
        .is_some_and(|token| std::rc::Rc::ptr_eq(token, &pane.token))
    {
        return (None, dark);
    }
    if s.applied_dark == Some(dark)
        && let Some(rgb @ [r, g, b]) =
            crate::ui::terminal::tui_surface_bg(pane, color_to_srgb_u8(colors.bg))
    {
        let app_dark =
            0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b) < 128.0;
        return (Some(color(rgb)), app_dark);
    }
    (None, dark)
}

/// A palette overlaying the terminal's native colors when active: registered by a plugin
/// through `kern.themes.register` or loaded from a custom theme file in the themes folder.
/// `ansi` is the sixteen-color palette.
#[derive(Clone, Debug, PartialEq)]
pub struct CustomTheme {
    pub name: String,
    pub dark: bool,
    pub fg: [u8; 3],
    pub bg: [u8; 3],
    pub cursor: [u8; 3],
    pub selection: [u8; 3],
    pub ansi: [[u8; 3]; 16],
}

impl CustomTheme {
    /// The palette accent used for focus and selection chrome; cursors matching the foreground
    /// use the blue ANSI entry so they remain distinct.
    pub(crate) fn accent(&self) -> [u8; 3] {
        if self.cursor == self.fg {
            self.ansi[4]
        } else {
            self.cursor
        }
    }
}

/// The built-in Midnight dark palette, applied when `theme = midnight` unless a matching
/// plugin theme is active.
pub(crate) fn midnight_theme() -> CustomTheme {
    CustomTheme {
        name: "Midnight".into(),
        dark: true,
        fg: [230, 237, 243],
        bg: [15, 18, 25],
        cursor: [230, 237, 243],
        selection: [42, 63, 101],
        ansi: [
            [48, 54, 61],
            [248, 81, 73],
            [63, 185, 80],
            [210, 153, 34],
            [88, 166, 255],
            [188, 140, 255],
            [57, 197, 207],
            [177, 186, 196],
            [110, 118, 129],
            [255, 123, 114],
            [86, 211, 100],
            [227, 179, 65],
            [121, 192, 255],
            [210, 168, 255],
            [86, 212, 221],
            [240, 246, 252],
        ],
    }
}

/// A built-in terminal palette. Light and Dark use the native defaults, so they have no
/// overlay; the named palettes return their fixed colors here.
pub(crate) fn builtin_theme(mode: crate::config::ThemeMode) -> Option<CustomTheme> {
    use crate::config::ThemeMode;

    let spec = match mode {
        ThemeMode::System | ThemeMode::Light | ThemeMode::Dark => None,
        ThemeMode::Midnight => return Some(midnight_theme()),
        ThemeMode::Glacier => Some((
            0x24364B,
            0xF2F7FD,
            0x134E8A,
            0xCDDFF4,
            [
                0x233040, 0xB62946, 0x236B43, 0x875708, 0x1D59AE, 0x814298, 0x006D7B, 0xADBDCD,
                0x516579, 0xC6344F, 0x28744C, 0x925F00, 0x2764B6, 0x8C42A5, 0x007281, 0xDCE8F5,
            ],
        )),
        ThemeMode::Parchment => Some((
            0x49372B,
            0xFFF1D6,
            0x7A3614,
            0xF6D59A,
            [
                0x47362D, 0xAC3727, 0x48621F, 0x805000, 0x2A5689, 0x893770, 0x106566, 0xC9B697,
                0x695847, 0xB83626, 0x526D28, 0x895500, 0x346098, 0x913E78, 0x156D70, 0xF6E6C6,
            ],
        )),
        ThemeMode::Sage => Some((
            0x263D34,
            0xEFF6E9,
            0x195842,
            0xC5DFC3,
            [
                0x293F32, 0xA83241, 0x326428, 0x805300, 0x335B92, 0x824484, 0x14645F, 0xB7C7AE,
                0x536655, 0xB83948, 0x39702F, 0x8D5C00, 0x3B62A0, 0x8A488E, 0x0A706B, 0xDEECD6,
            ],
        )),
        ThemeMode::Blossom => Some((
            0x472F44,
            0xFFF1F5,
            0x852A5A,
            0xF2CFDE,
            [
                0x432D40, 0xB72548, 0x2C694B, 0x81511B, 0x5251A0, 0x923785, 0x16676D, 0xCDB6C3,
                0x74566A, 0xC42D55, 0x317450, 0x91591A, 0x5756AD, 0xA03B92, 0x1D7277, 0xF9DFEC,
            ],
        )),
        ThemeMode::Lagoon => Some((
            0xC9E7EE,
            0x061C28,
            0x45E4CD,
            0x17485C,
            [
                0x214051, 0xFF777D, 0x64DA9E, 0xFFC166, 0x64B6FF, 0xCB96F7, 0x49DCCE, 0xB0CAD5,
                0x738F9C, 0xFF9D96, 0x8BE9AE, 0xFFDB91, 0x98CDFF, 0xE2B8FF, 0x8AEEE5, 0xEDFBFF,
            ],
        )),
        ThemeMode::Ember => Some((
            0xF8DFC2,
            0x22170F,
            0xFFAC53,
            0x593820,
            [
                0x402F24, 0xFF735C, 0xC3CE70, 0xF5AF46, 0x84B7E2, 0xE49BC5, 0x65CABA, 0xDBC1A0,
                0xA38971, 0xFF9B79, 0xD7E58A, 0xFFCD76, 0xA5D3FA, 0xF9B6DC, 0x8DDFCA, 0xFFF1D6,
            ],
        )),
        ThemeMode::Nord => Some((
            0xECEFF4,
            0x2E3440,
            0xA6D0DC,
            0x434C5E,
            [
                0x3B4252, 0xE7828D, 0xA3BE8C, 0xEBCB8B, 0x81A1C1, 0xC399BE, 0x88C0D0, 0xE5E9F0,
                0x9BA5B6, 0xF198A1, 0xB5D59F, 0xF2D8A6, 0x94B8D8, 0xD2A9CD, 0x8FBCBB, 0xECEFF4,
            ],
        )),
        ThemeMode::Dracula => Some((
            0xF8F8F2,
            0x282A36,
            0xFF9AD4,
            0x44475A,
            [
                0x21222C, 0xFF5555, 0x50FA7B, 0xF1FA8C, 0xBD93F9, 0xFF79C6, 0x8BE9FD, 0xF8F8F2,
                0x929CC3, 0xFF6E6E, 0x69FF94, 0xFFFFA5, 0xD6ACFF, 0xFF92DF, 0xA4FFFF, 0xFFFFFF,
            ],
        )),
    }?;
    let rgb = |v: u32| {
        let [_, r, g, b] = v.to_be_bytes();
        [r, g, b]
    };
    let (fg, bg, cursor, selection, ansi) = spec;
    Some(CustomTheme {
        name: mode.label().into(),
        dark: mode.resolved_dark(None)?,
        fg: rgb(fg),
        bg: rgb(bg),
        cursor: rgb(cursor),
        selection: rgb(selection),
        ansi: ansi.map(rgb),
    })
}

/// `terminal_colors` with a plugin theme overlaid when one is active and matches the
/// appearance; anything the custom theme does not say falls back to the native palette.
pub(crate) fn terminal_colors_with_custom(
    k: &Kit,
    dark: bool,
    custom: Option<&CustomTheme>,
) -> Colors {
    let mut colors = terminal_colors(k, dark);
    if let Some(custom) = custom
        && custom.dark == dark
    {
        colors.fg = color(custom.fg);
        colors.bg = color(custom.bg);
        colors.sel = color(custom.selection);
        let attention = color(custom.ansi[3]);
        colors.hit = mix(colors.bg, attention, if dark { 0.16 } else { 0.20 });
        colors.hit_current = mix(colors.bg, attention, if dark { 0.24 } else { 0.40 });
    }
    colors
}

/// `terminal_theme_bytes` with a plugin theme overlaid: default colors, cursor, and the
/// sixteen ansi entries the ghostty terminals are configured with.
pub(crate) fn terminal_theme_bytes_with_custom(
    dark: bool,
    custom: Option<&CustomTheme>,
) -> ([u8; 3], [u8; 3], [u8; 3], [[u8; 3]; 16]) {
    let (fg, bg, cursor, ansi) = terminal_theme_bytes(dark);
    if let Some(custom) = custom
        && custom.dark == dark
    {
        return (custom.fg, custom.bg, custom.cursor, custom.ansi);
    }
    (fg, bg, cursor, ansi)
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

    fn sample_theme() -> CustomTheme {
        CustomTheme {
            name: String::from("test"),
            dark: true,
            fg: [1, 2, 3],
            bg: [4, 5, 6],
            cursor: [7, 8, 9],
            selection: [10, 11, 12],
            ansi: [[9, 9, 9]; 16],
        }
    }

    #[test]
    fn custom_theme_bytes_overlay_when_dark_matches() {
        let custom = sample_theme();
        let (fg, bg, cursor, ansi) = terminal_theme_bytes_with_custom(true, Some(&custom));
        assert_eq!(fg, [1, 2, 3]);
        assert_eq!(bg, [4, 5, 6]);
        assert_eq!(cursor, [7, 8, 9]);
        assert_eq!(ansi, [[9, 9, 9]; 16]);
    }

    #[test]
    fn custom_theme_bytes_fall_back_on_mode_mismatch() {
        let custom = sample_theme();
        let (fg, bg, _, ansi) = terminal_theme_bytes_with_custom(false, Some(&custom));
        let (nfg, nbg, _, nansi) = terminal_theme_bytes(false);
        assert_eq!((fg, bg, ansi), (nfg, nbg, nansi));
    }
    use crate::session::Session;

    #[test]
    fn terminal_theme_meets_wcag_contrast_in_light_and_dark() {
        for dark in [false, true] {
            let k = Kit::neutral(dark);
            let colors = terminal_colors(&k, dark);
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
    fn builtin_named_themes_meet_wcag_contrast() {
        use crate::config::ThemeMode;

        for mode in [
            ThemeMode::Glacier,
            ThemeMode::Parchment,
            ThemeMode::Sage,
            ThemeMode::Blossom,
            ThemeMode::Lagoon,
            ThemeMode::Ember,
            ThemeMode::Nord,
            ThemeMode::Dracula,
        ] {
            let theme = builtin_theme(mode).expect("named built-in theme");
            let bg = color(theme.bg);
            let fg = color(theme.fg);
            let cursor = color(theme.cursor);
            let sel = color(theme.selection);
            assert!(
                contrast_ratio(fg, bg) >= 7.0,
                "{} fg/bg {}",
                theme.name,
                contrast_ratio(fg, bg)
            );
            assert!(
                contrast_ratio(cursor, bg) >= 7.0,
                "{} cursor/bg {}",
                theme.name,
                contrast_ratio(cursor, bg)
            );
            assert!(
                contrast_ratio(fg, sel) >= 4.5,
                "{} fg/sel {}",
                theme.name,
                contrast_ratio(fg, sel)
            );
            for index in (1..=6).chain(8..=14) {
                let ratio = contrast_ratio(color(theme.ansi[index]), bg);
                assert!(
                    ratio >= 4.5,
                    "{} ansi {index} contrast {ratio:.2}",
                    theme.name
                );
            }
        }
    }

    #[test]
    fn app_style_layers_follow_the_palette_and_keep_text_legible() {
        use crate::config::ThemeMode;

        let mut themes: Vec<Option<CustomTheme>> = vec![None];
        for mode in [
            ThemeMode::Glacier,
            ThemeMode::Parchment,
            ThemeMode::Sage,
            ThemeMode::Blossom,
            ThemeMode::Lagoon,
            ThemeMode::Ember,
            ThemeMode::Nord,
            ThemeMode::Dracula,
        ] {
            themes.push(builtin_theme(mode));
        }
        for theme in themes {
            for dark in [false, true] {
                let matching = theme.as_ref().filter(|theme| theme.dark == dark);
                let (kit, _) = app_style(dark, matching);
                let c = &kit.c;
                let name = matching.map_or("neutral", |theme| theme.name.as_str());
                // Neutral kits keep their translucent layers; only themed palettes get
                // opaque tone steps.
                let Some(theme) = matching else { continue };
                let bg = color(theme.bg);
                let fg = color(theme.fg);
                let expected = tone(bg, fg, if dark { 0.07 } else { 0.08 });
                assert!(
                    contrast_ratio(c.layer_02, expected) < 1.01,
                    "{name} layer_02 should step from the palette, got {}",
                    c.layer_02.hex()
                );
                for (label, ink) in [
                    ("text", c.text_base),
                    ("muted", c.text_muted),
                    ("faint", c.text_faint),
                ] {
                    for (surface, under) in [
                        ("bg_base", c.bg_base),
                        ("layer_01", c.layer_01),
                        ("layer_02", c.layer_02),
                    ] {
                        let ratio = contrast_ratio(ink, under);
                        assert!(
                            ratio >= 4.5,
                            "{name} dark={dark} {label} on {surface}: {ratio:.2}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn app_style_tints_kit_and_chrome_for_every_named_palette() {
        use crate::config::ThemeMode;

        // Neutral light/dark and every named palette: selected rows are opaque and all chrome
        // ink reads on the surfaces tabs and sidebar rows actually paint.
        let check = |dark: bool, theme: Option<&CustomTheme>, name: &str| {
            let (_kit, pal) = app_style(dark, theme);
            assert_eq!(pal.row_selected.a, 1.0, "{name} selected row is opaque");
            assert_eq!(
                pal.row_selected_hover.a, 1.0,
                "{name} selected hover row is opaque"
            );
            for (label, ink) in [
                ("text", pal.text),
                ("muted", pal.text_muted),
                ("faint", pal.text_faint),
            ] {
                for (surface_name, surface) in [
                    ("sidebar", pal.sidebar_bg.alpha(1.0)),
                    ("card", pal.card_bg),
                    ("selected", pal.row_selected),
                    ("selected-hover", pal.row_selected_hover),
                ] {
                    assert!(
                        contrast_ratio(ink, surface) >= 4.5,
                        "{name} {label}/{surface_name} contrast {}",
                        contrast_ratio(ink, surface)
                    );
                }
            }
        };
        check(false, None, "neutral light");
        check(true, None, "neutral dark");

        for mode in ThemeMode::LIGHT.into_iter().chain(ThemeMode::DARK) {
            let Some(theme) = builtin_theme(mode) else {
                continue;
            };
            let dark = theme.dark;
            check(dark, Some(&theme), &theme.name.clone());
            let (kit, pal) = app_style(dark, Some(&theme));
            let neutral = Kit::neutral(dark);
            let neutral_pal = chrome_palette(dark);
            assert_eq!(pal.card_bg, color(theme.bg), "{} card bg", theme.name);
            assert_eq!(kit.c.text_base, color(theme.fg), "{} fg", theme.name);
            assert_ne!(kit.c.page, neutral.c.page, "{} page", theme.name);
            assert_ne!(
                pal.row_selected, neutral_pal.row_selected,
                "{} selected row",
                theme.name
            );
        }
    }

    #[test]
    fn app_style_preserves_neutral_chrome_without_a_matching_palette() {
        for dark in [false, true] {
            let (kit, pal) = app_style(dark, None);
            let neutral = Kit::neutral(dark);
            let neutral_pal = chrome_palette(dark);
            assert_eq!(kit.c.bg_base, neutral.c.bg_base);
            assert_eq!(kit.c.page, neutral.c.page);
            assert_eq!(pal.row_selected, neutral_pal.row_selected);

            let mut mismatched = sample_theme();
            mismatched.dark = !dark;
            let (kit, pal) = app_style(dark, Some(&mismatched));
            assert_eq!(kit.c.bg_base, neutral.c.bg_base);
            assert_eq!(pal.row_selected, neutral_pal.row_selected);
        }

        // Metadata saying dark cannot make an actually light palette drive dark chrome.
        let mut inverted = sample_theme();
        inverted.dark = true;
        inverted.fg = [12, 14, 18];
        inverted.bg = [240, 244, 250];
        let (kit, pal) = app_style(true, Some(&inverted));
        assert_eq!(kit.c.bg_base, Kit::neutral(true).c.bg_base);
        assert_eq!(pal.row_selected, chrome_palette(true).row_selected);
    }

    #[test]
    fn chrome_palette_header_falls_back_only_across_brightness() {
        let lagoon = builtin_theme(crate::config::ThemeMode::Lagoon).unwrap();
        let (_, pal) = app_style(true, Some(&lagoon));
        assert_eq!(pal.for_header(true, true).row_selected, pal.row_selected);
        let fallback = pal.for_header(true, false);
        let neutral_light = chrome_palette(false);
        assert_eq!(fallback.row_selected, neutral_light.row_selected);
        assert_eq!(fallback.text, neutral_light.text);
        assert_eq!(fallback.card_border, neutral_light.card_border);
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

    fn opencode_state(theme: crate::config::ThemeMode, light_tui: bool) -> crate::state::State {
        let mut s = crate::state::State::new();
        s.config.theme = theme;
        // An alt-screen TUI repainting its whole surface: light like OpenCode or dark.
        let [r, g, b] = if light_tui {
            [236, 239, 244]
        } else {
            [30, 30, 34]
        };
        s.panes[0]
            .session
            .feed(format!("\x1b[?1049h\x1b[48;2;{r};{g};{b}m\x1b[2J").as_bytes());
        s.system_dark.set(Some(true));
        s.sync_configured_theme();
        s.refresh();
        s
    }

    #[test]
    fn pane_surface_adapts_to_tui_even_opposite_forced_mode() {
        let kit_colors = |dark| terminal_colors(&rune_kit::Kit::neutral(dark), dark);

        // Forced dark with a light TUI: the frame follows the TUI's own color.
        let s = opencode_state(crate::config::ThemeMode::Dark, true);
        let (surface, header_dark) = pane_surface(&s, &s.panes[0], kit_colors(true), true);
        assert_eq!(surface, Some(color([236, 239, 244])));
        assert!(!header_dark, "chrome follows the light TUI surface");
        let st = crate::ui::terminal::style_at(&s.panes[0].screen.lines[0], 0);
        assert_eq!(
            st.bg,
            Some([236, 239, 244]),
            "cell colors stay the TUI's own"
        );

        // Inverse: forced light with a dark TUI adapts as well.
        let mut s = opencode_state(crate::config::ThemeMode::Light, false);
        s.system_dark.set(Some(false));
        s.sync_configured_theme();
        s.refresh();
        let (surface, header_dark) = pane_surface(&s, &s.panes[0], kit_colors(false), false);
        assert_eq!(surface, Some(color([30, 30, 34])));
        assert!(header_dark);

        // Leaving the alt screen drops the extension back to the configured theme.
        s.panes[0].session.feed(b"\x1b[?1049l");
        s.refresh();
        let (surface, _) = pane_surface(&s, &s.panes[0], kit_colors(false), false);
        assert_eq!(
            surface, None,
            "alt-screen exit returns to the theme surface"
        );
    }
}
