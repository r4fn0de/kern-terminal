//! The command history search overlay (⌘⇧H): recent commands from command blocks and the
//! shell history, filtered with fuzzy matching and optionally scoped by directory/result.

use rune::tok::TextStyle;
use rune::{Color, El, ScrollSpec, col, row, text};
use rune_kit::Kit;

use crate::app::state::{HistoryResult, HistorySearch, State};

fn chip(label: &str, active: bool, k: &Kit) -> El {
    row()
        .h(20.0)
        .px(7.0)
        .center()
        .radius(9.0)
        .fill(if active {
            k.c.info.bg
        } else {
            Color::TRANSPARENT
        })
        .border(1.0, if active { k.c.info.bg } else { k.c.border_base })
        .child(
            text(label.to_string())
                .font(TextStyle::new(10.5, if active { 600.0 } else { 450.0 }))
                .color(if active { k.c.info.fg } else { k.c.text_muted }),
        )
        .a11y_hidden()
}

/// Multi-line shell history entries (literal newlines in the history file) must render on
/// one row; the stored command keeps its original line breaks for insertion.
fn single_line(command: &str) -> String {
    command
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect()
}

fn history_row(
    index: usize,
    entry: &crate::app::state::HistoryEntry,
    selected: bool,
    k: &Kit,
) -> El {
    let mut row_el = row()
        .key(format!("history-row-{index}"))
        .w_full()
        .h(32.0)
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
        .label(single_line(&entry.command))
        .child(
            text(single_line(&entry.command))
                .font(TextStyle::new(12.5, if selected { 560.0 } else { 440.0 }))
                .color(k.c.text_base)
                .truncate()
                .nowrap()
                .grow(1.0)
                .min_w(0.0),
        );
    if let Some(cwd) = &entry.cwd {
        let name = std::path::Path::new(cwd)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(cwd);
        row_el = row_el.child(
            text(name.to_string())
                .font(TextStyle::new(10.5, 450.0))
                .color(k.c.text_muted)
                .truncate()
                .max_w(120.0),
        );
    }
    if let Some(exit) = entry.exit {
        let (mark, color) = if exit == 0 {
            (String::from("✓"), k.c.success.fg)
        } else {
            (format!("✗ {exit}"), k.c.danger.fg)
        };
        row_el = row_el.child(text(mark).font(TextStyle::new(10.5, 560.0)).color(color));
    }
    row_el
}

fn hints(search: &HistorySearch, k: &Kit) -> El {
    row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            text("Tab preview · ↵ insert · ⌘C copy · ⌘D dirs · ⌘R result · Esc close".to_string())
                .font(TextStyle::new(10.5, 450.0))
                .color(k.c.text_faint),
        )
        .child(row().grow(1.0))
        .child(chip(
            if search.all_dirs {
                "All dirs"
            } else {
                "Current dir"
            },
            !search.all_dirs,
            k,
        ))
        .child(chip(
            match search.result {
                HistoryResult::All => "All results",
                HistoryResult::Success => "Success",
                HistoryResult::Error => "Error",
            },
            search.result != HistoryResult::All,
            k,
        ))
}

/// The centered floating history search; `width`/`height` are the window's.
pub(crate) fn history_search(s: &State, k: &Kit, width: f32, height: f32) -> El {
    let Some(search) = &s.history_search else {
        return col();
    };
    let entries = s.history_entries();
    let selected = search.selected.min(entries.len().saturating_sub(1));
    let query = search.query.as_str();

    let field = row()
        .key("history-search-input")
        .w_full()
        .h(36.0)
        .px(12.0)
        .center_y()
        .radius(8.0)
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_base)
        .child(
            text(if query.is_empty() {
                String::from("Search command history…")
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
        .key("history-search-list")
        .w_full()
        .h((entries.len() as f32 * 32.0 + 8.0).clamp(32.0, 260.0))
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
            list = list.child(history_row(index, entry, index == selected, k));
        }
    }

    let mut panel = col()
        .key("history-search")
        .absolute(((width - 620.0) / 2.0).max(8.0), (height * 0.15).max(8.0))
        .w(620.0_f32.min(width - 16.0).max(300.0))
        .gap(8.0)
        .padding(10.0)
        .radius(18.0)
        .fill(k.c.bg_base.alpha(0.98))
        .border(1.0, k.c.border_base)
        .child(field)
        .child(hints(search, k))
        .child(list);

    if let Some(preview) = s.history_preview() {
        let lines: Vec<&str> = preview.lines().take(8).collect();
        let body = if lines.is_empty() {
            String::from("(no output)")
        } else {
            lines.join("\n")
        };
        panel = panel.child(
            col()
                .key("history-preview")
                .w_full()
                .gap(2.0)
                .padding(8.0)
                .radius(8.0)
                .fill(k.c.layer_01)
                .border(1.0, k.c.border_base)
                .child(
                    text(body)
                        .font(TextStyle::new(11.5, 420.0))
                        .color(k.c.text_muted),
                ),
        );
    }
    panel
}

#[cfg(test)]
mod tests {
    use super::single_line;

    #[test]
    fn multiline_commands_render_on_one_line() {
        assert_eq!(single_line("echo a\necho b\tc\r\n"), "echo a echo b c  ");
    }
}
