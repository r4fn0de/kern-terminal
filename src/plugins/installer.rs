//! Installing, updating, and removing plugins from Git, always off the UI thread.
//!
//! URLs are validated before a clone ever starts, and `git` is always invoked with `--`
//! before the URL so a hostile string can never become a flag. Git plugins that declare
//! sensitive permissions stay `PendingApproval` until the user reviews them in Settings.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

use rune::Waker;

use super::manifest::{PluginManifest, PluginSource};
use super::{PluginAsyncEvent, PluginId};

/// Validates and normalizes a git remote: `https://...`, `git@...`, or the shorthand
/// `owner/repo`, which expands to GitHub. Everything else — empty strings, whitespace,
/// `file://` URLs, leading dashes — is rejected.
pub fn validate_git_url(input: &str) -> Result<String, String> {
    let input = input.trim();
    if input.is_empty() {
        return Err(String::from("empty repository"));
    }
    if input.chars().any(char::is_whitespace) {
        return Err(String::from("repository must not contain whitespace"));
    }
    if input.starts_with('-') {
        return Err(String::from("invalid repository"));
    }
    if input.starts_with("file://") || input.starts_with("file:") {
        return Err(String::from("file:// URLs are not allowed"));
    }
    if input.starts_with("https://") || input.starts_with("git@") {
        return Ok(input.to_string());
    }
    // owner/repo shorthand
    let is_shorthand = input.matches('/').count() == 1
        && input
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.'));
    if is_shorthand {
        let valid_segments = input
            .split('/')
            .all(|seg| !seg.is_empty() && seg != "." && seg != "..");
        if !valid_segments {
            return Err(String::from("invalid owner/repo segments"));
        }
        return Ok(format!("https://github.com/{input}.git"));
    }
    Err(String::from("expected https://…, git@…, or owner/repo"))
}

/// A manifest id must be a single safe path segment so it can never escape `plugins_dir`.
pub fn valid_plugin_id(id: &str) -> bool {
    !id.is_empty()
        && id != "."
        && id != ".."
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

fn git(args: &[&str], dir: Option<&Path>) -> Result<String, String> {
    let mut command = std::process::Command::new("git");
    command.args(args);
    if let Some(dir) = dir {
        command.current_dir(dir);
    }
    let output = command
        .output()
        .map_err(|err| format!("git failed to start: {err}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).into_owned())
    }
}

/// Clones into a temp dir, validates the plugin layout, and moves it into `plugins_dir`.
/// Returns the plugin id on success.
pub fn install_from_git(url_input: &str, plugins_dir: &Path) -> Result<PluginId, String> {
    let url = validate_git_url(url_input)?;
    let _ = std::fs::create_dir_all(plugins_dir);
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    // A sibling inside `plugins_dir` keeps the final `rename` atomic on one filesystem.
    let tmp = plugins_dir.join(format!(".tmp-clone-{}-{}", std::process::id(), seq));
    let _ = std::fs::remove_dir_all(&tmp);
    let tmp_str = tmp.to_string_lossy().to_string();
    let clone = git(&["clone", "--depth", "1", "--", &url, &tmp_str], None);
    if let Err(err) = clone {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(err);
    }
    let result = finish_install(&tmp, plugins_dir);
    let _ = std::fs::remove_dir_all(&tmp);
    result
}

/// Upper bound for a repository's `plugin.toml`, which is attacker-controlled.
const MAX_MANIFEST_BYTES: u64 = 256 * 1024;

fn read_manifest_limited(path: &Path) -> Result<String, String> {
    let file =
        std::fs::File::open(path).map_err(|_| String::from("repository has no plugin.toml"))?;
    let mut text = String::new();
    file.take(MAX_MANIFEST_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|_| String::from("repository has no plugin.toml"))?;
    if text.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(String::from("plugin.toml is too large"));
    }
    Ok(text)
}

fn finish_install(tmp: &Path, plugins_dir: &Path) -> Result<PluginId, String> {
    let manifest_text = read_manifest_limited(&tmp.join("plugin.toml"))?;
    let manifest = PluginManifest::parse(&manifest_text)?;
    let entry = tmp.join(&manifest.entry);
    let (Ok(tmp_canon), Ok(entry_canon)) = (tmp.canonicalize(), entry.canonicalize()) else {
        return Err(format!("entry point {} missing", manifest.entry));
    };
    if !entry_canon.starts_with(&tmp_canon) || !entry_canon.is_file() {
        return Err(format!("entry point {} missing", manifest.entry));
    }
    if !valid_plugin_id(&manifest.id) {
        return Err(format!("unsafe plugin id: {:?}", manifest.id));
    }
    let target = plugins_dir.join(&manifest.id);
    let _ = std::fs::remove_dir_all(&target);
    // `.git` is kept on purpose: `update_plugin` fast-forwards it in place.
    std::fs::rename(tmp, &target).map_err(|err| format!("cannot install: {err}"))?;
    Ok(manifest.id)
}

/// `git pull` inside an installed plugin's directory.
pub fn update_plugin(id: &str, plugins_dir: &Path) -> Result<(), String> {
    let dir = plugins_dir.join(id);
    if !dir.is_dir() {
        return Err(format!("plugin {id} is not installed"));
    }
    git(&["pull", "--ff-only"], Some(&dir)).map(|_| ())
}

/// Only invoked in production: tests isolate the filesystem, so this is dead there.
#[cfg_attr(test, allow(dead_code))]
pub fn remove_plugin(id: &str, plugins_dir: &Path) -> Result<(), String> {
    let dir = plugins_dir.join(id);
    if !dir.is_dir() {
        return Err(format!("plugin {id} is not installed"));
    }
    std::fs::remove_dir_all(&dir).map_err(|err| err.to_string())
}

/// The source record written to `plugins.toml` for a fresh Git install.
pub fn git_source(url: &str) -> PluginSource {
    PluginSource::Git {
        url: url.to_string(),
        branch: None,
        rev: None,
        installed_at: Some(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs().to_string())
                .unwrap_or_default(),
        ),
    }
}

/// Runs an install off-thread and reports through the plugin channel.
pub fn install_async(
    input: String,
    url: String,
    plugins_dir: PathBuf,
    tx: Sender<PluginAsyncEvent>,
    waker: Option<Waker>,
) {
    std::thread::spawn(move || {
        let result = install_from_git(&input, &plugins_dir);
        let (plugin, error) = match result {
            Ok(id) => (id, None),
            Err(err) => (input.clone(), Some(err)),
        };
        let _ = tx.send(PluginAsyncEvent::GitInstalled { plugin, url, error });
        if let Some(waker) = &waker {
            waker();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_https_git_ssh_and_shorthand() {
        assert_eq!(
            validate_git_url("https://github.com/x/y.git").unwrap(),
            "https://github.com/x/y.git"
        );
        assert_eq!(
            validate_git_url("git@github.com:x/y.git").unwrap(),
            "git@github.com:x/y.git"
        );
        assert_eq!(
            validate_git_url("owner/repo").unwrap(),
            "https://github.com/owner/repo.git"
        );
    }

    #[test]
    fn rejects_bad_shorthand_segments() {
        assert!(validate_git_url("/repo").is_err());
        assert!(validate_git_url("owner/").is_err());
        assert!(validate_git_url("./repo").is_err());
        assert!(validate_git_url("owner/..").is_err());
    }

    #[test]
    fn validates_plugin_ids() {
        assert!(valid_plugin_id("my-plugin_2"));
        assert!(!valid_plugin_id(""));
        assert!(!valid_plugin_id(".."));
        assert!(!valid_plugin_id("a/b"));
        assert!(!valid_plugin_id("a b"));
        assert!(!valid_plugin_id("../evil"));
    }

    #[test]
    fn rejects_file_urls_dashes_empty_and_whitespace() {
        assert!(validate_git_url("file:///etc/passwd").is_err());
        assert!(validate_git_url("file://localhost/x").is_err());
        assert!(validate_git_url("--upload-pack=evil").is_err());
        assert!(validate_git_url("").is_err());
        assert!(validate_git_url("   ").is_err());
        assert!(validate_git_url("owner/repo evil").is_err());
        assert!(validate_git_url("not-a-url").is_err());
    }
}
