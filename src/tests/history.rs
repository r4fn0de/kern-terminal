use super::*;

fn history_blocks(session: &mut crate::terminal::Session, dir: &str, commands: &[(&str, i32)]) {
    session.feed(format!("\x1b]7;file://{dir}\x07\x1b]133;A\x07").as_bytes());
    for (command, exit) in commands {
        let bytes = format!(
            "$ {command}\r\n\x1b]133;C;cmdline_url={command}\x07out-{command}\r\n\x1b]133;D;{exit}\x07\x1b]133;A\x07"
        );
        session.feed(bytes.as_bytes());
    }
}

fn open_history(rt: &mut rune::Runtime<State>) {
    rt.key(KeyEvent {
        key: Key::Text(String::from("H")),
        mods: Mods {
            cmd: true,
            shift: true,
            logo: true,
            ..Mods::default()
        },
    });
}

#[test]
fn history_search_filters_by_query_directory_and_result_then_inserts() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.history = crate::terminal::history::HistoryCache::from_commands(Vec::new());
        history_blocks(
            &mut s.panes[0].session,
            "/tmp/alpha",
            &[("git status", 0), ("cargo test", 1)],
        );
        s.refresh();
    });
    rt.frame(0.0);

    open_history(&mut rt);
    rt.frame(0.0);
    assert!(rt.find("history-search").is_some());
    assert_eq!(rt.state.history_entries().len(), 2);

    for ch in "ct".chars() {
        rt.key(text_key(&ch.to_string()));
        rt.frame(1.0 / 60.0);
    }
    let entries = rt.state.history_entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].command, "cargo test");
    assert_eq!(entries[0].exit, Some(1));

    // ⌘R cycles the result filter: All → Success → Error.
    let cmd_r = |ch: char| KeyEvent {
        key: Key::Command(ch),
        mods: Mods {
            cmd: true,
            logo: true,
            ..Mods::default()
        },
    };
    rt.key(cmd_r('r'));
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state.history_entries().is_empty(),
        "Success hides exit 1"
    );
    rt.key(cmd_r('r'));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.history_entries()[0].command, "cargo test");
    rt.key(cmd_r('r'));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.history_entries().len(), 1);

    // ⌘D scopes to the active directory; this command ran in /tmp/alpha.
    rt.key(cmd_r('d'));
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state
            .history_search
            .as_ref()
            .is_some_and(|s| !s.all_dirs)
    );

    rt.key(bare_key(Key::Enter));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.history_search.is_none());
    assert_eq!(rt.state.pane().session.typed_line(), "cargo test");
}

#[test]
fn history_search_preview_shows_selected_block_output() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.history = crate::terminal::history::HistoryCache::from_commands(Vec::new());
        history_blocks(&mut s.panes[0].session, "/tmp", &[("echo hi", 0)]);
        s.refresh();
    });
    rt.frame(0.0);

    open_history(&mut rt);
    assert!(rt.find("history-preview").is_none());
    rt.key(bare_key(Key::Tab));
    rt.frame(0.0);
    assert!(rt.find("history-preview").is_some());
    assert!(
        rt.state
            .history_preview()
            .is_some_and(|text| text.contains("out-echo hi"))
    );
}
