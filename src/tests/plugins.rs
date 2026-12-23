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
    let entries = crate::app::input::palette_entries(&rt.state);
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
fn tab_switch_lands_icons_immediately_but_process_changes_still_animate() {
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
    let glyphs = |rt: &rune::Runtime<State>, prefix: &str| {
        rt.elements()
            .into_iter()
            .filter(|el| el.key.as_deref().is_some_and(|key| key.starts_with(prefix)))
            .count()
    };

    // 1) Tab switches land icons at full opacity and scale immediately: no crossfade,
    // no exiting glyph, exactly one glyph — in both layouts, by keyboard-less selection
    // and real clicks alike.
    for mode in [TabLayout::Sidebar, TabLayout::Horizontal] {
        rt.update(|s, tx| s.set_tab_layout(mode, tx));
        settle_panes(&mut rt);
        let chrome = |group: usize, kind: &str| {
            if mode == TabLayout::Sidebar {
                format!("sidebar-app-icon-{group}-glyph-{kind}")
            } else {
                format!("tab-app-icon-{group}-glyph-{kind}")
            }
        };
        for (group, kind) in [(1, "claude"), (0, "shell"), (1, "claude")] {
            rt.update(|s, tx| {
                s.select_group(group);
                tx.animated();
            });
            for _ in 0..3 {
                rt.frame(1.0 / 60.0);
                let glyph = element(&rt, &format!("header-app-icon-glyph-{kind}"));
                assert!(
                    !glyph.exiting && glyph.opacity > 0.999 && (glyph.scale - 1.0).abs() < 0.001,
                    "{kind} {glyph:?}"
                );
                assert_eq!(glyphs(&rt, "header-app-icon-glyph-"), 1);
                let row = element(&rt, &chrome(group, kind));
                assert!(
                    !row.exiting && row.opacity > 0.999 && (row.scale - 1.0).abs() < 0.001,
                    "{kind} row {row:?}"
                );
            }
        }
        // Real clicks on the strip land instantly too.
        let (key, group, kind) = if mode == TabLayout::Sidebar {
            ("sidebar-tab-0", 0, "shell")
        } else {
            ("tab-0", 0, "shell")
        };
        let (x, y) = rt.find(key).expect("row to click");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        let glyph = element(&rt, &format!("header-app-icon-glyph-{kind}"));
        assert!(
            !glyph.exiting && glyph.opacity > 0.999 && (glyph.scale - 1.0).abs() < 0.001,
            "clicked {kind} {glyph:?}"
        );
        assert_eq!(glyphs(&rt, "header-app-icon-glyph-"), 1);
        assert_eq!(rt.state.active_group(), group);
    }

    // 2) A process/title change detected inside poll() still animates BOTH icons.
    rt.update(|s, tx| {
        s.set_tab_layout(TabLayout::Sidebar, tx);
    });
    settle_panes(&mut rt);
    rt.update(|s, tx| {
        s.select_group(1);
        tx.animated();
    });
    settle_panes(&mut rt);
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
fn agent_console_tracks_the_supported_agents_and_sends_a_prompt() {
    let mut rt = configured_runtime();
    rt.update(|s, tx| {
        let _ = s.plugins.load_inline(
            "agent-console",
            include_str!("../../examples/plugins/agent-console/init.lua"),
            &[
                crate::plugins::Permission::Commands,
                crate::plugins::Permission::Events,
                crate::plugins::Permission::Keybindings,
                crate::plugins::Permission::PtyWrite,
                crate::plugins::Permission::Ui,
            ],
        );
        s.refresh_plugin_snapshot();
        // Four panes, one per supported agent, each announcing an attention state.
        for _ in 0..3 {
            s.split();
        }
        for (pane, app, title) in [
            (0, serde_json::Value::Null, "π - storefront"),
            (1, serde_json::json!("oh-my-pi"), "omp"),
            (2, serde_json::json!("codex"), "codex"),
            (3, serde_json::json!("claude"), "Claude Code"),
        ] {
            s.plugins.emit_event(
                "program_status",
                serde_json::json!({
                    "pane": pane, "tab": 0, "state": "Waiting for answer",
                    "title": title, "app": app, "msg": serde_json::Value::Null,
                }),
            );
        }
        let effects = s.plugins.take_effects();
        s.apply_plugin_effects(effects, tx);
        s.refresh_plugin_snapshot();
        s.plugins.run_command("agent-console.open", None);
        let effects = s.plugins.take_effects();
        s.apply_plugin_effects(effects, tx);
    });
    rt.frame(0.0);
    assert_eq!(
        rt.state
            .plugins
            .header_badges()
            .first()
            .map(|(_, badge)| badge.text.as_str()),
        Some("4 agents"),
        "every supported agent counts toward the badge"
    );
    let items = rt
        .state
        .plugin_modal
        .as_ref()
        .expect("console modal")
        .spec
        .items
        .clone();
    for agent in ["Pi", "OMP", "Codex", "Claude Code"] {
        assert!(
            items.iter().any(|item| item.contains(agent)),
            "{agent} listed: {items:?}"
        );
    }

    // Pick the first agent (Pi, pane 0): its chat panel docks with the transcript.
    rt.key(bare_key(Key::Enter));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.plugin_modal.is_none(), "the list closes on select");
    assert!(rt.find("plugin-panel").is_some(), "the chat panel opens");
    for key in [text_key("h"), text_key("i")] {
        rt.key(key);
    }
    rt.key(bare_key(Key::Enter));
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state.panes[0]
            .session
            .written
            .iter()
            .any(|bytes| bytes == b"hi\n"),
        "the message reaches the agent's pty: {:?}",
        rt.state.panes[0].session.written
    );
    let lines = &rt
        .state
        .plugin_panel
        .as_ref()
        .expect("chat panel")
        .spec
        .lines;
    assert!(
        lines
            .iter()
            .any(|line| line.text == "hi" && line.role == "user"),
        "the sent message joins the transcript as a user entry: {lines:?}"
    );
}

#[test]
fn panes_activity_and_program_status_are_readable_from_lua() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        let _ = s.plugins.load_inline(
            "status-demo",
            r#"
            kern.commands.register({ id = "st.read", title = "Read", run = function()
                local activity = kern.panes.activity(0)
                local program = kern.panes.program_status(0)
                kern.log.info("activity:" .. tostring(activity and activity.state)
                    .. ":" .. tostring(activity and activity.progress))
                kern.log.info("program:" .. tostring(program and program.state)
                    .. ":" .. tostring(program and program.app))
            end })
            "#,
            &[crate::plugins::Permission::Commands],
        );
        // The pane reports working with real progress.
        s.pane_mut()
            .session
            .feed(b"\x1b]7501;state=working:progress=42:app=pi\x07");
        s.pane_mut().session.flush_events_for_test();
        s.refresh_plugin_snapshot();
        s.plugins.run_command("st.read", None);
    });
    rt.frame(0.0);
    let logs = rt.state.plugins.logs("status-demo");
    assert!(
        logs.iter()
            .any(|entry| entry.message == "activity:working:42"),
        "activity carries state and progress: {logs:?}"
    );
    assert!(
        logs.iter()
            .any(|entry| entry.message == "program:Working:pi"),
        "program status carries its label and identity: {logs:?}"
    );
}

#[test]
fn plugin_panel_streams_lines_submits_and_closes() {
    let mut rt = configured_runtime();
    rt.update(|s, tx| {
        let _ = s.plugins.load_inline(
            "panel-demo",
            r#"
            kern.commands.register({ id = "p.open", title = "Open Panel", run = function()
                kern.ui.open_panel({
                    id = "chat", title = "Chat",
                    lines = {
                        "first",
                        { text = "card", role = "status", tone = "info", badge = "Running" },
                        { text = "live", streaming = true },
                    },
                    placeholder = "Type…",
                    hint = "Enter sends",
                    on_submit = function(e) kern.log.info("submit:" .. tostring(e.text)) end,
                    on_close = function() kern.log.info("closed") end,
                })
            end })
            kern.commands.register({ id = "p.append", title = "Append", run = function()
                kern.ui.update_panel({ title = "Chat 2", append = { "second" } })
            end })
            "#,
            &[
                crate::plugins::Permission::Commands,
                crate::plugins::Permission::Ui,
            ],
        );
        s.refresh_plugin_snapshot();
        s.plugins.run_command("p.open", None);
        let effects = s.plugins.take_effects();
        s.apply_plugin_effects(effects, tx);
    });
    rt.frame(0.0);
    assert!(rt.find("plugin-panel").is_some(), "the panel renders");
    assert!(rt.find("plugin-panel-line-0").is_some());
    assert!(
        rt.find("plugin-panel-line-1").is_some(),
        "a structured status entry renders too"
    );
    assert!(rt.find("plugin-panel-input").is_some());
    assert!(rt.find("plugin-panel-hint").is_some());
    assert!(
        rt.elements()
            .into_iter()
            .any(|element| element.text.as_deref() == Some("live▍")),
        "a streaming entry shows its caret"
    );

    // The plugin streams another line without reopening the panel.
    rt.update(|s, tx| {
        s.plugins.run_command("p.append", None);
        let effects = s.plugins.take_effects();
        s.apply_plugin_effects(effects, tx);
    });
    rt.frame(0.0);
    assert!(
        rt.find("plugin-panel-line-1").is_some(),
        "the appended line renders"
    );
    assert_eq!(
        rt.state
            .plugin_panel
            .as_ref()
            .map(|panel| panel.spec.title.as_str()),
        Some("Chat 2"),
        "the title updates in place"
    );

    // Typing edits the input; Enter submits and keeps the panel open.
    for key in [text_key("h"), text_key("i")] {
        rt.key(key);
    }
    rt.key(bare_key(Key::Enter));
    rt.frame(1.0 / 60.0);
    let logs = rt.state.plugins.logs("panel-demo");
    assert!(
        logs.iter().any(|entry| entry.message == "submit:hi"),
        "the submit callback got the typed text: {logs:?}"
    );
    assert!(rt.state.plugin_panel.is_some(), "submit keeps the panel");
    assert_eq!(
        rt.state
            .plugin_panel
            .as_ref()
            .map(|panel| panel.input.as_str()),
        Some(""),
        "the input clears after submit"
    );

    // Escape closes it and fires on_close.
    rt.key(bare_key(Key::Escape));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.plugin_panel.is_none(), "Escape closes the panel");
    assert!(
        rt.state
            .plugins
            .logs("panel-demo")
            .iter()
            .any(|entry| entry.message == "closed"),
        "the close callback fired"
    );
}

#[test]
fn streaming_process_delivers_lines_and_exit() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        let _ = s.plugins.load_inline(
            "stream-demo",
            r#"
            kern.commands.register({ id = "sp.run", title = "Spawn", run = function()
                local handle = kern.process.spawn("sh", {
                    "-c", "read line; echo got:$line; echo oops >&2; exit 3",
                }, nil, {
                    on_line = function(e)
                        kern.log.info("line:" .. e.stream .. ":" .. e.line)
                    end,
                    on_exit = function(e)
                        kern.log.info("exit:" .. tostring(e.code))
                    end,
                })
                kern.log.info("handle:" .. tostring(handle))
                kern.process.write(handle, "hello\n")
            end })
            "#,
            &[
                crate::plugins::Permission::Commands,
                crate::plugins::Permission::ProcessExec,
            ],
        );
        s.refresh_plugin_snapshot();
        s.plugins.run_command("sp.run", None);
    });
    // Frames drive poll(), which folds the reader threads' events back into Lua.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        rt.frame(1.0 / 60.0);
        if rt
            .state
            .plugins
            .logs("stream-demo")
            .iter()
            .any(|entry| entry.message == "exit:3")
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let logs = rt.state.plugins.logs("stream-demo");
    assert!(
        logs.iter()
            .any(|entry| entry.message == "line:stdout:got:hello"),
        "stdout lines stream to Lua: {logs:?}"
    );
    assert!(
        logs.iter().any(|entry| entry.message == "line:stderr:oops"),
        "stderr lines stream too: {logs:?}"
    );
    assert!(
        logs.iter().any(|entry| entry.message == "exit:3"),
        "the exit callback runs with the code: {logs:?}"
    );
}

#[test]
fn passive_frame_panel_keeps_the_keyboard_until_clicked() {
    let mut rt = configured_runtime();
    rt.update(|s, tx| {
        let _ = s.plugins.load_inline(
            "frame-demo",
            r#"
            kern.commands.register({ id = "f.open", title = "Open", run = function()
                kern.ui.open_panel({
                    id = "frame", title = "Frame", mode = "frame", passive = true,
                    lines = { "hello" }, placeholder = "Type…",
                })
            end })
            "#,
            &[
                crate::plugins::Permission::Commands,
                crate::plugins::Permission::Ui,
            ],
        );
        s.refresh_plugin_snapshot();
        s.plugins.run_command("f.open", None);
        let effects = s.plugins.take_effects();
        s.apply_plugin_effects(effects, tx);
    });
    // The pane region reports itself on layout, one frame after the open.
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.find("plugin-panel").is_some());
    let rect = element_rect(&rt, "plugin-panel");
    let pane = rt.state.pane_area;
    assert!(
        (rect[2] - (pane[2] - 12.0)).abs() < 1.0,
        "frame mode fills the terminal frame, not the window: {rect:?} vs {pane:?}"
    );
    assert!(
        rect[0] >= pane[0] && rect[2] < 900.0,
        "the sidebar stays outside the chat: {rect:?}"
    );

    // Passive: typing reaches the terminal, not the panel's input.
    rt.key(text_key("a"));
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state
            .plugin_panel
            .as_ref()
            .map(|panel| panel.input.as_str()),
        Some(""),
        "a passive panel never takes keys"
    );
    assert!(
        rt.state
            .pane()
            .session
            .written
            .iter()
            .any(|bytes| bytes == b"a"),
        "the terminal keeps the key"
    );

    // A click on the input row focuses it; from then on typing edits it.
    let (x, y) = rt.find("plugin-panel-input").expect("input row");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    rt.key(text_key("b"));
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state
            .plugin_panel
            .as_ref()
            .map(|panel| panel.input.as_str()),
        Some("b"),
        "the clicked panel takes the key"
    );
}

#[test]
fn acp_chat_connects_to_a_real_agent_when_available() {
    if std::process::Command::new("omp")
        .arg("--version")
        .output()
        .map(|out| !out.status.success())
        .unwrap_or(true)
    {
        eprintln!("omp is not installed: the ACP chat path is not exercised");
        return;
    }
    let mut rt = configured_runtime();
    rt.update(|s, tx| {
        let _ = s.plugins.load_inline(
            "agent-console",
            include_str!("../../examples/plugins/agent-console/init.lua"),
            &[
                crate::plugins::Permission::Commands,
                crate::plugins::Permission::Events,
                crate::plugins::Permission::Keybindings,
                crate::plugins::Permission::ProcessExec,
                crate::plugins::Permission::PtyRead,
                crate::plugins::Permission::PtyWrite,
                crate::plugins::Permission::Ui,
            ],
        );
        s.pane_mut().title = String::from("omp");
        s.pane_mut().session.title = String::from("omp");
        // ACP needs an absolute cwd, which the pane reports through OSC 7.
        s.pane_mut().session.feed(b"\x1b]7;file:///tmp\x07");
        s.pane_mut().session.flush_events_for_test();
        s.refresh_plugin_snapshot();
        // Starting the agent command opens its chat by itself.
        s.plugins.emit_event(
            "command_start",
            serde_json::json!({ "pane": 0, "tab": 0, "command": "omp", "cwd": "/tmp" }),
        );
        let effects = s.plugins.take_effects();
        s.apply_plugin_effects(effects, tx);
    });
    rt.frame(0.0);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut ready = false;
    while std::time::Instant::now() < deadline {
        rt.frame(1.0 / 60.0);
        if let Some(panel) = &rt.state.plugin_panel {
            ready = panel.spec.lines.iter().any(|line| line.badge == "Ready");
            if ready {
                break;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(
        ready,
        "the ACP handshake reached Ready: {:?}",
        rt.state
            .plugin_panel
            .as_ref()
            .map(|panel| panel.spec.lines.clone())
    );
    // Escape ends the session and closes the panel.
    rt.key(bare_key(Key::Escape));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.plugin_panel.is_none(), "Escape closes the chat");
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
