use super::*;
use rune::{Key, KeyEvent, Mods};

use crate::config::CursorShape;
use crate::input::{on_ime, on_key, on_key_capture};
use crate::screen::Caret;
use crate::settings::SettingsSection;
use crate::state::{Selection, State};
use crate::ui::terminal::terminal_line_height;

fn runtime_with_selection() -> rune::Runtime<State> {
    let mut state = State::new();
    state.pane_mut().session.feed(b"hello");
    state.refresh();
    state.pane_mut().selection = Some(Selection {
        anchor: (0, 0),
        head: (4, 0),
    });
    let mut rt = rune::Runtime::new(state, view, (900.0, 560.0), rune::Env::new(true, 1.0));
    rt.on_key = Some(on_key);
    rt.frame(0.0);
    rt
}

fn command_c() -> KeyEvent {
    KeyEvent {
        key: Key::Command('c'),
        mods: Mods {
            cmd: true,
            logo: true,
            ..Mods::default()
        },
    }
}

#[test]
fn command_c_clears_selection_and_later_plain_click_is_not_stale_cmd_click() {
    let mut rt = runtime_with_selection();
    assert!(rt.state.pane().selection.is_some());

    rt.key(command_c());
    rt.frame(0.0);
    assert!(rt.state.pane().selection.is_none());
    assert!(rt.state.sel_anchor.is_none());

    rt.state.pane_mut().selection = Some(Selection {
        anchor: (0, 0),
        head: (4, 0),
    });
    rt.frame(0.0);
    let (x, y) = rt.find("grid-0").expect("terminal grid");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    assert!(rt.state.pane().selection.is_none());
}

fn configured_runtime() -> rune::Runtime<State> {
    let spec = AppSpec::<State> {
        setup: None,
        ..spec()
    };
    rune::App::new(spec)
        .on_key_capture(on_key_capture)
        .on_ime(on_ime)
        .headless_runtime((900.0, 560.0), rune::Env::new(true, 1.0))
}

fn element_rect(rt: &rune::Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("missing element {key}"))
        .rect
}

fn assert_caret_alignment(style: CursorShape, caret: Caret) {
    let mut state = State::new();
    state.config.cursor_style = style;
    state.pane_mut().session.apply_cursor_prefs(style, true);
    // CSI 0 q is the terminal's reset-to-default cursor-style sequence.
    state.pane_mut().session.feed(b"\x1b[0 qhi");
    state.refresh();
    assert_eq!(state.pane().screen.caret, caret);

    let mut rt = rune::Runtime::new(state, view, (900.0, 560.0), rune::Env::new(true, 1.0));
    for frame in 0..8 {
        rt.frame(frame as f64 / 60.0);
    }

    let grid = rt.state.pane().grid;
    let (x, y) = rt.state.pane().screen.cursor.expect("a visible cursor");
    let line_h = terminal_line_height(
        rt.state.config.font_size,
        rt.state.zoom,
        rt.state.config.line_height,
    );
    let expected = [
        grid[0] + x as f32 * rt.state.cell[0],
        grid[1] + y as f32 * line_h,
        rt.state.cell[0],
        line_h,
    ];
    let rect = element_rect(&rt, "caret-0");
    for index in 0..4 {
        assert!(
            (rect[index] - expected[index]).abs() < 0.01,
            "caret rect {rect:?} should sit on the cursor cell {expected:?}"
        );
    }
}

#[test]
fn bar_and_underline_carets_are_not_double_offset() {
    assert_caret_alignment(CursorShape::Bar, Caret::Bar);
    assert_caret_alignment(CursorShape::Underline, Caret::Underline);
}

fn focused_element(rt: &rune::Runtime<State>) -> Option<(Option<String>, String)> {
    rt.elements()
        .into_iter()
        .find(|element| element.focused)
        .map(|element| (element.key.clone(), element.path.clone()))
}

fn command_key(key: Key) -> KeyEvent {
    KeyEvent {
        key,
        mods: Mods {
            cmd: true,
            logo: true,
            ..Mods::default()
        },
    }
}

#[test]
fn tabs_have_standard_uniform_width_and_fixed_controls_stay_visible() {
    let mut rt = configured_runtime();
    rt.state.config.sidebar = false;
    rt.update(|s, _| {
        s.new_tab();
        s.new_tab();
    });
    rt.frame(0.0);

    for key in ["tab-0", "tab-1", "tab-2"] {
        let rect = element_rect(&rt, key);
        assert!(
            (rect[2] - 150.0).abs() < 0.01,
            "{key} width {} should be the standard 150 pt",
            rect[2]
        );
    }
    let new_tab = element_rect(&rt, "tab-new");
    let settings = element_rect(&rt, "tab-settings");
    assert!(new_tab[0] > element_rect(&rt, "tab-2")[0]);
    assert!(settings[0] + settings[2] <= 900.0);
}

#[test]
fn compact_tabs_keep_full_shortened_title_in_tooltip() {
    let mut rt = configured_runtime();
    rt.state.config.sidebar = false;
    rt.update(|s, _| {
        s.pane_mut().title = String::from("user@host:~/a/b/kern-terminal");
        s.pane_mut().session.title = String::from("user@host:~/a/b/kern-terminal");
        s.new_tab();
        s.pane_mut().title = String::from("pi");
        s.pane_mut().session.title = String::from("pi");
    });
    rt.frame(0.0);

    let elements = rt.elements();
    let shell_tab = elements
        .iter()
        .find(|element| element.key.as_deref() == Some("tab-0"))
        .expect("missing tab-0");
    let process_tab = elements
        .iter()
        .find(|element| element.key.as_deref() == Some("tab-1"))
        .expect("missing tab-1");
    assert_eq!(
        shell_tab.help.as_deref(),
        Some("user@host:~/a/b/kern-terminal")
    );
    assert_eq!(process_tab.help.as_deref(), Some("Switch tab"));
}

#[test]
fn long_program_titles_truncate_inside_the_standard_tab() {
    let long_title = "nvim src/main.rs --with-an-extremely-long-command-line-title-that-cannot-fit";
    let mut rt = configured_runtime();
    rt.state.config.sidebar = false;
    rt.update(|s, _| {
        s.pane_mut().title = String::from(long_title);
        s.pane_mut().session.title = String::from(long_title);
    });
    rt.frame(0.0);

    let elements = rt.elements();
    let (tab_index, tab) = elements
        .iter()
        .enumerate()
        .find(|(_, element)| element.key.as_deref() == Some("tab-0"))
        .expect("missing tab-0");
    let label = elements
        .iter()
        .find(|element| element.parent == Some(tab_index) && element.text.is_some())
        .expect("missing tab label");
    assert!(
        label.truncate,
        "tab label should use intentional truncation"
    );
    assert!(
        label.text_cut,
        "long tab title should be cut with an ellipsis"
    );
    assert!(
        label.rect[0] + label.rect[2] <= tab.rect[0] + tab.rect[2] - 9.5,
        "truncated label should stay inside the tab padding: label {:?}, tab {:?}",
        label.rect,
        tab.rect
    );
}

#[test]
fn many_tabs_shrink_evenly_without_hiding_fixed_controls() {
    let mut rt = configured_runtime();
    rt.state.config.sidebar = false;
    rt.update(|s, _| {
        for _ in 0..7 {
            s.new_tab();
        }
    });
    rt.frame(0.0);

    let widths = (0..8)
        .map(|tab| element_rect(&rt, &format!("tab-{tab}"))[2])
        .collect::<Vec<_>>();
    for (tab, width) in widths.iter().enumerate() {
        assert!(
            (72.0..=150.01).contains(width),
            "tab-{tab} width {width} should shrink within 72..=150 pt"
        );
        assert!(
            (width - widths[0]).abs() < 1.0,
            "tab-{tab} width {width} should match the other tab widths ({widths:?})"
        );
    }
    let new_tab = element_rect(&rt, "tab-new");
    let settings = element_rect(&rt, "tab-settings");
    assert!(new_tab[0] >= element_rect(&rt, "tab-7")[0] + element_rect(&rt, "tab-7")[2]);
    assert!(new_tab[0] + new_tab[2] <= settings[0]);
    assert!(settings[0] + settings[2] <= 900.0);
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
fn capture_sends_tab_to_terminal_but_lets_settings_focus_navigation_work() {
    let mut rt = configured_runtime();
    rt.frame(0.0);

    rt.state.pane_mut().session.written.clear();
    rt.key(KeyEvent {
        key: Key::Tab,
        mods: Mods::default(),
    });
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state
            .pane()
            .session
            .written
            .iter()
            .any(|bytes| bytes == b"\t")
    );
    assert!(
        focused_element(&rt).is_none(),
        "terminal Tab must not move focus into the tab bar"
    );
    rt.key(KeyEvent {
        key: Key::Tab,
        mods: Mods {
            shift: true,
            ..Mods::default()
        },
    });
    rt.frame(2.0 / 60.0);
    assert!(
        rt.state
            .pane()
            .session
            .written
            .iter()
            .any(|bytes| bytes == b"\x1b[Z")
    );
    assert!(
        focused_element(&rt).is_none(),
        "terminal Shift+Tab must not move focus into the tab bar"
    );

    rt.key(command_key(Key::Command(',')));
    rt.frame(3.0 / 60.0);
    assert!(rt.state.settings_window.is_some());
    assert!(rt.shared_window_keys().contains(&"settings"));

    rt.with_window("settings", |settings| {
        settings.frame(3.5 / 60.0);
        settings.key(KeyEvent {
            key: Key::Tab,
            mods: Mods::default(),
        });
        settings.frame(4.0 / 60.0);
        let (_, path) = focused_element(settings).expect("Settings should own focus traversal");
        assert!(
            path.contains("settings"),
            "Settings focus landed outside the window: {path}"
        );
    })
    .expect("settings shared window");

    rt.state.pane_mut().session.written.clear();
    for (frame, (key, expected)) in [
        (Key::Left, b"\x01".as_slice()),
        (Key::Right, b"\x05".as_slice()),
        (Key::Backspace, b"\x15".as_slice()),
    ]
    .into_iter()
    .enumerate()
    {
        rt.key(command_key(key));
        rt.frame((6.0 + frame as f64) / 60.0);
        assert!(
            rt.state
                .pane()
                .session
                .written
                .iter()
                .any(|bytes| bytes.as_slice() == expected),
            "Cmd key did not write {expected:?}"
        );
    }
}

#[test]
fn smooth_scrolling_toggle_controls_momentum_scrollback() {
    for smooth in [true, false] {
        let mut rt = configured_runtime();
        let mut bytes = Vec::new();
        for line in 0..120 {
            bytes.extend_from_slice(format!("line {line:03}\r\n").as_bytes());
        }
        rt.state.pane_mut().session.feed(&bytes);
        rt.state.refresh();
        rt.state.config.smooth_scrolling = smooth;
        rt.state.scroll_accum = 0.0;
        for frame in 0..4 {
            rt.frame(frame as f64 / 60.0);
        }
        let (x, y) = rt.find("grid-0").expect("terminal grid");
        let before = rt.state.pane().session.scrolled_back();

        rt.wheel_event(
            rune::WheelEvent::new(0.0, 51.0)
                .at(x, y)
                .precise(true)
                .momentum(true),
        );
        rt.frame(5.0 / 60.0);
        let after = rt.state.pane().session.scrolled_back();
        if smooth {
            assert!(
                after > before,
                "smooth scrolling should keep momentum scrolling"
            );
        } else {
            assert_eq!(
                after, before,
                "crisp scrolling should ignore momentum coasting"
            );
        }
    }
}

#[test]
fn settings_sidebar_switches_sections() {
    let mut rt = configured_runtime();
    rt.key(command_key(Key::Command(',')));
    rt.frame(1.0 / 60.0);
    assert!(rt.shared_window_keys().contains(&"settings"));

    rt.with_window("settings", |settings| {
        settings.frame(1.5 / 60.0);
        for key in [
            "settings-nav-general",
            "settings-nav-appearance",
            "settings-nav-terminal",
            "settings-nav-shortcuts",
        ] {
            assert!(settings.find(key).is_some(), "missing sidebar row {key}");
        }

        let (x, y) = settings
            .find("settings-nav-terminal")
            .expect("terminal nav row");
        settings.pointer_down(x, y);
        settings.pointer_up(x, y);
        settings.frame(2.0 / 60.0);
        assert_eq!(settings.state.settings_section, SettingsSection::Terminal);
        assert!(settings.find("settings-row-smooth-scrolling").is_some());
        assert!(settings.find("settings-row-cursor-blink").is_some());
    })
    .expect("settings shared window");
}

#[test]
fn settings_query_filters_rows_across_sections() {
    let mut rt = configured_runtime();
    rt.key(command_key(Key::Command(',')));
    rt.frame(0.5 / 60.0);

    rt.with_window("settings", |settings| {
        settings.frame(1.0 / 60.0);
        assert!(settings.find("settings-row-config-path").is_some());

        settings.state.settings_edit.replace_text("smooth");
        settings.frame(1.5 / 60.0);
        assert!(settings.find("settings-row-smooth-scrolling").is_some());
        assert!(settings.find("settings-row-config-path").is_none());
        assert!(settings.find("settings-row-cursor-blink").is_none());

        settings
            .state
            .settings_edit
            .replace_text("definitely no such setting");
        settings.frame(2.0 / 60.0);
        assert!(settings.find("settings-no-results").is_some());
    })
    .expect("settings shared window");
}

#[test]
fn settings_native_window_opens_focuses_and_closes() {
    let mut rt = configured_runtime();
    rt.key(command_key(Key::Command(',')));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.settings_window.is_some());
    assert!(rt.shared_window_keys().contains(&"settings"));

    rt.key(command_key(Key::Command(',')));
    rt.frame(1.5 / 60.0);
    assert_eq!(
        rt.shared_window_keys()
            .iter()
            .filter(|key| **key == "settings")
            .count(),
        1,
        "⌘, focuses the existing Settings window instead of opening a duplicate"
    );

    rt.with_window("settings", |settings| {
        settings.frame(1.7 / 60.0);
        let (x, y) = settings.find("input").expect("Settings search input");
        settings.pointer_down(x, y);
        settings.pointer_up(x, y);
        settings.frame(1.8 / 60.0);
        assert!(
            focused_element(settings).is_some(),
            "clicking the search input focuses it"
        );
        settings.state.settings_edit.replace_text("smooth");
        settings.state.settings_query = String::from("smooth");
        settings.frame(2.0 / 60.0);
        settings.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        });
        settings.frame(2.5 / 60.0);
        assert!(settings.state.settings_query.is_empty());
    })
    .expect("first Escape should clear search without closing");
    assert!(
        rt.shared_window_keys().contains(&"settings"),
        "first Escape closed the Settings window"
    );

    rt.with_window("settings", |settings| {
        settings.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        });
        settings.frame(3.0 / 60.0);
    });
    assert!(
        !rt.shared_window_keys().contains(&"settings"),
        "second Escape should close the Settings window"
    );
    assert!(rt.state.settings_window.is_none());

    rt.state.pane_mut().session.written.clear();
    rt.key(KeyEvent {
        key: Key::Text(String::from("x")),
        mods: Mods::default(),
    });
    rt.frame(4.0 / 60.0);
    assert!(
        rt.state
            .pane()
            .session
            .written
            .iter()
            .any(|bytes| bytes == b"x"),
        "terminal input still works after Settings closes"
    );

    rt.key(command_key(Key::Command(',')));
    rt.frame(5.0 / 60.0);
    assert!(rt.shared_window_keys().contains(&"settings"));
    rt.with_window("settings", |settings| {
        settings.frame(5.5 / 60.0);
        settings.key(command_key(Key::Command('w')));
        settings.frame(6.0 / 60.0);
    });
    assert!(
        !rt.shared_window_keys().contains(&"settings"),
        "⌘W should close the Settings window"
    );
    assert!(rt.state.settings_window.is_none());

    rt.key(command_key(Key::Command(',')));
    rt.frame(7.0 / 60.0);
    assert!(rt.shared_window_keys().contains(&"settings"));
    assert!(
        rt.request_close_window("settings"),
        "native close request should close the Settings window"
    );
    assert!(!rt.shared_window_keys().contains(&"settings"));
    assert!(rt.state.settings_window.is_none());
}

#[test]
fn ime_preedit_and_commit_update_search() {
    let mut rt = configured_runtime();
    rt.state.search = Some(Search::default());
    rt.frame(0.0);

    rt.ime(rune::Ime::Enabled);
    rt.ime(rune::Ime::Preedit(
        String::from("´"),
        Some((2, 2)),
        Vec::new(),
    ));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.ime_preedit.as_deref(), Some("´"));
    assert!(rt.find("ime-preedit-0").is_some());

    rt.ime(rune::Ime::Commit(String::from("á")));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.ime_preedit, None);
    assert!(rt.find("ime-preedit-0").is_none());
    assert_eq!(
        rt.state.search.as_ref().map(|search| search.query.as_str()),
        Some("á")
    );
}

#[test]
fn command_c_shows_copied_toast_and_poll_clears_it() {
    let mut rt = configured_runtime();
    rt.state.pane_mut().session.feed(b"hello");
    rt.state.refresh();
    rt.state.pane_mut().selection = Some(Selection {
        anchor: (0, 0),
        head: (4, 0),
    });
    rt.frame(0.0);

    rt.key(command_c());
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.notice.as_ref().map(|(_, msg, _)| msg.as_str()),
        Some("Copied")
    );
    assert!(
        rt.find("notice-1").is_some(),
        "toast key is in the view tree"
    );

    if let Some((_, _, at)) = &mut rt.state.notice {
        *at = std::time::Instant::now() - std::time::Duration::from_secs(2);
    }
    rt.frame(2.0);
    assert_eq!(rt.state.notice, None);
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
        "tab-settings",
    ] {
        assert!(rt.find(key).is_some(), "missing sidebar chrome key {key}");
    }
    assert!(
        rt.find("tabs").is_none(),
        "top tab bar renders while sidebar is on"
    );
}

#[test]
fn command_b_toggles_sidebar_and_top_tab_bar() {
    let mut rt = configured_runtime();
    rt.frame(0.0);
    assert!(rt.find("sidebar").is_some());
    assert!(rt.find("tabs").is_none());

    rt.key(command_key(Key::Command('b')));
    rt.frame(1.0 / 60.0);
    assert!(rt.find("sidebar").is_none());
    assert!(rt.find("tabs").is_some());
    assert!(!rt.state.config.sidebar);

    rt.key(command_key(Key::Command('b')));
    rt.frame(2.0 / 60.0);
    assert!(rt.find("sidebar").is_some());
    assert!(rt.find("tabs").is_none());
    assert!(rt.state.config.sidebar);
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
    rt.frame(0.0);
    assert!(rt.find("sidebar-section-pinned").is_none());

    let (x, y) = rt.find("sidebar-tab-1").expect("second sidebar row");
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.frame(1.0 / 60.0);

    assert!(rt.state.tabs.get(&1).is_some_and(|meta| meta.pinned));
    assert!(rt.find("sidebar-section-pinned").is_some());
}

#[test]
fn command_r_renames_session_and_escape_cancels() {
    let mut rt = configured_runtime();
    rt.frame(0.0);

    rt.key(command_key(Key::Command('r')));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.renaming_group, Some(0));
    assert!(rt.find("sidebar-rename-input").is_some());

    rt.state.rename_edit.replace_text("");
    for ch in "harp-review".chars() {
        rt.key(KeyEvent {
            key: Key::Text(ch.to_string()),
            mods: Mods::default(),
        });
    }
    rt.frame(2.0 / 60.0);
    assert_eq!(rt.state.rename_edit.text, "harp-review");
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    });
    rt.frame(3.0 / 60.0);
    assert_eq!(rt.state.renaming_group, None);
    assert_eq!(rt.state.tab_display_title(0), "harp-review");
    assert!(
        rt.elements()
            .iter()
            .any(|element| element.text.as_deref() == Some("harp-review"))
    );

    rt.key(command_key(Key::Command('r')));
    rt.frame(4.0 / 60.0);
    rt.state.rename_edit.replace_text("discarded");
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    rt.frame(5.0 / 60.0);
    assert_eq!(rt.state.renaming_group, None);
    assert_eq!(rt.state.tab_display_title(0), "harp-review");
}
