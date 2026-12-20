use super::*;

#[test]
fn command_shift_p_opens_palette_and_enter_runs_plugin_command() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        load_demo_plugins(s);
    });
    rt.frame(0.0);
    assert!(rt.find("command-palette").is_none());

    rt.key(command_shift_p());
    rt.frame(1.0 / 60.0);
    assert!(
        rt.find("command-palette").is_some(),
        "palette overlay renders"
    );
    assert_eq!(
        rt.state.palette.as_ref().map(|p| p.query.as_str()),
        Some("")
    );

    // Typing filters the entries down to the plugin command.
    for key in [
        text_key("h"),
        text_key("e"),
        text_key("l"),
        text_key("l"),
        text_key("o"),
    ] {
        rt.key(key);
    }
    rt.frame(2.0 / 60.0);
    assert_eq!(
        rt.state.palette.as_ref().map(|p| p.query.as_str()),
        Some("hello")
    );
    let entries = crate::input::palette_entries(&rt.state);
    assert_eq!(entries.len(), 1, "only Insert Hello survives the filter");

    rt.key(bare_key(Key::Enter));
    rt.frame(3.0 / 60.0);
    assert!(rt.state.palette.is_none(), "palette closes after Enter");
    assert!(
        rt.state
            .pane()
            .session
            .written
            .iter()
            .any(|bytes| bytes == b"hello-from-plugin\n"),
        "the Lua command wrote to the pty: {:?}",
        rt.state.pane().session.written
    );
}

#[test]
fn palette_escape_closes_without_running() {
    let mut rt = configured_runtime();
    rt.update(|s, _| load_demo_plugins(s));
    rt.key(command_shift_p());
    rt.frame(0.0);
    assert!(rt.find("command-palette").is_some());
    rt.key(bare_key(Key::Escape));
    rt.frame(1.0 / 60.0);
    assert!(rt.find("command-palette").is_none());
    assert!(rt.state.palette.is_none());
}

#[test]
fn plugin_list_modal_renders_and_enter_selects() {
    let mut rt = configured_runtime();
    open_list_modal(&mut rt);
    rt.frame(0.0);
    assert!(rt.state.plugin_modal.is_some());
    assert!(rt.find("plugin-modal").is_some(), "modal overlay renders");
    assert!(rt.find("plugin-modal-item-0").is_some());
    assert!(rt.find("plugin-modal-item-1").is_some());

    // Down moves the highlight, Enter picks "beta".
    rt.key(bare_key(Key::Down));
    rt.key(bare_key(Key::Enter));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.plugin_modal.is_none(), "modal closes on select");
    let logs = rt.state.plugins.logs("modal-demo");
    assert!(
        logs.iter().any(|entry| entry.message == "picked:beta"),
        "lua on_select fired with beta: {logs:?}"
    );
}

#[test]
fn plugin_list_modal_click_selects_item() {
    let mut rt = configured_runtime();
    open_list_modal(&mut rt);
    rt.frame(0.0);
    let (x, y) = rt.find("plugin-modal-item-0").expect("first item row");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    let logs = rt.state.plugins.logs("modal-demo");
    assert!(
        logs.iter().any(|entry| entry.message == "picked:alpha"),
        "clicking the row fires on_select: {logs:?}"
    );
}

#[test]
fn plugin_input_modal_submits_typed_text() {
    let mut rt = configured_runtime();
    rt.update(|s, tx| {
        let _ = s.plugins.load_inline(
            "input-demo",
            r#"
            kern.commands.register({ id = "i.open", title = "Open Input", run = function()
                kern.ui.open_modal({
                    id = "i1", kind = "input", title = "Name",
                    placeholder = "type here",
                    on_submit = function(e) kern.log.info("submitted:" .. tostring(e.text)) end,
                })
            end })
            "#,
            &[],
        );
        s.refresh_plugin_snapshot();
        s.plugins.run_command("i.open", None);
        let effects = s.plugins.take_effects();
        s.apply_plugin_effects(effects, tx);
    });
    rt.frame(0.0);
    assert!(rt.find("plugin-modal").is_some());

    for key in [text_key("h"), text_key("i")] {
        rt.key(key);
    }
    rt.key(bare_key(Key::Enter));
    rt.frame(1.0 / 60.0);
    let logs = rt.state.plugins.logs("input-demo");
    assert!(
        logs.iter().any(|entry| entry.message == "submitted:hi"),
        "lua on_submit received the typed text: {logs:?}"
    );
}

#[test]
fn plugin_badges_render_in_header_and_sidebar() {
    let mut rt = configured_runtime();
    rt.update(|s, _| load_demo_plugins(s));
    rt.frame(0.0);
    assert!(
        rt.find("header-badge-demo-badge").is_some(),
        "header badge pill renders"
    );
    assert!(
        rt.find("sidebar-badge-0-demo-sb").is_some(),
        "sidebar badge pill renders"
    );
}

#[test]
fn stacked_tab_icons_track_counts_and_focus_in_both_tab_modes() {
    let mut sidebar_rt = configured_runtime();
    assert_stacked_tab_icons(&mut sidebar_rt, "sidebar-app-icon-0", "sidebar-tab-0");

    let mut horizontal_rt = configured_runtime();
    horizontal_rt.update(|s, _| {
        s.config.tab_layout = TabLayout::Horizontal;
        s.scene_tab_layout = None;
    });
    settle_panes(&mut horizontal_rt);
    assert!(horizontal_rt.find("horizontal-tab-bar").is_some());
    assert_stacked_tab_icons(&mut horizontal_rt, "tab-app-icon-0", "tab-0");
}

#[test]
fn app_icon_transitions_animate_on_tab_switch_and_poll_change() {
    let mut rt = configured_runtime();
    rt.update(|s, tx| {
        s.config.sidebar = true;
        s.pane_mut().title = String::from("kern-terminal");
        s.pane_mut().session.title = String::from("kern-terminal");
        s.new_tab();
        s.pane_mut().title = String::from("claude");
        s.pane_mut().session.title = String::from("claude");
        s.select_group(0);
        tx.settle();
    });
    // Settle past the initial frame so transitions are armed.
    rt.frame(0.0);
    rt.frame(0.1);

    let element = |rt: &rune::Runtime<State>, key: &str| {
        rt.elements()
            .into_iter()
            .find(|el| el.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing element {key}"))
    };

    // 1) Switching tabs animates the session-header icon smoothly mid-flight.
    rt.update(|s, tx| {
        s.select_group(1);
        tx.animated();
    });
    rt.frame(0.15);
    let mid_header = element(&rt, "header-app-icon-glyph-claude");
    assert!(
        mid_header.opacity > 0.0 && mid_header.opacity < 0.98,
        "header icon should crossfade mid-flight, got opacity={}",
        mid_header.opacity
    );
    assert!(
        mid_header.scale < 0.99,
        "header icon should scale in mid-flight, got scale={}",
        mid_header.scale
    );
    // Advance until settled.
    for step in 1..=30 {
        rt.frame(0.15 + step as f64 / 60.0);
    }
    let settled_header = element(&rt, "header-app-icon-glyph-claude");
    assert!(settled_header.opacity > 0.99 && settled_header.scale > 0.99);

    // 2) A process/title change detected inside poll() also animates BOTH sidebar and header icons.
    rt.update(|s, tx| {
        s.pane_mut().session.title = String::from("opencode");
        tx.live_only();
    });
    rt.frame(1.0 / 60.0);
    rt.frame(0.05);
    let mid_sidebar = element(&rt, "sidebar-app-icon-1-glyph-opencode");
    let mid_header_poll = element(&rt, "header-app-icon-glyph-opencode");
    assert!(
        mid_sidebar.opacity > 0.0 && mid_sidebar.opacity < 0.98,
        "sidebar icon should animate on poll() change, got opacity={}",
        mid_sidebar.opacity
    );
    assert!(
        mid_header_poll.opacity > 0.0 && mid_header_poll.opacity < 0.98,
        "header icon should animate on poll() change, got opacity={}",
        mid_header_poll.opacity
    );
}

#[test]
fn grok_agent_host_command_shows_grok_icon_in_all_chrome() {
    let mut rt = configured_runtime();
    rt.update(|s, tx| {
        s.config.sidebar = true;
        s.pane_mut().session.set_demo_foreground_command(Some(
            "/Users/me/.grok/downloads/agent-host-2.0.25-macos-x86_64 agent",
        ));
        s.refresh();
        tx.settle();
    });
    rt.frame(0.0);
    settle_panes(&mut rt);

    for mode in [
        TabLayout::Sidebar,
        TabLayout::Horizontal,
        TabLayout::Sidebar,
    ] {
        rt.update(|s, tx| s.set_tab_layout(mode, tx));
        settle_panes(&mut rt);
        let chrome = if mode == TabLayout::Sidebar {
            "sidebar-app-icon-0-glyph-grok"
        } else {
            "tab-app-icon-0-glyph-grok"
        };
        for key in ["header-app-icon-glyph-grok", chrome] {
            assert!(has_key(&rt, key), "missing {key} in {mode:?}");
        }
    }
}

#[test]
fn plugin_status_bar_renders_left_and_right_items() {
    use crate::plugins::StatusItem;
    let state = State::new();
    {
        let mut shared = state.plugins.shared.borrow_mut();
        shared.status_items.insert(
            String::from("clock"),
            StatusItem {
                plugin: String::from("demo"),
                text: String::from("12:00"),
                tone: String::from("info"),
                tooltip: String::new(),
                align: String::from("right"),
                on_click: None,
            },
        );
        shared.status_items.insert(
            String::from("branch"),
            StatusItem {
                plugin: String::from("demo"),
                text: String::from("main"),
                tone: String::new(),
                tooltip: String::from("git branch"),
                align: String::from("left"),
                on_click: None,
            },
        );
    }
    let mut rt = rune::Runtime::new(state, view, (1100.0, 660.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    let clock = rt.find("status-clock").expect("right status item");
    let branch = rt.find("status-branch").expect("left status item");
    assert!(clock.0 > 550.0, "right item sits on the right: {clock:?}");
    assert!(branch.0 < 550.0, "left item sits on the left: {branch:?}");
    assert!(
        clock.1 > 600.0 && branch.1 > 600.0,
        "items sit at the bottom"
    );

    rt.update(|s, _| {
        s.plugins.shared.borrow_mut().status_items.clear();
    });
    rt.frame(0.0);
    assert!(rt.find("status-clock").is_none(), "bar hides when empty");
}
