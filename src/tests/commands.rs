use super::*;

#[test]
fn routine_copy_shows_no_notice_and_important_notice_renders_and_clears() {
    let mut rt = configured_runtime();
    rt.state.pane_mut().session.feed(b"hello");
    rt.state.refresh();
    rt.state.pane_mut().selection = Some(Selection {
        anchor: (0, 0),
        head: (4, 0),
    });
    rt.frame(0.0);

    rt.key(command_c());
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.notice, None, "copy is routine and stays quiet");

    rt.state.notice = Some((
        1,
        "Session disconnected".to_string(),
        std::time::Instant::now(),
        true,
    ));
    rt.frame(1.0 / 60.0);
    assert!(
        rt.find("notice-1").is_some(),
        "error toast key is in the view tree"
    );

    if let Some((_, _, at, _)) = &mut rt.state.notice {
        *at = std::time::Instant::now() - std::time::Duration::from_secs(5);
    }
    rt.frame(5.0);
    assert_eq!(rt.state.notice, None);
}

#[test]
fn jump_prompt_moves_between_command_prompts_and_copy_helpers_read_blocks() {
    let mut state = State::new();
    feed_command_blocks(&mut state.panes[0].session, 3, 40);
    state.refresh();
    let rows = state.panes[0].session.prompt_rows();
    assert!(rows.len() >= 4, "missing prompt rows: {rows:?}");
    let third = rows[2];
    let second = rows[1];

    assert!(state.jump_prompt(-1));
    assert_eq!(state.panes[0].session.viewport_top(), third);
    assert!(state.jump_prompt(-1));
    assert_eq!(state.panes[0].session.viewport_top(), second);
    assert!(state.jump_prompt(1));
    assert_eq!(state.panes[0].session.viewport_top(), third);
    assert!(state.jump_prompt(1));
    let forward = state.panes[0].session.viewport_top();
    assert!(forward > third, "forward jump did not advance: {forward}");
    assert!(state.jump_prompt(1));
    let bottom = state.panes[0].session.viewport_top();
    assert!(bottom >= forward);

    assert_eq!(state.last_command_text().as_deref(), Some("cmd2"));
    let output = state.last_command_output().unwrap();
    assert!(
        output.contains("out-2-0"),
        "missing first output line: {output:?}"
    );
    assert!(
        output.contains("out-2-39"),
        "missing last output line: {output:?}"
    );
}

#[test]
fn prompt_redraw_does_not_replace_last_output() {
    let mut state = State::new();
    feed_command_blocks(&mut state.panes[0].session, 1, 1);
    assert_eq!(state.last_command_output().as_deref(), Some("out-0-0\n"));

    state.panes[0]
        .session
        .feed(b"$\r\n\x1b]133;A\x07\x1b]133;A\x07");
    assert_eq!(state.panes[0].session.blocks().len(), 2);
    assert_eq!(state.last_command_output().as_deref(), Some("out-0-0\n"));

    state.panes[0].session.feed(b"\x1b]133;C\x07");
    assert_eq!(state.last_command_text(), None);
}

#[test]
fn alt_screen_tui_background_extends_to_card_surface() {
    let mut rt = configured_runtime();
    rt.frame(0.0);
    rt.frame(0.0);
    rt.update(|s, _| {
        let cols = s.pane().session.cols;
        let rows = s.pane().session.rows;
        let bytes = format!(
            "\x1b[?1049h\x1b[48;2;0;0;0m\x1b[1;1H \x1b[1;{cols}H \x1b[{rows};1H \x1b[{rows};{cols}H "
        );
        let bytes = bytes.into_bytes();
        s.pane_mut().session.feed(&bytes);
        s.refresh();
    });
    rt.frame(0.0);
    let default_bg = rt.state.pane().screen.default_bg;
    assert_eq!(
        crate::ui::terminal::tui_surface_bg(rt.state.pane(), default_bg),
        Some([0, 0, 0]),
        "black alternate-screen corners should become the card surface"
    );

    rt.update(|s, _| {
        s.pane_mut().session.feed(b"\x1b[?1049l");
        s.refresh();
    });
    rt.frame(0.0);
    let default_bg = rt.state.pane().screen.default_bg;
    assert_eq!(
        crate::ui::terminal::tui_surface_bg(rt.state.pane(), default_bg),
        None,
        "leaving the alternate screen should restore the themed card surface"
    );
}

#[test]
fn osc11_background_adapts_terminal_card_surface() {
    let mut rt = configured_runtime();
    rt.frame(0.0);
    rt.update(|s, _| {
        let (fg, bg, cursor, ansi) = crate::config::theme::terminal_theme_bytes(true);
        s.pane_mut().session.apply_theme(true, fg, bg, cursor, ansi);
        s.refresh();
    });
    let themed_default = rt.state.pane().screen.default_bg;
    assert_eq!(themed_default, [35, 35, 40]);
    rt.update(|s, _| {
        s.pane_mut().session.feed(b"\x1b]11;rgb:12/34/56\x07");
        s.refresh();
    });
    assert_eq!(rt.state.pane().screen.default_bg, [18, 52, 86]);
    assert_eq!(
        crate::ui::terminal::tui_surface_bg(rt.state.pane(), themed_default),
        Some([18, 52, 86]),
        "OSC 11 should replace the themed terminal card surface"
    );
}

#[test]
fn finished_commands_show_marks_and_duration_but_idle_prompt_does_not() {
    fn has_duration(rt: &rune::Runtime<State>) -> bool {
        rt.elements().iter().any(|element| {
            element.key.as_deref() == Some("cmd-duration-0-3")
                && element.text.as_deref() == Some("12.4s")
        })
    }

    let mut rt = command_visual_runtime();
    assert!(
        !has_key(&rt, "cmd-success-0-1"),
        "errors-only hides success"
    );
    assert!(has_key(&rt, "cmd-error-0-2"));
    assert!(
        !has_key(&rt, "cmd-success-0-3"),
        "errors-only hides success"
    );
    assert!(has_duration(&rt), "duration remains in errors-only mode");

    rt.update(|s, _| {
        s.update_config(|config| config.command_indicators = CommandIndicators::Always)
    });
    rt.frame(1.0 / 60.0);
    assert!(has_key(&rt, "cmd-success-0-1"));
    assert!(has_key(&rt, "cmd-error-0-2"));
    assert!(has_key(&rt, "cmd-success-0-3"));
    assert!(has_duration(&rt), "duration remains in always mode");
    assert!(
        !has_key(&rt, "cmd-success-0-4"),
        "the unstarted prompt has no mark"
    );

    rt.update(|s, _| {
        s.update_config(|config| config.command_indicators = CommandIndicators::Never)
    });
    rt.frame(2.0 / 60.0);
    assert!(!has_key(&rt, "cmd-success-0-1"));
    assert!(!has_key(&rt, "cmd-error-0-2"));
    assert!(!has_key(&rt, "cmd-success-0-3"));
    assert!(has_duration(&rt), "duration remains in never mode");
}

#[test]
fn command_marks_are_suppressed_on_alt_screen_and_mouse_tracking() {
    for sequence in [b"\x1b[?1049h".as_slice(), b"\x1b[?1000h".as_slice()] {
        let mut rt = command_visual_runtime();
        rt.update(|s, _| {
            s.pane_mut().session.feed(sequence);
            s.pane_mut().session.flush_events_for_test();
            s.refresh();
        });
        for step in 1..=20 {
            rt.frame(step as f64 / 60.0);
        }
        assert!(
            rt.elements().iter().all(|element| !element
                .key
                .as_deref()
                .is_some_and(|key| key.starts_with("cmd-"))),
            "command chrome hidden for {sequence:?}"
        );
    }
}

#[test]
fn hovering_prompt_reveals_actions_and_copy_command_uses_the_menu() {
    let clip = rune::clipboard::memory();
    let mut rt = command_visual_runtime();
    rt.use_clipboard(&clip);
    let (x, y) = rt.find("row-0-0").expect("first prompt row");
    rt.pointer_move(x, y);
    rt.frame(0.0);
    assert_eq!(rt.state.pane().hovered_prompt, Some(1));
    let (x, y) = rt.find("cmd-actions-0-1").expect("hover command actions");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    let menu = rt.popup_menu().expect("command menu");
    assert!(menu_item(menu, "copy-command").is_enabled());
    assert!(menu_item(menu, "copy-output").is_enabled());
    assert!(menu_item(menu, "run-again").is_enabled());
    rt.resolve_popup(Some("copy-command")).unwrap();
    rt.frame(0.0);
    assert_eq!(clip.text().as_deref().map(String::as_str), Some("ls src"));

    rt.pointer_move(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(2.0 / 60.0);
    rt.resolve_popup(Some("copy-output")).unwrap();
    rt.frame(3.0 / 60.0);
    assert_eq!(
        clip.text().as_deref().map(String::as_str),
        Some(
            "main.rs ui.rs
"
        )
    );

    rt.pointer_move(5.0, 5.0);
    for step in 4..=24 {
        rt.frame(step as f64 / 60.0);
    }
    assert_eq!(rt.state.pane().hovered_prompt, None);
    assert!(!has_key(&rt, "cmd-actions-0-1"));
}

#[test]
fn command_actions_do_not_cover_a_long_filled_prompt() {
    let mut state = State::new();
    let prompt = format!("$ {}", "x".repeat(76));
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"\x1b]133;A\x07");
    bytes.extend_from_slice(prompt.as_bytes());
    bytes.extend_from_slice(b"\r\n\x1b]133;C\x07done\r\n\x1b]133;D;0\x07\x1b]133;A\x07$ ");
    state.pane_mut().session.feed(&bytes);
    state.refresh();
    let mut rt = rune::Runtime::new(state, view, (900.0, 560.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);

    let (x, y) = rt.find("row-0-0").expect("filled prompt row");
    rt.pointer_move(x, y);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.pane().hovered_prompt, Some(1));
    assert!(
        !has_key(&rt, "cmd-actions-0-1"),
        "the actions button is omitted instead of covering prompt text"
    );
}

#[test]
fn secondary_press_in_output_targets_that_command_menu() {
    let mut rt = command_visual_runtime();
    let (x, y) = rt.find("row-0-1").expect("first output row");
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.frame(0.0);
    let menu = rt.popup_menu().expect("context command menu");
    assert_eq!(menu_item(menu, "copy-command").title(), "Copy Command");
    assert!(menu_item(menu, "run-again").is_enabled());
}

#[test]
fn select_output_covers_scrollback_and_copy_or_click_clears_it() {
    let clip = rune::clipboard::memory();
    let mut state = State::new();
    feed_multiline_command(&mut state);
    let mut rt = rune::Runtime::new(state, view, (900.0, 560.0), rune::Env::new(true, 1.0));
    rt.on_key = Some(on_key);
    rt.use_clipboard(&clip);
    rt.frame(0.0);

    open_last_menu(&mut rt);
    rt.resolve_popup(Some("copy-output")).unwrap();
    rt.frame(0.0);
    let copied = clip
        .text()
        .as_deref()
        .map(String::as_str)
        .unwrap_or_default()
        .to_owned();
    assert!(copied.starts_with(
        "line-00
"
    ));
    assert!(
        copied.contains(
            "line-44
"
        ),
        "copy output includes scrollback beyond one viewport"
    );

    open_last_menu(&mut rt);
    rt.resolve_popup(Some("select-output")).unwrap();
    rt.frame(0.0);
    let selected = rt.state.selected_text();
    assert!(selected.starts_with("line-00\n"));
    assert!(
        selected.contains("line-44\n"),
        "selection includes output beyond one viewport"
    );
    let (id, _) = rt
        .state
        .pane()
        .block_selection
        .clone()
        .expect("block selection");
    let block = rt.state.pane().session.block(id).expect("selected block");
    let end = block.end.expect("finished selected block");
    assert!(end > block.start + rt.state.rows() as usize);

    rt.update(|s, _| {
        s.pane_mut().session.scroll_to(0);
        s.refresh();
    });
    rt.frame(0.0);
    assert!(
        rt.state.pane().block_selection.is_some(),
        "scrolling keeps the captured selection"
    );
    assert_eq!(
        crate::ui::terminal::row_selection(rt.state.pane(), 1),
        Some((0, rt.state.pane().session.cols)),
        "output rows paint as selected after scrolling back to the top"
    );
    assert_eq!(
        crate::ui::terminal::row_selection(rt.state.pane(), 0),
        None,
        "the prompt row itself is not part of the output selection"
    );

    rt.key(command_c());
    rt.frame(0.0);
    assert_eq!(
        clip.text().as_deref().map(String::len),
        Some(selected.len())
    );
    assert!(
        rt.state.pane().block_selection.is_none(),
        "Cmd+C clears the block selection"
    );

    open_last_menu(&mut rt);
    rt.resolve_popup(Some("select-output")).unwrap();
    rt.frame(0.0);
    assert!(rt.state.pane().block_selection.is_some());
    let (x, y) = rt.find("row-0-0").expect("terminal row");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    assert!(
        rt.state.pane().block_selection.is_none(),
        "ordinary click clears it"
    );
}

#[test]
fn block_selection_and_hover_expire_when_their_rows_are_pruned() {
    let mut state = State::new();
    feed_multiline_command(&mut state);
    let id = state
        .pane()
        .session
        .iter_blocks()
        .rev()
        .find(|block| block.started && block.end.is_some())
        .expect("finished block")
        .id;
    state.pane_mut().block_selection = Some((id, String::from("retained copy")));
    state.pane_mut().hovered_prompt = Some(id);
    state.pane_mut().refresh_screen();
    assert!(state.pane().block_selection.is_some());
    assert!(state.pane().hovered_prompt.is_some());

    state.pane_mut().session.apply_scrollback(None, Some(80));
    for n in 0..600 {
        state
            .pane_mut()
            .session
            .feed(format!("expiry-filler-{n}\r\n").as_bytes());
    }
    state.pane_mut().refresh_screen();

    assert!(state.pane().block_selection.is_none());
    assert!(state.pane().hovered_prompt.is_none());
    assert!(state.pane().session.block(id).is_none());
}

#[test]
fn select_output_is_cleared_when_alt_screen_starts() {
    let mut state = State::new();
    feed_multiline_command(&mut state);
    let mut rt = rune::Runtime::new(state, view, (900.0, 560.0), rune::Env::new(true, 1.0));
    rt.on_key = Some(on_key);
    rt.frame(0.0);

    open_last_menu(&mut rt);
    rt.resolve_popup(Some("select-output")).unwrap();
    rt.frame(1.0 / 60.0);
    assert!(rt.state.pane().block_selection.is_some());

    rt.update(|s, _| {
        s.pane_mut().session.feed(b"\x1b[?1049h");
        s.pane_mut().session.flush_events_for_test();
        s.refresh();
    });
    rt.frame(2.0 / 60.0);
    assert!(
        rt.state.pane().block_selection.is_none(),
        "entering the alternate screen clears command selection"
    );
    assert!(rt.state.pane().hovered_prompt.is_none());
}

#[test]
fn empty_output_disables_copy_and_select_output() {
    let mut state = State::new();
    state.pane_mut().session.feed(
        b"\x1b]133;A\x07$ true\r\n\x1b]133;C;cmdline_url=true\x07\x1b]133;D;0\x07\x1b]133;A\x07$ ",
    );
    state.refresh();
    let mut rt = rune::Runtime::new(state, view, (900.0, 560.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    open_last_menu(&mut rt);
    let menu = rt.popup_menu().unwrap();
    assert!(!menu_item(menu, "copy-output").is_enabled());
    assert!(!menu_item(menu, "select-output").is_enabled());
}

#[test]
fn unsafe_run_again_is_disabled_and_safe_run_again_only_inserts_for_review() {
    let mut state = State::new();
    state.pane_mut().session.feed(
        b"\x1b]133;A\x07$ echo\r\n\x1b]133;C;cmdline_url=echo%0Ahi\x07done\r\n\x1b]133;D;0\x07\x1b]133;A\x07$ ",
    );
    state.refresh();
    let mut rt = rune::Runtime::new(state, view, (900.0, 560.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    open_last_menu(&mut rt);
    assert!(!menu_item(rt.popup_menu().unwrap(), "run-again").is_enabled());
    rt.resolve_popup(None).unwrap();
    rt.frame(0.0);

    let mut rt = command_visual_runtime();
    rt.update(|s, _| {
        // The newest finished command is `cargo test`; the current prompt is idle.
        assert!(
            s.pane()
                .session
                .iter_blocks()
                .next_back()
                .is_some_and(|block| !block.started)
        );
    });
    open_last_menu(&mut rt);
    assert!(menu_item(rt.popup_menu().unwrap(), "run-again").is_enabled());
    rt.resolve_popup(Some("run-again")).unwrap();
    rt.frame(0.0);
    let written: Vec<u8> = rt.state.pane().session.written.concat();
    assert!(
        written
            .windows(b"cargo test".len())
            .any(|window| window == b"cargo test"),
        "command is inserted for review: {written:?}"
    );
    assert!(
        !written
            .windows(b"cargo test\r".len())
            .any(|window| window == b"cargo test\r")
            && !written
                .windows(b"cargo test\n".len())
                .any(|window| window == b"cargo test\n"),
        "no Return is synthesized"
    );
}

#[test]
fn poll_clear_invalidates_row_dependent_ui_state_and_search() {
    let mut state = State::new();
    for n in 0..30 {
        state
            .pane_mut()
            .session
            .feed(format!("needle-{n}\r\n").as_bytes());
    }
    state.refresh();
    state.pane_mut().selection = Some(Selection {
        anchor: (0, 0),
        head: (4, 0),
    });
    state.pane_mut().block_selection = Some((1, String::from("stale")));
    state.pane_mut().hovered_prompt = Some(1);
    state.search = Some(crate::app::state::Search {
        query: String::from("needle"),
        hits: vec![0],
        scanned: String::from("needle"),
        ..crate::app::state::Search::default()
    });
    state.matches = vec![(0, 0, 3)];
    state.pane_mut().session.feed(b"\x1b[3J\x1b[H\x1b[2J");

    let mut rt = rune::Runtime::new(state, view, (900.0, 560.0), rune::Env::new(true, 1.0));
    rt.update(|s, tx| {
        poll(s, 0.0, tx);
    });

    assert!(rt.state.pane().selection.is_none());
    assert!(rt.state.pane().block_selection.is_none());
    assert!(rt.state.pane().hovered_prompt.is_none());
    let search = rt.state.search.as_ref().expect("search remains open");
    assert!(search.hits.is_empty());
    assert!(search.scanned.is_empty());
    assert!(rt.state.matches.is_empty());
}

#[test]
fn poll_consumes_long_command_completion_even_when_active() {
    let mut state = State::new();
    state
        .pane_mut()
        .session
        .feed(b"\x1b]133;A\x07$ long\r\n\x1b]133;C\x07");
    state
        .pane_mut()
        .session
        .backdate_command_start_for_scene(std::time::Duration::from_secs(11));
    state.pane_mut().session.feed(b"done\r\n\x1b]133;D;0\x07");
    assert!(
        state
            .pane()
            .session
            .completed_long_command_pending_for_test()
    );
    let mut rt = rune::Runtime::new(state, view, (900.0, 560.0), rune::Env::new(true, 1.0));
    rt.update(|s, tx| {
        poll(s, 0.0, tx);
    });
    assert!(
        !rt.state
            .pane()
            .session
            .completed_long_command_pending_for_test()
    );
}

#[test]
fn command_chrome_is_suppressed_for_a_foreground_program() {
    let mut rt = command_visual_runtime();
    rt.update(|s, _| {
        s.pane_mut()
            .session
            .set_demo_foreground_command(Some("less"));
    });
    for step in 1..=20 {
        rt.frame(step as f64 / 60.0);
    }
    assert!(
        rt.elements().iter().all(|element| !element
            .key
            .as_deref()
            .is_some_and(|key| key.starts_with("cmd-"))),
        "command chrome hidden while a foreground program owns the shell"
    );
}
