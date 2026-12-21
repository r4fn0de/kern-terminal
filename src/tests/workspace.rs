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
        ..Default::default()
    };
    state.restore_workspace(crate::workspace::Workspace {
        name: None,
        tabs: vec![tab(0, "/tmp"), tab(1, "/var"), tab(2, "/"), tab(0, "/")],
        active_pane: 2,
        session_order: Vec::new(),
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
        name: None,
        tabs: vec![
            crate::workspace::SavedTab {
                id: 0,
                pinned: false,
                layout: None,
                panes: vec![
                    saved_persistent("/tmp", id_a),
                    saved_persistent("/var", id_b),
                ],
                ..Default::default()
            },
            crate::workspace::SavedTab {
                id: 1,
                pinned: false,
                layout: None,
                panes: vec![saved_persistent("/", id_a)],
                ..Default::default()
            },
        ],
        active_pane: 0,
        session_order: Vec::new(),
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
        name: None,
        tabs: vec![
            crate::workspace::SavedTab {
                id: 0,
                pinned: false,
                layout: None,
                panes: vec![
                    saved_persistent("/tmp", id),
                    saved_persistent("/var", "dddddddddddddddddddddddd"),
                ],
                ..Default::default()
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
                ..Default::default()
            },
        ],
        active_pane: 0,
        session_order: Vec::new(),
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
        name: None,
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
                ..Default::default()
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
                ..Default::default()
            },
        ],
        active_pane: 2,
        session_order: Vec::new(),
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

#[test]
fn session_choices_filter_and_offer_create_and_new() {
    let mut state = State::new();
    state.session_name = String::from("default");
    state.sessions = Some(crate::state::SessionPicker::default());
    let choices = state.session_choices();
    assert!(
        choices
            .iter()
            .any(|c| matches!(c, crate::state::SessionChoice::Session(n) if n == "default"))
    );
    assert!(
        choices
            .iter()
            .any(|c| matches!(c, crate::state::SessionChoice::New))
    );

    state.session_edit.replace_text("work");
    state.sessions = Some(crate::state::SessionPicker::default());
    let choices = state.session_choices();
    assert!(
        choices
            .iter()
            .any(|c| matches!(c, crate::state::SessionChoice::Create(n) if n == "work"))
    );
    assert!(
        !choices
            .iter()
            .any(|c| matches!(c, crate::state::SessionChoice::New))
    );

    state.session_edit.replace_text("bad name");
    state.sessions = Some(crate::state::SessionPicker::default());
    let choices = state.session_choices();
    assert!(
        !choices
            .iter()
            .any(|c| matches!(c, crate::state::SessionChoice::Create(_)))
    );

    state.session_edit.replace_text("default");
    state.sessions = Some(crate::state::SessionPicker {
        rename: true,
        ..Default::default()
    });
    assert!(state.session_choices().is_empty());
}

#[test]
fn command_shift_s_opens_session_picker_overlay() {
    let mut rt = configured_runtime();
    rt.frame(0.0);
    assert!(rt.find("session-picker").is_none());
    for key in [Key::Text(String::from("s")), Key::Command('s')] {
        rt.key(KeyEvent {
            key,
            mods: Mods {
                cmd: true,
                shift: true,
                logo: true,
                ..Mods::default()
            },
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.sessions.is_some(), "shortcut opens picker state");
        assert!(
            rt.find("session-picker").is_some(),
            "picker overlay renders"
        );
        rt.key(bare_key(Key::Escape));
        rt.frame(1.0 / 60.0);
    }
}

#[test]
fn clicking_top_session_selector_opens_session_picker() {
    let mut rt = configured_runtime();
    rt.update(|s, _| s.config.tab_layout = crate::config::TabLayout::Horizontal);
    rt.frame(0.0);
    let (x, y) = rt.find("session-selector").expect("top session selector");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.sessions.is_some());
    assert!(rt.find("session-picker").is_some());
}

#[test]
fn clicking_outside_session_picker_closes_it() {
    let mut rt = configured_runtime();
    rt.update(|s, _| s.config.tab_layout = crate::config::TabLayout::Horizontal);
    rt.frame(0.0);
    let (x, y) = rt.find("session-selector").expect("top session selector");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.sessions.is_some());
    rt.pointer_down(880.0, 540.0);
    rt.pointer_up(880.0, 540.0);
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state.sessions.is_none(),
        "outside click dismisses picker"
    );
}

#[test]
fn right_clicking_session_row_opens_context_menu() {
    let mut rt = configured_runtime();
    rt.update(|s, _| s.config.tab_layout = crate::config::TabLayout::Horizontal);
    rt.frame(0.0);
    let (x, y) = rt.find("session-selector").expect("top session selector");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    let (rx, ry) = rt.find("session-row-0").expect("first session row");
    rt.secondary_down(rx, ry);
    rt.secondary_up(rx, ry);
    rt.frame(1.0 / 60.0);
    let menu = rt.popup_menu().expect("session row menu");
    for id in ["new-tab", "rename", "move-up", "move-down", "close"] {
        menu_item(menu, id);
    }
}

#[test]
fn sidebar_lists_named_sessions() {
    let mut rt = configured_runtime();
    rt.frame(0.0);
    assert!(rt.find("sidebar-sessions").is_some());
    assert!(rt.find("sidebar-session-header-default").is_some());
    assert!(rt.find("sidebar-session-new-default").is_some());
    assert!(rt.find("sidebar-session-section-default").is_some());
}

/// Tapping rows across sessions in the sidebar: grouped rendering, pinned order,
/// collapse, split-aware focus, stale rows, and the stale-resume icon regression. Runs
/// in an isolated child so named workspaces never touch the user's real sessions.
#[test]
fn sidebar_groups_all_tabs_and_selects_by_session_and_id() {
    if std::env::var_os("KERN_TEST_SIDEBAR_SESSIONS").is_none() {
        let isolated = tempfile::tempdir().unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "tests::workspace::sidebar_groups_all_tabs_and_selects_by_session_and_id",
                "--nocapture",
            ])
            .env("KERN_TEST_SIDEBAR_SESSIONS", "1")
            .env("XDG_CONFIG_HOME", isolated.path())
            .env_remove("KERN_SOCKET")
            .env_remove("KERN_SESSION_ID")
            .env_remove("KERN_PANE")
            .status()
            .unwrap();
        assert!(status.success(), "isolated child failed");
        return;
    }

    use crate::config::TabLayout;
    use crate::workspace::{SavedPane, SavedTab, Workspace};

    let shell_pane = |cwd: &str| SavedPane {
        cwd: Some(cwd.to_string()),
        ..SavedPane::default()
    };
    // A stale Pi resume under a Developer cwd: history, not a running program.
    let pi_resume_pane = SavedPane {
        cwd: Some(String::from("/Users/test/Developer")),
        resume: Some(crate::resume::ResumeRecord {
            argv: vec![String::from("pi")],
            cwd: Some(String::from("/Users/test/Developer")),
            pid: 42,
            time: 1000,
        }),
        ..SavedPane::default()
    };

    let beta = Workspace {
        tabs: vec![
            SavedTab {
                id: 0,
                panes: vec![
                    shell_pane("/tmp/beta-zero-a"),
                    shell_pane("/tmp/beta-zero-b"),
                ],
                title: Some(String::from("beta zero")),
                ..Default::default()
            },
            SavedTab {
                id: 1,
                pinned: true,
                custom_name: Some(String::from("custom one")),
                panes: vec![shell_pane("/tmp/beta-one")],
                title: Some(String::from("beta one")),
                ..Default::default()
            },
        ],
        active_pane: 0,
        ..Default::default()
    };
    beta.save_named("beta").unwrap();
    let alpha = Workspace {
        tabs: vec![
            SavedTab {
                id: 0,
                panes: vec![pi_resume_pane],
                ..Default::default()
            },
            SavedTab {
                id: 1,
                panes: vec![shell_pane("/tmp/alpha-one")],
                title: Some(String::from("alpha one")),
                ..Default::default()
            },
        ],
        active_pane: 0,
        ..Default::default()
    };
    alpha.save_named("alpha").unwrap();

    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.config.tab_layout = TabLayout::Sidebar;
        s.new_tab();
        s.session_order = vec![
            String::from("beta"),
            String::from("default"),
            String::from("alpha"),
        ];
        s.load_session_catalog();
    });
    settle_motion(&mut rt);

    // Every session renders all of its rows at once, ids repeating across sessions.
    for key in [
        "sidebar-saved-tab-beta-0",
        "sidebar-saved-tab-beta-1",
        "sidebar-saved-tab-alpha-0",
        "sidebar-saved-tab-alpha-1",
    ] {
        assert!(rt.find(key).is_some(), "missing row {key}");
    }
    // The stale Pi resume must not resurrect a Pi icon: the row shows a plain shell.
    assert!(
        rt.find("sidebar-saved-tab-icon-alpha-0-glyph-shell")
            .is_some(),
        "stale Pi resume renders a shell icon"
    );
    assert!(rt.find("sidebar-saved-tab-icon-alpha-0-glyph-pi").is_none());
    // Pinned rows sort before unpinned ones inside their own session.
    let pinned_y = element_rect(&rt, "sidebar-saved-tab-beta-1")[1];
    let unpinned_y = element_rect(&rt, "sidebar-saved-tab-beta-0")[1];
    assert!(pinned_y < unpinned_y, "pinned beta row first");

    // Collapsing alpha hides only alpha's rows; expanding brings them back.
    let (x, y) = rt
        .find("sidebar-session-header-alpha")
        .expect("alpha header");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle_motion(&mut rt);
    assert!(rt.find("sidebar-saved-tab-alpha-0").is_none());
    assert!(rt.find("sidebar-saved-tab-beta-0").is_some());
    let (x, y) = rt
        .find("sidebar-session-header-alpha")
        .expect("alpha header");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle_motion(&mut rt);
    assert!(rt.find("sidebar-saved-tab-alpha-0").is_some());

    // Tapping beta's pinned custom-named tab switches straight into it: beta's first
    // tab is a two-pane split, so tab 1's first pane is flattened index 2.
    let (x, y) = rt
        .find("sidebar-saved-tab-beta-1")
        .expect("beta pinned row");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    // The very first frame after the switch already shows both the incoming live rows
    // and the outgoing session's freshly saved rows at full opacity and scale.
    rt.frame(1.0 / 60.0);
    for key in [
        "sidebar-app-icon-1-glyph-shell",
        "sidebar-saved-tab-icon-default-1-glyph-shell",
    ] {
        let glyph = rt
            .elements()
            .into_iter()
            .find(|el| el.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing element {key}"));
        assert!(
            !glyph.exiting && glyph.opacity > 0.999 && (glyph.scale - 1.0).abs() < 0.001,
            "{key} should land instantly, got {glyph:?}"
        );
    }
    settle_motion(&mut rt);
    assert_eq!(rt.state.session_name, "beta");
    assert_eq!(rt.state.active_group(), 1);
    assert_eq!(rt.state.active, 2);
    assert_eq!(
        rt.state
            .tabs
            .get(&1)
            .and_then(|meta| meta.custom_name.clone()),
        Some(String::from("custom one"))
    );
    assert!(rt.state.group_pinned(1));
    assert_eq!(
        rt.state.session_order,
        vec![
            String::from("beta"),
            String::from("default"),
            String::from("alpha")
        ]
    );
    // The session we left is itself listed with all of its rows.
    assert!(rt.find("sidebar-saved-tab-default-0").is_some());
    assert!(rt.find("sidebar-saved-tab-default-1").is_some());

    // Clicking back lands in default's second tab, still with no Pi icon anywhere.
    let (x, y) = rt.find("sidebar-saved-tab-default-1").expect("default row");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle_motion(&mut rt);
    assert_eq!(rt.state.session_name, "default");
    assert_eq!(rt.state.active_group(), 1);
    assert!(
        rt.find("sidebar-saved-tab-icon-alpha-0-glyph-shell")
            .is_some(),
        "stale Pi resume still renders a shell icon after switching"
    );

    // A stale cached row whose tab no longer exists in the file cannot replace the
    // current session: the error surfaces and nothing switches.
    rt.update(|s, _| {
        s.saved_sessions
            .get_mut("alpha")
            .unwrap()
            .iter_mut()
            .find(|tab| tab.id == 0)
            .unwrap()
            .id = 9;
    });
    settle_motion(&mut rt);
    let (x, y) = rt
        .find("sidebar-saved-tab-alpha-9")
        .expect("stale alpha row");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle_motion(&mut rt);
    assert_eq!(rt.state.session_name, "default", "stale row never switches");

    // Reloading the catalog drops the stale mutation; clicking the Pi-resume shell tab
    // opens a plain shell whose icon and title never mention Pi.
    rt.update(|s, _| s.load_session_catalog());
    settle_motion(&mut rt);
    let (x, y) = rt
        .find("sidebar-saved-tab-alpha-0")
        .expect("alpha row restored");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle_motion(&mut rt);
    assert_eq!(rt.state.session_name, "alpha");
    assert!(rt.find("sidebar-app-icon-0-glyph-shell").is_some());
    assert!(rt.find("sidebar-app-icon-0-glyph-pi").is_none());
    assert_eq!(rt.state.tab_display_title(0), "Developer");
}

/// Live host samples, not resume history, decide what icon an inactive saved tab shows.
#[test]
fn saved_session_icons_follow_live_hosts_not_resume_history() {
    use crate::workspace::{SavedPane, SavedTab};

    let mut state = State::new();
    state.cache_session(
        "work",
        vec![SavedTab {
            id: 0,
            panes: vec![SavedPane {
                cwd: Some(String::from("/Users/test/Developer")),
                session_id: Some(String::from("abc123")),
                resume: Some(crate::resume::ResumeRecord {
                    argv: vec![String::from("pi")],
                    cwd: Some(String::from("/Users/test/Developer")),
                    pid: 42,
                    time: 1000,
                }),
                ..SavedPane::default()
            }],
            ..Default::default()
        }],
    );
    let info = |icon: Option<&str>| crate::persistence::Info {
        id: String::from("abc123"),
        pid: 1,
        attached: false,
        cwd: None,
        title: String::new(),
        icon: icon.map(str::to_string),
    };
    // A host reporting Pi in the foreground lights the row up.
    assert!(state.update_saved_session_icons(&[info(Some("pi"))]));
    assert_eq!(
        state.saved_sessions["work"][0].icon,
        Some(crate::ui::app_icon::AppKind::Pi)
    );
    // When Pi exits the very next sample clears it, even though the resume record
    // still says pi forever.
    assert!(state.update_saved_session_icons(&[info(Some("shell"))]));
    assert_eq!(state.saved_sessions["work"][0].icon, None);
    // Legacy hosts without an icon field and unreachable hosts are idle shells too,
    // and a steady state reports no further change.
    assert!(!state.update_saved_session_icons(&[info(Some("shell"))]));
    assert!(!state.update_saved_session_icons(&[info(None)]));
    assert_eq!(state.saved_sessions["work"][0].icon, None);

    // Live titles follow the host both ways: a real title lands, a cleared or generic
    // one resets the hint so the cwd fallback shows instead of a frozen program name.
    // An icon-only tab — no title, no cwd — still labels itself after the live program.
    assert!(state.update_saved_session_icons(&[info(Some("pi"))]));
    assert_eq!(state.saved_sessions["work"][0].display_label(), "Pi");
    assert!(state.update_saved_session_icons(&[info(Some("shell"))]));

    // Live host cwds sync into the saved pane: a shell in /tmp/Other relabels the row.
    let cwd_info = crate::persistence::Info {
        cwd: Some(String::from("/tmp/Other")),
        ..info(Some("shell"))
    };
    assert!(state.update_saved_session_icons(std::slice::from_ref(&cwd_info)));
    assert_eq!(
        state.saved_sessions["work"][0].panes[0].cwd.as_deref(),
        Some("/tmp/Other")
    );
    assert_eq!(state.saved_sessions["work"][0].display_label(), "Other");
    assert!(!state.update_saved_session_icons(&[cwd_info]));

    let titled = |title: &str| crate::persistence::Info {
        title: String::from(title),
        ..info(Some("shell"))
    };
    assert!(state.update_saved_session_icons(&[titled("pi — kern-terminal")]));
    assert_eq!(
        state.saved_sessions["work"][0].title.as_deref(),
        Some("pi — kern-terminal")
    );
    assert!(!state.update_saved_session_icons(&[titled("pi — kern-terminal")]));
    assert!(state.update_saved_session_icons(&[titled("")]));
    assert_eq!(state.saved_sessions["work"][0].title, None);
    assert!(state.update_saved_session_icons(&[titled("pi — kern-terminal")]));
    assert!(state.update_saved_session_icons(&[titled("shell")]));
    assert_eq!(state.saved_sessions["work"][0].title, None);
    assert!(!state.update_saved_session_icons(&[titled("shell")]));

    // Finished OSC statuses are history: only a still-running program contributes an
    // app identity, so a completed Pi must never light up any row or tab.
    state
        .pane_mut()
        .session
        .feed(b"\x1b]7501;state=working:app=pi\x07");
    assert_eq!(state.pane().session.current_app().as_deref(), Some("pi"));
    state.pane_mut().session.feed(b"\x1b]7501;state=done\x07");
    assert_eq!(state.pane().session.current_app(), None);
    // The Done status itself is still there for badges and notifications.
    assert!(state.pane().session.program_status().is_some());
}

/// While a persistent tab is still reattaching, its last live-host icon stays on the
/// row instead of flashing a shell — but only for matching ids of the same session.
#[test]
fn reattaching_tab_keeps_its_last_live_icon_only_for_matching_ids() {
    use crate::ui::app_icon::AppKind;
    use crate::workspace::{SavedPane, SavedTab};

    let id = "0123456789abcdef01234567";
    let other = "fedcba9876543210fedcba98";
    let mut state = State::new();
    state.pane_mut().session.enable_persistence(Some(id));
    state.cache_session(
        "default",
        vec![SavedTab {
            id: 0,
            icon: Some(AppKind::Pi),
            panes: vec![SavedPane {
                session_id: Some(id.to_string()),
                ..SavedPane::default()
            }],
            ..Default::default()
        }],
    );
    assert_eq!(state.reconnecting_tab_icon(0), Some(AppKind::Pi));
    // Rapid A-B-A switching before snapshots arrive must not wipe the cache either.
    assert_eq!(
        crate::workspace::Workspace::from_state(&state).tabs[0].icon,
        Some(AppKind::Pi)
    );
    // A replaced session whose id no longer matches the saved record gets no icon.
    state.pane_mut().session.enable_persistence(Some(other));
    assert_eq!(state.reconnecting_tab_icon(0), None);
}

fn command_shift_s_key() -> KeyEvent {
    KeyEvent {
        key: Key::Command('s'),
        mods: Mods {
            cmd: true,
            shift: true,
            logo: true,
            ..Mods::default()
        },
    }
}

fn open_session_picker(rt: &mut rune::Runtime<State>) {
    rt.key(command_shift_s_key());
    rt.frame(1.0 / 60.0);
    assert!(rt.state.sessions.is_some(), "picker opens");
}

fn focused_element_info(rt: &rune::Runtime<State>) -> rune::runtime::ElementInfo {
    rt.elements()
        .into_iter()
        .find(|element| element.focused)
        .expect("a focused element")
}

#[test]
fn session_picker_field_types_filters_and_edits() {
    let mut rt = configured_runtime();
    rt.frame(0.0);
    open_session_picker(&mut rt);
    assert!(rt.state.session_edit.focused, "picker field focused");
    let focused = focused_element_info(&rt);
    assert!(focused.caret.is_some(), "focused field shows a caret");
    assert_eq!(
        rt.state.session_edit.anchor,
        rt.state.session_edit.text.len(),
        "caret starts at the end"
    );

    // Typing reaches the field exactly once per keypress and filters the list.
    for ch in "de".chars() {
        rt.key(text_key(&ch.to_string()));
    }
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.session_edit.text, "de");
    assert_eq!(rt.state.sessions.as_ref().unwrap().selected, 0);

    // Plain arrows navigate the list; modified arrows never do.
    rt.key(bare_key(Key::Down));
    assert_eq!(rt.state.sessions.as_ref().unwrap().selected, 1);
    rt.key(bare_key(Key::Up));
    assert_eq!(rt.state.sessions.as_ref().unwrap().selected, 0);
    rt.key(KeyEvent {
        key: Key::Down,
        mods: Mods {
            alt: true,
            ..Mods::default()
        },
    });
    assert_eq!(
        rt.state.sessions.as_ref().unwrap().selected,
        0,
        "modified arrows are the field's, not the list's"
    );

    // Cmd+A then paste replaces the whole draft through the real editing path.
    rt.key(command_key(Key::Command('a')));
    rt.frame(1.0 / 60.0);
    rt.paste("sessionx");
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.session_edit.text, "sessionx");

    // Shift+Left selects the last char and typing replaces it.
    rt.key(KeyEvent {
        key: Key::Left,
        mods: Mods {
            shift: true,
            ..Mods::default()
        },
    });
    rt.key(text_key("X"));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.session_edit.text, "sessionX");

    // Tab is consumed by the overlay instead of moving focus out of it.
    rt.key(bare_key(Key::Tab));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.session_edit.focused, "Tab cannot leave the picker");

    rt.key(bare_key(Key::Escape));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.sessions.is_none(), "Escape closes the picker");
}

#[test]
fn session_picker_caret_blinks_with_window_focus() {
    let mut rt = configured_runtime();
    rt.frame(0.0);
    open_session_picker(&mut rt);
    rt.window_focus(true);
    rt.set_system_caret_blink(Some((0.5, 0.5)));
    rt.frame(0.0);

    let caret = focused_element_info(&rt)
        .caret
        .expect("focused field reports a caret line");
    let caret_quads = |rt: &rune::Runtime<State>| {
        rt.instances
            .iter()
            .filter(|quad| {
                quad.rect[2] <= 3.0
                    && quad.rect[0] >= caret[0] - 1.0
                    && quad.rect[0] + quad.rect[2] <= caret[0] + caret[2] + 1.0
                    && quad.rect[1] >= caret[1] - 1.0
                    && quad.rect[1] + quad.rect[3] <= caret[1] + caret[3] + 1.0
            })
            .count()
    };
    assert!(caret_quads(&rt) >= 1, "caret visible at t = 0");
    rt.frame(0.51);
    assert_eq!(caret_quads(&rt), 0, "caret hidden after the on period");
    rt.frame(0.5);
    assert!(caret_quads(&rt) >= 1, "caret visible again after a full cycle");
}

#[test]
fn session_rename_field_selects_edits_and_commits() {
    if std::env::var_os("KERN_TEST_RENAME_FIELD").is_none() {
        let isolated = tempfile::tempdir().unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "tests::workspace::session_rename_field_selects_edits_and_commits",
                "--nocapture",
            ])
            .env("KERN_TEST_RENAME_FIELD", "1")
            .env("XDG_CONFIG_HOME", isolated.path())
            .env_remove("KERN_SOCKET")
            .env_remove("KERN_SESSION_ID")
            .env_remove("KERN_PANE")
            .status()
            .unwrap();
        assert!(status.success(), "isolated child failed");
        return;
    }

    let mut rt = configured_runtime();
    rt.update(|s, _| s.config.tab_layout = crate::config::TabLayout::Horizontal);
    rt.frame(0.0);
    let (x, y) = rt.find("session-selector").expect("session selector");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    let (rx, ry) = rt.find("session-row-0").expect("first session row");
    rt.secondary_down(rx, ry);
    rt.secondary_up(rx, ry);
    rt.frame(1.0 / 60.0);
    rt.resolve_popup(Some("rename")).unwrap();
    rt.frame(1.0 / 60.0);

    let picker = rt.state.sessions.as_ref().expect("picker stays open");
    assert!(picker.rename, "context rename switches to rename mode");
    let target = picker.rename_target.clone().expect("rename target");
    assert_eq!(rt.state.session_edit.text, target);
    assert!(rt.state.session_edit.focused, "rename field focused");
    assert_eq!(
        rt.state.session_edit.anchor,
        target.len(),
        "caret starts at the end of the draft"
    );

    // A click inside the field neither closes the picker nor blurs the field.
    let rect = focused_element_info(&rt).rect;
    let cy = rect[1] + rect[3] / 2.0;
    rt.pointer_down(rect[0] + 2.0, cy);
    rt.pointer_up(rect[0] + 2.0, cy);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.sessions.is_some(), "clicking the field keeps the picker");
    assert!(rt.state.session_edit.focused, "field stays focused");

    // Dragging across a few glyphs selects a partial nonzero subrange.
    rt.pointer_down(rect[0] + 2.0, cy);
    rt.frame(1.0 / 60.0);
    for step in 1..=4 {
        rt.pointer_move(rect[0] + 2.0 + 25.0 * step as f32 / 4.0, cy);
        rt.frame(1.0 / 60.0);
    }
    rt.pointer_up(rect[0] + 27.0, cy);
    rt.frame(1.0 / 60.0);
    let (anchor, focus) = (rt.state.session_edit.anchor, rt.state.session_edit.focus);
    let range = anchor.min(focus)..anchor.max(focus);
    assert!(!range.is_empty(), "drag selects a nonzero range");
    assert!(
        range.end - range.start < target.len(),
        "drag selection is partial, not the whole draft"
    );

    // Typing replaces just the selection.
    rt.key(text_key("Z"));
    rt.frame(1.0 / 60.0);
    let after = rt.state.session_edit.text.clone();
    assert_eq!(
        after.len(),
        target.len() - (range.end - range.start) + 1,
        "the selection is replaced by the typed glyph"
    );

    // Cmd+A, paste a valid name, Enter commits and closes.
    rt.key(command_key(Key::Command('a')));
    rt.frame(1.0 / 60.0);
    rt.paste("renamed1");
    rt.frame(1.0 / 60.0);
    rt.key(bare_key(Key::Enter));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.sessions.is_none(), "successful rename closes");
    assert!(
        rt.state.session_names().iter().any(|n| n == "renamed1"),
        "the session carries the new name"
    );

    // Reopening and committing the unchanged name dismisses without touching disk:
    // rename_named_session returns before any write when old == new.
    rt.update(|s, tx| {
        let _ = tx;
        s.open_rename_session(Some(String::from("renamed1")));
    });
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.session_edit.text, "renamed1");
    rt.key(bare_key(Key::Enter));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.sessions.is_none(), "unchanged rename dismisses");

    // An invalid name keeps the draft, the target and the focus.
    rt.update(|s, tx| {
        let _ = tx;
        s.open_rename_session(Some(String::from("renamed1")));
    });
    rt.frame(1.0 / 60.0);
    rt.key(command_key(Key::Command('a')));
    rt.paste("bad name");
    rt.frame(1.0 / 60.0);
    rt.key(bare_key(Key::Enter));
    rt.frame(1.0 / 60.0);
    let picker = rt.state.sessions.as_ref().expect("invalid rename keeps the picker");
    assert!(picker.rename);
    assert_eq!(
        rt.state.session_edit.text, "bad name",
        "the invalid draft survives for fixing"
    );
    assert!(rt.state.session_edit.focused, "field stays focused");
    rt.key(bare_key(Key::Escape));
    rt.frame(1.0 / 60.0);
}
