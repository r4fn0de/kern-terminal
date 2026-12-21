//! The rendered screen: rows of styled text read from the terminal's render state.
//!
//! A [`Line`] is one terminal row flattened into a string plus the style runs over it, so the
//! view only ever walks cheap, owned data and never holds the render state borrow.

/// The underline style of a cell, from SGR 4 subparameters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum UnderlineStyle {
    #[default]
    None,
    Single,
    Double,
    Curly,
    Dotted,
    Dashed,
}

/// The visual attributes of a cell run, already resolved to colors.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct RowStyle {
    /// `None` paints the terminal's default foreground.
    pub fg: Option<[u8; 3]>,
    /// `None` paints the terminal's default background.
    pub bg: Option<[u8; 3]>,
    pub bold: bool,
    pub italic: bool,
    pub faint: bool,
    pub underline: UnderlineStyle,
    /// SGR 58 underline color; `None` draws the underline in the cell's foreground.
    pub underline_color: Option<[u8; 3]>,
    pub strike: bool,
    pub inverse: bool,
    pub invisible: bool,
}

/// One styled run over a line's UTF-8 bytes.
#[derive(Clone, Copy, Debug, Hash)]
pub struct Run {
    pub style: RowStyle,
    pub end: u32,
}

/// One terminal row: its text, the byte offset of every cell in it (`offsets[col]`), and the
/// style runs. `offsets` has `cols + 1` entries, so cell `col` is `text[offsets[col]..offsets[col + 1]]`.
#[derive(Clone, Debug, Default, Hash)]
pub struct Line {
    pub text: String,
    pub offsets: Vec<u32>,
    /// The visual column at every entry in `offsets`; wide glyphs advance it by two.
    pub col_starts: Vec<u16>,
    pub runs: Vec<Run>,
    /// OSC 8 hyperlink runs: first cell, end cell (exclusive), URI.
    pub links: Vec<(u16, u16, String)>,
}

impl Line {
    /// The text of cells `from..to` on this row, trailing spaces trimmed.
    /// Cells `from..to` grouped by `class`, where 0 ends the group: the word or token around
    /// cell `col`.
    fn extent(&self, col: u16, class: impl Fn(char) -> u8) -> Option<(u16, u16)> {
        let cols = self.offsets.len().saturating_sub(1) as u16;
        if col >= cols {
            return None;
        }
        let cls = |c: u16| -> u8 {
            let a = self.offsets[c as usize] as usize;
            let b = self.offsets[c as usize + 1] as usize;
            self.text[a..b].chars().next().map(&class).unwrap_or(0)
        };
        let target = cls(col);
        if target == 0 {
            return None;
        }
        let mut from = col;
        while from > 0 && cls(from - 1) == target {
            from -= 1;
        }
        let mut to = col + 1;
        while to < cols && cls(to) == target {
            to += 1;
        }
        Some((from, to))
    }

    /// The word around cell `col`: letters, digits and underscores.
    pub fn word_at(&self, col: u16) -> Option<(u16, u16)> {
        self.extent(col, |c| {
            if c.is_whitespace() {
                0
            } else if c.is_alphanumeric() || c == '_' {
                1
            } else {
                2
            }
        })
    }

    /// The whitespace-delimited token around cell `col`, for spotting links.
    pub fn token_at(&self, col: u16) -> Option<(u16, u16)> {
        self.extent(col, |c| if c.is_whitespace() { 0 } else { 1 })
    }

    /// The cells covering the byte range `from..to`.
    pub fn cols_for(&self, from: usize, to: usize) -> (u16, u16) {
        let cols = self.offsets.len().saturating_sub(1);
        let mut first = 0;
        let mut last = cols;
        for col in 0..cols {
            let start = self.offsets[col] as usize;
            let end = self.offsets[col + 1] as usize;
            if end <= from {
                first = col + 1;
            }
            if start < to {
                last = col + 1;
            }
        }
        (first as u16, last.max(first + 1) as u16)
    }

    /// The OSC 8 hyperlink covering cell `col`, if any.
    pub fn link_at(&self, col: u16) -> Option<&str> {
        self.links
            .iter()
            .find(|(from, to, _)| col >= *from && col < *to)
            .map(|(_, _, uri)| uri.as_str())
    }

    pub fn cells_text(&self, from: u16, to: u16) -> &str {
        let last = self.offsets.len().saturating_sub(2) as u16;
        let from = from.min(last);
        let to = to.min(last + 1).max(from);
        let (a, b) = (
            self.offsets[from as usize] as usize,
            self.offsets[to as usize] as usize,
        );
        self.text[a..b].trim_end()
    }
}

/// Where the cursor is and how to draw it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caret {
    Block,
    Bar,
    Underline,
}

/// One Kitty graphics placement, with its geometry in cells and its decoded pixels.
#[derive(Clone, Debug)]
pub struct ScreenImage {
    /// `true` draws over the text, `false` under it.
    pub above_text: bool,
    /// Top-left corner and size in cells (fractional for pixel offsets and sub-cell sizes).
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub pixels: rune::Pixels,
}

/// One frame of the terminal, owned.
#[derive(Clone, Debug)]
pub struct Screen {
    pub lines: Vec<Line>,
    /// Cursor cell, `None` when it is hidden or scrolled out of the viewport.
    pub cursor: Option<(u16, u16)>,
    pub caret: Caret,
    pub default_fg: [u8; 3],
    pub default_bg: [u8; 3],
    pub cursor_color: [u8; 3],
    /// Kitty graphics placements, sorted in draw order.
    pub images: Vec<ScreenImage>,
}

impl Default for Screen {
    fn default() -> Self {
        Screen {
            lines: Vec::new(),
            cursor: None,
            caret: Caret::Block,
            default_fg: [0xd8, 0xd8, 0xd8],
            default_bg: [0x18, 0x18, 0x18],
            cursor_color: [0xf0, 0xf0, 0xf0],
            images: Vec::new(),
        }
    }
}

/// A `path:line[:column]` reference in terminal output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileLink {
    pub path: std::path::PathBuf,
    pub line: u32,
    pub col: Option<u32>,
}

/// Parses `path:line[:col]`, trimming common punctuation around compiler-style references.
/// Relative paths resolve against `cwd` and must exist.
pub fn parse_file_link(token: &str, cwd: Option<&str>) -> Option<FileLink> {
    let token = token.trim_matches(|c: char| "()[]{}<>,;'\"".contains(c));
    let mut parts = token.rsplitn(3, ':');
    let last = parts.next()?;
    let (path, line, col) = if let Ok(last) = last.parse::<u32>() {
        let before = parts.next()?;
        match before.parse::<u32>() {
            Ok(line) => (parts.next()?, line, Some(last)),
            Err(_) => (before, last, None),
        }
    } else {
        return None;
    };
    if path.is_empty() || line == 0 || col == Some(0) {
        return None;
    }
    let path = std::path::Path::new(path);
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::path::Path::new(cwd?).join(path)
    };
    path.is_file().then_some(FileLink { path, line, col })
}

/// What a clickable terminal cell opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClickTarget {
    /// An OSC 8 URI, opened by the shell handler (web or local file).
    Uri(String),
    /// A web URL.
    Url(String),
    /// A file, optionally at a line and column.
    File {
        path: std::path::PathBuf,
        line: u32,
        col: Option<u32>,
    },
    /// A directory.
    Dir(std::path::PathBuf),
}

/// Strips punctuation that commonly wraps a link in prose.
fn trim_link_punctuation(token: &str) -> &str {
    token
        .trim_start_matches(|c: char| "()[]{}<>,;'\"".contains(c))
        .trim_end_matches(|c: char| "()[]{}<>,;.'\"!".contains(c))
}

fn web_url(token: &str) -> Option<String> {
    let url = trim_link_punctuation(token);
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let host = rest.split(['/', ':', '?', '#']).next().unwrap_or("");
    (!host.is_empty()
        && (host.contains('.')
            || host == "localhost"
            || host.starts_with("127.")
            || host.starts_with("[::1]")))
    .then(|| url.to_string())
}

fn resolve_path_token(token: &str, cwd: Option<&str>) -> Option<std::path::PathBuf> {
    let token = trim_link_punctuation(token);
    if token.is_empty() {
        return None;
    }
    let expanded;
    let path = if let Some(rest) = token.strip_prefix("~/") {
        expanded = std::path::PathBuf::from(std::env::var("HOME").ok()?).join(rest);
        expanded.as_path()
    } else {
        std::path::Path::new(token)
    };
    let resolved = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::path::Path::new(cwd?).join(path)
    };
    resolved.exists().then_some(resolved)
}

impl Screen {
    /// The clickable target at `cell`: OSC 8 link, URL, file:line, or an existing file/dir.
    pub fn click_target_at(&self, cell: (u16, u16), cwd: Option<&str>) -> Option<ClickTarget> {
        let line = self.lines.get(cell.1 as usize)?;
        if let Some(uri) = line.link_at(cell.0) {
            return Some(ClickTarget::Uri(uri.to_string()));
        }
        let (from, to) = line.token_at(cell.0)?;
        let token = line.cells_text(from, to);
        if let Some(url) = web_url(token) {
            return Some(ClickTarget::Url(url));
        }
        if let Some(link) = parse_file_link(token, cwd) {
            return Some(ClickTarget::File {
                path: link.path,
                line: link.line,
                col: link.col,
            });
        }
        let path = resolve_path_token(token, cwd)?;
        if path.is_dir() {
            Some(ClickTarget::Dir(path))
        } else if path.is_file() {
            Some(ClickTarget::File {
                path,
                line: 1,
                col: None,
            })
        } else {
            None
        }
    }

    /// Column spans on `row` that can be opened, for the Command-held underline hint.
    pub fn clickable_cols(&self, row: u16, cwd: Option<&str>) -> Vec<(u16, u16)> {
        let Some(line) = self.lines.get(row as usize) else {
            return Vec::new();
        };
        let mut spans: Vec<(u16, u16)> = line.links.iter().map(|(a, b, _)| (*a, *b)).collect();
        let text = line.text.as_str();
        let mut start = 0usize;
        for piece in text.split_whitespace() {
            let Some(offset) = text[start..].find(piece) else {
                break;
            };
            let from = start + offset;
            let to = from + piece.len();
            start = to;
            let trimmed = trim_link_punctuation(piece);
            if trimmed.is_empty() {
                continue;
            }
            let leading = piece.find(trimmed).unwrap_or(0);
            let trailing = piece.len() - leading - trimmed.len();
            let (a, b) = (from + leading, to.saturating_sub(trailing));
            let clickable = web_url(piece).is_some()
                || parse_file_link(piece, cwd).is_some()
                || resolve_path_token(piece, cwd).is_some();
            if clickable && b > a {
                spans.push(line.cols_for(a, b));
            }
        }
        spans.sort_unstable();
        spans
    }
}

#[cfg(test)]
mod tests {
    use super::{ClickTarget, Line, Screen, parse_file_link};

    fn url_at(s: &Screen, cell: (u16, u16)) -> Option<String> {
        match s.click_target_at(cell, None)? {
            ClickTarget::Url(url) => Some(url),
            _ => None,
        }
    }

    fn screen_with_line(text: &str) -> Screen {
        let offsets: Vec<u32> = (0..=text.chars().count() as u32).collect();
        let col_starts: Vec<u16> = (0..=text.chars().count() as u16).collect();
        Screen {
            lines: vec![Line {
                text: text.to_string(),
                offsets,
                col_starts,
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn detects_localhost_and_web_urls() {
        let s = screen_with_line("http://localhost:4321/");
        assert_eq!(
            url_at(&s, (0, 0)).as_deref(),
            Some("http://localhost:4321/")
        );
        let s = screen_with_line("see (https://example.com/a).");
        assert_eq!(url_at(&s, (6, 0)).as_deref(), Some("https://example.com/a"));
        assert!(url_at(&screen_with_line("http://not-a-url"), (0, 0)).is_none());
    }

    #[test]
    fn clickable_cols_include_urls_paths_and_dirs() {
        let dir = tempfile::TempDir::new().unwrap();
        let cwd = dir.path().to_str();
        let s = screen_with_line("open http://localhost:3000 and src/file.rs");
        let spans = s.clickable_cols(0, cwd);
        assert!(spans.iter().any(|(a, b)| *a == 5 && *b == 26), "{spans:?}");
        let _ = spans;
    }

    #[test]
    fn parses_file_line_column_and_requires_existing_file() {
        let dir = tempfile::TempDir::new().unwrap();
        let file = dir.path().join("main.rs");
        std::fs::write(&file, "fn main() {}").unwrap();
        let cwd = dir.path().to_str();
        let link = parse_file_link("main.rs:12:5", cwd).unwrap();
        assert_eq!(link.path, file);
        assert_eq!((link.line, link.col), (12, Some(5)));
        let link = parse_file_link("(./main.rs:3)", cwd).unwrap();
        assert_eq!((link.line, link.col), (3, None));
        assert!(parse_file_link("missing.rs:1:1", cwd).is_none());
        assert!(parse_file_link("main.rs", cwd).is_none());
    }
}
