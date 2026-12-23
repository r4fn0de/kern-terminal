//! The Command Palette overlay (⌘⇧P): a floating centered panel listing native kern
//! commands and every plugin-registered command, filtered live by the typed query.

use rune::tok::TextStyle;
use rune::{Color, El, ScrollSpec, col, row, text};
use rune_kit::Kit;

use crate::app::input::{NativeAction, PaletteEntry, palette_entries, run_palette_entry};
use crate::app::state::State;

fn native_shortcut(action: NativeAction) -> Option<&'static str> {
    match action {
        NativeAction::NewTab => Some("⌘T"),
        NativeAction::SplitPane => Some("⌘D"),
        NativeAction::SplitBelow => Some("⌘⇧D"),
        NativeAction::ClosePane => Some("⌘W"),
        NativeAction::ToggleSidebar => Some("⌘B"),
        NativeAction::OpenSettings => Some("⌘,"),
        NativeAction::ReloadPlugins => None,
        NativeAction::ClearTerminal => Some("⌘K"),
        NativeAction::TogglePaneZoom => Some("⌘⇧Enter"),
        NativeAction::BalancePanes => Some("⌘⌥="),
        NativeAction::ResizePaneLeft => Some("⌘⌃←"),
        NativeAction::ResizePaneRight => Some("⌘⌃→"),
        NativeAction::ResizePaneUp => Some("⌘⌃↑"),
        NativeAction::ResizePaneDown => Some("⌘⌃↓"),
        NativeAction::FocusPaneLeft => Some("⌘⌥←"),
        NativeAction::FocusPaneRight => Some("⌘⌥→"),
        NativeAction::FocusPaneUp => Some("⌘⌥↑"),
        NativeAction::FocusPaneDown => Some("⌘⌥↓"),
        NativeAction::ResumeProgram => None,
        NativeAction::JumpPrevPrompt => Some("⌘↑"),
        NativeAction::JumpNextPrompt => Some("⌘↓"),
        NativeAction::CopyLastOutput | NativeAction::CopyLastCommand => None,
        NativeAction::CommandActions => None,
        NativeAction::DetachSession | NativeAction::ReattachSession => None,
        NativeAction::OpenSessions => Some("⌘⇧S"),
        NativeAction::NewSession => Some("⌘N"),
        NativeAction::RenameSession => None,
    }
}

fn shortcut_pill(keys: &str, k: &Kit) -> El {
    row()
        .h(18.0)
        .px(5.0)
        .center()
        .radius(4.0)
        .fill(k.c.layer_02)
        .border(1.0, k.c.border_base)
        .child(
            text(keys.to_string())
                .font(TextStyle::new(10.5, 550.0))
                .color(k.c.text_muted),
        )
        .a11y_hidden()
}

fn source_pill(label: &str, k: &Kit) -> El {
    row()
        .h(18.0)
        .px(6.0)
        .center()
        .radius(9.0)
        .fill(k.c.info.bg)
        .child(
            text(label.to_string())
                .font(TextStyle::new(10.0, 560.0))
                .color(k.c.info.fg),
        )
        .a11y_hidden()
}

fn palette_row(index: usize, entry: &PaletteEntry, selected: bool, k: &Kit) -> El {
    let (title, badge, shortcut, description) = match entry {
        PaletteEntry::Native(label, action) => (
            label.to_string(),
            String::from("kern"),
            native_shortcut(*action).map(str::to_string),
            String::new(),
        ),
        PaletteEntry::Workspace(name) => (
            format!("Open Workspace: {name}"),
            String::from("workspace"),
            None,
            format!("Open the saved workspace {name}"),
        ),
        PaletteEntry::Plugin {
            title,
            plugin,
            description,
            shortcut,
            ..
        } => (
            title.clone(),
            plugin.clone(),
            shortcut.clone(),
            description.clone(),
        ),
    };
    let mut row_el = row()
        .key(format!("palette-row-{index}"))
        .w_full()
        .h(34.0)
        .px(10.0)
        .radius(4.0)
        .gap(8.0)
        .center_y()
        .fill(if selected {
            k.c.surface_base
        } else {
            Color::TRANSPARENT
        })
        .hover(k.c.hover)
        .label(title.clone())
        .help(if description.is_empty() {
            title.clone()
        } else {
            description.clone()
        })
        .on_press(move |s: &mut State, tx: &mut rune::Tx| run_palette_entry(s, index, tx))
        .child(
            text(title)
                .font(TextStyle::new(13.0, if selected { 560.0 } else { 440.0 }))
                .color(k.c.text_base)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(source_pill(&badge, k));
    if let Some(shortcut) = shortcut {
        row_el = row_el.child(shortcut_pill(&shortcut, k));
    }
    row_el
}

/// The centered floating palette; `width`/`height` are the window's so it can center itself.
pub(crate) fn command_palette(s: &State, k: &Kit, width: f32, height: f32) -> El {
    let entries = palette_entries(s);
    let selected = s.palette.as_ref().map(|p| p.selected).unwrap_or(0);
    let query = s.palette.as_ref().map(|p| p.query.as_str()).unwrap_or("");

    let field = row()
        .key("command-palette-input")
        .w_full()
        .h(36.0)
        .px(12.0)
        .center_y()
        .radius(8.0)
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_base)
        .child(
            text(if query.is_empty() {
                String::from("Type a command…")
            } else {
                query.to_string()
            })
            .font(TextStyle::new(13.5, 450.0))
            .color(if query.is_empty() {
                k.c.text_faint
            } else {
                k.c.text_base
            }),
        );

    let mut list = col()
        .key("command-palette-list")
        .w_full()
        .h((entries.len() as f32 * 34.0 + 8.0).clamp(34.0, 300.0))
        .scroll(ScrollSpec::default())
        .px(4.0)
        .py(4.0)
        .gap(2.0);
    if entries.is_empty() {
        list = list.child(
            row().w_full().h(30.0).center().child(
                text("No matching commands")
                    .font(TextStyle::new(12.0, 430.0))
                    .color(k.c.text_muted),
            ),
        );
    } else {
        for (index, entry) in entries.iter().enumerate() {
            list = list.child(palette_row(index, entry, index == selected, k));
        }
    }

    let panel_w = (width * 0.62).clamp(360.0, 560.0);
    col()
        .key("command-palette")
        .absolute(((width - panel_w) / 2.0).max(8.0), (height * 0.18).max(8.0))
        .w(panel_w)
        .gap(8.0)
        .padding(10.0)
        .radius(18.0)
        .fill(k.c.bg_base.alpha(0.98))
        .border(1.0, k.c.border_base)
        .child(field)
        .child(list)
}
