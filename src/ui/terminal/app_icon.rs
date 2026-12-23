use rune::{Color, El, Icon, LineCap, Shadow, Shape, Spring, Transition, canvas, col, el, icon};

use crate::config::theme::color;
use crate::plugins::AppIconReg;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum AppKind {
    ClaudeCode,
    Codex,
    OpenCode,
    Devin,
    Pi,
    Omp,
    Gemini,
    Amp,
    Aider,
    Grok,
    Auggie,
    Crush,
    Junie,
    Kilo,
    Muse,
    Hermes,
    Qoder,
    Copilot,
    Ollama,
    Cline,
    Antigravity,
    Goose,
    Kimi,
    Kiro,
    Droid,
    Mistral,
    OpenHands,
    Qwen,
    Neovim,
    Git,
    Tmux,
    Monitor,
    Cargo,
    Node,
    Vite,
    Next,
    Expo,
    Npm,
    Pnpm,
    Yarn,
    Uv,
    Ruff,
    GitHub,
    Uvicorn,
    Python,
    Go,
    Docker,
    Kubernetes,
    Terraform,
    OpenTofu,
    Cloudflare,
    Aws,
    Gcp,
    Azure,
    Vercel,
    Supabase,
    Fly,
    Railway,
    Database,
    Ssh,
    Build,
    Bun,
    Deno,
    Swift,
    Xcode,
    Zig,
    Ruby,
    Rails,
    Elixir,
    Java,
    Gradle,
    Maven,
    Shell,
}

impl AppKind {
    /// Coding agents whose exit from a pane is worth a desktop notification.
    pub(crate) fn is_agent(self) -> bool {
        matches!(
            self,
            Self::ClaudeCode
                | Self::Codex
                | Self::OpenCode
                | Self::Devin
                | Self::Pi
                | Self::Omp
                | Self::Gemini
                | Self::Amp
                | Self::Aider
                | Self::Grok
                | Self::Auggie
                | Self::Crush
                | Self::Junie
                | Self::Kilo
                | Self::Muse
                | Self::Hermes
                | Self::Qoder
                | Self::Copilot
                | Self::Ollama
                | Self::Cline
                | Self::Antigravity
                | Self::Goose
                | Self::Kimi
                | Self::Kiro
                | Self::Droid
                | Self::Mistral
                | Self::OpenHands
                | Self::Qwen
        )
    }

    pub(crate) fn display_name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::OpenCode => "OpenCode",
            Self::Devin => "Devin",
            Self::Pi => "Pi",
            Self::Omp => "Oh My Pi",
            Self::Gemini => "Gemini",
            Self::Amp => "Amp",
            Self::Aider => "Aider",
            Self::Grok => "Grok",
            Self::Auggie => "Auggie",
            Self::Crush => "Crush",
            Self::Junie => "Junie",
            Self::Kilo => "Kilo",
            Self::Muse => "Muse",
            Self::Hermes => "Hermes",
            Self::Qoder => "Qoder",
            Self::Copilot => "Copilot",
            Self::Ollama => "Ollama",
            Self::Cline => "Cline",
            Self::Antigravity => "Antigravity",
            Self::Goose => "Goose",
            Self::Kimi => "Kimi",
            Self::Kiro => "Kiro",
            Self::Droid => "Droid",
            Self::Mistral => "Mistral",
            Self::OpenHands => "OpenHands",
            Self::Qwen => "Qwen",
            _ => self.key(),
        }
    }

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
            Self::Devin => "devin",
            Self::Pi => "pi",
            Self::Omp => "omp",
            Self::Gemini => "gemini",
            Self::Amp => "amp",
            Self::Aider => "aider",
            Self::Grok => "grok",
            Self::Auggie => "auggie",
            Self::Crush => "crush",
            Self::Junie => "junie",
            Self::Kilo => "kilo",
            Self::Muse => "muse",
            Self::Hermes => "hermes",
            Self::Qoder => "qoder",
            Self::Copilot => "copilot",
            Self::Ollama => "ollama",
            Self::Cline => "cline",
            Self::Antigravity => "antigravity",
            Self::Goose => "goose",
            Self::Kimi => "kimi",
            Self::Kiro => "kiro",
            Self::Droid => "droid",
            Self::Mistral => "mistral",
            Self::OpenHands => "openhands",
            Self::Qwen => "qwen",
            Self::Neovim => "neovim",
            Self::Git => "git",
            Self::Tmux => "tmux",
            Self::Monitor => "monitor",
            Self::Cargo => "cargo",
            Self::Node => "node",
            Self::Vite => "vite",
            Self::Next => "next",
            Self::Expo => "expo",
            Self::Npm => "npm",
            Self::Pnpm => "pnpm",
            Self::Yarn => "yarn",
            Self::Uv => "uv",
            Self::Ruff => "ruff",
            Self::GitHub => "github",
            Self::Uvicorn => "uvicorn",
            Self::Python => "python",
            Self::Go => "go",
            Self::Docker => "docker",
            Self::Kubernetes => "kubernetes",
            Self::Terraform => "terraform",
            Self::OpenTofu => "opentofu",
            Self::Cloudflare => "cloudflare",
            Self::Aws => "aws",
            Self::Gcp => "gcp",
            Self::Azure => "azure",
            Self::Vercel => "vercel",
            Self::Supabase => "supabase",
            Self::Fly => "fly",
            Self::Railway => "railway",
            Self::Database => "database",
            Self::Ssh => "ssh",
            Self::Build => "build",
            Self::Bun => "bun",
            Self::Deno => "deno",
            Self::Swift => "swift",
            Self::Xcode => "xcode",
            Self::Zig => "zig",
            Self::Ruby => "ruby",
            Self::Rails => "rails",
            Self::Elixir => "elixir",
            Self::Java => "java",
            Self::Gradle => "gradle",
            Self::Maven => "maven",
            Self::Shell => "shell",
        }
    }

    pub(crate) fn from_key(key: &str) -> Option<Self> {
        ALL_APP_KINDS.iter().copied().find(|kind| kind.key() == key)
    }
}

macro_rules! app_svg {
    ($name:literal, $file:literal) => {
        Icon::svg(
            $name,
            include_str!(concat!("../../../assets/icons/", $file)),
        )
    };
}

mod detect;
pub(crate) use detect::detect_app;

static CLAUDE_ICON: Icon = app_svg!("claude", "claude.svg");
static CODEX_ICON: Icon = app_svg!("codex", "codex.svg");
static OPENCODE_ICON: Icon = app_svg!("opencode", "opencode.svg");
static DEVIN_ICON: Icon = app_svg!("devin", "devin.svg");
static PI_ICON: Icon = app_svg!("pi", "pi.svg");
static OMP_ICON: Icon = app_svg!("omp", "omp.svg");
static GEMINI_ICON: Icon = app_svg!("gemini", "gemini.svg");
static AMP_ICON: Icon = app_svg!("amp", "amp.svg");
static AIDER_ICON: Icon = app_svg!("aider", "aider.svg");
static GROK_ICON: Icon = app_svg!("grok", "grok.svg");
static AUGGIE_ICON: Icon = app_svg!("auggie", "auggie.svg");
static CRUSH_ICON: Icon = app_svg!("crush", "crush.svg");
static JUNIE_ICON: Icon = app_svg!("junie", "junie-mono.svg");
static KILO_ICON: Icon = app_svg!("kilo", "kilo-code.svg");
static MUSE_ICON: Icon = app_svg!("muse", "muse.svg");
static HERMES_ICON: Icon = app_svg!("hermes", "nousresearch-hermes-mono.svg");
static QODER_ICON: Icon = app_svg!("qoder", "qoder.svg");
static COPILOT_ICON: Icon = app_svg!("copilot", "copilot.svg");
static OLLAMA_ICON: Icon = app_svg!("ollama", "ollama.svg");
static CLINE_ICON: Icon = app_svg!("cline", "cline.svg");
static ANTIGRAVITY_ICON: Icon = app_svg!("antigravity", "antigravity.svg");
static GOOSE_ICON: Icon = app_svg!("goose", "goose.svg");
static KIMI_ICON: Icon = app_svg!("kimi", "kimi.svg");
static KIRO_ICON: Icon = app_svg!("kiro", "kiro.svg");
static DROID_ICON: Icon = app_svg!("droid", "droid.svg");
static MISTRAL_ICON: Icon = app_svg!("mistral", "mistral.svg");
static OPENHANDS_ICON: Icon = app_svg!("openhands", "openhands.svg");
static QWEN_ICON: Icon = app_svg!("qwen", "qwen.svg");
static NEOVIM_ICON: Icon = app_svg!("neovim", "neovim.svg");
static GIT_ICON: Icon = app_svg!("git", "git.svg");
static TMUX_ICON: Icon = app_svg!("tmux", "tmux.svg");
static MONITOR_ICON: Icon = app_svg!("monitor", "monitor.svg");
static CARGO_ICON: Icon = app_svg!("cargo", "rust.svg");
static NODE_ICON: Icon = app_svg!("node", "nodejs.svg");
// Vite, Next, Expo, npm, pnpm, yarn, uv, ruff and github glyphs are extracted path data
// from simple-icons 16.41.0 (CC0); uvicorn is a custom U+bolt mark.
static VITE_ICON: Icon = app_svg!("vite", "vite.svg");
static NEXT_ICON: Icon = app_svg!("next", "next.svg");
static EXPO_ICON: Icon = app_svg!("expo", "expo.svg");
static NPM_ICON: Icon = app_svg!("npm", "npm.svg");
static PNPM_ICON: Icon = app_svg!("pnpm", "pnpm.svg");
static YARN_ICON: Icon = app_svg!("yarn", "yarn.svg");
static UV_ICON: Icon = app_svg!("uv", "uv.svg");
static RUFF_ICON: Icon = app_svg!("ruff", "ruff.svg");
static GITHUB_ICON: Icon = app_svg!("github", "github.svg");
static UVICORN_ICON: Icon = app_svg!("uvicorn", "uvicorn.svg");
static PYTHON_ICON: Icon = app_svg!("python", "python.svg");
static GO_ICON: Icon = app_svg!("go", "golang.svg");
static DOCKER_ICON: Icon = app_svg!("docker", "docker.svg");
static KUBERNETES_ICON: Icon = app_svg!("kubernetes", "kubernetes.svg");
static TERRAFORM_ICON: Icon = app_svg!("terraform", "terraform.svg");
static OPENTOFU_ICON: Icon = app_svg!("opentofu", "opentofu.svg");
static CLOUDFLARE_ICON: Icon = app_svg!("cloudflare", "cloudflare.svg");
static AWS_ICON: Icon = app_svg!("aws", "aws.svg");
static GCP_ICON: Icon = app_svg!("gcp", "gcp.svg");
static AZURE_ICON: Icon = app_svg!("azure", "azure.svg");
static VERCEL_ICON: Icon = app_svg!("vercel", "vercel.svg");
static SUPABASE_ICON: Icon = app_svg!("supabase", "supabase.svg");
static FLY_ICON: Icon = app_svg!("fly", "fly.svg");
static RAILWAY_ICON: Icon = app_svg!("railway", "railway.svg");
static DATABASE_ICON: Icon = app_svg!("database", "postgresql.svg");
static SSH_ICON: Icon = app_svg!("ssh", "ssh.svg");
static BUILD_ICON: Icon = app_svg!("build", "build.svg");
static BUN_ICON: Icon = app_svg!("bun", "bun.svg");
static DENO_ICON: Icon = app_svg!("deno", "deno.svg");
static SWIFT_ICON: Icon = app_svg!("swift", "swift.svg");
static XCODE_ICON: Icon = app_svg!("xcode", "xcode.svg");
static ZIG_ICON: Icon = app_svg!("zig", "zig.svg");
static RUBY_ICON: Icon = app_svg!("ruby", "ruby.svg");
static RAILS_ICON: Icon = app_svg!("rails", "rails.svg");
static ELIXIR_ICON: Icon = app_svg!("elixir", "elixir.svg");
static JAVA_ICON: Icon = app_svg!("java", "java.svg");
static GRADLE_ICON: Icon = app_svg!("gradle", "gradle.svg");
static MAVEN_ICON: Icon = app_svg!("maven", "maven.svg");
static SHELL_ICON: Icon = app_svg!("shell", "terminal.svg");

const ALL_APP_KINDS: &[AppKind] = &[
    AppKind::ClaudeCode,
    AppKind::Codex,
    AppKind::OpenCode,
    AppKind::Devin,
    AppKind::Pi,
    AppKind::Omp,
    AppKind::Gemini,
    AppKind::Amp,
    AppKind::Aider,
    AppKind::Grok,
    AppKind::Auggie,
    AppKind::Crush,
    AppKind::Junie,
    AppKind::Kilo,
    AppKind::Muse,
    AppKind::Hermes,
    AppKind::Qoder,
    AppKind::Copilot,
    AppKind::Ollama,
    AppKind::Cline,
    AppKind::Antigravity,
    AppKind::Goose,
    AppKind::Kimi,
    AppKind::Kiro,
    AppKind::Droid,
    AppKind::Mistral,
    AppKind::OpenHands,
    AppKind::Qwen,
    AppKind::Neovim,
    AppKind::Git,
    AppKind::Tmux,
    AppKind::Monitor,
    AppKind::Cargo,
    AppKind::Node,
    AppKind::Vite,
    AppKind::Next,
    AppKind::Expo,
    AppKind::Npm,
    AppKind::Pnpm,
    AppKind::Yarn,
    AppKind::Uv,
    AppKind::Ruff,
    AppKind::GitHub,
    AppKind::Uvicorn,
    AppKind::Python,
    AppKind::Go,
    AppKind::Docker,
    AppKind::Kubernetes,
    AppKind::Terraform,
    AppKind::OpenTofu,
    AppKind::Cloudflare,
    AppKind::Aws,
    AppKind::Gcp,
    AppKind::Azure,
    AppKind::Vercel,
    AppKind::Supabase,
    AppKind::Fly,
    AppKind::Railway,
    AppKind::Database,
    AppKind::Ssh,
    AppKind::Build,
    AppKind::Bun,
    AppKind::Deno,
    AppKind::Swift,
    AppKind::Xcode,
    AppKind::Zig,
    AppKind::Ruby,
    AppKind::Rails,
    AppKind::Elixir,
    AppKind::Java,
    AppKind::Gradle,
    AppKind::Maven,
    AppKind::Shell,
];

fn icon_for(kind: AppKind) -> &'static Icon {
    match kind {
        AppKind::ClaudeCode => &CLAUDE_ICON,
        AppKind::Codex => &CODEX_ICON,
        AppKind::OpenCode => &OPENCODE_ICON,
        AppKind::Devin => &DEVIN_ICON,
        AppKind::Pi => &PI_ICON,
        AppKind::Omp => &OMP_ICON,
        AppKind::Gemini => &GEMINI_ICON,
        AppKind::Amp => &AMP_ICON,
        AppKind::Aider => &AIDER_ICON,
        AppKind::Grok => &GROK_ICON,
        AppKind::Auggie => &AUGGIE_ICON,
        AppKind::Crush => &CRUSH_ICON,
        AppKind::Junie => &JUNIE_ICON,
        AppKind::Kilo => &KILO_ICON,
        AppKind::Muse => &MUSE_ICON,
        AppKind::Hermes => &HERMES_ICON,
        AppKind::Qoder => &QODER_ICON,
        AppKind::Copilot => &COPILOT_ICON,
        AppKind::Ollama => &OLLAMA_ICON,
        AppKind::Cline => &CLINE_ICON,
        AppKind::Antigravity => &ANTIGRAVITY_ICON,
        AppKind::Goose => &GOOSE_ICON,
        AppKind::Kimi => &KIMI_ICON,
        AppKind::Kiro => &KIRO_ICON,
        AppKind::Droid => &DROID_ICON,
        AppKind::Mistral => &MISTRAL_ICON,
        AppKind::OpenHands => &OPENHANDS_ICON,
        AppKind::Qwen => &QWEN_ICON,
        AppKind::Neovim => &NEOVIM_ICON,
        AppKind::Git => &GIT_ICON,
        AppKind::Tmux => &TMUX_ICON,
        AppKind::Monitor => &MONITOR_ICON,
        AppKind::Cargo => &CARGO_ICON,
        AppKind::Node => &NODE_ICON,
        AppKind::Vite => &VITE_ICON,
        AppKind::Next => &NEXT_ICON,
        AppKind::Expo => &EXPO_ICON,
        AppKind::Npm => &NPM_ICON,
        AppKind::Pnpm => &PNPM_ICON,
        AppKind::Yarn => &YARN_ICON,
        AppKind::Uv => &UV_ICON,
        AppKind::Ruff => &RUFF_ICON,
        AppKind::GitHub => &GITHUB_ICON,
        AppKind::Uvicorn => &UVICORN_ICON,
        AppKind::Python => &PYTHON_ICON,
        AppKind::Go => &GO_ICON,
        AppKind::Docker => &DOCKER_ICON,
        AppKind::Kubernetes => &KUBERNETES_ICON,
        AppKind::Terraform => &TERRAFORM_ICON,
        AppKind::OpenTofu => &OPENTOFU_ICON,
        AppKind::Cloudflare => &CLOUDFLARE_ICON,
        AppKind::Aws => &AWS_ICON,
        AppKind::Gcp => &GCP_ICON,
        AppKind::Azure => &AZURE_ICON,
        AppKind::Vercel => &VERCEL_ICON,
        AppKind::Supabase => &SUPABASE_ICON,
        AppKind::Fly => &FLY_ICON,
        AppKind::Railway => &RAILWAY_ICON,
        AppKind::Database => &DATABASE_ICON,
        AppKind::Ssh => &SSH_ICON,
        AppKind::Build => &BUILD_ICON,
        AppKind::Bun => &BUN_ICON,
        AppKind::Deno => &DENO_ICON,
        AppKind::Swift => &SWIFT_ICON,
        AppKind::Xcode => &XCODE_ICON,
        AppKind::Zig => &ZIG_ICON,
        AppKind::Ruby => &RUBY_ICON,
        AppKind::Rails => &RAILS_ICON,
        AppKind::Elixir => &ELIXIR_ICON,
        AppKind::Java => &JAVA_ICON,
        AppKind::Gradle => &GRADLE_ICON,
        AppKind::Maven => &MAVEN_ICON,
        AppKind::Shell => &SHELL_ICON,
    }
}

fn badge_colors(kind: AppKind, dark: bool) -> (Color, Color) {
    let white = Color::WHITE;
    let ink = color([20, 20, 22]);
    let porcelain = color([242, 241, 237]);
    match kind {
        AppKind::ClaudeCode => (color([217, 119, 87]), white),
        AppKind::Codex => (color(if dark { [27, 28, 32] } else { [24, 25, 29] }), white),
        AppKind::OpenCode => (color([30, 30, 34]), white),
        AppKind::Devin => (porcelain, ink),
        AppKind::Pi => (porcelain, ink),
        AppKind::Omp => (
            Color::TRANSPARENT,
            if dark {
                Color::WHITE.alpha(0.76)
            } else {
                Color::BLACK.alpha(0.62)
            },
        ),
        AppKind::Gemini => (color([88, 101, 242]), white),
        AppKind::Amp => (color([238, 138, 38]), white),
        AppKind::Aider => (color([218, 75, 96]), white),
        AppKind::Grok => (porcelain, ink),
        AppKind::Auggie => (color([55, 88, 238]), white),
        AppKind::Crush => (color([255, 109, 170]), ink),
        AppKind::Junie => (color([71, 224, 84]), ink),
        AppKind::Kilo => (color([248, 246, 118]), ink),
        AppKind::Muse => (color([47, 100, 232]), white),
        AppKind::Hermes => (porcelain, ink),
        AppKind::Qoder => (color([42, 219, 92]), ink),
        AppKind::Copilot => (color([36, 41, 47]), white),
        AppKind::Ollama => (porcelain, ink),
        AppKind::Cline => (color([15, 118, 110]), white),
        AppKind::Antigravity => (color([37, 99, 235]), white),
        AppKind::Goose => (color([51, 65, 85]), white),
        AppKind::Kimi => (color([17, 24, 39]), white),
        AppKind::Kiro => (color([124, 58, 237]), white),
        AppKind::Droid => (color([225, 88, 41]), white),
        AppKind::Mistral => (color([238, 103, 45]), white),
        AppKind::OpenHands => (color([79, 70, 229]), white),
        AppKind::Qwen => (color([101, 85, 238]), white),
        AppKind::Neovim => (color([45, 157, 91]), white),
        AppKind::Git => (color([232, 78, 49]), white),
        AppKind::Tmux => (color([43, 158, 75]), white),
        AppKind::Monitor => (color([124, 92, 230]), white),
        AppKind::Cargo => (color([217, 98, 54]), white),
        AppKind::Node => (color([78, 154, 67]), white),
        AppKind::Vite => (color([145, 53, 255]), white),
        AppKind::Next => (color([17, 17, 17]), white),
        AppKind::Expo => (color([28, 32, 36]), white),
        AppKind::Npm => (color([203, 56, 55]), white),
        AppKind::Pnpm => (color([246, 146, 32]), ink),
        AppKind::Yarn => (color([44, 142, 187]), white),
        AppKind::Uv => (color([222, 95, 233]), ink),
        AppKind::Ruff => (color([215, 255, 100]), ink),
        AppKind::GitHub => (color([24, 23, 23]), white),
        AppKind::Uvicorn => (color([30, 116, 122]), white),
        AppKind::Python => (color([52, 112, 162]), white),
        AppKind::Go => (color([0, 153, 189]), white),
        AppKind::Docker => (color([29, 143, 225]), white),
        AppKind::Kubernetes => (color([50, 108, 229]), white),
        AppKind::Terraform => (color([123, 66, 188]), white),
        AppKind::OpenTofu => (color([238, 179, 62]), ink),
        AppKind::Cloudflare => (color([216, 102, 20]), white),
        AppKind::Aws => (color([242, 153, 0]), ink),
        AppKind::Gcp => (color([66, 133, 244]), white),
        AppKind::Azure => (color([0, 120, 212]), white),
        AppKind::Vercel => (color([17, 17, 17]), white),
        AppKind::Supabase => (color([16, 145, 98]), white),
        AppKind::Fly => (color([139, 92, 246]), white),
        AppKind::Railway => (color([15, 23, 42]), white),
        AppKind::Database => (color([51, 103, 145]), white),
        AppKind::Ssh => (color([14, 116, 144]), white),
        AppKind::Build => (color([184, 115, 51]), white),
        AppKind::Bun => (color([242, 191, 66]), ink),
        AppKind::Deno => (color([23, 23, 23]), white),
        AppKind::Swift => (color([240, 81, 56]), white),
        AppKind::Xcode => (color([20, 126, 255]), white),
        AppKind::Zig => (color([247, 164, 29]), ink),
        AppKind::Ruby => (color([204, 52, 45]), white),
        AppKind::Rails => (color([183, 24, 31]), white),
        AppKind::Elixir => (color([110, 90, 158]), white),
        AppKind::Java => (color([218, 104, 22]), white),
        AppKind::Gradle => (color([2, 72, 86]), white),
        AppKind::Maven => (color([199, 26, 54]), white),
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

pub(crate) fn badge_surface(
    base: El,
    background: Color,
    shell: bool,
    light_surface: bool,
    dark: bool,
) -> El {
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
    base.fill(background)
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
}

/// The app a live session is observably running right now: the OSC 7501 identity of a
/// still-running program first, then the actual foreground command. Never titles,
/// resume records, or completed statuses — those are history, not evidence.
pub(crate) fn running_app_kind(session: &crate::terminal::Session) -> AppKind {
    detect_app(
        session.current_app().as_deref(),
        session.foreground_command().or(session.running_command()),
        "",
    )
}

pub(crate) fn pane_app_kind(pane: &crate::app::state::Pane) -> AppKind {
    let osc_app = pane.session.current_app();
    detect_app(
        osc_app.as_deref(),
        pane.session
            .foreground_command()
            .or(pane.session.running_command()),
        pane.session.icon_title(&pane.title),
    )
}

fn icon_motion() -> Spring {
    Spring::new(0.32, 0.0)
}

fn icon_replace_transition() -> Transition {
    Transition::scale(0.6)
        .combined(Transition::blur(2.0))
        .allow_small_scale()
}

/// A plugin-registered app icon: its svg path glyph on a tinted rounded badge, drawn in
/// the same visual language as the built-in `app_icon`.
pub(crate) fn custom_app_icon(reg: &AppIconReg, slot: &str, size: f32, dark: bool) -> El {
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
    let glyph_el = col()
        .key(format!("{slot}-glyph-plugin-{}-{}", reg.plugin, reg.id))
        .absolute(0.0, 0.0)
        .w(size)
        .h(size)
        .center()
        .motion(icon_motion())
        .transition(icon_replace_transition())
        .transition_motion(icon_motion(), Spring::new(0.22, 0.0))
        .child(canvas(shape.view_box(14.0, 14.0)).w(11.5).h(11.5));
    col()
        .key(slot)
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
        .motion(icon_motion())
        .a11y_hidden()
        .child(glyph_el)
}

pub(crate) fn app_icon(kind: AppKind, slot: &str, size: f32, dark: bool) -> El {
    app_badge(kind, slot, size, dark, 11.5, 5.5)
}

/// The agent's brand badge at any size, with the glyph and corners scaled to it
/// (for a large avatar rather than the fixed sidebar icon).
/// A tint for agent-specific decoration (welcome ASCII art); `None` falls back to text colour.
pub(crate) fn agent_accent(kind: AppKind, dark: bool) -> Option<Color> {
    Some(match kind {
        AppKind::ClaudeCode => color([217, 119, 87]),
        AppKind::Pi => color(if dark { [242, 241, 237] } else { [30, 30, 34] }),
        AppKind::Omp => color([248, 79, 204]),
        AppKind::Gemini => color([88, 101, 242]),
        AppKind::Amp => color([238, 138, 38]),
        AppKind::Aider => color([218, 75, 96]),
        AppKind::Crush => color([255, 109, 170]),
        AppKind::Junie => color([71, 224, 84]),
        AppKind::Kilo => color([248, 246, 118]),
        _ => return None,
    })
}

pub(crate) fn agent_avatar(kind: AppKind, slot: &str, size: f32, dark: bool) -> El {
    app_badge(kind, slot, size, dark, size * 0.52, size * 0.26)
}

fn app_badge(kind: AppKind, slot: &str, size: f32, dark: bool, glyph_size: f32, radius: f32) -> El {
    let (background, glyph) = badge_colors(kind, dark);
    let shell = matches!(kind, AppKind::Shell);
    let light_surface = matches!(
        kind,
        AppKind::Pi
            | AppKind::Devin
            | AppKind::Ollama
            | AppKind::Grok
            | AppKind::Hermes
            | AppKind::Crush
            | AppKind::Junie
            | AppKind::Kilo
            | AppKind::Qoder
            | AppKind::OpenTofu
            | AppKind::Aws
            | AppKind::Bun
            | AppKind::Zig
            | AppKind::Pnpm
            | AppKind::Uv
            | AppKind::Ruff
    );
    let glyph_el = col()
        .key(format!("{slot}-glyph-{}", kind.key()))
        .absolute(0.0, 0.0)
        .w(size)
        .h(size)
        .center()
        .motion(icon_motion())
        .transition(icon_replace_transition())
        .transition_motion(icon_motion(), Spring::new(0.22, 0.0))
        .child(icon(icon_for(kind), glyph_size).color(glyph));
    let badge = badge_surface(
        col().key(slot).w(size).h(size).center().radius(radius),
        background,
        shell,
        light_surface,
        dark,
    );
    let badge = if kind == AppKind::Omp {
        badge.fill(Color::TRANSPARENT).linear_gradient(
            3.0 * std::f32::consts::FRAC_PI_4,
            [
                (0.0, color([248, 79, 204])),
                (0.5, color([147, 98, 244])),
                (1.0, color([0, 219, 228])),
            ],
        )
    } else {
        badge
    };
    badge.motion(icon_motion()).a11y_hidden().child(glyph_el)
}

/// A front app badge with up to two smaller blank badges peeking out behind it.
///
/// The front keeps its existing key and glyph transition across count changes; only the
/// decorative backplates enter or leave as the pane count changes.
pub(crate) fn stacked_icon(front: El, slot: &str, size: f32, count: usize, dark: bool) -> El {
    let depth = count.saturating_sub(1).min(2);
    let step = 5.0;
    let mut stack = col()
        .key(format!("{slot}-stack"))
        .size(size + step * depth as f32, size);
    for layer in (1..=depth).rev() {
        let layer_size = size - 2.0 * layer as f32;
        let tone = if dark {
            42 + layer as u8 * 7
        } else {
            238 - layer as u8 * 7
        };
        let plate = badge_surface(
            el().key(format!("{slot}-back-{layer}"))
                .absolute((step + 2.0) * layer as f32, layer as f32)
                .size(layer_size, layer_size)
                .radius(5.0),
            color([tone, tone, tone + 4]),
            false,
            false,
            dark,
        )
        .motion(rune::tok::motion::SNAPPY)
        .transition(Transition::opacity())
        .a11y_hidden();
        stack = stack.child(plate);
    }

    // Shell badges are intentionally translucent on their own. In a stack that would let the
    // backplates show through the front glyph tile, so give every front badge an exact opaque
    // backing without changing the badge's own surface treatment.
    let underlay_tone = if dark { [29, 30, 35] } else { [247, 247, 248] };
    if depth > 0 {
        stack = stack.child(
            el().key(format!("{slot}-front-underlay"))
                .absolute(0.0, 0.0)
                .size(size, size)
                .radius(5.5)
                .fill(color(underlay_tone))
                .a11y_hidden(),
        );
    }
    stack.child(front.absolute(0.0, 0.0))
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
        for (command, kind) in [
            ("node /opt/claude-code/cli.js", AppKind::ClaudeCode),
            ("node /Users/me/.codex/bin/cli.js", AppKind::Codex),
            ("node /opt/pi-coding-agent/dist/cli.js", AppKind::Pi),
            ("pi", AppKind::Pi),
            ("npx @anthropic-ai/claude-code", AppKind::ClaudeCode),
            ("npx @anthropic-ai/claude-code@2.0.14", AppKind::ClaudeCode),
            ("npx @openai/codex", AppKind::Codex),
            ("npx @google/gemini-cli", AppKind::Gemini),
            ("npx @mariozechner/pi-coding-agent", AppKind::Pi),
            (
                "/Users/test/.nvm/versions/node/v26.13.0/bin/node pi",
                AppKind::Pi,
            ),
            ("npx @earendil-works/pi-coding-agent", AppKind::Pi),
            ("/opt/bin/node node pi", AppKind::Node),
            ("node server.js pi", AppKind::Node),
            ("node pi", AppKind::Node),
            ("npx @other/pi-coding-agent", AppKind::Npm),
            ("npx @xai-official/grok", AppKind::Grok),
            ("npx -y @kilocode/cli", AppKind::Kilo),
            ("npx --yes @augmentcode/auggie", AppKind::Auggie),
            ("npx @qoder-ai/qodercli@1.2.3", AppKind::Qoder),
            (
                "node /work/node_modules/@kilocode/cli/dist/index.js",
                AppKind::Kilo,
            ),
            (
                "node /Users/me/node_modules/@openai/codex/bin/cli.js",
                AppKind::Codex,
            ),
            (
                "node /Users/me/node_modules/@xai-official/grok/dist/index.js",
                AppKind::Grok,
            ),
            ("opencode", AppKind::OpenCode),
            ("open-code", AppKind::OpenCode),
            ("devin", AppKind::Devin),
            ("pi-tui", AppKind::Pi),
            ("omp", AppKind::Omp),
            ("oh-my-pi", AppKind::Omp),
            ("amp", AppKind::Amp),
            ("aider", AppKind::Aider),
            ("grok", AppKind::Grok),
            ("grok-build", AppKind::Grok),
            ("grok-cli", AppKind::Grok),
            ("grok-2", AppKind::Grok),
            ("grok-4.1-fast", AppKind::Grok),
            ("cursor-agent", AppKind::Grok),
            ("agy", AppKind::Antigravity),
            ("auggie", AppKind::Auggie),
            ("crush", AppKind::Crush),
            ("junie", AppKind::Junie),
            ("kilo", AppKind::Kilo),
            ("kilocode", AppKind::Kilo),
            ("kilo-code", AppKind::Kilo),
            ("muse", AppKind::Muse),
            ("muse-code", AppKind::Muse),
            ("hermes", AppKind::Hermes),
            ("hermes-agent", AppKind::Hermes),
            ("qoder", AppKind::Qoder),
            ("qodercli", AppKind::Qoder),
            ("copilot", AppKind::Copilot),
            ("ollama serve", AppKind::Ollama),
            ("cline", AppKind::Cline),
            ("antigravity", AppKind::Antigravity),
            ("google-antigravity", AppKind::Antigravity),
            ("goose", AppKind::Goose),
            ("kimi", AppKind::Kimi),
            ("kimi-cli", AppKind::Kimi),
            ("kiro", AppKind::Kiro),
            ("kiro-cli", AppKind::Kiro),
            ("droid", AppKind::Droid),
            ("factory", AppKind::Droid),
            ("factory-droid", AppKind::Droid),
            ("mistral", AppKind::Mistral),
            ("vibe", AppKind::Mistral),
            ("mistral-vibe", AppKind::Mistral),
            ("openhands", AppKind::OpenHands),
            ("qwen", AppKind::Qwen),
            ("qwen-code", AppKind::Qwen),
        ] {
            assert_eq!(detect(command), kind, "{command}");
        }
    }

    #[test]
    fn grok_install_chain_resolves_only_with_grok_context() {
        for (command, kind) in [
            ("/Users/me/.grok/bin/agent-host agent", AppKind::Grok),
            (
                "/Users/me/.grok/downloads/agent-host-2.0.25-macos-x86_64 agent",
                AppKind::Grok,
            ),
            (
                "/Users/me/.grok/downloads/grok-1.0.98-macos-x86_64",
                AppKind::Grok,
            ),
            ("/Users/me/.grok/bin/grok", AppKind::Grok),
            ("/Users/me/.grok/bin/gork", AppKind::Grok),
            ("/Users/me/.grok/bin/agent", AppKind::Grok),
            // Bare generic names without a .grok path mean nothing.
            ("/Users/me/.local/bin/agent", AppKind::Shell),
            ("agent", AppKind::Shell),
            ("agent-host", AppKind::Shell),
        ] {
            assert_eq!(detect(command), kind, "{command}");
        }
    }

    #[test]
    fn detects_editors_tuis_toolchains_clouds_and_languages() {
        for (command, kind) in [
            ("/opt/homebrew/bin/nvim src/main.rs", AppKind::Neovim),
            ("vim src/main.rs", AppKind::Neovim),
            ("hx src/main.rs", AppKind::Neovim),
            ("/usr/bin/git status", AppKind::Git),
            ("lazygit", AppKind::Git),
            ("tig", AppKind::Git),
            ("gh pr view", AppKind::GitHub),
            ("gh pr checkout", AppKind::GitHub),
            ("gh copilot", AppKind::Copilot),
            ("gh copilot suggest", AppKind::Copilot),
            ("tmux attach", AppKind::Tmux),
            ("zellij", AppKind::Tmux),
            ("btop", AppKind::Monitor),
            ("cargo test --locked", AppKind::Cargo),
            ("rustc main.rs", AppKind::Cargo),
            ("node server.js", AppKind::Node),
            ("npm test", AppKind::Npm),
            ("npm install @openai/codex", AppKind::Npm),
            ("npm run dev", AppKind::Npm),
            ("pnpm test", AppKind::Pnpm),
            ("yarn test", AppKind::Yarn),
            ("bun run dev", AppKind::Bun),
            ("deno run server.ts", AppKind::Deno),
            ("vite", AppKind::Vite),
            ("vite.js", AppKind::Vite),
            ("next dev", AppKind::Next),
            ("expo start", AppKind::Expo),
            ("uv --version", AppKind::Uv),
            ("uvicorn main:app", AppKind::Uvicorn),
            ("python3 -m http.server", AppKind::Python),
            ("python3 -m uvicorn main:app", AppKind::Uvicorn),
            ("uv run pytest", AppKind::Python),
            ("uv run python script.py", AppKind::Python),
            ("uv run ruff check", AppKind::Ruff),
            ("uv run python -m uvicorn main:app", AppKind::Uvicorn),
            ("ruff check", AppKind::Ruff),
            ("go test ./...", AppKind::Go),
            ("dlv debug", AppKind::Go),
            ("docker compose up", AppKind::Docker),
            ("lazydocker", AppKind::Docker),
            ("kubectl get pods", AppKind::Kubernetes),
            ("k9s", AppKind::Kubernetes),
            ("helm upgrade", AppKind::Kubernetes),
            ("minikube status", AppKind::Kubernetes),
            ("terraform plan", AppKind::Terraform),
            ("tofu apply", AppKind::OpenTofu),
            ("opentofu plan", AppKind::OpenTofu),
            ("wrangler deploy", AppKind::Cloudflare),
            ("cloudflared tunnel", AppKind::Cloudflare),
            ("aws eks update-kubeconfig", AppKind::Aws),
            ("eksctl create cluster", AppKind::Aws),
            ("cdk deploy", AppKind::Aws),
            ("gcloud deploy", AppKind::Gcp),
            ("gsutil ls", AppKind::Gcp),
            ("az login", AppKind::Azure),
            ("azd up", AppKind::Azure),
            ("vercel deploy", AppKind::Vercel),
            ("supabase start", AppKind::Supabase),
            ("flyctl deploy", AppKind::Fly),
            ("fly deploy", AppKind::Fly),
            ("railway up", AppKind::Railway),
            ("swift build", AppKind::Swift),
            ("swiftc main.swift", AppKind::Swift),
            ("xcodebuild test", AppKind::Xcode),
            ("xcrun simctl list", AppKind::Xcode),
            ("tuist generate", AppKind::Xcode),
            ("zig build", AppKind::Zig),
            ("zls", AppKind::Zig),
            ("ruby script.rb", AppKind::Ruby),
            ("bundle install", AppKind::Ruby),
            ("rspec spec", AppKind::Ruby),
            ("rails server", AppKind::Rails),
            ("elixir app.exs", AppKind::Elixir),
            ("iex -S mix", AppKind::Elixir),
            ("mix test", AppKind::Elixir),
            ("java Main", AppKind::Java),
            ("javac Main.java", AppKind::Java),
            ("kotlinc app.kt", AppKind::Java),
            ("gradle test", AppKind::Gradle),
            ("./gradlew test", AppKind::Gradle),
            ("mvn test", AppKind::Maven),
            ("./mvnw verify", AppKind::Maven),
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
    fn wrappers_resolve_the_wrapped_tool() {
        for (command, kind) in [
            ("bunx vite", AppKind::Vite),
            ("bunx next dev", AppKind::Next),
            ("bun x vite", AppKind::Vite),
            ("bun x expo start", AppKind::Expo),
            ("npx vite", AppKind::Vite),
            ("npx -y vite", AppKind::Vite),
            ("npx --yes next", AppKind::Next),
            ("npx expo start", AppKind::Expo),
            ("npx vite@latest", AppKind::Vite),
            ("npx ruff", AppKind::Ruff),
            ("npm exec -- vite", AppKind::Vite),
            ("pnpm exec vite", AppKind::Vite),
            ("pnpm dlx next", AppKind::Next),
            ("yarn dlx expo", AppKind::Expo),
            ("uvx ruff check", AppKind::Ruff),
            ("uvx cowsay", AppKind::Uv),
            ("npx cowsay", AppKind::Npm),
            ("bunx cowsay", AppKind::Bun),
            ("env NODE_ENV=production vite", AppKind::Vite),
            ("env A=1 B=2 sudo node server.js", AppKind::Node),
            ("sudo npm test", AppKind::Npm),
            ("sudo env X=1 claude", AppKind::ClaudeCode),
            ("node /work/app/node_modules/.bin/vite", AppKind::Vite),
            (
                "node /opt/homebrew/lib/node_modules/npm/bin/npm-cli.js",
                AppKind::Npm,
            ),
            ("node /opt/tools/pnpm.cjs", AppKind::Pnpm),
            ("node /work/app/vite.js", AppKind::Vite),
            (
                "node node /usr/local/lib/node_modules/npm/bin/npx-cli.js -y @kilocode/cli",
                AppKind::Kilo,
            ),
            (
                "/opt/bin/node node /tmp/corepack/dist/pnpm.js exec vite",
                AppKind::Vite,
            ),
            ("node /usr/local/bin/npx expo start", AppKind::Expo),
            ("node /opt/bin/claude", AppKind::ClaudeCode),
            ("node /opt/bin/pi", AppKind::Pi),
            ("/opt/bin/node node /usr/local/bin/auggie", AppKind::Auggie),
            ("node /work/app/node_modules/.bin/expo start", AppKind::Expo),
            (
                "node /work/app/node_modules/@openai/codex/bin/codex.js",
                AppKind::Codex,
            ),
            (
                "node /work/app/node_modules/@google/gemini-cli/dist/index.js",
                AppKind::Gemini,
            ),
            (
                "node /work/app/node_modules/.pnpm/@openai+codex@1.0.0/node_modules/@openai/codex/bin/codex.js",
                AppKind::Codex,
            ),
            ("sudo -u claude git status", AppKind::Git),
            ("npx --package @openai/codex vite", AppKind::Vite),
            ("npx @other/codex", AppKind::Npm),
            ("python3 /Users/me/.venv/bin/hermes --tui", AppKind::Hermes),
            (
                "python3 /Users/me/.venv/bin/uvicorn app:main",
                AppKind::Uvicorn,
            ),
        ] {
            assert_eq!(detect(command), kind, "{command}");
        }
    }

    #[test]
    fn duplicate_argv0_process_strings_are_consumed() {
        for (command, kind) in [
            (
                "/opt/bin/node node /opt/claude-code/cli.js",
                AppKind::ClaudeCode,
            ),
            (
                "/usr/bin/python3 python3 -m uvicorn main:app",
                AppKind::Uvicorn,
            ),
            ("/opt/homebrew/bin/claude claude", AppKind::ClaudeCode),
            ("/opt/bin/node /opt/bin/node server.js", AppKind::Node),
        ] {
            assert_eq!(detect(command), kind, "{command}");
        }
    }

    #[test]
    fn operands_paths_and_prose_never_become_agents() {
        for command in [
            "git commit -m claude",
            "ssh grok",
            "node -e 'console.log(1)'",
            "echo claude",
            "cat /tmp/grok",
            "git -C /tmp/claude status",
            "node server.js claude",
            "node /work/claude/example.js",
            "node /tmp/grok/server.js",
            "npm install @openai/codex",
            "node /work/node_modules/@fake/codex/cli.js",
            "node /work/codex/other/deep/index.js",
        ] {
            let kind = detect(command);
            assert!(
                !matches!(
                    kind,
                    AppKind::ClaudeCode
                        | AppKind::Grok
                        | AppKind::Codex
                        | AppKind::Pi
                        | AppKind::Kilo
                        | AppKind::Auggie
                        | AppKind::Qoder
                ),
                "{command} unexpectedly detected as {kind:?}"
            );
        }
        // A couple of those carry their own honest identity instead.
        assert_eq!(detect("git commit -m claude"), AppKind::Git);
        assert_eq!(detect("ssh grok"), AppKind::Ssh);
        assert_eq!(detect("node server.js claude"), AppKind::Node);
        assert_eq!(detect("node -e 'vite.js'"), AppKind::Node);
        assert_eq!(detect("node --eval server.js"), AppKind::Node);
        assert_eq!(detect("python3 -m git"), AppKind::Python);
        // Tokenizer edges: terminal backslash and non-ASCII bytes never panic.
        assert_eq!(detect("git foo\\"), AppKind::Git);
        assert_eq!(detect("git"), AppKind::Git);
        assert_eq!(detect("echo caf\u{e9}"), AppKind::Shell);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn grok_symlinked_agent_host_resolves_through_proc_pidpath() {
        let dir = tempfile::tempdir().unwrap();
        let install = dir.path().join("test user/.grok/downloads");
        std::fs::create_dir_all(&install).unwrap();
        let exe = install.join("agent-host-2.0.25-macos-x86_64");
        std::fs::copy("/bin/sleep", &exe).unwrap();
        let alias = dir.path().join("agent");
        std::os::unix::fs::symlink(&exe, &alias).unwrap();
        let mut child = std::process::Command::new(alias).arg("4").spawn().unwrap();
        let command = crate::platform::process_command(child.id() as i32);
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(
            detect(command.as_deref().unwrap()),
            AppKind::Grok,
            "{command:?}"
        );
    }

    #[test]
    fn every_app_kind_has_a_valid_clean_monochrome_svg_icon() {
        assert_eq!(ALL_APP_KINDS.len(), 73);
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
            for forbidden in [
                "<?xml",
                "<!--",
                "<defs",
                "<mask",
                "<clipPath",
                "<linearGradient",
                "<radialGradient",
                "<title",
                "style=",
                "#",
            ] {
                assert!(
                    !icon.body.contains(forbidden),
                    "{} contains unsanitized SVG fragment {forbidden}",
                    icon.name
                );
            }
            assert!(
                icon.body.contains("currentColor"),
                "{} is not monochrome currentColor",
                icon.name
            );
        }
    }

    #[test]
    fn title_fallback_uses_whole_tokens_only() {
        assert_eq!(detect_app(None, None, "claude"), AppKind::ClaudeCode);
        assert_eq!(detect_app(None, None, "Claude Code"), AppKind::ClaudeCode);
        assert_eq!(detect_app(None, None, "Grok Build"), AppKind::Grok);
        assert_eq!(detect_app(None, None, "grok"), AppKind::Grok);
        assert_eq!(detect_app(None, None, "cargo test"), AppKind::Cargo);
        assert_eq!(detect_app(None, None, "~/code/api"), AppKind::Shell);
        assert_eq!(detect_app(None, None, "~/code/claude"), AppKind::Shell);
        assert_eq!(detect_app(None, None, "/grok"), AppKind::Shell);
        assert_eq!(detect_app(None, None, "~/grok"), AppKind::Shell);
        assert_eq!(detect_app(None, None, "./claude"), AppKind::Shell);
        assert_eq!(detect_app(None, None, "../codex"), AppKind::Shell);
        assert_eq!(detect_app(None, None, "~/work/grok"), AppKind::Shell);
        assert_eq!(detect_app(None, None, "~/code/pi"), AppKind::Shell);
        assert_eq!(detect_app(None, None, "π"), AppKind::Pi);
        assert_eq!(
            detect_app(None, None, "user@host:~/code/claude"),
            AppKind::Shell
        );
        assert_eq!(
            detect_app(None, None, "editing claude docs"),
            AppKind::Shell
        );
        assert_eq!(detect_app(None, None, "rapid"), AppKind::Shell);
        assert_eq!(detect_app(None, None, "digit"), AppKind::Shell);
        assert_eq!(detect_app(None, None, "butterfly"), AppKind::Shell);
        assert_eq!(detect_app(None, None, "mango"), AppKind::Shell);
        assert_eq!(detect_app(None, None, "airflow"), AppKind::Shell);
    }

    #[test]
    fn osc_names_override_everything() {
        assert_eq!(
            detect_app(Some("Grok Build"), Some("cargo test"), "nvim"),
            AppKind::Grok
        );
        assert_eq!(
            detect_app(Some("grok-build"), Some("vim"), "zsh"),
            AppKind::Grok
        );
        assert_eq!(detect_app(Some("kilo-code"), None, "zsh"), AppKind::Kilo);
    }
}
