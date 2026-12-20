//! kern: a terminal in Rune, with the VT side done by libghostty-vt.
//!
//! `session` owns a shell's pty and the terminal that interprets it, `screen` is the owned copy
//! of what the terminal shows. The app shell is split into state, input, theme, and UI modules.

mod config;
mod fsutil;
mod git_status;
mod history;
mod input;
mod ipc;
mod keymap;
mod pane_layout;
mod persistence;
mod platform;
mod plugins;
mod program_status;
mod resume;
mod screen;
mod session;
mod settings;
mod shell_integration;
mod state;
#[cfg(test)]
mod tests;
mod theme;
mod ui;
mod workspace;

use rune::tok::TextStyle;
use rune::{AppSpec, Cx, El, MenuItem, SystemMaterial, Tx, Waker, col, row, text};
use rune_kit::{Button, ControlSize, Kit, Toast, ToastRegion};

use crate::config::{ClipboardWrite, Config, SIDEBAR_MAX_W, SIDEBAR_MIN_W, TabLayout};
use crate::input::{on_ime, on_key, on_key_capture};
use crate::platform::notify;
use crate::program_status::ProgramSummary;
use crate::state::{Search, apply_config};
use crate::theme::{
    chrome_palette, color, color_to_srgb_u8, elevate_card, terminal_colors_with_custom,
};
use crate::ui::palette::command_palette;
use crate::ui::plugin_modal::plugin_modal;
use crate::ui::sidebar::{session_header, sidebar, sidebar_resize_handle, split_traffic_chrome};
use crate::ui::tab_bar::horizontal_tab_bar;
use crate::ui::terminal::{pane_grid, tui_surface_bg};

pub use state::State;
pub(crate) use ui::terminal::font;

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let system_dark = cx.system_dark();
    s.system_dark.set(Some(system_dark));
    let dark = s.effective_dark(system_dark);
    s.observed_dark.set(Some(dark));
    if s.applied_dark != Some(dark)
        && let Some(waker) = &s.waker
    {
        waker();
    }
    let k = Kit::neutral(dark);
    let colors = terminal_colors_with_custom(&k, dark, s.plugins.active_custom_theme().as_ref());
    let pal = chrome_palette(dark);

    let split = s
        .panes
        .iter()
        .filter(|pane| pane.group == s.active_group())
        .nth(1)
        .is_some();
    let pane_motion_instant = s.pane_motion_instant.get();

    let material = |root: El| {
        root.w_full()
            .h_full()
            .system_material(SystemMaterial::Sidebar)
            .fill(pal.sidebar_bg)
            .on_window_focus(|s: &mut State, focused, tx| {
                s.window_focused = focused;
                s.pane_mut().session.send_focus(focused);
                tx.live_only();
            })
    };

    let tui_rgb = if s.applied_dark == Some(dark) {
        tui_surface_bg(s.pane(), color_to_srgb_u8(colors.bg))
    } else {
        None
    };
    let opacity = s.config.opacity.clamp(0.60, 1.00);
    let effective_card_bg = tui_rgb.map(color).unwrap_or(pal.card_bg);
    let header_dark = tui_rgb
        .map(|[r, g, b]| (0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32) < 128.0)
        .unwrap_or(dark);
    let header_pal = chrome_palette(header_dark);
    let inset = cx.titlebar_inset();
    let horizontal = s.tab_layout() == TabLayout::Horizontal;
    let content = if split {
        if !horizontal && !s.config.sidebar {
            let mut content = col()
                .key("split-terminal")
                .w_full()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .min_h(0.0)
                .child(split_traffic_chrome(&pal, inset))
                .child(crate::ui::panes::pane_strip(s, &k, colors, pal, dark));
            if pane_motion_instant {
                content = content.transition(rune::Transition::none());
            }
            content
        } else {
            crate::ui::panes::pane_strip(s, &k, colors, pal, dark)
        }
    } else {
        let terminal = col()
            .key("terminal-area")
            .w_full()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .min_h(0.0)
            .padding(8.0)
            .child(pane_grid(s, s.active, &k, colors));
        let header_inset = (!horizontal && !s.config.sidebar).then_some(inset);
        let mut card = col()
            .key("card")
            .matched(format!("pane-surface-{}", s.pane().motion_id))
            .matched_crop()
            .motion(rune::tok::motion::SNAPPY)
            .w_full()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .min_h(0.0)
            .radius(10.0)
            .clip_rounded(10.0)
            .fill(effective_card_bg.alpha(opacity))
            .border(1.0, header_pal.card_border);
        if pane_motion_instant {
            card = card.transition(rune::Transition::none());
        }
        if !horizontal {
            card = card.child(session_header(s, &header_pal, header_dark, header_inset));
        }
        crate::ui::panes::single_pane_strip(
            s,
            elevate_card(card.child(terminal), &k, dark).h_full(),
        )
    };
    let content = if pane_motion_instant {
        content.instant_changes()
    } else {
        content
    };
    s.pane_motion_instant.set(false);

    // The window itself is a system material (a blurred backdrop); navigation and the terminal
    // card sit above it.
    let footer = crate::ui::status_bar::status_bar(s, dark);
    let mut root = if horizontal {
        let mut root = col()
            .key("root")
            .child(horizontal_tab_bar(s, &k, dark, inset))
            .child(
                col()
                    .key("body")
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .min_h(0.0)
                    .pr(6.0)
                    .pb(6.0)
                    .pl(6.0)
                    .child(content),
            );
        if let Some(footer) = footer {
            root = root.child(footer);
        }
        material(root)
    } else if s.config.sidebar {
        let sidebar_w = s.config.sidebar_width.clamp(SIDEBAR_MIN_W, SIDEBAR_MAX_W);
        let body = row()
            .key("main")
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .min_h(0.0)
            .child(sidebar(s, &k, dark, inset))
            .child(
                col()
                    .key("body")
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .h_full()
                    .py(6.0)
                    .pr(6.0)
                    .child(content),
            )
            .child(sidebar_resize_handle(pal).absolute(sidebar_w - 3.0, 0.0));
        let mut root = col().key("root").child(body);
        if let Some(footer) = footer {
            root = root.child(footer);
        }
        material(root)
    } else {
        let body = row()
            .key("main")
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .min_h(0.0)
            .child(
                col()
                    .key("body")
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .h_full()
                    .padding(6.0)
                    .child(content),
            );
        let mut root = col().key("root").child(body);
        if let Some(footer) = footer {
            root = root.child(footer);
        }
        material(root)
    };

    if let Some(search) = &s.search {
        let (index, count) = s.search_position();
        let pending = search.remaining > 0;
        let label = if search.query.is_empty() {
            String::from("Search…")
        } else if count == 0 {
            if pending {
                format!("{}   Searching…", search.query)
            } else {
                format!("{}   no results", search.query)
            }
        } else if pending {
            format!("{}   {}/{}…", search.query, index + 1, count)
        } else {
            format!("{}   {}/{}", search.query, index + 1, count)
        };
        let search_bar = row()
            .key("search")
            .absolute(
                s.panes[s.active].grid[0] + 12.0,
                s.panes[s.active].grid[1] + s.panes[s.active].grid[3] - 34.0,
            )
            .h(28.0)
            .px(10.0)
            .center_y()
            .radius(8.0)
            .fill(k.c.bg_base.alpha(0.96))
            .border(1.0, k.c.border_base)
            .child(
                text(label)
                    .font(TextStyle::new(12.0, 400.0))
                    .color(k.c.text_base),
            );
        root = root.child(k.elevate(search_bar, &k.elevation.floating));
    }
    if let Some(index) = s.confirm_close {
        let title = s
            .panes
            .get(index)
            .map(|pane| pane.title.clone())
            .unwrap_or_default();
        let (width, height) = cx.window_size();
        let dialog = col()
            .key("confirm-close")
            .absolute(
                ((width - 320.0) / 2.0).max(8.0),
                ((height - 150.0) / 2.0).max(8.0),
            )
            .w(320.0)
            .gap(10.0)
            .padding(16.0)
            .radius(10.0)
            .fill(k.c.bg_base)
            .border(1.0, k.c.border_base)
            .child(
                text(format!("Close “{title}”?"))
                    .font(TextStyle::new(13.0, 600.0))
                    .color(k.c.text_base),
            )
            .child(
                text("A command is still running in this tab.")
                    .font(TextStyle::new(11.5, 400.0))
                    .color(k.c.text_muted),
            )
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(col().grow(1.0))
                    .child(
                        Button::new("Cancel")
                            .control_size(ControlSize::Small)
                            .on_press(|s: &mut State| s.confirm_close = None)
                            .build(&k),
                    )
                    .child(
                        Button::new("Close")
                            .control_size(ControlSize::Small)
                            .on_press(|s: &mut State| s.confirm_close_pane())
                            .build(&k),
                    ),
            );
        root = root.child(k.elevate(dialog, &k.elevation.floating));
    }
    if s.palette.is_some() {
        let (width, height) = cx.window_size();
        let palette = command_palette(s, &k, width, height);
        root = root.child(k.elevate(palette, &k.elevation.floating));
    }
    if s.plugin_modal.is_some() {
        let (width, height) = cx.window_size();
        let modal = plugin_modal(s, &k, width, height);
        root = root.child(k.elevate(modal, &k.elevation.floating));
    }
    let overlays = if let Some((seq, msg, _)) = &s.notice {
        vec![
            ToastRegion::new()
                .pin(None, None, Some(20.0), Some(20.0))
                .toast(
                    Toast::new(format!("notice-{seq}"), msg.clone())
                        .width(200.0)
                        .build(&k),
                )
                .build(&k),
        ]
    } else {
        Vec::new()
    };
    rune_kit::root(root, overlays)
}

fn setup(s: &mut State, waker: Waker) {
    startup_mark("setup");
    // Startup IO belongs here rather than in `init`, which must stay instant.
    apply_config(s, LAUNCH_CONFIG.get().cloned().unwrap_or_else(Config::load));
    if let Some(dark) = s.applied_dark.or(s.observed_dark.get()) {
        s.sync_theme(dark);
    }
    // Scenes, snapshots, scripts and other tooling runs are throwaway imagery: no control
    // socket, no workspace IO, no shells — and so no session hosts, whatever the config says.
    if rune::is_headless() {
        return;
    }
    s.waker = Some(waker.clone());
    match ipc::Server::start(waker.clone()) {
        Ok(server) => s.ipc = Some(server),
        Err(err) => eprintln!("kern: control socket unavailable: {err}"),
    }
    // No control socket means another instance likely owns the workspace: loading it here
    // would attach to (and later overwrite) state that is not ours. Stay transient instead.
    let workspace = if s.config.restore_session && s.ipc.is_some() {
        workspace::Workspace::load()
    } else {
        None
    };
    match workspace {
        Some(workspace) => s.restore_workspace(workspace),
        None => s.start_pane_shell(0, None),
    }
    startup_mark("workspace");
    if s.config.plugins_enabled {
        s.plugins.init(waker.clone());
        // Startup effects are applied on the first `poll`, where a `Tx` exists.
    }
    startup_mark("setup_done");
}

fn notify_status(summary: &ProgramSummary) {
    let label = summary.label();
    let title = summary
        .title
        .clone()
        .or_else(|| summary.app.clone())
        .unwrap_or_else(|| label.clone());
    let body = summary.msg.clone().unwrap_or(label);
    notify(&title, &body);
}

fn poll(s: &mut State, t: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    s.history.refresh();
    let requests: Vec<ipc::Request> = s.ipc.as_ref().map(ipc::Server::drain).unwrap_or_default();
    for request in requests {
        let (response, animates_panes) = s.answer_ipc_with_motion(&request.line);
        let _ = request.reply.send(response);
        if animates_panes {
            tx.animated();
        }
        changed = true;
    }
    if s.settings_query != s.settings_edit.text {
        s.settings_query = s.settings_edit.text.clone();
        changed = true;
    }
    if s.restore_ready && s.restoring {
        s.restoring = s.restore_next();
        if s.restoring {
            tx.wake_after(std::time::Duration::from_millis(16));
        }
    }
    if !s.transparent {
        // A transparent window is what lets the system material behind it blur.
        tx.set_window_transparent(true);
        s.transparent = true;
    }
    if let Some(dark) = s.observed_dark.get()
        && s.applied_dark != Some(dark)
    {
        changed |= s.sync_theme(dark);
    }
    let active_group = s.active_group();
    let plugins_enabled = s.config.plugins_enabled;
    let compression_enabled = s.config.scrollback_compression;
    let compression_now = std::time::Instant::now();
    let mut compression_budget = true;
    let mut icon_changed = false;
    for i in 0..s.panes.len() {
        let group = s.panes[i].group;
        let icon_before = crate::ui::app_icon::pane_app_kind(&s.panes[i]);
        if plugins_enabled {
            s.panes[i].session.capture_plugin_output = s.plugins.wants_output_capture();
        }
        changed |= s.panes[i].session.refresh_foreground_command();
        let connecting = s.panes[i].session.persistent_connecting();
        let drained = s.panes[i].session.drain();
        // A connecting mirror that is now connected just received its snapshot: repaint it even
        // in a background tab and tell the host where focus really is. The replayed snapshot is
        // not fresh output, so it marks nothing unread and touches no output timestamps.
        let attached = connecting && s.panes[i].session.persistent_connected();
        if attached {
            s.panes[i]
                .session
                .send_focus(i == s.active && s.window_focused);
            s.panes[i].refresh_screen();
        }
        if drained {
            if i == s.active && STARTUP.get().is_some() {
                FIRST_OUTPUT.call_once(|| startup_mark("output"));
                if s.panes[i].session.prompt_started() {
                    FIRST_PROMPT.call_once(|| startup_mark("prompt"));
                }
            }
            changed = true;
            let inactive = group != active_group;
            let now = std::time::Instant::now();
            let meta = s
                .tabs
                .entry(group)
                .or_insert_with(|| crate::state::TabMeta {
                    custom_name: None,
                    pinned: false,
                    pin_changed: false,
                    last_activity: now,
                    last_output: None,
                    unread: false,
                });
            if !attached {
                meta.last_activity = now;
                if s.panes[i].session.foreground_command().is_some() {
                    meta.last_output = Some(now);
                } else {
                    meta.last_output = None;
                }
                if inactive {
                    meta.unread = true;
                }
            }
            if group == active_group {
                s.panes[i].refresh_screen();
            }
            if i == s.active {
                s.find_matches();
            }
        }
        if let Some(deadline) = s.panes[i].session.render_hold_deadline() {
            let now = std::time::Instant::now();
            if now >= deadline {
                s.panes[i].session.expire_render_hold();
                if group == active_group {
                    s.panes[i].refresh_screen();
                }
                changed = true;
            } else {
                tx.wake_after(deadline - now);
            }
        }
        if let Some(wait) = s.panes[i].session.tick_kitty_animations() {
            tx.wake_after(wait.max(std::time::Duration::from_millis(1)));
            if group == active_group {
                s.panes[i].refresh_screen();
            }
            changed = true;
        }
        if s.panes[i].session.take_history_cleared() {
            s.panes[i].selection = None;
            s.panes[i].block_selection = None;
            s.panes[i].hovered_prompt = None;
            s.panes[i].refresh_screen();
            if i == s.active {
                s.invalidate_search();
                s.find_matches();
            }
            changed = true;
        }
        if let Some(wait) = s.panes[i].session.poll_compression(
            compression_enabled,
            compression_now,
            &mut compression_budget,
        ) {
            tx.wake_after(wait);
        }
        // A mirror drain that hit its cap has more frames already queued behind it.
        if s.panes[i].session.output_pending() {
            tx.wake_after(std::time::Duration::from_millis(1));
        }
        // Link failures surface once, as fixed readable text inside the pane: the host's
        // error string never reaches the terminal, where control characters would be live.
        if let Some(err) = s.panes[i].session.take_persistent_error() {
            eprintln!("kern: persistent session: {}", err.escape_default());
            s.panes[i].session.feed(
                b"\x18\r\n[kern: session disconnected. Run kern-terminal sessions to list live sessions.]\r\n",
            );
            s.panes[i].refresh_screen();
            s.notify_action("Session disconnected", tx);
            changed = true;
        }
        let title = s.panes[i].session.title.clone();
        if title != s.panes[i].title {
            s.panes[i].title = title.clone();
            changed = true;
            if plugins_enabled {
                s.pending_plugin_events.push((
                    String::from("title_change"),
                    serde_json::json!({ "pane": i, "tab": group, "title": title }),
                ));
            }
        }
        let rang = s.panes[i].session.take_bell();
        // A bell is only unread outside the visible tab. Explicit blocked statuses are independent.
        let unread_bell = group != active_group && (s.panes[i].bell || rang);
        if s.panes[i].bell != unread_bell {
            s.panes[i].bell = unread_bell;
            changed = true;
        }
        if rang && plugins_enabled {
            s.pending_plugin_events.push((
                String::from("bell"),
                serde_json::json!({ "pane": i, "tab": group }),
            ));
        }
        if crate::ui::app_icon::pane_app_kind(&s.panes[i]) != icon_before {
            icon_changed = true;
        }
        if plugins_enabled {
            let cwd = s.panes[i].session.cwd().map(str::to_string);
            if cwd != s.panes[i].plugin_cwd {
                s.panes[i].plugin_cwd = cwd.clone();
                if let Some(cwd) = cwd {
                    s.pending_plugin_events.push((
                        String::from("cwd_change"),
                        serde_json::json!({ "pane": i, "tab": group, "cwd": cwd }),
                    ));
                }
            }
            if s.panes[i].session.take_prompt_started() {
                s.pending_plugin_events.push((
                    String::from("prompt_start"),
                    serde_json::json!({ "pane": i, "tab": group }),
                ));
            }
            for (code, body) in s.panes[i].session.take_custom_osc() {
                s.pending_plugin_events.push((
                    String::from("osc_custom"),
                    serde_json::json!({ "pane": i, "tab": group, "code": code, "body": body }),
                ));
            }
            let output = s.panes[i].session.take_plugin_output();
            if !output.is_empty() {
                s.pending_plugin_events.push((
                    String::from("output"),
                    serde_json::json!({
                        "pane": i,
                        "tab": group,
                        "text": String::from_utf8_lossy(&output),
                    }),
                ));
            }
        }
        if let Some(summary) = s.panes[i].session.take_status_notify() {
            if plugins_enabled {
                s.pending_plugin_events.push((
                    String::from("program_status"),
                    serde_json::json!({
                        "pane": i,
                        "tab": group,
                        "state": summary.label(),
                        "title": summary.title,
                        "app": summary.app,
                        "msg": summary.msg,
                    }),
                ));
            }
            if s.config.notifications && group != active_group {
                notify_status(&summary);
            }
        }
        if let Some((duration, code)) = s.panes[i].session.take_long_command()
            && s.config.notifications
            && group != active_group
        {
            let seconds = duration.as_secs_f32();
            let title = if code == 0 {
                "Command finished"
            } else {
                "Command failed"
            };
            notify(title, &format!("{seconds:.1}s · exit {code}"));
        }
        if i == s.active {
            if let Some(text) = s.panes[i].session.take_clipboard()
                && s.config.osc52_clipboard == ClipboardWrite::Allow
            {
                tx.copy(text);
                s.notify_action("Copied", tx);
                changed = true;
            }
            if let Some((title, body)) = s.panes[i].session.take_notify() {
                notify(&title, &body);
            }
        }
    }
    if let Some(waker) = &s.waker {
        changed |= s.git.poll(&s.panes, s.active, s.zoomed, waker, tx);
    }
    changed |= s.advance_search();
    if s.search.as_ref().is_some_and(|search| search.remaining > 0) {
        tx.wake_after(std::time::Duration::from_millis(1));
    }
    for (&group, meta) in &mut s.tabs {
        if let Some(at) = meta.last_output {
            let running = s
                .panes
                .iter()
                .any(|pane| pane.group == group && pane.session.foreground_command().is_some());
            if !running || at.elapsed() >= std::time::Duration::from_secs(4) {
                meta.last_output = None;
                changed = true;
            }
        }
    }
    if icon_changed {
        tx.animated();
    }
    if s.config.cursor_blink && s.pane().screen.cursor.is_some() {
        s.caret_opacity
            .set(if (t % 1.06) < 0.53 { 1.0 } else { 0.0 });
        let until_next_phase = (0.53 - (t % 0.53)).max(0.001);
        tx.wake_after(std::time::Duration::from_secs_f64(until_next_phase));
    } else {
        s.caret_opacity.set(1.0);
    }
    let title = s.pane().title.clone();
    if title != s.title {
        s.title = title;
        tx.set_title(s.title.clone());
    }
    if let Some((_, _, at)) = &s.notice {
        let elapsed = at.elapsed();
        let duration = std::time::Duration::from_millis(1600);
        if elapsed >= duration {
            s.notice = None;
            changed = true;
        } else {
            tx.wake_after(duration - elapsed);
        }
    }
    if s.config.plugins_enabled {
        if s.pending_theme_event {
            s.pending_theme_event = false;
            s.pending_plugin_events.push((
                String::from("theme_change"),
                serde_json::json!({ "dark": s.applied_dark.unwrap_or(true) }),
            ));
        }
        s.plugins.poll_async();
        let events = std::mem::take(&mut s.pending_plugin_events);
        let mut emitted = false;
        for (event, payload) in events {
            s.emit_plugin_event(&event, payload, tx);
            emitted = true;
        }
        let effects = s.plugins.take_effects();
        if !effects.is_empty() {
            s.apply_plugin_effects(effects, tx);
            emitted = true;
        }
        changed |= emitted;
    }
    changed
}

/// In-memory demo plugins for scenes and headless tests: nothing touches the filesystem.
pub(crate) fn load_demo_plugins(s: &mut State) {
    if s.plugins.plugins.contains_key("demo") {
        return;
    }
    let _ = s.plugins.load_inline(
        "demo",
        r#"
        kern.commands.register({
            id = "demo.hello",
            title = "Insert Hello",
            category = "Demo",
            run = function()
                local pane = kern.panes.active() or 0
                kern.panes.send_text(pane, "hello-from-plugin\n")
            end,
        })
        kern.ui.set_header_badge("demo-badge", { text = "demo", tone = "info" })
        kern.ui.set_sidebar_badge(0, "demo-sb", { text = "2", tone = "success" })
        kern.log.info("demo plugin ready")
        "#,
        &[crate::plugins::Permission::PtyWrite],
    );
}

fn sidebar_demo_scene(s: &mut State) {
    s.pane_mut().session.feed_demo();
    s.pane_mut().title = String::from("user@host:~/code/kern-terminal");
    s.pane_mut().session.title = String::from("user@host:~/code/kern-terminal");
    s.refresh();
    s.tab_meta_mut(0).pinned = true;
    s.tab_meta_mut(0).last_output = Some(std::time::Instant::now());

    s.new_tab();
    s.pane_mut().title = String::from("claude");
    s.pane_mut().session.title = String::from("claude");

    s.new_tab();
    s.pane_mut().title = String::from("codex");
    s.pane_mut().session.title = String::from("codex");

    s.new_tab();
    s.pane_mut().title = String::from("opencode");
    s.pane_mut().session.title = String::from("opencode");

    s.new_tab();
    s.pane_mut().title = String::from("pi");
    s.pane_mut().session.title = String::from("pi");
    s.pane_mut().bell = true;
    s.tab_meta_mut(4).unread = true;

    s.new_tab();
    s.pane_mut().title = String::from("devin");
    s.pane_mut().session.title = String::from("devin");

    s.new_tab();
    s.pane_mut().title = String::from("cargo test");
    s.pane_mut().session.title = String::from("cargo test");
    s.select_group(0);
}

/// Deterministic Git fixtures for the `git` and `git-split` scenes: a linked worktree with
/// divergence, a clean long-branch checkout, and a pane outside any repository.
fn git_scene_panes(s: &mut State, split: bool) {
    s.scene_tab_layout = Some(TabLayout::Horizontal);
    s.config.tab_layout = TabLayout::Horizontal;
    if split {
        s.split();
        s.split_below();
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| String::from("/Users/user"));
    let base = format!("{home}/Documents/Developer");
    let worktree_cwd = format!("{base}/kern-terminal-link");
    let main_cwd = format!("{base}/kern-terminal");
    let plain_cwd = format!("{base}/notes");
    s.git.insert_fixture(
        &worktree_cwd,
        crate::git_status::GitStatus {
            root: worktree_cwd.clone(),
            branch: Some(String::from("feature/git-badge")),
            head: String::from("a1b2c3d"),
            changed: 3,
            upstream: Some(String::from("origin/feature/git-badge")),
            divergence: Some((2, 1)),
            worktree: Some(String::from("kern-terminal-link")),
        },
    );
    s.git.insert_fixture(
        &main_cwd,
        crate::git_status::GitStatus {
            root: main_cwd.clone(),
            branch: Some(String::from(
                "feature/extremely-long-branch-name-for-truncation",
            )),
            head: String::from("e5f6a7b"),
            changed: 0,
            upstream: Some(String::from(
                "origin/feature/extremely-long-branch-name-for-truncation",
            )),
            divergence: Some((0, 0)),
            worktree: None,
        },
    );
    let cwds = if split {
        vec![worktree_cwd, main_cwd, plain_cwd]
    } else {
        vec![worktree_cwd]
    };
    for (pane, cwd) in s.panes.iter_mut().zip(cwds.iter().cycle()) {
        pane.session.seed_cwd(Some(cwd));
        pane.title = String::from("zsh");
        pane.session.title = String::from("zsh");
        pane.session.feed(
            b"~ $ git status --short\r\n M src/ui/git_badge.rs\r\n~ $ \x1b[32mready\x1b[0m\r\n",
        );
        pane.refresh_screen();
    }
    s.focus(0);
    s.refresh();
}

fn spec() -> AppSpec<State> {
    AppSpec::<State> {
        min_size: Some((320.0, 200.0)),
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
        scenes: &[
            ("demo", |s: &mut State| {
                s.pane_mut().session.feed_demo();
                s.refresh();
            }),
            ("commands", |s: &mut State| {
                let session = &mut s.pane_mut().session;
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
                s.refresh();
            }),
            ("history", |s: &mut State| {
                let mut bytes = Vec::new();
                for n in 0..120 {
                    bytes.extend_from_slice(format!("linha {n:03}\r\n").as_bytes());
                }
                s.pane_mut().session.feed(&bytes);
                s.refresh();
            }),
            ("split", |s: &mut State| {
                s.pane_mut().session.feed_demo();
                s.refresh();
                s.split();
                s.split();
            }),
            ("panes", |s: &mut State| {
                s.pane_mut().session.feed(
                    b"~/kern $ git status --short\r\n M src/pane_layout.rs\r\n M src/ui/panes.rs\r\n~/kern $ \x1b[32mready\x1b[0m\r\n",
                );
                s.refresh();
                s.split();
                s.pane_mut().session.feed(
                    b"$ cargo test --locked\r\nrunning 182 tests\r\ntest result: ok. 182 passed\r\n$ \x1b[32mdone\x1b[0m\r\n",
                );
                s.refresh();
                s.split_below();
                s.pane_mut().session.feed(
                    b"$ tail -f kern.log\r\n[12:04:11] pane layout settled\r\n[12:04:12] pty resize 80x24\r\n[12:04:13] watching plugins\r\n",
                );
                s.refresh();
            }),
            ("pane-cards", |s: &mut State| {
                s.scene_tab_layout = Some(TabLayout::Horizontal);
                s.config.tab_layout = TabLayout::Horizontal;
                s.split();
                s.split();
                s.split();
                s.split_below();
                s.focus(3);
                let home = std::env::var("HOME").unwrap_or_else(|_| String::from("/Users/user"));
                let project = |name: &str| format!("{home}/Documents/Developer/{name}");
                let samples = [
                    (
                        project("kern-terminal"),
                        String::from(
                            "~/Documents/Developer/kern-terminal $ git status --short\r\n M src/ui/pane_card.rs\r\n M src/ui/panes.rs\r\n~/Documents/Developer/kern-terminal $ \x1b[32mready\x1b[0m\r\n",
                        ),
                    ),
                    (
                        project("site"),
                        String::from(
                            "~/Documents/Developer/site $ git status\r\nOn branch main\r\nworking tree clean\r\n~/Documents/Developer/site $ \r\n",
                        ),
                    ),
                    (
                        project("api"),
                        String::from(
                            "~/Documents/Developer/api $ cargo check\r\n    Finished dev profile\r\n~/Documents/Developer/api $ \r\n",
                        ),
                    ),
                    (
                        project("infra"),
                        String::from(
                            "~/Documents/Developer/infra $ git log -1 --oneline\r\n7c089ba panes\r\n~/Documents/Developer/infra $ \r\n",
                        ),
                    ),
                    (
                        project("infra"),
                        String::from(
                            "~/Documents/Developer/infra $ tail -n 3 deploy.log\r\n12:04 build ok\r\n12:05 deploy ok\r\n~/Documents/Developer/infra $ \r\n",
                        ),
                    ),
                ];
                for (pane, (cwd, bytes)) in s.panes.iter_mut().zip(samples) {
                    pane.session.seed_cwd(Some(&cwd));
                    pane.title = String::from("zsh");
                    pane.session.title = String::from("zsh");
                    pane.session.feed(bytes.as_bytes());
                    pane.refresh_screen();
                }
                s.refresh();
            }),
            ("alt", |s: &mut State| {
                let mut bytes = Vec::new();
                for n in 0..120 {
                    bytes.extend_from_slice(format!("linha {n:03}\r\n").as_bytes());
                }
                bytes.extend_from_slice(b"\x1b[?1049h");
                for n in 0..10 {
                    bytes.extend_from_slice(format!("ALT {n}\r\n").as_bytes());
                }
                s.pane_mut().session.feed(&bytes);
                s.refresh();
            }),
            ("hsearch", |s: &mut State| {
                let mut bytes = Vec::new();
                for n in 0..120 {
                    bytes.extend_from_slice(format!("linha {n:03}\r\n").as_bytes());
                }
                s.pane_mut().session.feed(&bytes);
                s.search = Some(Search {
                    query: String::from("linha 010"),
                    ..Search::default()
                });
                s.refresh();
                s.next_match(true);
            }),
            ("theme", |s: &mut State| {
                s.pane_mut().session.feed(
                    b"\x1b[32m\xE2\x9E\x9C\x1b[0m  \x1b[36mkern-terminal\x1b[0m \x1b[34mgit:(\x1b[31mmain\x1b[34m)\x1b[0m \x1b[33m\xE2\x9C\x97\x1b[0m\r\n                      \x1b[31mred\x1b[0m \x1b[32mgreen\x1b[0m \x1b[33myellow\x1b[0m \x1b[34mblue\x1b[0m \x1b[35mmagenta\x1b[0m \x1b[36mcyan\x1b[0m\r\n                      \x1b[91mbright-red\x1b[0m \x1b[92mbright-green\x1b[0m \x1b[93mbright-yellow\x1b[0m\r\n                      \x1b[94mbright-blue\x1b[0m \x1b[95mbright-magenta\x1b[0m \x1b[96mbright-cyan\x1b[0m \x1b[90mmuted\x1b[0m\r\n",
                );
                s.refresh();
            }),
            ("sidebar", |s: &mut State| {
                sidebar_demo_scene(s);
            }),
            ("horizontal", |s: &mut State| {
                sidebar_demo_scene(s);
                s.scene_tab_layout = Some(TabLayout::Horizontal);
                s.config.tab_layout = TabLayout::Horizontal;
            }),
            ("git", |s: &mut State| {
                git_scene_panes(s, false);
            }),
            ("git-split", |s: &mut State| {
                git_scene_panes(s, true);
            }),
            ("settings", |s: &mut State| {
                rune::scene_window(settings::window_spec());
                s.pane_mut().session.feed(
                    b"\x1b[32mkern-terminal\x1b[0m \x1b[34mgit:(\x1b[31mmain\x1b[34m)\x1b[0m\r\n",
                );
                s.refresh();
            }),
            ("search", |s: &mut State| {
                s.pane_mut().session.feed_demo();
                s.search = Some(Search {
                    query: String::from("hello"),
                    ..Search::default()
                });
                s.refresh();
            }),
            ("confirm", |s: &mut State| {
                s.pane_mut().session.feed_demo();
                s.refresh();
                s.confirm_close = Some(s.active);
            }),
            ("palette", |s: &mut State| {
                s.pane_mut().session.feed_demo();
                s.refresh();
                load_demo_plugins(s);
                s.open_palette();
            }),
            ("plugins-settings", |s: &mut State| {
                rune::scene_window(settings::window_spec());
                load_demo_plugins(s);
                // A second demo entry stuck in pending approval, as a fresh Git install would be.
                let _ = s.plugins.load_inline(
                    "git-tools",
                    "kern.log.warn('git-tools awaiting approval')",
                    &[
                        crate::plugins::Permission::NetHttp,
                        crate::plugins::Permission::ProcessExec,
                    ],
                );
                if let Some(loaded) = s.plugins.plugins.get_mut("git-tools") {
                    loaded.status = crate::plugins::PluginStatus::PendingApproval;
                }
                let entry = s
                    .plugins
                    .registry
                    .plugins
                    .entry(String::from("git-tools"))
                    .or_default();
                entry.source = crate::plugins::manifest::PluginSource::Git {
                    url: String::from("https://github.com/example/git-tools.git"),
                    branch: None,
                    rev: None,
                    installed_at: None,
                };
                s.settings_section = settings::SettingsSection::Plugins;
                s.pane_mut().session.feed_demo();
                s.refresh();
            }),
        ],
        ..AppSpec::new("kern", (900.0, 560.0), State::new, view)
    }
}

fn menu_toggle_sidebar(s: &mut State, tx: &mut Tx) {
    s.toggle_sidebar(tx);
}

fn menu_sidebar_layout(s: &mut State, tx: &mut Tx) {
    s.set_tab_layout(TabLayout::Sidebar, tx);
}

fn menu_horizontal_layout(s: &mut State, tx: &mut Tx) {
    s.set_tab_layout(TabLayout::Horizontal, tx);
}

fn menu_toggle_tab_layout(s: &mut State, tx: &mut Tx) {
    s.toggle_tab_layout(tx);
}

static LAUNCH_CONFIG: std::sync::OnceLock<Config> = std::sync::OnceLock::new();
static STARTUP: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
static FIRST_OUTPUT: std::sync::Once = std::sync::Once::new();
static FIRST_PROMPT: std::sync::Once = std::sync::Once::new();

fn startup_mark(stage: &str) {
    if let Some(start) = STARTUP.get() {
        eprintln!("kern-startup {stage} {}", start.elapsed().as_micros());
    }
}

fn main() {
    // A session host is a headless subprocess owning one persistent pty; it must never
    // reach the CLI or graphics paths.
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--session-host")) {
        if let Err(err) = persistence::run_host() {
            eprintln!("kern: session host: {err}");
            std::process::exit(1);
        }
        return;
    }
    if std::env::var_os("KERN_STARTUP_TRACE").is_some() {
        STARTUP.get_or_init(std::time::Instant::now);
    }
    if let Some(code) = ipc::maybe_run_cli() {
        std::process::exit(code);
    }
    rune::prewarm_gpu();
    let saved_window = LAUNCH_CONFIG.get_or_init(Config::load).window;
    let app = rune::App::new(spec());
    let handle = app.handle();
    let mut app = app
        .on_window(|_| startup_mark("window"))
        .on_ready(move |_| {
            startup_mark("frame");
            handle.update(|s, tx| {
                s.restore_ready = true;
                if s.restoring {
                    tx.wake_after(std::time::Duration::from_millis(1));
                }
                if s.config.plugins_enabled && s.config.plugin_hot_reload {
                    s.plugins.start_watcher();
                }
            });
        })
        .titlebar(rune::Titlebar::new(46.0).traffic_lights(14.0, 19.0))
        .on_key_capture(on_key_capture)
        .on_ime(on_ime)
        .on_placement(state::remember_window_placement)
        .on_close(|s: &mut State, _tx: &mut Tx| s.save_workspace())
        .menu_item(
            MenuItem::new("Toggle Sidebar", menu_toggle_sidebar)
                .menu("View")
                .key_equivalent("mod+b".parse().unwrap()),
        )
        .menu_item(
            MenuItem::submenu(
                "Tab Layout",
                [
                    MenuItem::new("Sidebar", menu_sidebar_layout),
                    MenuItem::new("Horizontal Tabs", menu_horizontal_layout),
                    MenuItem::separator(),
                    MenuItem::new("Switch Tab Layout", menu_toggle_tab_layout)
                        .key_equivalent("mod+shift+b".parse().unwrap()),
                ],
            )
            .menu("View"),
        );
    if let Some(window) = saved_window {
        app = app.window_placement(state::saved_window_placement(window));
    }
    app.run();
}
