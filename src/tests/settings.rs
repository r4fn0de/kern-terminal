use super::*;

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
fn settings_agents_section_offers_chat_or_tui() {
    let mut rt = configured_runtime();
    rt.key(command_key(Key::Command(',')));
    rt.frame(1.0 / 60.0);
    rt.with_window("settings", |settings| {
        settings.frame(1.5 / 60.0);
        let (x, y) = settings
            .find("settings-nav-agents")
            .expect("agents nav row");
        settings.pointer_down(x, y);
        settings.pointer_up(x, y);
        settings.frame(2.0 / 60.0);
        assert_eq!(settings.state.settings_section, SettingsSection::Agents);
        assert!(settings.find("settings-row-agent-launch").is_some());
        assert!(settings.state.config.agents_as_chat);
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
        settings.update(|_, tx| tx.scroll_into_view("settings-row-tab-layout"));
        settings.frame(2.5 / 60.0);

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
fn settings_plugins_page_renders_plugins_permissions_and_logs() {
    let mut rt = configured_runtime();
    rt.update(|s, _| load_demo_plugins(s));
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
            "settings-plugin-demo",
        ] {
            assert!(settings.find(key).is_some(), "missing element {key}");
        }
        // Details stay collapsed until the row is opened.
        assert!(settings.find("plugin-perm-demo-pty.write").is_none());
        settings.update(|s, _| {
            s.plugin_expanded = Some(String::from("demo"));
        });
        settings.frame(3.0 / 60.0);
        assert!(settings.find("plugin-perm-demo-pty.write").is_some());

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
        // Keyboard activation on the focused switch flips it back off.
        settings.update(|_, tx| tx.focus("persistent-sessions", true));
        settings.frame(0.4);
        settings.key(KeyEvent {
            key: Key::Text(String::from(" ")),
            mods: Mods::default(),
        });
        settings.frame(0.5);
        assert!(
            !settings.state.config.persistent_sessions,
            "space on the focused switch toggles it off"
        );
    })
    .expect("settings window");
}
#[test]
fn settings_appearance_midnight_applies_its_own_terminal_palette() {
    let mut rt = configured_runtime();
    rt.set_system_dark(false);
    rt.key(command_key(Key::Command(',')));
    rt.frame(0.5 / 60.0);
    // A light OS before any override: light terminals.
    assert_eq!(rt.state.applied_dark, Some(false));

    let click = |settings: &mut rune::Runtime<State>, label: &str, frame: f64| {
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
    };
    let click_key = |settings: &mut rune::Runtime<State>, key: &str, frame: f64| {
        let (x, y) = settings
            .find(key)
            .unwrap_or_else(|| panic!("{key} theme card"));
        settings.pointer_down(x, y);
        settings.pointer_up(x, y);
        settings.frame(frame);
    };

    rt.with_window("settings", |settings| {
        settings.set_system_dark(false);
        settings.frame(1.0 / 60.0);
        let (x, y) = settings
            .find("settings-nav-appearance")
            .expect("appearance nav row");
        settings.pointer_down(x, y);
        settings.pointer_up(x, y);
        settings.frame(1.5 / 60.0);
        assert!(settings.find("settings-row-theme").is_some());

        click(settings, "Dark", 2.0 / 60.0);
        assert_eq!(settings.state.config.theme, ThemeMode::Dark);
        assert_eq!(settings.state.applied_dark, Some(true));
        let dark_bg = settings.state.theme_bytes(true).1;
        assert_eq!(
            settings.state.panes[0].screen.default_bg, dark_bg,
            "dark default reaches the terminal even on a light OS"
        );

        click_key(settings, "settings-theme-midnight", 2.5 / 60.0);
        assert_eq!(settings.state.config.theme, ThemeMode::Midnight);
        assert_eq!(settings.state.applied_dark, Some(true));
        let midnight_bg = settings.state.theme_bytes(true).1;
        assert_eq!(midnight_bg, [15, 18, 25], "midnight terminal background");
        assert_ne!(midnight_bg, dark_bg, "both dark, different ghostty bg");
        assert_eq!(
            settings.state.panes[0].screen.default_bg,
            [15, 18, 25],
            "midnight resnapshots inside the same dark bucket"
        );

        click_key(settings, "settings-theme-dark", 3.0 / 60.0);
        assert_eq!(settings.state.config.theme, ThemeMode::Dark);
        assert_eq!(settings.state.theme_bytes(true).1, dark_bg);
        assert_eq!(settings.state.panes[0].screen.default_bg, dark_bg);

        click(settings, "System", 3.5 / 60.0);
        assert_eq!(settings.state.config.theme, ThemeMode::System);
    })
    .expect("settings shared window");

    rt.frame(4.0 / 60.0);
    // System on a light OS reverts to the observed light appearance.
    assert_eq!(rt.state.applied_dark, Some(false));
    assert_eq!(
        rt.state.panes[0].screen.default_bg,
        crate::config::theme::terminal_theme_bytes(false).1,
        "system follows the light OS"
    );
}

#[test]
fn settings_midnight_frame_follows_light_tui_surface_until_alt_exit() {
    let mut rt = configured_runtime();
    rt.set_system_dark(false);
    rt.frame(0.0);
    rt.update(|s, _| s.update_config(|config| config.theme = ThemeMode::Midnight));
    rt.frame(0.0);
    assert_eq!(rt.state.config.theme, ThemeMode::Midnight);
    assert_eq!(rt.state.applied_dark, Some(true));
    let midnight_bg = rt.state.panes[0].screen.default_bg;
    assert_eq!(midnight_bg, [15, 18, 25]);

    let light = [236, 239, 244];
    rt.update(|s, _| {
        let cols = s.pane().session.cols;
        let rows = s.pane().session.rows;
        let bytes = format!(
            "\x1b[?1049h\x1b[48;2;236;239;244m\x1b[1;1H \x1b[1;{cols}H \x1b[{rows};1H \x1b[{rows};{cols}H "
        )
        .into_bytes();
        s.pane_mut().session.feed(&bytes);
        s.refresh();
    });
    rt.frame(0.0);
    // The colors the view actually resolves under Midnight.
    let colors = crate::config::theme::terminal_colors_with_custom(
        &rune_kit::Kit::neutral(true),
        true,
        rt.state.terminal_theme(true).as_ref(),
    );
    let (surface, header_dark) =
        crate::config::theme::pane_surface(&rt.state, rt.state.pane(), colors, true);
    assert_eq!(
        surface.map(crate::config::theme::color_to_srgb_u8),
        Some(light),
        "light TUI surface extends over the frame even under forced Midnight"
    );
    assert!(!header_dark, "pane header brightness follows the light TUI");

    rt.update(|s, _| {
        s.pane_mut().session.feed(b"\x1b[?1049l");
        s.refresh();
    });
    rt.frame(0.0);
    let (surface, header_dark) =
        crate::config::theme::pane_surface(&rt.state, rt.state.pane(), colors, true);
    assert_eq!(
        surface, None,
        "alt-screen exit returns the frame to Midnight"
    );
    assert!(header_dark);
}

#[test]
fn settings_appearance_force_light_on_dark_os_reset_and_new_panes() {
    let mut rt = configured_runtime();
    rt.set_system_dark(true);
    rt.frame(0.5 / 60.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.applied_dark, Some(true));
    let dark_bg = rt.state.panes[0].screen.default_bg;

    rt.key(command_key(Key::Command(',')));
    rt.frame(1.0 / 60.0);
    rt.with_window("settings", |settings| {
        settings.set_system_dark(true);
        settings.frame(1.5 / 60.0);
        let (x, y) = settings
            .find("settings-nav-appearance")
            .expect("appearance nav row");
        settings.pointer_down(x, y);
        settings.pointer_up(x, y);
        settings.frame(2.0 / 60.0);

        let segment = settings
            .elements()
            .into_iter()
            .find(|element| element.text.as_deref() == Some("Light"))
            .expect("light segmented-control label");
        let x = segment.rect[0] + segment.rect[2] * 0.5;
        let y = segment.rect[1] + segment.rect[3] * 0.5;
        settings.pointer_down(x, y);
        settings.pointer_up(x, y);
        settings.frame(2.5 / 60.0);
        assert_eq!(settings.state.config.theme, ThemeMode::Light);
    })
    .expect("settings shared window");

    rt.frame(3.0 / 60.0);
    assert_eq!(
        rt.state.applied_dark,
        Some(false),
        "forced light on a dark OS"
    );
    assert_eq!(
        rt.state.panes[0].screen.default_bg,
        crate::config::theme::terminal_theme_bytes(false).1
    );

    // A pane spawned under the override inherits the configured theme.
    rt.state.new_tab();
    assert_eq!(
        rt.state
            .panes
            .last()
            .unwrap()
            .session
            .last_theme
            .as_ref()
            .map(|theme| theme.bg),
        Some(crate::config::theme::terminal_theme_bytes(false).1),
        "new pane inherits forced light"
    );

    // Reset returns to System, which follows the dark OS again.
    rt.state.reset_config();
    rt.frame(4.0 / 60.0);
    assert_eq!(rt.state.config.theme, ThemeMode::System);
    assert_eq!(
        rt.state.applied_dark,
        Some(true),
        "reset follows the dark OS"
    );
    assert_eq!(rt.state.panes[0].screen.default_bg, dark_bg);
}

#[test]
fn settings_theme_cards_remember_system_palettes_and_reset() {
    let click_key = |settings: &mut rune::Runtime<State>, key: &str, frame: f64| {
        let (x, y) = settings
            .find(key)
            .unwrap_or_else(|| panic!("{key} theme card"));
        settings.pointer_down(x, y);
        settings.pointer_up(x, y);
        settings.frame(frame);
    };

    let mut rt = configured_runtime();
    rt.set_system_dark(false);
    rt.key(command_key(Key::Command(',')));
    rt.frame(0.5 / 60.0);

    rt.with_window("settings", |settings| {
        settings.set_system_dark(false);
        settings.frame(1.0 / 60.0);
        let (x, y) = settings
            .find("settings-nav-appearance")
            .expect("appearance nav row");
        settings.pointer_down(x, y);
        settings.pointer_up(x, y);
        settings.frame(1.5 / 60.0);

        click_key(settings, "settings-theme-parchment", 2.0 / 60.0);
        assert_eq!(
            settings.state.config.theme,
            ThemeMode::System,
            "editing the active light palette keeps System"
        );
        assert_eq!(settings.state.config.light_theme, ThemeMode::Parchment);
        assert_eq!(settings.state.applied_dark, Some(false));
        assert_eq!(settings.state.panes[0].screen.default_bg, [255, 241, 214]);

        click_key(settings, "settings-theme-lagoon", 2.5 / 60.0);
        assert_eq!(
            settings.state.config.theme,
            ThemeMode::System,
            "editing the inactive dark palette keeps System"
        );
        assert_eq!(settings.state.config.dark_theme, ThemeMode::Lagoon);
        assert_eq!(
            settings.state.applied_dark,
            Some(false),
            "the inactive row never switches brightness"
        );
        assert_eq!(
            settings.state.panes[0].screen.default_bg,
            [255, 241, 214],
            "light stays active with the Parchment background"
        );
    })
    .expect("settings shared window");

    rt.set_system_dark(false);
    rt.frame(3.5 / 60.0);
    assert_eq!(rt.state.applied_dark, Some(false));
    assert_eq!(rt.state.panes[0].screen.default_bg, [255, 241, 214]);

    rt.set_system_dark(true);
    rt.frame(4.0 / 60.0);
    rt.frame(4.5 / 60.0);
    assert_eq!(rt.state.applied_dark, Some(true));
    assert_eq!(
        rt.state.panes[0].screen.default_bg,
        [6, 28, 40],
        "the OS flip to dark applies the remembered Lagoon"
    );

    rt.state.reset_config();
    rt.frame(5.0 / 60.0);
    assert_eq!(rt.state.config.theme, ThemeMode::System);
    assert_eq!(rt.state.config.light_theme, ThemeMode::Light);
    assert_eq!(rt.state.config.dark_theme, ThemeMode::Dark);
    assert_eq!(
        rt.state.panes[0].screen.default_bg,
        crate::config::theme::terminal_theme_bytes(true).1,
        "reset restores the default System palettes"
    );
}

#[test]
fn settings_theme_cards_retint_app_chrome() {
    // Chrome fills transition over a few hundred milliseconds, so settle them before reading.
    let click_key = |settings: &mut rune::Runtime<State>, key: &str, frame: f64| {
        let (x, y) = settings
            .find(key)
            .unwrap_or_else(|| panic!("{key} theme card"));
        settings.pointer_down(x, y);
        settings.pointer_up(x, y);
        for step in 0..24 {
            settings.frame(frame + f64::from(step) / 60.0);
        }
    };
    let window_fill = |settings: &rune::Runtime<State>| {
        settings
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some("settings-window") && !element.exiting)
            .expect("settings-window element")
            .effective_fill
            .expect("settings window fill")
    };

    let mut rt = configured_runtime();
    rt.set_system_dark(true);
    rt.key(command_key(Key::Command(',')));
    rt.frame(0.5 / 60.0);

    rt.with_window("settings", |settings| {
        settings.set_system_dark(true);
        settings.frame(1.0 / 60.0);
        let (x, y) = settings
            .find("settings-nav-appearance")
            .expect("appearance nav row");
        settings.pointer_down(x, y);
        settings.pointer_up(x, y);
        settings.frame(1.5 / 60.0);

        let default_fill = window_fill(settings);

        // Editing the inactive light palette under System on a dark OS is silent: no chrome
        // change, no terminal theme event, just the remembered preference.
        settings.state.pending_theme_event = false;
        click_key(settings, "settings-theme-parchment", 0.1);
        assert_eq!(
            window_fill(settings),
            default_fill,
            "the inactive row leaves the chrome alone"
        );
        assert_eq!(settings.state.applied_dark, Some(true));
        assert_eq!(settings.state.config.theme, ThemeMode::System);
        assert_eq!(settings.state.config.light_theme, ThemeMode::Parchment);
        assert!(
            !settings.state.pending_theme_event,
            "inactive palette edits do not resync terminals"
        );

        click_key(settings, "settings-theme-lagoon", 0.6);
        let lagoon_fill = window_fill(settings);
        assert_ne!(
            lagoon_fill, default_fill,
            "the active dark palette retints the Settings window chrome"
        );

        // Same-brightness switches also move the chrome, not just the terminal.
        click_key(settings, "settings-theme-midnight", 1.1);
        let midnight_fill = window_fill(settings);
        click_key(settings, "settings-theme-lagoon", 1.6);
        assert_eq!(window_fill(settings), lagoon_fill);
        assert_ne!(
            midnight_fill, lagoon_fill,
            "Midnight and Lagoon are both dark but tint the chrome differently"
        );
        assert_ne!(
            midnight_fill, default_fill,
            "Midnight chrome differs from the neutral default"
        );
        assert_eq!(
            settings.state.config.theme,
            ThemeMode::System,
            "palette edits never leave System"
        );
    })
    .expect("settings shared window");
}

fn file_test_catalog() -> crate::config::theme_files::Catalog {
    crate::config::theme_files::Catalog::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/themes"),
    )
}

#[test]
fn settings_theme_file_cards_follow_the_system_rows_and_clear_on_builtin() {
    let click_key = |settings: &mut rune::Runtime<State>, key: &str, frame: f64| {
        let (x, y) = settings
            .find(key)
            .unwrap_or_else(|| panic!("{key} theme card"));
        settings.pointer_down(x, y);
        settings.pointer_up(x, y);
        settings.frame(frame);
    };

    let mut rt = configured_runtime();
    rt.set_system_dark(true);
    rt.state.theme_files = file_test_catalog();
    rt.key(command_key(Key::Command(',')));
    rt.frame(0.5 / 60.0);

    rt.with_window("settings", |settings| {
        settings.set_system_dark(true);
        settings.frame(1.0 / 60.0);
        let (x, y) = settings
            .find("settings-nav-appearance")
            .expect("appearance nav row");
        settings.pointer_down(x, y);
        settings.pointer_up(x, y);
        settings.frame(1.5 / 60.0);

        for key in [
            "settings-theme-file-linen.json",
            "settings-theme-file-harbor.toml",
        ] {
            assert!(settings.find(key).is_some(), "custom file card {key}");
        }
        assert!(settings.find("settings-theme-custom-footer").is_some());
        let [x, _, w, h] = element_rect(settings, "settings-themes-open-folder");
        assert!(
            h >= 28.0 && x + w <= 760.0,
            "the enlarged Open Folder button stays inside the window: {x}x{w}+{h}"
        );

        // The inactive light file is remembered without touching the dark terminal.
        let dark_bg = settings.state.panes[0].screen.default_bg;
        settings.state.pending_theme_event = false;
        click_key(settings, "settings-theme-file-linen.json", 2.0 / 60.0);
        assert_eq!(
            settings.state.config.light_theme_file.as_deref(),
            Some("linen.json")
        );
        assert_eq!(settings.state.config.theme, ThemeMode::System);
        assert_eq!(
            settings.state.panes[0].screen.default_bg, dark_bg,
            "the inactive custom file never resyncs the terminal"
        );
        assert!(
            !settings.state.pending_theme_event,
            "inactive file edits stay silent"
        );

        // The active dark file applies immediately, overriding even the built-in memory.
        click_key(settings, "settings-theme-file-harbor.toml", 2.5 / 60.0);
        assert_eq!(
            settings.state.panes[0].screen.default_bg,
            [17, 35, 49],
            "the active custom file repaints the pane"
        );
        assert_eq!(
            settings.state.config.dark_theme_file.as_deref(),
            Some("harbor.toml")
        );
    })
    .expect("settings shared window");

    // The OS flip to light applies the remembered custom light file.
    rt.set_system_dark(false);
    rt.frame(3.5 / 60.0);
    rt.frame(4.0 / 60.0);
    assert_eq!(rt.state.applied_dark, Some(false));
    assert_eq!(
        rt.state.panes[0].screen.default_bg,
        [250, 245, 235],
        "the OS flip applies the custom light file"
    );

    // Picking a built-in in the light row clears only that row's file.
    rt.with_window("settings", |settings| {
        settings.set_system_dark(false);
        settings.frame(4.5 / 60.0);
        settings.update(|_, tx| tx.scroll_into_view("settings-theme-parchment"));
        settings.frame(4.8 / 60.0);
        click_key(settings, "settings-theme-parchment", 5.0 / 60.0);
        assert_eq!(settings.state.config.light_theme_file, None);
        assert_eq!(
            settings.state.config.dark_theme_file.as_deref(),
            Some("harbor.toml"),
            "the dark row's file survives the light row's built-in pick"
        );
        assert_eq!(
            settings.state.panes[0].screen.default_bg,
            [255, 241, 214],
            "the built-in takes its row back"
        );
    })
    .expect("settings shared window");
}

#[test]
fn theme_file_reloads_update_panes_and_plugin_themes_keep_priority() {
    let mut rt = configured_runtime();
    rt.set_system_dark(true);
    rt.frame(0.0);
    rt.state
        .config
        .set_theme_file(true, String::from("harbor.toml"));
    rt.state
        .config
        .set_theme_file(false, String::from("linen.json"));

    rt.state.replace_theme_files(file_test_catalog());
    rt.frame(0.1);
    assert_eq!(
        rt.state.panes[0].screen.default_bg,
        [17, 35, 49],
        "the selected dark file applies"
    );

    // A same-filename edit reloads into the pane.
    let mut edited = file_test_catalog();
    edited.themes.get_mut("harbor.toml").unwrap().bg = [16, 32, 48];
    rt.state.replace_theme_files(edited);
    rt.frame(0.2);
    assert_eq!(rt.state.panes[0].screen.default_bg, [16, 32, 48]);

    // Deleting the file falls back to the built-in for that brightness.
    let mut deleted = file_test_catalog();
    deleted.themes.remove("harbor.toml");
    rt.state.replace_theme_files(deleted);
    rt.frame(0.3);
    assert_eq!(
        rt.state.panes[0].screen.default_bg,
        crate::config::theme::terminal_theme_bytes(true).1,
        "a deleted file falls back to the built-in dark palette"
    );

    // Re-adding the same file name picks it up again.
    rt.state.replace_theme_files(file_test_catalog());
    rt.frame(0.4);
    assert_eq!(rt.state.panes[0].screen.default_bg, [17, 35, 49]);

    // Editing the inactive light file is silent: no resync, no theme event.
    rt.state.pending_theme_event = false;
    let mut light_edit = file_test_catalog();
    light_edit.themes.get_mut("linen.json").unwrap().bg = [250, 240, 230];
    rt.state.replace_theme_files(light_edit);
    rt.frame(0.5);
    assert_eq!(rt.state.panes[0].screen.default_bg, [17, 35, 49]);
    assert!(
        !rt.state.pending_theme_event,
        "inactive file edits never emit theme changes"
    );

    // The file override also wins over a fixed built-in mode of the same brightness.
    rt.state.config.theme = ThemeMode::Midnight;
    rt.state.replace_theme_files(file_test_catalog());
    rt.frame(0.6);
    assert_eq!(
        rt.state.panes[0].screen.default_bg,
        [17, 35, 49],
        "the file overrides even a fixed built-in"
    );
    rt.state.config.theme = ThemeMode::System;

    // A matching plugin theme keeps priority over the file.
    let plugin = crate::config::theme::CustomTheme {
        name: String::from("plug"),
        dark: true,
        fg: [230, 230, 230],
        bg: [10, 10, 30],
        cursor: [230, 230, 230],
        selection: [40, 40, 80],
        ansi: [[40, 40, 40]; 16],
    };
    {
        let mut shared = rt.state.plugins.shared.borrow_mut();
        shared.themes.insert(String::from("plug"), plugin);
        shared.active_theme = Some(String::from("plug"));
    }
    rt.state.sync_configured_theme();
    rt.frame(0.65);
    assert_eq!(
        rt.state.panes[0].screen.default_bg,
        [10, 10, 30],
        "the plugin theme applies once active"
    );
    let mut recolored = file_test_catalog();
    recolored.themes.get_mut("harbor.toml").unwrap().bg = [1, 2, 3];
    rt.state.replace_theme_files(recolored);
    rt.frame(0.7);
    assert_eq!(
        rt.state.panes[0].screen.default_bg,
        [10, 10, 30],
        "the plugin theme wins over the custom file"
    );
}

#[test]
fn settings_solid_window_disables_blur_and_restores_saved_opacity() {
    let mut rt = configured_runtime();
    rt.set_system_dark(false);
    rt.update(|s, _| s.update_config(|config| config.opacity = 0.60));
    rt.frame(0.0);
    assert_eq!(rt.state.config.opacity, 0.60);
    assert!(!rt.state.config.solid_window);
    rt.frame(0.1);
    assert!(
        !rt.system_materials().is_empty(),
        "translucent windows keep a blurred material backdrop"
    );

    rt.key(command_key(Key::Command(',')));
    rt.frame(0.2);
    rt.with_window("settings", |settings| {
        settings.set_system_dark(false);
        settings.frame(0.3);
        let (x, y) = settings
            .find("settings-nav-appearance")
            .expect("appearance nav row");
        settings.pointer_down(x, y);
        settings.pointer_up(x, y);
        settings.frame(0.4);
        settings.update(|_, tx| tx.scroll_into_view("settings-row-solid-window"));
        settings.frame(0.5);
        let (x, y) = settings.find("solid-window").expect("solid window switch");
        settings.pointer_down(x, y);
        settings.pointer_up(x, y);
        settings.frame(0.6);
        assert!(settings.state.config.solid_window, "switch turns solid on");
        assert!(
            settings.system_materials().is_empty(),
            "solid Settings window drops the material"
        );
    })
    .expect("settings shared window");

    rt.frame(0.7);
    assert!(rt.state.config.solid_window);
    assert!(
        rt.system_materials().is_empty(),
        "solid main window drops the material"
    );
    assert_eq!(
        rt.state.config.terminal_opacity(),
        1.0,
        "solid windows render terminals opaque"
    );
    assert_eq!(
        rt.state.config.opacity, 0.60,
        "the saved opacity preference survives solid mode"
    );

    // A Settings window opened while solid starts opaque, without the material.
    rt.with_window("settings", |settings| {
        settings.key(command_key(Key::Command('w')));
        settings.frame(0.8);
    })
    .expect("settings shared window");
    rt.frame(0.85);
    assert!(
        rt.state.settings_window.is_none() || !rt.shared_window_keys().contains(&"settings"),
        "settings closed"
    );
    rt.key(command_key(Key::Command(',')));
    rt.frame(0.9);
    rt.with_window("settings", |settings| {
        settings.frame(0.95);
        assert!(
            settings.system_materials().is_empty(),
            "Settings opened while solid has no material"
        );
    })
    .expect("settings shared window");

    rt.with_window("settings", |settings| {
        settings.frame(1.0);
        let (x, y) = settings.find("solid-window").expect("solid window switch");
        settings.pointer_down(x, y);
        settings.pointer_up(x, y);
        settings.frame(1.1);
        assert!(
            !settings.state.config.solid_window,
            "switch turns solid off"
        );
        assert!(
            !settings.system_materials().is_empty(),
            "translucency restores the Settings material"
        );
    })
    .expect("settings shared window");

    rt.frame(1.2);
    assert!(!rt.state.config.solid_window);
    assert!(
        !rt.system_materials().is_empty(),
        "translucency restores the main material"
    );
    assert_eq!(rt.state.config.opacity, 0.60);
    assert!(rt.state.config.terminal_opacity() < 1.0);
}

#[test]
fn settings_stepper_supports_pointer_and_keyboard() {
    let mut rt = configured_runtime();
    rt.key(command_key(Key::Command(',')));
    rt.frame(0.5 / 60.0);

    rt.with_window("settings", |settings| {
        settings.frame(1.0 / 60.0);
        settings.update(|s, _| {
            s.settings_section = SettingsSection::Typography;
        });
        settings.frame(1.2 / 60.0);

        let original = settings.state.config.font_size;
        let (x, y) = settings
            .find("settings-font-size-increase")
            .expect("font size increase button");
        settings.pointer_down(x, y);
        settings.pointer_up(x, y);
        settings.frame(1.5 / 60.0);
        assert_eq!(
            settings.state.config.font_size,
            original + 1.0,
            "pointer steps the font size up"
        );

        settings.update(|_, tx| tx.focus("settings-font-size-decrease", true));
        settings.frame(1.7 / 60.0);
        settings.key(bare_key(Key::Enter));
        settings.frame(2.0 / 60.0);
        assert_eq!(
            settings.state.config.font_size, original,
            "Enter on the focused stepper steps the font size back down"
        );
    })
    .expect("settings shared window");
}
