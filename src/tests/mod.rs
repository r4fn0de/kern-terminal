use rune::{AppSpec, Key, KeyEvent, Mods};

use crate::app::input::{on_ime, on_key, on_key_capture};
use crate::app::pane_layout::{Axis, Layout};
use crate::app::poll::poll;
use crate::app::scenes::{load_demo_plugins, spec};
use crate::app::state::{Search, Selection, State};
use crate::app::view::view;
use crate::config::{CommandIndicators, CursorShape, TabLayout, ThemeMode};
use crate::terminal::screen::Caret;
use crate::ui::settings::SettingsSection;
use crate::ui::terminal::terminal_line_height;

mod agent_center;
mod agent_chat;
mod commands;
mod git;
mod history;
mod input;
mod ipc;
mod pane_motion;
mod panes;
mod persistence;
mod plugins;
mod settings;
mod sidebar;
mod workspace;

fn runtime_with_selection() -> rune::Runtime<State> {
    let mut state = State::new();
    state.pane_mut().session.feed(b"hello");
    state.refresh();
    state.pane_mut().selection = Some(Selection {
        anchor: (0, 0),
        head: (4, 0),
    });
    let mut rt = rune::Runtime::new(state, view, (900.0, 560.0), rune::Env::new(true, 1.0));
    rt.on_key = Some(on_key);
    rt.frame(0.0);
    rt
}

#[test]
fn block_elements_selected_after_ascii_prefix() {
    let mut state = State::new();
    state
        .pane_mut()
        .session
        .feed("A\u{2580}\u{2584}\u{2588}X".as_bytes());
    state.refresh();
    state.pane_mut().selection = Some(Selection {
        anchor: (1, 0),
        head: (3, 0),
    });
    let mut rt = rune::Runtime::new(state, view, (900.0, 560.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);

    assert!(rt.find("row-0-0").is_some(), "terminal row renders");
    assert_eq!(rt.state.selected_text(), "\u{2580}\u{2584}\u{2588}");
}

fn command_c() -> KeyEvent {
    KeyEvent {
        key: Key::Command('c'),
        mods: Mods {
            cmd: true,
            logo: true,
            ..Mods::default()
        },
    }
}

fn configured_runtime() -> rune::Runtime<State> {
    let spec = AppSpec::<State> {
        setup: None,
        ..spec()
    };
    let mut rt = rune::App::new(spec)
        .on_key_capture(on_key_capture)
        .on_ime(on_ime)
        .headless_runtime((900.0, 560.0), rune::Env::new(true, 1.0));
    // Match the real window's traffic lights at x=14: 14 + 2*23 + 14.
    rt.set_titlebar_inset(74.0);
    rt
}

fn element_rect(rt: &rune::Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("missing element {key}"))
        .rect
}

fn assert_caret_alignment(style: CursorShape, caret: Caret) {
    let mut state = State::new();
    state.config.cursor_style = style;
    state.pane_mut().session.apply_cursor_prefs(style, true);
    // CSI 0 q is the terminal's reset-to-default cursor-style sequence.
    state.pane_mut().session.feed(b"\x1b[0 qhi");
    state.refresh();
    assert_eq!(state.pane().screen.caret, caret);

    let mut rt = rune::Runtime::new(state, view, (900.0, 560.0), rune::Env::new(true, 1.0));
    for frame in 0..8 {
        rt.frame(frame as f64 / 60.0);
    }

    let grid = rt.state.pane().grid;
    let (x, y) = rt.state.pane().screen.cursor.expect("a visible cursor");
    let line_h = terminal_line_height(
        rt.state.config.font_size,
        rt.state.zoom,
        rt.state.config.line_height,
    );
    let expected = [
        grid[0] + x as f32 * rt.state.cell[0],
        grid[1] + y as f32 * line_h,
        rt.state.cell[0],
        line_h,
    ];
    let rect = element_rect(&rt, "caret-0");
    for index in 0..4 {
        assert!(
            (rect[index] - expected[index]).abs() < 0.01,
            "caret rect {rect:?} should sit on the cursor cell {expected:?}"
        );
    }
}

fn focused_element(rt: &rune::Runtime<State>) -> Option<(Option<String>, String)> {
    rt.elements()
        .into_iter()
        .find(|element| element.focused)
        .map(|element| (element.key.clone(), element.path.clone()))
}

fn command_key(key: Key) -> KeyEvent {
    KeyEvent {
        key,
        mods: Mods {
            cmd: true,
            logo: true,
            ..Mods::default()
        },
    }
}

fn feed_command_blocks(session: &mut crate::terminal::Session, commands: usize, lines: usize) {
    session.feed(b"\x1b]133;A\x07");
    for command in 0..commands {
        let mut bytes =
            format!("$ cmd{command}\r\n\x1b]133;C;cmdline_url=cmd{command}\x07").into_bytes();
        for line in 0..lines {
            bytes.extend_from_slice(format!("out-{command}-{line}\r\n").as_bytes());
        }
        bytes.extend_from_slice(b"\x1b]133;D;0\x07\x1b]133;A\x07");
        session.feed(&bytes);
    }
}

fn git_fixture(
    cwd: &str,
    branch: Option<&str>,
    worktree: Option<&str>,
) -> crate::platform::git_status::GitStatus {
    crate::platform::git_status::GitStatus {
        root: cwd.to_string(),
        branch: branch.map(str::to_string),
        head: String::from("a1b2c3d"),
        changed: 2,
        upstream: branch.map(|name| format!("origin/{name}")),
        divergence: Some((2, 1)),
        worktree: worktree.map(str::to_string),
    }
}

fn git_runtime(cwd: &str, status: crate::platform::git_status::GitStatus) -> rune::Runtime<State> {
    let cwd = cwd.to_string();
    let mut rt = configured_runtime();
    rt.update(move |s, _| {
        s.pane_mut().session.seed_cwd(Some(&cwd));
        s.git.insert_fixture(&cwd, status);
        s.refresh();
    });
    settle_panes(&mut rt);
    rt
}

fn motion_ids(s: &State) -> Vec<u64> {
    s.panes.iter().map(|pane| pane.motion_id).collect()
}

fn slots_in_group(s: &State, group: usize) -> Vec<(u64, usize)> {
    let mut slots: Vec<(u64, usize)> = s
        .panes
        .iter()
        .filter(|pane| pane.group == group)
        .map(|pane| (pane.motion_id, pane.slot))
        .collect();
    slots.sort_by_key(|(_, slot)| *slot);
    slots
}

/// Drags from one window point to another in steps past the 5pt threshold, with frames so
/// hover hints settle. Ends holding the button down at the target.
fn drag_to(rt: &mut rune::Runtime<State>, from: (f32, f32), to: (f32, f32)) {
    rt.pointer_down(from.0, from.1);
    rt.frame(1.0 / 60.0);
    for step in 1..=4 {
        let x = from.0 + (to.0 - from.0) * step as f32 / 4.0;
        let y = from.1 + (to.1 - from.1) * step as f32 / 4.0;
        rt.pointer_move(x, y);
        rt.frame(1.0 / 60.0);
    }
}

fn center(rect: [f32; 4]) -> (f32, f32) {
    (rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0)
}

fn three_tab_runtime() -> rune::Runtime<State> {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.new_tab();
        s.new_tab();
    });
    settle_panes(&mut rt);
    rt
}

fn pane_mods(shift: bool, ctrl: bool, alt: bool) -> Mods {
    Mods {
        cmd: true,
        logo: true,
        shift,
        ctrl,
        alt,
    }
}

fn settle_panes(rt: &mut rune::Runtime<State>) {
    rt.invalidate();
    for _ in 0..45 {
        rt.frame(1.0 / 60.0);
    }
}

fn press_pane_key(rt: &mut rune::Runtime<State>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    settle_panes(rt);
}

fn nested_pane_runtime() -> rune::Runtime<State> {
    let mut rt = configured_runtime();
    press_pane_key(&mut rt, Key::Command('d'), pane_mods(false, false, false));
    press_pane_key(
        &mut rt,
        Key::Text(String::from("D")),
        pane_mods(true, false, false),
    );
    rt
}

fn card_rects_by_x(rt: &rune::Runtime<State>, count: usize) -> Vec<[f32; 4]> {
    let mut rects: Vec<_> = (0..count)
        .map(|id| element_rect(rt, &format!("pane-card-{id}")))
        .collect();
    rects.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    rects
}

fn assert_even_geometry(rects: &[[f32; 4]], axis: usize) {
    let first = rects[0][axis];
    for rect in rects {
        assert!(
            (rect[axis] - first).abs() < 0.1,
            "cards do not have equal extents along axis {axis}: {rects:?}"
        );
    }
    for pair in rects.windows(2) {
        let gap = if axis == 2 {
            pair[1][0] - (pair[0][0] + pair[0][2])
        } else {
            pair[1][1] - (pair[0][1] + pair[0][3])
        };
        assert!((gap - 6.0).abs() < 0.1, "gap is not 6 pt: {rects:?}");
    }
}

fn text_key(text: &str) -> KeyEvent {
    KeyEvent {
        key: Key::Text(text.to_string()),
        mods: Mods::default(),
    }
}

fn bare_key(key: Key) -> KeyEvent {
    KeyEvent {
        key,
        mods: Mods::default(),
    }
}

fn command_shift_p() -> KeyEvent {
    KeyEvent {
        key: Key::Text(String::from("p")),
        mods: Mods {
            cmd: true,
            shift: true,
            logo: true,
            ..Mods::default()
        },
    }
}

fn open_list_modal(rt: &mut rune::Runtime<State>) {
    rt.update(|s, tx| {
        let _ = s.plugins.load_inline(
            "modal-demo",
            r#"
            kern.commands.register({ id = "m.open", title = "Open Modal", run = function()
                kern.ui.open_modal({
                    id = "m1", kind = "list", title = "Pick one",
                    items = { "alpha", "beta" },
                    on_select = function(e) kern.log.info("picked:" .. tostring(e.item)) end,
                    on_cancel = function() kern.log.info("cancelled") end,
                })
            end })
            "#,
            &[],
        );
        s.refresh_plugin_snapshot();
        s.plugins.run_command("m.open", None);
        let effects = s.plugins.take_effects();
        s.apply_plugin_effects(effects, tx);
    });
}

fn split_and_settle(rt: &mut rune::Runtime<State>) {
    rt.update(|s, _| s.split());
    settle_panes(rt);
}

fn assert_stacked_tab_icons(rt: &mut rune::Runtime<State>, slot: &str, row_key: &str) {
    settle_panes(rt);
    assert!(has_key(rt, slot), "front icon is present for one pane");
    assert!(!has_key(rt, &format!("{slot}-back-1")));
    let front_path = rt
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(slot))
        .expect("single-pane front icon")
        .path;

    rt.update(|s, _| s.split());
    rt.frame(1.0 / 60.0);
    let fronts: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|element| element.key.as_deref() == Some(slot))
        .collect();
    assert_eq!(
        fronts.len(),
        1,
        "splitting must not remount the front badge: {fronts:?}"
    );
    assert!(!fronts[0].exiting);
    assert_eq!(
        fronts[0].path, front_path,
        "the front badge stays at the same tree position as backplates appear"
    );
    settle_panes(rt);
    assert!(has_key(rt, &format!("{slot}-back-1")));
    assert!(!has_key(rt, &format!("{slot}-back-2")));

    split_and_settle(rt);
    assert!(has_key(rt, &format!("{slot}-back-1")));
    assert!(has_key(rt, &format!("{slot}-back-2")));

    split_and_settle(rt);
    assert!(has_key(rt, &format!("{slot}-back-1")));
    assert!(has_key(rt, &format!("{slot}-back-2")));
    assert!(has_key(rt, slot), "the front badge keeps its stable key");

    let row = element_rect(rt, row_key);
    let row_element = rt
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(row_key))
        .expect("tab row element");
    assert!(
        row_element
            .label
            .as_deref()
            .is_some_and(|label| label.contains("4 panes")),
        "pane count remains accessible: {:?}",
        row_element.label
    );
    assert!(
        rt.elements().iter().all(|element| {
            !element
                .text
                .as_deref()
                .is_some_and(|text| text.contains("(4)"))
        }),
        "the visual tab title does not use a parenthesized pane count"
    );

    let stack = element_rect(rt, &format!("{slot}-stack"));
    assert!(
        (stack[2] - 26.0).abs() < 0.1 || (stack[2] - 28.0).abs() < 0.1,
        "two 5 pt backplate offsets reserve stack width: {stack:?}"
    );
    let expected_title = rt.state.tab_display_title(0);
    let title = rt
        .elements()
        .into_iter()
        .find(|element| {
            element.text.as_deref() == Some(expected_title.as_str())
                && element.rect[0] < row[0] + row[2]
                && element.rect[0] + element.rect[2] > row[0]
                && element.rect[1] < row[1] + row[3]
                && element.rect[1] + element.rect[3] > row[1]
        })
        .unwrap_or_else(|| {
            let near: Vec<_> = rt
                .elements()
                .into_iter()
                .filter(|element| {
                    element.rect[0] < row[0] + row[2]
                        && element.rect[0] + element.rect[2] > row[0]
                        && element.rect[1] < row[1] + row[3]
                        && element.rect[1] + element.rect[3] > row[1]
                })
                .map(|element| {
                    format!(
                        "key={:?} text={:?} rect={:?}",
                        element.key, element.text, element.rect
                    )
                })
                .collect();
            panic!("visible shell tab title; row {row:?}; near {near:#?}")
        });
    assert!(
        title.rect[0] >= stack[0] + stack[2] + 5.0,
        "title overlaps the stacked icon: stack {stack:?}, title {:?}",
        title.rect
    );

    rt.update(|s, _| {
        let active = s.active;
        s.panes[active]
            .session
            .set_demo_foreground_command(Some("nvim"));
    });
    settle_panes(rt);
    assert!(
        has_key(rt, &format!("{slot}-glyph-neovim")),
        "the front badge follows the focused pane"
    );
    rt.update(|s, _| s.focus(0));
    settle_panes(rt);
    assert!(
        has_key(rt, &format!("{slot}-glyph-shell")),
        "the front badge changes when focus moves back to the shell pane"
    );

    while rt.state.panes.len() > 1 {
        rt.update(|s, _| s.close_pane());
        settle_panes(rt);
    }
    assert!(has_key(rt, slot));
    assert!(!has_key(rt, &format!("{slot}-back-1")));
    assert!(!has_key(rt, &format!("{slot}-back-2")));
}

fn command_visual_runtime() -> rune::Runtime<State> {
    let mut state = State::new();
    {
        let session = &mut state.pane_mut().session;
        session.feed(
            b"\x1b]133;A\x07$ ls src\r\n\x1b]133;C;cmdline_url=ls%20src\x07main.rs ui.rs\r\n\x1b]133;D;0\x07\x1b]133;A\x07",
        );
        session.feed(
            b"$ cargo check\r\n\x1b]133;C;cmdline_url=cargo%20check\x07error[E0308]: mismatched types\r\n\x1b]133;D;1\x07\x1b]133;A\x07",
        );
        session.feed(b"$ cargo test\r\n\x1b]133;C;cmdline_url=cargo%20test\x07");
        session.backdate_command_start_for_scene(std::time::Duration::from_millis(12_400));
        session.feed(
            b"running 168 tests\r\ntest result: ok. 168 passed\r\n\x1b]133;D;0\x07\x1b]133;A\x07$ ",
        );
    }
    state.refresh();
    let mut rt = rune::Runtime::new(state, view, (900.0, 560.0), rune::Env::new(true, 1.0));
    rt.on_key = Some(on_key);
    rt.frame(0.0);
    rt
}

fn has_key(rt: &rune::Runtime<State>, key: &str) -> bool {
    rt.elements()
        .iter()
        .any(|element| element.key.as_deref() == Some(key) && !element.exiting)
}

fn menu_item<'a>(menu: &'a rune::PopupMenu, id: &str) -> &'a rune::PopupItem {
    menu.entries()
        .iter()
        .find_map(|entry| match entry {
            rune::PopupEntry::Item(item) if item.id() == id => Some(item),
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing menu item {id}"))
}

fn feed_multiline_command(s: &mut State) {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"\x1b]133;A\x07$ long\r\n\x1b]133;C;cmdline_url=long\x07");
    for n in 0..45 {
        bytes.extend_from_slice(format!("line-{n:02}\r\n").as_bytes());
    }
    bytes.extend_from_slice(b"\x1b]133;D;0\x07\x1b]133;A\x07$ ");
    s.pane_mut().session.feed(&bytes);
    s.refresh();
}

fn open_last_menu(rt: &mut rune::Runtime<State>) {
    rt.update(|s, tx| s.open_last_command_menu(tx));
    rt.frame(0.0);
    assert!(rt.popup_menu().is_some(), "last command menu opens");
}

fn motion_frame(rt: &mut rune::Runtime<State>) {
    rt.frame(1.0 / 60.0);
}

fn settle_motion(rt: &mut rune::Runtime<State>) {
    for _ in 0..60 {
        motion_frame(rt);
    }
}

fn element_motion(rt: &rune::Runtime<State>, key: &str) -> ([f32; 4], [f32; 4], f32, f32, bool) {
    let element = rt
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("missing element {key}"));
    (
        element.rect,
        element.target,
        element.opacity,
        element.scale,
        element.exiting,
    )
}

fn assert_no_exiting_pane_cards(rt: &rune::Runtime<State>) {
    let stale: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|element| {
            element.exiting
                && element
                    .key
                    .as_deref()
                    .is_some_and(|key| key == "card" || key.starts_with("pane-card-"))
        })
        .map(|element| element.key.unwrap_or_default())
        .collect();
    assert!(stale.is_empty(), "stale exiting pane cards: {stale:?}");
}

fn press_motion_key(rt: &mut rune::Runtime<State>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    motion_frame(rt);
}

fn enter_key(shift: bool) -> KeyEvent {
    KeyEvent {
        key: Key::Enter,
        mods: Mods {
            shift,
            ..Mods::default()
        },
    }
}

/// A state whose control socket exists, so `use_persistence` is on: socket in a private
/// tempdir, nothing environmental mutated.
fn persistent_state() -> (State, tempfile::TempDir) {
    let dir = tempfile::TempDir::new().expect("tempdir");
    let waker: rune::Waker = std::sync::Arc::new(|| {});
    let server = crate::ipc::Server::start_at(dir.path().join("kern.sock"), waker)
        .expect("test control socket");
    let mut state = State::new();
    state.ipc = Some(server);
    (state, dir)
}

/// Builds a workspace pane entry carrying a session id.
fn saved_persistent(cwd: &str, id: &str) -> crate::app::workspace::SavedPane {
    crate::app::workspace::SavedPane {
        cwd: Some(cwd.to_string()),
        weight: 1.0,
        resume: None,
        session_id: Some(id.to_string()),
    }
}
