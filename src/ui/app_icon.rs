use rune::{Color, El, Icon, LineCap, Shadow, Shape, canvas, col, icon};

use crate::plugins::AppIconReg;

use crate::theme::color;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum AppKind {
    ClaudeCode,
    Codex,
    OpenCode,
    Devin,
    Pi,
    Gemini,
    Amp,
    Aider,
    Cursor,
    Copilot,
    Ollama,
    Cline,
    Antigravity,
    Goose,
    Kimi,
    Kiro,
    Neovim,
    Git,
    Tmux,
    Monitor,
    Cargo,
    Node,
    Python,
    Go,
    Docker,
    Database,
    Ssh,
    Build,
    Shell,
}

impl AppKind {
    fn key(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
            Self::Devin => "devin",
            Self::Pi => "pi",
            Self::Gemini => "gemini",
            Self::Amp => "amp",
            Self::Aider => "aider",
            Self::Cursor => "cursor",
            Self::Copilot => "copilot",
            Self::Ollama => "ollama",
            Self::Cline => "cline",
            Self::Antigravity => "antigravity",
            Self::Goose => "goose",
            Self::Kimi => "kimi",
            Self::Kiro => "kiro",
            Self::Neovim => "neovim",
            Self::Git => "git",
            Self::Tmux => "tmux",
            Self::Monitor => "monitor",
            Self::Cargo => "cargo",
            Self::Node => "node",
            Self::Python => "python",
            Self::Go => "go",
            Self::Docker => "docker",
            Self::Database => "database",
            Self::Ssh => "ssh",
            Self::Build => "build",
            Self::Shell => "shell",
        }
    }
}

fn python_token(token: &str) -> bool {
    token == "python"
        || token.strip_prefix("python").is_some_and(|version| {
            !version.is_empty()
                && version.chars().all(|c| c.is_ascii_digit() || c == '.')
                && version.chars().next().is_some_and(|c| c.is_ascii_digit())
        })
}

fn token_kind(token: &str) -> Option<AppKind> {
    match token {
        "claude" | ".claude" | "claude-code" | "claude-cli" => Some(AppKind::ClaudeCode),
        "codex" | ".codex" | "codex-cli" => Some(AppKind::Codex),
        "opencode" | "open-code" => Some(AppKind::OpenCode),
        "devin" => Some(AppKind::Devin),
        "pi" | ".pi" | "pi-tui" | "pi-coding-agent" => Some(AppKind::Pi),
        "gemini" | "gemini-cli" => Some(AppKind::Gemini),
        "amp" => Some(AppKind::Amp),
        "aider" => Some(AppKind::Aider),
        "cursor-agent" => Some(AppKind::Cursor),
        "copilot" => Some(AppKind::Copilot),
        "ollama" => Some(AppKind::Ollama),
        "cline" => Some(AppKind::Cline),
        "antigravity" | "google-antigravity" => Some(AppKind::Antigravity),
        "goose" => Some(AppKind::Goose),
        "kimi" | "kimi-cli" => Some(AppKind::Kimi),
        "kiro" | "kiro-cli" => Some(AppKind::Kiro),
        "nvim" | "neovim" | "vim" | "vi" | "hx" | "helix" | "nano" | "emacs" => {
            Some(AppKind::Neovim)
        }
        "git" | "lazygit" | "tig" | "gh" | "jj" => Some(AppKind::Git),
        "tmux" | "zellij" | "screen" => Some(AppKind::Tmux),
        "htop" | "btop" | "top" | "bottom" | "glances" => Some(AppKind::Monitor),
        "cargo" | "rustc" | "rustup" => Some(AppKind::Cargo),
        "node" | "nodejs" | "bun" | "deno" | "npm" | "npx" | "pnpm" | "yarn" | "vite" | "next"
        | "tsx" => Some(AppKind::Node),
        "uv" | "pytest" | "pip" | "ipython" | "ruff" => Some(AppKind::Python),
        "go" | "dlv" | "golangci-lint" => Some(AppKind::Go),
        "docker" | "docker-compose" | "orbctl" | "podman" | "lazydocker" | "kubectl" | "k9s"
        | "helm" | "terraform" => Some(AppKind::Docker),
        "psql" | "sqlite3" | "mysql" | "mongosh" | "redis-cli" | "pgcli" => Some(AppKind::Database),
        "ssh" | "mosh" | "scp" | "rsync" | "tailscale" => Some(AppKind::Ssh),
        "make" | "cmake" | "just" | "bazel" | "nix" | "brew" => Some(AppKind::Build),
        _ if python_token(token) => Some(AppKind::Python),
        _ => None,
    }
}

fn agent_kind(token: &str) -> Option<AppKind> {
    match token_kind(token) {
        Some(
            kind @ (AppKind::ClaudeCode
            | AppKind::Codex
            | AppKind::OpenCode
            | AppKind::Devin
            | AppKind::Pi
            | AppKind::Gemini
            | AppKind::Amp
            | AppKind::Aider
            | AppKind::Cursor
            | AppKind::Copilot
            | AppKind::Cline
            | AppKind::Antigravity
            | AppKind::Goose
            | AppKind::Kimi
            | AppKind::Kiro),
        ) => Some(kind),
        _ => None,
    }
}

fn tokens(value: &str) -> Vec<String> {
    value
        .split(|c: char| c.is_whitespace() || c == '/' || c == '\\')
        .map(|token| {
            token.trim_matches(|c| {
                matches!(
                    c,
                    '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';'
                )
            })
        })
        .filter(|token| !token.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

fn detect_in_text(value: &str) -> Option<AppKind> {
    let tokens = tokens(value);
    if let Some(kind) = tokens.iter().find_map(|token| agent_kind(token)) {
        return Some(kind);
    }
    tokens.iter().find_map(|token| token_kind(token))
}

pub(crate) fn detect_app(osc_app: Option<&str>, fg_cmd: Option<&str>, title: &str) -> AppKind {
    if let Some(kind) = osc_app.and_then(|app| {
        let app = app.to_ascii_lowercase();
        token_kind(&app)
    }) {
        return kind;
    }
    if let Some(kind) = fg_cmd.and_then(detect_in_text) {
        return kind;
    }
    detect_in_text(title).unwrap_or(AppKind::Shell)
}

static CLAUDE_ICON: Icon = Icon::svg("claude", include_str!("../../assets/icons/claude-code.svg"));
static CODEX_ICON: Icon = Icon::svg("codex", include_str!("../../assets/icons/codex-icon.svg"));
static OPENCODE_ICON: Icon = Icon::svg(
    "opencode",
    include_str!("../../assets/icons/opencode-icon.svg"),
);
static DEVIN_ICON: Icon = Icon::svg("devin", include_str!("../../assets/icons/devin-icon.svg"));
static PI_ICON: Icon = Icon::svg("pi", include_str!("../../assets/icons/pi-dev.svg"));
static GEMINI_ICON: Icon = Icon::svg("gemini", include_str!("../../assets/icons/gemini.svg"));
static AMP_ICON: Icon = Icon::svg("amp", include_str!("../../assets/icons/amp.svg"));
static AIDER_ICON: Icon = Icon::svg("aider", include_str!("../../assets/icons/aider.svg"));
static CURSOR_ICON: Icon = Icon::svg("cursor", include_str!("../../assets/icons/cursor.svg"));
static COPILOT_ICON: Icon = Icon::svg("copilot", include_str!("../../assets/icons/copilot.svg"));
static OLLAMA_ICON: Icon = Icon::svg("ollama", include_str!("../../assets/icons/ollama.svg"));
static CLINE_ICON: Icon = Icon::svg("cline", include_str!("../../assets/icons/cline.svg"));
static ANTIGRAVITY_ICON: Icon = Icon::svg(
    "antigravity",
    include_str!("../../assets/icons/google-antigravity-icon.svg"),
);
static GOOSE_ICON: Icon = Icon::svg("goose", include_str!("../../assets/icons/goose-icon.svg"));
static KIMI_ICON: Icon = Icon::svg("kimi", include_str!("../../assets/icons/kimi-icon.svg"));
static KIRO_ICON: Icon = Icon::svg("kiro", include_str!("../../assets/icons/kiro-icon.svg"));
static NEOVIM_ICON: Icon = Icon::svg("neovim", include_str!("../../assets/icons/neovim.svg"));
static GIT_ICON: Icon = Icon::svg("git", include_str!("../../assets/icons/git.svg"));
static TMUX_ICON: Icon = Icon::svg("tmux", include_str!("../../assets/icons/tmux.svg"));
static MONITOR_ICON: Icon = Icon::svg("monitor", include_str!("../../assets/icons/monitor.svg"));
static CARGO_ICON: Icon = Icon::svg("cargo", include_str!("../../assets/icons/rust.svg"));
static NODE_ICON: Icon = Icon::svg("node", include_str!("../../assets/icons/nodejs.svg"));
static PYTHON_ICON: Icon = Icon::svg("python", include_str!("../../assets/icons/python.svg"));
static GO_ICON: Icon = Icon::svg("go", include_str!("../../assets/icons/golang.svg"));
static DOCKER_ICON: Icon = Icon::svg("docker", include_str!("../../assets/icons/docker.svg"));
static DATABASE_ICON: Icon = Icon::svg(
    "database",
    include_str!("../../assets/icons/postgresql.svg"),
);
static SSH_ICON: Icon = Icon::svg("ssh", include_str!("../../assets/icons/ssh.svg"));
static BUILD_ICON: Icon = Icon::svg("build", include_str!("../../assets/icons/build.svg"));
static SHELL_ICON: Icon = Icon::svg("shell", include_str!("../../assets/icons/terminal.svg"));

#[cfg(test)]
const ALL_APP_KINDS: &[AppKind] = &[
    AppKind::ClaudeCode,
    AppKind::Codex,
    AppKind::OpenCode,
    AppKind::Devin,
    AppKind::Pi,
    AppKind::Gemini,
    AppKind::Amp,
    AppKind::Aider,
    AppKind::Cursor,
    AppKind::Copilot,
    AppKind::Ollama,
    AppKind::Cline,
    AppKind::Antigravity,
    AppKind::Goose,
    AppKind::Kimi,
    AppKind::Kiro,
    AppKind::Neovim,
    AppKind::Git,
    AppKind::Tmux,
    AppKind::Monitor,
    AppKind::Cargo,
    AppKind::Node,
    AppKind::Python,
    AppKind::Go,
    AppKind::Docker,
    AppKind::Database,
    AppKind::Ssh,
    AppKind::Build,
    AppKind::Shell,
];

fn icon_for(kind: AppKind) -> &'static Icon {
    match kind {
        AppKind::ClaudeCode => &CLAUDE_ICON,
        AppKind::Codex => &CODEX_ICON,
        AppKind::OpenCode => &OPENCODE_ICON,
        AppKind::Devin => &DEVIN_ICON,
        AppKind::Pi => &PI_ICON,
        AppKind::Gemini => &GEMINI_ICON,
        AppKind::Amp => &AMP_ICON,
        AppKind::Aider => &AIDER_ICON,
        AppKind::Cursor => &CURSOR_ICON,
        AppKind::Copilot => &COPILOT_ICON,
        AppKind::Ollama => &OLLAMA_ICON,
        AppKind::Cline => &CLINE_ICON,
        AppKind::Antigravity => &ANTIGRAVITY_ICON,
        AppKind::Goose => &GOOSE_ICON,
        AppKind::Kimi => &KIMI_ICON,
        AppKind::Kiro => &KIRO_ICON,
        AppKind::Neovim => &NEOVIM_ICON,
        AppKind::Git => &GIT_ICON,
        AppKind::Tmux => &TMUX_ICON,
        AppKind::Monitor => &MONITOR_ICON,
        AppKind::Cargo => &CARGO_ICON,
        AppKind::Node => &NODE_ICON,
        AppKind::Python => &PYTHON_ICON,
        AppKind::Go => &GO_ICON,
        AppKind::Docker => &DOCKER_ICON,
        AppKind::Database => &DATABASE_ICON,
        AppKind::Ssh => &SSH_ICON,
        AppKind::Build => &BUILD_ICON,
        AppKind::Shell => &SHELL_ICON,
    }
}

fn badge_colors(kind: AppKind, dark: bool) -> (Color, Color) {
    let white = Color::WHITE;
    match kind {
        AppKind::ClaudeCode => (color([217, 119, 87]), white),
        AppKind::Codex => (color(if dark { [27, 28, 32] } else { [24, 25, 29] }), white),
        AppKind::OpenCode => (color([30, 30, 34]), white),
        AppKind::Devin => (color([242, 241, 237]), color([20, 20, 22])),
        AppKind::Pi => (color([242, 241, 237]), color([20, 20, 22])),
        AppKind::Gemini => (color([88, 101, 242]), white),
        AppKind::Amp => (color([238, 138, 38]), white),
        AppKind::Aider => (color([218, 75, 96]), white),
        AppKind::Cursor => (color([83, 91, 105]), white),
        AppKind::Copilot => (color([36, 41, 47]), white),
        AppKind::Ollama => (color([242, 242, 245]), color([24, 24, 27])),
        AppKind::Cline => (color([15, 118, 110]), white),
        AppKind::Antigravity => (color([37, 99, 235]), white),
        AppKind::Goose => (color([51, 65, 85]), white),
        AppKind::Kimi => (color([17, 24, 39]), white),
        AppKind::Kiro => (color([124, 58, 237]), white),
        AppKind::Neovim => (color([45, 157, 91]), white),
        AppKind::Git => (color([232, 78, 49]), white),
        AppKind::Tmux => (color([43, 158, 75]), white),
        AppKind::Monitor => (color([124, 92, 230]), white),
        AppKind::Cargo => (color([217, 98, 54]), white),
        AppKind::Node => (color([78, 154, 67]), white),
        AppKind::Python => (color([52, 112, 162]), white),
        AppKind::Go => (color([0, 153, 189]), white),
        AppKind::Docker => (color([29, 143, 225]), white),
        AppKind::Database => (color([51, 103, 145]), white),
        AppKind::Ssh => (color([14, 116, 144]), white),
        AppKind::Build => (color([184, 115, 51]), white),
        AppKind::Shell => (
            if dark {
                Color::WHITE.alpha(0.10)
            } else {
                Color::BLACK.alpha(0.07)
            },
            if dark {
                Color::WHITE.alpha(0.76)
            } else {
                Color::BLACK.alpha(0.62)
            },
        ),
    }
}

fn hex_color(input: &str, fallback: [u8; 3]) -> Color {
    let hex = input.trim().trim_start_matches('#');
    let parse = || {
        if hex.len() != 6 {
            return None;
        }
        let r = u8::from_str_radix(hex.get(0..2)?, 16).ok()?;
        let g = u8::from_str_radix(hex.get(2..4)?, 16).ok()?;
        let b = u8::from_str_radix(hex.get(4..6)?, 16).ok()?;
        Some([r, g, b])
    };
    color(parse().unwrap_or(fallback))
}

fn badge_sheen(shell: bool, light_surface: bool, dark: bool) -> [(f32, Color); 3] {
    if shell {
        [
            (0.0, Color::WHITE.alpha(if dark { 0.08 } else { 0.28 })),
            (0.5, Color::TRANSPARENT),
            (1.0, Color::BLACK.alpha(if dark { 0.08 } else { 0.05 })),
        ]
    } else if light_surface {
        [
            (0.0, Color::WHITE.alpha(0.35)),
            (0.5, Color::TRANSPARENT),
            (1.0, Color::BLACK.alpha(0.07)),
        ]
    } else {
        [
            (0.0, Color::WHITE.alpha(0.18)),
            (0.48, Color::WHITE.alpha(0.03)),
            (1.0, Color::BLACK.alpha(0.18)),
        ]
    }
}

/// A plugin-registered app icon: its svg path glyph on a tinted rounded badge, drawn in
/// the same visual language as the built-in `app_icon`.
pub(crate) fn custom_app_icon(reg: &AppIconReg, size: f32, dark: bool) -> El {
    let background = reg
        .bg
        .as_deref()
        .map(|hex| hex_color(hex, [80, 80, 90]))
        .unwrap_or(if dark {
            Color::WHITE.alpha(0.10)
        } else {
            Color::BLACK.alpha(0.07)
        });
    let glyph = reg
        .color
        .as_deref()
        .map(|hex| hex_color(hex, [235, 235, 240]))
        .unwrap_or(if dark {
            Color::WHITE.alpha(0.82)
        } else {
            Color::BLACK.alpha(0.68)
        });
    let shape = if reg.svg_path.is_empty() {
        Shape::new().rounded_rect([3.0, 3.0, 8.0, 8.0], 2.0, glyph)
    } else {
        Shape::new().stroke_svg(&reg.svg_path, 1.3, LineCap::Round, glyph)
    };
    col()
        .key(format!("plugin-icon-{}-{}", reg.plugin, reg.id))
        .w(size)
        .h(size)
        .center()
        .radius(5.5)
        .fill(background)
        .linear_gradient(
            std::f32::consts::PI,
            badge_sheen(reg.bg.is_none(), false, dark),
        )
        .border_gradient(1.0, Color::WHITE.alpha(0.24), Color::BLACK.alpha(0.22))
        .box_shadow(Shadow {
            x: 0.0,
            y: 1.0,
            blur: 2.0,
            spread: 0.0,
            color: Color::BLACK.alpha(if dark { 0.24 } else { 0.10 }),
            inset: false,
        })
        .a11y_hidden()
        .child(canvas(shape.view_box(14.0, 14.0)).w(11.5).h(11.5))
}

pub(crate) fn app_icon(kind: AppKind, size: f32, dark: bool) -> El {
    let (background, glyph) = badge_colors(kind, dark);
    let shell = kind == AppKind::Shell;
    let light_surface = matches!(kind, AppKind::Pi | AppKind::Devin | AppKind::Ollama);
    let border_top = if (shell && !dark) || light_surface {
        Color::WHITE.alpha(0.35)
    } else {
        Color::WHITE.alpha(0.24)
    };
    let border_bottom = if (shell && !dark) || light_surface {
        Color::BLACK.alpha(0.12)
    } else {
        Color::BLACK.alpha(0.22)
    };
    col()
        .key(format!("app-icon-{}", kind.key()))
        .w(size)
        .h(size)
        .center()
        .radius(5.5)
        .fill(background)
        .linear_gradient(
            std::f32::consts::PI,
            badge_sheen(shell, light_surface, dark),
        )
        .border_gradient(1.0, border_top, border_bottom)
        .box_shadow(Shadow {
            x: 0.0,
            y: 1.0,
            blur: 2.0,
            spread: 0.0,
            color: Color::BLACK.alpha(if dark { 0.24 } else { 0.10 }),
            inset: false,
        })
        .a11y_hidden()
        .child(icon(icon_for(kind), 11.5).color(glyph))
}

#[cfg(test)]
mod tests {
    use super::{ALL_APP_KINDS, AppKind, detect_app, icon_for};

    fn detect(command: &str) -> AppKind {
        detect_app(None, Some(command), "")
    }

    #[test]
    fn detection_priority_is_osc_then_foreground_then_title() {
        assert_eq!(
            detect_app(Some("claude-code"), Some("cargo test"), "nvim"),
            AppKind::ClaudeCode
        );
        assert_eq!(
            detect_app(Some("unrecognized"), Some("node /opt/codex/cli.js"), "git"),
            AppKind::Codex
        );
        assert_eq!(detect_app(None, None, "nvim"), AppKind::Neovim);
        assert_eq!(detect_app(None, None, "zsh"), AppKind::Shell);
    }

    #[test]
    fn detects_coding_agents_and_scoped_package_wrappers() {
        assert_eq!(detect("node /opt/claude-code/cli.js"), AppKind::ClaudeCode);
        assert_eq!(detect("node /Users/me/.codex/bin/cli.js"), AppKind::Codex);
        assert_eq!(detect("node /opt/pi-coding-agent/dist/cli.js"), AppKind::Pi);
        assert_eq!(detect("npx @anthropic-ai/claude-code"), AppKind::ClaudeCode);
        assert_eq!(detect("npx @openai/codex"), AppKind::Codex);
        assert_eq!(detect("npx @google/gemini-cli"), AppKind::Gemini);
        assert_eq!(detect("opencode"), AppKind::OpenCode);
        assert_eq!(detect("open-code"), AppKind::OpenCode);
        assert_eq!(detect("devin"), AppKind::Devin);
        assert_eq!(detect("pi-tui"), AppKind::Pi);
        assert_eq!(detect("amp"), AppKind::Amp);
        assert_eq!(detect("aider"), AppKind::Aider);
        assert_eq!(detect("cursor-agent"), AppKind::Cursor);
        assert_eq!(detect("copilot"), AppKind::Copilot);
        assert_eq!(detect("ollama serve"), AppKind::Ollama);
        assert_eq!(detect("cline"), AppKind::Cline);
        assert_eq!(detect("antigravity"), AppKind::Antigravity);
        assert_eq!(detect("google-antigravity"), AppKind::Antigravity);
        assert_eq!(detect("goose"), AppKind::Goose);
        assert_eq!(detect("kimi"), AppKind::Kimi);
        assert_eq!(detect("kimi-cli"), AppKind::Kimi);
        assert_eq!(detect("kiro"), AppKind::Kiro);
        assert_eq!(detect("kiro-cli"), AppKind::Kiro);
    }

    #[test]
    fn detects_editors_tuis_toolchains_and_infra() {
        for (command, kind) in [
            ("/opt/homebrew/bin/nvim src/main.rs", AppKind::Neovim),
            ("vim src/main.rs", AppKind::Neovim),
            ("hx src/main.rs", AppKind::Neovim),
            ("/usr/bin/git status", AppKind::Git),
            ("lazygit", AppKind::Git),
            ("tig", AppKind::Git),
            ("gh pr view", AppKind::Git),
            ("tmux attach", AppKind::Tmux),
            ("zellij", AppKind::Tmux),
            ("btop", AppKind::Monitor),
            ("cargo test --locked", AppKind::Cargo),
            ("rustc main.rs", AppKind::Cargo),
            ("node server.js", AppKind::Node),
            ("deno run server.ts", AppKind::Node),
            ("vite", AppKind::Node),
            ("python3 -m http.server", AppKind::Python),
            ("uv run pytest", AppKind::Python),
            ("ruff check", AppKind::Python),
            ("go test ./...", AppKind::Go),
            ("dlv debug", AppKind::Go),
            ("docker compose up", AppKind::Docker),
            ("kubectl get pods", AppKind::Docker),
            ("terraform plan", AppKind::Docker),
            ("psql postgres", AppKind::Database),
            ("redis-cli", AppKind::Database),
            ("ssh example.com", AppKind::Ssh),
            ("mosh example.com", AppKind::Ssh),
            ("make release", AppKind::Build),
            ("just test", AppKind::Build),
            ("/bin/zsh", AppKind::Shell),
        ] {
            assert_eq!(detect(command), kind, "{command}");
        }
    }

    #[test]
    fn every_app_kind_has_a_valid_svg_icon() {
        assert_eq!(ALL_APP_KINDS.len(), 29);
        for kind in ALL_APP_KINDS {
            let icon = icon_for(*kind);
            assert!(
                icon.view_box().is_some(),
                "{} has no valid SVG viewBox",
                icon.name
            );
            assert!(
                !icon.body.trim().is_empty(),
                "{} has an empty SVG body",
                icon.name
            );
            assert!(
                rune::text::icon_coverage(icon, 32)
                    .iter()
                    .any(|alpha| *alpha > 0),
                "{} rasterizes to an empty icon",
                icon.name
            );
            for forbidden in ["<?xml", "<!--", "<mask", "<linearGradient", "style="] {
                assert!(
                    !icon.body.contains(forbidden),
                    "{} contains unsanitized SVG fragment {forbidden}",
                    icon.name
                );
            }
        }
    }

    #[test]
    fn title_fallback_uses_whole_tokens_only() {
        assert_eq!(detect_app(None, None, "claude"), AppKind::ClaudeCode);
        assert_eq!(detect_app(None, None, "cargo test"), AppKind::Cargo);
        assert_eq!(detect_app(None, None, "~/code/api"), AppKind::Shell);
        assert_eq!(detect_app(None, None, "rapid"), AppKind::Shell);
        assert_eq!(detect_app(None, None, "digit"), AppKind::Shell);
    }
}
