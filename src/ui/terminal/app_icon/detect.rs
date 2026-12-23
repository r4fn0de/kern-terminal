use super::AppKind;

fn python_token(token: &str) -> bool {
    token == "python"
        || token.strip_prefix("python").is_some_and(|version| {
            !version.is_empty()
                && version.chars().all(|c| c.is_ascii_digit() || c == '.')
                && version.chars().next().is_some_and(|c| c.is_ascii_digit())
        })
}

/// Exact lowercase aliases for a token in command position. Anything not listed here is
/// not an icon: operands, arguments, paths and project directories never get scanned.
fn token_kind(token: &str) -> Option<AppKind> {
    match token {
        "claude" | ".claude" | "claude-code" | "claude-cli" => Some(AppKind::ClaudeCode),
        "codex" | ".codex" | "codex-cli" => Some(AppKind::Codex),
        "opencode" | "open-code" => Some(AppKind::OpenCode),
        "devin" => Some(AppKind::Devin),
        "pi" | ".pi" | "pi-tui" | "pi-coding-agent" => Some(AppKind::Pi),
        "omp" | "oh-my-pi" | "oh-my-pi-cli" => Some(AppKind::Omp),
        "gemini" | "gemini-cli" => Some(AppKind::Gemini),
        "amp" => Some(AppKind::Amp),
        "aider" => Some(AppKind::Aider),
        "grok" | "grok-build" | "grok-cli" | "cursor-agent" => Some(AppKind::Grok),
        "auggie" => Some(AppKind::Auggie),
        "crush" => Some(AppKind::Crush),
        "junie" => Some(AppKind::Junie),
        "kilo" | "kilocode" | "kilo-code" => Some(AppKind::Kilo),
        "muse" | "muse-code" => Some(AppKind::Muse),
        "hermes" | "hermes-agent" => Some(AppKind::Hermes),
        "qoder" | "qodercli" => Some(AppKind::Qoder),
        "copilot" => Some(AppKind::Copilot),
        "ollama" => Some(AppKind::Ollama),
        "cline" => Some(AppKind::Cline),
        "antigravity" | "google-antigravity" | "agy" => Some(AppKind::Antigravity),
        "goose" => Some(AppKind::Goose),
        "kimi" | "kimi-cli" => Some(AppKind::Kimi),
        "kiro" | "kiro-cli" => Some(AppKind::Kiro),
        "droid" | "factory" | "factory-droid" => Some(AppKind::Droid),
        "mistral" | "vibe" | "mistral-vibe" => Some(AppKind::Mistral),
        "openhands" => Some(AppKind::OpenHands),
        "qwen" | "qwen-code" => Some(AppKind::Qwen),
        "nvim" | "neovim" | "vim" | "vi" | "hx" | "helix" | "nano" | "emacs" => {
            Some(AppKind::Neovim)
        }
        "git" | "lazygit" | "tig" | "jj" => Some(AppKind::Git),
        "gh" => Some(AppKind::GitHub),
        "tmux" | "zellij" | "screen" => Some(AppKind::Tmux),
        "htop" | "btop" | "top" | "bottom" | "glances" => Some(AppKind::Monitor),
        "cargo" | "rustc" | "rustup" => Some(AppKind::Cargo),
        "node" | "nodejs" | "tsx" => Some(AppKind::Node),
        "vite" | "vite.js" => Some(AppKind::Vite),
        "next" => Some(AppKind::Next),
        "expo" => Some(AppKind::Expo),
        "npm" | "npx" => Some(AppKind::Npm),
        "pnpm" => Some(AppKind::Pnpm),
        "yarn" => Some(AppKind::Yarn),
        "uv" | "uvx" => Some(AppKind::Uv),
        "ruff" => Some(AppKind::Ruff),
        "uvicorn" => Some(AppKind::Uvicorn),
        "bun" | "bunx" => Some(AppKind::Bun),
        "deno" => Some(AppKind::Deno),
        "pytest" | "pip" | "ipython" => Some(AppKind::Python),
        "go" | "dlv" | "golangci-lint" => Some(AppKind::Go),
        "docker" | "docker-compose" | "orbctl" | "podman" | "lazydocker" => Some(AppKind::Docker),
        "kubectl" | "k9s" | "helm" | "kubectx" | "kubens" | "minikube" | "kind" | "k3s" => {
            Some(AppKind::Kubernetes)
        }
        "terraform" => Some(AppKind::Terraform),
        "tofu" | "opentofu" => Some(AppKind::OpenTofu),
        "wrangler" | "cloudflared" => Some(AppKind::Cloudflare),
        "aws" | "eksctl" | "cdk" => Some(AppKind::Aws),
        "gcloud" | "gsutil" => Some(AppKind::Gcp),
        "az" | "azd" => Some(AppKind::Azure),
        "vercel" => Some(AppKind::Vercel),
        "supabase" => Some(AppKind::Supabase),
        "flyctl" | "fly" => Some(AppKind::Fly),
        "railway" => Some(AppKind::Railway),
        "psql" | "sqlite3" | "mysql" | "mongosh" | "redis-cli" | "pgcli" => Some(AppKind::Database),
        "ssh" | "mosh" | "scp" | "rsync" | "tailscale" => Some(AppKind::Ssh),
        "make" | "cmake" | "just" | "bazel" | "nix" | "brew" => Some(AppKind::Build),
        "swift" | "swiftc" => Some(AppKind::Swift),
        "xcode" | "xcodebuild" | "xcrun" | "xcodegen" | "tuist" => Some(AppKind::Xcode),
        "zig" | "zls" => Some(AppKind::Zig),
        "ruby" | "irb" | "bundle" | "bundler" | "rake" | "gem" | "rspec" | "rubocop" => {
            Some(AppKind::Ruby)
        }
        "rails" => Some(AppKind::Rails),
        "elixir" | "iex" | "mix" => Some(AppKind::Elixir),
        "java" | "javac" | "jshell" | "kotlin" | "kotlinc" => Some(AppKind::Java),
        "gradle" | "gradlew" => Some(AppKind::Gradle),
        "mvn" | "mvnw" | "maven" => Some(AppKind::Maven),
        _ if python_token(token) => Some(AppKind::Python),
        _ => None,
    }
}

/// Scoped npm packages whose identities are exact and closed: no scope guessing.
fn scoped_package(token: &str) -> Option<AppKind> {
    let (scope, rest) = token.split_once('/')?;
    if !scope.starts_with('@') || rest.is_empty() {
        return None;
    }
    scoped_pair(scope, rest.split('@').next()?)
}

fn scoped_pair(scope: &str, name: &str) -> Option<AppKind> {
    match (scope, name) {
        ("@anthropic-ai", "claude-code") => Some(AppKind::ClaudeCode),
        ("@openai", "codex") => Some(AppKind::Codex),
        ("@google", "gemini-cli") => Some(AppKind::Gemini),
        ("@mariozechner" | "@earendil-works", "pi-coding-agent") => Some(AppKind::Pi),
        ("@xai-official", "grok") => Some(AppKind::Grok),
        ("@kilocode", "cli") => Some(AppKind::Kilo),
        ("@augmentcode", "auggie") => Some(AppKind::Auggie),
        ("@qoder-ai", "qodercli") => Some(AppKind::Qoder),
        _ => None,
    }
}

/// A bounded shell-word cursor: whitespace separated, single and double quotes group,
/// backslash escapes outside quotes. Borrowed throughout.
struct Words<'a> {
    rest: &'a str,
    count: usize,
}

impl<'a> Iterator for Words<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<&'a str> {
        const MAX_WORDS: usize = 24;
        if self.count >= MAX_WORDS {
            return None;
        }
        let bytes = self.rest.as_bytes();
        let mut pos = 0;
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= bytes.len() {
            self.rest = "";
            return None;
        }
        // Words may splice quoted and unquoted fragments (a"b"c); the span keeps any
        // quotes, so exact aliases simply do not fire for quoted-away names.
        let start = pos;
        let mut quote = None;
        while pos < bytes.len() {
            let byte = bytes[pos];
            if let Some(q) = quote {
                if byte == q {
                    quote = None;
                }
            } else if byte == b'\\' && pos + 1 < bytes.len() {
                pos += 1;
            } else if byte == b'\'' || byte == b'"' {
                quote = Some(byte);
            } else if byte.is_ascii_whitespace() {
                break;
            }
            pos += 1;
        }
        self.count += 1;
        let word = &self.rest[start..pos];
        self.rest = &self.rest[pos..];
        Some(word)
    }
}

fn words_of(value: &str) -> Words<'_> {
    Words {
        rest: value,
        count: 0,
    }
}

fn basename(token: &str) -> &str {
    token.rsplit(['/', '\\']).next().unwrap_or(token)
}

fn unquote(token: &str) -> &str {
    token.trim_matches(|c| matches!(c, '"' | '\''))
}

/// Executable path and argv0 name the same process when their basenames match or both
/// are the same interpreter (`python3.13` vs `python3`, `node` at two paths).
fn same_process_identity(executable: &str, argv0: &str) -> bool {
    let a = basename(executable);
    let b = basename(argv0);
    if a.eq_ignore_ascii_case(b) {
        return true;
    }
    (python_token(a) && python_token(b))
        || (matches!(a, "node" | "nodejs") && matches!(b, "node" | "nodejs"))
}

fn grok_versioned(token: &str) -> bool {
    token
        .strip_prefix("grok-")
        .is_some_and(|suffix| suffix.chars().next().is_some_and(|c| c.is_ascii_digit()))
}

/// Grok's chain is the only context in which generic `agent`/`agent-host` names mean
/// anything: inside a `.grok` directory tree. Bare `agent` anywhere else is nothing.
fn grok_path_kind(executable: &str) -> Option<AppKind> {
    if !executable.contains("/.grok/") {
        return None;
    }
    let base = basename(executable);
    let known = matches!(base, "agent" | "agent-host" | "grok" | "gork")
        || base
            .strip_prefix("agent-host-")
            .is_some_and(|s| s.chars().next().is_some_and(|c| c.is_ascii_digit()))
        || grok_versioned(base);
    known.then_some(AppKind::Grok)
}

fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty()
            && !name.contains('/')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// Skips runner options conservatively: known boolean flags, self-contained `--x=y`
/// forms, and the listed value-consuming flags with their values. Anything unknown
/// stops the skip — the token then fails to resolve instead of being guessed at.
fn skip_flags<'a>(mut words: &'a [&'a str], value_flags: &[&str]) -> &'a [&'a str] {
    let mut skipped = 0;
    while skipped < 8 {
        let Some(first) = words.first() else { break };
        if value_flags.contains(first) {
            words = &words[1..];
            if !words.is_empty() {
                words = &words[1..];
            }
        } else if matches!(
            *first,
            "-y" | "--yes" | "--" | "-q" | "--quiet" | "--silent" | "--no-install"
        ) || (first.starts_with("--") && first.contains('='))
        {
            words = &words[1..];
        } else {
            break;
        }
        skipped += 1;
    }
    words
}

fn path_components(path: &str) -> impl Iterator<Item = &str> {
    path.split('/').filter(|c| !c.is_empty())
}

/// True when the components after a package directory are a plausible entrypoint: one
/// script file directly, or one inside `bin`/`dist` — never deep arbitrary trees.
fn shallow_entry(rest: &[&str]) -> bool {
    match rest {
        [file] => file.contains('.') || !file.is_empty(),
        [dir, file] if matches!(*dir, "bin" | "dist") => !file.is_empty(),
        _ => false,
    }
}

/// Resolves a `node <script>` / `python <script>` style script path. Recognizes wrapper
/// entry scripts, bin-directory shims, scoped node_modules packages, and exact legacy
/// install layouts — never arbitrary directories.
fn script_kind(script: &str, rest: &[&str], depth: usize) -> Option<AppKind> {
    let file = basename(script);
    let comps: Vec<&str> = path_components(script).collect();
    let parent = comps.iter().rev().nth(1).copied();

    // Wrapper entry scripts and corepack shims re-dispatch as the wrapper command.
    match file {
        "npx-cli.js" => return resolve_command("npx", rest, depth + 1),
        "npm-cli.js" => return resolve_command("npm", rest, depth + 1),
        "pnpm.cjs" | "pnpm.js" => return resolve_command("pnpm", rest, depth + 1),
        "yarn.js" => return resolve_command("yarn", rest, depth + 1),
        _ => {}
    }
    // bin-directory shebang shims (`.../bin/claude`, `node_modules/.bin/expo`) execute
    // the shimmed command itself.
    if matches!(parent, Some("bin" | ".bin"))
        && let Some(kind) = resolve_command(file, rest, depth + 1)
    {
        return Some(kind);
    }
    // Explicitly mapped entrypoints.
    match file {
        "vite.js" => return Some(AppKind::Vite),
        "next" => return Some(AppKind::Next),
        _ => {}
    }
    // Scoped packages immediately under a real node_modules (incl. nested pnpm stores).
    for i in 0..comps.len().saturating_sub(2) {
        if comps[i] == "node_modules"
            && comps[i + 1].starts_with('@')
            && let Some(kind) = scoped_pair(comps[i + 1], comps[i + 2])
            && shallow_entry(&comps[i + 3..])
        {
            return Some(kind);
        }
    }
    // Legacy install layouts: exact package dirs with a shallow cli/index entry, never
    // scope-namespaced lookalikes like node_modules/@fake/codex.
    let entry = matches!(file, "cli.js" | "cli.mjs" | "index.js" | "index.mjs");
    if entry {
        for i in 0..comps.len().saturating_sub(1) {
            let kind = match comps[i] {
                "claude-code" | ".claude" => Some(AppKind::ClaudeCode),
                "codex" | ".codex" => Some(AppKind::Codex),
                "pi-coding-agent" => Some(AppKind::Pi),
                _ => None,
            };
            if kind.is_some()
                && shallow_entry(&comps[i + 1..])
                && (i == 0 || !comps[i - 1].starts_with('@'))
            {
                return kind;
            }
        }
    }
    None
}

fn node_command(rest: &[&str], depth: usize) -> Option<AppKind> {
    // Eval forms carry source, not a file; unknown flags stop rather than guess.
    let mut words = rest;
    let mut skipped = 0;
    while skipped < 6 {
        match words.first().copied() {
            Some("-e" | "--eval") => return Some(AppKind::Node),
            Some(first) if first.starts_with("--eval=") => return Some(AppKind::Node),
            Some("--") => words = &words[1..],
            Some(first) if first.starts_with("--") && first.contains('=') => words = &words[1..],
            Some(first) if first.starts_with('-') => return Some(AppKind::Node),
            _ => break,
        }
        skipped += 1;
    }
    match words.first() {
        Some(script) => script_kind(unquote(script), &words[1..], depth).or(Some(AppKind::Node)),
        None => Some(AppKind::Node),
    }
}

fn python_command(rest: &[&str], depth: usize) -> Option<AppKind> {
    match rest.first().copied() {
        // Only recognized Python modules — never arbitrary ones like `-m git`.
        Some("-m") => match rest.get(1).map(|m| unquote(m)) {
            Some("uvicorn") => Some(AppKind::Uvicorn),
            Some("ruff") => Some(AppKind::Ruff),
            Some("aider") => Some(AppKind::Aider),
            Some("hermes" | "hermes_agent" | "hermes-agent") => Some(AppKind::Hermes),
            _ => Some(AppKind::Python),
        },
        Some(script) if !script.starts_with('-') => {
            let script = unquote(script);
            let comps: Vec<&str> = path_components(script).collect();
            let parent = comps.iter().rev().nth(1).copied();
            // Virtualenv-style bin entrypoints: `python3 ~/.venv/bin/hermes`.
            if matches!(parent, Some("bin"))
                && let Some(kind) = resolve_command(basename(script), &rest[1..], depth + 1)
            {
                return Some(kind);
            }
            Some(AppKind::Python)
        }
        _ => Some(AppKind::Python),
    }
}

fn resolve(words: &[&str], depth: usize) -> Option<AppKind> {
    let (exe, rest) = words.split_first()?;
    resolve_command(unquote(exe), rest, depth)
}

const JS_VALUE_FLAGS: &[&str] = &["-p", "--package"];

/// Resolves one command position. Wrappers unwrap bounded; runners identify the run
/// tool and keep their own brand when the nested command is unknown.
fn resolve_command(exe: &str, rest: &[&str], depth: usize) -> Option<AppKind> {
    if depth > 4 {
        return None;
    }
    if let Some(kind) = grok_path_kind(exe) {
        return Some(kind);
    }
    // Scoped package tokens are exact: unknown scopes never fall through to basename.
    if exe.starts_with('@') {
        return scoped_package(exe);
    }
    let token = basename(exe);
    match (token, rest.first().copied()) {
        ("env", _) => {
            let mut rest = skip_flags(rest, &["-u"]);
            let mut skipped = 0;
            while skipped < 8 {
                match rest.first() {
                    Some(first) if is_assignment(first) => {
                        rest = &rest[1..];
                        skipped += 1;
                    }
                    _ => break,
                }
            }
            resolve(rest, depth + 1)
        }
        ("sudo", _) => resolve(
            skip_flags(rest, &["-u", "-g", "-h", "-p", "-C", "-T"]),
            depth + 1,
        ),
        ("npx" | "bunx", _) => {
            resolve(skip_flags(rest, JS_VALUE_FLAGS), depth + 1).or_else(|| token_kind(token))
        }
        ("uvx", _) => resolve(skip_flags(rest, &["--from"]), depth + 1).or(Some(AppKind::Uv)),
        ("uv", Some("run")) => {
            resolve(skip_flags(&rest[1..], &["--with"]), depth + 1).or(Some(AppKind::Uv))
        }
        ("npm", Some("exec"))
        | ("pnpm", Some("exec" | "dlx"))
        | ("yarn", Some("dlx"))
        | ("bun", Some("x")) => {
            resolve(skip_flags(&rest[1..], JS_VALUE_FLAGS), depth + 1).or_else(|| token_kind(token))
        }
        ("gh", Some("copilot")) => Some(AppKind::Copilot),
        ("node" | "nodejs", _) => node_command(rest, depth),
        _ if python_token(token) => python_command(rest, depth),
        _ => {
            if grok_versioned(token) {
                return Some(AppKind::Grok);
            }
            // npx-style version suffixes on plain names: vite@latest.
            let plain = token
                .split('@')
                .next()
                .filter(|head| !head.is_empty() && token.contains('@') && !exe.contains('/'))
                .unwrap_or(token);
            token_kind(plain)
        }
    }
}

/// Parses a foreground command line — macOS reports `executable argv0 args...`, so a
/// duplicate argv0 is dropped while the real executable path is retained.
fn command_kind(value: &str) -> Option<AppKind> {
    let lower = value
        .bytes()
        .any(|b| b.is_ascii_uppercase())
        .then(|| value.to_ascii_lowercase());
    let value = lower.as_deref().unwrap_or(value);
    let mut buf = [""; 24];
    let mut n = 0;
    for (slot, word) in buf.iter_mut().zip(words_of(value)) {
        *slot = word;
        n += 1;
    }
    if n == 0 {
        return None;
    }
    // Pre-upgrade hosts sent the executable followed by Pi's rewritten argv[0].
    if n == 2
        && unquote(buf[0]).contains('/')
        && matches!(unquote(buf[0]).rsplit('/').next(), Some("node" | "nodejs"))
        && unquote(buf[1]).trim_end() == "pi"
    {
        return Some(AppKind::Pi);
    }
    let start = if n >= 2 && same_process_identity(unquote(buf[0]), unquote(buf[1])) {
        buf[1] = buf[0];
        1
    } else {
        0
    };
    resolve(&buf[start..n], 0)
}

/// Titles are free text, so only an explicit first command token counts — never paths,
/// host strings, prose, or package operands.
fn title_kind(title: &str) -> Option<AppKind> {
    let trimmed = title.trim_start_matches(|c: char| c.is_whitespace() || "✳●◉▶›❯➜*".contains(c));
    // Pi signs its own title with its letter: "π - project".
    if trimmed.starts_with('π') {
        return Some(AppKind::Pi);
    }
    let first = trimmed
        .split_whitespace()
        .next()?
        .trim_matches(|c| matches!(c, '[' | ']' | '(' | ')' | '"' | '\''));
    if first.contains(['/', '\\', '@', ':', '~', '=']) || first.starts_with('.') {
        return None;
    }
    token_kind(&first.to_ascii_lowercase())
}

fn osc_kind(app: &str) -> Option<AppKind> {
    let lower = app.trim().to_ascii_lowercase();
    token_kind(&lower).or_else(|| token_kind(&lower.replace(' ', "-")))
}

pub(crate) fn detect_app(osc_app: Option<&str>, fg_cmd: Option<&str>, title: &str) -> AppKind {
    if let Some(kind) = osc_app.and_then(osc_kind) {
        return kind;
    }
    if let Some(kind) = fg_cmd.and_then(command_kind) {
        return kind;
    }
    title_kind(title).unwrap_or(AppKind::Shell)
}
