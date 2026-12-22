//! kern: a terminal in Rune, with the VT side done by libghostty-vt.
//!
//! `session` owns a shell's pty and the terminal that interprets it, `screen` is the owned copy
//! of what the terminal shows. The app shell is split into state, input, theme, and UI modules.

mod agent_chat;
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
mod poll;
mod program_status;
mod resume;
mod scenes;
mod screen;
mod server;
mod session;
mod settings;
mod shell_integration;
mod state;
#[cfg(test)]
mod tests;
mod theme;
mod theme_files;
mod ui;
mod view;
mod workspace;

use crate::config::{Config, TabLayout};
use crate::input::{on_ime, on_key_capture};
use crate::state::apply_config;
use rune::{MenuItem, Tx, Waker};

pub use state::State;
pub(crate) use ui::terminal::font;

fn setup(s: &mut State, waker: Waker) {
    startup_mark("setup");
    // Startup IO belongs here rather than in `init`, which must stay instant.
    apply_config(s, LAUNCH_CONFIG.get().cloned().unwrap_or_else(Config::load));
    if let Some(dir) = theme_files::directory() {
        s.theme_files = theme_files::Catalog::load(&dir);
    }
    s.sync_configured_theme();
    // Scenes, snapshots, scripts and other tooling runs are throwaway imagery: no control
    // socket, no workspace IO, no shells — and so no session hosts, whatever the config says.
    if rune::is_headless() {
        return;
    }
    s.waker = Some(waker.clone());
    // With persistent sessions the window attaches through the local server: it takes the
    // interactive lease, binds a private endpoint and checks out the shared workspace.
    // Without those settings, or when the server is unavailable, the window binds the
    // public socket itself as before.
    let mut checkout = None;
    if s.config.persistent_sessions && s.config.restore_session {
        match server::connect_desktop(waker.clone()) {
            Ok((endpoint, workspace)) => {
                s.ipc = Some(endpoint);
                checkout = Some(workspace);
            }
            Err(err) => eprintln!("kern: local server unavailable: {err}"),
        }
    }
    if s.ipc.is_none() {
        match ipc::Server::start(waker.clone()) {
            Ok(server) => s.ipc = Some(server),
            Err(err) => eprintln!("kern: control socket unavailable: {err}"),
        }
    }
    // No control socket means another instance likely owns the workspace: loading it here
    // would attach to (and later overwrite) state that is not ours. Stay transient instead.
    if s.config.persistent_sessions && s.ipc.is_some() {
        if s.config.session_supervisor {
            crate::persistence::ensure_supervisor_agent();
        }
        // Bring dead shell sessions back before restoring the workspace so saved pane ids
        // attach to their resurrected hosts instead of falling back to fresh shells.
        crate::persistence::ensure_sessions();
    }
    let workspace = if !s.config.restore_session {
        None
    } else if let Some(workspace) = checkout {
        workspace
    } else if s.ipc.is_some() {
        workspace::Workspace::load()
    } else {
        None
    };
    match workspace {
        Some(workspace) => s.restore_workspace(workspace),
        None => s.start_pane_shell(0, None),
    }
    if s.ipc.is_some() {
        s.load_session_catalog();
    }
    if s.config.restore_session && s.ipc.is_some() {
        s.auto_attach_sessions();
    }
    startup_mark("workspace");
    if s.config.plugins_enabled {
        s.plugins.init(waker.clone());
        // Startup effects are applied on the first `poll`, where a `Tx` exists.
    }
    startup_mark("setup_done");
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
    // The local server daemon: one broker owns the public socket and the shared backend.
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--kern-server")) {
        std::process::exit(server::run());
    }
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--session-supervisor")) {
        loop {
            persistence::ensure_sessions();
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
    }
    if std::env::var_os("KERN_STARTUP_TRACE").is_some() {
        STARTUP.get_or_init(std::time::Instant::now);
    }
    if let Some(code) = ipc::maybe_run_cli() {
        std::process::exit(code);
    }
    rune::prewarm_gpu();
    let config = LAUNCH_CONFIG.get_or_init(Config::load);
    let saved_window = config.window;
    let app = rune::App::new(scenes::spec())
        .window_options(rune::WindowOptions::default().transparent(!config.solid_window));
    let handle = app.handle();
    handle.set_color_scheme(config.theme.native_scheme());
    let appearance = handle.clone();
    let mut app = app
        .init(move || State {
            app_handle: Some(appearance),
            ..State::new()
        })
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
            MenuItem::new("Settings…", State::open_settings)
                .id("settings")
                .key_equivalent("mod+,".parse().unwrap())
                .keys_first(),
        )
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
