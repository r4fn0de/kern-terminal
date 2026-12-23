use rune::Tx;

use crate::app::state::State;
use crate::config::ClipboardWrite;
use crate::ipc;
use crate::platform::notify;
use crate::startup_mark;
use crate::terminal::program_status::ProgramSummary;
use crate::{FIRST_OUTPUT, FIRST_PROMPT, STARTUP};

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

/// Desktop notifications fire for background tabs and for any tab while the window is unfocused.
fn should_notify(enabled: bool, group: usize, active_group: usize, window_focused: bool) -> bool {
    enabled && (group != active_group || !window_focused)
}

pub(crate) fn poll(s: &mut State, t: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    s.history.refresh();
    // The native agent chats fold the agents' protocol lines back from their reader threads.
    if let Some(id) = s.pending_chat_focus.take()
        && s.panes
            .iter()
            .any(|pane| pane.motion_id == id && pane.chat.is_some())
    {
        tx.focus(format!("agent-chat-field-{id}"), false);
    }
    if std::mem::take(&mut s.pending_focus_blur) {
        tx.blur();
    }
    for pane in &mut s.panes {
        if let Some(chat) = &mut pane.chat
            && chat.poll()
        {
            changed = true;
        }
    }
    // Per-pane CPU/memory: apply the previous sample and start the next one off-thread so
    // `ps` never stalls a frame.
    if let Some(rx) = &s.usage_rx {
        match rx.try_recv() {
            Ok(samples) => {
                for (pid, cpu, rss) in samples {
                    for pane in &mut s.panes {
                        if pane.session.child_pid() == Some(pid) {
                            pane.cpu_percent = Some(cpu);
                            pane.rss_kb = Some(rss);
                            changed = true;
                        }
                    }
                }
                s.usage_rx = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => s.usage_rx = None,
        }
    }
    // Consume the previous sidebar sample before scheduling another one.
    if let Some(rx) = &s.sidebar_info_rx {
        match rx.try_recv() {
            Ok(infos) => {
                changed |= s.update_saved_session_icons(&infos);
                s.sidebar_info_rx = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => s.sidebar_info_rx = None,
        }
    }
    let sidebar_refresh = s.use_persistence()
        && s.config.sidebar
        && s.tab_layout() == crate::config::TabLayout::Sidebar
        && s.saved_sessions.iter().any(|(name, tabs)| {
            *name != s.session_name
                && tabs
                    .iter()
                    .flat_map(|tab| tab.panes.iter())
                    .any(|pane| pane.session_id.is_some())
        });
    if sidebar_refresh {
        // Host-info sampling runs on its own 500ms deadline, decoupled from the CPU
        // sampler: one worker in flight, never main-thread IO, and output activity
        // does not postpone it.
        const SIDEBAR_REFRESH: std::time::Duration = std::time::Duration::from_millis(500);
        let wait = s
            .last_sidebar_sample
            .map_or(std::time::Duration::ZERO, |at| {
                SIDEBAR_REFRESH.saturating_sub(at.elapsed())
            });
        if s.sidebar_info_rx.is_none() && wait.is_zero() {
            s.last_sidebar_sample = Some(std::time::Instant::now());
            tx.wake_after(SIDEBAR_REFRESH);
            let ids: std::collections::HashSet<String> = s
                .saved_sessions
                .iter()
                .filter(|(name, _)| **name != s.session_name)
                .flat_map(|(_, tabs)| tabs.iter())
                .flat_map(|tab| tab.panes.iter())
                .filter_map(|pane| pane.session_id.clone())
                .filter(|id| crate::persistence::valid_id(id))
                .collect();
            if !ids.is_empty() {
                let (sender, rx) = std::sync::mpsc::channel();
                s.sidebar_info_rx = Some(rx);
                let wake = s.waker.clone();
                std::thread::spawn(move || {
                    if let Ok(dir) = crate::persistence::session_dir() {
                        let infos = ids
                            .iter()
                            .filter_map(|id| {
                                crate::persistence::client::query_info_in(&dir, id)
                                    .ok()
                                    .filter(|info| info.id == *id)
                            })
                            .collect();
                        let _ = sender.send(infos);
                    }
                    if let Some(wake) = wake {
                        wake();
                    }
                });
            }
        } else if s.sidebar_info_rx.is_none() {
            tx.wake_after(wait);
        }
    }
    if s.usage_rx.is_none() && s.last_usage_sample.elapsed() >= std::time::Duration::from_secs(2) {
        s.last_usage_sample = std::time::Instant::now();
        let pids: Vec<u32> = s
            .panes
            .iter()
            .filter_map(|pane| pane.session.child_pid())
            .collect();
        if !pids.is_empty() {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(crate::platform::sample_process_usage(&pids));
            });
            s.usage_rx = Some(rx);
        }
    }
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
    // Themes-folder reloads arrive only while Settings is open; apply the latest scan.
    if let Some(watch) = &s.theme_files_watch {
        let mut latest = None;
        while let Ok(catalog) = watch.rx.try_recv() {
            latest = Some(catalog);
        }
        if let Some(catalog) = latest
            && catalog != s.theme_files
        {
            s.replace_theme_files(catalog);
            changed = true;
        }
    }
    if s.restore_ready && s.restoring {
        s.restoring = s.restore_next();
        if s.restoring {
            tx.wake_after(std::time::Duration::from_millis(16));
        }
    }
    // A transparent window is what lets the system material behind it blur; a solid window
    // is opaque again, in both directions as the setting changes.
    let transparent = !s.config.solid_window;
    if s.transparent != transparent {
        tx.set_window_transparent(transparent);
        s.transparent = transparent;
        changed = true;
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
    let mut auto_chat: Option<usize> = None;
    for i in 0..s.panes.len() {
        let group = s.panes[i].group;
        let icon_before = crate::ui::terminal::app_icon::pane_app_kind(&s.panes[i]);
        let progress_before = s.panes[i].session.osc_progress();
        if plugins_enabled {
            s.panes[i].session.capture_plugin_output = s.plugins.wants_output_capture();
        }
        changed |= s.panes[i].session.refresh_foreground_command();
        let connecting = s.panes[i].session.persistent_connecting();
        let drained = s.panes[i].session.drain();
        // Foreground frames are metadata — no output — but the busy state and command
        // drive icons, labels and plugins, so they must repaint the frame they land on.
        changed |= s.panes[i].session.take_foreground_changed();
        // A connecting mirror that is now connected just received its snapshot: repaint it even
        // in a background tab and tell the host where focus really is. The replayed snapshot is
        // not fresh output, so it marks nothing unread and touches no output timestamps.
        let attached = connecting && s.panes[i].session.persistent_connected();
        if attached {
            s.panes[i]
                .session
                .send_focus(i == s.active && s.window_focused);
            s.panes[i].refresh_screen();
            // Attaching to an already-finished session the user is looking at must not
            // resurrect a stale completion dot.
            if group == active_group
                && s.window_focused
                && matches!(
                    s.panes[i].session.tab_activity(),
                    Some(crate::terminal::program_status::TabActivity::Done)
                )
            {
                s.panes[i].session.acknowledge_program_status();
            }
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
                .or_insert_with(|| crate::app::state::TabMeta {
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
                b"\x18\r\n[kern: session disconnected. Run kern sessions to list live sessions.]\r\n",
            );
            s.panes[i].refresh_screen();
            s.notify_action("Session disconnected", tx);
            changed = true;
        }
        if let Some(command) = s.panes[i].session.take_command_start()
            && plugins_enabled
        {
            s.pending_plugin_events.push((
                String::from("command_start"),
                serde_json::json!({
                    "pane": i,
                    "tab": group,
                    "command": command,
                    "cwd": s.panes[i].session.cwd(),
                }),
            ));
        }
        let pane = &mut s.panes[i];
        if pane.session.title != pane.title {
            pane.title.clone_from(&pane.session.title);
            changed = true;
            if plugins_enabled {
                s.pending_plugin_events.push((
                    String::from("title_change"),
                    serde_json::json!({ "pane": i, "tab": group, "title": pane.title }),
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
        let icon_after = crate::ui::terminal::app_icon::pane_app_kind(&s.panes[i]);
        // Launching an ACP agent in the active pane opens the native chat instead of its TUI.
        if icon_before == crate::ui::terminal::app_icon::AppKind::Shell
            && crate::chat::acp_command(icon_after).is_some()
            && s.config.agents_as_chat
            && i == s.active
            && group == active_group
            && s.panes[i].session.child_pid().is_some()
            && !agent_help_invocation(s.panes[i].session.foreground_command())
            && s.chat_for_pane(i).is_none()
        {
            auto_chat = Some(i);
        }
        {
            // Recency fallback for agents without explicit status: real output only —
            // snapshot replays never count — with the dot limited to unseen output.
            let progress_after = s.panes[i].session.osc_progress();
            let progress_cleared = matches!(
                progress_before,
                Some((
                    ghostty_vt::terminal::ProgressState::Set
                        | ghostty_vt::terminal::ProgressState::Indeterminate,
                    _
                ))
            ) && progress_after.is_none();
            let finished = !attached
                && icon_before.is_agent()
                && (progress_cleared
                    || (icon_after == crate::ui::terminal::app_icon::AppKind::Shell
                        && s.panes[i].agent_output.is_some()));
            let seen = group == active_group && s.window_focused;
            let (activity_changed, wake) = s.panes[i].update_agent_activity(
                compression_now,
                drained && !attached,
                icon_after.is_agent(),
                finished,
                seen,
            );
            if activity_changed {
                changed = true;
            }
            if let Some(wait) = wake {
                tx.wake_after(wait);
            }
        }
        if icon_after != icon_before {
            icon_changed = true;
            changed = true;
            if icon_before.is_agent()
                && icon_after == crate::ui::terminal::app_icon::AppKind::Shell
                && should_notify(
                    s.config.notifications,
                    group,
                    active_group,
                    s.window_focused,
                )
            {
                notify(
                    &format!("{} finished", icon_before.display_name()),
                    &s.panes[i].title,
                );
            }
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
            if should_notify(
                s.config.notifications,
                group,
                active_group,
                s.window_focused,
            ) {
                notify_status(&summary);
            }
        }
        if let Some((duration, code)) = s.panes[i].session.take_long_command()
            && should_notify(
                s.config.notifications,
                group,
                active_group,
                s.window_focused,
            )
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
                changed = true;
            }
            if let Some((title, body)) = s.panes[i].session.take_notify() {
                notify(&title, &body);
            }
        }
    }
    if auto_chat == Some(s.active) {
        s.open_agent_chat(tx);
        changed = true;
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
    let title = s.pane().live_title();
    if title != s.title {
        s.title = title.to_owned();
        tx.set_title(s.title.clone());
    }
    if let Some((_, _, at, _)) = &s.notice {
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

/// `codex --help`, `omp --version`: a help run is not an interactive session.
fn agent_help_invocation(command: Option<&str>) -> bool {
    command.is_some_and(|command| {
        command
            .split_whitespace()
            .any(|arg| matches!(arg, "--help" | "-h" | "--version" | "-V" | "help"))
    })
}

#[cfg(test)]
mod tests {
    use super::{agent_help_invocation, should_notify};

    #[test]
    fn help_and_version_runs_stay_in_the_terminal() {
        assert!(agent_help_invocation(Some("codex --help")));
        assert!(agent_help_invocation(Some("omp --version")));
        assert!(!agent_help_invocation(Some("codex")));
        assert!(!agent_help_invocation(None));
    }

    #[test]
    fn notifications_fire_for_background_tabs_or_unfocused_windows() {
        assert!(!should_notify(false, 0, 0, false));
        assert!(!should_notify(true, 0, 0, true));
        assert!(should_notify(true, 1, 0, true));
        assert!(should_notify(true, 0, 0, false));
    }
}
