use rune::AppSpec;

use crate::app::input::on_key;
use crate::app::poll::poll;
use crate::app::state::{Search, State};
use crate::config::TabLayout;
use crate::ui::settings;
use crate::{app::view::view, setup};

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

fn demo_chat_scene(s: &mut State, entries: Vec<crate::chat::ChatEntry>) {
    s.pane_mut().session.feed_demo();
    s.refresh();
    let mut chat =
        crate::chat::AgentChat::start("/bin/sh", &["-c", "sleep 30"], Some("/tmp"), "Claude", None)
            .expect("demo chat agent");
    chat.ready = true;
    chat.status = String::from("Ready");
    chat.tone = "success";
    chat.cwd = String::from("/tmp");
    chat.kind = Some(crate::ui::terminal::app_icon::AppKind::ClaudeCode);
    chat.options = vec![
        crate::chat::ChatOption {
            id: String::from("model"),
            name: String::from("Model"),
            category: String::from("model"),
            current: String::from("sonnet"),
            values: vec![
                crate::chat::ChatValue::new("sonnet", "Claude Sonnet 4.5"),
                crate::chat::ChatValue::new("opus", "Claude Opus 4.1"),
            ],
            legacy_model: false,
        },
        crate::chat::ChatOption {
            id: String::from("effort"),
            name: String::from("Thinking"),
            category: String::from("thought_level"),
            current: String::from("medium"),
            values: vec![
                crate::chat::ChatValue::new("low", "Low"),
                crate::chat::ChatValue::new("medium", "Medium"),
                crate::chat::ChatValue::new("high", "High"),
            ],
            legacy_model: false,
        },
    ];
    chat.entries = entries;
    s.pane_mut().chat = Some(chat);
    s.refresh();
}

/// The model picker open over a multi-provider catalog.
fn chat_models_scene(s: &mut State) {
    demo_chat_scene(s, Vec::new());
    let motion_id = s.pane().motion_id;
    if let Some(chat) = s.chat_mut(motion_id) {
        let models = [
            ("anthropic/claude-sonnet-4-5", "Claude Sonnet 4.5"),
            ("anthropic/claude-opus-4-1", "Claude Opus 4.1"),
            ("openai/gpt-5.1-codex", "GPT-5.1 Codex"),
            ("openai/gpt-5.1", "GPT-5.1"),
            ("google/gemini-3-pro", "Gemini 3 Pro"),
            ("opencode/big-pickle", "Big Pickle"),
            ("opencode/flint-1.1", "Flint 1.1"),
        ];
        chat.options[0].values = models
            .iter()
            .map(|(value, label)| crate::chat::ChatValue::new(*value, *label))
            .collect();
        chat.options[0].current = String::from(models[0].0);
        chat.recent_models = vec![String::from(models[0].0), String::from(models[2].0)];
    }
    s.model_query.focused = true;
    s.model_picker = Some(crate::ui::chat::model_picker::ModelPicker {
        chat: motion_id,
        active: 0,
    });
}

/// The history dropdown open over a chat with saved conversations.
fn chat_history_scene(s: &mut State) {
    demo_chat_scene(s, Vec::new());
    let dir = std::env::temp_dir().join("kern-scene-history");
    let _ = std::fs::remove_dir_all(&dir);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let entry = |text: &str, role: &'static str| crate::chat::ChatEntry {
        text: text.to_string(),
        role,
        tone: "neutral",
        badge: String::new(),
        kind: "note",
        detail: String::new(),
        streaming: false,
    };
    let sessions = [
        (
            "s-current",
            "Fix the duplicate history entry when switching chats",
            now - 40,
            "The save ran before session/load answered, so the old session id named the file.",
        ),
        (
            "s-2",
            "Add split pane support to chat windows",
            now - 60 * 60 * 3,
            "Each pane keeps its own composer and history.",
        ),
        (
            "s-3",
            "Polish the model picker",
            now - 60 * 60 * 26,
            "Tighten the rows and drop the floating hint text.",
        ),
        (
            "s-4",
            "Why does the agent exit with code 1 on resume?",
            now - 60 * 60 * 24 * 4,
            "The adapter expected the cwd to exist.",
        ),
        (
            "s-5",
            "Migrate the config to the new schema",
            now - 60 * 60 * 24 * 11,
            "Old keys are read once and rewritten.",
        ),
    ];
    for (session, title, updated, reply) in sessions {
        crate::chat::seed_history(
            &dir,
            session,
            title,
            updated,
            vec![entry(title, "user"), entry(reply, "agent")],
        );
    }
    let motion_id = s.pane().motion_id;
    if let Some(chat) = s.chat_mut(motion_id) {
        chat.attach_history_dir(dir);
        chat.history_menu = true;
        chat.history_selected = 1;
    }
    s.refresh();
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
    s.pane_mut()
        .session
        .feed(b"\x1b]7501;state=working:app=claude\x07");

    s.new_tab();
    s.pane_mut().title = String::from("codex");
    s.pane_mut().session.title = String::from("codex");
    s.pane_mut()
        .session
        .feed(b"\x1b]7501;state=done:app=codex\x07");

    s.new_tab();
    s.pane_mut().title = String::from("opencode");
    s.pane_mut().session.title = String::from("opencode");
    s.pane_mut()
        .session
        .feed(b"\x1b]7501;state=working:progress=65:app=opencode\x07");

    // Feeding OSC 7501 is synchronous; only the codex completion would notify.
    for pane in &mut s.panes {
        pane.session.take_status_notify();
    }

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
        crate::platform::git_status::GitStatus {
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
        crate::platform::git_status::GitStatus {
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

/// Pi's footer as it actually emits it: nerd-font PUA icons, the U+2718 dirty marker,
/// wide block glyphs in the context bar and truecolor/ansi mixes.
pub(crate) const PI_FOOTER: &str = "\x1b[34m\u{f07c} \x1b[35m~/Documents/Developer/Desktop/kern-terminal \x1b[34m\u{f418} main \x1b[90m[\x1b[31m\u{2718}1 \x1b[33m!1 \x1b[32m+26\x1b[90m] \x1b[32m\u{e7a8} \x1b[90m1.99.1 \u{f017} working 2m 18s \u{f04c5} ~106 tok/s\x1b[0m";
pub(crate) const PI_CONTEXT: &str = "\x1b[36m\u{f0c9}\x1b[0m [\x1b[32m\u{2588}\u{2588}\x1b[90m\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\x1b[0m] 13.3%";
pub(crate) const PI_MODEL: &str = "\x1b[35m\u{f0150} \x1b[0mgrok-4 \x1b[33m\u{f201} \x1b[0m12.4k tok in / 3.1k out \x1b[32m\u{f155}\x1b[0m0.0432";
pub(crate) const PI_EXTENSIONS: &str =
    "\x1b[90m\u{f1426} lint \u{f1426} fmt \u{f1426} mcp:3\x1b[0m";

pub(crate) fn spec() -> AppSpec<State> {
    rune::text::register_lazy_pua_fonts(&[include_bytes!(
        "../../assets/fonts/SymbolsNerdFontMono-Regular.ttf"
    )]);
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
            ("block-elements", |s: &mut State| {
                let blocks: String = ('\u{2580}'..='\u{259f}').collect();
                let prompt = format!(
                    "\x1b[?25l\x1b[48;2;202;208;218m{:74}\x1b[0m\r\n\x1b[38;2;202;208;218m{}\x1b[0m\r\n\r\n{blocks}\r\n",
                    "",
                    "\u{2580}".repeat(74)
                );
                s.pane_mut().session.feed(prompt.as_bytes());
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
            ("agent-icons", |s: &mut State| {
                let demo = |s: &mut State, command: &str| {
                    s.pane_mut()
                        .session
                        .set_demo_foreground_command(Some(command));
                    s.pane_mut().title = String::from(command);
                    s.pane_mut().session.title = String::from(command);
                };
                s.pane_mut().session.feed_demo();
                demo(s, "grok");
                for command in [
                    "agy",
                    "auggie",
                    "crush",
                    "junie",
                    "kilo",
                    "muse",
                    "hermes",
                    "qoder",
                    "pnpm exec vite",
                    "npx expo start",
                    "bunx next dev",
                    "uvx ruff check",
                ] {
                    s.new_tab();
                    demo(s, command);
                }
                s.select_group(0);
                s.refresh();
            }),
            ("plugin-panel", |s: &mut State| {
                s.pane_mut().session.feed_demo();
                s.plugin_panel = Some(crate::plugins::PluginPanelState::new(
                    crate::plugins::PanelSpec {
                        id: String::from("demo"),
                        plugin: String::from("agent-console"),
                        title: String::from("Pi · pane 0"),
                        lines: vec![
                            crate::plugins::PanelLine {
                                text: String::from("Pi · pane 0"),
                                role: String::from("note"),
                                ..crate::plugins::PanelLine::default()
                            },
                            crate::plugins::PanelLine {
                                text: String::from("fix the failing test in sidebar.rs"),
                                role: String::from("user"),
                                ..crate::plugins::PanelLine::default()
                            },
                            crate::plugins::PanelLine {
                                text: String::from("Reading src/tests/sidebar.rs"),
                                role: String::from("status"),
                                tone: String::from("info"),
                                badge: String::from("Working 42%"),
                                streaming: false,
                            },
                            crate::plugins::PanelLine {
                                text: String::from("The assertion counted the cwd suffix twice."),
                                streaming: true,
                                ..crate::plugins::PanelLine::default()
                            },
                            crate::plugins::PanelLine {
                                text: String::from("Tests pass - 419 green."),
                                role: String::from("status"),
                                tone: String::from("success"),
                                badge: String::from("Done"),
                                streaming: false,
                            },
                        ],
                        mode: String::from("frame"),
                        placeholder: String::from("Ask Pi, Enter sends…"),
                        hint: String::from("Enter sends · Esc closes"),
                        input: String::from("ship it"),
                        ..crate::plugins::PanelSpec::default()
                    },
                ));
                s.refresh();
            }),
            ("pi-footer", |s: &mut State| {
                let session = &mut s.pane_mut().session;
                session.resize(200, 50, 8, 17);
                let footer = format!(
                    "{PI_FOOTER}{}{PI_CONTEXT}\r\n{PI_MODEL}\r\n{PI_EXTENSIONS}\r\n",
                    " ".repeat(24)
                );
                session.feed(footer.as_bytes());
                s.refresh();
            }),
            ("chat", |s: &mut State| {
                let entry = |text: &str, role: &'static str| crate::chat::ChatEntry {
                    text: text.into(),
                    role,
                    tone: "neutral",
                    badge: String::new(),
                    kind: "other",
                    detail: String::new(),
                    streaming: false,
                };
                let entries = vec![
                    entry("Fix the failing sidebar test", "user"),
                    crate::chat::ChatEntry {
                        text: String::from("Let me look at the test and the code it covers."),
                        role: "thought",
                        ..entry("", "thought")
                    },
                    crate::chat::ChatEntry {
                        text: String::from("Read"),
                        role: "tool",
                        kind: "read",
                        detail: String::from("src/tests/sidebar.rs"),
                        badge: String::from("Done"),
                        ..entry("", "tool")
                    },
                    crate::chat::ChatEntry {
                        text: String::from("Edit"),
                        role: "tool",
                        kind: "edit",
                        detail: String::from("src/ui/sidebar.rs"),
                        badge: String::from("Done"),
                        ..entry("", "edit")
                    },
                    crate::chat::ChatEntry {
                        text: String::from("Run"),
                        role: "tool",
                        kind: "execute",
                        detail: String::from("cargo test sidebar"),
                        badge: String::from("Failed"),
                        ..entry("", "execute")
                    },
                    entry(
                        "The assertion counted the cwd suffix twice. I removed the duplicate check and re-ran the suite: all 437 tests pass.",
                        "agent",
                    ),
                ];
                demo_chat_scene(s, entries);
            }),
            ("chat-welcome", |s: &mut State| {
                demo_chat_scene(s, Vec::new());
            }),
            ("chat-models", chat_models_scene),
            ("chat-history", chat_history_scene),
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
            ("session-sidebar", |s: &mut State| {
                s.config.sidebar_width = 240.0;
                s.session_name = String::from("Kern-Terminal");
                s.session_order = vec![
                    String::from("Linen"),
                    String::from("Kern-Terminal"),
                    String::from("Stack-Sharing"),
                ];
                // Three live tabs in the current session.
                s.pane_mut().title = String::from("user@host:~/code/kern-terminal");
                s.pane_mut().session.title = String::from("user@host:~/code/kern-terminal");
                s.refresh();
                s.new_tab();
                s.pane_mut().title = String::from("pi - kern-terminal");
                s.pane_mut().session.title = String::from("pi - kern-terminal");
                s.new_tab();
                s.pane_mut().title = String::from("zsh");
                s.pane_mut().session.title = String::from("zsh");
                s.select_group(0);
                // Saved sessions render straight from the cache: ids repeat across
                // sessions exactly like real workspaces do.
                let saved =
                    |id: usize, pinned: bool, title: &str, icon: Option<&str>, panes: usize| {
                        crate::app::workspace::SavedTab {
                            id,
                            pinned,
                            title: Some(String::from(title)),
                            icon: icon.and_then(crate::ui::terminal::app_icon::AppKind::from_key),
                            panes: (0..panes)
                                .map(|_| crate::app::workspace::SavedPane {
                                    cwd: Some(String::from("/tmp/demo")),
                                    ..crate::app::workspace::SavedPane::default()
                                })
                                .collect(),
                            ..Default::default()
                        }
                    };
                s.cache_session(
                    "Linen",
                    vec![
                        saved(0, false, "Linen Landing Page", None, 1),
                        saved(1, false, "pi - Linen-GPUI", Some("pi"), 2),
                        saved(2, false, "Linen GPU/Extension", None, 1),
                    ],
                );
                s.cache_session(
                    "Stack-Sharing",
                    vec![
                        saved(0, true, "zsh - Downloads", None, 1),
                        saved(1, false, "pi - stack-sharing-site", Some("pi"), 1),
                    ],
                );
            }),
            ("settings", |s: &mut State| {
                rune::scene_window(settings::window_spec(s.config.solid_window));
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
                s.confirm_close = Some(crate::app::state::CloseTarget::Pane(
                    s.panes[s.active].motion_id,
                ));
            }),
            ("palette", |s: &mut State| {
                s.pane_mut().session.feed_demo();
                s.refresh();
                load_demo_plugins(s);
                s.open_palette();
            }),
            ("plugins-settings", |s: &mut State| {
                rune::scene_window(settings::window_spec(s.config.solid_window));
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
