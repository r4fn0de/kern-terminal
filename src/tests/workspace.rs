use super::*;

#[test]
fn workspace_saves_and_restores_layout() {
    let mut state = State::new();
    state.split();
    state.panes[1].weight = 1.5;
    state.panes[1]
        .session
        .set_resume(Some(crate::resume::ResumeRecord {
            argv: vec![String::from("nvim")],
            cwd: Some(String::from("/tmp")),
            pid: 7,
            time: 1000,
        }));
    state.new_tab();
    let saved = crate::workspace::Workspace::from_state(&state);
    assert_eq!(saved.tabs.len(), 2);
    assert_eq!(saved.active_pane, state.active);

    let mut restored = State::new();
    restored.restore_workspace(saved);
    assert_eq!(restored.panes.len(), 3);
    assert_eq!(restored.groups(), state.groups());
    assert_eq!(restored.active, state.active);
    assert_eq!(restored.panes[1].weight, 1.5);
    assert_eq!(restored.panes[0].group, 0);
    assert_eq!(restored.panes[2].group, 1);
    assert_eq!(
        restored.panes[1]
            .session
            .resume()
            .map(crate::resume::ResumeRecord::program),
        Some("nvim")
    );
}

#[test]
fn restore_defers_background_shells_and_immediate_input_starts_them() {
    use std::sync::Arc;

    let mut state = State::new();
    state.waker = Some(Arc::new(|| {}));
    state.config.shell = Some(String::from("/bin/sh"));
    let tab = |id: usize, cwd: &str| crate::workspace::SavedTab {
        id,
        pinned: false,
        layout: None,
        panes: vec![crate::workspace::SavedPane {
            cwd: Some(cwd.to_string()),
            weight: 1.0,
            resume: None,
            session_id: None,
        }],
    };
    state.restore_workspace(crate::workspace::Workspace {
        tabs: vec![tab(0, "/tmp"), tab(1, "/var"), tab(2, "/"), tab(0, "/")],
        active_pane: 2,
    });

    assert_eq!(state.panes.len(), 3);
    assert_eq!(state.active, 2);
    assert!(
        state.pane_motion_instant.get(),
        "bulk restore does not play pane entrance or travel motion"
    );
    assert!(!state.panes[2].session.shell_pending());
    assert!(state.panes[0].session.shell_pending());
    assert!(state.panes[1].session.shell_pending());
    let saved = crate::workspace::Workspace::from_state(&state);
    assert_eq!(saved.tabs[0].panes[0].cwd.as_deref(), Some("/tmp"));
    assert_eq!(saved.tabs[1].panes[0].cwd.as_deref(), Some("/var"));
    assert_eq!(saved.tabs[2].panes[0].cwd.as_deref(), Some("/"));

    state.panes[0].session.write(b"echo immediate\n");
    assert!(!state.panes[0].session.shell_pending());
    assert!(state.panes[1].session.shell_pending());

    assert!(!state.restore_next());
    assert!(state.panes.iter().all(|pane| !pane.session.shell_pending()));
    state.panes[1].session.start_pending();
    assert!(state.panes.iter().all(|pane| !pane.session.shell_pending()));
}

#[test]
fn new_tabs_and_splits_inherit_the_reported_working_directory() {
    let temp = tempfile::tempdir().unwrap();
    let cwd = temp.path().join("dir with space-é");
    std::fs::create_dir_all(&cwd).unwrap();
    let cwd = cwd.canonicalize().unwrap();
    let mut encoded = String::new();
    for byte in cwd.to_string_lossy().as_bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'.' | b'_' | b'~' | b'/' | b'-' => {
                encoded.push(*byte as char);
            }
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }

    let mut state = State::new();
    state.panes[0]
        .session
        .feed(format!("\x1b]7;file://{encoded}\x07").as_bytes());
    state.panes[0].session.flush_events_for_test();
    state.new_tab();
    assert_eq!(
        state.panes[state.active].session.cwd(),
        Some(cwd.to_string_lossy().as_ref())
    );
    state.split();
    assert_eq!(
        state.panes[state.active].session.cwd(),
        Some(cwd.to_string_lossy().as_ref())
    );
}

#[test]
fn workspace_roundtrip_preserves_session_ids_in_visual_order() {
    let (mut state, _dir) = persistent_state();
    let id_a = "aaaaaaaaaaaaaaaaaaaaaaaa";
    let id_b = "bbbbbbbbbbbbbbbbbbbbbbbb";
    state.restore_workspace(crate::workspace::Workspace {
        tabs: vec![
            crate::workspace::SavedTab {
                id: 0,
                pinned: false,
                layout: None,
                panes: vec![
                    saved_persistent("/tmp", id_a),
                    saved_persistent("/var", id_b),
                ],
            },
            crate::workspace::SavedTab {
                id: 1,
                pinned: false,
                layout: None,
                panes: vec![saved_persistent("/", id_a)],
            },
        ],
        active_pane: 0,
    });
    // Deferred restores expose their ids before ever starting.
    assert_eq!(state.panes[0].session.persistent_id(), Some(id_a));
    assert_eq!(state.panes[1].session.persistent_id(), Some(id_b));
    // The duplicate id in the second tab degrades to a fresh shell: one id, one pane.
    assert_eq!(state.panes[2].session.persistent_id(), None);

    let workspace = crate::workspace::Workspace::from_state(&state);
    assert_eq!(workspace.tabs[0].panes[0].session_id.as_deref(), Some(id_a));
    assert_eq!(workspace.tabs[0].panes[1].session_id.as_deref(), Some(id_b));
    assert_eq!(workspace.tabs[1].panes[0].session_id, None);
}

#[test]
fn workspace_legacy_json_without_session_ids_loads() {
    let legacy = r#"{"tabs":[{"id":0,"pinned":false,"panes":[{"cwd":"/tmp","weight":1.0}]}],"active_pane":0}"#;
    let workspace: crate::workspace::Workspace = serde_json::from_str(legacy).expect("legacy");
    assert_eq!(workspace.tabs[0].panes[0].session_id, None);
    assert_eq!(workspace.tabs[0].panes[0].cwd.as_deref(), Some("/tmp"));
}

#[test]
fn session_id_targets_the_same_pane_across_reorders_and_splits() {
    let (mut state, _dir) = persistent_state();
    let id = "cccccccccccccccccccccccc";
    state.restore_workspace(crate::workspace::Workspace {
        tabs: vec![
            crate::workspace::SavedTab {
                id: 0,
                pinned: false,
                layout: None,
                panes: vec![
                    saved_persistent("/tmp", id),
                    saved_persistent("/var", "dddddddddddddddddddddddd"),
                ],
            },
            crate::workspace::SavedTab {
                id: 1,
                pinned: false,
                layout: None,
                panes: vec![crate::workspace::SavedPane {
                    cwd: None,
                    weight: 1.0,
                    resume: None,
                    session_id: None,
                }],
            },
        ],
        active_pane: 0,
    });
    let resolve = |state: &State| {
        state
            .panes
            .iter()
            .position(|pane| pane.session.persistent_id() == Some(id))
    };
    let before = resolve(&state).expect("present");
    // Reordering tabs and splitting panes shuffles pane indexes; the id never moves.
    state.reorder_tab(0, 1, true);
    state.focus(before);
    state.split();
    let after = resolve(&state).expect("still present");
    assert_eq!(
        state.panes[after].session.persistent_id(),
        Some(id),
        "the stable id still resolves after reorder and split"
    );
    // ipc targeting resolves it too.
    let args = serde_json::json!({ "session_id": id });
    assert_eq!(state.ipc_pane(&args), Ok(after));
}

#[test]
fn replace_workspace_replaces_tabs_panes_and_focus() {
    let mut state = State::new();
    state.split();
    state.new_tab();
    assert_eq!(state.panes.len(), 3);

    let saved = crate::workspace::Workspace {
        tabs: vec![
            crate::workspace::SavedTab {
                id: 0,
                pinned: false,
                layout: None,
                panes: vec![crate::workspace::SavedPane {
                    cwd: Some(String::from("/tmp")),
                    weight: 1.0,
                    resume: None,
                    session_id: None,
                }],
            },
            crate::workspace::SavedTab {
                id: 1,
                pinned: false,
                layout: None,
                panes: vec![
                    crate::workspace::SavedPane {
                        cwd: Some(String::from("/var")),
                        weight: 1.0,
                        resume: None,
                        session_id: None,
                    },
                    crate::workspace::SavedPane {
                        cwd: Some(String::from("/")),
                        weight: 1.0,
                        resume: None,
                        session_id: None,
                    },
                ],
            },
        ],
        active_pane: 2,
    };
    state.replace_workspace(saved);
    assert_eq!(state.panes.len(), 3);
    assert_eq!(state.groups(), vec![0, 1]);
    assert_eq!(state.active, 2);
    assert_eq!(state.panes[1].session.cwd(), Some("/var"));
    assert_eq!(state.panes[2].session.cwd(), Some("/"));
    assert!(state.search.is_none());
    assert!(state.zoomed.is_none());
}
