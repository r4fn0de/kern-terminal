//! Shell history read from the user's history file, for inline completion.
//!
//! The file is re-read only when its size or mtime changes, so polling costs one `stat`.

use std::collections::VecDeque;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Most recent entries kept from the history file.
const MAX_COMMANDS: usize = 5000;

/// Most bytes read from the end of the history file.
const MAX_HISTORY_BYTES: u64 = 4 * 1024 * 1024;

/// Cached shell history, oldest command first.
#[derive(Default)]
pub struct HistoryCache {
    path: Option<PathBuf>,
    modified: Option<SystemTime>,
    len: u64,
    commands: Vec<String>,
    /// Test-provided commands that must not be replaced by the real history file.
    #[cfg(test)]
    manual: bool,
}

impl HistoryCache {
    /// Reads the history file for the user's shell, if there is one.
    pub fn new() -> Self {
        let mut cache = Self::default();
        cache.refresh();
        cache
    }

    /// Reloads the history when the file changed on disk.
    pub fn refresh(&mut self) {
        #[cfg(test)]
        if self.manual {
            return;
        }
        let path = history_path();
        if path != self.path {
            self.path = path;
            self.modified = None;
            self.len = 0;
            self.commands.clear();
        }
        let Some(path) = &self.path else {
            self.commands.clear();
            return;
        };
        let Ok(meta) = std::fs::metadata(path) else {
            self.modified = None;
            self.len = 0;
            self.commands.clear();
            return;
        };
        let modified = meta.modified().ok();
        let len = meta.len();
        if modified == self.modified && len == self.len {
            return;
        }
        self.modified = modified;
        self.len = len;
        if let Ok(bytes) = read_history_tail(path) {
            self.commands = parse_history(&bytes, path);
        }
    }

    /// The suffix of the newest history command that starts with `typed` and is longer.
    pub fn suggest(&self, typed: &str) -> Option<&str> {
        if typed.is_empty() || typed.starts_with(' ') || typed.contains('\n') {
            return None;
        }
        self.commands
            .iter()
            .rev()
            .find(|cmd| cmd.len() > typed.len() && cmd.starts_with(typed) && !cmd.contains('\n'))
            .map(|cmd| &cmd[typed.len()..])
    }

    /// All cached commands, oldest first.
    pub fn commands(&self) -> &[String] {
        &self.commands
    }

    #[cfg(test)]
    pub(crate) fn from_commands(commands: Vec<String>) -> Self {
        Self {
            commands,
            manual: true,
            ..Self::default()
        }
    }
}

/// Whether every character of `query` appears in `text` in order, ignoring case.
/// An empty query matches everything.
pub fn fuzzy_match(query: &str, text: &str) -> bool {
    let mut chars = text.chars().flat_map(char::to_lowercase);
    query
        .chars()
        .flat_map(char::to_lowercase)
        .all(|q| chars.any(|c| c == q))
}

/// The history file for the shell named by `$SHELL`.
fn history_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    let shell = std::env::var("SHELL").unwrap_or_default();
    let name = Path::new(&shell)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    match name {
        "bash" => Some(home.join(".bash_history")),
        "fish" => Some(home.join(".local/share/fish/fish_history")),
        "zsh" => {
            if let Some(file) = std::env::var_os("HISTFILE").filter(|f| !f.is_empty()) {
                return Some(PathBuf::from(file));
            }
            Some(home.join(".zsh_history"))
        }
        _ => {
            let zsh = home.join(".zsh_history");
            if zsh.exists() {
                Some(zsh)
            } else {
                Some(home.join(".bash_history"))
            }
        }
    }
}

/// Reads at most the last `MAX_HISTORY_BYTES` of the history file, dropping any partial
/// first line when the file was truncated.
fn read_history_tail(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    let skip = len.saturating_sub(MAX_HISTORY_BYTES);
    if skip > 0 {
        file.seek(SeekFrom::Start(skip))?;
    }
    let mut bytes = Vec::with_capacity((len - skip) as usize);
    file.take(MAX_HISTORY_BYTES).read_to_end(&mut bytes)?;
    if skip > 0
        && let Some(newline) = bytes.iter().position(|&b| b == b'\n')
    {
        bytes.drain(..=newline);
    }
    Ok(bytes)
}

/// Parses zsh (extended and plain), bash and fish history files into commands, oldest first.
fn parse_history(bytes: &[u8], path: &Path) -> Vec<String> {
    let text = String::from_utf8_lossy(bytes);
    let fish = path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.contains("fish_history"));
    let mut commands: VecDeque<String> = VecDeque::new();
    if fish {
        for line in text.lines() {
            let Some(rest) = line.strip_prefix("- cmd: ") else {
                continue;
            };
            let cmd = rest.replace("\\n", "\n");
            push_command(&mut commands, cmd);
        }
        return commands.into_iter().collect();
    }
    let mut current: Option<String> = None;
    let flush = |commands: &mut VecDeque<String>, current: &mut Option<String>| {
        if let Some(cmd) = current.take() {
            push_command(commands, cmd);
        }
    };
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if let Some(rest) = line.strip_prefix(": ")
            && let Some((_, cmd)) = rest.split_once(';')
        {
            flush(&mut commands, &mut current);
            if cmd.ends_with('\\') {
                current = Some(cmd.strip_suffix('\\').unwrap_or(cmd).to_string());
            } else {
                push_command(&mut commands, cmd.to_string());
            }
            continue;
        }
        if line.starts_with('#') && !line.starts_with("# ") {
            // bash timestamps
            continue;
        }
        if let Some(open) = &mut current {
            if open.ends_with('\\') {
                open.pop();
                open.push('\n');
                open.push_str(line);
            } else {
                open.push('\n');
                open.push_str(line);
            }
            if !line.ends_with('\\') {
                flush(&mut commands, &mut current);
            }
            continue;
        }
        if line.ends_with('\\') {
            current = Some(line.strip_suffix('\\').unwrap_or(line).to_string());
        } else {
            push_command(&mut commands, line.to_string());
        }
    }
    flush(&mut commands, &mut current);
    commands.into_iter().collect()
}

fn push_command(commands: &mut VecDeque<String>, cmd: String) {
    let cmd = cmd.trim_end().to_string();
    if cmd.is_empty() {
        return;
    }
    commands.push_back(cmd);
    if commands.len() > MAX_COMMANDS {
        commands.pop_front();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zsh_extended_history_keeps_the_command_after_the_timestamp() {
        let bytes = b": 1700000000:0;ls -la\n: 1700000001:0;cd Documents/Developer\n: 1700000002:0;echo hi\n";
        let cmds = parse_history(bytes, Path::new(".zsh_history"));
        assert_eq!(cmds, vec!["ls -la", "cd Documents/Developer", "echo hi"]);
    }

    #[test]
    fn fish_history_reads_cmd_lines() {
        let bytes = b"- cmd: git status\n  when: 1700000000\n- cmd: echo a\\nb\n";
        let cmds = parse_history(bytes, Path::new("fish_history"));
        assert_eq!(cmds, vec!["git status", "echo a\nb"]);
    }

    #[test]
    fn fuzzy_match_accepts_ordered_subsequences_ignoring_case() {
        assert!(fuzzy_match("gco", "git checkout"));
        assert!(fuzzy_match("GCO", "git checkout"));
        assert!(fuzzy_match("", "anything"));
        assert!(!fuzzy_match("cog", "git checkout"));
        assert!(!fuzzy_match("xyz", "git checkout"));
    }

    #[test]
    fn suggest_returns_the_newest_longer_prefix_match() {
        let cache = HistoryCache::from_commands(vec![
            "cd Documents/old".into(),
            "cd Documents/Developer/landing-pages/linen".into(),
            "ls".into(),
        ]);
        assert_eq!(
            cache.suggest("cd Docume"),
            Some("nts/Developer/landing-pages/linen")
        );
        assert_eq!(
            cache.suggest("cd Documents/Developer/landing-pages/linen"),
            None
        );
        assert_eq!(cache.suggest(""), None);
        assert_eq!(cache.suggest(" cd"), None);
    }
}
