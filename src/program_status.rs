//! OSC 7501 program status reports, prompt boundaries, and full resets.

use std::collections::BTreeMap;

const MAX_OSC_BODY: usize = 8192;
const MAX_RECORDS: usize = 32;
const MAX_TEXT_BYTES: usize = 1024;

/// One tab's activity signal for the chrome: explicit OSC 7501 / 9;4 reports first,
/// the recency heuristic for recognized agents only when nothing authoritative exists.
/// `priority` orders competing panes of a split: lower wins, so live work always
/// outranks a sibling's finished marker.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) enum TabActivity {
    Blocked,
    Error,
    Paused,
    Working(Option<u8>),
    Done,
    Idle,
}

impl TabActivity {
    pub(crate) fn priority(self) -> u8 {
        match self {
            Self::Blocked => 0,
            Self::Error => 1,
            Self::Paused => 2,
            Self::Working(Some(_)) => 3,
            Self::Working(None) => 4,
            Self::Done => 5,
            Self::Idle => 6,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ProgramState {
    Idle,
    Working,
    Done,
    Blocked,
    Error,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum BlockedKind {
    Permission,
    Question,
    Auth,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProgramRecord {
    pub state: ProgramState,
    pub kind: Option<BlockedKind>,
    pub progress: Option<u8>,
    pub app: Option<String>,
    pub title: Option<String>,
    pub msg: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProgramSummary {
    pub state: ProgramState,
    pub kind: Option<BlockedKind>,
    pub progress: Option<u8>,
    pub app: Option<String>,
    pub title: Option<String>,
    pub msg: Option<String>,
}

impl ProgramSummary {
    pub fn label(&self) -> String {
        match self.state {
            ProgramState::Idle => String::from("Idle"),
            ProgramState::Working => String::from("Working"),
            ProgramState::Done => String::from("Done"),
            ProgramState::Error => String::from("Error"),
            ProgramState::Blocked => match self.kind {
                Some(BlockedKind::Permission) => String::from("Permission needed"),
                Some(BlockedKind::Question) => String::from("Waiting for answer"),
                Some(BlockedKind::Auth) => String::from("Auth required"),
                None => String::from("Needs you"),
            },
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum OscAction {
    Query7501,
    Report7501(String),
    PromptStart,
    /// OSC 133;C: the command is running and its output starts here. The value is the
    /// decoded `cmdline_url` field when the shell supplied a valid one.
    OutputStart(Option<String>),
    /// OSC 133;D: the command finished, with its exit code when the shell reported one.
    CommandDone(Option<i32>),
    /// CSI 2 J or CSI 3 J finished here: erase the display, and for mode 3 the scrollback.
    EraseDisplay(u8),
    /// The contiguous macOS clear sequence ED3, home, ED2 finished here.
    ClearScreenAndHistory,
    FullReset,
    /// A private-range OSC plugins can subscribe to (OSC 7502 and other `7xxx` payloads).
    CustomOsc {
        code: u32,
        body: String,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
enum ScanState {
    Ground,
    Escape,
    Csi,
    CsiErase(u8),
    Osc,
    OscEscape,
}

/// Incrementally recognizes OSC sequences even when pty reads split them anywhere.
/// Serialized mirror state stays bounded: the OSC buffer is capped while scanning.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct OscScanner {
    state: ScanState,
    osc: Vec<u8>,
    oversized: bool,
    after_ed3: Option<usize>,
}

impl Default for OscScanner {
    fn default() -> Self {
        Self {
            state: ScanState::Ground,
            osc: Vec::new(),
            oversized: false,
            after_ed3: None,
        }
    }
}

const CLEAR_TAIL: &[u8] = b"\x1b[H\x1b[2J";

impl OscScanner {
    #[cfg(test)]
    pub fn scan(&mut self, bytes: &[u8]) -> Vec<OscAction> {
        self.scan_at(bytes)
            .into_iter()
            .map(|(_, action)| action)
            .collect()
    }

    /// Scans one input chunk, returning each action with the offset just past the byte
    /// that completed it. The offsets let consumers interleave terminal input and actions
    /// exactly as they arrived.
    pub fn scan_at(&mut self, bytes: &[u8]) -> Vec<(usize, OscAction)> {
        let mut actions = Vec::new();
        for (index, &byte) in bytes.iter().enumerate() {
            let end = index + 1;
            if let Some(tail) = self.after_ed3 {
                self.after_ed3 = (CLEAR_TAIL.get(tail) == Some(&byte)).then_some(tail + 1);
            }
            match self.state {
                ScanState::Ground => {
                    if byte == 0x1b {
                        self.state = ScanState::Escape;
                    }
                }
                ScanState::Escape => match byte {
                    b']' => {
                        self.state = ScanState::Osc;
                        self.osc.clear();
                        self.oversized = false;
                    }
                    b'c' => {
                        self.state = ScanState::Ground;
                        actions.push((end, OscAction::FullReset));
                    }
                    b'[' => self.state = ScanState::Csi,
                    0x1b => {}
                    _ => self.state = ScanState::Ground,
                },
                ScanState::Csi => match byte {
                    digit @ (b'2' | b'3') => self.state = ScanState::CsiErase(digit - b'0'),
                    0x1b => self.state = ScanState::Escape,
                    _ => self.state = ScanState::Ground,
                },
                ScanState::CsiErase(mode) => match byte {
                    b'J' => {
                        self.state = ScanState::Ground;
                        if mode == 2 {
                            let action = if self.after_ed3 == Some(CLEAR_TAIL.len()) {
                                OscAction::ClearScreenAndHistory
                            } else {
                                OscAction::EraseDisplay(mode)
                            };
                            self.after_ed3 = None;
                            actions.push((end, action));
                        } else {
                            if mode == 3 {
                                self.after_ed3 = Some(0);
                            }
                            actions.push((end, OscAction::EraseDisplay(mode)));
                        }
                    }
                    0x1b => self.state = ScanState::Escape,
                    _ => self.state = ScanState::Ground,
                },
                ScanState::Osc => match byte {
                    0x07 => {
                        if let Some(action) = self.finish_osc() {
                            actions.push((end, action));
                        }
                        self.state = ScanState::Ground;
                    }
                    0x1b => self.state = ScanState::OscEscape,
                    _ => {
                        if self.osc.len() < MAX_OSC_BODY + 16 {
                            self.osc.push(byte);
                        } else {
                            self.oversized = true;
                        }
                    }
                },
                ScanState::OscEscape => match byte {
                    b'\\' => {
                        if let Some(action) = self.finish_osc() {
                            actions.push((end, action));
                        }
                        self.state = ScanState::Ground;
                    }
                    0x1b => {}
                    _ => self.state = ScanState::Ground,
                },
            }
        }
        actions
    }

    fn finish_osc(&mut self) -> Option<OscAction> {
        if self.oversized {
            return None;
        }
        let osc = std::str::from_utf8(&self.osc).ok()?;
        let (command, body) = osc.split_once(';')?;
        if body.len() > MAX_OSC_BODY {
            return None;
        }
        match command.trim() {
            "7501" => {
                if body.trim() == "?" {
                    Some(OscAction::Query7501)
                } else {
                    Some(OscAction::Report7501(body.to_string()))
                }
            }
            "133" if body == "A" || body.strip_prefix("A;").is_some() => {
                Some(OscAction::PromptStart)
            }
            "133" if body == "C" || body.strip_prefix("C;").is_some() => {
                let command = body.strip_prefix("C;").and_then(|fields| {
                    fields.split(';').find_map(|field| {
                        field.strip_prefix("cmdline_url=").and_then(percent_decode)
                    })
                });
                Some(OscAction::OutputStart(command))
            }
            "133" if body == "D" || body.strip_prefix("D;").is_some() => {
                let exit = body
                    .strip_prefix("D;")
                    .and_then(|value| value.split(';').next())
                    .and_then(|value| value.trim().parse::<i32>().ok());
                Some(OscAction::CommandDone(exit))
            }
            other => {
                // Private-use OSC codes (7000+) are forwarded to plugins; everything else
                // (titles, clipboard, working directory) is already handled by the terminal.
                if let Ok(code) = other.trim().parse::<u32>()
                    && code >= 7000
                    && code != 7501
                {
                    return Some(OscAction::CustomOsc {
                        code,
                        body: body.to_string(),
                    });
                }
                None
            }
        }
    }
}

pub(crate) fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len() {
                return None;
            }
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).ok()?;
            if !hex.as_bytes().iter().all(u8::is_ascii_hexdigit) {
                return None;
            }
            out.push(u8::from_str_radix(hex, 16).ok()?);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// OSC 7501 records keyed by hierarchical id; `None` is the root record.
#[derive(Default)]
pub struct ProgramStatusStore {
    records: BTreeMap<Option<String>, ProgramRecord>,
}

impl ProgramStatusStore {
    /// Every record as a flat list, for snapshot metadata (JSON has no non-string map keys).
    pub(crate) fn records_list(&self) -> Vec<(Option<String>, ProgramRecord)> {
        self.records
            .iter()
            .map(|(id, record)| (id.clone(), record.clone()))
            .collect()
    }

    /// Rebuilds a store from validated snapshot records, keeping the bounded size.
    pub(crate) fn from_records_list(list: Vec<(Option<String>, ProgramRecord)>) -> Self {
        let mut store = Self::default();
        for (id, record) in list.into_iter().take(MAX_RECORDS) {
            store.records.insert(id, record);
        }
        store
    }
}

impl ProgramStatusStore {
    pub const FEATURE_REPLY: &'static [u8] =
        b"\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\";

    pub fn apply(&mut self, body: &str) {
        let mut state = None;
        let mut id = None;
        let mut kind = None;
        let mut progress = None;
        let mut app = None;
        let mut title = None;
        let mut msg = None;

        for pair in body.split(':') {
            let Some((key, value)) = pair.split_once('=') else {
                continue;
            };
            let key = key.trim();
            let value = value.trim();
            if key.is_empty() {
                continue;
            }
            match key {
                "state" => state = Some(value),
                "id" => id = Some(value),
                "kind" => kind = Some(value),
                "progress" => progress = Some(value),
                "app" => app = Some(value),
                "title" => title = Some(value),
                "msg" => msg = Some(value),
                _ => {}
            }
        }

        let Some(state) = state else { return };
        let id = match id {
            Some(id) => {
                if !valid_id(id) {
                    return;
                }
                Some(id.to_string())
            }
            None => None,
        };

        let title = match title {
            Some(value) if !value.is_empty() => match decode_text(value) {
                Some(value) => Some(value),
                None => return,
            },
            Some(_) | None => None,
        };
        let msg = match msg {
            Some(value) if !value.is_empty() => match decode_text(value) {
                Some(value) => Some(value),
                None => return,
            },
            Some(_) | None => None,
        };
        if state == "clear" {
            self.clear(id.as_deref());
            return;
        }
        let state = match state {
            "idle" => ProgramState::Idle,
            "working" => ProgramState::Working,
            "done" => ProgramState::Done,
            "blocked" => ProgramState::Blocked,
            "error" => ProgramState::Error,
            _ => return,
        };
        let kind = if state == ProgramState::Blocked {
            kind.and_then(|kind| match kind {
                "permission" => Some(BlockedKind::Permission),
                "question" => Some(BlockedKind::Question),
                "auth" => Some(BlockedKind::Auth),
                _ => None,
            })
        } else {
            None
        };
        let progress = if matches!(state, ProgramState::Working | ProgramState::Blocked) {
            progress
                .and_then(|value| value.parse::<u8>().ok())
                .filter(|value| *value <= 100)
        } else {
            None
        };
        let app = app.filter(|value| valid_segment(value)).map(str::to_string);
        let record = ProgramRecord {
            state,
            kind,
            progress,
            app,
            title,
            msg,
        };
        let exists = self.records.contains_key(&id);
        if exists || self.records.len() < MAX_RECORDS {
            self.records.insert(id, record);
        }
    }

    pub fn on_prompt_start(&mut self) {
        self.records.retain(|_, record| {
            !matches!(record.state, ProgramState::Working | ProgramState::Blocked)
        });
    }

    pub fn on_full_reset(&mut self) {
        self.records.clear();
    }

    pub fn acknowledge_finished(&mut self) {
        self.records
            .retain(|_, record| !matches!(record.state, ProgramState::Done | ProgramState::Error));
    }

    fn primary(&self) -> Option<(&Option<String>, &ProgramRecord)> {
        self.records
            .iter()
            .min_by_key(|(_, record)| priority(record.state))
    }

    /// The primary record's state and progress without cloning its text: what the
    /// per-frame tab chrome needs on every idle poll.
    pub fn state_and_progress(&self) -> Option<(ProgramState, Option<u8>)> {
        let (_, record) = self.primary()?;
        Some((record.state, record.progress))
    }

    pub fn summary(&self) -> Option<ProgramSummary> {
        let (id, record) = self.primary()?;
        let mut record = record.clone();
        if record.app.is_none() {
            record.app = self.inherited_app(id.as_deref());
        }
        Some(ProgramSummary {
            state: record.state,
            kind: record.kind,
            progress: record.progress,
            app: record.app,
            title: record.title,
            msg: record.msg,
        })
    }

    fn clear(&mut self, id: Option<&str>) {
        let Some(id) = id else {
            self.records.clear();
            return;
        };
        let prefix = format!("{id}/");
        let keys: Vec<Option<String>> = self
            .records
            .keys()
            .filter(|key| {
                key.as_deref() == Some(id)
                    || key.as_deref().is_some_and(|key| key.starts_with(&prefix))
            })
            .cloned()
            .collect();
        for key in keys {
            self.records.remove(&key);
        }
    }

    fn inherited_app(&self, id: Option<&str>) -> Option<String> {
        let mut parts: Vec<&str> = id?.split('/').collect();
        while parts.len() > 1 {
            parts.pop();
            let ancestor = parts.join("/");
            if let Some(app) = self
                .records
                .get(&Some(ancestor))
                .and_then(|record| record.app.clone())
            {
                return Some(app);
            }
        }
        self.records
            .get(&None)
            .and_then(|record| record.app.clone())
    }
}

fn priority(state: ProgramState) -> u8 {
    match state {
        ProgramState::Blocked => 0,
        ProgramState::Error => 1,
        ProgramState::Working => 2,
        ProgramState::Done => 3,
        ProgramState::Idle => 4,
    }
}

fn valid_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment.len() <= 32
        && segment
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'+' | b'-'))
}

fn valid_id(id: &str) -> bool {
    let mut segments = id.split('/');
    let mut count = 0;
    for segment in &mut segments {
        count += 1;
        if !valid_segment(segment) {
            return false;
        }
    }
    count <= 4
}

fn decode_text(value: &str) -> Option<String> {
    let bytes = decode_base64(value)?;
    if bytes.len() > MAX_TEXT_BYTES {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    if text
        .chars()
        .any(|ch| matches!(ch, '\u{0}'..='\u{1f}' | '\u{7f}'..='\u{9f}'))
    {
        return None;
    }
    Some(text)
}

fn base64_value(byte: u8) -> Option<u32> {
    match byte {
        b'A'..=b'Z' => Some(u32::from(byte - b'A')),
        b'a'..=b'z' => Some(u32::from(byte - b'a') + 26),
        b'0'..=b'9' => Some(u32::from(byte - b'0') + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

fn decode_base64(value: &str) -> Option<Vec<u8>> {
    if value.is_empty() {
        return Some(Vec::new());
    }
    let bytes = value.as_bytes();
    let padding = bytes.iter().rev().take_while(|&&byte| byte == b'=').count();
    if padding > 2 || bytes[..bytes.len() - padding].contains(&b'=') {
        return None;
    }
    if padding > 0 && !bytes.len().is_multiple_of(4) {
        return None;
    }
    let data_len = bytes.len() - padding;
    if data_len == 0 || data_len % 4 == 1 {
        return None;
    }
    let trailing_bits = match data_len % 4 {
        2 => 4,
        3 => 2,
        _ => 0,
    };
    if trailing_bits > 0 {
        let last = base64_value(*bytes.get(data_len - 1)?)?;
        if last & ((1 << trailing_bits) - 1) != 0 {
            return None;
        }
    }
    let mut out = Vec::new();
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for &byte in &bytes[..data_len] {
        let value = base64_value(byte)?;
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buffer >> bits) & 0xff) as u8);
            if out.len() > MAX_TEXT_BYTES {
                return None;
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scanned(chunks: &[&[u8]]) -> Vec<OscAction> {
        let mut scanner = OscScanner::default();
        chunks
            .iter()
            .flat_map(|chunk| scanner.scan(chunk))
            .collect()
    }

    #[test]
    fn scanner_handles_split_chunks_and_both_terminators() {
        let actions = scanned(&[
            b"abc\x1b]750".as_slice(),
            b"1;state=work".as_slice(),
            b"ing\x07xyz\x1b]133;A\x1b".as_slice(),
            b"\\".as_slice(),
        ]);
        assert_eq!(
            actions,
            vec![
                OscAction::Report7501(String::from("state=working")),
                OscAction::PromptStart
            ]
        );
    }

    #[test]
    fn scan_at_reports_offsets_in_each_input_chunk() {
        let mut scanner = OscScanner::default();
        let actions = scanner.scan_at(b"ab\x1b]133;A\x07cd\x1b]133;C\x07");
        assert_eq!(
            actions,
            vec![
                (10, OscAction::PromptStart),
                (20, OscAction::OutputStart(None))
            ]
        );

        let mut scanner = OscScanner::default();
        assert!(scanner.scan_at(b"x\x1b]133;").is_empty());
        assert_eq!(
            scanner.scan_at(b"A\x07tail"),
            vec![(2, OscAction::PromptStart)]
        );
    }

    #[test]
    fn output_start_decodes_command_line_fields() {
        let actions = scanned(&[b"\x1b]133;C;cmdline_url=echo%20hi\x07"]);
        assert_eq!(
            actions,
            vec![OscAction::OutputStart(Some(String::from("echo hi")))]
        );
        assert_eq!(
            scanned(&[b"\x1b]133;C\x07"]),
            vec![OscAction::OutputStart(None)]
        );
        assert_eq!(
            scanned(&[b"\x1b]133;C;cmdline_url=bad%ZZ\x07"]),
            vec![OscAction::OutputStart(None)]
        );
    }

    #[test]
    fn scanner_detects_query_and_full_reset() {
        let actions = scanned(&[b"\x1b]7501;?\x07before\x1bcafter"]);
        assert_eq!(actions, vec![OscAction::Query7501, OscAction::FullReset]);
        assert_eq!(
            ProgramStatusStore::FEATURE_REPLY,
            b"\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\"
        );
    }

    #[test]
    fn scanner_recognizes_only_exact_erase_display_sequences() {
        let actions = scanned(&[
            b"before\x1b[".as_slice(),
            b"2".as_slice(),
            b"Jafter\x1b[3J".as_slice(),
        ]);
        assert_eq!(
            actions,
            vec![OscAction::EraseDisplay(2), OscAction::EraseDisplay(3)]
        );

        for sequence in [
            b"\x1b[J".as_slice(),
            b"\x1b[1J".as_slice(),
            b"\x1b[22J".as_slice(),
            b"\x1b[?3J".as_slice(),
            b"\x1b[2;3J".as_slice(),
        ] {
            assert_eq!(scanned(&[sequence]), vec![], "{sequence:?}");
        }
    }

    #[test]
    fn scanner_detects_only_contiguous_clear_screen_and_history() {
        let sequence = b"\x1b[3J\x1b[H\x1b[2J";
        let mut scanner = OscScanner::default();
        let mut actions = Vec::new();
        for byte in sequence {
            actions.extend(scanner.scan(&[*byte]));
        }
        assert_eq!(
            actions,
            vec![OscAction::EraseDisplay(3), OscAction::ClearScreenAndHistory]
        );

        let interrupted = b"\x1b[3Jnew\r\n\x1b[H\x1b[2J";
        assert_eq!(
            scanned(&[interrupted]),
            vec![OscAction::EraseDisplay(3), OscAction::EraseDisplay(2)]
        );
    }

    #[test]
    fn erase_display_scanning_restarts_at_escape() {
        let mut scanner = OscScanner::default();
        assert!(scanner.scan_at(b"\x1b[2").is_empty());
        assert_eq!(
            scanner.scan_at(b"\x1b[3J"),
            vec![(4, OscAction::EraseDisplay(3))]
        );
    }

    #[test]
    fn scanner_discards_oversized_reports() {
        let mut sequence = b"\x1b]7501;state=working:".to_vec();
        sequence.extend(std::iter::repeat_n(b'x', 8192));
        sequence.push(0x07);
        assert!(scanned(&[&sequence]).is_empty());
    }

    #[test]
    fn parses_every_state_and_fields() {
        let mut store = ProgramStatusStore::default();
        store.apply("state=working:progress=65:app=pi:title=aGVsbG8:msg=TmVlZHMgYXBwcm92YWw");
        let summary = store.summary().unwrap();
        assert_eq!(summary.state, ProgramState::Working);
        assert_eq!(summary.progress, Some(65));
        assert_eq!(summary.app.as_deref(), Some("pi"));
        assert_eq!(summary.title.as_deref(), Some("hello"));
        assert_eq!(summary.msg.as_deref(), Some("Needs approval"));

        store.apply("state=blocked:kind=permission");
        assert_eq!(store.summary().unwrap().state, ProgramState::Blocked);
        assert_eq!(store.summary().unwrap().kind, Some(BlockedKind::Permission));
        store.apply("state=idle");
        assert_eq!(store.summary().unwrap().state, ProgramState::Idle);
        store.apply("state=error");
        assert_eq!(store.summary().unwrap().state, ProgramState::Error);
        store.apply("state=done");
        assert_eq!(store.summary().unwrap().state, ProgramState::Done);
    }

    #[test]
    fn scanner_accepts_body_at_cap_and_discards_one_past_it() {
        let base = "state=working:x=";
        let padding = "x".repeat(8192 - base.len());
        let body = format!("{base}{padding}");
        assert_eq!(body.len(), 8192);
        let sequence = format!("\x1b]7501;{body}\x07");
        let actions = scanned(&[sequence.as_bytes()]);
        assert_eq!(actions, vec![OscAction::Report7501(body)]);

        let mut oversized = format!("\x1b]7501;{base}");
        oversized.push_str(&"x".repeat(8193 - base.len()));
        oversized.push('\x07');
        assert!(scanned(&[oversized.as_bytes()]).is_empty());
    }

    #[test]
    fn record_cap_ignores_new_records_but_replaces_existing_ones() {
        let mut store = ProgramStatusStore::default();
        for index in 0..32 {
            store.apply(&format!("state=idle:id=r{index}"));
        }
        store.apply("state=blocked:id=overflow");
        assert_eq!(store.summary().unwrap().state, ProgramState::Idle);

        store.apply("state=blocked:id=r0");
        assert_eq!(store.summary().unwrap().state, ProgramState::Blocked);
    }

    #[test]
    fn malformed_reports_are_rejected() {
        let mut store = ProgramStatusStore::default();
        for body in [
            "progress=40",
            "state=nonsense",
            "state=working:id=bad/id!",
            "state=working:id=a/b/c/d/e",
            "state=working:msg=not base64!",
            "state=working:title=aGVsbG8AA",
            "state=working:title==",
            "state=working:title=ab=",
        ] {
            store.apply(body);
            assert!(store.summary().is_none(), "{body}");
        }
        for body in [
            "state=working:msg=aGkA",     // C0 control
            "state=working:msg=YX9i",     // DEL
            "state=working:msg=YcKFYg==", // C1 control
            "state=working:msg=//8=",     // invalid UTF-8
        ] {
            store.apply(body);
            assert!(store.summary().is_none(), "{body}");
        }

        store.apply("state=working");
        assert!(store.summary().is_some());
        store.apply("state=clear:msg=not base64!");
        assert!(store.summary().is_some());
    }

    #[test]
    fn repeated_keys_last_wins_and_unknown_keys_are_ignored() {
        let mut store = ProgramStatusStore::default();
        store.apply("state=working:unknown=x:state=done:progress=20");
        let summary = store.summary().unwrap();
        assert_eq!(summary.state, ProgramState::Done);
        assert_eq!(summary.progress, None);

        store.apply("state=clear");
        store.apply("broken pair:state=working:progress=40");
        let summary = store.summary().unwrap();
        assert_eq!(summary.state, ProgramState::Working);
        assert_eq!(summary.progress, Some(40));
    }

    #[test]
    fn hierarchical_records_inherit_app_and_clear_descendants() {
        let mut store = ProgramStatusStore::default();
        store.apply("state=working:id=agent:app=pi");
        store.apply("state=blocked:id=agent/task:kind=question");
        let summary = store.summary().unwrap();
        assert_eq!(summary.state, ProgramState::Blocked);
        assert_eq!(summary.app.as_deref(), Some("pi"));
        store.apply("state=clear:id=agent");
        assert!(store.summary().is_none());

        store.apply("state=working:id=a");
        store.apply("state=done:id=b");
        store.apply("state=clear");
        assert!(store.summary().is_none());
    }

    #[test]
    fn lifecycle_prompt_acknowledge_and_reset() {
        let mut store = ProgramStatusStore::default();
        store.apply("state=working:id=w");
        store.apply("state=blocked:id=b");
        store.apply("state=done:id=d");
        store.apply("state=error:id=e");
        store.on_prompt_start();
        let summary = store.summary().unwrap();
        assert_eq!(summary.state, ProgramState::Error);
        store.acknowledge_finished();
        assert!(store.summary().is_none());

        store.apply("state=working");
        store.on_full_reset();
        assert!(store.summary().is_none());
    }

    #[test]
    fn priority_chooses_blocked_over_other_states() {
        let mut store = ProgramStatusStore::default();
        store.apply("state=error:id=e");
        store.apply("state=working:id=w");
        store.apply("state=blocked:id=b:kind=auth");
        let summary = store.summary().unwrap();
        assert_eq!(summary.state, ProgramState::Blocked);
        assert_eq!(summary.kind, Some(BlockedKind::Auth));
    }

    #[test]
    fn report_replacement_discards_old_fields() {
        let mut store = ProgramStatusStore::default();
        store.apply("state=blocked:kind=auth:msg=UXVlc3Rpb24/");
        store.apply("state=working");
        let summary = store.summary().unwrap();
        assert_eq!(summary.kind, None);
        assert_eq!(summary.msg, None);
    }
}
