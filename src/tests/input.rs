use super::*;

#[test]
fn command_c_clears_selection_and_later_plain_click_is_not_stale_cmd_click() {
    let mut rt = runtime_with_selection();
    assert!(rt.state.pane().selection.is_some());

    rt.key(command_c());
    rt.frame(0.0);
    assert!(rt.state.pane().selection.is_none());
    assert!(rt.state.sel_anchor.is_none());

    rt.state.pane_mut().selection = Some(Selection {
        anchor: (0, 0),
        head: (4, 0),
    });
    rt.frame(0.0);
    let (x, y) = rt.find("grid-0").expect("terminal grid");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    assert!(rt.state.pane().selection.is_none());
}

#[test]
fn bar_and_underline_carets_are_not_double_offset() {
    assert_caret_alignment(CursorShape::Bar, Caret::Bar);
    assert_caret_alignment(CursorShape::Underline, Caret::Underline);
}

#[test]
fn capture_sends_tab_to_terminal_but_lets_settings_focus_navigation_work() {
    let mut rt = configured_runtime();
    rt.frame(0.0);

    rt.state.pane_mut().session.written.clear();
    rt.key(KeyEvent {
        key: Key::Tab,
        mods: Mods::default(),
    });
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state
            .pane()
            .session
            .written
            .iter()
            .any(|bytes| bytes == b"\t")
    );
    assert!(
        focused_element(&rt).is_none(),
        "terminal Tab must not move focus into the tab bar"
    );
    rt.key(KeyEvent {
        key: Key::Tab,
        mods: Mods {
            shift: true,
            ..Mods::default()
        },
    });
    rt.frame(2.0 / 60.0);
    assert!(
        rt.state
            .pane()
            .session
            .written
            .iter()
            .any(|bytes| bytes == b"\x1b[Z")
    );
    assert!(
        focused_element(&rt).is_none(),
        "terminal Shift+Tab must not move focus into the tab bar"
    );

    rt.key(command_key(Key::Command(',')));
    rt.frame(3.0 / 60.0);
    assert!(rt.state.settings_window.is_some());
    assert!(rt.shared_window_keys().contains(&"settings"));

    rt.with_window("settings", |settings| {
        settings.frame(3.5 / 60.0);
        settings.key(KeyEvent {
            key: Key::Tab,
            mods: Mods::default(),
        });
        settings.frame(4.0 / 60.0);
        let (_, path) = focused_element(settings).expect("Settings should own focus traversal");
        assert!(
            path.contains("settings"),
            "Settings focus landed outside the window: {path}"
        );
    })
    .expect("settings shared window");

    rt.state.pane_mut().session.written.clear();
    for (frame, (key, expected)) in [
        (Key::Left, b"\x01".as_slice()),
        (Key::Right, b"\x05".as_slice()),
        (Key::Backspace, b"\x15".as_slice()),
    ]
    .into_iter()
    .enumerate()
    {
        rt.key(command_key(key));
        rt.frame((6.0 + frame as f64) / 60.0);
        assert!(
            rt.state
                .pane()
                .session
                .written
                .iter()
                .any(|bytes| bytes.as_slice() == expected),
            "Cmd key did not write {expected:?}"
        );
    }
}

#[test]
fn smooth_scrolling_toggle_controls_momentum_scrollback() {
    for smooth in [true, false] {
        let mut rt = configured_runtime();
        let mut bytes = Vec::new();
        for line in 0..120 {
            bytes.extend_from_slice(format!("line {line:03}\r\n").as_bytes());
        }
        rt.state.pane_mut().session.feed(&bytes);
        rt.state.refresh();
        rt.state.config.smooth_scrolling = smooth;
        rt.state.scroll_accum = 0.0;
        for frame in 0..4 {
            rt.frame(frame as f64 / 60.0);
        }
        let (x, y) = rt.find("grid-0").expect("terminal grid");
        let before = rt.state.pane().session.scrolled_back();

        rt.wheel_event(
            rune::WheelEvent::new(0.0, 51.0)
                .at(x, y)
                .precise(true)
                .momentum(true),
        );
        rt.frame(5.0 / 60.0);
        let after = rt.state.pane().session.scrolled_back();
        if smooth {
            assert!(
                after > before,
                "smooth scrolling should keep momentum scrolling"
            );
        } else {
            assert_eq!(
                after, before,
                "crisp scrolling should ignore momentum coasting"
            );
        }
    }
}

#[test]
fn ime_preedit_and_commit_update_search() {
    let mut rt = configured_runtime();
    rt.state.search = Some(Search::default());
    rt.frame(0.0);

    rt.ime(rune::Ime::Enabled);
    rt.ime(rune::Ime::Preedit(
        String::from("´"),
        Some((2, 2)),
        Vec::new(),
    ));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.ime_preedit.as_deref(), Some("´"));
    assert!(rt.find("ime-preedit-0").is_some());

    rt.ime(rune::Ime::Commit(String::from("á")));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.ime_preedit, None);
    assert!(rt.find("ime-preedit-0").is_none());
    assert_eq!(
        rt.state.search.as_ref().map(|search| search.query.as_str()),
        Some("á")
    );
}

#[test]
fn command_up_without_prompt_blocks_falls_back_to_history_top() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        for line in 0..60 {
            s.pane_mut()
                .session
                .feed(format!("line-{line}\r\n").as_bytes());
        }
        s.pane_mut().session.scroll_to(usize::MAX);
        s.refresh();
    });
    rt.key(KeyEvent {
        key: Key::Up,
        mods: Mods {
            cmd: true,
            ..Mods::default()
        },
    });
    rt.invalidate();
    rt.frame(0.0);
    assert_eq!(rt.state.panes[0].session.viewport_top(), 0);
}

#[test]
fn command_option_arrows_focus_directionally_without_wrapping_or_shell_input() {
    let mut rt = nested_pane_runtime();
    fn set_focus_rects(s: &mut State, active: usize) {
        s.panes[0].grid = [0.0, 0.0, 200.0, 200.0];
        s.panes[1].grid = [213.0, 0.0, 200.0, 100.0];
        s.panes[2].grid = [213.0, 113.0, 200.0, 87.0];
        s.active = active;
    }
    let alt = pane_mods(false, false, true);
    let written_before: usize = rt
        .state
        .panes
        .iter()
        .map(|pane| pane.session.written.len())
        .sum();
    let tap = |rt: &mut rune::Runtime<State>, active, key: Key| {
        rt.update(|s, _| set_focus_rects(s, active));
        rt.key(KeyEvent { key, mods: alt });
        rt.frame(0.0);
    };

    tap(&mut rt, 2, Key::Up);
    assert_eq!(rt.state.active, 1, "up moves to the overlapping upper pane");
    tap(&mut rt, 1, Key::Down);
    assert_eq!(rt.state.active, 2);
    tap(&mut rt, 2, Key::Left);
    assert_eq!(rt.state.active, 0);
    tap(&mut rt, 0, Key::Right);
    assert_eq!(rt.state.active, 1);

    tap(&mut rt, 1, Key::Right);
    assert_eq!(rt.state.active, 1, "no wrap at the right edge");
    tap(&mut rt, 1, Key::Up);
    assert_eq!(rt.state.active, 1, "no wrap at the top edge");
    tap(&mut rt, 2, Key::Down);
    assert_eq!(rt.state.active, 2, "no wrap at the bottom edge");
    tap(&mut rt, 0, Key::Left);
    assert_eq!(rt.state.active, 0, "no wrap at the left edge");
    let written_after: usize = rt
        .state
        .panes
        .iter()
        .map(|pane| pane.session.written.len())
        .sum();
    assert_eq!(
        written_after, written_before,
        "focus shortcuts did not reach the shell"
    );
}

#[test]
fn command_control_arrows_resize_columns_and_rows() {
    let mut rt = nested_pane_runtime();
    let ctrl = pane_mods(false, true, false);
    rt.update(|s, _| s.focus(0));
    settle_panes(&mut rt);
    let before_left = element_rect(&rt, "grid-0")[2];
    let before_right = element_rect(&rt, "grid-1")[2];
    press_pane_key(&mut rt, Key::Right, ctrl);
    let after_left = element_rect(&rt, "grid-0")[2];
    let after_right = element_rect(&rt, "grid-1")[2];
    assert!(
        after_left > before_left,
        "left grows: {before_left} -> {after_left}"
    );
    assert!(after_right < before_right, "right shrinks");

    rt.update(|s, _| s.focus(1));
    settle_panes(&mut rt);
    let before_top = element_rect(&rt, "grid-1")[3];
    let before_bottom = element_rect(&rt, "grid-2")[3];
    press_pane_key(&mut rt, Key::Down, ctrl);
    assert!(
        element_rect(&rt, "grid-1")[3] > before_top,
        "top grows downward"
    );
    assert!(
        element_rect(&rt, "grid-2")[3] < before_bottom,
        "bottom shrinks"
    );
}

#[test]
fn inline_history_completion_yields_to_a_shell_drawn_suggestion() {
    let mut state = State::new();
    state.history = crate::terminal::history::HistoryCache::from_commands(vec!["codex run".into()]);
    state.pane_mut().session.type_input(b"c");
    state.pane_mut().session.feed(b"c");
    // zsh-autosuggestions has already ghosted its own completion after the cursor.
    state.pane_mut().session.feed(b"argo run");
    state.refresh();
    let mut rt = rune::Runtime::new(state, view, (900.0, 560.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(
        rt.find("suggest-0").is_none(),
        "no kern ghost over the shell's suggestion"
    );
}

#[test]
fn inline_history_completion_shows_and_accepts_with_tab() {
    let mut state = State::new();
    state.history = crate::terminal::history::HistoryCache::from_commands(vec![
        "cd Documents/Developer/landing-pages/linen".into(),
    ]);
    state.pane_mut().session.type_input(b"cd Docume");
    // The shell echoes the line before the ghost text is drawn at the cursor.
    state.pane_mut().session.feed(b"cd Docume");
    state.refresh();
    let mut rt = rune::Runtime::new(state, view, (900.0, 560.0), rune::Env::new(true, 1.0));
    rt.on_key = Some(on_key);
    rt.frame(0.0);
    assert!(
        rt.find("suggest-0").is_some(),
        "ghost suggestion should be drawn"
    );
    rt.key(KeyEvent {
        key: Key::Tab,
        mods: Mods::default(),
    });
    rt.frame(0.0);
    assert_eq!(
        rt.state.pane().session.typed_line(),
        "cd Documents/Developer/landing-pages/linen"
    );
    rt.state
        .pane_mut()
        .session
        .feed(b"nts/Developer/landing-pages/linen");
    rt.state.refresh();
    rt.frame(0.0);
    assert!(
        rt.find("suggest-0").is_none(),
        "accepted suggestion disappears"
    );
}
