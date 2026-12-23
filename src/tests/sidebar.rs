use super::*;

#[test]
fn hidden_sidebar_keeps_session_header_controls_visible() {
    let mut rt = configured_runtime();
    rt.state.config.sidebar = false;
    rt.update(|s, _| {
        s.new_tab();
        s.new_tab();
    });
    rt.frame(0.0);

    assert!(rt.find("sidebar").is_none());
    assert!(rt.find("tabs").is_none());
    assert!(rt.find("tab-0").is_none());
    for key in ["session-header", "sidebar-toggle", "tab-new"] {
        assert!(rt.find(key).is_some(), "missing hidden-sidebar key {key}");
    }
    assert!(rt.find("tab-settings").is_none());
    let toggle = element_rect(&rt, "sidebar-toggle");
    let new_tab = element_rect(&rt, "tab-new");
    assert!(
        (toggle[0] - 80.0).abs() < 0.01,
        "sidebar toggle starts at x={}, not immediately right of the traffic lights",
        toggle[0]
    );
    assert!(new_tab[0] > toggle[0]);
    assert!(new_tab[0] + new_tab[2] <= 900.0);
    assert_eq!(element_rect(&rt, "card")[0], 6.0);
}

#[test]
fn session_header_compacts_path_titles_and_shows_subtitles() {
    let mut rt = configured_runtime();
    rt.state.config.sidebar = false;
    rt.update(|s, _| {
        s.pane_mut().title = String::from("user@host:~/a/b/kern-terminal");
        s.pane_mut().session.title = String::from("user@host:~/a/b/kern-terminal");
        s.new_tab();
        s.pane_mut().title = String::from("pi");
        s.pane_mut().session.title = String::from("pi");
        s.select_group(0);
    });
    rt.frame(0.0);

    let elements = rt.elements();
    assert!(
        elements
            .iter()
            .any(|element| element.text.as_deref() == Some("kern-terminal")),
        "session header should show the compact session title"
    );
    assert!(
        elements
            .iter()
            .any(|element| element.text.as_deref() == Some("~/a/b/kern-terminal")),
        "session header should show the full path as a calm subtitle"
    );
}

#[test]
fn long_program_titles_truncate_in_the_session_header() {
    let long_title = "nvim src/main.rs --with-an-extremely-long-command-line-title-that-cannot-fit-and-continues-with-even-more-command-line-context";
    let mut rt = configured_runtime();
    rt.state.config.sidebar = false;
    rt.update(|s, _| {
        s.pane_mut().title = String::from(long_title);
        s.pane_mut().session.title = String::from(long_title);
    });
    rt.frame(0.0);

    let elements = rt.elements();
    let header = elements
        .iter()
        .find(|element| element.key.as_deref() == Some("session-header"))
        .expect("missing session header");
    let label = elements
        .iter()
        .find(|element| {
            element
                .text
                .as_deref()
                .is_some_and(|text| text.starts_with("nvim src/main.rs"))
        })
        .expect("missing session title");
    assert!(
        label.truncate,
        "session title should use intentional truncation"
    );
    assert!(
        label.text_cut,
        "long session title should be cut with an ellipsis"
    );
    assert!(
        label.rect[0] >= header.rect[0]
            && label.rect[0] + label.rect[2] <= header.rect[0] + header.rect[2],
        "truncated label should stay inside the session header: label {:?}, header {:?}",
        label.rect,
        header.rect
    );
}

#[test]
fn many_sessions_do_not_hide_hidden_header_controls() {
    let mut rt = configured_runtime();
    rt.state.config.sidebar = false;
    rt.update(|s, _| {
        for _ in 0..7 {
            s.new_tab();
        }
    });
    rt.frame(0.0);

    assert!(rt.find("sidebar").is_none());
    assert!(rt.find("tabs").is_none());
    assert!(rt.find("tab-7").is_none());
    for key in ["session-header", "sidebar-toggle", "tab-new"] {
        assert!(
            rt.find(key).is_some(),
            "missing hidden-header control {key} with many sessions"
        );
    }
    assert!(rt.find("tab-settings").is_none());
    let toggle = element_rect(&rt, "sidebar-toggle");
    let new_tab = element_rect(&rt, "tab-new");
    assert!(toggle[0] >= 80.0);
    assert!(new_tab[0] > toggle[0]);
    assert!(new_tab[0] + new_tab[2] <= 900.0);
}

#[test]
fn relative_tab_group_selection_wraps() {
    let mut state = State::new();
    let first = state.active_group();
    state.new_tab();
    let second = state.active_group();
    assert_ne!(first, second);

    state.select_relative_group(1);
    assert_eq!(state.active_group(), first);
    state.select_relative_group(-1);
    assert_eq!(state.active_group(), second);
}

#[test]
fn sidebar_renders_by_default_with_session_chrome() {
    let mut rt = configured_runtime();
    rt.frame(0.0);

    for key in [
        "sidebar",
        "sidebar-tab-0",
        "session-header",
        "sidebar-toggle",
        "tab-new",
    ] {
        assert!(rt.find(key).is_some(), "missing sidebar chrome key {key}");
    }
    assert!(rt.find("tab-settings").is_none());
    assert!(
        rt.find("tabs").is_none(),
        "horizontal tab bar rendered while sidebar is on"
    );
}

#[test]
fn command_b_toggles_sidebar_without_a_top_tab_bar() {
    let mut rt = configured_runtime();
    rt.frame(0.0);
    assert!(rt.find("sidebar").is_some());
    assert!(rt.find("session-header").is_some());
    assert!(rt.find("tabs").is_none());

    rt.key(command_key(Key::Command('b')));
    rt.frame(1.0 / 60.0);
    assert!(rt.find("sidebar").is_none());
    assert!(rt.find("session-header").is_some());
    assert!(rt.find("sidebar-toggle").is_some());
    assert!(rt.find("tab-new").is_some());
    assert!(rt.find("tab-settings").is_none());
    assert!(rt.find("tabs").is_none());
    assert!(rt.find("tab-0").is_none());
    assert!(!rt.state.config.sidebar);

    let (x, y) = rt
        .find("sidebar-toggle")
        .expect("hidden-header sidebar toggle");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(2.0 / 60.0);
    assert!(rt.find("sidebar").is_some());
    assert!(rt.find("session-header").is_some());
    assert!(rt.find("tabs").is_none());
    assert!(rt.state.config.sidebar);
}

#[test]
fn command_shift_b_switches_between_sidebar_and_horizontal_layouts() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.new_tab();
        s.select_group(0);
    });
    rt.frame(0.0);
    assert_eq!(rt.state.config.tab_layout, TabLayout::Sidebar);
    assert!(rt.find("sidebar").is_some());
    assert!(rt.find("session-header").is_some());
    assert!(rt.find("horizontal-tab-bar").is_none());

    let chord = || KeyEvent {
        key: Key::Text(String::from("B")),
        mods: Mods {
            cmd: true,
            shift: true,
            logo: true,
            ..Mods::default()
        },
    };
    rt.key(chord());
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.config.tab_layout, TabLayout::Horizontal);
    assert!(rt.find("sidebar").is_none());
    assert!(rt.find("session-header").is_some());
    assert!(rt.find("horizontal-tab-bar").is_some());
    assert!(rt.find("tab-0").is_some());
    assert!(rt.find("tab-1").is_some());
    assert!(rt.find("tab-new").is_some());
    assert!(rt.find("tab-layout-toggle").is_none());
    assert!(rt.find("tab-settings").is_none());

    rt.key(chord());
    rt.frame(2.0 / 60.0);
    assert_eq!(rt.state.config.tab_layout, TabLayout::Sidebar);
    assert!(rt.find("sidebar").is_some());
    assert!(rt.find("session-header").is_some());
    assert!(rt.find("horizontal-tab-bar").is_none());
    assert!(rt.state.config.sidebar);
}

#[test]
fn horizontal_layout_places_tabs_in_a_full_width_top_bar() {
    let mut rt = configured_runtime();
    rt.update(|s, tx| {
        s.new_tab();
        s.select_group(0);
        s.set_tab_layout(TabLayout::Horizontal, tx);
    });
    rt.frame(0.0);

    assert!(rt.find("sidebar").is_none());
    assert!(rt.find("session-header").is_some());
    assert!(rt.find("horizontal-tab-bar").is_some());
    assert_eq!(element_rect(&rt, "horizontal-tab-bar")[3], 52.0);
    assert_eq!(element_rect(&rt, "traffic-space")[2], 82.0);
    assert_eq!(element_rect(&rt, "card")[0], 6.0);
    assert!(element_rect(&rt, "card")[1] >= 52.0);
    let tab_rect = element_rect(&rt, "tab-0");
    assert_eq!(tab_rect[1], 52.0 - (tab_rect[1] + tab_rect[3]));
    for key in ["tab-0", "tab-1", "tab-new"] {
        assert!(
            rt.find(key).is_some(),
            "missing horizontal chrome key {key}"
        );
    }
    assert!(rt.find("tab-settings").is_none());
    assert!(rt.find("tab-layout-toggle").is_none());
}

#[test]
fn bell_on_active_tab_is_not_unread_but_background_bell_counts() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.pane_mut().session.feed(b"\x07");
        s.pane_mut().session.flush_events_for_test();
        s.refresh();
    });
    rt.frame(0.0);

    assert!(!rt.state.pane().bell);
    assert!(
        !rt.elements()
            .iter()
            .any(|element| element.text.as_deref() == Some("Needs you")
                || element.text.as_deref() == Some("1 needs you"))
    );

    rt.update(|s, _| {
        s.new_tab();
        s.panes[0].session.feed(b"\x07");
        s.panes[0].session.flush_events_for_test();
        s.refresh();
    });
    rt.frame(1.0 / 60.0);

    assert!(rt.state.panes[0].bell);
    assert!(
        rt.elements()
            .iter()
            .any(|element| element.text.as_deref() == Some("1 needs you"))
    );

    rt.update(|s, _| s.select_group(0));
    rt.frame(2.0 / 60.0);
    assert!(!rt.state.panes[0].bell);
    assert!(
        !rt.elements()
            .iter()
            .any(|element| element.text.as_deref() == Some("Needs you")
                || element.text.as_deref() == Some("1 needs you"))
    );
}

#[test]
fn clicking_sidebar_row_selects_group_and_clears_attention() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.new_tab();
        let group = s.active_group();
        s.tab_meta_mut(group).unread = true;
        s.pane_mut().bell = true;
        s.select_group(0);
    });
    rt.frame(0.0);
    assert!(rt.state.tabs.get(&1).is_some_and(|meta| meta.unread));

    let (x, y) = rt.find("sidebar-tab-1").expect("second sidebar row");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);

    assert_eq!(rt.state.active_group(), 1);
    assert!(!rt.state.tabs.get(&1).is_some_and(|meta| meta.unread));
    assert!(
        !rt.state
            .panes
            .iter()
            .any(|pane| pane.group == 1 && pane.bell)
    );
}

#[test]
fn secondary_click_pins_group_into_pinned_section() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.new_tab();
        s.select_group(0);
    });
    settle_motion(&mut rt);
    assert!(rt.find("sidebar-section-pinned").is_none());
    assert!(
        rt.find("pin-backing-1").is_none(),
        "ordinary rows do not mount the pin backing"
    );
    let (old_rect, _, _, _, _) = element_motion(&rt, "sidebar-tab-1");
    let sibling_old_y = element_rect(&rt, "sidebar-tab-0")[1];

    let (x, y) = rt.find("sidebar-tab-1").expect("second sidebar row");
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.frame(0.0);

    let menu = rt.popup_menu().expect("sidebar tab menu");
    assert_eq!(menu_item(menu, "pin").title(), "Pin Tab");
    assert!(!rt.state.tabs.get(&1).is_some_and(|meta| meta.pinned));
    rt.resolve_popup(Some("pin")).unwrap();
    motion_frame(&mut rt);

    assert!(rt.state.tabs.get(&1).is_some_and(|meta| meta.pinned));
    assert!(rt.find("sidebar-section-pinned").is_some());
    let (rect, target, opacity, scale, exiting) = element_motion(&rt, "sidebar-tab-1");
    assert!(
        !exiting,
        "the pinned row is a matched move, not a ghosted remount"
    );
    assert_eq!(opacity, 1.0, "the row does not fade while pinning");
    assert_eq!(scale, 1.0, "the row does not scale while pinning");
    assert!(
        old_rect[1] > rect[1] && rect[1] > target[1],
        "row travels upward after one frame: old={old_rect:?} rect={rect:?} target={target:?}"
    );
    let (sibling_rect, sibling_target, _, _, _) = element_motion(&rt, "sidebar-tab-0");
    assert!(
        sibling_rect[1] > sibling_old_y && sibling_rect[1] < sibling_target[1],
        "the unpinned sibling travels downward too: old_y={sibling_old_y} rect={sibling_rect:?} target={sibling_target:?}"
    );
    assert_eq!(
        rt.elements()
            .iter()
            .filter(|element| element.key.as_deref() == Some("sidebar-tab-1"))
            .count(),
        1,
        "pinning does not duplicate the row"
    );
    let (backing_rect, _, backing_opacity, backing_scale, _) = element_motion(&rt, "pin-backing-1");
    assert_eq!(backing_opacity, 1.0, "pin backing covers the flight");
    assert_eq!(backing_scale, 1.0);
    for index in 0..4 {
        assert!(
            (backing_rect[index] - rect[index]).abs() < 0.01,
            "backing covers the flying row: backing={backing_rect:?} row={rect:?}"
        );
    }
    settle_motion(&mut rt);
    let (_, _, backing_opacity, _, _) = element_motion(&rt, "pin-backing-1");
    assert_eq!(backing_opacity, 0.0, "pin backing disappears after landing");
    let pinned_rect = element_rect(&rt, "sidebar-tab-1");
    assert_eq!(
        pinned_rect, target,
        "pin motion settles at the pinned target"
    );
    assert_eq!(rt.state.active_group(), 0, "pinning does not change focus");

    let (x, y) = rt.find("sidebar-tab-1").expect("pinned sidebar row");
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.frame(0.0);
    let menu = rt.popup_menu().expect("pinned sidebar tab menu");
    assert_eq!(menu_item(menu, "pin").title(), "Unpin Tab");
    assert!(rt.state.tabs.get(&1).is_some_and(|meta| meta.pinned));
    rt.resolve_popup(Some("pin")).unwrap();
    motion_frame(&mut rt);
    let (rect, target, opacity, scale, exiting) = element_motion(&rt, "sidebar-tab-1");
    assert!(!exiting);
    assert_eq!(opacity, 1.0);
    assert_eq!(scale, 1.0);
    assert!(
        pinned_rect[1] < rect[1] && rect[1] < target[1],
        "row travels back downward after one frame: pinned={pinned_rect:?} rect={rect:?} target={target:?}"
    );
    let (_, _, backing_opacity, _, _) = element_motion(&rt, "pin-backing-1");
    assert_eq!(
        backing_opacity, 1.0,
        "unpinning restarts the temporary backing"
    );
    settle_motion(&mut rt);
    let settled = element_rect(&rt, "sidebar-tab-1");
    assert!(
        (settled[1] - old_rect[1]).abs() < 0.1,
        "unpin settles at the original position: {settled:?} vs {old_rect:?}"
    );
    assert_eq!(
        rt.state.active_group(),
        0,
        "unpinning does not change focus"
    );
    assert!(
        rt.elements()
            .iter()
            .all(|element| { element.key.as_deref() != Some("sidebar-tab-1") || !element.exiting }),
        "no exiting ghost remains after pin/unpin"
    );
    assert_eq!(
        rt.elements()
            .iter()
            .filter(|element| element.key.as_deref() == Some("sidebar-tab-1"))
            .count(),
        1,
        "unpinning does not duplicate the row"
    );
}

#[test]
fn pin_row_motion_honors_reduced_motion() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.new_tab();
        s.select_group(0);
    });
    settle_motion(&mut rt);
    rt.set_system_reduced_motion(true);

    rt.update(|s, tx| {
        tx.animated();
        s.set_group_pinned(1, true);
    });
    motion_frame(&mut rt);
    let (rect, target, opacity, scale, exiting) = element_motion(&rt, "sidebar-tab-1");
    assert!(!exiting);
    assert!(opacity > 0.0, "reduced motion fades the remounted row in");
    assert_eq!(scale, 1.0);
    assert_eq!(
        rect, target,
        "reduced motion places the pinned row at its target immediately"
    );
    settle_motion(&mut rt);
    let (_, _, opacity, _, _) = element_motion(&rt, "sidebar-tab-1");
    assert_eq!(opacity, 1.0);
    assert!(
        rt.matched_handovers().is_empty(),
        "reduced motion skips the matched cross-section flight"
    );
    let (_, _, backing_opacity, _, _) = element_motion(&rt, "pin-backing-1");
    assert_eq!(
        backing_opacity, 0.0,
        "reduced motion does not flash the pin backing"
    );
}

#[test]
fn pin_row_motion_reverses_without_popping() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.new_tab();
        s.select_group(0);
    });
    settle_motion(&mut rt);
    let original = element_rect(&rt, "sidebar-tab-1");

    rt.update(|s, tx| {
        tx.animated();
        s.set_group_pinned(1, true);
    });
    motion_frame(&mut rt);
    let before_reversal = element_rect(&rt, "sidebar-tab-1");
    assert!(
        original[1] > before_reversal[1],
        "pin motion is in flight before reversal: {original:?} -> {before_reversal:?}"
    );

    rt.update(|s, tx| {
        tx.animated();
        s.set_group_pinned(1, false);
    });
    motion_frame(&mut rt);
    let (rect, target, opacity, scale, exiting) = element_motion(&rt, "sidebar-tab-1");
    assert!(!exiting);
    assert_eq!(opacity, 1.0);
    assert_eq!(scale, 1.0);
    assert!(
        (rect[1] - before_reversal[1]).abs() < 20.0,
        "reversal continues from the current position instead of popping: {before_reversal:?} -> {rect:?}"
    );
    assert!(
        rect[1] < target[1],
        "the reversed row still has downward travel remaining: {rect:?} vs {target:?}"
    );
    assert_eq!(
        rt.elements()
            .iter()
            .filter(|element| element.key.as_deref() == Some("sidebar-tab-1"))
            .count(),
        1,
        "rapid reversal does not duplicate the row"
    );

    settle_motion(&mut rt);
    let settled = element_rect(&rt, "sidebar-tab-1");
    assert!(
        (settled[1] - original[1]).abs() < 0.1,
        "rapid reversal settles back at the original position: {settled:?} vs {original:?}"
    );
    assert_eq!(rt.state.active_group(), 0);
}

#[test]
fn tab_menu_cancel_does_not_mutate_inactive_tab_in_either_layout() {
    for horizontal in [false, true] {
        let mut rt = configured_runtime();
        rt.update(|s, _| {
            s.new_tab();
            s.select_group(0);
            if horizontal {
                s.config.tab_layout = TabLayout::Horizontal;
                s.scene_tab_layout = None;
            }
        });
        rt.frame(0.0);
        let key = if horizontal { "tab-1" } else { "sidebar-tab-1" };
        let (x, y) = rt.find(key).expect("inactive tab");
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        rt.frame(1.0 / 60.0);

        let menu = rt.popup_menu().expect("inactive tab menu");
        assert_eq!(menu_item(menu, "pin").title(), "Pin Tab");
        assert_eq!(rt.state.active_group(), 0);
        assert!(!rt.state.tabs.get(&1).is_some_and(|meta| meta.pinned));
        assert_eq!(rt.state.panes.len(), 2);

        rt.resolve_popup(None).unwrap();
        rt.frame(2.0 / 60.0);
        assert!(rt.popup_menu().is_none());
        assert_eq!(rt.state.active_group(), 0);
        assert!(!rt.state.tabs.get(&1).is_some_and(|meta| meta.pinned));
        assert_eq!(rt.state.panes.len(), 2);
    }
}

#[test]
fn horizontal_tab_menu_rename_enter_persists_for_the_clicked_group() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.new_tab();
        s.select_group(0);
        s.config.tab_layout = TabLayout::Horizontal;
        s.scene_tab_layout = None;
    });
    rt.frame(0.0);
    let original_active_title = rt.state.tab_display_title(0);

    let (x, y) = rt.find("tab-1").expect("inactive horizontal tab");
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.active_group(), 0);
    rt.resolve_popup(Some("rename")).unwrap();
    rt.frame(2.0 / 60.0);

    assert_eq!(rt.state.renaming_group, Some(1));
    assert_eq!(rt.state.active_group(), 0);
    assert!(rt.find("sidebar-rename-input").is_some());
    rt.key(command_key(Key::Command('a')));
    rt.paste("agent-review");
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    });
    rt.frame(3.0 / 60.0);

    assert_eq!(rt.state.renaming_group, None);
    assert_eq!(rt.state.tab_display_title(1), "agent-review");
    assert_eq!(rt.state.tab_display_title(0), original_active_title);
    assert_eq!(rt.state.active_group(), 0);
}

#[test]
fn tab_menu_split_below_targets_the_clicked_inactive_group() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.new_tab();
        s.select_group(0);
    });
    rt.frame(0.0);

    let (x, y) = rt.find("sidebar-tab-1").expect("inactive sidebar tab");
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.active_group(), 0);
    assert_eq!(rt.state.panes.len(), 2);
    rt.resolve_popup(Some("split-below")).unwrap();
    rt.frame(2.0 / 60.0);

    assert_eq!(rt.state.active_group(), 1);
    assert_eq!(rt.state.panes.len(), 3);
    assert_eq!(
        rt.state.panes.iter().filter(|pane| pane.group == 0).count(),
        1,
        "the previously active tab is not split"
    );
    assert_eq!(
        rt.state.panes.iter().filter(|pane| pane.group == 1).count(),
        2,
        "the clicked tab receives the split"
    );
}

#[test]
fn tab_menu_disables_close_for_the_last_pane() {
    let mut rt = configured_runtime();
    rt.frame(0.0);
    let (x, y) = rt.find("sidebar-tab-0").expect("only sidebar tab");
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.frame(1.0 / 60.0);

    let menu = rt.popup_menu().expect("only tab menu");
    assert!(!menu_item(menu, "close").is_enabled());
    assert!(rt.resolve_popup(Some("close")).is_err());
    assert_eq!(rt.state.panes.len(), 1);
    rt.resolve_popup(None).unwrap();
}

#[test]
fn tab_menu_split_with_a_stale_target_is_a_noop() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.new_tab();
        s.split();
        s.select_group(0);
    });
    rt.frame(0.0);
    let target_motion_id = rt
        .state
        .panes
        .iter()
        .find(|pane| pane.group == 1)
        .expect("first pane of inactive tab")
        .motion_id;

    let (x, y) = rt.find("sidebar-tab-1").expect("inactive sidebar tab");
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.frame(1.0 / 60.0);
    assert!(rt.popup_menu().is_some());
    assert_eq!(rt.state.panes.len(), 3);

    rt.update(|s, _| {
        let index = s
            .panes
            .iter()
            .position(|pane| pane.group == 1 && pane.motion_id == target_motion_id)
            .expect("menu target before it closes");
        s.focus(index);
        s.close_pane();
    });
    rt.frame(2.0 / 60.0);
    assert_eq!(rt.state.panes.len(), 2);
    assert_eq!(
        rt.state.panes.iter().filter(|pane| pane.group == 1).count(),
        1
    );
    let active_before_pick = rt.state.active;

    rt.resolve_popup(Some("split-below")).unwrap();
    rt.frame(3.0 / 60.0);
    assert_eq!(rt.state.panes.len(), 2, "stale target must not split");
    assert_eq!(
        rt.state.panes.iter().filter(|pane| pane.group == 1).count(),
        1,
        "the surviving pane in the clicked tab is not a substitute target"
    );
    assert_eq!(rt.state.active, active_before_pick);
}

#[test]
fn command_r_renames_session_and_escape_cancels() {
    let mut rt = configured_runtime();
    rt.frame(0.0);

    rt.key(command_key(Key::Command('r')));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.renaming_group, Some(0));
    assert!(rt.find("sidebar-rename-input").is_some());

    rt.key(command_key(Key::Command('a')));
    rt.key(bare_key(Key::Backspace));
    for ch in "harp review".chars() {
        rt.key(KeyEvent {
            key: Key::Text(ch.to_string()),
            mods: Mods::default(),
        });
    }
    rt.frame(2.0 / 60.0);
    assert_eq!(rt.state.rename_edit.text, "harp review");
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    });
    rt.frame(3.0 / 60.0);
    assert_eq!(rt.state.renaming_group, None);
    assert_eq!(rt.state.tab_display_title(0), "harp review");
    assert!(
        rt.elements()
            .iter()
            .any(|element| element.text.as_deref() == Some("harp review"))
    );

    rt.key(command_key(Key::Command('r')));
    rt.frame(4.0 / 60.0);
    rt.key(command_key(Key::Command('a')));
    rt.paste("discarded");
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    rt.frame(5.0 / 60.0);
    assert_eq!(rt.state.renaming_group, None);
    assert_eq!(rt.state.tab_display_title(0), "harp review");
}

#[test]
fn hovering_a_sidebar_row_reveals_a_close_button_that_closes_it() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.new_tab();
        s.select_group(0);
    });
    rt.frame(0.0);
    assert_eq!(rt.state.panes.len(), 2);
    assert!(
        rt.elements()
            .iter()
            .all(|element| element.key.as_deref() != Some("sidebar-tab-close-0")),
        "the close button only shows on hover"
    );

    let (x, y) = rt.find("sidebar-tab-0").expect("sidebar row");
    rt.pointer_move(x, y);
    rt.frame(0.0);
    let (x, y) = rt
        .find("sidebar-tab-close-0")
        .expect("close button on hover");
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    assert_eq!(rt.state.panes.len(), 1);
    assert_eq!(rt.state.panes[0].group, 1);
}

#[test]
fn osc_7501_blocked_needs_you_and_titles_the_focused_header() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.pane_mut()
            .session
            .feed(b"\x1b]7501;state=blocked:kind=permission:msg=TmVlZHMgYXBwcm92YWw=\x1b\\");
        s.new_tab();
    });
    rt.frame(0.0);

    assert!(
        rt.elements()
            .iter()
            .any(|element| element.text.as_deref() == Some("1 needs you")),
        "blocked background session should count toward needs-you"
    );

    rt.update(|s, _| s.select_group(0));
    rt.frame(0.0);
    assert!(
        rt.elements().iter().any(|element| {
            element
                .text
                .as_deref()
                .is_some_and(|text| text.starts_with("Permission needed"))
        }),
        "focused blocked session should explain its status in the header"
    );
    assert!(
        rt.elements().iter().any(|element| element
            .text
            .as_deref()
            .is_some_and(|text| text.contains("Needs approval"))),
        "blocked message should be visible beside the status"
    );
}

#[test]
fn osc_7501_working_progress_renders_and_prompt_start_clears_it() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.pane_mut()
            .session
            .feed(b"\x1b]7501;state=working:progress=65\x1b\\");
    });
    rt.frame(0.0);

    assert!(
        rt.elements()
            .iter()
            .any(|element| element.text.as_deref() == Some("Working · 65%")),
        "working progress should render in the session header"
    );

    rt.update(|s, _| {
        s.pane_mut().session.feed(b"\x1b]133;A\x1b\\");
    });
    rt.frame(0.0);
    assert!(
        !rt.elements()
            .iter()
            .any(|element| element.text.as_deref() == Some("Working · 65%")),
        "OSC 133;A should clear working status"
    );
    assert!(rt.state.pane().session.program_status().is_none());
}

#[test]
fn osc_7501_done_survives_prompt_start_and_clears_on_selection() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.pane_mut().session.feed(b"\x1b]7501;state=done\x1b\\");
        s.new_tab();
        s.panes[0].session.feed(b"\x1b]133;A\x1b\\");
    });
    assert_eq!(
        rt.state.panes[0]
            .session
            .program_status()
            .map(|status| status.state),
        Some(crate::terminal::program_status::ProgramState::Done),
        "done should survive OSC 133;A"
    );

    rt.update(|s, _| s.select_group(0));
    rt.frame(0.0);
    assert!(
        rt.state.pane().session.program_status().is_none(),
        "selecting the tab should acknowledge and clear done"
    );
}

#[test]
fn dragging_sidebar_resize_handle_resizes_clamps_and_double_click_resets() {
    fn drag_to(rt: &mut rune::Runtime<State>, x: f32) {
        let handle = element_rect(rt, "sidebar-resize-handle");
        let start_x = handle[0] + handle[2] * 0.5;
        let y = handle[1] + 160.0;
        rt.pointer_down(start_x, y);
        rt.pointer_move(x, y);
        rt.frame(0.0);
        rt.pointer_up(x, y);
        rt.frame(0.0);
    }

    let mut rt = configured_runtime();
    rt.frame(0.0);
    assert_eq!(element_rect(&rt, "sidebar")[2], 224.0);
    assert_eq!(element_rect(&rt, "body")[0], 224.0);
    assert_eq!(element_rect(&rt, "card")[0], 224.0);
    assert_eq!(element_rect(&rt, "sidebar-resize-handle")[0], 221.0);

    drag_to(&mut rt, 300.0);
    assert_eq!(rt.state.config.sidebar_width, 300.0);
    assert_eq!(element_rect(&rt, "sidebar")[2], 300.0);

    drag_to(&mut rt, 80.0);
    assert_eq!(rt.state.config.sidebar_width, 170.0);
    assert_eq!(element_rect(&rt, "sidebar")[2], 170.0);

    drag_to(&mut rt, 500.0);
    assert_eq!(rt.state.config.sidebar_width, 380.0);
    assert_eq!(element_rect(&rt, "sidebar")[2], 380.0);

    let handle = element_rect(&rt, "sidebar-resize-handle");
    let x = handle[0] + handle[2] * 0.5;
    let y = handle[1] + 160.0;
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.1);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.1);
    assert_eq!(rt.state.config.sidebar_width, 224.0);
    for _ in 0..10 {
        rt.frame(0.1);
    }
    assert_eq!(element_rect(&rt, "sidebar")[2], 224.0);
}

#[test]
fn session_disclosure_keeps_one_title_and_reverses_in_place() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.cache_session("next", vec![]);
    });
    settle_motion(&mut rt);
    let title = "sidebar-session-title-default";
    let next = "sidebar-session-header-next";
    let origin = element_rect(&rt, title);
    let start = element_rect(&rt, next)[1];
    let (x, y) = rt.find("sidebar-session-header-default").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    for _ in 0..4 {
        motion_frame(&mut rt);
    }
    let (mid, target, ..) = element_motion(&rt, next);
    assert!(
        target[1] < mid[1] && mid[1] < start,
        "next header travels up toward the collapsed target: start {start}, mid {mid:?}, target {target:?}"
    );
    let titles: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|element| element.key.as_deref() == Some(title))
        .collect();
    assert_eq!(titles.len(), 1, "exactly one keyed session title");
    assert!(!titles[0].exiting, "the title is not exiting");
    assert_eq!(
        titles[0].opacity, 1.0,
        "the title never joins the rows fade"
    );
    assert_eq!(
        titles[0].rect, origin,
        "the title stays put while the section crops"
    );
    assert_eq!(
        rt.elements()
            .iter()
            .filter(|element| element.text.as_deref() == Some("default"))
            .count(),
        1,
        "no unkeyed ghost of the session title remains"
    );

    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    motion_frame(&mut rt);
    let (back, destination, ..) = element_motion(&rt, next);
    assert!(
        target[1] < back[1] && back[1] < start,
        "reversal continues in place: target {target:?}, back {back:?}, start {start}"
    );
    assert_eq!(
        destination[1], start,
        "re-expanding targets the original position"
    );
    assert_eq!(
        rt.elements()
            .iter()
            .filter(|element| element.key.as_deref() == Some(title))
            .count(),
        1,
        "still one title during reversal"
    );
    assert_eq!(
        rt.elements()
            .iter()
            .filter(|element| element.key.as_deref() == Some("sidebar-tab-0") && !element.exiting)
            .count(),
        1,
        "one live row during reversal"
    );
    assert_eq!(
        rt.elements()
            .iter()
            .filter(|element| element.key.as_deref() == Some("sidebar-session-rows-default"))
            .count(),
        1,
        "the rows presence reverses instead of duplicating"
    );

    settle_motion(&mut rt);
    assert_eq!(element_rect(&rt, next)[1], start);
    assert!(
        has_key(&rt, "sidebar-tab-0"),
        "the active tab is present after settling"
    );
}

#[test]
fn session_disclosure_honors_reduced_motion() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.cache_session("next", vec![]);
    });
    settle_motion(&mut rt);
    rt.set_system_reduced_motion(true);
    let title = "sidebar-session-title-default";
    let next = "sidebar-session-header-next";
    let origin = element_rect(&rt, title);
    let start = element_rect(&rt, next)[1];
    let (x, y) = rt.find("sidebar-session-header-default").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    motion_frame(&mut rt);
    let (rect, target, ..) = element_motion(&rt, next);
    assert!(target[1] < start, "the collapsed target moves up");
    assert_eq!(
        rect, target,
        "reduced motion lands the neighbor at its target immediately"
    );
    let titles: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|element| element.key.as_deref() == Some(title))
        .collect();
    assert_eq!(titles.len(), 1);
    assert_eq!(titles[0].rect, origin, "the title never moves");
    settle_motion(&mut rt);
    assert!(
        !has_key(&rt, "sidebar-tab-0"),
        "collapsed rows are gone under reduced motion"
    );
}

/// Drags a partial selection inside the rename field of the inactive tab in the given
/// layout, then replaces it: the drag must neither activate nor reorder the tab.
fn tab_rename_drag_selects(horizontal: bool) {
    let mut rt = configured_runtime();
    rt.update(move |s, _| {
        s.new_tab();
        s.select_group(0);
        s.tab_meta_mut(1).custom_name = Some(String::from("abcdefghi"));
        if horizontal {
            s.config.tab_layout = TabLayout::Horizontal;
            s.scene_tab_layout = None;
        }
    });
    rt.frame(0.0);

    let tab_key = if horizontal { "tab-1" } else { "sidebar-tab-1" };
    let (x, y) = rt.find(tab_key).expect("inactive tab");
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.frame(1.0 / 60.0);
    rt.resolve_popup(Some("rename")).unwrap();
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.renaming_group, Some(1));
    assert_eq!(rt.state.rename_edit.text, "abcdefghi");
    assert!(rt.state.rename_edit.focused, "rename field focused");
    assert_eq!(
        rt.state.rename_edit.anchor, 9,
        "caret starts at the end of the draft"
    );

    // The tab row keeps its key and geometry as a plain input lane.
    assert!(rt.find(tab_key).is_some(), "renaming tab keeps its key");

    let focused = rt
        .elements()
        .into_iter()
        .find(|element| element.focused)
        .expect("focused rename input");
    assert!(focused.caret.is_some(), "rename input shows a caret");
    let rect = focused.rect;
    let cy = rect[1] + rect[3] / 2.0;
    rt.pointer_down(rect[0] + 2.0, cy);
    rt.frame(1.0 / 60.0);
    for step in 1..=4 {
        rt.pointer_move(rect[0] + 2.0 + 25.0 * step as f32 / 4.0, cy);
        rt.frame(1.0 / 60.0);
    }
    rt.pointer_up(rect[0] + 27.0, cy);
    rt.frame(1.0 / 60.0);

    assert_eq!(rt.state.active_group(), 0, "drag never activates the tab");
    assert_eq!(rt.state.tab_order, vec![0, 1], "drag never reorders tabs");
    let (anchor, focus) = (rt.state.rename_edit.anchor, rt.state.rename_edit.focus);
    let range = anchor.min(focus)..anchor.max(focus);
    assert!(!range.is_empty(), "drag selects a nonzero subrange");
    assert!(range.end - range.start < 9, "selection is partial");

    rt.key(text_key("Z"));
    rt.frame(1.0 / 60.0);
    let mut expected = String::from("abcdefghi");
    expected.replace_range(range, "Z");
    assert_eq!(rt.state.rename_edit.text, expected);

    // Escape restores the original title without committing.
    rt.key(bare_key(Key::Escape));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.renaming_group, None);
    assert_eq!(rt.state.tab_display_title(1), "abcdefghi");

    // Redo and commit with Enter this time.
    rt.update(|s, _| s.begin_rename_group(1));
    rt.frame(1.0 / 60.0);
    rt.key(command_key(Key::Command('a')));
    rt.paste("final-name");
    rt.key(bare_key(Key::Enter));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.renaming_group, None);
    assert_eq!(rt.state.tab_display_title(1), "final-name");
    assert_eq!(rt.state.active_group(), 0);
}

#[test]
fn sidebar_tab_rename_drag_selects_without_reordering() {
    tab_rename_drag_selects(false);
}

#[test]
fn horizontal_tab_rename_drag_selects_without_reordering() {
    tab_rename_drag_selects(true);
}

#[test]
fn tab_rename_input_cancels_on_in_window_blur() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.new_tab();
        s.select_group(0);
    });
    rt.frame(0.0);
    rt.key(command_key(Key::Command('r')));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.renaming_group, Some(0));
    rt.key(command_key(Key::Command('a')));
    rt.paste("half-typed");
    rt.frame(1.0 / 60.0);

    // Clicking another tab blurs the field: the edit cancels instead of committing
    // a half-typed draft or leaving a dead field behind.
    let (x, y) = rt.find("sidebar-tab-1").expect("other tab");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.renaming_group, None, "blur ends the rename");
    assert_ne!(
        rt.state.tab_display_title(0),
        "half-typed",
        "blur never commits the draft"
    );
    assert!(rt.find("sidebar-rename-input").is_none(), "field is gone");
}

/// Two cached sessions next to the live `default`: `next` with two rows, `third` with one.
fn seed_session_sidebar(rt: &mut rune::Runtime<State>) {
    rt.update(|s, _| {
        let tab = |id: usize| crate::app::workspace::SavedTab {
            id,
            panes: vec![crate::app::workspace::SavedPane {
                cwd: Some(String::from("/tmp")),
                weight: 1.0,
                resume: None,
                session_id: None,
            }],
            ..Default::default()
        };
        s.cache_session("next", vec![tab(0), tab(1)]);
        s.cache_session("third", vec![tab(0)]);
    });
    settle_motion(rt);
}

#[test]
fn session_drag_reorders_whole_sessions_on_drop() {
    let mut rt = configured_runtime();
    seed_session_sidebar(&mut rt);
    assert_eq!(
        rt.state.session_names(),
        vec!["default", "next", "third"],
        "canonical order before the drag"
    );
    let active_before = rt.state.active;
    let tab_order_before = rt.state.tab_order.clone();

    let next_header = element_rect(&rt, "sidebar-session-header-next");
    let source = center(next_header);
    let third_mid = center(element_rect(&rt, "sidebar-session-header-third"));
    let third_origin = element_rect(&rt, "sidebar-session-header-third");
    drag_to(&mut rt, source, third_mid);
    rt.frame(1.0 / 60.0);

    assert!(
        rt.state.session_drag.is_some(),
        "the drag lifts the session"
    );
    let preview = rt
        .app_drag_preview_rect()
        .expect("the lifted preview card is mounted");
    assert!(
        preview[3] > next_header[3] + 40.0,
        "the preview holds the rows, not just the header: {preview:?} vs header {next_header:?}"
    );
    assert!(
        (preview[3] - 96.0).abs() < 4.0,
        "the preview matches the dragged section's height: {preview:?}"
    );
    assert!(
        (preview[2] - next_header[2]).abs() < 4.0,
        "the preview matches the section width: {preview:?} vs {next_header:?}"
    );
    assert_eq!(
        rt.state.session_names(),
        vec!["default", "next", "third"],
        "the canonical order never changes while the drag is held"
    );
    assert!(
        rt.state.session_order.is_empty(),
        "nothing is committed to the saved order mid-drag"
    );
    let (_, third_target, ..) = element_motion(&rt, "sidebar-session-header-third");
    assert!(
        third_target[1] < third_origin[1],
        "the neighbor slides up out of the way live: origin {third_origin:?}, target {third_target:?}"
    );

    rt.pointer_up(third_mid.0, third_mid.1);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.session_drag.is_none(), "the drop ends the drag");
    assert!(rt.app_drag_preview_rect().is_none(), "the preview is gone");
    assert_eq!(
        rt.state.session_names(),
        vec!["default", "third", "next"],
        "the release position commits the new order"
    );
    assert_eq!(
        rt.state.session_order,
        vec!["default", "third", "next"],
        "the saved order carries it"
    );
    assert_eq!(
        rt.state.active, active_before,
        "focus never follows the drag"
    );
    assert_eq!(rt.state.tab_order, tab_order_before, "tab order untouched");
    assert!(rt.state.zoomed.is_none(), "zoom untouched");
    assert!(
        rt.state.collapsed_sessions.is_empty(),
        "collapse states untouched"
    );

    settle_motion(&mut rt);
    let third_now = element_rect(&rt, "sidebar-session-header-third");
    let next_now = element_rect(&rt, "sidebar-session-header-next");
    assert!(
        third_now[1] < next_now[1],
        "the settled layout matches the committed order"
    );
    // Both rows of the moved session survive under their original keys.
    for row in ["sidebar-saved-tab-next-0", "sidebar-saved-tab-next-1"] {
        assert!(has_key(&rt, row), "missing row {row} after the drop");
    }

    // The committed order round-trips through the workspace serialization.
    let workspace = crate::app::workspace::Workspace::from_state(&rt.state);
    assert_eq!(workspace.session_order, vec!["default", "third", "next"]);
    let bytes = serde_json::to_vec(&workspace).expect("workspace serializes");
    let restored: crate::app::workspace::Workspace =
        serde_json::from_slice(&bytes).expect("workspace deserializes");
    let mut fresh = State::new();
    fresh.restore_workspace(restored);
    fresh.cache_session("next", Vec::new());
    fresh.cache_session("third", Vec::new());
    assert_eq!(
        fresh.session_names(),
        vec!["default", "third", "next"],
        "the order survives a full serialization round-trip"
    );
}

#[test]
fn session_drag_escape_or_outside_release_cancels() {
    let mut rt = configured_runtime();
    seed_session_sidebar(&mut rt);
    let order_before = rt.state.session_names();

    // Escape mid-drag: nothing commits and the slot closes back up.
    let source = center(element_rect(&rt, "sidebar-session-header-next"));
    let down = center(element_rect(&rt, "sidebar-session-header-third"));
    drag_to(&mut rt, source, down);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.session_drag.is_some());
    rt.key(bare_key(Key::Escape));
    rt.frame(1.0 / 60.0);
    rt.pointer_up(down.0, down.1);
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state.session_drag.is_none(),
        "Escape clears the drag state"
    );
    assert_eq!(
        rt.state.session_names(),
        order_before,
        "Escape never commits"
    );
    assert!(rt.app_drag_preview_rect().is_none());
    settle_motion(&mut rt);
    assert_eq!(
        element_rect(&rt, "sidebar-session-header-next")[1],
        element_rect(&rt, "sidebar-session-header-default")[1] + 64.0,
        "the section settles back at its original position"
    );

    // Releasing outside the session list is not a drop either.
    let source = center(element_rect(&rt, "sidebar-session-header-next"));
    drag_to(&mut rt, source, (600.0, down.1));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.session_drag.is_some());
    rt.pointer_up(600.0, down.1);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.session_drag.is_none());
    assert_eq!(
        rt.state.session_names(),
        order_before,
        "an outside release never commits"
    );
    assert!(rt.state.session_order.is_empty());

    // A short click on the same header still toggles the disclosure, never a drag.
    let click = center(element_rect(&rt, "sidebar-session-header-next"));
    rt.pointer_down(click.0, click.1);
    rt.pointer_up(click.0, click.1);
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state.collapsed_sessions.contains("next"),
        "a plain click still collapses"
    );
    assert!(rt.state.session_drag.is_none(), "clicks never start a drag");
}

#[test]
fn session_drag_single_session_header_has_no_drag() {
    let mut rt = configured_runtime();
    settle_motion(&mut rt);
    let source = center(element_rect(&rt, "sidebar-session-header-default"));
    drag_to(&mut rt, source, (source.0, source.1 + 120.0));
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state.session_drag.is_none(),
        "a lone session header never lifts"
    );
    rt.pointer_up(source.0, source.1 + 120.0);
    rt.frame(1.0 / 60.0);
    rt.pointer_down(source.0, source.1);
    rt.pointer_up(source.0, source.1);
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state.collapsed_sessions.contains("default"),
        "the click toggle is unaffected"
    );
}

#[test]
fn session_drag_collapsed_header_upwards_over_live_rows() {
    let mut rt = configured_runtime();
    seed_session_sidebar(&mut rt);
    rt.update(|s, _| {
        s.collapsed_sessions.insert(String::from("third"));
    });
    settle_motion(&mut rt);

    // Drag the collapsed `third` header up over the active session's live tab row:
    // the live rows are tab drag targets, and the session drop must bubble past them.
    let source = center(element_rect(&rt, "sidebar-session-header-third"));
    let live_row = center(element_rect(&rt, "sidebar-tab-0"));
    drag_to(&mut rt, source, live_row);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.session_drag.is_some(), "the drag lifts");
    let preview = rt.app_drag_preview_rect().expect("preview mounted");
    assert!(
        preview[3] < 40.0,
        "a collapsed session drags as a compact header-only card: {preview:?}"
    );
    rt.pointer_up(live_row.0, live_row.1);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.session_names(),
        vec!["third", "default", "next"],
        "the drop over live rows commits at the first session's slot"
    );
    assert!(
        rt.state.collapsed_sessions.contains("third"),
        "the dragged session stays collapsed"
    );
    assert_eq!(rt.state.tab_order, vec![0], "live tab order untouched");

    // Stale, missing and self targets are all no-ops.
    rt.update(|s, _| {
        assert!(!s.reorder_session("third", "third"), "self is a no-op");
        assert!(!s.reorder_session("missing", "default"), "unknown source");
        assert!(!s.reorder_session("default", "missing"), "unknown target");
    });
    assert_eq!(rt.state.session_names(), vec!["third", "default", "next"]);

    // The right-click menu still moves exactly one step at a time.
    rt.update(|s, _| s.move_session("third", 1));
    assert_eq!(
        rt.state.session_names(),
        vec!["default", "third", "next"],
        "the menu move is unaffected by drag reordering"
    );
}

#[test]
fn session_drag_honors_reduced_motion() {
    let mut rt = configured_runtime();
    seed_session_sidebar(&mut rt);
    rt.set_system_reduced_motion(true);
    let third_origin = element_rect(&rt, "sidebar-session-header-third");
    let source = center(element_rect(&rt, "sidebar-session-header-next"));
    let down = center(element_rect(&rt, "sidebar-session-header-third"));
    drag_to(&mut rt, source, down);
    motion_frame(&mut rt);
    let (rect, target, ..) = element_motion(&rt, "sidebar-session-header-third");
    assert!(target[1] < third_origin[1], "the neighbor target moves up");
    assert_eq!(
        rect, target,
        "reduced motion lands the neighbor at its target immediately"
    );
    rt.pointer_up(down.0, down.1);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.session_names(), vec!["default", "third", "next"]);
    settle_motion(&mut rt);
    assert!(
        element_rect(&rt, "sidebar-session-header-third")[1]
            < element_rect(&rt, "sidebar-session-header-next")[1],
        "the final layout matches without springs"
    );
}

#[test]
fn session_drag_tall_active_session_among_collapsed_neighbors() {
    let mut rt = configured_runtime();
    seed_session_sidebar(&mut rt);
    rt.update(|s, _| {
        s.new_tab();
        s.new_tab();
        s.new_tab();
        s.collapsed_sessions.insert(String::from("next"));
        s.collapsed_sessions.insert(String::from("third"));
    });
    settle_motion(&mut rt);
    assert_eq!(rt.state.tab_order.len(), 4, "the active session is tall");
    let names_before = rt.state.session_names();
    let active_before = rt.state.active;

    // The expanded `default` section is 160pt; its collapsed neighbors are 32pt each, so
    // the insertion midpoints sit at 16 and 48 in compacted sibling space.
    let source = center(element_rect(&rt, "sidebar-session-header-default"));
    let next_origin = element_rect(&rt, "sidebar-session-header-next");
    let grab_y = source.1 - element_rect(&rt, "sidebar-session-header-default")[1];
    rt.pointer_down(source.0, source.1);
    rt.frame(1.0 / 60.0);
    let move_to = |rt: &mut rune::Runtime<State>, delta: f32| {
        let y = source.1 + delta;
        rt.pointer_move(source.0, y);
        rt.frame(1.0 / 60.0);
        y
    };

    // 33pt down is still well inside the original 160pt section, yet the card top has
    // already crossed the first sibling midpoint: the slot sits between the compact
    // sessions without the card crossing its own height.
    let y33 = move_to(&mut rt, 33.0);
    move_to(&mut rt, 33.0);
    let drag = rt.state.session_drag.as_ref().expect("the drag lifts");
    assert_eq!(
        drag.target, "next",
        "the slot previews between the siblings"
    );
    assert_eq!(
        rt.state.session_names(),
        names_before,
        "no canonical mutation while held"
    );
    let preview = rt.app_drag_preview_rect().expect("preview mounted");
    assert!(
        (preview[3] - 160.0).abs() < 4.0,
        "the preview keeps the tall expanded section's height: {preview:?}"
    );
    assert!(
        (preview[1] - (y33 - grab_y)).abs() < 4.0,
        "the card top follows the grab point: {preview:?} vs pointer {y33} grab {grab_y}"
    );
    let (_, next_target, ..) = element_motion(&rt, "sidebar-session-header-next");
    assert!(
        next_target[1] < next_origin[1],
        "the first neighbor slides up around the slot: origin {next_origin:?} target {next_target:?}"
    );

    // Further down, past the second midpoint, the bottom slot previews.
    move_to(&mut rt, 65.0);
    move_to(&mut rt, 65.0);
    assert_eq!(
        rt.state.session_drag.as_ref().map(|d| d.target.as_str()),
        Some("third"),
        "the bottom slot previews"
    );
    assert_eq!(rt.state.session_names(), names_before, "still uncommitted");

    // Back up to the displayed middle slot and release there: the small reversal must
    // not snap the slot away, and the drop lands exactly where the card shows.
    let y33 = move_to(&mut rt, 33.0);
    move_to(&mut rt, 33.0);
    assert_eq!(
        rt.state.session_drag.as_ref().map(|d| d.target.as_str()),
        Some("next"),
        "the slot returns with the card"
    );
    rt.pointer_up(source.0, y33);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.session_names(),
        vec!["next", "default", "third"],
        "the release commits the displayed slot"
    );
    assert_eq!(rt.state.session_name, "default", "the active session stays");
    assert_eq!(rt.state.active, active_before, "the active pane stays");
    assert_eq!(rt.state.tab_order.len(), 4, "no tab is lost");
    assert!(
        rt.state.collapsed_sessions.contains("next")
            && rt.state.collapsed_sessions.contains("third"),
        "the neighbors stay collapsed"
    );
    settle_motion(&mut rt);
    assert!(
        element_rect(&rt, "sidebar-session-header-next")[1]
            < element_rect(&rt, "sidebar-session-header-default")[1]
            && element_rect(&rt, "sidebar-session-header-default")[1]
                < element_rect(&rt, "sidebar-session-header-third")[1],
        "the settled layout matches the committed order"
    );
}

fn activity_slot(layout: crate::config::TabLayout, group: usize) -> String {
    match layout {
        crate::config::TabLayout::Sidebar => format!("sidebar-app-icon-{group}"),
        crate::config::TabLayout::Horizontal => format!("tab-app-icon-{group}"),
    }
}

fn activity_tab_key(layout: crate::config::TabLayout, group: usize) -> String {
    match layout {
        crate::config::TabLayout::Sidebar => format!("sidebar-tab-{group}"),
        crate::config::TabLayout::Horizontal => format!("tab-{group}"),
    }
}

fn activity_runtime(layout: crate::config::TabLayout) -> rune::Runtime<State> {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.config.tab_layout = layout;
        s.scene_tab_layout = None;
        s.config.notifications = false;
        s.new_tab();
        s.select_group(0);
    });
    settle_motion(&mut rt);
    rt
}

fn feed_activity(rt: &mut rune::Runtime<State>, bytes: &[u8]) {
    rt.update(|s, _| {
        for pane in &mut s.panes {
            if pane.group == 1 {
                pane.session.feed(bytes);
                pane.session.flush_events_for_test();
            }
        }
    });
    rt.frame(0.0);
}

fn tab_status_label(rt: &rune::Runtime<State>, key: &str) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .and_then(|element| element.label)
}

#[test]
fn osc_7501_activity_lifecycle_in_sidebar_and_horizontal() {
    for layout in [
        crate::config::TabLayout::Sidebar,
        crate::config::TabLayout::Horizontal,
    ] {
        let mut rt = activity_runtime(layout);
        let slot = activity_slot(layout, 1);
        let tab = activity_tab_key(layout, 1);

        assert!(!has_key(&rt, &format!("{slot}-working")));
        assert!(!has_key(&rt, &format!("{slot}-done")));

        feed_activity(&mut rt, b"\x1b]7501;state=working:app=claude\x07");
        assert!(
            has_key(&rt, &format!("{slot}-working")),
            "{slot} working dots"
        );
        assert_eq!(
            tab_status_label(&rt, &tab)
                .as_deref()
                .map(|label| label.contains("Working")),
            Some(true),
            "tab label announces Working"
        );

        feed_activity(
            &mut rt,
            b"\x1b]7501;state=working:progress=65:app=claude\x07",
        );
        assert!(
            has_key(&rt, &format!("{slot}-progress")),
            "{slot} progress ring"
        );
        assert!(!has_key(&rt, &format!("{slot}-working")));
        let label = tab_status_label(&rt, &tab).unwrap_or_default();
        assert!(
            label.contains("Working, 65%"),
            "label says real percent: {label}"
        );

        // Realistic background noise — recent output plus an unread mark — must not
        // resurrect the generic checkmark or static ring next to a completion.
        rt.update(|s, _| {
            s.tab_meta_mut(1).last_output = Some(std::time::Instant::now());
            s.tab_meta_mut(1).unread = true;
            if let Some(pane) = s.panes.iter_mut().find(|pane| pane.group == 1) {
                pane.session.set_demo_foreground_command(Some("claude"));
            }
        });
        feed_activity(&mut rt, b"\x1b]7501;state=done:app=claude\x07");
        assert!(has_key(&rt, &format!("{slot}-done")), "{slot} blue dot");
        assert!(!has_key(&rt, &format!("{slot}-progress")));
        assert!(!has_key(&rt, &format!("{slot}-working")));
        assert!(
            !has_key(&rt, &format!("{slot}-generic")),
            "no generic unread check or shell ring next to Done"
        );
        let label = tab_status_label(&rt, &tab).unwrap_or_default();
        assert!(
            label.contains("Work finished"),
            "label says finished: {label}"
        );

        // Working again after completion: the dots return, the dot goes.
        feed_activity(&mut rt, b"\x1b]7501;state=working:app=claude\x07");
        assert!(has_key(&rt, &format!("{slot}-working")));
        assert!(!has_key(&rt, &format!("{slot}-done")));

        feed_activity(&mut rt, b"\x1b]7501;state=done:app=claude\x07");
        assert!(has_key(&rt, &format!("{slot}-done")));

        // An explicit idle report is authoritative: no dots, no generic fallback.
        feed_activity(&mut rt, b"\x1b]7501;state=idle:app=claude\x07");
        for suffix in ["working", "progress", "done", "generic"] {
            assert!(
                !has_key(&rt, &format!("{slot}-{suffix}")),
                "explicit idle shows no {suffix}"
            );
        }
        feed_activity(&mut rt, b"\x1b]7501;state=done:app=claude\x07");
        assert!(has_key(&rt, &format!("{slot}-done")));

        // The close button stays reachable on hover even with a status trailing.
        let (x, y) = rt.find(&tab).unwrap();
        rt.pointer_move(x, y);
        rt.frame(0.0);
        let close = match layout {
            crate::config::TabLayout::Sidebar => String::from("sidebar-tab-close-1"),
            crate::config::TabLayout::Horizontal => String::from("tab-close-1"),
        };
        assert!(
            has_key(&rt, &close),
            "hover close stays reachable over status"
        );
        rt.pointer_move(1.0, 540.0);
        rt.frame(0.0);

        // Clicking the tab acknowledges: the blue dot clears.
        let (x, y) = rt.find(&tab).unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert!(
            !has_key(&rt, &format!("{slot}-done")),
            "selection clears the dot"
        );
        assert!(
            rt.state
                .panes
                .iter()
                .filter(|pane| pane.group == 1)
                .all(|pane| pane.session.program_status().is_none()),
            "done is acknowledged on the pane"
        );
    }
}

#[test]
fn activity_blocked_outranks_working_and_split_done_never_hides_work() {
    let mut rt = activity_runtime(crate::config::TabLayout::Sidebar);
    // Split the background tab: one pane blocked, the other working.
    rt.update(|s, _| {
        let index = s
            .panes
            .iter()
            .position(|pane| pane.group == 1)
            .expect("group 1 pane");
        s.select(index);
        s.split();
        for pane in &mut s.panes {
            if pane.group == 1 {
                pane.session.feed(b"\x1b]7501;state=working:app=claude\x07");
            }
        }
        if let Some(pane) = s.panes.iter_mut().find(|pane| pane.group == 1) {
            pane.session.feed(b"\x1b]7501;state=blocked:app=claude\x07");
        }
        s.select_group(0);
    });
    rt.frame(0.0);
    assert!(
        has_key(&rt, "sidebar-app-icon-1-blocked"),
        "blocked outranks working across the split"
    );

    // A sibling's Done must never hide ongoing work in the same tab.
    rt.update(|s, _| {
        let mut first = true;
        for pane in &mut s.panes {
            if pane.group != 1 {
                continue;
            }
            if first {
                pane.session.feed(b"\x1b]7501;state=done:app=claude\x07");
                first = false;
            } else {
                pane.session.feed(b"\x1b]7501;state=working:app=claude\x07");
            }
        }
    });
    rt.frame(0.0);
    assert!(
        !has_key(&rt, "sidebar-app-icon-1-done"),
        "no completion dot while a sibling still works"
    );
    assert!(
        has_key(&rt, "sidebar-app-icon-1-working"),
        "the sibling's ongoing work wins, exactly"
    );

    // Error outranks progress too.
    rt.update(|s, _| {
        if let Some(pane) = s.panes.iter_mut().find(|pane| pane.group == 1) {
            pane.session.feed(b"\x1b]7501;state=error:app=claude\x07");
        }
    });
    rt.frame(0.0);
    assert!(
        has_key(&rt, "sidebar-app-icon-1-error"),
        "error outranks working"
    );

    // Selecting the tab clears a sibling's Done but never its Error.
    rt.update(|s, _| {
        let mut first = true;
        for pane in &mut s.panes {
            if pane.group != 1 {
                continue;
            }
            if first {
                pane.session.feed(b"\x1b]7501;state=error:app=claude\x07");
                first = false;
            } else {
                pane.session.feed(b"\x1b]7501;state=done:app=claude\x07");
            }
            pane.session.flush_events_for_test();
        }
    });
    rt.update(|s, _| {
        let done = s
            .panes
            .iter()
            .position(|pane| {
                pane.group == 1
                    && pane.session.program_status().is_some_and(|status| {
                        status.state == crate::terminal::program_status::ProgramState::Done
                    })
            })
            .expect("a done sibling");
        s.select(done);
    });
    rt.frame(0.0);
    let states: Vec<_> = rt
        .state
        .panes
        .iter()
        .filter(|pane| pane.group == 1)
        .filter_map(|pane| pane.session.program_status().map(|status| status.state))
        .collect();
    assert!(
        states.contains(&crate::terminal::program_status::ProgramState::Error),
        "sibling error survives selection: {states:?}"
    );
    assert!(
        !states.contains(&crate::terminal::program_status::ProgramState::Done),
        "sibling done is acknowledged on selection: {states:?}"
    );
}

#[test]
fn idle_shell_has_no_activity_marker() {
    let mut rt = activity_runtime(crate::config::TabLayout::Sidebar);
    rt.frame(0.0);
    for suffix in ["working", "progress", "done", "blocked", "error", "paused"] {
        assert!(
            !has_key(&rt, &format!("sidebar-app-icon-0-{suffix}")),
            "idle shell never shows {suffix}"
        );
    }
}

#[test]
fn shell_reported_running_command_identifies_the_app_icon() {
    let mut rt = activity_runtime(crate::config::TabLayout::Sidebar);
    // No foreground command and a plain prompt title: only the shell's own
    // OSC 133;C report names the program.
    rt.update(|s, _| {
        let pane = s
            .panes
            .iter_mut()
            .find(|pane| pane.group == 0)
            .expect("group 0 pane");
        pane.session
            .feed(b"\x1b]133;A\x07$ pi\r\n\x1b]133;C;cmdline_url=pi\x07");
    });
    rt.frame(0.0);
    assert!(
        has_key(&rt, "sidebar-app-icon-0-glyph-pi"),
        "the running command names the agent"
    );
}

#[test]
fn agent_fallback_tracks_output_quiet_expiry_and_finish() {
    use crate::terminal::program_status::TabActivity;
    use std::time::{Duration, Instant};
    let now = Instant::now();
    let mut state = State::new();
    let pane = &mut state.panes[0];

    // Output while an agent runs: the working fallback, no visible dot, wake armed.
    let (changed, wake) = pane.update_agent_activity(now, true, true, false, false);
    assert_eq!(
        pane.activity(),
        Some((TabActivity::Working(None), true)),
        "output while running is the working fallback"
    );
    assert!(wake.is_some(), "pending expiry arms exactly one wake");
    let _ = changed;

    // Seen output expiring leaves no dot; unseen output does.
    let expiry = now + Duration::from_secs(5);
    let (_, wake) = pane.update_agent_activity(expiry, false, true, false, true);
    assert!(
        pane.activity().is_none(),
        "watched output never becomes a dot"
    );
    assert!(wake.is_none(), "nothing pending, nothing spinning");

    let pane = &mut state.panes[0];
    pane.update_agent_activity(now, true, true, false, false);
    pane.update_agent_activity(expiry, false, true, false, false);
    assert_eq!(
        pane.activity(),
        Some((TabActivity::Done, true)),
        "unseen quiet output leaves the blue dot"
    );

    // Fresh output hides the stale dot behind the working fallback; a finish with
    // recent output concludes at once.
    pane.update_agent_activity(expiry, true, true, false, false);
    assert_eq!(pane.activity(), Some((TabActivity::Working(None), true)));
    let finish = expiry + Duration::from_secs(1);
    pane.update_agent_activity(finish, false, false, true, false);
    assert_eq!(
        pane.activity(),
        Some((TabActivity::Done, true)),
        "agent exit concludes immediately"
    );
    assert!(
        pane.agent_output.is_none(),
        "no working fallback after exit"
    );

    // Explicit status suppresses every fallback signal.
    let mut explicit = State::new();
    {
        let pane = &mut explicit.panes[0];
        pane.agent_output = Some(now);
        pane.agent_unread = true;
        pane.session.feed(b"\x1b]7501;state=working:app=claude\x07");
        pane.session.drain();
        let (changed, _) = pane.update_agent_activity(now, false, true, false, false);
        assert!(changed);
        assert!(pane.agent_output.is_none() && !pane.agent_unread);
    }

    // No output at all: a bare agent name never fabricates progress or a dot.
    let mut quiet = State::new();
    let pane = &mut quiet.panes[0];
    pane.update_agent_activity(now, false, true, false, false);
    assert!(pane.agent_output.is_none() && !pane.agent_unread);
    pane.update_agent_activity(now + Duration::from_secs(30), false, true, true, false);
    assert!(
        !pane.agent_unread,
        "an agent that never output leaves no dot"
    );
}

#[test]
fn osc_9_4_progress_error_and_removal_render_in_tabs() {
    for layout in [
        crate::config::TabLayout::Sidebar,
        crate::config::TabLayout::Horizontal,
    ] {
        let mut rt = activity_runtime(layout);
        let slot = activity_slot(layout, 1);
        rt.update(|s, _| {
            for pane in &mut s.panes {
                if pane.group == 1 {
                    pane.session.feed(b"\x1b]9;4;1;42\x07");
                    pane.session.flush_events_for_test();
                }
            }
        });
        rt.frame(0.0);
        assert!(
            has_key(&rt, &format!("{slot}-progress")),
            "9;4 set is a ring"
        );
        assert!(
            tab_status_label(&rt, &activity_tab_key(layout, 1))
                .unwrap_or_default()
                .contains("Working, 42%")
        );

        rt.update(|s, _| {
            for pane in &mut s.panes {
                if pane.group == 1 {
                    pane.session.feed(b"\x1b]9;4;3\x07");
                    pane.session.flush_events_for_test();
                }
            }
        });
        rt.frame(0.0);
        assert!(
            has_key(&rt, &format!("{slot}-working")),
            "9;4 indeterminate is dots"
        );

        rt.update(|s, _| {
            for pane in &mut s.panes {
                if pane.group == 1 {
                    pane.session.feed(b"\x1b]9;4;2\x07");
                    pane.session.flush_events_for_test();
                }
            }
        });
        rt.frame(0.0);
        assert!(
            has_key(&rt, &format!("{slot}-error")),
            "9;4 error stays an error"
        );

        rt.update(|s, _| {
            for pane in &mut s.panes {
                if pane.group == 1 {
                    pane.session.feed(b"\x1b]9;4;0\x07");
                    pane.session.flush_events_for_test();
                }
            }
        });
        rt.frame(0.0);
        assert!(!has_key(&rt, &format!("{slot}-error")));
        assert!(!has_key(&rt, &format!("{slot}-working")));
    }
}

#[test]
fn reduced_motion_holds_working_dots_stable() {
    let mut rt = activity_runtime(crate::config::TabLayout::Sidebar);
    rt.set_system_reduced_motion(true);
    feed_activity(&mut rt, b"\x1b]7501;state=working:app=claude\x07");
    assert!(has_key(&rt, "sidebar-app-icon-1-working"));
    let sample = |rt: &rune::Runtime<State>| {
        rt.elements()
            .into_iter()
            .filter(|element| {
                element
                    .key
                    .as_deref()
                    .is_some_and(|key| key.starts_with("sidebar-app-icon-1"))
            })
            .map(|element| {
                (
                    element.key.unwrap_or_default(),
                    element.opacity,
                    element.rect,
                )
            })
            .collect::<Vec<_>>()
    };
    let first = sample(&rt);
    for frame in 1..6 {
        rt.frame(frame as f64 * 0.2);
    }
    assert_eq!(first, sample(&rt), "reduced motion holds the dots still");
}

#[test]
fn saved_rows_mirror_host_activity_and_clear_it() {
    use crate::terminal::program_status::TabActivity;
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        let tab = crate::app::workspace::SavedTab {
            id: 0,
            panes: vec![crate::app::workspace::SavedPane {
                cwd: Some(String::from("/tmp")),
                weight: 1.0,
                resume: None,
                session_id: Some(String::from("hosta")),
            }],
            ..Default::default()
        };
        s.cache_session("next", vec![tab]);
    });
    settle_motion(&mut rt);
    let info = |activity: Option<TabActivity>| crate::persistence::Info {
        id: String::from("hosta"),
        pid: 1,
        attached: false,
        cwd: None,
        title: String::from("claude"),
        icon: Some(String::from("claude")),
        activity,
    };
    rt.update(|s, _| {
        assert!(s.update_saved_session_icons(&[info(Some(TabActivity::Working(Some(65))))]));
    });
    rt.frame(0.0);
    assert!(
        has_key(&rt, "sidebar-saved-tab-icon-next-0-progress"),
        "saved rows render live host progress"
    );
    let label = tab_status_label(&rt, "sidebar-saved-tab-next-0").unwrap_or_default();
    assert!(label.contains("Working, 65%"), "saved label: {label}");

    rt.update(|s, _| {
        assert!(s.update_saved_session_icons(&[info(Some(TabActivity::Done))]));
    });
    rt.frame(0.0);
    assert!(has_key(&rt, "sidebar-saved-tab-icon-next-0-done"));

    // Hosts that stop reporting — or legacy hosts without the field — clear the marker.
    rt.update(|s, _| {
        assert!(s.update_saved_session_icons(&[info(None)]));
    });
    rt.frame(0.0);
    assert!(!has_key(&rt, "sidebar-saved-tab-icon-next-0-done"));
    assert!(!has_key(&rt, "sidebar-saved-tab-icon-next-0-progress"));
}

#[test]
fn legacy_host_info_without_activity_deserializes() {
    let legacy = serde_json::json!({
        "id": "abc",
        "pid": 42,
        "attached": false,
        "cwd": null,
        "title": "shell",
    });
    let info: crate::persistence::Info = serde_json::from_value(legacy).expect("legacy info");
    assert_eq!(info.activity, None);
    assert_eq!(info.icon, None);
}
