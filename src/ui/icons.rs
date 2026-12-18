use rune::{Color, El, Icon, icon};

macro_rules! ui_svg {
    ($name:literal, $file:literal) => {
        Icon::svg($name, include_str!(concat!("../../assets/ui/", $file)))
    };
}

static SIDEBAR_ICON: Icon = ui_svg!("sidebar", "sidebar.svg");
static PLUS_ICON: Icon = ui_svg!("plus", "plus.svg");
static SETTINGS_ICON: Icon = ui_svg!("settings", "settings.svg");
static CLOSE_ICON: Icon = ui_svg!("close", "close.svg");
static SLIDERS_ICON: Icon = ui_svg!("sliders", "sliders.svg");
static PALETTE_ICON: Icon = ui_svg!("palette", "palette.svg");
static TEXT_ICON: Icon = ui_svg!("text", "text.svg");
static TERMINAL_ICON: Icon = ui_svg!("terminal", "terminal.svg");
static BELL_ICON: Icon = ui_svg!("bell", "bell.svg");
static COMMAND_ICON: Icon = ui_svg!("command", "command.svg");
static PUZZLE_ICON: Icon = ui_svg!("puzzle", "puzzle.svg");

fn ui_icon(svg: &'static Icon, size: f32, color: Color) -> El {
    icon(svg, size).color(color).a11y_hidden()
}

pub(crate) fn sidebar_icon(size: f32, color: Color) -> El {
    ui_icon(&SIDEBAR_ICON, size, color)
}

pub(crate) fn plus_icon(size: f32, color: Color) -> El {
    ui_icon(&PLUS_ICON, size, color)
}

pub(crate) fn settings_icon(size: f32, color: Color) -> El {
    ui_icon(&SETTINGS_ICON, size, color)
}

pub(crate) fn close_icon(size: f32, color: Color) -> El {
    ui_icon(&CLOSE_ICON, size, color)
}

pub(crate) fn sliders_icon(size: f32, color: Color) -> El {
    ui_icon(&SLIDERS_ICON, size, color)
}

pub(crate) fn palette_icon(size: f32, color: Color) -> El {
    ui_icon(&PALETTE_ICON, size, color)
}

pub(crate) fn text_icon(size: f32, color: Color) -> El {
    ui_icon(&TEXT_ICON, size, color)
}

pub(crate) fn terminal_icon(size: f32, color: Color) -> El {
    ui_icon(&TERMINAL_ICON, size, color)
}

pub(crate) fn bell_icon(size: f32, color: Color) -> El {
    ui_icon(&BELL_ICON, size, color)
}

pub(crate) fn command_icon(size: f32, color: Color) -> El {
    ui_icon(&COMMAND_ICON, size, color)
}

pub(crate) fn puzzle_icon(size: f32, color: Color) -> El {
    ui_icon(&PUZZLE_ICON, size, color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_ui_icon_is_valid_and_rasterizes() {
        for icon in [
            &SIDEBAR_ICON,
            &PLUS_ICON,
            &SETTINGS_ICON,
            &CLOSE_ICON,
            &SLIDERS_ICON,
            &PALETTE_ICON,
            &TEXT_ICON,
            &TERMINAL_ICON,
            &BELL_ICON,
            &COMMAND_ICON,
            &PUZZLE_ICON,
        ] {
            assert!(icon.view_box().is_some(), "{} has no viewBox", icon.name);
            assert!(
                rune::text::icon_coverage(icon, 32)
                    .iter()
                    .any(|alpha| *alpha > 0),
                "{} rasterizes empty",
                icon.name
            );
        }
    }
}
