use super::*;

#[test]
fn first_split_flies_the_single_card_into_two_cards() {
    let mut rt = configured_runtime();
    settle_motion(&mut rt);
    let initial_width = element_rect(&rt, "card")[2];

    press_motion_key(&mut rt, Key::Command('d'), pane_mods(false, false, false));
    let (survivor_rect, survivor_target, survivor_opacity, _, survivor_exiting) =
        element_motion(&rt, "pane-card-0");
    let (_, incoming_target, incoming_opacity, incoming_scale, incoming_exiting) =
        element_motion(&rt, "pane-card-1");
    assert!(!survivor_exiting && !incoming_exiting);
    assert_eq!(survivor_opacity, 1.0);
    assert!(
        survivor_rect[2] < initial_width - 20.0,
        "survivor has started shrinking from {initial_width}: {survivor_rect:?}"
    );
    assert!(
        survivor_rect[2] > survivor_target[2] + 20.0,
        "survivor is genuinely mid-flight toward {survivor_target:?}: {survivor_rect:?}"
    );
    assert!(
        (0.01..0.95).contains(&incoming_opacity),
        "incoming pane fades in partially, got {incoming_opacity}"
    );
    assert!(
        (0.97..1.0).contains(&incoming_scale),
        "incoming pane scales in slightly, got {incoming_scale}"
    );
    assert!(
        !rt.matched_handovers().is_empty(),
        "the single card hands its geometry to the first split card"
    );

    settle_motion(&mut rt);
    let (survivor_rect, survivor_target, _, _, _) = element_motion(&rt, "pane-card-0");
    let (incoming_rect, _, incoming_opacity, incoming_scale, _) =
        element_motion(&rt, "pane-card-1");
    assert_eq!(survivor_rect, survivor_target);
    assert_eq!(incoming_rect, incoming_target);
    assert_eq!(incoming_opacity, 1.0);
    assert_eq!(incoming_scale, 1.0);
    assert_no_exiting_pane_cards(&rt);
}

#[test]
fn closing_the_last_split_flies_the_survivor_back_into_the_single_card() {
    let mut rt = configured_runtime();
    settle_motion(&mut rt);
    press_motion_key(&mut rt, Key::Command('d'), pane_mods(false, false, false));
    settle_motion(&mut rt);
    let split_width = element_rect(&rt, "pane-card-1")[2];

    press_motion_key(&mut rt, Key::Command('w'), pane_mods(false, false, false));
    let (card_rect, card_target, card_opacity, _, card_exiting) = element_motion(&rt, "card");
    assert!(!card_exiting);
    assert_eq!(card_opacity, 1.0);
    assert!(
        card_rect[2] < card_target[2] - 20.0,
        "the surviving pane is still narrow on the way back to single: {card_rect:?} -> {card_target:?}"
    );
    assert!(
        card_rect[2] > split_width + 20.0,
        "the single card starts from the split card rather than remounting: split width {split_width}, rect {card_rect:?}"
    );
    let exiting = rt
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some("pane-card-1"))
        .expect("closing pane remains presented while it exits");
    assert!(exiting.exiting);
    assert!(exiting.opacity < 1.0);
    assert!(
        !rt.matched_handovers().is_empty(),
        "the last split card hands its geometry back to the single card"
    );

    settle_motion(&mut rt);
    let (card_rect, card_target, _, _, _) = element_motion(&rt, "card");
    assert_eq!(card_rect, card_target);
    assert!(!has_key(&rt, "pane-card-1"));
    assert_no_exiting_pane_cards(&rt);
}

#[test]
fn closing_a_middle_pane_exits_that_card_and_moves_the_stable_survivor() {
    let mut rt = nested_pane_runtime();
    settle_motion(&mut rt);
    let before_bottom = element_rect(&rt, "pane-card-2");
    rt.update(|s, _| s.focus(1));
    settle_motion(&mut rt);

    press_motion_key(&mut rt, Key::Command('w'), pane_mods(false, false, false));
    let departing = rt
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some("pane-card-1"))
        .expect("middle pane remains presented while exiting");
    assert!(departing.exiting, "the correct stable middle id exits");
    assert!(departing.opacity < 1.0);
    assert!(rt.find("pane-card-1").is_none(), "exiting panes are inert");

    let (survivor_rect, survivor_target, survivor_opacity, survivor_scale, survivor_exiting) =
        element_motion(&rt, "pane-card-2");
    assert!(!survivor_exiting);
    assert_eq!(survivor_opacity, 1.0);
    assert_eq!(survivor_scale, 1.0);
    assert!(
        survivor_rect[1] < before_bottom[1] - 10.0,
        "bottom pane has started moving up from {before_bottom:?}: {survivor_rect:?}"
    );
    assert!(
        survivor_rect[1] > survivor_target[1] + 10.0,
        "bottom pane is still short of its target {survivor_target:?}: {survivor_rect:?}"
    );
    assert!(
        survivor_rect[3] < survivor_target[3] - 10.0,
        "bottom pane is still expanding vertically: {survivor_rect:?}"
    );
    let survivor_header = rt
        .elements()
        .into_iter()
        .find(|element| {
            !element.exiting
                && element
                    .key
                    .as_deref()
                    .is_some_and(|key| key.starts_with("pane-header-"))
                && (element.rect[0] - survivor_rect[0]).abs() < 0.01
        })
        .expect("the shifted pane keeps its header");
    assert!(
        (survivor_header.rect[1] - survivor_rect[1]).abs() < 0.01,
        "the header stays pinned to the card top through the close flight: card {survivor_rect:?}, header {:?}",
        survivor_header.rect
    );

    settle_motion(&mut rt);
    let (survivor_rect, survivor_target, _, _, _) = element_motion(&rt, "pane-card-2");
    assert_eq!(survivor_rect, survivor_target);
    assert!(!has_key(&rt, "pane-card-1"));
    assert_no_exiting_pane_cards(&rt);
}

#[test]
fn nested_split_keeps_the_header_at_the_card_top_while_the_new_pane_enters() {
    let mut rt = configured_runtime();
    settle_motion(&mut rt);
    press_motion_key(&mut rt, Key::Command('d'), pane_mods(false, false, false));
    settle_motion(&mut rt);
    let before_height = element_rect(&rt, "pane-card-1")[3];

    press_motion_key(
        &mut rt,
        Key::Text(String::from("D")),
        pane_mods(true, false, false),
    );
    let (survivor_rect, survivor_target, survivor_opacity, survivor_scale, survivor_exiting) =
        element_motion(&rt, "pane-card-1");
    let (_, _, incoming_opacity, incoming_scale, incoming_exiting) =
        element_motion(&rt, "pane-card-2");
    assert!(!survivor_exiting && !incoming_exiting);
    assert_eq!(survivor_opacity, 1.0);
    assert_eq!(survivor_scale, 1.0);
    assert!(
        survivor_rect[3] > survivor_target[3] + 10.0 && survivor_rect[3] < before_height - 10.0,
        "the split pane is genuinely mid-height: before {before_height}, rect {survivor_rect:?}, target {survivor_target:?}"
    );
    assert!((0.01..0.95).contains(&incoming_opacity));
    assert!((0.97..1.0).contains(&incoming_scale));
    let survivor_header = element_rect(&rt, "pane-header-1");
    assert!(
        (survivor_header[1] - survivor_rect[1]).abs() < 0.01,
        "the header stays pinned to the card top through the split flight: card {survivor_rect:?}, header {survivor_header:?}"
    );

    settle_motion(&mut rt);
    assert_no_exiting_pane_cards(&rt);
}

#[test]
fn zoom_reversal_mid_motion_returns_to_stable_nested_positions() {
    let mut rt = nested_pane_runtime();
    settle_motion(&mut rt);
    let settled_left = element_rect(&rt, "pane-card-0");
    let settled_top = element_rect(&rt, "pane-card-1");
    let settled_bottom = element_rect(&rt, "pane-card-2");
    let zoom_mods = pane_mods(true, false, false);

    press_motion_key(&mut rt, Key::Enter, zoom_mods);
    motion_frame(&mut rt);
    let (mid_rect, mid_target, mid_opacity, mid_scale, mid_exiting) =
        element_motion(&rt, "pane-card-2");
    assert!(rt.state.zoomed == Some(2));
    assert!(!mid_exiting, "zoom does not remount the zoomed card");
    assert_eq!(mid_opacity, 1.0);
    assert!(
        mid_rect[2] < mid_target[2] - 10.0,
        "zoom is mid-flight: {mid_rect:?} -> {mid_target:?}"
    );
    assert_eq!(
        mid_scale, 1.0,
        "zoom uses layout travel rather than scaling the terminal contents"
    );
    let mid_header = element_rect(&rt, "pane-header-2");
    assert!(
        (mid_header[1] - mid_rect[1]).abs() < 0.01,
        "the pane header stays at the card's top while zooming: card {mid_rect:?}, header {mid_header:?}"
    );

    press_motion_key(&mut rt, Key::Enter, zoom_mods);
    assert_eq!(
        rt.state.zoomed, None,
        "the reverse zoom is accepted mid-motion"
    );
    settle_motion(&mut rt);
    for (key, expected) in [
        ("pane-card-0", settled_left),
        ("pane-card-1", settled_top),
        ("pane-card-2", settled_bottom),
    ] {
        let actual = element_rect(&rt, key);
        for index in 0..4 {
            assert!(
                (actual[index] - expected[index]).abs() < 0.5,
                "{key} returned to {expected:?}, got {actual:?}"
            );
        }
    }
    assert_no_exiting_pane_cards(&rt);
}

#[test]
fn balancing_panes_animates_toward_equal_geometry() {
    let mut rt = nested_pane_runtime();
    settle_motion(&mut rt);
    rt.update(|s, _| s.focus(0));
    settle_motion(&mut rt);
    press_motion_key(&mut rt, Key::Right, pane_mods(false, true, false));
    settle_motion(&mut rt);
    let resized_width = element_rect(&rt, "pane-card-0")[2];

    press_motion_key(&mut rt, Key::Command('='), pane_mods(false, false, true));
    let (rect, target, _, _, _) = element_motion(&rt, "pane-card-0");
    assert_ne!(
        rect[2], resized_width,
        "balance starts retargeting the card"
    );
    assert!(
        rect[2] < resized_width && rect[2] > target[2],
        "balance is mid-flight rather than snapped: resized {resized_width}, rect {rect:?}, target {target:?}"
    );
    settle_motion(&mut rt);
    let left = element_rect(&rt, "pane-card-0");
    let right = element_rect(&rt, "pane-card-1");
    assert!((left[2] - right[2]).abs() < 0.5);
    assert_no_exiting_pane_cards(&rt);
}

#[test]
fn divider_drags_track_instantly_without_frame_travel() {
    let mut rt = nested_pane_runtime();
    settle_motion(&mut rt);
    let divider = element_rect(&rt, "pane-divider-1");
    let x = divider[0] + divider[2] / 2.0;
    let y = divider[1] + divider[3] / 2.0;
    rt.pointer_down(x, y);
    rt.pointer_move(x + 55.0, y);
    motion_frame(&mut rt);
    let (rect, target, _, _, _) = element_motion(&rt, "pane-card-0");
    assert_eq!(
        rect, target,
        "direct divider manipulation lands in the same frame instead of trailing"
    );
    rt.pointer_up(x + 55.0, y);
    motion_frame(&mut rt);
    let settled = element_rect(&rt, "pane-card-0");
    assert_eq!(settled, rect, "releasing the drag does not restart motion");
}

#[test]
fn reduced_motion_removes_pane_travel() {
    let mut rt = configured_runtime();
    rt.set_system_reduced_motion(true);
    settle_motion(&mut rt);

    press_motion_key(&mut rt, Key::Command('d'), pane_mods(false, false, false));
    let (rect, target, _, _, _) = element_motion(&rt, "pane-card-0");
    assert_eq!(
        rect, target,
        "the survivor does not travel under reduced motion: {rect:?} vs {target:?}"
    );
    assert!(
        rt.matched_handovers().is_empty(),
        "matched flights are skipped under reduced motion"
    );
    settle_motion(&mut rt);
    assert_no_exiting_pane_cards(&rt);
}

#[test]
fn ordinary_tab_switches_do_not_animate_pane_cards() {
    let mut rt = nested_pane_runtime();
    settle_motion(&mut rt);
    press_motion_key(&mut rt, Key::Command('t'), pane_mods(false, false, false));
    let (rect, target, opacity, scale, exiting) = element_motion(&rt, "card");
    assert!(!exiting);
    assert_eq!(rect, target, "the new tab's single card does not travel");
    assert_eq!(opacity, 1.0, "the new tab's single card does not fade in");
    assert_eq!(scale, 1.0);

    press_motion_key(
        &mut rt,
        Key::Text(String::from("1")),
        pane_mods(false, false, false),
    );
    for key in ["pane-card-0", "pane-card-1", "pane-card-2"] {
        let (rect, target, opacity, _, exiting) = element_motion(&rt, key);
        assert!(!exiting);
        assert_eq!(rect, target, "{key} remounts instantly on tab switch");
        assert_eq!(opacity, 1.0, "{key} does not fade in on tab switch");
    }
}
