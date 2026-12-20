use super::*;

#[test]
fn git_badge_copy_branch_name_uses_the_menu_clipboard() {
    let clip = rune::clipboard::memory();
    let cwd = "/tmp/kern-git-fixture";
    let mut rt = git_runtime(cwd, git_fixture(cwd, Some("feature/git-badge"), None));
    rt.use_clipboard(&clip);
    let (x, y) = rt.find("git-badge-0").expect("git badge in chrome");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    let menu = rt.popup_menu().expect("git badge menu");
    assert!(menu_item(menu, "copy-branch").is_enabled());
    assert!(menu_item(menu, "open-repository").is_enabled());
    rt.resolve_popup(Some("copy-branch")).unwrap();
    rt.frame(0.0);
    assert_eq!(
        clip.text().as_deref().map(String::as_str),
        Some("feature/git-badge")
    );

    // Cancelling a reopened menu copies nothing more and does not error.
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    assert!(rt.popup_menu().is_some());
    rt.resolve_popup(None).unwrap();
    rt.frame(2.0 / 60.0);
    assert_eq!(
        clip.text().as_deref().map(String::as_str),
        Some("feature/git-badge")
    );
}

#[test]
fn git_badge_disables_copy_for_a_detached_head() {
    let clip = rune::clipboard::memory();
    let cwd = "/tmp/kern-git-detached";
    let mut rt = git_runtime(cwd, git_fixture(cwd, None, None));
    rt.use_clipboard(&clip);
    let (x, y) = rt.find("git-badge-0").expect("git badge in chrome");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    let menu = rt.popup_menu().expect("git badge menu");
    assert!(
        !menu_item(menu, "copy-branch").is_enabled(),
        "detached HEAD has no branch name to copy"
    );
    assert!(menu_item(menu, "open-repository").is_enabled());
    rt.resolve_popup(None).unwrap();
    assert_eq!(clip.text(), None);
}

#[test]
fn git_badge_split_menus_target_their_own_pane_without_focusing() {
    let clip = rune::clipboard::memory();
    let cwd_a = "/tmp/kern-git-alpha";
    let cwd_b = "/tmp/kern-git-beta";
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.pane_mut().session.seed_cwd(Some(cwd_a));
        s.git
            .insert_fixture(cwd_a, git_fixture(cwd_a, Some("alpha"), None));
        s.split();
        s.pane_mut().session.seed_cwd(Some(cwd_b));
        s.git
            .insert_fixture(cwd_b, git_fixture(cwd_b, Some("beta"), None));
        // Focus alpha so beta — the pane whose menu we open — is inactive.
        s.focus(0);
        s.refresh();
    });
    rt.use_clipboard(&clip);
    settle_panes(&mut rt);

    let active_before = rt.state.active;
    assert_eq!(active_before, 0, "beta must be inactive for this test");
    let beta_motion = rt.state.panes[1].motion_id;
    let key = format!("git-badge-{beta_motion}");
    let (x, y) = rt.find(&key).expect("beta pane badge");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    assert!(rt.popup_menu().is_some(), "clicking opens the menu");
    rt.resolve_popup(Some("copy-branch")).unwrap();
    rt.frame(0.0);
    assert_eq!(clip.text().as_deref().map(String::as_str), Some("beta"));
    assert_eq!(
        rt.state.active, active_before,
        "the menu never focuses the pane it was opened from"
    );
}

#[test]
fn git_badge_is_hidden_outside_a_repository() {
    // No fixture is ever registered for this cwd: the monitor has nothing to show.
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.pane_mut().session.seed_cwd(Some("/tmp/kern-not-a-repo"));
        s.refresh();
    });
    settle_panes(&mut rt);
    assert!(
        !has_key(&rt, "git-badge-0"),
        "no badge without a repository at the pane cwd"
    );
}

#[test]
fn git_badge_menu_resolution_is_a_no_op_once_the_cwd_is_stale() {
    let clip = rune::clipboard::memory();
    let cwd = "/tmp/kern-git-stale";
    let mut rt = git_runtime(cwd, git_fixture(cwd, Some("stale-branch"), None));
    rt.use_clipboard(&clip);
    let (x, y) = rt.find("git-badge-0").expect("git badge in chrome");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    assert!(rt.popup_menu().is_some());

    // The pane moves elsewhere before the menu resolves: nothing may be copied.
    rt.update(|s, _| {
        s.pane_mut()
            .session
            .seed_cwd(Some("/tmp/kern-git-elsewhere"));
    });
    rt.resolve_popup(Some("copy-branch")).unwrap();
    rt.frame(0.0);
    assert_eq!(clip.text(), None, "a stale cwd cancels the copy");
}

#[test]
fn git_badge_shows_worktree_branch_counts_and_divergence() {
    let cwd = "/tmp/kern-git-worktree";
    let mut rt = git_runtime(cwd, git_fixture(cwd, Some("feature/x"), Some("kern-link")));
    rt.frame(0.0);
    assert!(has_key(&rt, "git-badge-0"));
    let tree = rt.elements();
    let texts: Vec<String> = tree.iter().filter_map(|el| el.text.clone()).collect();
    assert!(
        texts
            .iter()
            .any(|text| text.contains("feature/x · kern-link")),
        "worktree and branch in badge: {texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|text| text.contains("• 2") && text.contains("↑2") && text.contains("↓1")),
        "dirty count and divergence in badge: {texts:?}"
    );
}

#[test]
fn git_badge_never_overlaps_title_or_controls_at_narrow_widths() {
    let cwd = "/tmp/kern-git-narrow";
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.pane_mut().session.seed_cwd(Some(cwd));
        s.git
            .insert_fixture(cwd, git_fixture(cwd, Some("narrow"), Some("wt")));
        s.split();
        s.focus(0);
        s.refresh();
    });
    settle_panes(&mut rt);
    for index in 0..2 {
        let motion = rt.state.panes[index].motion_id;
        let key = format!("git-badge-{motion}");
        let rect = element_rect(&rt, &key);
        assert!(rect[2] > 0.0 && rect[3] > 0.0, "{key} has real geometry");
        let header = element_rect(&rt, &format!("pane-header-{index}"));
        assert!(
            rect[0] >= header[0] - 0.5 && rect[0] + rect[2] <= header[0] + header[2] + 0.5,
            "{key} {rect:?} stays within header {header:?}"
        );
        let title = element_rect(&rt, &format!("pane-title-{index}"));
        assert!(
            rect[0] >= title[0] + title[2] - 0.5,
            "{key} {rect:?} never overlaps its title {title:?}"
        );
        if index == 0 {
            let split_right = element_rect(&rt, "pane-split-right-0");
            assert!(
                rect[0] + rect[2] <= split_right[0] + 0.5,
                "{key} {rect:?} never overlaps the pane controls {split_right:?}"
            );
        }
    }
}
