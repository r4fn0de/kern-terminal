//! Custom theme files: `.toml` and `.json` palettes discovered in the `themes` folder next
//! to the config file. Files are plain data — no Lua, no editor — and the folder is scanned
//! again while Settings is open so edits appear without a restart.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};

use crate::config::theme::CustomTheme;

#[derive(serde::Deserialize)]
#[serde(try_from = "String")]
struct Hex([u8; 3]);

impl TryFrom<String> for Hex {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let hex = value
            .strip_prefix('#')
            .filter(|s| s.len() == 6 && s.bytes().all(|c| c.is_ascii_hexdigit()))
            .ok_or("expected #rrggbb")?;
        let [_, r, g, b] = u32::from_str_radix(hex, 16)
            .map_err(|_| "expected #rrggbb")?
            .to_be_bytes();
        Ok(Self([r, g, b]))
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Palette {
    name: String,
    dark: bool,
    fg: Hex,
    bg: Hex,
    cursor: Hex,
    selection: Hex,
    ansi: [Hex; 16],
}

impl TryFrom<Palette> for CustomTheme {
    type Error = &'static str;

    fn try_from(palette: Palette) -> Result<Self, Self::Error> {
        let name = palette.name.trim();
        if name.is_empty() || name.chars().any(char::is_control) {
            return Err("name must be non-empty text without control characters");
        }
        let theme = CustomTheme {
            name: name.to_string(),
            dark: palette.dark,
            fg: palette.fg.0,
            bg: palette.bg.0,
            cursor: palette.cursor.0,
            selection: palette.selection.0,
            ansi: palette.ansi.map(|c| c.0),
        };
        // The brightness metadata has to agree with the actual colors, or the palette would
        // drive chrome of the opposite appearance. Hue is the author's choice.
        let fg = crate::config::theme::color(theme.fg).luminance();
        let bg = crate::config::theme::color(theme.bg).luminance();
        if fg == bg || (fg > bg) != theme.dark {
            return Err("dark must match the foreground/background brightness");
        }
        Ok(theme)
    }
}

/// Whether a file name is safe as a config value: the simple `key = "value"` syntax cannot
/// round-trip path separators, control characters, `#` comments or quotes.
pub(crate) fn valid_filename(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name
            .chars()
            .all(|c| !c.is_control() && !matches!(c, '/' | '\\' | '#' | '"' | '\''))
}

/// The themes discovered in one folder scan, keyed by exact file name. Files that fail to
/// parse or validate keep their siblings loadable and land in `errors` instead.
#[derive(Default, PartialEq, Debug)]
pub(crate) struct Catalog {
    pub(crate) themes: BTreeMap<String, CustomTheme>,
    pub(crate) errors: Vec<String>,
}

/// The `themes` folder beside the active config file; `None` when there is no config path.
pub(crate) fn directory() -> Option<PathBuf> {
    Some(crate::config::Config::path()?.with_file_name("themes"))
}

fn is_theme_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("toml") || ext.eq_ignore_ascii_case("json"))
}

fn parse_file(text: &str, json: bool) -> Result<CustomTheme, String> {
    let palette: Palette = if json {
        serde_json::from_str(text).map_err(|err| err.to_string())?
    } else {
        toml::from_str(text).map_err(|err| err.message().to_owned())?
    };
    CustomTheme::try_from(palette).map_err(str::to_string)
}

impl Catalog {
    /// Reads the regular, non-hidden `.toml`/`.json` files directly inside `dir` — never
    /// symlinks or subdirectories — in file-name order. A missing folder is empty, not an
    /// error; unreadable or invalid files are reported by name and skipped.
    pub(crate) fn load(dir: &Path) -> Self {
        let mut catalog = Catalog::default();
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return catalog,
            Err(err) => {
                catalog
                    .errors
                    .push(format!("Cannot read the themes folder: {err}"));
                return catalog;
            }
        };
        let mut names: Vec<PathBuf> = entries
            .flatten()
            .filter(|entry| {
                entry.file_type().is_ok_and(|kind| kind.is_file())
                    && is_theme_file(&entry.path())
                    && !entry.file_name().to_string_lossy().starts_with('.')
            })
            .map(|entry| entry.path())
            .collect();
        names.sort();
        for path in names {
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            if !valid_filename(&name) {
                catalog.errors.push(format!(
                    "{name}: file names with quotes, # or control characters are not supported"
                ));
                continue;
            }
            let json = path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("json"));
            match read_limited(&path) {
                Ok(Some(text)) => match parse_file(&text, json) {
                    Ok(theme) => {
                        catalog.themes.insert(name, theme);
                    }
                    Err(err) => {
                        let short: String = err
                            .lines()
                            .next()
                            .unwrap_or("invalid theme")
                            .chars()
                            .take(180)
                            .collect();
                        catalog.errors.push(format!("{name}: {short}"));
                    }
                },
                Ok(None) => catalog
                    .errors
                    .push(format!("{name}: file is too large (64 KiB maximum)")),
                Err(err) => catalog.errors.push(format!("{name}: {err}")),
            }
        }
        catalog
    }

    /// The file theme configured for one brightness, when it exists and actually matches it.
    pub(crate) fn selected(
        &self,
        config: &crate::config::Config,
        dark: bool,
    ) -> Option<&CustomTheme> {
        self.themes
            .get(config.theme_file(dark)?)
            .filter(|palette| palette.dark == dark)
    }
}

/// A file's text, or `None` when it exceeds the 64 KiB budget (one byte past the limit
/// proves it without reading unbounded data).
fn read_limited(path: &Path) -> std::io::Result<Option<String>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(65537)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 65536 {
        return Ok(None);
    }
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "not valid UTF-8"))
}

/// File-name, modification time and size for every candidate theme file: the change
/// signature the watcher polls. Content scanning stays in `Catalog::load`.
fn signature(dir: &Path) -> BTreeMap<String, (Option<std::time::SystemTime>, u64)> {
    let mut out = BTreeMap::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|kind| kind.is_file()) || !is_theme_file(&entry.path()) {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            out.insert(
                entry.file_name().to_string_lossy().to_string(),
                (meta.modified().ok(), meta.len()),
            );
        }
    }
    out
}

/// A running folder watch: the receiving end of the catalog channel plus the worker's stop
/// signal. Dropping it ends the worker promptly, even while no files are changing.
pub(crate) struct Watch {
    pub(crate) rx: Receiver<Catalog>,
    _stop: Sender<()>,
}

/// Watches `dir` off the UI thread: sends the initial catalog at once, then re-scans file
/// metadata once a second and sends a fresh catalog whenever files are added, edited or
/// deleted, waking the app each time.
pub(crate) fn watch(dir: PathBuf, waker: rune::Waker) -> Watch {
    let (out_tx, rx) = std::sync::mpsc::channel();
    let (stop_tx, stop_rx) = std::sync::mpsc::channel::<()>();
    std::thread::spawn(move || {
        let mut last = signature(&dir);
        let _ = out_tx.send(Catalog::load(&dir));
        waker();
        while matches!(
            stop_rx.recv_timeout(std::time::Duration::from_secs(1)),
            Err(RecvTimeoutError::Timeout)
        ) {
            let now = signature(&dir);
            if now == last {
                continue;
            }
            last = now;
            if out_tx.send(Catalog::load(&dir)).is_err() {
                break;
            }
            waker();
        }
    });
    Watch { rx, _stop: stop_tx }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HARBOR: &str = include_str!("../../examples/themes/harbor.toml");
    const LINEN: &str = include_str!("../../examples/themes/linen.json");

    fn write(dir: &Path, name: &str, contents: &str) {
        std::fs::write(dir.join(name), contents).unwrap();
    }

    #[test]
    fn load_reads_both_examples_and_skips_non_themes() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "harbor.toml", HARBOR);
        write(dir.path(), "linen.json", LINEN);
        write(dir.path(), "notes.txt", "not a theme");
        std::fs::create_dir(dir.path().join("nested.toml")).unwrap();

        let catalog = Catalog::load(dir.path());
        assert!(catalog.errors.is_empty(), "{:?}", catalog.errors);
        let harbor = &catalog.themes["harbor.toml"];
        assert_eq!(harbor.name, "Harbor");
        assert!(harbor.dark);
        assert_eq!(harbor.bg, [0x11, 0x23, 0x31]);
        assert_eq!(harbor.ansi.len(), 16);
        let linen = &catalog.themes["linen.json"];
        assert_eq!(linen.name, "Linen");
        assert!(!linen.dark);
        assert_eq!(linen.bg, [0xfa, 0xf5, 0xeb]);
        assert!(!catalog.themes.contains_key("notes.txt"));
        assert!(!catalog.themes.contains_key("nested.toml"));
    }

    #[test]
    fn load_reports_bad_files_and_keeps_good_siblings() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "harbor.toml", HARBOR);
        write(
            dir.path(),
            "bad-hex.toml",
            &HARBOR.replace("#dbeaf2", "dbeaf2"),
        );
        write(
            dir.path(),
            "short-ansi.json",
            &LINEN.replace(",\n        \"#efe6d2\"", ""),
        );
        write(dir.path(), "broken.toml", "name = [unterminated");
        write(
            dir.path(),
            "unknown-field.toml",
            &format!("{HARBOR}extra = 1\n"),
        );

        let catalog = Catalog::load(dir.path());
        assert!(
            catalog.themes.contains_key("harbor.toml"),
            "good sibling survives"
        );
        assert_eq!(catalog.themes.len(), 1);
        assert_eq!(catalog.errors.len(), 4, "{:?}", catalog.errors);
        assert!(
            catalog
                .errors
                .iter()
                .any(|err| err.starts_with("bad-hex.toml") && err.contains("#rrggbb")),
            "{:?}",
            catalog.errors
        );
        assert!(
            catalog
                .errors
                .iter()
                .any(|err| err.starts_with("short-ansi.json")),
            "wrong ansi arity is an error: {:?}",
            catalog.errors
        );
    }

    #[test]
    fn load_rejects_brightness_mismatch_and_control_names() {
        let dir = tempfile::tempdir().unwrap();
        // Harbor's colors are dark; lying about the brightness must fail.
        write(
            dir.path(),
            "lying.toml",
            &HARBOR.replace("dark = true", "dark = false"),
        );
        write(dir.path(), "blank.toml", &HARBOR.replace("Harbor", ""));
        write(
            dir.path(),
            "equal.json",
            &LINEN.replace("#332e28", "#faf5eb"),
        );
        let catalog = Catalog::load(dir.path());
        assert!(catalog.themes.is_empty());
        assert_eq!(catalog.errors.len(), 3, "{:?}", catalog.errors);
        assert_eq!(
            catalog
                .errors
                .iter()
                .filter(|err| err.contains("brightness"))
                .count(),
            2,
            "mismatched and equal luminances both fail: {:?}",
            catalog.errors
        );
    }

    #[test]
    fn load_ignores_a_missing_directory() {
        let catalog = Catalog::load(Path::new("/definitely/not/a/themes/folder"));
        assert!(catalog.themes.is_empty());
        assert!(catalog.errors.is_empty());
    }

    #[test]
    fn load_rejects_oversized_files() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "big.toml", &"x".repeat(70000));
        let catalog = Catalog::load(dir.path());
        assert!(catalog.themes.is_empty());
        assert!(
            catalog.errors.iter().any(|err| err.contains("too large")),
            "{:?}",
            catalog.errors
        );
    }

    #[test]
    fn filenames_validate_for_simple_config_syntax() {
        assert!(valid_filename("harbor.toml"));
        assert!(valid_filename("My Theme.toml"));
        assert!(!valid_filename(""));
        assert!(!valid_filename("a/b.toml"));
        assert!(!valid_filename("a\\b.toml"));
        assert!(!valid_filename("quote\".toml"));
        assert!(!valid_filename("quote'.toml"));
        assert!(!valid_filename("hash#.toml"));
        assert!(!valid_filename("ctrl\u{7}.toml"));
    }

    #[test]
    fn watch_sends_initial_catalog_and_reloads_on_edits() {
        let dir = tempfile::tempdir().unwrap();
        let (wake_tx, wake_rx) = std::sync::mpsc::channel();
        let waker: rune::Waker = std::sync::Arc::new(move || {
            let _ = wake_tx.send(());
        });
        let watch = watch(dir.path().to_path_buf(), waker);

        let initial = watch
            .rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("initial catalog");
        assert!(initial.themes.is_empty());

        write(dir.path(), "harbor.toml", HARBOR);
        let added = watch
            .rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("catalog after add");
        assert!(added.themes.contains_key("harbor.toml"));

        // Same file name, new colors: the edit itself reloads.
        write(
            dir.path(),
            "harbor.toml",
            &HARBOR.replace("#112331", "#102030"),
        );
        let edited = watch
            .rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("catalog after edit");
        assert_eq!(edited.themes["harbor.toml"].bg, [0x10, 0x20, 0x30]);

        std::fs::remove_file(dir.path().join("harbor.toml")).unwrap();
        let deleted = watch
            .rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("catalog after delete");
        assert!(deleted.themes.is_empty());
        for _ in 0..4 {
            wake_rx
                .recv_timeout(std::time::Duration::from_secs(5))
                .expect("worker wakes after each scan");
        }

        drop(watch);
        // Dropping disconnects the stop channel, so the worker exits instead of scanning on.
        assert_eq!(
            wake_rx.recv_timeout(std::time::Duration::from_secs(5)),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
        );
    }
}
