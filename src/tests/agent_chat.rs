use super::*;

use crate::agent_chat::AgentChat;

fn wait_ready(rt: &mut rune::Runtime<State>) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        rt.frame(1.0 / 60.0);
        if rt.state.agent_chat.as_ref().is_some_and(|chat| chat.ready) {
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
        chat.pane = Some(s.pane().token.clone());
        chat.input.focused = true;
        s.agent_chat = Some(chat);
    });
    rt.frame(0.0);
    assert!(rt.find("agent-chat").is_some(), "the chat fills the frame");

    assert!(wait_ready(&mut rt), "the ACP handshake completes");
    rt.frame(1.0 / 60.0);

    // Typing edits the composer; Enter submits and clears it.
    for key in [text_key("h"), text_key("i")] {
        rt.key(key);
    }
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state
            .agent_chat
            .as_ref()
            .map(|chat| chat.input.text.as_str()),
        Some("hi")
    );
    rt.key(bare_key(Key::Enter));
    rt.frame(1.0 / 60.0);
    let chat = rt.state.agent_chat.as_ref().expect("still open");
    assert!(chat.input.text.is_empty(), "the composer clears after sending");
    assert!(
        chat.entries
            .iter()
            .any(|entry| entry.text == "hi" && entry.role == "user")
    );

    // Escape closes it and the terminal gets the keys again.
    rt.key(bare_key(Key::Escape));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.agent_chat.is_none(), "Escape closes the chat");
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
    assert!(rt.state.agent_chat.is_none());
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
        rt.state.agent_chat.is_none(),
        "only a live pane with a real child opens the chat"
    );
}
