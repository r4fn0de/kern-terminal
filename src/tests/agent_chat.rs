use super::*;

use crate::chat::AgentChat;

fn wait_ready(rt: &mut rune::Runtime<State>) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        rt.frame(1.0 / 60.0);
        if rt.state.pane().chat.as_ref().is_some_and(|chat| chat.ready) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    false
}

#[test]
fn agent_chat_renders_routes_keys_and_closes() {
    let dir = tempfile::tempdir().unwrap();
    let script = crate::chat::fake_acp_agent(dir.path());
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        let mut chat = AgentChat::start(
            "sh",
            &[script.to_str().unwrap()],
            Some("/tmp"),
            "Fake",
            None,
        )
        .unwrap();
        chat.input.focused = true;
        s.pane_mut().chat = Some(chat);
    });
    rt.frame(0.0);
    assert!(rt.find("agent-chat").is_some(), "the chat fills the frame");

    assert!(wait_ready(&mut rt), "the ACP handshake completes");
    rt.frame(1.0 / 60.0);

    // Before the first message the composer sits centered with the welcome; after it, at the bottom.
    settle_motion(&mut rt);
    let chat_rect = element_rect(&rt, "agent-chat");
    let centered = element_rect(&rt, "agent-chat-dock");
    assert!(
        centered[1] > chat_rect[1] + 100.0
            && centered[1] + centered[3] < chat_rect[1] + chat_rect[3] - 50.0,
        "the empty composer sits in the middle: {centered:?} in {chat_rect:?}"
    );

    // Typing edits the composer; Enter submits and clears it.
    for key in [text_key("h"), text_key("i")] {
        rt.key(key);
    }
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state
            .pane()
            .chat
            .as_ref()
            .map(|chat| chat.input.text.as_str()),
        Some("hi")
    );
    rt.key(bare_key(Key::Enter));
    rt.frame(1.0 / 60.0);
    let chat = rt.state.pane().chat.as_ref().expect("still open");
    assert!(
        chat.input.text.is_empty(),
        "the composer clears after sending"
    );
    assert!(
        chat.entries
            .iter()
            .any(|entry| entry.text == "hi" && entry.role == "user")
    );
    settle_motion(&mut rt);
    let docked = element_rect(&rt, "agent-chat-dock");
    assert!(
        docked[1] > centered[1]
            && (chat_rect[1] + chat_rect[3] - (docked[1] + docked[3])).abs() < 40.0,
        "the composer docks at the bottom: {docked:?} in {chat_rect:?}"
    );

    // Escape closes it and the terminal gets the keys again.
    rt.key(bare_key(Key::Escape));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.pane().chat.is_none(), "Escape closes the chat");
}

#[test]
fn agent_chat_works_in_each_split_pane_independently() {
    let dir = tempfile::tempdir().unwrap();
    let script = crate::chat::fake_acp_agent(dir.path());
    let mut rt = configured_runtime();
    let start_chat = |s: &mut State| {
        let mut chat = AgentChat::start(
            "sh",
            &[script.to_str().unwrap()],
            Some("/tmp"),
            "Fake",
            None,
        )
        .unwrap();
        chat.input.focused = true;
        s.pane_mut().chat = Some(chat);
    };
    rt.update(|s, _| start_chat(s));
    rt.update(|s, _| {
        s.split();
        start_chat(s);
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline
        && !rt
            .state
            .panes
            .iter()
            .all(|pane| pane.chat.as_ref().is_some_and(|chat| chat.ready))
    {
        rt.frame(1.0 / 60.0);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.panes.len(), 2);
    assert!(
        rt.state
            .panes
            .iter()
            .all(|pane| pane.chat.as_ref().is_some_and(|chat| chat.ready)),
        "both split panes finish the ACP handshake"
    );
    let roots: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|el| el.key.as_deref() == Some("agent-chat"))
        .map(|el| el.rect)
        .collect();
    assert_eq!(roots.len(), 2, "one chat per split pane");
    assert!(
        (roots[0][0] - roots[1][0]).abs() > 50.0,
        "the chats sit side by side: {roots:?}"
    );

    // The tab title follows the focused split's chat.
    rt.update(|s, _| {
        s.panes[0].chat.as_mut().unwrap().agent = String::from("First");
        s.panes[1].chat.as_mut().unwrap().agent = String::from("Second");
    });
    // Typing goes to the focused pane's composer only.
    rt.update(|s, _| s.focus(0));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.tab_display_title(0), "First");
    rt.update(|s, _| s.focus(1));
    assert_eq!(rt.state.active, 1, "pane 1 focused");
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.tab_display_title(0), "Second");
    for key in [text_key("h"), text_key("i")] {
        rt.key(key);
    }
    rt.frame(1.0 / 60.0);
    let texts: Vec<_> = rt
        .state
        .panes
        .iter()
        .map(|pane| pane.chat.as_ref().unwrap().input.text.clone())
        .collect();
    assert_eq!(texts, vec![String::new(), String::from("hi")]);

    // Closing the focused chat leaves the other pane's chat alive.
    rt.key(bare_key(Key::Escape));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.panes[0].chat.is_some());
    assert!(rt.state.panes[1].chat.is_none());
}

#[test]
fn agent_chat_entrance_cascades_header_body_and_dock() {
    let dir = tempfile::tempdir().unwrap();
    let script = crate::chat::fake_acp_agent(dir.path());
    let mut rt = configured_runtime();
    rt.frame(1.0 / 60.0);
    rt.update(|s, tx| {
        let chat = AgentChat::start(
            "sh",
            &[script.to_str().unwrap()],
            Some("/tmp"),
            "Fake",
            None,
        )
        .unwrap();
        s.pane_mut().chat = Some(chat);
        // `update` is an unprompted commit, where rune lands entrances at once.
        tx.animated();
    });
    for _ in 0..3 {
        motion_frame(&mut rt);
    }
    let (_, _, header_opacity, _, _) = element_motion(&rt, "agent-chat-header");
    let (_, _, body_opacity, _, _) = element_motion(&rt, "agent-chat-welcome");
    let (_, _, dock_opacity, _, _) = element_motion(&rt, "agent-chat-dock");
    let (_, _, _, avatar_scale, _) = element_motion(&rt, "agent-chat-welcome-avatar");
    let (_, _, _, header_avatar_scale, _) = element_motion(&rt, "agent-chat-avatar");
    assert!(
        header_opacity > 0.0 && header_opacity < 1.0,
        "the header fades in: {header_opacity}"
    );
    assert!(
        body_opacity <= header_opacity,
        "the body follows the header: {body_opacity} vs {header_opacity}"
    );
    assert!(
        dock_opacity < header_opacity && dock_opacity < 0.2,
        "the dock lags behind: {dock_opacity} vs {header_opacity}"
    );
    assert!(
        avatar_scale > 0.5 && avatar_scale < 0.9,
        "the welcome icon pops in: {avatar_scale}"
    );
    assert!(
        header_avatar_scale > 0.5 && header_avatar_scale < 0.9,
        "the header icon pops in: {header_avatar_scale}"
    );
    settle_motion(&mut rt);
    for key in [
        "agent-chat-header",
        "agent-chat-welcome",
        "agent-chat-dock",
        "agent-chat-welcome-avatar",
        "agent-chat-avatar",
    ] {
        let (rect, target, opacity, scale, _) = element_motion(&rt, key);
        assert!(
            (opacity - 1.0).abs() < 0.01,
            "{key} settles opaque: {opacity}"
        );
        assert!(
            (scale - 1.0).abs() < 0.01,
            "{key} settles unscaled: {scale}"
        );
        assert!(
            (rect[0] - target[0]).abs() < 0.5 && (rect[1] - target[1]).abs() < 0.5,
            "{key} settles at rest: {rect:?} vs {target:?}"
        );
    }
}

#[test]
fn acp_ipc_rejects_unknown_or_missing_agents() {
    let mut rt = configured_runtime();
    let missing = rt.state.answer_ipc(r#"{"cmd":"acp","args":{}}"#);
    assert!(missing.contains("acp needs an agent"), "{missing}");
    let unknown = rt
        .state
        .answer_ipc(r#"{"cmd":"acp","args":{"agent":"nope"}}"#);
    assert!(unknown.contains("unknown agent nope"), "{unknown}");
    assert!(rt.state.pane().chat.is_none());
}

#[test]
fn a_demo_foreground_agent_does_not_open_a_chat() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.pane_mut()
            .session
            .set_demo_foreground_command(Some("codex"));
    });
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state.pane().chat.is_none(),
        "only a live pane with a real child opens the chat"
    );
}

fn press(rt: &mut rune::Runtime<State>, key: &str) {
    let (x, y) = rt
        .find(key)
        .unwrap_or_else(|| panic!("missing element {key}"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle_motion(rt);
}

fn tap(rt: &mut rune::Runtime<State>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    settle_motion(rt);
}

fn setting(rt: &rune::Runtime<State>, id: &str) -> String {
    let chat = rt.state.pane().chat.as_ref().expect("chat open");
    let option = chat.options.iter().find(|option| option.id == id);
    option.expect("setting").current.clone()
}

/// A ready chat on the fake agent, its composer focused and the pane settled.
fn picker_runtime(dir: &std::path::Path) -> (rune::Runtime<State>, String) {
    let script = crate::chat::fake_acp_agent(dir);
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        let mut chat = AgentChat::start(
            "sh",
            &[script.to_str().unwrap()],
            Some("/tmp"),
            "Fake",
            None,
        )
        .unwrap();
        chat.input.focused = true;
        s.pane_mut().chat = Some(chat);
    });
    assert!(wait_ready(&mut rt), "the ACP handshake completes");
    settle_motion(&mut rt);
    let trigger = format!("agent-chat-model-{}", rt.state.pane().motion_id);
    (rt, trigger)
}

#[test]
fn agent_chat_model_picker_switches_model_and_thinking() {
    let dir = tempfile::tempdir().unwrap();
    let (mut rt, trigger) = picker_runtime(dir.path());
    assert_eq!(setting(&rt, "model"), "a");
    assert_eq!(setting(&rt, "effort"), "medium");

    press(&mut rt, &trigger);
    assert!(
        rt.find("model-picker").is_some(),
        "the chip opens the picker"
    );
    let picker = element_rect(&rt, "model-picker");
    let chip = element_rect(&rt, &trigger);
    assert!(
        picker[1] + picker[3] <= chip[1] && picker[0] >= 0.0,
        "the picker opens above its chip: {picker:?} vs {chip:?}"
    );

    // The thinking bar applies at once and leaves the picker open.
    press(&mut rt, "model-picker-level-2");
    assert_eq!(setting(&rt, "effort"), "high");
    assert!(rt.find("model-picker").is_some());
    tap(&mut rt, Key::Tab);
    assert_eq!(setting(&rt, "effort"), "low", "Tab cycles thinking");

    // Picking a row applies the model, closes and returns typing to the composer.
    press(&mut rt, "model-picker-row-1");
    assert_eq!(setting(&rt, "model"), "b");
    assert!(rt.find("model-picker").is_none());
    rt.key(text_key("x"));
    settle_motion(&mut rt);
    assert_eq!(rt.state.pane().chat.as_ref().unwrap().input.text, "x");
}

#[test]
fn agent_chat_model_picker_searches_and_keeps_recents_from_the_keyboard() {
    let dir = tempfile::tempdir().unwrap();
    let (mut rt, trigger) = picker_runtime(dir.path());

    press(&mut rt, &trigger);
    for key in ["l", " ", "b"] {
        rt.key(text_key(key));
    }
    settle_motion(&mut rt);
    assert_eq!(rt.state.model_query.text, "l b", "typing lands in search");
    assert!(rt.find("model-picker-row-0").is_some());
    assert!(
        rt.find("model-picker-row-1").is_none(),
        "only Model B matches"
    );
    tap(&mut rt, Key::Enter);
    assert_eq!(setting(&rt, "model"), "b");
    assert!(rt.find("model-picker").is_none());
    let chat = rt.state.pane().chat.as_ref().unwrap();
    assert!(
        chat.input.text.is_empty(),
        "Enter did not reach the composer"
    );
    assert_eq!(chat.recent_models, ["b"]);

    // Reopened: Recent lists B above the provider list, and Escape closes only the picker.
    press(&mut rt, &trigger);
    assert!(rt.state.model_query.text.is_empty());
    assert!(
        rt.find("model-picker-row-1").is_some() && rt.find("model-picker-row-2").is_none(),
        "Recent plus the other model, not the recent one twice"
    );
    tap(&mut rt, Key::Down);
    tap(&mut rt, Key::Escape);
    assert!(rt.find("model-picker").is_none());
    assert!(rt.state.pane().chat.is_some(), "the chat stays open");
    assert_eq!(setting(&rt, "model"), "b");

    // A click outside dismisses it too.
    press(&mut rt, &trigger);
    rt.pointer_down(4.0, 300.0);
    rt.pointer_up(4.0, 300.0);
    settle_motion(&mut rt);
    assert!(rt.state.model_picker.is_none(), "outside press closes");
}

#[test]
fn agent_chat_ctrl_c_clears_stops_then_exits() {
    let dir = tempfile::tempdir().unwrap();
    let script = crate::chat::fake_acp_agent(dir.path());
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        let mut chat = AgentChat::start(
            "sh",
            &[script.to_str().unwrap()],
            Some("/tmp"),
            "Fake",
            None,
        )
        .unwrap();
        chat.input.focused = true;
        s.pane_mut().chat = Some(chat);
    });
    assert!(wait_ready(&mut rt), "the ACP handshake completes");
    rt.frame(1.0 / 60.0);

    // A draft is cleared first, without closing.
    for key in [text_key("h"), text_key("i")] {
        rt.key(key);
    }
    rt.frame(1.0 / 60.0);
    let ctrl_c = || KeyEvent {
        key: Key::Text(String::from("c")),
        mods: Mods {
            ctrl: true,
            ..Mods::default()
        },
    };
    rt.key(ctrl_c());
    rt.frame(1.0 / 60.0);
    let chat = rt
        .state
        .pane()
        .chat
        .as_ref()
        .expect("draft clear keeps the chat");
    assert!(chat.input.text.is_empty(), "Ctrl+C clears the draft");

    // Idle: the first press arms the exit silently on an empty transcript (a
    // banner row would dock the composer), the second closes and kills the agent.
    rt.key(ctrl_c());
    rt.frame(1.0 / 60.0);
    let chat = rt
        .state
        .pane()
        .chat
        .as_ref()
        .expect("first press only arms");
    assert!(chat.entries.is_empty(), "no banner on an empty transcript");
    rt.key(ctrl_c());
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state.pane().chat.is_none(),
        "second Ctrl+C exits the chat"
    );
}

#[test]
fn agent_chat_hides_the_pane_header_and_names_the_tab() {
    let dir = tempfile::tempdir().unwrap();
    let script = crate::chat::fake_acp_agent(dir.path());
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        let mut chat = AgentChat::start(
            "sh",
            &[script.to_str().unwrap()],
            Some("/tmp"),
            "Oh My Pi",
            None,
        )
        .unwrap();
        chat.kind = Some(crate::ui::terminal::app_icon::AppKind::Omp);
        chat.input.focused = true;
        s.pane_mut().chat = Some(chat);
    });
    assert!(wait_ready(&mut rt), "the ACP handshake completes");
    rt.frame(1.0 / 60.0);

    assert!(
        rt.find("session-header").is_none(),
        "the session header steps aside for the chat"
    );
    assert_eq!(rt.state.tab_display_title(0), "Oh My Pi");
    assert_eq!(rt.state.tab_cwd_prefix(0), None);
    assert!(
        rt.elements().into_iter().any(|el| el
            .key
            .as_deref()
            .is_some_and(|key| key.ends_with("-glyph-omp"))),
        "the tab carries the agent's icon"
    );

    rt.key(bare_key(Key::Escape));
    for _ in 0..5 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.state.pane().chat.is_none());
    assert!(
        rt.find("session-header").is_some(),
        "the session header returns with the terminal"
    );
}

#[test]
fn agent_chat_user_bubble_pads_symmetrically_and_wraps_within_max_width() {
    let dir = tempfile::tempdir().unwrap();
    let script = crate::chat::fake_acp_agent(dir.path());
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        let mut chat = AgentChat::start(
            "sh",
            &[script.to_str().unwrap()],
            Some("/tmp"),
            "Fake",
            None,
        )
        .unwrap();
        chat.input.focused = true;
        s.pane_mut().chat = Some(chat);
    });
    assert!(wait_ready(&mut rt));
    let entry = |text: &str| crate::chat::ChatEntry {
        text: text.into(),
        role: "user",
        tone: "neutral",
        badge: String::new(),
        kind: "other",
        detail: String::new(),
        streaming: false,
    };
    rt.update(|s, _| {
        let chat = s.pane_mut().chat.as_mut().unwrap();
        chat.entries.push(entry("Oi"));
        chat.entries.push(entry(
            "uma mensagem bem mais longa para ver como a bolha quebra linha dentro do limite de largura",
        ));
    });
    for _ in 0..5 {
        rt.frame(1.0 / 60.0);
    }
    let rect = |key: &str| {
        rt.elements()
            .into_iter()
            .find(|el| el.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing {key}"))
            .rect
    };
    let short = rect("agent-chat-line-0");
    let short_md = rect("agent-chat-line-0-md");
    assert_eq!(short[3], 41.0, "10 pt above and below the 21 pt line");
    assert_eq!(short_md[1] - short[1], 10.0);
    assert_eq!(short[1] + short[3] - (short_md[1] + short_md[3]), 10.0);
    assert_eq!(short[0] + short[2] - (short_md[0] + short_md[2]), 14.0);
    let long_md = rect("agent-chat-line-1-md");
    assert!(
        long_md[2] <= 570.5 - 28.0 + 0.01,
        "the bubble wraps inside its max width, got {}",
        long_md[2]
    );
    assert!(
        long_md[3] > 21.0,
        "the long bubble takes more than one line"
    );
}

#[test]
fn agent_chat_project_name_follows_the_repo() {
    use crate::ui::chat::agent_chat::project_name;

    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.git.insert_fixture(
            "/work/KernFinance/src",
            super::git_fixture("/work/KernFinance", Some("main"), None),
        );
    });
    assert_eq!(
        project_name(&rt.state, "/work/KernFinance/src").as_deref(),
        Some("KernFinance")
    );
    assert_eq!(project_name(&rt.state, "/tmp").as_deref(), Some("tmp"));
    assert_eq!(project_name(&rt.state, ""), None);
}

#[test]
fn agent_chat_history_recalls_sent_prompts() {
    let dir = tempfile::tempdir().unwrap();
    let script = crate::chat::fake_acp_agent(dir.path());
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        let mut chat = AgentChat::start(
            "sh",
            &[script.to_str().unwrap()],
            Some("/tmp"),
            "Fake",
            None,
        )
        .unwrap();
        chat.input.focused = true;
        s.pane_mut().chat = Some(chat);
    });
    assert!(wait_ready(&mut rt), "the ACP handshake completes");

    for prompt in ["first question", "second question"] {
        for ch in prompt.chars() {
            let key = text_key(&ch.to_string());
            rt.key(key);
        }
        rt.key(Key::Enter.into());
        rt.frame(1.0 / 60.0);
        rt.update(|s, _| {
            if let Some(chat) = &mut s.pane_mut().chat {
                chat.busy = false;
            }
        });
    }

    rt.key(Key::Up.into());
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.pane().chat.as_ref().unwrap().input.text,
        "second question"
    );
    rt.key(Key::Up.into());
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.pane().chat.as_ref().unwrap().input.text,
        "first question"
    );
    rt.key(Key::Down.into());
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.pane().chat.as_ref().unwrap().input.text,
        "second question"
    );
    rt.key(Key::Down.into());
    rt.frame(1.0 / 60.0);
    assert!(rt.state.pane().chat.as_ref().unwrap().input.text.is_empty());
}

#[test]
fn agent_chat_restores_transcript_and_resumes_session() {
    let dir = tempfile::tempdir().unwrap();
    let script = crate::chat::fake_acp_agent(dir.path());
    let history = dir.path().join("chat-history");
    let mut rt = configured_runtime();
    let start = |s: &mut State, history: &std::path::Path| {
        let mut chat = AgentChat::start(
            "sh",
            &[script.to_str().unwrap()],
            Some("/tmp"),
            "Fake",
            None,
        )
        .unwrap();
        chat.attach_history_dir(history.to_path_buf());
        chat.input.focused = true;
        s.pane_mut().chat = Some(chat);
    };

    rt.update(|s, _| start(s, &history));
    assert!(wait_ready(&mut rt), "the ACP handshake completes");
    for key in [text_key("h"), text_key("i")] {
        rt.key(key);
    }
    rt.key(bare_key(Key::Enter));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        rt.frame(1.0 / 60.0);
        let done = rt.state.pane().chat.as_ref().is_some_and(|chat| {
            !chat.busy && chat.entries.iter().any(|entry| entry.text == "hello")
        });
        if done {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let session = rt.state.pane().chat.as_ref().unwrap().session.clone();
    rt.key(bare_key(Key::Escape));
    rt.frame(1.0 / 60.0);
    assert!(
        std::fs::read_dir(&history).is_ok_and(|mut d| d.next().is_some()),
        "closing the chat persists its transcript"
    );

    rt.update(|s, _| start(s, &history));
    let restored = rt.state.pane().chat.as_ref().unwrap();
    assert!(
        restored
            .entries
            .iter()
            .any(|entry| entry.text == "hi" && entry.role == "user"),
        "the user prompt is restored before the agent answers"
    );
    assert!(
        restored
            .entries
            .iter()
            .any(|entry| entry.text == "hello" && entry.role == "agent"),
        "the agent reply is restored"
    );
    assert!(
        wait_ready(&mut rt),
        "the saved session resumes through session/load"
    );
    let chat = rt.state.pane().chat.as_ref().unwrap();
    assert_eq!(chat.session, session, "the same ACP session is reused");
    assert_eq!(
        chat.entries
            .iter()
            .filter(|entry| entry.text == "hello")
            .count(),
        1,
        "replay does not duplicate the restored transcript"
    );
}

#[test]
fn agent_chat_saves_incrementally_and_lists_sessions() {
    let dir = tempfile::tempdir().unwrap();
    let script = crate::chat::fake_acp_agent(dir.path());
    let history = dir.path().join("chat-history");
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        let mut chat = AgentChat::start(
            "sh",
            &[script.to_str().unwrap()],
            Some("/tmp"),
            "Fake",
            None,
        )
        .unwrap();
        chat.attach_history_dir(history.clone());
        chat.input.focused = true;
        s.pane_mut().chat = Some(chat);
    });
    assert!(wait_ready(&mut rt), "the ACP handshake completes");
    for key in [text_key("h"), text_key("i")] {
        rt.key(key);
    }
    rt.key(bare_key(Key::Enter));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        rt.frame(1.0 / 60.0);
        let done = rt.state.pane().chat.as_ref().is_some_and(|chat| {
            !chat.busy && chat.entries.iter().any(|entry| entry.text == "hello")
        });
        if done {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // Wait past the save throttle while the chat is still open: the transcript lands on disk without closing.
    std::thread::sleep(std::time::Duration::from_millis(500));
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state
            .pane()
            .chat
            .as_ref()
            .is_some_and(|chat| chat.history_sessions().len() == 1),
        "the open chat persists its transcript incrementally"
    );

    // A second, older saved conversation shows up in the history list.
    let older = history.join("older.json");
    std::fs::write(
        &older,
        r#"{"session":"s2","title":"older prompt","updated":1,"entries":[{"text":"older prompt","role":"user","tone":"neutral","badge":"","kind":"other","detail":""},{"text":"older reply","role":"agent","tone":"neutral","badge":"","kind":"other","detail":""}]}"#,
    )
    .unwrap();
    let sessions = rt.state.pane().chat.as_ref().unwrap().history_sessions();
    assert_eq!(sessions.len(), 2);
    assert_eq!(
        sessions[0].title, "hi",
        "the newest session is listed first"
    );
    assert_eq!(sessions[1].title, "older prompt");

    // Picking the older session loads its transcript and resumes its ACP session.
    rt.update(|s, _| {
        let chat = s.pane_mut().chat.as_mut().unwrap();
        chat.open_history(&older);
    });
    assert!(wait_ready(&mut rt), "the picked session resumes");
    let chat = rt.state.pane().chat.as_ref().unwrap();
    assert_eq!(chat.session.as_deref(), Some("s2"));
    assert!(
        chat.entries
            .iter()
            .any(|entry| entry.text == "older reply" && entry.role == "agent")
    );
}

#[test]
fn agent_chat_history_dropdown_opens_navigates_and_closes_before_the_chat() {
    let dir = tempfile::tempdir().unwrap();
    let (mut rt, _trigger) = picker_runtime(dir.path());
    press(&mut rt, "agent-chat-history");
    assert!(
        rt.find("agent-chat-history-menu").is_some(),
        "the history button opens the project dropdown"
    );
    tap(&mut rt, Key::Down);
    assert!(rt.find("agent-chat-history-menu").is_some());
    // Esc closes the dropdown only; the chat stays open until the next Esc.
    tap(&mut rt, Key::Escape);
    assert!(rt.find("agent-chat-history-menu").is_none());
    assert!(rt.state.pane().chat.is_some());
    // Return on "New chat" starts a fresh session and closes the menu.
    press(&mut rt, "agent-chat-history");
    tap(&mut rt, Key::Enter);
    assert!(rt.find("agent-chat-history-menu").is_none());
    assert!(
        rt.state
            .pane()
            .chat
            .as_ref()
            .is_some_and(|chat| chat.entries.is_empty())
    );
}

#[test]
fn agent_chat_history_hover_reveals_delete_and_removes_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let (mut rt, _trigger) = picker_runtime(dir.path());
    let history = dir.path().join("chat-history");
    std::fs::create_dir_all(&history).unwrap();
    let older = history.join("older.json");
    std::fs::write(
        &older,
        r#"{"session":"s2","title":"older prompt","updated":1,"entries":[{"text":"older prompt","role":"user","tone":"neutral","badge":"","kind":"other","detail":""}]}"#,
    )
    .unwrap();
    rt.update(|s, _| {
        s.pane_mut()
            .chat
            .as_mut()
            .unwrap()
            .attach_history_dir(history.clone());
    });
    press(&mut rt, "agent-chat-history");
    assert!(rt.find("agent-chat-history-menu-row-1").is_some());
    assert!(
        rt.find("agent-chat-history-delete-0").is_none(),
        "the delete control stays hidden until the row is hovered"
    );
    let (x, y) = rt.find("agent-chat-history-menu-row-1").unwrap();
    rt.pointer_move(x, y);
    rt.frame(1.0 / 60.0);
    assert!(
        rt.find("agent-chat-history-delete-0").is_some(),
        "hovering the history row reveals its delete control"
    );
    press(&mut rt, "agent-chat-history-delete-0");
    assert!(!older.exists(), "the delete control removes the saved chat");
    assert!(
        rt.state
            .pane()
            .chat
            .as_ref()
            .is_some_and(|chat| chat.history_sessions().is_empty()),
        "the deleted chat leaves the list"
    );
}
