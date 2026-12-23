use rune::{Color, El, Icon, icon};

macro_rules! ui_svg {
    ($name:literal, $file:literal) => {
        Icon::svg($name, include_str!(concat!("../../assets/ui/", $file)))
    };
}

static SIDEBAR_ICON: Icon = ui_svg!("sidebar", "sidebar.svg");
static PLUS_ICON: Icon = ui_svg!("plus", "plus.svg");
static CLOSE_ICON: Icon = ui_svg!("close", "close.svg");
static SLIDERS_ICON: Icon = ui_svg!("sliders", "sliders.svg");
static PALETTE_ICON: Icon = ui_svg!("palette", "palette.svg");
static TEXT_ICON: Icon = ui_svg!("text", "text.svg");
static TERMINAL_ICON: Icon = ui_svg!("terminal", "terminal.svg");
static BELL_ICON: Icon = ui_svg!("bell", "bell.svg");
static COMMAND_ICON: Icon = ui_svg!("command", "command.svg");
static PUZZLE_ICON: Icon = ui_svg!("puzzle", "puzzle.svg");
static PIN_ICON: Icon = ui_svg!("pin", "pin.svg");
static ARROW_UP_ICON: Icon = ui_svg!("arrow-up", "arrow-up.svg");
static STOP_ICON: Icon = ui_svg!("stop", "stop.svg");
static CHECK_ICON: Icon = ui_svg!("check", "check.svg");
static FILE_ICON: Icon = ui_svg!("file", "file.svg");
static PENCIL_ICON: Icon = ui_svg!("pencil", "pencil.svg");
static SEARCH_ICON: Icon = ui_svg!("search", "search.svg");
static GLOBE_ICON: Icon = ui_svg!("globe", "globe.svg");
static SPARKLE_ICON: Icon = ui_svg!("sparkle", "sparkle.svg");
static HISTORY_ICON: Icon = ui_svg!("history", "history.svg");
static TRASH_ICON: Icon = ui_svg!("trash", "trash.svg");

fn ui_icon(svg: &'static Icon, size: f32, color: Color) -> El {
    icon(svg, size).color(color).a11y_hidden()
}

pub(crate) fn sidebar_icon(size: f32, color: Color) -> El {
    ui_icon(&SIDEBAR_ICON, size, color)
}

pub(crate) fn plus_icon(size: f32, color: Color) -> El {
    ui_icon(&PLUS_ICON, size, color)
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

pub(crate) fn pin_icon(size: f32, color: Color) -> El {
    ui_icon(&PIN_ICON, size, color)
}

pub(crate) fn arrow_up_icon(size: f32, color: Color) -> El {
    ui_icon(&ARROW_UP_ICON, size, color)
}

pub(crate) fn stop_icon(size: f32, color: Color) -> El {
    ui_icon(&STOP_ICON, size, color)
}

pub(crate) fn check_icon(size: f32, color: Color) -> El {
    ui_icon(&CHECK_ICON, size, color)
}

pub(crate) fn file_icon(size: f32, color: Color) -> El {
    ui_icon(&FILE_ICON, size, color)
}

pub(crate) fn pencil_icon(size: f32, color: Color) -> El {
    ui_icon(&PENCIL_ICON, size, color)
}

pub(crate) fn search_icon(size: f32, color: Color) -> El {
    ui_icon(&SEARCH_ICON, size, color)
}

pub(crate) fn globe_icon(size: f32, color: Color) -> El {
    ui_icon(&GLOBE_ICON, size, color)
}

pub(crate) fn sparkle_icon(size: f32, color: Color) -> El {
    ui_icon(&SPARKLE_ICON, size, color)
}

pub(crate) fn history_icon(size: f32, color: Color) -> El {
    ui_icon(&HISTORY_ICON, size, color)
}

pub(crate) fn trash_icon(size: f32, color: Color) -> El {
    ui_icon(&TRASH_ICON, size, color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_ui_icon_is_valid_and_rasterizes() {
        for icon in [
            &SIDEBAR_ICON,
            &PLUS_ICON,
            &CLOSE_ICON,
            &SLIDERS_ICON,
            &PALETTE_ICON,
            &TEXT_ICON,
            &TERMINAL_ICON,
            &BELL_ICON,
            &COMMAND_ICON,
            &PUZZLE_ICON,
            &PIN_ICON,
            &ARROW_UP_ICON,
            &STOP_ICON,
            &CHECK_ICON,
            &FILE_ICON,
            &PENCIL_ICON,
            &SEARCH_ICON,
            &GLOBE_ICON,
            &SPARKLE_ICON,
            &HISTORY_ICON,
            &TRASH_ICON,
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
