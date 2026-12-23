use super::*;

use crate::agent_chat::AgentChat;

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
    let script = crate::agent_chat::fake_acp_agent(dir.path());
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
    let script = crate::agent_chat::fake_acp_agent(dir.path());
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
    let script = crate::agent_chat::fake_acp_agent(dir.path());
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

#[test]
fn agent_chat_model_and_thinking_chips_switch_config_options() {
    let dir = tempfile::tempdir().unwrap();
    let script = crate::agent_chat::fake_acp_agent(dir.path());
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

    let current = |rt: &rune::Runtime<State>, id: &str| {
        rt.state
            .pane()
            .chat
            .as_ref()
            .unwrap()
            .options
            .iter()
            .find(|option| option.id == id)
            .map(|option| option.current.clone())
    };
    assert_eq!(current(&rt, "model").as_deref(), Some("a"));
    assert_eq!(current(&rt, "effort").as_deref(), Some("medium"));

    let (x, y) = rt.find("agent-chat-model").expect("model chip");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    let menu = rt.popup_menu().expect("model menu");
    assert!(
        menu_item(menu, "a").is_checked(),
        "current model is checked"
    );
    assert_eq!(menu_item(menu, "b").title(), "Model B");
    rt.resolve_popup(Some("b")).unwrap();
    rt.frame(1.0 / 60.0);
    assert_eq!(current(&rt, "model").as_deref(), Some("b"));

    let (x, y) = rt.find("agent-chat-thinking").expect("thinking chip");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    let menu = rt.popup_menu().expect("thinking menu");
    assert!(menu_item(menu, "medium").is_checked());
    rt.resolve_popup(Some("high")).unwrap();
    rt.frame(1.0 / 60.0);
    assert_eq!(current(&rt, "effort").as_deref(), Some("high"));
}

#[test]
fn agent_chat_ctrl_c_clears_stops_then_exits() {
    let dir = tempfile::tempdir().unwrap();
    let script = crate::agent_chat::fake_acp_agent(dir.path());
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

    // Idle: the first press arms the exit, the second closes the chat and kills the agent.
    rt.key(ctrl_c());
    rt.frame(1.0 / 60.0);
    let chat = rt
        .state
        .pane()
        .chat
        .as_ref()
        .expect("first press only arms");
    assert!(
        chat.entries
            .iter()
            .any(|e| e.text.contains("Press Ctrl+C again"))
    );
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
    let script = crate::agent_chat::fake_acp_agent(dir.path());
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
        chat.kind = Some(crate::ui::app_icon::AppKind::Omp);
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
    let script = crate::agent_chat::fake_acp_agent(dir.path());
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
    let entry = |text: &str| crate::agent_chat::ChatEntry {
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
