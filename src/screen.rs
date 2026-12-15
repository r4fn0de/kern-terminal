//! The rendered screen: rows of styled text read from the terminal's render state.
//!
//! A [`Line`] is one terminal row flattened into a string plus the style runs over it, so the
//! view only ever walks cheap, owned data and never holds the render state borrow.

/// The visual attributes of a cell run, already resolved to colors.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowStyle {
    /// `None` paints the terminal's default foreground.
    pub fg: Option<[u8; 3]>,
    /// `None` paints the terminal's default background.
    pub bg: Option<[u8; 3]>,
    pub bold: bool,
    pub italic: bool,
    pub faint: bool,
    pub underline: bool,
    pub strike: bool,
}

/// One styled run over a line's UTF-8 bytes.
#[derive(Clone, Copy, Debug)]
pub struct Run {
    pub style: RowStyle,
    pub end: u32,
}

/// One terminal row: its text, the byte offset of every cell in it (`offsets[col]`), and the
/// style runs. `offsets` has `cols + 1` entries, so cell `col` is `text[offsets[col]..offsets[col + 1]]`.
#[derive(Clone, Debug, Default)]
pub struct Line {
    pub text: String,
    pub offsets: Vec<u32>,
    pub runs: Vec<Run>,
}

impl Line {
    /// The text of cells `from..to` on this row, trailing spaces trimmed.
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
        }
    }
}
