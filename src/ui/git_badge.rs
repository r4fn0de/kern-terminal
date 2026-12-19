//! The compact Git badge shown in pane chrome: branch with optional worktree suffix, dirty
//! count and upstream divergence, plus a native menu to copy the branch name or open the
//! repository. All data comes from `git_status::GitMonitor`; this file never touches the
//! filesystem.

use rune::tok::TextStyle;
use rune::{Color, El, LineCap, PopupItem, PopupMenu, Shape, Tx, canvas, row, text};

use crate::git_status::GitStatus;
use crate::state::State;
use crate::theme::ChromePalette;

fn badge_font() -> TextStyle {
    TextStyle::new(11.5, 500.0)
}

fn branch_icon(color: Color) -> El {
    canvas(
        Shape::new()
            .stroke_svg(
                "M4 2.5 V9.5 M4 9.5 A2 2 0 1 1 3.99 9.49 M4 2.5 A1.5 1.5 0 1 1 3.99 2.49 M4 5.5 C7 5.5 9 6.5 10 8.5 M10 9.5 A2 2 0 1 1 9.99 9.49",
                1.25,
                LineCap::Round,
                color,
            )
            .view_box(14.0, 14.0),
    )
    .w(11.0)
    .h(11.0)
    .a11y_hidden()
}

fn describe(status: &GitStatus) -> String {
    let mut parts = vec![format!("Repository {}", status.root)];
    if let Some(worktree) = &status.worktree {
        parts.push(format!("worktree {worktree}"));
    }
    match &status.branch {
        Some(branch) => parts.push(format!("branch {branch}")),
        None if status.head.is_empty() => parts.push(String::from("detached HEAD")),
        None => parts.push(format!("detached at {}", status.head)),
    }
    parts.push(if status.changed == 0 {
        String::from("working tree clean")
    } else {
        format!(
            "{} changed {}",
            status.changed,
            if status.changed == 1 { "file" } else { "files" }
        )
    });
    if let Some(upstream) = &status.upstream {
        let divergence = match status.divergence {
            Some((0, 0)) => String::from("up to date"),
            Some((ahead, 0)) if ahead > 0 => format!("{ahead} ahead"),
            Some((0, behind)) if behind > 0 => format!("{behind} behind"),
            Some((ahead, behind)) => format!("{ahead} ahead, {behind} behind"),
            _ => String::from("divergence unknown"),
        };
        parts.push(format!("{upstream}: {divergence}"));
    } else {
        parts.push(String::from("no upstream"));
    }
    parts.join(" · ")
}

/// The badge for one pane, or `None` when its cwd is not inside a repository. `available` is
/// the width budget in points: the branch name truncates first, the badge degrades to
/// icon-only below the room needed for a useful label, and disappears entirely only when even
/// the icon would displace neighboring controls.
pub(crate) fn git_badge(
    s: &State,
    index: usize,
    pal: &ChromePalette,
    available: f32,
) -> Option<El> {
    let pane = s.panes.get(index)?;
    let status = s.git.get(pane.session.cwd())?;
    if available < 24.0 {
        return None;
    }

    // Branch first so a long worktree name can never mask it.
    let name = match (&status.branch, &status.worktree) {
        (Some(branch), Some(worktree)) => format!("{branch} · {worktree}"),
        (Some(branch), None) => branch.clone(),
        (None, Some(worktree)) => format!("@{} · {worktree}", status.head),
        (None, None) => format!("@{}", status.head),
    };
    let mut counters = String::new();
    if status.changed > 0 {
        counters.push_str(&format!(" • {}", status.changed));
    }
    if let Some((ahead, behind)) = status.divergence {
        if ahead > 0 {
            counters.push_str(&format!(" ↑{ahead}"));
        }
        if behind > 0 {
            counters.push_str(&format!(" ↓{behind}"));
        }
    }
    // Icon, padding and gaps take ~28pt; a useful label needs the counters plus at least a
    // few characters of branch name on top of that.
    let counters_width = if counters.is_empty() {
        0.0
    } else {
        rune::text::measure(&counters, &[], badge_font(), None).0 + 4.0
    };
    let icon_only = available < 28.0 + counters_width + 32.0;

    let motion_id = pane.motion_id;
    let cwd = pane.session.cwd().map(str::to_string);
    let expected_branch = status.branch.clone();
    let description = describe(status);
    let mut badge = row()
        .key(format!("git-badge-{motion_id}"))
        .h(22.0)
        .max_w(available)
        .px(5.0)
        .center_y()
        .gap(4.0)
        .radius(6.0)
        .shrink()
        .min_w(0.0)
        .hover(pal.row_hover)
        .press(pal.row_press)
        .role("button")
        .focusable(true)
        .label(format!("Git, {description}"))
        .help(description.clone())
        .child(branch_icon(pal.text_muted));
    if !icon_only {
        badge = badge.child(
            text(name)
                .font(badge_font())
                .color(pal.text_muted)
                .truncate()
                .shrink()
                .min_w(0.0),
        );
        if !counters.is_empty() {
            badge = badge.child(text(counters).font(badge_font()).color(pal.text_muted));
        }
    }

    let menu_key = format!("git-badge-{motion_id}");
    let info = describe(status);
    badge = badge.on_press(move |_: &mut State, tx: &mut Tx| {
        let mut menu = PopupMenu::new();
        if icon_only {
            for part in info.split(" · ") {
                menu = menu.item(PopupItem::new(format!("info-{part}"), part).enabled(false));
            }
            menu = menu.separator();
        }
        let detached = expected_branch.is_none();
        menu = menu
            .item(PopupItem::new("copy-branch", "Copy Branch Name").enabled(!detached))
            .item(PopupItem::new(
                "open-repository",
                "Open Repository in Finder",
            ));
        let menu_key = menu_key.clone();
        let cwd = cwd.clone();
        let expected_branch = expected_branch.clone();
        tx.popup_menu(menu, menu_key, move |s: &mut State, picked, tx| {
            let Some(picked) = picked else { return };
            // Resolve the same pane by its stable id and path; a stale target is a no-op.
            let Some(pane) = s.panes.iter().find(|pane| pane.motion_id == motion_id) else {
                return;
            };
            if pane.session.cwd() != cwd.as_deref() {
                return;
            }
            let Some(status) = s.git.get(pane.session.cwd()) else {
                return;
            };
            match picked {
                "copy-branch" => {
                    // Never copy a different branch than the one the menu was opened for.
                    if status.branch != expected_branch {
                        return;
                    }
                    let Some(branch) = &status.branch else { return };
                    tx.copy(branch.clone());
                    s.notify_action("Branch name copied", tx);
                }
                "open-repository" => crate::platform::open_path(&status.root),
                _ => {}
            }
        });
    });
    Some(badge)
}
