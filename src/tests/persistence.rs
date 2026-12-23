use super::*;

#[test]
fn attach_session_rejects_bad_unknown_and_duplicate_ids() {
    let mut state = State::new();
    state.waker = Some(std::sync::Arc::new(|| {}));
    assert!(
        state.attach_session("not-an-id").is_err(),
        "bad id rejected"
    );
    assert!(state.attach_session("zzzzzzzzzzzzzzzzzzzzzzzz").is_err());

    // A pane already mirroring the id is selected, never duplicated.
    let id = "eeeeeeeeeeeeeeeeeeeeeeee";
    state.panes[0].session.enable_persistence(Some(id));
    let count = state.panes.len();
    let index = state.attach_session(id).expect("existing selects");
    assert_eq!(index, 0);
    assert_eq!(state.panes.len(), count, "no new pane for an open id");
}

#[test]
fn detach_refuses_transient_and_unconnected_panes() {
    let mut state = State::new();
    state.waker = Some(std::sync::Arc::new(|| {}));
    // A plain transient shell has no persistent id at all.
    assert!(
        state.detach_pane(0).is_err(),
        "transient pane refuses detach"
    );
    // An enabled-but-never-connected pane cannot detach either.
    state.panes[0]
        .session
        .enable_persistence(Some("ffffffffffffffffffffffff"));
    let result = state.detach_pane(0);
    assert!(result.is_err(), "unconnected mirror refuses detach");
}

#[test]
fn use_persistence_requires_config_and_control_socket() {
    let mut state = State::new();
    // No ipc in tests: scenes and headless runs never spawn session hosts.
    assert!(!state.use_persistence());
    state.config.persistent_sessions = false;
    assert!(!state.use_persistence());
    state.config.restore_session = false;
    state.config.persistent_sessions = true;
    assert!(!state.use_persistence());
}

#[test]
fn persistent_attach_retries_a_disconnected_pane_and_reserves_tab_ids() {
    use std::sync::Arc;

    // The real flow needs session hosts spawning hosts: run inside an isolated child with
    // its own XDG namespace so nothing touches the user's config, sockets, or hosts.
    if std::env::var_os("KERN_TEST_RECONNECT").is_none() {
        let isolated = tempfile::tempdir().unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "tests::persistent_attach_retries_a_disconnected_pane_and_reserves_tab_ids",
                "--nocapture",
            ])
            .env("KERN_TEST_RECONNECT", "1")
            .env("XDG_CONFIG_HOME", isolated.path())
            .env_remove("KERN_SOCKET")
            .env_remove("KERN_SESSION_ID")
            .env_remove("KERN_PANE")
            .status()
            .unwrap();
        assert!(status.success(), "isolated child failed");
        return;
    }

    use crate::persistence::client;
    use crate::persistence::testkit::{HostCleanup, spawn_test_host, test_dir, wait_for};

    let xdg = std::path::PathBuf::from(std::env::var_os("XDG_CONFIG_HOME").unwrap());
    let (id, initial, child) =
        spawn_test_host(&xdg, &[String::from("/bin/sh")], true).expect("spawn host");
    let _cleanup = HostCleanup::new(child);
    let dir = test_dir(&xdg).expect("dir");

    // The host is still attached to its launch connection: the mirror attach must fail.
    let mut state = State::new();
    state.waker = Some(Arc::new(|| {}));
    let panes_before = state.panes.len();
    let index = state.attach_session(&id).expect("attach opens a pane");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !state.panes[index].session.persistent_disconnected() {
        state.panes[index].session.drain();
        assert!(
            std::time::Instant::now() < deadline,
            "the busy host never rejected the mirror"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(
        state.panes.len(),
        panes_before + 1,
        "one pane, no duplicates"
    );
    assert!(
        state.panes[index].session.take_persistent_error().is_some(),
        "the failure surfaces once"
    );
    assert!(
        state.panes[index].session.take_persistent_error().is_none(),
        "and only once"
    );
    assert_eq!(
        state.panes[index].session.persistent_id(),
        Some(id.as_str()),
        "the id survives the failure for a retry"
    );

    // Releasing the launch connection makes the host attachable again.
    drop(initial);
    assert!(
        wait_for(
            || client::query_info_in(&dir, &id).is_ok_and(|info| !info.attached),
            3000
        ),
        "host reports detached"
    );

    // The retry reuses the failed pane — no duplicate tab, no replacement shell.
    let again = state.attach_session(&id).expect("reattach");
    assert_eq!(again, index, "the failed pane is reused");
    assert_eq!(state.panes.len(), panes_before + 1, "still no duplicates");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !state.panes[index].session.persistent_connected() {
        state.panes[index].session.drain();
        assert!(
            std::time::Instant::now() < deadline,
            "the retry never connected"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let pid = client::query_info_in(&dir, &id).expect("info").pid;
    assert!(pid > 1, "the host still owns a live shell");

    // A tab created after a manual attach gets its own group instead of becoming a split.
    state.waker = None;
    let attached_group = state.panes[index].group;
    state.new_tab();
    assert_ne!(
        state.panes[state.active].group, attached_group,
        "new tab is its own group"
    );
    assert!(
        state.panes[state.active].session.persistent_id().is_none(),
        "the new tab is not a persistent mirror"
    );

    state.panes[index].session.terminate_persistent();
    assert!(
        wait_for(|| client::query_info_in(&dir, &id).is_err(), 3000),
        "the host exits on explicit close"
    );
}

/// A live mirror must repaint its title in the header AND the strip the moment the shell
/// sets it — no tab switch, no click, no extra output beyond the OSC bytes themselves.
#[test]
fn live_tab_title_updates_in_realtime_over_persistent_mirror() {
    use crate::persistence::client;
    use crate::persistence::testkit::{HostCleanup, spawn_test_host, test_dir, wait_for};

    let xdg = tempfile::tempdir().unwrap();
    let (id, mut initial, child) =
        spawn_test_host(xdg.path(), &[String::from("/bin/sh")], true).unwrap();
    let _cleanup = HostCleanup::new(child);
    let dir = test_dir(xdg.path()).unwrap();
    let _: crate::persistence::Reply = crate::persistence::read_json(&mut initial).unwrap();
    drop(initial);
    assert!(wait_for(
        || client::query_info_in(&dir, &id).is_ok_and(|info| !info.attached),
        3000
    ));

    let mut rt = configured_runtime();
    rt.state.config.cursor_blink = false;
    rt.state.config.plugins_enabled = false;
    let conn = client::attach_in(&dir, &id, std::sync::Arc::new(|| {})).unwrap();
    rt.state.pane_mut().session.install_link(id, conn);
    assert!(wait_for(
        || {
            rt.frame(1.0 / 60.0);
            rt.state.pane().session.persistent_connected()
        },
        3000
    ));
    settle_panes(&mut rt);

    for (mode, title) in [
        (crate::config::TabLayout::Sidebar, "Live-A"),
        (crate::config::TabLayout::Horizontal, "Live-B"),
    ] {
        rt.update(|s, tx| s.set_tab_layout(mode, tx));
        settle_panes(&mut rt);
        rt.state
            .pane_mut()
            .session
            .write(format!("printf '\\033]2;{title}\\007'\n").as_bytes());
        assert!(
            wait_for(
                || {
                    rt.frame(1.0 / 60.0);
                    rt.elements()
                        .iter()
                        .filter(|e| {
                            !e.exiting
                                && e.text
                                    .as_deref()
                                    .is_some_and(|text| text.starts_with(title))
                        })
                        .count()
                        >= 2
                },
                3000
            ),
            "{mode:?}: title never reached both header and strip — session.title={:?} \
             pane.title={:?} window title={:?}",
            rt.state.pane().session.title,
            rt.state.pane().title,
            rt.state.title
        );
        assert_eq!(rt.state.active, 0);
    }
}

/// Foreground frames and pure-OSC output repaint the tab on the very next frame: icons,
/// titles and busy state are live state, not output-side effects.
#[test]
fn live_tab_foreground_frames_repaint_without_output() {
    use crate::terminal::persistent::ServerFrame;

    let (conn, server, _cmds) = crate::persistence::client::test_connection();
    let mut rt = configured_runtime();
    rt.state.config.cursor_blink = false;
    rt.state.config.plugins_enabled = false;
    rt.state
        .pane_mut()
        .session
        .install_link(String::from("abababababababababababab"), conn);
    // A genuine snapshot from an idle shell: no title, only the OSC 7 directory.
    let mut host = crate::terminal::Session::new(80, 24).unwrap();
    host.enable_snapshot_encoding();
    host.seed_cwd(Some("/tmp/Project"));
    let (bytes, meta) = host.encode_snapshot().unwrap();
    server
        .send(ServerFrame::Snapshot(bytes.to_vec(), Box::new(meta)))
        .unwrap();
    settle_panes(&mut rt);
    assert_eq!(
        rt.state.tab_display_title(0),
        "Project",
        "no explicit title: the live OSC 7 directory names the tab"
    );
    let unread_before = rt.state.tabs.get(&0).map(|meta| meta.unread);
    let activity_before = rt.state.tabs.get(&0).map(|meta| meta.last_output);

    // Pi starts in the foreground: a single metadata frame, zero output bytes.
    server
        .send(ServerFrame::Foreground {
            busy: true,
            command: Some(String::from("pi")),
        })
        .unwrap();
    rt.frame(1.0 / 60.0);
    let pi_glyphs = rt
        .elements()
        .iter()
        .filter(|e| {
            !e.exiting
                && e.key
                    .as_deref()
                    .is_some_and(|key| key.ends_with("-glyph-pi"))
        })
        .count();
    assert!(
        pi_glyphs >= 2,
        "header and strip both show pi one frame after the foreground frame, got {pi_glyphs}"
    );
    assert_eq!(
        rt.state.title, "Pi",
        "window title follows the live process"
    );
    assert_eq!(rt.state.tab_display_title(0), "Pi");
    assert_eq!(
        rt.state.tabs.get(&0).map(|meta| meta.unread),
        unread_before,
        "metadata never lights the unread dot"
    );
    assert_eq!(
        rt.state.tabs.get(&0).map(|meta| meta.last_output),
        activity_before,
        "metadata never fakes output activity"
    );

    // Back to the idle shell: Pi is gone the next frame, no click or tab switch.
    server
        .send(ServerFrame::Foreground {
            busy: false,
            command: None,
        })
        .unwrap();
    rt.frame(1.0 / 60.0);
    assert!(
        rt.elements().iter().all(|e| e.exiting
            || !e
                .key
                .as_deref()
                .is_some_and(|key| key.ends_with("-glyph-pi"))),
        "idle foreground drops the pi icon immediately"
    );
    assert_eq!(
        rt.state.tab_display_title(0),
        "Project",
        "idle shell falls back to the live directory again"
    );

    // Pure OSC 7 output — not a visible cell — renames the tab to the new directory.
    server
        .send(ServerFrame::Output(
            b"\x1b]7;file:///tmp/Changed\x07".to_vec(),
        ))
        .unwrap();
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.tab_display_title(0), "Changed");
    assert!(
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref() == Some("/tmp/Changed")),
        "the header subtitle shows the full new directory"
    );

    // An explicit OSC 2 title wins over every fallback on the very next frame.
    server
        .send(ServerFrame::Output(b"\x1b]2;Live-C\x07".to_vec()))
        .unwrap();
    rt.frame(1.0 / 60.0);
    let titled = rt
        .elements()
        .iter()
        .filter(|e| {
            !e.exiting
                && e.text
                    .as_deref()
                    .is_some_and(|text| text.starts_with("Live-C"))
        })
        .count();
    assert!(
        titled >= 2,
        "header and strip both render Live-C after pure-OSC output, got {titled}"
    );
    assert_eq!(rt.state.tab_display_title(0), "Live-C");
}

#[test]
fn busy_title_icon_survives_tab_and_session_changes() {
    use crate::app::workspace::Workspace;
    use crate::terminal::persistent::ServerFrame;
    let id = "abababababababababababab";
    let (conn, server, _cmds) = crate::persistence::client::test_connection();
    let mut rt = configured_runtime();
    rt.state
        .pane_mut()
        .session
        .install_link(id.to_owned(), conn);
    let mut host = crate::terminal::Session::new(80, 24).unwrap();
    host.enable_snapshot_encoding();
    host.title = "pnpm dev".into();
    let (bytes, mut meta) = host.encode_snapshot().unwrap();
    meta.foreground_busy = true;
    meta.foreground_command = Some("/bin/sh wrapper".into());
    server
        .send(ServerFrame::Snapshot(bytes.to_vec(), Box::new(meta)))
        .unwrap();
    settle_panes(&mut rt);
    assert!(has_key(&rt, "sidebar-app-icon-0-glyph-pnpm"));
    rt.update(|s, _| s.new_tab());
    settle_panes(&mut rt);
    assert!(has_key(&rt, "sidebar-app-icon-0-glyph-pnpm"));
    rt.update(|s, _| {
        let saved = Workspace::from_state(s);
        s.cache_session("default", saved.tabs);
        s.replace_workspace(Workspace {
            name: Some("other".into()),
            ..Default::default()
        });
    });
    settle_panes(&mut rt);
    assert!(has_key(&rt, "sidebar-saved-tab-icon-default-0-glyph-pnpm"));
    let info = |icon: &str| crate::persistence::Info {
        id: id.into(),
        pid: 1,
        attached: false,
        cwd: None,
        title: "pnpm dev".into(),
        icon: Some(icon.into()),
        activity: None,
    };
    rt.update(|s, _| {
        s.update_saved_session_icons(&[info("pnpm")]);
    });
    settle_panes(&mut rt);
    assert!(has_key(&rt, "sidebar-saved-tab-icon-default-0-glyph-pnpm"));
    rt.update(|s, _| {
        s.update_saved_session_icons(&[info("shell")]);
    });
    settle_panes(&mut rt);
    assert!(has_key(&rt, "sidebar-saved-tab-icon-default-0-glyph-shell"));
    assert!(!has_key(&rt, "sidebar-saved-tab-icon-default-0-glyph-pnpm"));
}
