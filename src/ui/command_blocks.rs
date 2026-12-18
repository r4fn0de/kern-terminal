//! Subtle shell-command annotations over the terminal grid.

use rune::{El, PopupItem, PopupMenu, TextStyle, Tx, el, row, text};
use rune_kit::Kit;

use crate::config::CommandIndicators;
use crate::session::CommandBlock;
use crate::state::{BAR_W, Pane, State};

/// Command chrome belongs to ordinary shell output only. Alternate-screen programs and
/// mouse-aware or foreground applications own their rows and pointer input.
pub(crate) fn available(pane: &Pane) -> bool {
    !pane.session.alt_screen()
        && !pane.session.mouse_tracking()
        && pane.session.foreground_command().is_none()
}

#[derive(Clone)]
pub(crate) struct CommandTarget {
    pane: std::rc::Rc<()>,
    block: usize,
}

pub(crate) fn command_target_id(pane: &Pane, block: usize) -> CommandTarget {
    CommandTarget {
        pane: pane.token.clone(),
        block,
    }
}

pub(crate) fn command_target(pane: &Pane, block: &CommandBlock) -> CommandTarget {
    command_target_id(pane, block.id)
}

fn target_index(s: &State, target: &CommandTarget) -> Option<usize> {
    s.panes.iter().position(|pane| {
        std::rc::Rc::ptr_eq(&pane.token, &target.pane)
            && available(pane)
            && pane
                .session
                .iter_blocks()
                .any(|block| block.id == target.block && block.started && block.end.is_some())
    })
}

fn block(pane: &Pane, id: usize) -> Option<&CommandBlock> {
    pane.session
        .iter_blocks()
        .find(|block| block.id == id && block.started && block.end.is_some())
}

/// The finished started block whose prompt occupies viewport row `row`.
pub(crate) fn prompt_block_at(pane: &Pane, row: u16) -> Option<usize> {
    if !available(pane) {
        return None;
    }
    let absolute = pane.viewport_top_cache + row as usize;
    pane.session
        .iter_blocks()
        .find(|block| block.started && block.end.is_some() && block.prompt == absolute)
        .map(|block| block.id)
}

/// The completed block covering viewport row `row`, including the prompt row of an
/// empty-output command but never the following prompt.
pub(crate) fn context_block_at(pane: &Pane, row: u16) -> Option<usize> {
    if !available(pane) {
        return None;
    }
    let absolute = pane.viewport_top_cache + row as usize;
    pane.session
        .iter_blocks()
        .rev()
        .find(|block| {
            block.started
                && block.end.is_some()
                && (block.prompt == absolute
                    || (absolute >= block.prompt && absolute < block.end.unwrap()))
        })
        .map(|block| block.id)
}

fn occupied_cols(line: &crate::screen::Line) -> u16 {
    let cols = line.offsets.len().saturating_sub(1);
    let mut occupied = 0;
    for col in 0..cols {
        let start = line.offsets[col] as usize;
        let end = line.offsets[col + 1] as usize;
        if line.text[start..end].chars().any(|c| !c.is_whitespace()) {
            let visual_end = line
                .col_starts
                .get(col + 1)
                .copied()
                .unwrap_or(line.col_starts.get(col).copied().unwrap_or(col as u16) + 1);
            occupied = occupied.max(visual_end);
        }
    }
    occupied
}

pub(crate) fn format_elapsed(duration: std::time::Duration) -> String {
    let seconds = duration.as_secs_f32();
    if seconds < 60.0 {
        format!("{seconds:.1}s")
    } else if seconds < 3600.0 {
        let whole = duration.as_secs();
        format!("{}m {:02}s", whole / 60, whole % 60)
    } else {
        let whole = duration.as_secs();
        format!("{}h {:02}m", whole / 3600, (whole / 60) % 60)
    }
}

/// Adds command marks, durations, and the row-local action button to a terminal grid.
pub(crate) fn decorate(mut cell: El, s: &State, index: usize, k: &Kit, line_h: f32) -> El {
    let pane = &s.panes[index];
    if !available(pane) {
        return cell;
    }
    let top = pane.viewport_top_cache;
    let rows = pane.session.rows as usize;
    let cols = pane.session.cols;
    let cw = s.cell[0].max(1.0);
    // Use terminal geometry rather than the previous frame's laid-out rect so first-frame
    // decorations have the same placement as later frames.
    let grid_w = cols as f32 * cw;

    for block in pane
        .session
        .iter_blocks()
        .filter(|block| block.started && block.end.is_some())
    {
        if block.prompt < top || block.prompt >= top + rows {
            continue;
        }
        let screen_y = block.prompt - top;
        let y = screen_y as f32 * line_h;
        let cy = y + (line_h - 9.0) / 2.0;

        match (s.config.command_indicators, block.exit_code) {
            (CommandIndicators::Always, Some(0)) => {
                cell = cell.child(
                    el().key(format!("cmd-success-{index}-{}", block.id))
                        .absolute(-6.0, y + (line_h - 4.0) / 2.0)
                        .size(4.0, 4.0)
                        .radius(2.0)
                        .fill(k.c.success.icon)
                        .label("Command succeeded with exit 0"),
                );
            }
            (CommandIndicators::Always | CommandIndicators::ErrorsOnly, Some(code))
                if code != 0 =>
            {
                cell = cell.child(
                    el().key(format!("cmd-error-{index}-{}", block.id))
                        .absolute(-6.0, cy)
                        .size(3.0, 8.0)
                        .label(format!("Command failed with exit {code}"))
                        .child(
                            el().size(3.0, 9.0)
                                .radius(1.5)
                                .fill(k.c.danger.icon)
                                .a11y_hidden(),
                        ),
                );
            }
            _ => {}
        }

        let mut reserved = 0.0;
        if let Some(elapsed) = block.elapsed
            && elapsed >= std::time::Duration::from_secs(2)
            && line_h >= 14.0
        {
            let label = format_elapsed(elapsed);
            let width = label.chars().count() as f32 * 7.0 + 8.0;
            let x = grid_w - BAR_W - 8.0 - width;
            let occupied = pane
                .screen
                .lines
                .get(screen_y)
                .map(occupied_cols)
                .unwrap_or(cols);
            if x > occupied as f32 * cw + 8.0 {
                cell = cell.child(
                    row()
                        .key(format!("cmd-duration-slot-{index}-{}", block.id))
                        .absolute(x, y + (line_h - 14.0).max(0.0) / 2.0)
                        .size(width, 14.0)
                        .justify_end()
                        .child(
                            text(label)
                                .key(format!("cmd-duration-{index}-{}", block.id))
                                .font(TextStyle::new(11.0, 450.0))
                                .color(k.c.text_muted),
                        ),
                );
                reserved = width + 4.0;
            }
        }

        if pane.hovered_prompt == Some(block.id) {
            let key = format!("cmd-actions-{index}-{}", block.id);
            let x = (grid_w - BAR_W - 28.0 - reserved).max(4.0);
            let occupied = pane
                .screen
                .lines
                .get(screen_y)
                .map(occupied_cols)
                .unwrap_or(cols);
            if line_h < 14.0 || x <= occupied as f32 * cw + 8.0 {
                continue;
            }
            let button_h = line_h.min(18.0);
            let menu_target = command_target(pane, block);
            let anchor = key.clone();
            cell = cell.child(
                el().key(key)
                    .absolute(x, y + (line_h - button_h) / 2.0)
                    .size(22.0, button_h)
                    .center()
                    .radius(5.0)
                    .fill(k.c.layer_01.alpha(0.86))
                    .border(1.0, k.c.border_muted)
                    .label("Command actions")
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        s.open_command_menu(menu_target.clone(), anchor.clone(), tx);
                    })
                    .child(
                        text("…")
                            .font(TextStyle::new(12.0, 650.0))
                            .color(k.c.text_muted),
                    ),
            );
        }
    }
    cell
}

fn safe_rerun(command: &str) -> bool {
    !command.is_empty() && !command.chars().any(char::is_control)
}

fn output_text(s: &mut State, pane_index: usize, block_id: usize) -> Option<String> {
    let text = s.panes[pane_index].session.block_text(block_id)?;
    (!text.trim().is_empty()).then_some(text)
}

fn menu_state(s: &mut State, target: &CommandTarget) -> Option<(usize, bool, bool, bool)> {
    let index = target_index(s, target)?;
    let command_block = block(&s.panes[index], target.block)?;
    let command = command_block.command.clone();
    let has_command = command
        .as_deref()
        .is_some_and(|command| !command.is_empty());
    let has_output = command_block
        .end
        .is_some_and(|end| end > command_block.start);
    let rerun_command = command.as_deref().is_some_and(safe_rerun);
    let idle = available(&s.panes[index])
        && s.panes[index]
            .session
            .iter_blocks()
            .next_back()
            .is_some_and(|latest| latest.end.is_none() && !latest.started);
    let rerun = rerun_command && idle;
    Some((index, has_command, has_output, rerun))
}

impl State {
    /// Opens the actions menu for one completed command. `anchor` is a key or point accepted
    /// by Rune's popup-menu anchor conversion.
    pub(crate) fn open_command_menu(
        &mut self,
        target: CommandTarget,
        anchor: impl Into<rune::PopupAnchor>,
        tx: &mut Tx,
    ) {
        let Some((index, has_command, has_output, rerun)) = menu_state(self, &target) else {
            self.notify_action("No finished command yet", tx);
            return;
        };
        self.focus(index);
        let menu = PopupMenu::new()
            .item(PopupItem::new("copy-command", "Copy Command").enabled(has_command))
            .item(PopupItem::new("copy-output", "Copy Output").enabled(has_output))
            .item(PopupItem::new("select-output", "Select Output").enabled(has_output))
            .separator()
            .item(PopupItem::new("run-again", "Run Again…").enabled(rerun));
        tx.popup_menu(menu, anchor, move |s: &mut State, picked, tx| {
            let Some(picked) = picked else { return };
            let Some(index) = target_index(s, &target) else {
                s.notify_action("Command is no longer available", tx);
                return;
            };
            s.focus(index);
            match picked {
                "copy-command" => {
                    let command = block(&s.panes[index], target.block)
                        .and_then(|block| block.command.clone());
                    if let Some(command) = command.filter(|command| !command.is_empty()) {
                        tx.copy(command);
                        s.notify_action("Command copied", tx);
                    }
                }
                "copy-output" => {
                    if let Some(output) = output_text(s, index, target.block) {
                        tx.copy(output);
                        s.notify_action("Output copied", tx);
                    } else {
                        s.notify_action("No output to copy", tx);
                    }
                }
                "select-output" => {
                    if let Some(output) = output_text(s, index, target.block)
                        && let Some((start, end)) = block(&s.panes[index], target.block)
                            .map(|block| (block.start, block.end.unwrap_or(block.start)))
                    {
                        let pane = &mut s.panes[index];
                        pane.selection = None;
                        pane.block_selection = Some((start, end, output));
                        s.sel_anchor = None;
                        if index == s.active {
                            s.refresh();
                        }
                        s.notify_action("Output selected", tx);
                    } else {
                        s.notify_action("No output to select", tx);
                    }
                }
                "run-again" => {
                    let command = block(&s.panes[index], target.block)
                        .and_then(|block| block.command.clone())
                        .filter(|command| safe_rerun(command));
                    let idle = available(&s.panes[index])
                        && s.panes[index]
                            .session
                            .iter_blocks()
                            .next_back()
                            .is_some_and(|latest| latest.end.is_none() && !latest.started);
                    if let (Some(command), true) = (command, idle) {
                        s.panes[index].session.paste(&command);
                        s.notify_action("Review the command and press Return", tx);
                    } else {
                        s.notify_action("Cannot safely rerun this command", tx);
                    }
                }
                _ => {}
            }
        });
    }

    /// Opens the actions menu for the active pane's newest completed command.
    pub(crate) fn open_last_command_menu(&mut self, tx: &mut Tx) {
        let pane = &self.panes[self.active];
        let Some(command_block) = pane
            .session
            .iter_blocks()
            .rev()
            .find(|block| block.started && block.end.is_some())
        else {
            self.notify_action("No finished command yet", tx);
            return;
        };
        let target = command_target(pane, command_block);
        let anchor = format!("grid-{}", self.active);
        self.open_command_menu(target, anchor, tx);
    }
}
