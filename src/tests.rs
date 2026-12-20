use super::*;
use rune::{Key, KeyEvent, Mods};

use crate::config::{CommandIndicators, CursorShape, TabLayout};
use crate::input::{on_ime, on_key, on_key_capture};
use crate::pane_layout::{Axis, Layout};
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
    let mut rt = rune::App::new(spec)
        .on_key_capture(on_key_capture)
        .on_ime(on_ime)
        .headless_runtime((900.0, 560.0), rune::Env::new(true, 1.0));
    // Match the real window's traffic lights at x=14: 14 + 2*23 + 14.
    rt.set_titlebar_inset(74.0);
    rt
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
    for key in [
        "session-header",
        "sidebar-toggle",
        "tab-new",
        "tab-settings",
    ] {
        assert!(rt.find(key).is_some(), "missing hidden-sidebar key {key}");
    }
    let toggle = element_rect(&rt, "sidebar-toggle");
    let new_tab = element_rect(&rt, "tab-new");
    let settings = element_rect(&rt, "tab-settings");
    assert!(
        (toggle[0] - 80.0).abs() < 0.01,
        "sidebar toggle starts at x={}, not immediately right of the traffic lights",
        toggle[0]
    );
    assert!(new_tab[0] > toggle[0]);
    assert!(settings[0] + settings[2] <= 900.0);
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
    for key in [
        "session-header",
        "sidebar-toggle",
        "tab-new",
        "tab-settings",
    ] {
        assert!(
            rt.find(key).is_some(),
            "missing hidden-header control {key} with many sessions"
        );
    }
    let toggle = element_rect(&rt, "sidebar-toggle");
    let new_tab = element_rect(&rt, "tab-new");
    let settings = element_rect(&rt, "tab-settings");
    assert!(toggle[0] >= 80.0);
    assert!(new_tab[0] > toggle[0]);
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
    assert!(rt.find("tab-settings").is_some());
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
    assert!(rt.find("session-header").is_none());
    assert!(rt.find("horizontal-tab-bar").is_some());
    assert!(rt.find("tab-0").is_some());
    assert!(rt.find("tab-1").is_some());
    assert!(rt.find("tab-new").is_some());
    assert!(rt.find("tab-layout-toggle").is_none());
    assert!(rt.find("tab-settings").is_some());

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
    assert!(rt.find("session-header").is_none());
    assert!(rt.find("horizontal-tab-bar").is_some());
    assert_eq!(element_rect(&rt, "horizontal-tab-bar")[3], 52.0);
    assert_eq!(element_rect(&rt, "traffic-space")[2], 82.0);
    assert_eq!(element_rect(&rt, "card")[0], 6.0);
    assert!(element_rect(&rt, "card")[1] >= 52.0);
    let tab_rect = element_rect(&rt, "tab-0");
    assert_eq!(tab_rect[1], 52.0 - (tab_rect[1] + tab_rect[3]));
    for key in ["tab-0", "tab-1", "tab-new", "tab-settings"] {
        assert!(
            rt.find(key).is_some(),
            "missing horizontal chrome key {key}"
        );
    }
    assert!(rt.find("tab-layout-toggle").is_none());
}

#[test]
fn command_indicators_settings_segmented_control_selects_modes() {
    fn click_label(settings: &mut rune::Runtime<State>, label: &str, frame: f64) {
        let segment = settings
            .elements()
            .into_iter()
            .find(|element| element.text.as_deref() == Some(label))
            .unwrap_or_else(|| panic!("{label} segmented-control label"));
        let x = segment.rect[0] + segment.rect[2] * 0.5;
        let y = segment.rect[1] + segment.rect[3] * 0.5;
        settings.pointer_down(x, y);
        settings.pointer_up(x, y);
        settings.frame(frame);
    }

    let mut rt = configured_runtime();
    rt.key(command_key(Key::Command(',')));
    rt.frame(0.5 / 60.0);

    rt.with_window("settings", |settings| {
        settings.frame(1.0 / 60.0);
        let (x, y) = settings
            .find("settings-nav-terminal")
            .expect("terminal nav row");
        settings.pointer_down(x, y);
        settings.pointer_up(x, y);
        settings.frame(1.5 / 60.0);
        assert_eq!(settings.state.settings_section, SettingsSection::Terminal);
        assert!(settings.find("settings-row-command-indicators").is_some());
        assert_eq!(
            settings.state.config.command_indicators,
            CommandIndicators::ErrorsOnly
        );

        click_label(settings, "Always", 2.0 / 60.0);
        assert_eq!(
            settings.state.config.command_indicators,
            CommandIndicators::Always
        );
        click_label(settings, "Never", 2.5 / 60.0);
        assert_eq!(
            settings.state.config.command_indicators,
            CommandIndicators::Never
        );
        click_label(settings, "Errors only", 3.0 / 60.0);
        assert_eq!(
            settings.state.config.command_indicators,
            CommandIndicators::ErrorsOnly
        );
    })
    .expect("settings shared window");

    rt.frame(4.0 / 60.0);
    assert_eq!(
        rt.state.config.command_indicators,
        CommandIndicators::ErrorsOnly
    );
}

#[test]
fn settings_appearance_tab_layout_switches_to_horizontal() {
    let mut rt = configured_runtime();
    rt.key(command_key(Key::Command(',')));
    rt.frame(0.5 / 60.0);

    rt.with_window("settings", |settings| {
        settings.frame(1.0 / 60.0);
        let (x, y) = settings
            .find("settings-nav-appearance")
            .expect("appearance nav row");
        settings.pointer_down(x, y);
        settings.pointer_up(x, y);
        settings.frame(2.0 / 60.0);
        assert_eq!(settings.state.settings_section, SettingsSection::Appearance);
        assert!(settings.find("settings-row-tab-layout").is_some());

        let horizontal = settings
            .elements()
            .into_iter()
            .find(|element| element.text.as_deref() == Some("Horizontal"))
            .expect("horizontal segmented-control label");
        let x = horizontal.rect[0] + horizontal.rect[2] * 0.5;
        let y = horizontal.rect[1] + horizontal.rect[3] * 0.5;
        settings.pointer_down(x, y);
        settings.pointer_up(x, y);
        settings.frame(3.0 / 60.0);
        assert_eq!(settings.state.config.tab_layout, TabLayout::Horizontal);
    })
    .expect("settings shared window");

    rt.frame(4.0 / 60.0);
    assert_eq!(rt.state.config.tab_layout, TabLayout::Horizontal);
    assert!(rt.find("horizontal-tab-bar").is_some());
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
    assert_eq!(opacity, 1.0);
    assert_eq!(scale, 1.0);
    assert_eq!(
        rect, target,
        "reduced motion places the pinned row at its target immediately"
    );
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
        assert_eq!(
            menu_item(menu, "pin").title(),
            if horizontal {
                "Pin in Sidebar"
            } else {
                "Pin Tab"
            }
        );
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
    rt.state.rename_edit.replace_text("agent-review");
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
        Some(crate::program_status::ProgramState::Done),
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

fn feed_command_blocks(session: &mut crate::session::Session, commands: usize, lines: usize) {
    session.feed(b"\x1b]133;A\x07");
    for command in 0..commands {
        let mut bytes =
            format!("$ cmd{command}\r\n\x1b]133;C;cmdline_url=cmd{command}\x07").into_bytes();
        for line in 0..lines {
            bytes.extend_from_slice(format!("out-{command}-{line}\r\n").as_bytes());
        }
        bytes.extend_from_slice(b"\x1b]133;D;0\x07\x1b]133;A\x07");
        session.feed(&bytes);
    }
}

#[test]
fn jump_prompt_moves_between_command_prompts_and_copy_helpers_read_blocks() {
    let mut state = State::new();
    feed_command_blocks(&mut state.panes[0].session, 3, 40);
    state.refresh();
    let rows = state.panes[0].session.prompt_rows();
    assert!(rows.len() >= 4, "missing prompt rows: {rows:?}");
    let third = rows[2];
    let second = rows[1];

    assert!(state.jump_prompt(-1));
    assert_eq!(state.panes[0].session.viewport_top(), third);
    assert!(state.jump_prompt(-1));
    assert_eq!(state.panes[0].session.viewport_top(), second);
    assert!(state.jump_prompt(1));
    assert_eq!(state.panes[0].session.viewport_top(), third);
    assert!(state.jump_prompt(1));
    let forward = state.panes[0].session.viewport_top();
    assert!(forward > third, "forward jump did not advance: {forward}");
    assert!(state.jump_prompt(1));
    let bottom = state.panes[0].session.viewport_top();
    assert!(bottom >= forward);

    assert_eq!(state.last_command_text().as_deref(), Some("cmd2"));
    let output = state.last_command_output().unwrap();
    assert!(
        output.contains("out-2-0"),
        "missing first output line: {output:?}"
    );
    assert!(
        output.contains("out-2-39"),
        "missing last output line: {output:?}"
    );
}

#[test]
fn prompt_redraw_does_not_replace_last_output() {
    let mut state = State::new();
    feed_command_blocks(&mut state.panes[0].session, 1, 1);
    assert_eq!(state.last_command_output().as_deref(), Some("out-0-0\n"));

    state.panes[0]
        .session
        .feed(b"$\r\n\x1b]133;A\x07\x1b]133;A\x07");
    assert_eq!(state.panes[0].session.blocks().len(), 2);
    assert_eq!(state.last_command_output().as_deref(), Some("out-0-0\n"));

    state.panes[0].session.feed(b"\x1b]133;C\x07");
    assert_eq!(state.last_command_text(), None);
}

fn git_fixture(
    cwd: &str,
    branch: Option<&str>,
    worktree: Option<&str>,
) -> crate::git_status::GitStatus {
    crate::git_status::GitStatus {
        root: cwd.to_string(),
        branch: branch.map(str::to_string),
        head: String::from("a1b2c3d"),
        changed: 2,
        upstream: branch.map(|name| format!("origin/{name}")),
        divergence: Some((2, 1)),
        worktree: worktree.map(str::to_string),
    }
}

fn git_runtime(cwd: &str, status: crate::git_status::GitStatus) -> rune::Runtime<State> {
    let cwd = cwd.to_string();
    let mut rt = configured_runtime();
    rt.update(move |s, _| {
        s.pane_mut().session.seed_cwd(Some(&cwd));
        s.git.insert_fixture(&cwd, status);
        s.refresh();
    });
    settle_panes(&mut rt);
    rt
}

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

fn motion_ids(s: &State) -> Vec<u64> {
    s.panes.iter().map(|pane| pane.motion_id).collect()
}

fn slots_in_group(s: &State, group: usize) -> Vec<(u64, usize)> {
    let mut slots: Vec<(u64, usize)> = s
        .panes
        .iter()
        .filter(|pane| pane.group == group)
        .map(|pane| (pane.motion_id, pane.slot))
        .collect();
    slots.sort_by_key(|(_, slot)| *slot);
    slots
}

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
        crate::pane_layout::Direction::Left,
        crate::pane_layout::Direction::Right,
        crate::pane_layout::Direction::Up,
        crate::pane_layout::Direction::Down,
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
            crate::pane_layout::Direction::Left | crate::pane_layout::Direction::Up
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
    assert!(s.move_pane(a, c, Some(crate::pane_layout::Direction::Down)));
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
fn reorder_tab_in_sidebar_never_crosses_the_pin_section() {
    let mut s = State::new();
    s.new_tab();
    s.new_tab();
    assert_eq!(s.tab_layout(), crate::config::TabLayout::Sidebar);
    s.set_group_pinned(0, true);
    // Pinned onto unpinned and vice versa are rejected.
    assert!(!s.reorder_tab(0, 1, true));
    assert!(!s.reorder_tab(1, 0, false));
    // Within the unpinned section the reorder still works.
    assert!(s.reorder_tab(1, 2, true));
    assert_eq!(s.tab_order, vec![0, 2, 1]);
    // Horizontal layout has no sections: anything reorders.
    s.config.tab_layout = crate::config::TabLayout::Horizontal;
    assert!(s.reorder_tab(0, 2, true));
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

    let workspace = crate::workspace::Workspace::from_state(&s);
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
    // Tabs restore pinned-first in the sidebar but in raw order horizontally.
    restored.config.tab_layout = crate::config::TabLayout::Horizontal;
    assert_eq!(restored.groups(), vec![2, 0, 1]);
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
    let workspace: crate::workspace::Workspace = serde_json::from_str(json).unwrap();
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

/// Drags from one window point to another in steps past the 5pt threshold, with frames so
/// hover hints settle. Ends holding the button down at the target.
fn drag_to(rt: &mut rune::Runtime<State>, from: (f32, f32), to: (f32, f32)) {
    rt.pointer_down(from.0, from.1);
    rt.frame(1.0 / 60.0);
    for step in 1..=4 {
        let x = from.0 + (to.0 - from.0) * step as f32 / 4.0;
        let y = from.1 + (to.1 - from.1) * step as f32 / 4.0;
        rt.pointer_move(x, y);
        rt.frame(1.0 / 60.0);
    }
}

fn center(rect: [f32; 4]) -> (f32, f32) {
    (rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0)
}

fn three_tab_runtime() -> rune::Runtime<State> {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.new_tab();
        s.new_tab();
    });
    settle_panes(&mut rt);
    rt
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
    assert!(s.move_pane(ids[2], ids[0], Some(crate::pane_layout::Direction::Left)));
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

    let workspace = crate::workspace::Workspace::from_state(&s);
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
            || !matches!(rt.state.drop_hint, Some(h) if h.target == crate::ui::reorder::Item::Tab(2)),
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
            crate::git_status::GitStatus {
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
        matches!(rt.state.drop_hint, Some(hint) if hint.target == crate::ui::reorder::Item::Pane(ids[2])),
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
fn command_up_without_prompt_blocks_falls_back_to_history_top() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        for line in 0..60 {
            s.pane_mut()
                .session
                .feed(format!("line-{line}\r\n").as_bytes());
        }
        s.pane_mut().session.scroll_to(usize::MAX);
        s.refresh();
    });
    rt.key(KeyEvent {
        key: Key::Up,
        mods: Mods {
            cmd: true,
            ..Mods::default()
        },
    });
    rt.invalidate();
    rt.frame(0.0);
    assert_eq!(rt.state.panes[0].session.viewport_top(), 0);
}

#[test]
fn ipc_lists_command_blocks() {
    fn answer(state: &mut State, line: &str) -> serde_json::Value {
        serde_json::from_str(&state.answer_ipc(line)).unwrap()
    }

    let mut state = State::new();
    state.panes[0]
        .session
        .feed(b"\x1b]133;A\x1b\\$ true\r\n\x1b]133;C\x1b\\");
    state.panes[0]
        .session
        .backdate_command_start_for_scene(std::time::Duration::from_millis(2_500));
    state.panes[0].session.feed(b"\x1b]133;D;0\x1b\\");
    let response = answer(&mut state, r#"{"cmd":"blocks","args":{}}"#);
    assert_eq!(response["ok"], true);
    assert_eq!(response["data"]["blocks"][0]["exit"], 0);
    assert!(
        response["data"]["blocks"][0]["elapsed_ms"]
            .as_u64()
            .unwrap()
            >= 2_500
    );
    let id = response["data"]["blocks"][0]["id"].as_u64().unwrap();
    let response = answer(
        &mut state,
        &format!(r#"{{"cmd":"block","args":{{"id":{id}}}}}"#),
    );
    assert_eq!(response["ok"], true);
    assert!(response["data"]["text"].is_string());
}

#[test]
fn ipc_block_output_errors_after_the_block_expires() {
    fn answer(state: &mut State, line: &str) -> serde_json::Value {
        serde_json::from_str(&state.answer_ipc(line)).unwrap()
    }

    let mut state = State::new();
    state.panes[0]
        .session
        .feed(b"\x1b]133;A\x1b\\$ echo hi\r\n\x1b]133;C\x1b\\hi\r\n\x1b]133;D;0\x1b\\");
    let response = answer(&mut state, r#"{"cmd":"blocks","args":{}}"#);
    assert_eq!(response["ok"], true);
    let id = response["data"]["blocks"][0]["id"].as_u64().unwrap();
    let response = answer(
        &mut state,
        &format!(r#"{{"cmd":"block","args":{{"id":{id}}}}}"#),
    );
    assert_eq!(response["ok"], true);
    assert_eq!(response["data"]["text"].as_str().unwrap(), "hi\n");

    state.panes[0].session.apply_scrollback(None, Some(20));
    for round in 0..200 {
        let mut bytes = Vec::new();
        for n in 0..50 {
            bytes.extend_from_slice(format!("expiry filler {round}-{n}\r\n").as_bytes());
        }
        state.panes[0].session.feed(&bytes);
        if state.panes[0].session.block(id as usize).is_none() {
            break;
        }
    }

    let response = answer(&mut state, r#"{"cmd":"blocks","args":{}}"#);
    assert_eq!(response["ok"], true);
    assert!(
        !response["data"]["blocks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|block| block["id"].as_u64() == Some(id)),
        "the expired block is gone from blocks"
    );
    let response = answer(
        &mut state,
        &format!(r#"{{"cmd":"block","args":{{"id":{id}}}}}"#),
    );
    assert_eq!(response["ok"], false, "reading an expired id errors");
}

#[test]
fn resume_runs_only_a_trusted_program() {
    use crate::resume::ResumeRecord;

    let mut state = State::new();
    state.panes[0].session.set_resume(Some(ResumeRecord {
        argv: vec![String::from("nvim")],
        cwd: Some(String::from("/definitely/not/here")),
        pid: 7,
        time: 1000,
    }));
    assert!(state.resume_pane(0).is_err(), "untrusted");
    state.config.resume_trust.push(String::from("nvim"));
    assert!(state.resume_pane(0).is_err(), "missing working directory");
    state.panes[0].session.set_resume(Some(ResumeRecord {
        argv: vec![String::from("nvim")],
        cwd: None,
        pid: 7,
        time: 1000,
    }));
    let resumed = state.resume_pane(0).unwrap();
    assert_eq!(resumed, 1);
    assert_eq!(state.panes.len(), 2);
    assert_ne!(state.panes[1].group, state.panes[0].group);
}

#[test]
fn ipc_commands_drive_panes() {
    fn answer(state: &mut State, line: &str) -> serde_json::Value {
        serde_json::from_str(&state.answer_ipc(line)).unwrap()
    }

    let mut state = State::new();
    let response = answer(&mut state, r#"{"cmd":"split","args":{}}"#);
    assert_eq!(response["ok"], true);
    assert_eq!(state.panes.len(), 2);
    assert_eq!(state.active, 1);

    answer(
        &mut state,
        r#"{"cmd":"resize","args":{"pane":1,"delta":0.5}}"#,
    );
    assert_eq!(state.panes[1].weight, 1.5);

    let response = answer(&mut state, r#"{"cmd":"zoom","args":{"pane":1}}"#);
    assert_eq!(response["data"]["zoomed"], true);
    assert_eq!(state.zoomed, Some(1));

    let response = answer(&mut state, r#"{"cmd":"capture","args":{"pane":0}}"#);
    assert_eq!(response["ok"], true);
    assert!(response["data"]["text"].is_string());

    let response = answer(&mut state, r#"{"cmd":"focus","args":{"pane":0}}"#);
    assert_eq!(response["ok"], true);
    assert_eq!(state.active, 0);
    assert_eq!(state.zoomed, None);

    let response = answer(
        &mut state,
        r#"{"cmd":"close","args":{"pane":1,"force":true}}"#,
    );
    assert_eq!(response["ok"], true);
    assert_eq!(state.panes.len(), 1);

    let response = answer(&mut state, r#"{"cmd":"nope","args":{}}"#);
    assert_eq!(response["ok"], false);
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

fn pane_mods(shift: bool, ctrl: bool, alt: bool) -> Mods {
    Mods {
        cmd: true,
        logo: true,
        shift,
        ctrl,
        alt,
    }
}

fn settle_panes(rt: &mut rune::Runtime<State>) {
    rt.invalidate();
    for _ in 0..45 {
        rt.frame(1.0 / 60.0);
    }
}

fn press_pane_key(rt: &mut rune::Runtime<State>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    settle_panes(rt);
}

fn nested_pane_runtime() -> rune::Runtime<State> {
    let mut rt = configured_runtime();
    press_pane_key(&mut rt, Key::Command('d'), pane_mods(false, false, false));
    press_pane_key(
        &mut rt,
        Key::Text(String::from("D")),
        pane_mods(true, false, false),
    );
    rt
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

fn card_rects_by_x(rt: &rune::Runtime<State>, count: usize) -> Vec<[f32; 4]> {
    let mut rects: Vec<_> = (0..count)
        .map(|id| element_rect(rt, &format!("pane-card-{id}")))
        .collect();
    rects.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    rects
}

fn assert_even_geometry(rects: &[[f32; 4]], axis: usize) {
    let first = rects[0][axis];
    for rect in rects {
        assert!(
            (rect[axis] - first).abs() < 0.1,
            "cards do not have equal extents along axis {axis}: {rects:?}"
        );
    }
    for pair in rects.windows(2) {
        let gap = if axis == 2 {
            pair[1][0] - (pair[0][0] + pair[0][2])
        } else {
            pair[1][1] - (pair[0][1] + pair[0][3])
        };
        assert!((gap - 6.0).abs() < 0.1, "gap is not 6 pt: {rects:?}");
    }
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
fn command_option_arrows_focus_directionally_without_wrapping_or_shell_input() {
    let mut rt = nested_pane_runtime();
    fn set_focus_rects(s: &mut State, active: usize) {
        s.panes[0].grid = [0.0, 0.0, 200.0, 200.0];
        s.panes[1].grid = [213.0, 0.0, 200.0, 100.0];
        s.panes[2].grid = [213.0, 113.0, 200.0, 87.0];
        s.active = active;
    }
    let alt = pane_mods(false, false, true);
    let written_before: usize = rt
        .state
        .panes
        .iter()
        .map(|pane| pane.session.written.len())
        .sum();
    let tap = |rt: &mut rune::Runtime<State>, active, key: Key| {
        rt.update(|s, _| set_focus_rects(s, active));
        rt.key(KeyEvent { key, mods: alt });
        rt.frame(0.0);
    };

    tap(&mut rt, 2, Key::Up);
    assert_eq!(rt.state.active, 1, "up moves to the overlapping upper pane");
    tap(&mut rt, 1, Key::Down);
    assert_eq!(rt.state.active, 2);
    tap(&mut rt, 2, Key::Left);
    assert_eq!(rt.state.active, 0);
    tap(&mut rt, 0, Key::Right);
    assert_eq!(rt.state.active, 1);

    tap(&mut rt, 1, Key::Right);
    assert_eq!(rt.state.active, 1, "no wrap at the right edge");
    tap(&mut rt, 1, Key::Up);
    assert_eq!(rt.state.active, 1, "no wrap at the top edge");
    tap(&mut rt, 2, Key::Down);
    assert_eq!(rt.state.active, 2, "no wrap at the bottom edge");
    tap(&mut rt, 0, Key::Left);
    assert_eq!(rt.state.active, 0, "no wrap at the left edge");
    let written_after: usize = rt
        .state
        .panes
        .iter()
        .map(|pane| pane.session.written.len())
        .sum();
    assert_eq!(
        written_after, written_before,
        "focus shortcuts did not reach the shell"
    );
}

#[test]
fn command_control_arrows_resize_columns_and_rows() {
    let mut rt = nested_pane_runtime();
    let ctrl = pane_mods(false, true, false);
    rt.update(|s, _| s.focus(0));
    settle_panes(&mut rt);
    let before_left = element_rect(&rt, "grid-0")[2];
    let before_right = element_rect(&rt, "grid-1")[2];
    press_pane_key(&mut rt, Key::Right, ctrl);
    let after_left = element_rect(&rt, "grid-0")[2];
    let after_right = element_rect(&rt, "grid-1")[2];
    assert!(
        after_left > before_left,
        "left grows: {before_left} -> {after_left}"
    );
    assert!(after_right < before_right, "right shrinks");

    rt.update(|s, _| s.focus(1));
    settle_panes(&mut rt);
    let before_top = element_rect(&rt, "grid-1")[3];
    let before_bottom = element_rect(&rt, "grid-2")[3];
    press_pane_key(&mut rt, Key::Down, ctrl);
    assert!(
        element_rect(&rt, "grid-1")[3] > before_top,
        "top grows downward"
    );
    assert!(
        element_rect(&rt, "grid-2")[3] < before_bottom,
        "bottom shrinks"
    );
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
    let json = serde_json::to_string(&crate::workspace::Workspace::from_state(&state)).unwrap();
    let saved: crate::workspace::Workspace = serde_json::from_str(&json).unwrap();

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
    let tab = crate::workspace::SavedTab {
        id: 0,
        pinned: false,
        layout: saved_layout(2),
        panes: [1.0, 2.0, 1.0]
            .iter()
            .map(|weight| crate::workspace::SavedPane {
                cwd: None,
                weight: *weight,
                resume: None,
                session_id: None,
            })
            .collect(),
    };
    let mut state = State::new();
    state.restore_workspace(crate::workspace::Workspace {
        tabs: vec![tab],
        active_pane: 0,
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
    let mut saved = crate::workspace::Workspace::from_state(&legacy);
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

#[test]
fn alt_screen_tui_background_extends_to_card_surface() {
    let mut rt = configured_runtime();
    rt.frame(0.0);
    rt.frame(0.0);
    rt.update(|s, _| {
        let cols = s.pane().session.cols;
        let rows = s.pane().session.rows;
        let bytes = format!(
            "\x1b[?1049h\x1b[48;2;0;0;0m\x1b[1;1H \x1b[1;{cols}H \x1b[{rows};1H \x1b[{rows};{cols}H "
        );
        let bytes = bytes.into_bytes();
        s.pane_mut().session.feed(&bytes);
        s.refresh();
    });
    rt.frame(0.0);
    let default_bg = rt.state.pane().screen.default_bg;
    assert_eq!(
        crate::ui::terminal::tui_surface_bg(rt.state.pane(), default_bg),
        Some([0, 0, 0]),
        "black alternate-screen corners should become the card surface"
    );

    rt.update(|s, _| {
        s.pane_mut().session.feed(b"\x1b[?1049l");
        s.refresh();
    });
    rt.frame(0.0);
    let default_bg = rt.state.pane().screen.default_bg;
    assert_eq!(
        crate::ui::terminal::tui_surface_bg(rt.state.pane(), default_bg),
        None,
        "leaving the alternate screen should restore the themed card surface"
    );
}

#[test]
fn osc11_background_adapts_terminal_card_surface() {
    let mut rt = configured_runtime();
    rt.frame(0.0);
    rt.update(|s, _| {
        let (fg, bg, cursor, ansi) = crate::theme::terminal_theme_bytes(true);
        s.pane_mut().session.apply_theme(true, fg, bg, cursor, ansi);
        s.refresh();
    });
    let themed_default = rt.state.pane().screen.default_bg;
    assert_eq!(themed_default, [35, 35, 40]);
    rt.update(|s, _| {
        s.pane_mut().session.feed(b"\x1b]11;rgb:12/34/56\x07");
        s.refresh();
    });
    assert_eq!(rt.state.pane().screen.default_bg, [18, 52, 86]);
    assert_eq!(
        crate::ui::terminal::tui_surface_bg(rt.state.pane(), themed_default),
        Some([18, 52, 86]),
        "OSC 11 should replace the themed terminal card surface"
    );
}

// ---------------------------------------------------------------------------
// Phase 3: plugins UI

fn text_key(text: &str) -> KeyEvent {
    KeyEvent {
        key: Key::Text(text.to_string()),
        mods: Mods::default(),
    }
}

fn bare_key(key: Key) -> KeyEvent {
    KeyEvent {
        key,
        mods: Mods::default(),
    }
}

fn command_shift_p() -> KeyEvent {
    KeyEvent {
        key: Key::Text(String::from("p")),
        mods: Mods {
            cmd: true,
            shift: true,
            logo: true,
            ..Mods::default()
        },
    }
}

#[test]
fn command_shift_p_opens_palette_and_enter_runs_plugin_command() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        crate::load_demo_plugins(s);
    });
    rt.frame(0.0);
    assert!(rt.find("command-palette").is_none());

    rt.key(command_shift_p());
    rt.frame(1.0 / 60.0);
    assert!(
        rt.find("command-palette").is_some(),
        "palette overlay renders"
    );
    assert_eq!(
        rt.state.palette.as_ref().map(|p| p.query.as_str()),
        Some("")
    );

    // Typing filters the entries down to the plugin command.
    for key in [
        text_key("h"),
        text_key("e"),
        text_key("l"),
        text_key("l"),
        text_key("o"),
    ] {
        rt.key(key);
    }
    rt.frame(2.0 / 60.0);
    assert_eq!(
        rt.state.palette.as_ref().map(|p| p.query.as_str()),
        Some("hello")
    );
    let entries = crate::input::palette_entries(&rt.state);
    assert_eq!(entries.len(), 1, "only Insert Hello survives the filter");

    rt.key(bare_key(Key::Enter));
    rt.frame(3.0 / 60.0);
    assert!(rt.state.palette.is_none(), "palette closes after Enter");
    assert!(
        rt.state
            .pane()
            .session
            .written
            .iter()
            .any(|bytes| bytes == b"hello-from-plugin\n"),
        "the Lua command wrote to the pty: {:?}",
        rt.state.pane().session.written
    );
}

#[test]
fn palette_escape_closes_without_running() {
    let mut rt = configured_runtime();
    rt.update(|s, _| crate::load_demo_plugins(s));
    rt.key(command_shift_p());
    rt.frame(0.0);
    assert!(rt.find("command-palette").is_some());
    rt.key(bare_key(Key::Escape));
    rt.frame(1.0 / 60.0);
    assert!(rt.find("command-palette").is_none());
    assert!(rt.state.palette.is_none());
}

fn open_list_modal(rt: &mut rune::Runtime<State>) {
    rt.update(|s, tx| {
        let _ = s.plugins.load_inline(
            "modal-demo",
            r#"
            kern.commands.register({ id = "m.open", title = "Open Modal", run = function()
                kern.ui.open_modal({
                    id = "m1", kind = "list", title = "Pick one",
                    items = { "alpha", "beta" },
                    on_select = function(e) kern.log.info("picked:" .. tostring(e.item)) end,
                    on_cancel = function() kern.log.info("cancelled") end,
                })
            end })
            "#,
            &[],
        );
        s.refresh_plugin_snapshot();
        s.plugins.run_command("m.open", None);
        let effects = s.plugins.take_effects();
        s.apply_plugin_effects(effects, tx);
    });
}

#[test]
fn plugin_list_modal_renders_and_enter_selects() {
    let mut rt = configured_runtime();
    open_list_modal(&mut rt);
    rt.frame(0.0);
    assert!(rt.state.plugin_modal.is_some());
    assert!(rt.find("plugin-modal").is_some(), "modal overlay renders");
    assert!(rt.find("plugin-modal-item-0").is_some());
    assert!(rt.find("plugin-modal-item-1").is_some());

    // Down moves the highlight, Enter picks "beta".
    rt.key(bare_key(Key::Down));
    rt.key(bare_key(Key::Enter));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.plugin_modal.is_none(), "modal closes on select");
    let logs = rt.state.plugins.logs("modal-demo");
    assert!(
        logs.iter().any(|entry| entry.message == "picked:beta"),
        "lua on_select fired with beta: {logs:?}"
    );
}

#[test]
fn plugin_list_modal_click_selects_item() {
    let mut rt = configured_runtime();
    open_list_modal(&mut rt);
    rt.frame(0.0);
    let (x, y) = rt.find("plugin-modal-item-0").expect("first item row");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    let logs = rt.state.plugins.logs("modal-demo");
    assert!(
        logs.iter().any(|entry| entry.message == "picked:alpha"),
        "clicking the row fires on_select: {logs:?}"
    );
}

#[test]
fn plugin_input_modal_submits_typed_text() {
    let mut rt = configured_runtime();
    rt.update(|s, tx| {
        let _ = s.plugins.load_inline(
            "input-demo",
            r#"
            kern.commands.register({ id = "i.open", title = "Open Input", run = function()
                kern.ui.open_modal({
                    id = "i1", kind = "input", title = "Name",
                    placeholder = "type here",
                    on_submit = function(e) kern.log.info("submitted:" .. tostring(e.text)) end,
                })
            end })
            "#,
            &[],
        );
        s.refresh_plugin_snapshot();
        s.plugins.run_command("i.open", None);
        let effects = s.plugins.take_effects();
        s.apply_plugin_effects(effects, tx);
    });
    rt.frame(0.0);
    assert!(rt.find("plugin-modal").is_some());

    for key in [text_key("h"), text_key("i")] {
        rt.key(key);
    }
    rt.key(bare_key(Key::Enter));
    rt.frame(1.0 / 60.0);
    let logs = rt.state.plugins.logs("input-demo");
    assert!(
        logs.iter().any(|entry| entry.message == "submitted:hi"),
        "lua on_submit received the typed text: {logs:?}"
    );
}

#[test]
fn plugin_badges_render_in_header_and_sidebar() {
    let mut rt = configured_runtime();
    rt.update(|s, _| crate::load_demo_plugins(s));
    rt.frame(0.0);
    assert!(
        rt.find("header-badge-demo-badge").is_some(),
        "header badge pill renders"
    );
    assert!(
        rt.find("sidebar-badge-0-demo-sb").is_some(),
        "sidebar badge pill renders"
    );
}

#[test]
fn settings_plugins_page_renders_plugins_permissions_and_logs() {
    let mut rt = configured_runtime();
    rt.update(|s, _| crate::load_demo_plugins(s));
    rt.key(command_key(Key::Command(',')));
    rt.frame(0.5 / 60.0);

    rt.with_window("settings", |settings| {
        settings.frame(1.0 / 60.0);
        let (x, y) = settings
            .find("settings-nav-plugins")
            .expect("plugins nav row");
        settings.pointer_down(x, y);
        settings.pointer_up(x, y);
        settings.frame(2.0 / 60.0);
        assert_eq!(settings.state.settings_section, SettingsSection::Plugins);

        for key in [
            "plugins-git-input",
            "plugins-controls-enabled",
            "plugins-controls-hot-reload",
            "plugin-demo-header",
            "plugin-perm-demo-pty.write",
        ] {
            assert!(settings.find(key).is_some(), "missing element {key}");
        }

        // The toggle row renders; expanding the section shows the demo plugin's entries.
        // (The row sits below the fold of the small settings window, so expansion is
        // driven through the same state the row's on_press writes.)
        assert!(settings.find("plugin-demo-logs-toggle").is_some());
        settings.update(|s, _| {
            s.plugin_expanded_logs.insert(String::from("demo"));
        });
        settings.frame(3.0 / 60.0);
        assert!(settings.find("plugin-demo-logs").is_some());
        let has_entry = settings.elements().into_iter().any(|element| {
            element
                .text
                .as_deref()
                .is_some_and(|t| t.contains("demo plugin ready"))
        });
        assert!(has_entry, "log entries render in the expanded section");
    })
    .expect("settings shared window");
}

#[test]
fn settings_plugins_empty_state_shows_plugins_path() {
    let mut rt = configured_runtime();
    rt.key(command_key(Key::Command(',')));
    rt.frame(0.5 / 60.0);
    rt.with_window("settings", |settings| {
        settings.update(|s, _| {
            s.settings_section = SettingsSection::Plugins;
        });
        settings.frame(1.0 / 60.0);
        assert!(settings.find("plugins-empty-state").is_some());
    })
    .expect("settings shared window");
}

fn split_and_settle(rt: &mut rune::Runtime<State>) {
    rt.update(|s, _| s.split());
    settle_panes(rt);
}

fn assert_stacked_tab_icons(rt: &mut rune::Runtime<State>, slot: &str, row_key: &str) {
    settle_panes(rt);
    assert!(has_key(rt, slot), "front icon is present for one pane");
    assert!(!has_key(rt, &format!("{slot}-back-1")));
    let front_path = rt
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(slot))
        .expect("single-pane front icon")
        .path;

    rt.update(|s, _| s.split());
    rt.frame(1.0 / 60.0);
    let fronts: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|element| element.key.as_deref() == Some(slot))
        .collect();
    assert_eq!(
        fronts.len(),
        1,
        "splitting must not remount the front badge: {fronts:?}"
    );
    assert!(!fronts[0].exiting);
    assert_eq!(
        fronts[0].path, front_path,
        "the front badge stays at the same tree position as backplates appear"
    );
    settle_panes(rt);
    assert!(has_key(rt, &format!("{slot}-back-1")));
    assert!(!has_key(rt, &format!("{slot}-back-2")));

    split_and_settle(rt);
    assert!(has_key(rt, &format!("{slot}-back-1")));
    assert!(has_key(rt, &format!("{slot}-back-2")));

    split_and_settle(rt);
    assert!(has_key(rt, &format!("{slot}-back-1")));
    assert!(has_key(rt, &format!("{slot}-back-2")));
    assert!(has_key(rt, slot), "the front badge keeps its stable key");

    let row = element_rect(rt, row_key);
    let row_element = rt
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(row_key))
        .expect("tab row element");
    assert!(
        row_element
            .label
            .as_deref()
            .is_some_and(|label| label.contains("4 panes")),
        "pane count remains accessible: {:?}",
        row_element.label
    );
    assert!(
        rt.elements().iter().all(|element| {
            !element
                .text
                .as_deref()
                .is_some_and(|text| text.contains("(4)"))
        }),
        "the visual tab title does not use a parenthesized pane count"
    );

    let stack = element_rect(rt, &format!("{slot}-stack"));
    assert!(
        (stack[2] - 26.0).abs() < 0.1 || (stack[2] - 28.0).abs() < 0.1,
        "two 5 pt backplate offsets reserve stack width: {stack:?}"
    );
    let expected_title = rt.state.tab_display_title(0);
    let title = rt
        .elements()
        .into_iter()
        .find(|element| {
            element.text.as_deref() == Some(expected_title.as_str())
                && element.rect[0] < row[0] + row[2]
                && element.rect[0] + element.rect[2] > row[0]
                && element.rect[1] < row[1] + row[3]
                && element.rect[1] + element.rect[3] > row[1]
        })
        .unwrap_or_else(|| {
            let near: Vec<_> = rt
                .elements()
                .into_iter()
                .filter(|element| {
                    element.rect[0] < row[0] + row[2]
                        && element.rect[0] + element.rect[2] > row[0]
                        && element.rect[1] < row[1] + row[3]
                        && element.rect[1] + element.rect[3] > row[1]
                })
                .map(|element| {
                    format!(
                        "key={:?} text={:?} rect={:?}",
                        element.key, element.text, element.rect
                    )
                })
                .collect();
            panic!("visible shell tab title; row {row:?}; near {near:#?}")
        });
    assert!(
        title.rect[0] >= stack[0] + stack[2] + 5.0,
        "title overlaps the stacked icon: stack {stack:?}, title {:?}",
        title.rect
    );

    rt.update(|s, _| {
        let active = s.active;
        s.panes[active]
            .session
            .set_foreground_command_for_test(Some("nvim"));
    });
    settle_panes(rt);
    assert!(
        has_key(rt, &format!("{slot}-glyph-neovim")),
        "the front badge follows the focused pane"
    );
    rt.update(|s, _| s.focus(0));
    settle_panes(rt);
    assert!(
        has_key(rt, &format!("{slot}-glyph-shell")),
        "the front badge changes when focus moves back to the shell pane"
    );

    while rt.state.panes.len() > 1 {
        rt.update(|s, _| s.close_pane());
        settle_panes(rt);
    }
    assert!(has_key(rt, slot));
    assert!(!has_key(rt, &format!("{slot}-back-1")));
    assert!(!has_key(rt, &format!("{slot}-back-2")));
}

#[test]
fn stacked_tab_icons_track_counts_and_focus_in_both_tab_modes() {
    let mut sidebar_rt = configured_runtime();
    assert_stacked_tab_icons(&mut sidebar_rt, "sidebar-app-icon-0", "sidebar-tab-0");

    let mut horizontal_rt = configured_runtime();
    horizontal_rt.update(|s, _| {
        s.config.tab_layout = TabLayout::Horizontal;
        s.scene_tab_layout = None;
    });
    settle_panes(&mut horizontal_rt);
    assert!(horizontal_rt.find("horizontal-tab-bar").is_some());
    assert_stacked_tab_icons(&mut horizontal_rt, "tab-app-icon-0", "tab-0");
}

#[test]
fn app_icon_transitions_animate_on_tab_switch_and_poll_change() {
    let mut rt = configured_runtime();
    rt.update(|s, tx| {
        s.config.sidebar = true;
        s.pane_mut().title = String::from("kern-terminal");
        s.pane_mut().session.title = String::from("kern-terminal");
        s.new_tab();
        s.pane_mut().title = String::from("claude");
        s.pane_mut().session.title = String::from("claude");
        s.select_group(0);
        tx.settle();
    });
    // Settle past the initial frame so transitions are armed.
    rt.frame(0.0);
    rt.frame(0.1);

    let element = |rt: &rune::Runtime<State>, key: &str| {
        rt.elements()
            .into_iter()
            .find(|el| el.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing element {key}"))
    };

    // 1) Switching tabs animates the session-header icon smoothly mid-flight.
    rt.update(|s, tx| {
        s.select_group(1);
        tx.animated();
    });
    rt.frame(0.15);
    let mid_header = element(&rt, "header-app-icon-glyph-claude");
    assert!(
        mid_header.opacity > 0.0 && mid_header.opacity < 0.98,
        "header icon should crossfade mid-flight, got opacity={}",
        mid_header.opacity
    );
    assert!(
        mid_header.scale < 0.99,
        "header icon should scale in mid-flight, got scale={}",
        mid_header.scale
    );
    // Advance until settled.
    for step in 1..=30 {
        rt.frame(0.15 + step as f64 / 60.0);
    }
    let settled_header = element(&rt, "header-app-icon-glyph-claude");
    assert!(settled_header.opacity > 0.99 && settled_header.scale > 0.99);

    // 2) A process/title change detected inside poll() also animates BOTH sidebar and header icons.
    rt.update(|s, tx| {
        s.pane_mut().session.title = String::from("opencode");
        tx.live_only();
    });
    rt.frame(1.0 / 60.0);
    rt.frame(0.05);
    let mid_sidebar = element(&rt, "sidebar-app-icon-1-glyph-opencode");
    let mid_header_poll = element(&rt, "header-app-icon-glyph-opencode");
    assert!(
        mid_sidebar.opacity > 0.0 && mid_sidebar.opacity < 0.98,
        "sidebar icon should animate on poll() change, got opacity={}",
        mid_sidebar.opacity
    );
    assert!(
        mid_header_poll.opacity > 0.0 && mid_header_poll.opacity < 0.98,
        "header icon should animate on poll() change, got opacity={}",
        mid_header_poll.opacity
    );
}

fn command_visual_runtime() -> rune::Runtime<State> {
    let mut state = State::new();
    {
        let session = &mut state.pane_mut().session;
        session.feed(
            b"\x1b]133;A\x07$ ls src\r\n\x1b]133;C;cmdline_url=ls%20src\x07main.rs ui.rs\r\n\x1b]133;D;0\x07\x1b]133;A\x07",
        );
        session.feed(
            b"$ cargo check\r\n\x1b]133;C;cmdline_url=cargo%20check\x07error[E0308]: mismatched types\r\n\x1b]133;D;1\x07\x1b]133;A\x07",
        );
        session.feed(b"$ cargo test\r\n\x1b]133;C;cmdline_url=cargo%20test\x07");
        session.backdate_command_start_for_scene(std::time::Duration::from_millis(12_400));
        session.feed(
            b"running 168 tests\r\ntest result: ok. 168 passed\r\n\x1b]133;D;0\x07\x1b]133;A\x07$ ",
        );
    }
    state.refresh();
    let mut rt = rune::Runtime::new(state, view, (900.0, 560.0), rune::Env::new(true, 1.0));
    rt.on_key = Some(on_key);
    rt.frame(0.0);
    rt
}

fn has_key(rt: &rune::Runtime<State>, key: &str) -> bool {
    rt.elements()
        .iter()
        .any(|element| element.key.as_deref() == Some(key) && !element.exiting)
}

fn menu_item<'a>(menu: &'a rune::PopupMenu, id: &str) -> &'a rune::PopupItem {
    menu.entries()
        .iter()
        .find_map(|entry| match entry {
            rune::PopupEntry::Item(item) if item.id() == id => Some(item),
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing menu item {id}"))
}

#[test]
fn finished_commands_show_marks_and_duration_but_idle_prompt_does_not() {
    fn has_duration(rt: &rune::Runtime<State>) -> bool {
        rt.elements().iter().any(|element| {
            element.key.as_deref() == Some("cmd-duration-0-3")
                && element.text.as_deref() == Some("12.4s")
        })
    }

    let mut rt = command_visual_runtime();
    assert!(
        !has_key(&rt, "cmd-success-0-1"),
        "errors-only hides success"
    );
    assert!(has_key(&rt, "cmd-error-0-2"));
    assert!(
        !has_key(&rt, "cmd-success-0-3"),
        "errors-only hides success"
    );
    assert!(has_duration(&rt), "duration remains in errors-only mode");

    rt.update(|s, _| {
        s.update_config(|config| config.command_indicators = CommandIndicators::Always)
    });
    rt.frame(1.0 / 60.0);
    assert!(has_key(&rt, "cmd-success-0-1"));
    assert!(has_key(&rt, "cmd-error-0-2"));
    assert!(has_key(&rt, "cmd-success-0-3"));
    assert!(has_duration(&rt), "duration remains in always mode");
    assert!(
        !has_key(&rt, "cmd-success-0-4"),
        "the unstarted prompt has no mark"
    );

    rt.update(|s, _| {
        s.update_config(|config| config.command_indicators = CommandIndicators::Never)
    });
    rt.frame(2.0 / 60.0);
    assert!(!has_key(&rt, "cmd-success-0-1"));
    assert!(!has_key(&rt, "cmd-error-0-2"));
    assert!(!has_key(&rt, "cmd-success-0-3"));
    assert!(has_duration(&rt), "duration remains in never mode");
}

#[test]
fn command_marks_are_suppressed_on_alt_screen_and_mouse_tracking() {
    for sequence in [b"\x1b[?1049h".as_slice(), b"\x1b[?1000h".as_slice()] {
        let mut rt = command_visual_runtime();
        rt.update(|s, _| {
            s.pane_mut().session.feed(sequence);
            s.pane_mut().session.flush_events_for_test();
            s.refresh();
        });
        for step in 1..=20 {
            rt.frame(step as f64 / 60.0);
        }
        assert!(
            rt.elements().iter().all(|element| !element
                .key
                .as_deref()
                .is_some_and(|key| key.starts_with("cmd-"))),
            "command chrome hidden for {sequence:?}"
        );
    }
}

#[test]
fn hovering_prompt_reveals_actions_and_copy_command_uses_the_menu() {
    let clip = rune::clipboard::memory();
    let mut rt = command_visual_runtime();
    rt.use_clipboard(&clip);
    let (x, y) = rt.find("row-0-0").expect("first prompt row");
    rt.pointer_move(x, y);
    rt.frame(0.0);
    assert_eq!(rt.state.pane().hovered_prompt, Some(1));
    let (x, y) = rt.find("cmd-actions-0-1").expect("hover command actions");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    let menu = rt.popup_menu().expect("command menu");
    assert!(menu_item(menu, "copy-command").is_enabled());
    assert!(menu_item(menu, "copy-output").is_enabled());
    assert!(menu_item(menu, "run-again").is_enabled());
    rt.resolve_popup(Some("copy-command")).unwrap();
    rt.frame(0.0);
    assert_eq!(clip.text().as_deref().map(String::as_str), Some("ls src"));

    rt.pointer_move(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(2.0 / 60.0);
    rt.resolve_popup(Some("copy-output")).unwrap();
    rt.frame(3.0 / 60.0);
    assert_eq!(
        clip.text().as_deref().map(String::as_str),
        Some(
            "main.rs ui.rs
"
        )
    );

    rt.pointer_move(5.0, 5.0);
    for step in 4..=24 {
        rt.frame(step as f64 / 60.0);
    }
    assert_eq!(rt.state.pane().hovered_prompt, None);
    assert!(!has_key(&rt, "cmd-actions-0-1"));
}

#[test]
fn command_actions_do_not_cover_a_long_filled_prompt() {
    let mut state = State::new();
    let prompt = format!("$ {}", "x".repeat(76));
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"\x1b]133;A\x07");
    bytes.extend_from_slice(prompt.as_bytes());
    bytes.extend_from_slice(b"\r\n\x1b]133;C\x07done\r\n\x1b]133;D;0\x07\x1b]133;A\x07$ ");
    state.pane_mut().session.feed(&bytes);
    state.refresh();
    let mut rt = rune::Runtime::new(state, view, (900.0, 560.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);

    let (x, y) = rt.find("row-0-0").expect("filled prompt row");
    rt.pointer_move(x, y);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.pane().hovered_prompt, Some(1));
    assert!(
        !has_key(&rt, "cmd-actions-0-1"),
        "the actions button is omitted instead of covering prompt text"
    );
}

#[test]
fn secondary_press_in_output_targets_that_command_menu() {
    let mut rt = command_visual_runtime();
    let (x, y) = rt.find("row-0-1").expect("first output row");
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.frame(0.0);
    let menu = rt.popup_menu().expect("context command menu");
    assert_eq!(menu_item(menu, "copy-command").title(), "Copy Command");
    assert!(menu_item(menu, "run-again").is_enabled());
}

fn feed_multiline_command(s: &mut State) {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"\x1b]133;A\x07$ long\r\n\x1b]133;C;cmdline_url=long\x07");
    for n in 0..45 {
        bytes.extend_from_slice(format!("line-{n:02}\r\n").as_bytes());
    }
    bytes.extend_from_slice(b"\x1b]133;D;0\x07\x1b]133;A\x07$ ");
    s.pane_mut().session.feed(&bytes);
    s.refresh();
}

fn open_last_menu(rt: &mut rune::Runtime<State>) {
    rt.update(|s, tx| s.open_last_command_menu(tx));
    rt.frame(0.0);
    assert!(rt.popup_menu().is_some(), "last command menu opens");
}

#[test]
fn select_output_covers_scrollback_and_copy_or_click_clears_it() {
    let clip = rune::clipboard::memory();
    let mut state = State::new();
    feed_multiline_command(&mut state);
    let mut rt = rune::Runtime::new(state, view, (900.0, 560.0), rune::Env::new(true, 1.0));
    rt.on_key = Some(on_key);
    rt.use_clipboard(&clip);
    rt.frame(0.0);

    open_last_menu(&mut rt);
    rt.resolve_popup(Some("copy-output")).unwrap();
    rt.frame(0.0);
    let copied = clip
        .text()
        .as_deref()
        .map(String::as_str)
        .unwrap_or_default()
        .to_owned();
    assert!(copied.starts_with(
        "line-00
"
    ));
    assert!(
        copied.contains(
            "line-44
"
        ),
        "copy output includes scrollback beyond one viewport"
    );

    open_last_menu(&mut rt);
    rt.resolve_popup(Some("select-output")).unwrap();
    rt.frame(0.0);
    let selected = rt.state.selected_text();
    assert!(selected.starts_with("line-00\n"));
    assert!(
        selected.contains("line-44\n"),
        "selection includes output beyond one viewport"
    );
    let (id, _) = rt
        .state
        .pane()
        .block_selection
        .clone()
        .expect("block selection");
    let block = rt.state.pane().session.block(id).expect("selected block");
    let end = block.end.expect("finished selected block");
    assert!(end > block.start + rt.state.rows() as usize);

    rt.update(|s, _| {
        s.pane_mut().session.scroll_to(0);
        s.refresh();
    });
    rt.frame(0.0);
    assert!(
        rt.state.pane().block_selection.is_some(),
        "scrolling keeps the captured selection"
    );
    assert_eq!(
        crate::ui::terminal::row_selection(rt.state.pane(), 1),
        Some((0, rt.state.pane().session.cols)),
        "output rows paint as selected after scrolling back to the top"
    );
    assert_eq!(
        crate::ui::terminal::row_selection(rt.state.pane(), 0),
        None,
        "the prompt row itself is not part of the output selection"
    );

    rt.key(command_c());
    rt.frame(0.0);
    assert_eq!(
        clip.text().as_deref().map(String::len),
        Some(selected.len())
    );
    assert!(
        rt.state.pane().block_selection.is_none(),
        "Cmd+C clears the block selection"
    );

    open_last_menu(&mut rt);
    rt.resolve_popup(Some("select-output")).unwrap();
    rt.frame(0.0);
    assert!(rt.state.pane().block_selection.is_some());
    let (x, y) = rt.find("row-0-0").expect("terminal row");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    assert!(
        rt.state.pane().block_selection.is_none(),
        "ordinary click clears it"
    );
}

#[test]
fn block_selection_and_hover_expire_when_their_rows_are_pruned() {
    let mut state = State::new();
    feed_multiline_command(&mut state);
    let id = state
        .pane()
        .session
        .iter_blocks()
        .rev()
        .find(|block| block.started && block.end.is_some())
        .expect("finished block")
        .id;
    state.pane_mut().block_selection = Some((id, String::from("retained copy")));
    state.pane_mut().hovered_prompt = Some(id);
    state.pane_mut().refresh_screen();
    assert!(state.pane().block_selection.is_some());
    assert!(state.pane().hovered_prompt.is_some());

    state.pane_mut().session.apply_scrollback(None, Some(80));
    for n in 0..600 {
        state
            .pane_mut()
            .session
            .feed(format!("expiry-filler-{n}\r\n").as_bytes());
    }
    state.pane_mut().refresh_screen();

    assert!(state.pane().block_selection.is_none());
    assert!(state.pane().hovered_prompt.is_none());
    assert!(state.pane().session.block(id).is_none());
}

#[test]
fn select_output_is_cleared_when_alt_screen_starts() {
    let mut state = State::new();
    feed_multiline_command(&mut state);
    let mut rt = rune::Runtime::new(state, view, (900.0, 560.0), rune::Env::new(true, 1.0));
    rt.on_key = Some(on_key);
    rt.frame(0.0);

    open_last_menu(&mut rt);
    rt.resolve_popup(Some("select-output")).unwrap();
    rt.frame(1.0 / 60.0);
    assert!(rt.state.pane().block_selection.is_some());

    rt.update(|s, _| {
        s.pane_mut().session.feed(b"\x1b[?1049h");
        s.pane_mut().session.flush_events_for_test();
        s.refresh();
    });
    rt.frame(2.0 / 60.0);
    assert!(
        rt.state.pane().block_selection.is_none(),
        "entering the alternate screen clears command selection"
    );
    assert!(rt.state.pane().hovered_prompt.is_none());
}

#[test]
fn empty_output_disables_copy_and_select_output() {
    let mut state = State::new();
    state.pane_mut().session.feed(
        b"\x1b]133;A\x07$ true\r\n\x1b]133;C;cmdline_url=true\x07\x1b]133;D;0\x07\x1b]133;A\x07$ ",
    );
    state.refresh();
    let mut rt = rune::Runtime::new(state, view, (900.0, 560.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    open_last_menu(&mut rt);
    let menu = rt.popup_menu().unwrap();
    assert!(!menu_item(menu, "copy-output").is_enabled());
    assert!(!menu_item(menu, "select-output").is_enabled());
}

#[test]
fn unsafe_run_again_is_disabled_and_safe_run_again_only_inserts_for_review() {
    let mut state = State::new();
    state.pane_mut().session.feed(
        b"\x1b]133;A\x07$ echo\r\n\x1b]133;C;cmdline_url=echo%0Ahi\x07done\r\n\x1b]133;D;0\x07\x1b]133;A\x07$ ",
    );
    state.refresh();
    let mut rt = rune::Runtime::new(state, view, (900.0, 560.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    open_last_menu(&mut rt);
    assert!(!menu_item(rt.popup_menu().unwrap(), "run-again").is_enabled());
    rt.resolve_popup(None).unwrap();
    rt.frame(0.0);

    let mut rt = command_visual_runtime();
    rt.update(|s, _| {
        // The newest finished command is `cargo test`; the current prompt is idle.
        assert!(
            s.pane()
                .session
                .iter_blocks()
                .next_back()
                .is_some_and(|block| !block.started)
        );
    });
    open_last_menu(&mut rt);
    assert!(menu_item(rt.popup_menu().unwrap(), "run-again").is_enabled());
    rt.resolve_popup(Some("run-again")).unwrap();
    rt.frame(0.0);
    let written: Vec<u8> = rt.state.pane().session.written.concat();
    assert!(
        written
            .windows(b"cargo test".len())
            .any(|window| window == b"cargo test"),
        "command is inserted for review: {written:?}"
    );
    assert!(
        !written
            .windows(b"cargo test\r".len())
            .any(|window| window == b"cargo test\r")
            && !written
                .windows(b"cargo test\n".len())
                .any(|window| window == b"cargo test\n"),
        "no Return is synthesized"
    );
}

#[test]
fn poll_clear_invalidates_row_dependent_ui_state_and_search() {
    let mut state = State::new();
    for n in 0..30 {
        state
            .pane_mut()
            .session
            .feed(format!("needle-{n}\r\n").as_bytes());
    }
    state.refresh();
    state.pane_mut().selection = Some(Selection {
        anchor: (0, 0),
        head: (4, 0),
    });
    state.pane_mut().block_selection = Some((1, String::from("stale")));
    state.pane_mut().hovered_prompt = Some(1);
    state.search = Some(crate::state::Search {
        query: String::from("needle"),
        hits: vec![0],
        scanned: String::from("needle"),
        ..crate::state::Search::default()
    });
    state.matches = vec![(0, 0, 3)];
    state.pane_mut().session.feed(b"\x1b[3J\x1b[H\x1b[2J");

    let mut rt = rune::Runtime::new(state, view, (900.0, 560.0), rune::Env::new(true, 1.0));
    rt.update(|s, tx| {
        crate::poll(s, 0.0, tx);
    });

    assert!(rt.state.pane().selection.is_none());
    assert!(rt.state.pane().block_selection.is_none());
    assert!(rt.state.pane().hovered_prompt.is_none());
    let search = rt.state.search.as_ref().expect("search remains open");
    assert!(search.hits.is_empty());
    assert!(search.scanned.is_empty());
    assert!(rt.state.matches.is_empty());
}

#[test]
fn poll_consumes_long_command_completion_even_when_active() {
    let mut state = State::new();
    state
        .pane_mut()
        .session
        .feed(b"\x1b]133;A\x07$ long\r\n\x1b]133;C\x07");
    state
        .pane_mut()
        .session
        .backdate_command_start_for_scene(std::time::Duration::from_secs(11));
    state.pane_mut().session.feed(b"done\r\n\x1b]133;D;0\x07");
    assert!(
        state
            .pane()
            .session
            .completed_long_command_pending_for_test()
    );
    let mut rt = rune::Runtime::new(state, view, (900.0, 560.0), rune::Env::new(true, 1.0));
    rt.update(|s, tx| {
        crate::poll(s, 0.0, tx);
    });
    assert!(
        !rt.state
            .pane()
            .session
            .completed_long_command_pending_for_test()
    );
}

#[test]
fn command_chrome_is_suppressed_for_a_foreground_program() {
    let mut rt = command_visual_runtime();
    rt.update(|s, _| {
        s.pane_mut()
            .session
            .set_foreground_command_for_test(Some("less"));
    });
    for step in 1..=20 {
        rt.frame(step as f64 / 60.0);
    }
    assert!(
        rt.elements().iter().all(|element| !element
            .key
            .as_deref()
            .is_some_and(|key| key.starts_with("cmd-"))),
        "command chrome hidden while a foreground program owns the shell"
    );
}

fn motion_frame(rt: &mut rune::Runtime<State>) {
    rt.frame(1.0 / 60.0);
}

fn settle_motion(rt: &mut rune::Runtime<State>) {
    for _ in 0..60 {
        motion_frame(rt);
    }
}

fn element_motion(rt: &rune::Runtime<State>, key: &str) -> ([f32; 4], [f32; 4], f32, f32, bool) {
    let element = rt
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("missing element {key}"));
    (
        element.rect,
        element.target,
        element.opacity,
        element.scale,
        element.exiting,
    )
}

fn assert_no_exiting_pane_cards(rt: &rune::Runtime<State>) {
    let stale: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|element| {
            element.exiting
                && element
                    .key
                    .as_deref()
                    .is_some_and(|key| key == "card" || key.starts_with("pane-card-"))
        })
        .map(|element| element.key.unwrap_or_default())
        .collect();
    assert!(stale.is_empty(), "stale exiting pane cards: {stale:?}");
}

fn press_motion_key(rt: &mut rune::Runtime<State>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    motion_frame(rt);
}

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

#[test]
fn inline_history_completion_shows_and_accepts_with_tab() {
    let mut state = State::new();
    state.history = crate::history::HistoryCache::from_commands(vec![
        "cd Documents/Developer/landing-pages/linen".into(),
    ]);
    state.pane_mut().session.type_input(b"cd Docume");
    // The shell echoes the line before the ghost text is drawn at the cursor.
    state.pane_mut().session.feed(b"cd Docume");
    state.refresh();
    let mut rt = rune::Runtime::new(state, view, (900.0, 560.0), rune::Env::new(true, 1.0));
    rt.on_key = Some(on_key);
    rt.frame(0.0);
    assert!(
        rt.find("suggest-0").is_some(),
        "ghost suggestion should be drawn"
    );
    rt.key(KeyEvent {
        key: Key::Tab,
        mods: Mods::default(),
    });
    rt.frame(0.0);
    assert_eq!(
        rt.state.pane().session.typed_line(),
        "cd Documents/Developer/landing-pages/linen"
    );
    rt.state
        .pane_mut()
        .session
        .feed(b"nts/Developer/landing-pages/linen");
    rt.state.refresh();
    rt.frame(0.0);
    assert!(
        rt.find("suggest-0").is_none(),
        "accepted suggestion disappears"
    );
}

fn enter_key(shift: bool) -> KeyEvent {
    KeyEvent {
        key: Key::Enter,
        mods: Mods {
            shift,
            ..Mods::default()
        },
    }
}

#[test]
fn search_scans_whole_scrollback_in_bounded_steps() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        let mut bytes = Vec::new();
        bytes.extend_from_slice("CAFÉ Naïve NEEDLE\r\n".as_bytes());
        for n in 0..12_000 {
            bytes.extend_from_slice(format!("filler row {n}\r\n").as_bytes());
        }
        s.pane_mut().session.feed(&bytes);
        s.refresh();
    });
    rt.frame(0.0);
    assert!(rt.state.pane().session.history_rows() > 11_000);

    rt.update(|s, _| {
        s.search = Some(crate::state::Search {
            query: String::from("café naïve"),
            ..crate::state::Search::default()
        });
        s.find_matches();
    });
    rt.frame(0.1);

    let viewport_before = rt.state.pane().viewport_top_cache;
    rt.key(enter_key(false));
    rt.frame(0.2);

    let search = rt.state.search.as_ref().expect("search open");
    assert!(search.remaining > 0, "first step leaves the scan pending");
    assert!(search.hits.is_empty(), "the only match is in the first row");
    assert_eq!(
        rt.state.pane().viewport_top_cache,
        viewport_before,
        "scanning itself never moves the viewport"
    );

    let mut frames = 0;
    while rt
        .state
        .search
        .as_ref()
        .is_some_and(|search| search.remaining > 0)
    {
        rt.frame(0.2 + frames as f64 * 0.02);
        frames += 1;
        assert!(frames < 400, "the bounded scan finishes");
    }
    let search = rt.state.search.as_ref().expect("search open");
    assert_eq!(search.hits.len(), 1, "exactly one accented match");
    assert_eq!(search.hits[0], 0, "the match is the first row");
    let top = rt.state.pane().viewport_top_cache;
    assert_eq!(
        top, 0,
        "the viewport parks on the hit once scanning completes"
    );
    assert!(
        rt.state.pane().screen.lines[0]
            .text
            .contains("CAFÉ Naïve NEEDLE"),
        "parked row visible: {:?}",
        rt.state.pane().screen.lines[0].text
    );
}

#[test]
fn search_navigates_hits_across_chunks_in_both_directions() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        let mut bytes = Vec::new();
        for n in 0..2_000 {
            if n == 100 || n == 900 || n == 1_500 {
                bytes.extend_from_slice(format!("target hit row {n}\r\n").as_bytes());
            } else {
                bytes.extend_from_slice(format!("plain row {n}\r\n").as_bytes());
            }
        }
        s.pane_mut().session.feed(&bytes);
        s.refresh();
        s.search = Some(crate::state::Search {
            query: String::from("target hit"),
            ..crate::state::Search::default()
        });
        s.find_matches();
    });
    rt.frame(0.0);

    rt.key(enter_key(false));
    rt.frame(0.1);
    let mut frames = 0;
    while rt
        .state
        .search
        .as_ref()
        .is_some_and(|search| search.remaining > 0)
    {
        rt.frame(0.1 + frames as f64 * 0.02);
        frames += 1;
        assert!(frames < 400, "scan finishes");
    }
    {
        let search = rt.state.search.as_ref().expect("search open");
        assert_eq!(search.hits.len(), 3, "hits in several scan chunks");
        assert!(
            search.hits[0] > search.hits[1] && search.hits[1] > search.hits[2],
            "hits stored newest first: {:?}",
            search.hits
        );
        assert_eq!(search.hit, 0, "scan parks on the newest hit");
    }
    let newest = rt.state.pane().viewport_top_cache;

    // Shift+Enter walks toward older hits.
    rt.key(enter_key(true));
    rt.frame(1.0);
    {
        let search = rt.state.search.as_ref().expect("search open");
        assert_eq!(search.hit, 1);
    }
    assert_ne!(
        rt.state.pane().viewport_top_cache,
        newest,
        "viewport follows the older hit"
    );

    rt.key(enter_key(true));
    rt.frame(2.0);
    assert_eq!(rt.state.search.as_ref().unwrap().hit, 2);

    // One more backward step wraps to the newest hit.
    rt.key(enter_key(true));
    rt.frame(3.0);
    assert_eq!(rt.state.search.as_ref().unwrap().hit, 0);

    // Enter walks forward again: from the newest it wraps to the oldest.
    rt.key(enter_key(false));
    rt.frame(4.0);
    assert_eq!(rt.state.search.as_ref().unwrap().hit, 2);
    rt.key(enter_key(false));
    rt.frame(5.0);
    assert_eq!(rt.state.search.as_ref().unwrap().hit, 1);

    let (index, count) = rt.state.search_position();
    assert_eq!(count, 3);
    assert_eq!(index, 1, "display positions count from the oldest hit");
}

#[test]
fn search_scan_cancels_on_query_edit_output_resize_and_pane_switch() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        let mut bytes = Vec::new();
        bytes.extend_from_slice("needle at top\r\n".as_bytes());
        for n in 0..4_000 {
            bytes.extend_from_slice(format!("filler {n}\r\n").as_bytes());
        }
        s.pane_mut().session.feed(&bytes);
        s.refresh();
        s.search = Some(crate::state::Search {
            query: String::from("needle"),
            ..crate::state::Search::default()
        });
        s.next_match(true);
        assert!(
            s.search.as_ref().unwrap().remaining > 0,
            "a single scan step leaves most rows unscanned"
        );
    });

    // Editing the query cancels the scan.
    rt.update(|s, _| {
        if let Some(search) = &mut s.search {
            search.query.push('x');
        }
        s.find_matches();
    });
    rt.frame(0.1);
    {
        let search = rt.state.search.as_ref().unwrap();
        assert_eq!(search.remaining, 0, "edited query invalidates the scan");
        assert!(search.source.is_none());
        assert!(search.hits.is_empty());
    }

    // Output arriving mid-scan cancels through the revision: the scan never finishes with
    // its source intact.
    rt.update(|s, _| {
        if let Some(search) = &mut s.search {
            search.query = String::from("needle");
        }
        s.next_match(true);
    });
    rt.update(|s, _| {
        s.pane_mut().session.feed(b"new output mid-scan\r\n");
    });
    rt.frame(0.3);
    {
        let search = rt.state.search.as_ref().unwrap();
        assert!(search.source.is_none(), "output invalidates the scan");
        assert_eq!(search.remaining, 0);
        assert!(search.hits.is_empty());
    }

    // Resize invalidates too.
    rt.update(|s, _| {
        s.next_match(true);
    });
    rt.update(|s, _| {
        let rows = s.pane().session.rows;
        let cols = s.pane().session.cols;
        s.pane_mut()
            .session
            .resize(cols.saturating_sub(10), rows, 8, 17);
    });
    rt.frame(0.5);
    assert!(
        rt.state.search.as_ref().unwrap().source.is_none(),
        "resize invalidates the scan"
    );

    // Switching panes invalidates.
    rt.update(|s, _| {
        s.next_match(true);
    });
    rt.update(|s, _| {
        s.split();
    });
    rt.frame(0.7);
    assert!(
        rt.state.search.as_ref().unwrap().source.is_none(),
        "pane switch invalidates the scan"
    );
}

#[test]
fn search_in_alternate_screen_only_sees_alternate_text() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        let mut bytes = Vec::new();
        bytes.extend_from_slice("primary-only-needle\r\n".as_bytes());
        for n in 0..200 {
            bytes.extend_from_slice(format!("filler {n}\r\n").as_bytes());
        }
        bytes.extend_from_slice(b"\x1b[?1049h");
        bytes.extend_from_slice(b"alt screen contents\r\n");
        s.pane_mut().session.feed(&bytes);
        s.refresh();
    });
    // Let layout settle so no resize revision invalidates the scan mid-test.
    for frame in 0..5 {
        rt.frame(frame as f64 * 0.02);
    }
    rt.update(|s, _| {
        s.search = Some(crate::state::Search {
            query: String::from("needle"),
            ..crate::state::Search::default()
        });
        s.next_match(true);
        while s.advance_search() {}
    });
    assert!(
        rt.state.search.as_ref().unwrap().hits.is_empty(),
        "primary scrollback is invisible while the alternate screen is live"
    );
    assert_eq!(rt.state.search.as_ref().unwrap().remaining, 0);

    rt.update(|s, _| {
        s.pane_mut().session.feed(b"alt needle row\r\n");
        s.next_match(true);
        while s.advance_search() {}
    });
    assert_eq!(
        rt.state.search.as_ref().unwrap().hits.len(),
        1,
        "the alternate screen's own rows are searched: {:?}",
        rt.state
            .search
            .as_ref()
            .map(|search| (search.hits.clone(), search.source))
    );
}

#[test]
fn settings_scrollback_controls_apply_live_to_existing_and_new_panes() {
    let mut rt = configured_runtime();
    rt.key(command_key(Key::Command(',')));
    rt.frame(0.0);
    assert!(rt.shared_window_keys().contains(&"settings"));
    rt.update(|s, _| {
        s.settings_edit.replace_text("scrollback");
        s.settings_query = String::from("scrollback");
    });
    rt.with_window("settings", |settings| {
        settings.frame(0.2);
        for key in [
            "scrollback-bytes",
            "scrollback-lines",
            "scrollback-compression",
        ] {
            assert!(settings.find(key).is_some(), "control {key} renders");
        }

        // The byte-limit picker lists presets, checks the current 64 MiB, and applies a pick.
        let (x, y) = settings.find("scrollback-bytes").expect("bytes button");
        settings.pointer_down(x, y);
        settings.pointer_up(x, y);
        settings.frame(0.3);
        let menu = settings.popup_menu().expect("bytes popup menu");
        assert!(
            menu_item(menu, "preset-16777216")
                .title()
                .contains("16 MiB")
        );
        assert!(
            menu_item(menu, "preset-67108864").is_checked(),
            "64 MiB starts checked"
        );
        assert!(menu_item(menu, "unlimited").title().contains("Unlimited"));
        settings.resolve_popup(Some("preset-16777216")).unwrap();
        settings.frame(0.4);
        assert_eq!(
            settings.state.config.scrollback_limit_bytes,
            Some(16 * 1024 * 1024)
        );

        // The line-limit picker checks Unlimited by default and applies a numeric pick.
        let (x, y) = settings.find("scrollback-lines").expect("lines button");
        settings.pointer_down(x, y);
        settings.pointer_up(x, y);
        settings.frame(0.5);
        let menu = settings.popup_menu().expect("lines popup menu");
        assert!(
            menu_item(menu, "unlimited").is_checked(),
            "lines start unlimited"
        );
        assert_eq!(menu_item(menu, "preset-10000").title(), "10,000");
        settings.resolve_popup(Some("preset-10000")).unwrap();
        settings.frame(0.6);
        assert_eq!(settings.state.config.scrollback_limit_lines, Some(10_000));

        // Cancelling a menu does nothing.
        let (x, y) = settings.find("scrollback-lines").expect("lines button");
        settings.pointer_down(x, y);
        settings.pointer_up(x, y);
        settings.frame(0.7);
        assert!(settings.popup_menu().is_some());
        settings.resolve_popup(None).unwrap();
        settings.frame(0.8);
        assert_eq!(settings.state.config.scrollback_limit_lines, Some(10_000));

        // The compression switch toggles the preference.
        assert!(settings.state.config.scrollback_compression);
        let (x, y) = settings
            .find("scrollback-compression")
            .expect("compression switch");
        settings.pointer_down(x, y);
        settings.pointer_up(x, y);
        settings.frame(0.9);
        assert!(
            !settings.state.config.scrollback_compression,
            "switch toggles compression off"
        );
    })
    .expect("settings window");

    // Existing panes pick the new limits up live.
    rt.frame(1.0);
    rt.update(|s, _| {
        let mut bytes = Vec::new();
        for n in 0..12_000 {
            bytes.extend_from_slice(format!("settings prune row {n}\r\n").as_bytes());
        }
        s.pane_mut().session.feed(&bytes);
    });
    rt.frame(1.1);
    assert!(
        rt.state.pane().session.history_rows() < 11_000,
        "the 10,000-line limit prunes live: {}",
        rt.state.pane().session.history_rows()
    );

    // The existing pane picked up both limits live.
    assert_eq!(
        rt.state.panes[0].session.scrollback_limits(),
        (Some(16 * 1024 * 1024), Some(10_000)),
        "existing pane limits apply live"
    );

    // New panes start with the configured limits too, and Unlimited restores growth.
    rt.update(|s, _| {
        s.split();
    });
    rt.frame(1.15);
    assert_eq!(
        rt.state.pane().session.scrollback_limits(),
        (Some(16 * 1024 * 1024), Some(10_000)),
        "newly split pane starts with the configured limits"
    );
    rt.update(|s, _| {
        s.update_config(|config| {
            config.scrollback_limit_lines = None;
            config.scrollback_limit_bytes = None;
        });
    });
    rt.frame(1.2);
    rt.update(|s, _| {
        let mut bytes = Vec::new();
        for n in 0..11_000 {
            bytes.extend_from_slice(format!("unlimited row {n}\r\n").as_bytes());
        }
        s.pane_mut().session.feed(&bytes);
    });
    rt.frame(1.3);
    assert!(
        rt.state.pane().session.history_rows() > 10_500,
        "unlimited lines keeps everything: {}",
        rt.state.pane().session.history_rows()
    );
}

#[test]
fn plugin_status_bar_renders_left_and_right_items() {
    use crate::plugins::StatusItem;
    let state = State::new();
    {
        let mut shared = state.plugins.shared.borrow_mut();
        shared.status_items.insert(
            String::from("clock"),
            StatusItem {
                plugin: String::from("demo"),
                text: String::from("12:00"),
                tone: String::from("info"),
                tooltip: String::new(),
                align: String::from("right"),
                on_click: None,
            },
        );
        shared.status_items.insert(
            String::from("branch"),
            StatusItem {
                plugin: String::from("demo"),
                text: String::from("main"),
                tone: String::new(),
                tooltip: String::from("git branch"),
                align: String::from("left"),
                on_click: None,
            },
        );
    }
    let mut rt = rune::Runtime::new(state, view, (1100.0, 660.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    let clock = rt.find("status-clock").expect("right status item");
    let branch = rt.find("status-branch").expect("left status item");
    assert!(clock.0 > 550.0, "right item sits on the right: {clock:?}");
    assert!(branch.0 < 550.0, "left item sits on the left: {branch:?}");
    assert!(
        clock.1 > 600.0 && branch.1 > 600.0,
        "items sit at the bottom"
    );

    rt.update(|s, _| {
        s.plugins.shared.borrow_mut().status_items.clear();
    });
    rt.frame(0.0);
    assert!(rt.find("status-clock").is_none(), "bar hides when empty");
}

// ---- persistent sessions: state/workspace integration ----

/// A state whose control socket exists, so `use_persistence` is on: socket in a private
/// tempdir, nothing environmental mutated.
fn persistent_state() -> (State, tempfile::TempDir) {
    let dir = tempfile::TempDir::new().expect("tempdir");
    let waker: rune::Waker = std::sync::Arc::new(|| {});
    let server = crate::ipc::Server::start_at(dir.path().join("kern.sock"), waker)
        .expect("test control socket");
    let mut state = State::new();
    state.ipc = Some(server);
    (state, dir)
}

/// Builds a workspace pane entry carrying a session id.
fn saved_persistent(cwd: &str, id: &str) -> crate::workspace::SavedPane {
    crate::workspace::SavedPane {
        cwd: Some(cwd.to_string()),
        weight: 1.0,
        resume: None,
        session_id: Some(id.to_string()),
    }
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
fn settings_persistent_sessions_switch_toggles_and_implies_restore() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        s.config.restore_session = false;
        s.config.persistent_sessions = false;
    });
    rt.key(command_key(Key::Command(',')));
    rt.frame(0.0);
    rt.with_window("settings", |settings| {
        settings.frame(0.1);
        settings.state.settings_section = SettingsSection::General;
        settings.frame(0.2);
        assert!(settings.find("settings-row-persistent-sessions").is_some());
        assert!(settings.find("settings-row-restore-session").is_some());
        let (x, y) = settings
            .find("persistent-sessions")
            .expect("persistence switch");
        settings.pointer_down(x, y);
        settings.pointer_up(x, y);
        settings.frame(0.3);
        assert!(settings.state.config.persistent_sessions);
        assert!(
            settings.state.config.restore_session,
            "enabling persistence re-enables restore"
        );
    })
    .expect("settings window");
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
