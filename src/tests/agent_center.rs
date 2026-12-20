use super::*;

fn chord(ch: &str) -> KeyEvent {
    KeyEvent {
        key: Key::Command(ch.to_ascii_lowercase().chars().next().unwrap()),
        mods: Mods {
            cmd: true,
            shift: true,
            logo: true,
            ..Mods::default()
        },
    }
}

#[test]
fn agent_center_lists_reported_states_and_focuses_selected_pane() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.split();
        s.panes[0]
            .session
            .feed(b"\x1b]7501;state=blocked:kind=permission:msg=QWxsb3c/\x07");
        s.panes[1]
            .session
            .feed(b"\x1b]7501;state=working:progress=40\x07");
        s.refresh();
    });
    rt.frame(0.0);
    assert_eq!(rt.state.active, 1);

    rt.key(chord("A"));
    rt.frame(1.0 / 60.0);
    assert!(rt.find("agent-center").is_some());
    let entries = rt.state.agent_entries();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].status.label(), "Permission needed");
    assert_eq!(entries[0].status.msg.as_deref(), Some("Allow?"));
    assert_eq!(entries[1].status.progress, Some(40));
    assert!(rt.find("agent-row-0").is_some());

    rt.key(bare_key(Key::Enter));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.agent_center.is_none());
    assert_eq!(rt.state.active, 0);
}

#[test]
fn next_attention_chord_focuses_blocked_or_errored_pane() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.split();
        s.panes[0].session.feed(b"\x1b]7501;state=blocked\x07");
        s.panes[1].session.feed(b"\x1b]7501;state=working\x07");
        s.refresh();
    });
    rt.frame(0.0);
    assert_eq!(rt.state.active, 1);

    rt.key(chord("J"));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.active, 0);
}
