use super::*;

#[test]
fn move_pane_center_swap_preserves_tree_ratios_ids_and_focus() {
    let mut s = State::new();
    s.split();
    s.split_below();
    let group = s.active_group();
    let before_layout = s.layout_for_group(group);
    let before_ids = motion_ids(&s);
    let active = s.active;
    let order = s.group_local_indexes(group);
    let (a, b) = (s.panes[order[0]].motion_id, s.panes[order[2]].motion_id);
    assert!(s.move_pane(a, b, None), "center swap accepted");
    assert_eq!(
        motion_ids(&s),
        before_ids,
        "physical pane order never changes"
    );
    let slots = slots_in_group(&s, group);
    assert_eq!(slots[0].0, s.panes[order[2]].motion_id);
    assert_eq!(slots[2].0, s.panes[order[0]].motion_id);
    assert_eq!(
        slots[1].0, s.panes[order[1]].motion_id,
        "untouched middle pane"
    );
    assert_eq!(
        s.layout_for_group(group),
        before_layout,
        "a swap never rewrites split ratios"
    );
    assert_eq!(s.active, active, "focus is fixed when dragging");
    assert!(s.zoomed.is_none());
    // Zoomed panes reject moves entirely.
    s.zoomed = Some(s.active);
    assert!(!s.move_pane(a, b, None));
    s.zoomed = None;
    // Stale and foreign motion ids are no-ops.
    assert!(!s.move_pane(9999, b, None));
    assert!(!s.move_pane(a, 9999, None));
    assert!(!s.move_pane(a, a, None));
}

#[test]
fn move_pane_edges_reparent_and_keep_the_tree_valid() {
    for edge in [
        crate::app::pane_layout::Direction::Left,
        crate::app::pane_layout::Direction::Right,
        crate::app::pane_layout::Direction::Up,
        crate::app::pane_layout::Direction::Down,
    ] {
        let mut s = State::new();
        s.split();
        let group = s.active_group();
        let order = s.group_local_indexes(group);
        let (a, b) = (s.panes[order[0]].motion_id, s.panes[order[1]].motion_id);
        assert!(s.move_pane(a, b, Some(edge)), "edge {edge:?} accepted");
        let layout = s.layout_for_group(group);
        assert!(layout.valid(2), "tree still matches the pane count");
        let slots = slots_in_group(&s, group);
        let dragged_first = matches!(
            edge,
            crate::app::pane_layout::Direction::Left | crate::app::pane_layout::Direction::Up
        );
        assert_eq!(
            slots[0].0 == a,
            dragged_first,
            "edge {edge:?} places the dragged pane {:?}",
            slots
        );
    }
}

#[test]
fn move_pane_into_nested_layout_then_split_and_close_stay_consistent() {
    let mut s = State::new();
    s.split();
    s.split_below();
    let group = s.active_group();
    let order = s.group_local_indexes(group);
    let (a, c) = (s.panes[order[0]].motion_id, s.panes[order[2]].motion_id);
    assert!(s.move_pane(a, c, Some(crate::app::pane_layout::Direction::Down)));
    assert!(s.layout_for_group(group).valid(3));

    // Splitting and closing after a drag keep slots dense and ordinals consistent.
    s.split();
    let slots = slots_in_group(&s, group);
    assert_eq!(
        slots.iter().map(|(_, slot)| *slot).collect::<Vec<_>>(),
        vec![0, 1, 2, 3],
        "slots stay dense after splitting: {slots:?}"
    );
    s.close_pane();
    let slots = slots_in_group(&s, group);
    assert_eq!(
        slots.iter().map(|(_, slot)| *slot).collect::<Vec<_>>(),
        vec![0, 1, 2],
        "slots compact after closing: {slots:?}"
    );
    assert!(s.layout_for_group(group).valid(3));
}

#[test]
fn reorder_tab_moves_before_and_after_in_both_directions() {
    let mut s = State::new();
    s.new_tab();
    s.new_tab();
    assert_eq!(s.tab_order, vec![0, 1, 2]);
    // First tab after the last one.
    assert!(s.reorder_tab(0, 2, true));
    assert_eq!(s.tab_order, vec![1, 2, 0]);
    // And back before the first.
    assert!(s.reorder_tab(0, 1, false));
    assert_eq!(s.tab_order, vec![0, 1, 2]);
    // No-ops and unknown groups are rejected.
    assert!(!s.reorder_tab(0, 0, true));
    assert!(!s.reorder_tab(0, 9, true));
    assert!(!s.reorder_tab(9, 0, true));
    // Focus never follows the drag.
    let active = s.active;
    assert!(s.reorder_tab(0, 2, true));
    assert_eq!(s.active, active);
}

#[test]
fn reorder_tab_never_crosses_the_pin_section_in_either_layout() {
    for layout in [
        crate::config::TabLayout::Sidebar,
        crate::config::TabLayout::Horizontal,
    ] {
        let mut s = State::new();
        s.new_tab();
        s.new_tab();
        s.config.tab_layout = layout;
        s.set_group_pinned(0, true);
        // Pinned onto unpinned and vice versa are rejected.
        assert!(!s.reorder_tab(0, 1, true), "{layout:?} pinned onto regular");
        assert!(
            !s.reorder_tab(1, 0, false),
            "{layout:?} regular onto pinned"
        );
        // Within the unpinned section the reorder still works.
        assert!(s.reorder_tab(1, 2, true));
        assert_eq!(s.tab_order, vec![0, 2, 1]);
        // Within the pinned section as well.
        s.set_group_pinned(2, true);
        assert!(
            s.reorder_tab(0, 2, true),
            "{layout:?} inside the pin section"
        );
    }
}

#[test]
fn horizontal_pin_moves_the_clicked_tab_without_switching_sessions() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.new_tab();
        s.new_tab();
        s.select_group(0);
        s.config.tab_layout = crate::config::TabLayout::Horizontal;
    });
    settle_motion(&mut rt);
    for (label, pinned) in [("Pin Tab", true), ("Unpin Tab", false)] {
        let (x, y) = rt.find("tab-2").expect("tab-2");
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        motion_frame(&mut rt);
        assert_eq!(
            menu_item(rt.popup_menu().expect("tab menu"), "pin").title(),
            label
        );
        rt.resolve_popup(Some("pin")).unwrap();
        settle_motion(&mut rt);
        assert_eq!(rt.state.active_group(), 0, "focus never follows the pin");
        assert_eq!(rt.find("tab-pin-2").is_some(), pinned);
        assert_eq!(rt.find("tab-pin-divider").is_some(), pinned);
        assert_eq!(
            element_rect(&rt, "tab-2")[0] < element_rect(&rt, "tab-0")[0],
            pinned
        );
        assert_eq!(
            rt.state.groups(),
            if pinned { vec![2, 0, 1] } else { vec![0, 1, 2] }
        );
    }
}

#[test]
fn horizontal_narrow_pins_stay_inside_their_lane() {
    let spec = rune::AppSpec::<State> {
        setup: None,
        ..crate::app::scenes::spec()
    };
    let mut rt = rune::App::new(spec).headless_runtime((320.0, 480.0), rune::Env::new(false, 1.0));
    rt.set_titlebar_inset(74.0);
    rt.update(|s, _| {
        s.config.tab_layout = crate::config::TabLayout::Horizontal;
        s.new_tab();
        s.set_group_pinned(0, true);
    });
    settle_motion(&mut rt);
    let right = |rt: &rune::Runtime<State>, key: &str| {
        let rect = element_rect(rt, key);
        rect[0] + rect[2]
    };
    assert!(
        right(&rt, "tab-pin-0") <= right(&rt, "horizontal-pinned-tabs") + 0.5,
        "pin {} inside lane {}",
        right(&rt, "tab-pin-0"),
        right(&rt, "horizontal-pinned-tabs")
    );
    assert!(
        right(&rt, "tab-1") <= element_rect(&rt, "tab-new")[0] + 0.5,
        "regular tab clear of the actions"
    );

    rt.update(|s, _| {
        s.set_group_pinned(1, true);
    });
    settle_motion(&mut rt);
    assert!(
        rt.find("tab-pin-divider").is_none(),
        "all pinned, no divider"
    );
    assert!(rt.find("tab-pin-0").is_some());
    assert!(rt.find("tab-pin-1").is_some());
}

#[test]
fn workspace_roundtrip_preserves_visual_order_pins_and_active() {
    let mut s = State::new();
    s.pane_mut().session.seed_cwd(Some("/tmp/alpha"));
    s.new_tab();
    s.pane_mut().session.seed_cwd(Some("/tmp/beta"));
    s.new_tab();
    s.pane_mut().session.seed_cwd(Some("/tmp/gamma"));
    assert!(s.reorder_tab(2, 0, false));
    assert_eq!(s.tab_order, vec![2, 0, 1]);
    s.set_group_pinned(0, true);
    // Focus gamma's pane so the flattened active position is 0 in visual order.
    s.select_group(2);

    let workspace = crate::app::workspace::Workspace::from_state(&s);
    assert_eq!(workspace.active_pane, 0, "active flattens in visual order");
    assert_eq!(workspace.tabs.len(), 3);
    assert!(
        workspace.tabs[1].pinned,
        "pinned state serializes with the tab"
    );
    assert_eq!(
        workspace.tabs[0].panes[0].cwd.as_deref(),
        Some("/tmp/gamma"),
        "tabs serialize in drag order"
    );

    let mut restored = State::new();
    restored.restore_workspace(workspace);
    assert_eq!(restored.tab_order, vec![2, 0, 1], "tab order round-trips");
    assert!(restored.tabs.get(&0).is_some_and(|meta| meta.pinned));
    assert_eq!(
        restored.panes[restored.active].session.cwd(),
        Some("/tmp/gamma"),
        "the active pane restores"
    );
    // Both layouts surface pinned tabs first; the raw drag order is unchanged either way.
    restored.config.tab_layout = crate::config::TabLayout::Horizontal;
    assert_eq!(restored.groups(), vec![0, 2, 1]);
    assert_eq!(restored.tab_order, vec![2, 0, 1]);
    restored.config.tab_layout = crate::config::TabLayout::Sidebar;
    assert_eq!(
        restored.groups(),
        vec![0, 2, 1],
        "pinned first in the sidebar"
    );
}

#[test]
fn workspace_without_pins_or_order_loads_as_before() {
    let json = r#"{"tabs":[{"id":0,"panes":[{"cwd":"/tmp/one"}]},{"id":1,"panes":[{"cwd":"/tmp/two"}]}],"active_pane":1}"#;
    let workspace: crate::app::workspace::Workspace = serde_json::from_str(json).unwrap();
    assert!(!workspace.tabs[0].pinned, "pinned defaults to false");
    let mut s = State::new();
    s.restore_workspace(workspace);
    assert_eq!(s.tab_order, vec![0, 1], "creation order for old files");
    assert_eq!(
        s.panes[s.active].session.cwd(),
        Some("/tmp/two"),
        "old active_pane physical indexes still land"
    );
}

#[test]
fn dragged_panes_keep_their_process_alive() {
    fn screen_text(s: &mut State, index: usize) -> String {
        s.panes[index].session.drain();
        s.panes[index]
            .session
            .snapshot()
            .lines
            .iter()
            .map(|line| line.text.trim_end().to_string())
            .collect::<Vec<_>>()
            .join("\n")
    }

    let mut rt = configured_runtime();
    rt.update(|s, _| {
        let waker: rune::Waker = std::sync::Arc::new(|| {});
        s.pane_mut()
            .session
            .start_program(
                waker,
                &[
                    String::from("/bin/sh"),
                    String::from("-c"),
                    String::from("echo READY:$$; read answer; echo DONE:$$:$answer"),
                ],
                None,
            )
            .expect("program starts");
        s.split();
    });
    settle_panes(&mut rt);

    let mut screen = String::new();
    for _ in 0..100 {
        rt.update(|s, _| screen = screen_text(s, 0));
        if screen.contains("READY:") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let pid = screen
        .split("READY:")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next().map(str::to_string));
    assert!(pid.is_some(), "shell printed READY: {screen:?}");

    // Move the pane within its tab: the process must answer with the same pid.
    let group = rt.state.active_group();
    let order = rt.state.group_local_indexes(group);
    let (a, b) = (
        rt.state.panes[order[0]].motion_id,
        rt.state.panes[order[1]].motion_id,
    );
    rt.update(move |s, _| {
        assert!(s.move_pane(a, b, None));
    });
    rt.update(|s, _| {
        s.panes[0].session.write(b"ok\n");
    });
    let mut done = String::new();
    for _ in 0..100 {
        rt.update(|s, _| done = screen_text(s, 0));
        if done.contains("DONE:") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let pid = pid.unwrap();
    assert!(
        done.contains(&format!("DONE:{pid}:ok")),
        "same shell answers after the drag: {done:?}"
    );
}

#[test]
fn sidebar_tab_drag_reorders_and_click_still_selects() {
    let mut rt = three_tab_runtime();
    assert_eq!(rt.state.tab_order, vec![0, 1, 2]);
    let source = center(element_rect(&rt, "sidebar-tab-0"));
    let target_rect = element_rect(&rt, "sidebar-tab-2");
    // Lower half of the last row inserts after it.
    let target = (
        target_rect[0] + 20.0,
        target_rect[1] + target_rect[3] * 0.75,
    );
    drag_to(&mut rt, source, target);
    assert!(
        rt.state.drop_hint.is_some(),
        "hovering a valid target shows the insertion hint"
    );
    rt.pointer_up(target.0, target.1);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.tab_order,
        vec![1, 2, 0],
        "dragged after the last tab"
    );
    assert!(rt.state.drop_hint.is_none(), "the hint clears on drop");

    // Dragging back before the first row restores the order; let the rows settle first so
    // their animated positions are final before measuring again.
    settle_panes(&mut rt);
    let source = center(element_rect(&rt, "sidebar-tab-0"));
    let first_rect = element_rect(&rt, "sidebar-tab-1");
    let before = (first_rect[0] + 20.0, first_rect[1] + first_rect[3] * 0.25);
    drag_to(&mut rt, source, before);
    rt.pointer_up(before.0, before.1);
    settle_panes(&mut rt);
    assert_eq!(
        rt.state.tab_order,
        vec![0, 1, 2],
        "and back before the first"
    );

    // A plain click — press and release without crossing the threshold — still selects.
    // Tab 2 is active from its creation, so click tab 1.
    let active_before = rt.state.active_group();
    assert_eq!(active_before, 2);
    let other = center(element_rect(&rt, "sidebar-tab-1"));
    rt.pointer_down(other.0, other.1);
    rt.pointer_up(other.0, other.1);
    rt.frame(1.0 / 60.0);
    assert_ne!(rt.state.active_group(), active_before, "click selects");
    assert_eq!(rt.state.tab_order, vec![0, 1, 2], "clicks never reorder");
}

#[test]
fn horizontal_tab_drag_reorders() {
    let mut rt = three_tab_runtime();
    rt.update(|s, _| {
        s.scene_tab_layout = Some(crate::config::TabLayout::Horizontal);
    });
    settle_panes(&mut rt);
    let source = center(element_rect(&rt, "tab-0"));
    let target_rect = element_rect(&rt, "tab-2");
    // Right half of the last pill inserts after it.
    let target = (
        target_rect[0] + target_rect[2] * 0.75,
        target_rect[1] + target_rect[3] / 2.0,
    );
    drag_to(&mut rt, source, target);
    rt.pointer_up(target.0, target.1);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.tab_order,
        vec![1, 2, 0],
        "horizontal pills reorder"
    );
}

#[test]
fn horizontal_center_drop_between_neighbors_swaps_in_direction_of_travel() {
    let mut rt = three_tab_runtime();
    rt.update(|s, _| {
        s.scene_tab_layout = Some(crate::config::TabLayout::Horizontal);
    });
    settle_panes(&mut rt);

    // Exact center of the adjacent right neighbor: the drag direction carries the tab past
    // the target, so the two neighbors swap.
    let source = center(element_rect(&rt, "tab-0"));
    let target = center(element_rect(&rt, "tab-1"));
    drag_to(&mut rt, source, target);
    rt.pointer_up(target.0, target.1);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.tab_order,
        vec![1, 0, 2],
        "center drop in the direction of travel swaps the neighbors"
    );
    settle_panes(&mut rt);

    // Dragging back onto the center of the same neighbor restores the original order.
    let source = center(element_rect(&rt, "tab-0"));
    let target = center(element_rect(&rt, "tab-1"));
    drag_to(&mut rt, source, target);
    rt.pointer_up(target.0, target.1);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.tab_order,
        vec![0, 1, 2],
        "the reverse center drop swaps back"
    );
    settle_panes(&mut rt);

    // Hovering blank chrome mid-drag clears the insertion hint before release.
    let source = center(element_rect(&rt, "tab-0"));
    let target = center(element_rect(&rt, "tab-2"));
    drag_to(&mut rt, source, target);
    assert!(has_key(&rt, "reorder-hint"), "hint shows over the target");
    rt.pointer_move(450.0, 400.0);
    rt.frame(1.0 / 60.0);
    assert!(
        !has_key(&rt, "reorder-hint"),
        "the hint disappears before release on blank space"
    );
    assert!(rt.state.drop_hint.is_none());
    rt.pointer_up(450.0, 400.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.tab_order,
        vec![0, 1, 2],
        "releasing on blank space changes nothing"
    );
}

#[test]
fn closing_a_pinned_tab_focuses_the_visible_neighbor() {
    let mut state = State::new();
    state.new_tab();
    state.new_tab();
    assert_eq!(state.tab_order, vec![0, 1, 2]);
    state.set_group_pinned(1, true);
    state.select_group(1);
    state.close_pane();
    assert_eq!(
        state.active_group(),
        0,
        "the neighbor in visible pinned-first order takes focus"
    );
    assert_eq!(state.tab_order, vec![0, 2]);
}

#[test]
fn plugin_snapshot_follows_the_dragged_tab_order() {
    let mut state = State::new();
    state.new_tab();
    state.new_tab();
    assert!(state.reorder_tab(0, 2, true));
    state.refresh_plugin_snapshot();
    let order: Vec<usize> = state
        .plugins
        .snapshot
        .borrow()
        .tabs
        .iter()
        .map(|tab| tab.id)
        .collect();
    assert_eq!(
        order,
        state.groups(),
        "plugins see the same visible order as the chrome"
    );
}

#[test]
fn workspace_roundtrip_after_moving_two_panes_in_one_tab() {
    let mut s = State::new();
    s.pane_mut().session.seed_cwd(Some("/tmp/first"));
    s.split();
    s.pane_mut().session.seed_cwd(Some("/tmp/second"));
    s.split();
    s.pane_mut().session.seed_cwd(Some("/tmp/third"));
    let group = s.active_group();
    let order = s.group_local_indexes(group);
    let ids: Vec<u64> = order
        .iter()
        .map(|index| s.panes[*index].motion_id)
        .collect();
    // Swap the first two visual slots, then reparent the third before the first.
    assert!(s.move_pane(ids[0], ids[1], None));
    assert!(s.move_pane(
        ids[2],
        ids[0],
        Some(crate::app::pane_layout::Direction::Left)
    ));
    let visual_cwds: Vec<Option<&str>> = s
        .group_local_indexes(group)
        .iter()
        .map(|index| s.panes[*index].session.cwd())
        .collect();
    assert_eq!(
        visual_cwds,
        vec![Some("/tmp/second"), Some("/tmp/third"), Some("/tmp/first")],
        "the moves land in visual order: third sits immediately left of first"
    );
    // The third session now occupies the middle visual slot.
    let middle = s.group_local_indexes(group)[1];
    s.select(middle);

    let workspace = crate::app::workspace::Workspace::from_state(&s);
    let mut restored = State::new();
    restored.restore_workspace(workspace);
    let restored_group = restored.active_group();
    let restored_cwds: Vec<Option<&str>> = restored
        .group_local_indexes(restored_group)
        .iter()
        .map(|index| restored.panes[*index].session.cwd())
        .collect();
    assert_eq!(
        restored_cwds,
        vec![Some("/tmp/second"), Some("/tmp/third"), Some("/tmp/first")],
        "the moved visual order round-trips"
    );
    assert_eq!(
        restored.panes[restored.active].session.cwd(),
        Some("/tmp/third"),
        "the active pane restores to the same visual position"
    );
    assert!(
        restored.layouts.contains_key(&restored_group),
        "the reparented split tree is saved"
    );
}

#[test]
fn escape_or_outside_release_leaves_tab_order_untouched() {
    let mut rt = three_tab_runtime();
    // Escape mid-drag cancels.
    let source = center(element_rect(&rt, "sidebar-tab-0"));
    let target_rect = element_rect(&rt, "sidebar-tab-2");
    let target = center(target_rect);
    drag_to(&mut rt, source, target);
    rt.key(rune::KeyEvent {
        key: Key::Escape,
        mods: pane_mods(false, false, false),
    });
    rt.pointer_up(target.0, target.1);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.tab_order, vec![0, 1, 2], "Escape cancels the drag");
    assert!(rt.state.drop_hint.is_none());

    // Releasing over dead chrome away from every row drops nowhere.
    drag_to(&mut rt, source, (460.0, 545.0));
    rt.pointer_up(460.0, 545.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.tab_order,
        vec![0, 1, 2],
        "outside release is a no-op"
    );
}

#[test]
fn sidebar_pinned_tabs_reorder_among_themselves_only() {
    let mut rt = three_tab_runtime();
    rt.update(|s, _| {
        s.set_group_pinned(0, true);
        s.set_group_pinned(1, true);
    });
    settle_panes(&mut rt);
    // Cross-section: pinned 0 onto unpinned 2 is rejected — no hint, no reorder.
    let source = center(element_rect(&rt, "sidebar-tab-0"));
    let target_rect = element_rect(&rt, "sidebar-tab-2");
    let target = center(target_rect);
    drag_to(&mut rt, source, target);
    assert!(
        rt.state.drop_hint.is_none()
            || !matches!(rt.state.drop_hint, Some(h) if h.target == crate::ui::chrome::reorder::Item::Tab(2)),
        "no insertion hint across pin sections"
    );
    rt.pointer_up(target.0, target.1);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.tab_order,
        vec![0, 1, 2],
        "cross-section drops are no-ops"
    );

    // Within the pinned section the reorder lands.
    let one_rect = element_rect(&rt, "sidebar-tab-1");
    let after_one = (one_rect[0] + 20.0, one_rect[1] + one_rect[3] * 0.75);
    drag_to(&mut rt, source, after_one);
    rt.pointer_up(after_one.0, after_one.1);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.tab_order,
        vec![1, 0, 2],
        "pinned tabs reorder together"
    );
}

#[test]
fn pane_drag_swaps_and_reparents_with_live_hint() {
    let mut rt = nested_pane_runtime();
    rt.update(|s, _| {
        s.panes[0].session.seed_cwd(Some("/tmp/reorder-alpha"));
        s.git.insert_fixture(
            "/tmp/reorder-alpha",
            crate::platform::git_status::GitStatus {
                root: String::from("/tmp/reorder-alpha"),
                branch: Some(String::from("alpha")),
                head: String::from("a1b2c3d"),
                changed: 0,
                upstream: None,
                divergence: None,
                worktree: None,
            },
        );
        s.focus(0);
    });
    settle_panes(&mut rt);
    let group = rt.state.active_group();
    let order_before = rt.state.group_local_indexes(group);
    let ids: Vec<u64> = order_before
        .iter()
        .map(|index| rt.state.panes[*index].motion_id)
        .collect();
    let tree_before = rt.state.layout_for_group(group);

    // Drag the first pane's title onto the centre of the third pane's card: a swap.
    let title = center(element_rect(&rt, "pane-title-0"));
    let target_card = element_rect(&rt, &format!("pane-card-{pane}", pane = ids[2]));
    let target = center(target_card);
    drag_to(&mut rt, title, target);
    assert!(
        matches!(rt.state.drop_hint, Some(hint) if hint.target == crate::ui::chrome::reorder::Item::Pane(ids[2])),
        "the target card shows its hint"
    );
    rt.pointer_up(target.0, target.1);
    settle_panes(&mut rt);
    assert!(rt.state.drop_hint.is_none(), "hint clears after the drop");
    let slots = slots_in_group(&rt.state, group);
    assert_eq!(slots[0].0, ids[2], "centre drop swaps the visual slots");
    assert_eq!(slots[2].0, ids[0]);
    assert_eq!(
        rt.state.layout_for_group(group),
        tree_before,
        "swaps never rewrite ratios"
    );
    assert!(
        rt.find(&format!("git-badge-{motion}", motion = ids[0]))
            .is_some(),
        "the git badge still tracks its pane after the swap"
    );
    assert!(
        rt.find(&format!("git-badge-{motion}", motion = ids[2]))
            .is_none(),
        "no phantom badge follows the slot the pane left"
    );
    assert_eq!(rt.state.active, 0, "physical focus never moves on a drag");

    // Drag the same title onto the left edge of another card: reparenting changes the tree.
    let title = center(element_rect(&rt, "pane-title-0"));
    let edge_card = element_rect(&rt, &format!("pane-card-{pane}", pane = ids[1]));
    let left_edge = (
        edge_card[0] + edge_card[2] * 0.1,
        edge_card[1] + edge_card[3] / 2.0,
    );
    let before = rt.state.layout_for_group(group);
    drag_to(&mut rt, title, left_edge);
    rt.pointer_up(left_edge.0, left_edge.1);
    settle_panes(&mut rt);
    let after = rt.state.layout_for_group(group);
    assert!(after.valid(3), "the reparented tree stays valid");
    assert_ne!(after, before, "edge drops reshape the tree");
    // Content and focus survive: the active pane index and its terminal are untouched.
    assert!(!rt.state.panes[rt.state.active].screen.lines.is_empty());
    assert_eq!(rt.state.active, 0, "edge moves never steal focus");
    assert!(
        rt.state
            .panes
            .iter()
            .any(|pane| pane.session.cwd() == Some("/tmp/reorder-alpha")),
        "the alpha cwd stays on its physical pane after the edge move"
    );
}

#[test]
fn pane_weights_and_zoom_change_the_strip_layout() {
    fn press(rt: &mut rune::Runtime<State>, key: Key, mods: Mods) {
        rt.key(KeyEvent { key, mods });
        rt.invalidate();
        // Headless layout propagates incrementally through the tree, so give the
        // frame a few passes to settle before reading rects.
        for _ in 0..30 {
            rt.frame(0.1);
        }
    }
    let cmd_alt = Mods {
        cmd: true,
        alt: true,
        ..Mods::default()
    };
    let cmd_ctrl = Mods {
        cmd: true,
        ctrl: true,
        ..Mods::default()
    };
    let cmd_shift = Mods {
        cmd: true,
        shift: true,
        ..Mods::default()
    };

    let mut rt = configured_runtime();
    press(
        &mut rt,
        Key::Command('d'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    assert_eq!(rt.state.panes.len(), 2);

    press(&mut rt, Key::Right, cmd_ctrl);
    let first = element_rect(&rt, "grid-0")[2];
    let second = element_rect(&rt, "grid-1")[2];
    assert!(
        second > first,
        "the resized pane is wider: {first} vs {second}"
    );

    press(&mut rt, Key::Text(String::from("M")), cmd_shift);
    assert!(rt.find("grid-0").is_none(), "zoom hides the other panes");
    assert!(element_rect(&rt, "grid-1")[2] > second);

    press(&mut rt, Key::Text(String::from("M")), cmd_shift);
    assert!(rt.find("grid-0").is_some(), "unzoom shows the split again");

    press(&mut rt, Key::Command('0'), cmd_alt);
    assert_eq!(
        element_rect(&rt, "grid-0")[2],
        element_rect(&rt, "grid-1")[2],
        "balance gives both panes the same width"
    );
}

#[test]
fn split_pane_headers_match_the_normal_session_header() {
    let mut rt = configured_runtime();
    settle_panes(&mut rt);
    let normal_header = element_rect(&rt, "session-header");
    let normal_icon = element_rect(&rt, "header-app-icon");
    let expected_title = rt.state.tab_display_title(0);

    rt.update(|s, _| s.split());
    settle_panes(&mut rt);

    for key in ["pane-header-0", "pane-header-1"] {
        let header = element_rect(&rt, key);
        assert!(
            (header[3] - normal_header[3]).abs() < 0.1,
            "{key} height {header:?} should match session header {normal_header:?}"
        );
    }
    for key in ["pane-app-icon-0", "pane-app-icon-1"] {
        let icon = element_rect(&rt, key);
        assert!(
            (icon[2] - normal_icon[2]).abs() < 0.1 && (icon[3] - normal_icon[3]).abs() < 0.1,
            "{key} size {icon:?} should match header icon {normal_icon:?}"
        );
        assert!(
            has_key(&rt, &format!("{key}-glyph-shell")),
            "{key} uses the normal shell badge"
        );
    }

    let original_header = element_rect(&rt, "pane-header-0");
    assert!(
        rt.elements().into_iter().any(|element| {
            element.text.as_deref() == Some(expected_title.as_str())
                && element.rect[0] >= original_header[0]
                && element.rect[1] >= original_header[1]
                && element.rect[0] + element.rect[2]
                    <= original_header[0] + original_header[2] + 0.1
                && element.rect[1] + element.rect[3]
                    <= original_header[1] + original_header[3] + 0.1
        }),
        "the original pane keeps the normal tab title {expected_title:?}"
    );
}

#[test]
fn nested_right_then_below_lays_out_rects_and_marks_focus() {
    let rt = nested_pane_runtime();
    assert_eq!(rt.state.panes.len(), 3);
    assert!(
        !has_key(&rt, "card"),
        "split panes do not use the shared terminal card"
    );
    for index in 0..3 {
        assert!(has_key(&rt, &format!("pane-card-{index}")));
        assert!(has_key(&rt, &format!("pane-header-{index}")));
    }
    let left = element_rect(&rt, "pane-card-0");
    let top = element_rect(&rt, "pane-card-1");
    let bottom = element_rect(&rt, "pane-card-2");
    assert!(left[0] < top[0], "left and right columns: {left:?} {top:?}");
    assert_eq!(top[0], bottom[0], "right panes share their column");
    assert_eq!(top[2], bottom[2], "right widths match");
    assert_eq!(left[1], top[1], "top edges align");
    assert!(
        (top[0] - (left[0] + left[2]) - 6.0).abs() < 0.1,
        "columns are separated by the transparent gap: {left:?} {top:?}"
    );
    assert!(
        (bottom[1] - (top[1] + top[3]) - 6.0).abs() < 0.1,
        "rows are separated by the transparent gap: {top:?} {bottom:?}"
    );
    assert!(!has_key(&rt, "pane-focus-2"), "no accent-line overlay");
    assert!(
        has_key(&rt, "pane-zoom-2"),
        "only the focused pane shows actions"
    );
    assert!(!has_key(&rt, "pane-zoom-0"));
    assert!(!has_key(&rt, "pane-zoom-1"));
    assert!(has_key(&rt, "pane-divider-1"));
    assert!(has_key(&rt, "pane-divider-2"));
    assert!(
        left[1] + left[3] <= 560.0,
        "the pane cards are constrained to the window: {left:?}"
    );
}

#[test]
fn splitting_columns_automatically_balances_three_and_four_cards_including_gaps() {
    let mut rt = configured_runtime();
    for _ in 0..2 {
        press_pane_key(&mut rt, Key::Command('d'), pane_mods(false, false, false));
    }
    settle_motion(&mut rt);
    assert_even_geometry(&card_rects_by_x(&rt, 3), 2);

    press_pane_key(&mut rt, Key::Command('d'), pane_mods(false, false, false));
    settle_motion(&mut rt);
    assert_even_geometry(&card_rects_by_x(&rt, 4), 2);
}

#[test]
fn nested_row_splits_and_close_automatically_rebalance_equal_rows() {
    let mut rt = configured_runtime();
    press_pane_key(&mut rt, Key::Command('d'), pane_mods(false, false, false));
    for _ in 0..2 {
        press_pane_key(
            &mut rt,
            Key::Text(String::from("D")),
            pane_mods(true, false, false),
        );
    }
    settle_motion(&mut rt);
    assert_eq!(rt.state.panes.len(), 4);
    let mut rows: Vec<_> = [1, 2, 3]
        .iter()
        .map(|id| element_rect(&rt, &format!("pane-card-{id}")))
        .collect();
    rows.sort_by(|a, b| a[1].total_cmp(&b[1]));
    assert_even_geometry(&rows, 3);

    press_pane_key(&mut rt, Key::Command('w'), pane_mods(false, false, false));
    settle_motion(&mut rt);
    assert_eq!(rt.state.panes.len(), 3);
    let mut rows: Vec<_> = [1, 2]
        .iter()
        .map(|id| element_rect(&rt, &format!("pane-card-{id}")))
        .collect();
    rows.sort_by(|a, b| a[1].total_cmp(&b[1]));
    assert_even_geometry(&rows, 3);
}

#[test]
fn manual_divider_sizes_survive_focus_and_zoom_restore() {
    let mut rt = nested_pane_runtime();
    settle_motion(&mut rt);
    let divider = element_rect(&rt, "pane-divider-1");
    let x = divider[0] + divider[2] / 2.0;
    let y = divider[1] + divider[3] / 2.0;
    rt.pointer_down(x, y);
    rt.pointer_move(x + 55.0, y);
    rt.pointer_up(x + 55.0, y);
    settle_motion(&mut rt);
    let manual = element_rect(&rt, "pane-card-0")[2];
    assert!(
        manual > 332.0,
        "the drag changed the column width: {manual}"
    );

    rt.update(|s, _| {
        s.focus(2);
        s.toggle_zoom();
    });
    settle_motion(&mut rt);
    rt.update(|s, _| s.toggle_zoom());
    settle_motion(&mut rt);
    let restored = element_rect(&rt, "pane-card-0")[2];
    assert!(
        (restored - manual).abs() < 0.1,
        "focus and zoom restore rebalanced the manual size: {manual} -> {restored}"
    );
}

#[test]
fn pane_card_headers_focus_zoom_split_below_and_close() {
    fn click(rt: &mut rune::Runtime<State>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        settle_panes(rt);
    }

    let mut rt = nested_pane_runtime();
    assert_eq!(rt.state.active, 2);
    click(&mut rt, "pane-title-0");
    assert_eq!(rt.state.active, 0, "clicking a header focuses its pane");
    assert!(has_key(&rt, "pane-zoom-0"));
    assert!(!has_key(&rt, "pane-zoom-2"));

    click(&mut rt, "pane-zoom-0");
    assert_eq!(rt.state.zoomed, Some(0));
    assert!(has_key(&rt, "pane-card-0"));
    assert!(!has_key(&rt, "pane-card-1"));
    click(&mut rt, "pane-zoom-0");
    assert_eq!(rt.state.zoomed, None);
    assert!(has_key(&rt, "pane-card-1"));

    click(&mut rt, "pane-split-below-0");
    assert_eq!(rt.state.panes.len(), 4);
    assert_eq!(rt.state.active, 1, "the new split is inserted and focused");
    assert_eq!(rt.state.panes[1].motion_id, 3);
    assert!(
        has_key(&rt, "pane-card-3"),
        "the inserted pane gets a fresh visual id"
    );
    assert!(
        has_key(&rt, "pane-card-1"),
        "the shifted original pane keeps its stable visual id"
    );
    click(&mut rt, "pane-close-1");
    assert_eq!(rt.state.panes.len(), 3);
    assert!(!has_key(&rt, "pane-card-3"));
    assert!(has_key(&rt, "pane-card-1"));
    assert!(rt.state.layout_for_group(0).valid(3));
}

#[test]
fn pane_card_headers_show_each_panes_compact_working_directory() {
    let mut rt = nested_pane_runtime();
    let home = std::env::var("HOME").expect("HOME");
    rt.update(|s, _| {
        s.panes[0].session.seed_cwd(Some(&home));
        s.panes[1].session.seed_cwd(Some("/tmp"));
        s.panes[2].session.seed_cwd(Some("/var/log"));
    });
    rt.frame(0.0);
    let elements = rt.elements();
    let texts: std::collections::HashMap<_, _> = elements
        .iter()
        .filter_map(|element| Some((element.key.as_deref()?, element.text.as_deref()?)))
        .collect();
    assert_eq!(texts.get("pane-cwd-0"), Some(&"~"));
    assert_eq!(texts.get("pane-cwd-1"), Some(&"/tmp"));
    assert_eq!(texts.get("pane-cwd-2"), Some(&"/var/log"));
}

#[test]
fn pane_divider_drags_resize_only_their_own_axis() {
    let mut rt = nested_pane_runtime();
    let divider = element_rect(&rt, "pane-divider-1");
    let x = divider[0] + divider[2] / 2.0;
    let y = divider[1] + divider[3] / 2.0;
    let before_width = element_rect(&rt, "grid-0")[2];
    let before_height = element_rect(&rt, "grid-1")[3];
    assert_eq!(
        rt.element_at_with(x, y, rune::Pick::default().interactive(true))
            .and_then(|picked| picked.key().map(str::to_owned)),
        Some(String::from("pane-divider-1")),
        "the vertical divider owns its hit strip"
    );
    rt.pointer_down(x, y);
    rt.pointer_move(x + 55.0, y);
    rt.pointer_up(x + 55.0, y);
    settle_panes(&mut rt);
    assert!(
        element_rect(&rt, "grid-0")[2] > before_width,
        "vertical divider moves horizontally"
    );
    assert!(
        (element_rect(&rt, "grid-1")[3] - before_height).abs() < 0.5,
        "orthogonal sibling height is unchanged"
    );
    assert_eq!(rt.state.active, 2, "vertical divider drag keeps focus");

    let divider = element_rect(&rt, "pane-divider-2");
    let x = divider[0] + divider[2] / 2.0;
    let y = divider[1] + divider[3] / 2.0;
    let before_height = element_rect(&rt, "grid-1")[3];
    let before_width = element_rect(&rt, "grid-0")[2];
    rt.pointer_down(x, y);
    rt.pointer_move(x, y + 28.0);
    rt.pointer_up(x, y + 28.0);
    settle_panes(&mut rt);
    assert!(
        element_rect(&rt, "grid-1")[3] > before_height,
        "horizontal divider moves vertically"
    );
    assert!(
        (element_rect(&rt, "grid-0")[2] - before_width).abs() < 0.5,
        "orthogonal sibling width is unchanged"
    );
    assert_eq!(
        rt.state.active, 2,
        "divider drags do not focus another pane"
    );

    for key in ["pane-divider-1", "pane-divider-2"] {
        let divider = element_rect(&rt, key);
        let x = divider[0] + divider[2] / 2.0;
        let y = divider[1] + divider[3] / 2.0;
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.1);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.1);
    }
    settle_panes(&mut rt);
    let left = element_rect(&rt, "grid-0");
    let top = element_rect(&rt, "grid-1");
    let bottom = element_rect(&rt, "grid-2");
    assert!(
        (left[2] - top[2]).abs() < 1.0,
        "double-click resets the column ratio"
    );
    assert!(
        (top[3] - bottom[3]).abs() < 1.0,
        "double-click resets the row ratio"
    );
}

#[test]
fn zoom_blocks_directional_focus_restore_and_nested_balance_work() {
    let mut rt = nested_pane_runtime();
    press_pane_key(&mut rt, Key::Enter, pane_mods(true, false, false));
    assert_eq!(rt.state.zoomed, Some(2));
    assert!(rt.find("grid-0").is_none());
    rt.key(KeyEvent {
        key: Key::Left,
        mods: pane_mods(false, false, true),
    });
    assert_eq!(rt.state.active, 2, "zoomed directional focus is a no-op");
    press_pane_key(&mut rt, Key::Enter, pane_mods(true, false, false));
    assert_eq!(rt.state.zoomed, None);
    assert!(rt.find("grid-0").is_some());

    press_pane_key(&mut rt, Key::Command('='), pane_mods(false, false, true));
    let top = element_rect(&rt, "grid-1");
    let bottom = element_rect(&rt, "grid-2");
    assert!(
        (element_rect(&rt, "grid-0")[2] - top[2]).abs() < 1.0,
        "columns balance"
    );
    assert!((top[3] - bottom[3]).abs() < 1.0, "rows balance");
}

#[test]
fn pane_legacy_resize_scales_column_ratios_proportionately() {
    fn root_ratio(state: &State) -> f32 {
        match state.layouts.get(&0).expect("split layout") {
            Layout::Split { ratio, .. } => *ratio,
            Layout::Leaf => panic!("expected a split layout"),
        }
    }

    let mut state = State::new();
    state.split();
    state.resize_pane(1, 0.5);
    assert!(
        (root_ratio(&state) - 0.4).abs() < 0.001,
        "second pane at weight 1.5 takes 60%: ratio {}",
        root_ratio(&state)
    );
    state.resize_pane(1, -0.5);
    assert!(
        (root_ratio(&state) - 0.5).abs() < 0.001,
        "returning to equal weights restores a half split: ratio {}",
        root_ratio(&state)
    );
}

#[test]
fn pane_split_and_close_report_focus_to_mode_1004_programs() {
    let mut state = State::new();
    state.panes[0].session.feed(b"\x1b[?1004h");
    state.split();
    let focus_out = state.panes[0]
        .session
        .written
        .iter()
        .filter(|chunk| chunk.as_slice() == b"\x1b[O")
        .count();
    assert_eq!(focus_out, 1, "splitting reports focus loss once");

    state.close_pane();
    let focus_in = state.panes[0]
        .session
        .written
        .iter()
        .filter(|chunk| chunk.as_slice() == b"\x1b[I")
        .count();
    assert_eq!(focus_in, 1, "closing the split reports focus regain once");
}

#[test]
fn close_prefers_neighbor_in_same_group_when_a_later_tab_exists() {
    let mut state = State::new();
    state.split();
    state.new_tab();
    assert_eq!(state.panes.len(), 3);
    state.select_group(0);
    assert_eq!(state.active, 0);
    state.close_pane();
    assert_eq!(state.panes[state.active].group, 0);
    assert_eq!(state.panes.len(), 2);
    assert!(state.layouts.get(&0).is_none_or(|layout| layout.valid(1)));
}

#[test]
fn nested_workspace_json_roundtrips_changed_ratios() {
    let mut state = State::new();
    state.split();
    state.split_below();
    let layout = state.layouts.get_mut(&0).unwrap();
    assert!(layout.set_ratio(1, 0.67));
    assert!(layout.set_ratio(2, 0.32));
    let expected = state.layouts.get(&0).cloned().unwrap();
    let json =
        serde_json::to_string(&crate::app::workspace::Workspace::from_state(&state)).unwrap();
    let saved: crate::app::workspace::Workspace = serde_json::from_str(&json).unwrap();

    let mut restored = State::new();
    restored.restore_workspace(saved);
    assert_eq!(restored.layouts.get(&0), Some(&expected));
}

#[test]
fn legacy_weights_and_invalid_layouts_restore_through_legacy_conversion() {
    fn saved_layout(count: usize) -> Option<Layout> {
        (count == 2).then(|| {
            let mut layout = Layout::Leaf;
            layout.split(0, Axis::Columns);
            layout
        })
    }
    let tab = crate::app::workspace::SavedTab {
        id: 0,
        pinned: false,
        layout: saved_layout(2),
        panes: [1.0, 2.0, 1.0]
            .iter()
            .map(|weight| crate::app::workspace::SavedPane {
                cwd: None,
                weight: *weight,
                resume: None,
                session_id: None,
            })
            .collect(),
        ..Default::default()
    };
    let mut state = State::new();
    state.restore_workspace(crate::app::workspace::Workspace {
        name: None,
        tabs: vec![tab],
        active_pane: 0,
        session_order: Vec::new(),
    });
    let layout = state.layouts.get(&0).expect("fallback layout");
    assert!(layout.valid(3));
    assert_ne!(
        *layout,
        saved_layout(2).unwrap(),
        "invalid leaf count does not survive"
    );

    let mut legacy = State::new();
    legacy.split();
    legacy.split();
    legacy.panes[0].weight = 1.0;
    legacy.panes[1].weight = 2.0;
    legacy.panes[2].weight = 1.0;
    let mut saved = crate::app::workspace::Workspace::from_state(&legacy);
    saved.tabs[0].layout = None;
    let mut restored = State::new();
    restored.restore_workspace(saved);
    assert!(
        restored
            .layouts
            .get(&0)
            .is_some_and(|layout| layout.valid(3))
    );
}

/// The tab title follows the focused split's live title while the sibling header keeps
/// its own — and a user rename still wins over both.
#[test]
fn live_tab_title_tracks_focused_split_without_overwriting_sibling() {
    let header_has = |rt: &rune::Runtime<State>, key: &str, text: &str| {
        rt.elements().iter().any(|e| {
            !e.exiting
                && e.key.as_deref() == Some(key)
                && e.label.as_deref().is_some_and(|name| name.ends_with(text))
        })
    };
    let mut rt = configured_runtime();
    rt.state.config.cursor_blink = false;
    settle_panes(&mut rt);
    rt.state.pane_mut().session.feed(b"\x1b]2;LeftOnly\x07");
    rt.state.pane_mut().session.flush_events_for_test();
    rt.frame(1.0 / 60.0);

    rt.update(|s, _| s.split());
    settle_panes(&mut rt);
    assert_eq!(rt.state.active, 1, "the new split takes focus");
    rt.state.pane_mut().session.feed(b"\x1b]2;RightNow\x07");
    rt.state.pane_mut().session.flush_events_for_test();
    // No manual publishing: the regular frame poll must carry the title everywhere.
    rt.frame(1.0 / 60.0);
    settle_panes(&mut rt);

    let group = rt.state.panes[1].group;
    assert_eq!(
        rt.state.tab_display_title(group),
        "RightNow",
        "the tab title follows the focused split"
    );
    assert!(
        header_has(&rt, "pane-title-0", "LeftOnly"),
        "the unfocused sibling keeps its own live title"
    );
    assert!(
        header_has(&rt, "pane-title-1", "RightNow"),
        "the focused split header shows its title"
    );

    rt.update(|s, _| {
        s.tab_meta_mut(group).custom_name = Some(String::from("Mine"));
    });
    rt.frame(1.0 / 60.0);
    assert!(
        header_has(&rt, "pane-title-0", "Mine"),
        "a rename still wins on the tab header"
    );
    assert!(
        header_has(&rt, "pane-title-1", "RightNow"),
        "the sibling header is not overwritten by the rename of the tab"
    );
}
