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
