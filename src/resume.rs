//! OSC 7577 program resume: the per-terminal token, strict report verification, and the
//! one record a terminal keeps. See the Program Resume Protocol, revision 0.5.
//!
//! Trust is deliberately narrow: a report only becomes a record when its `mac` proves it
//! knows this terminal's token, and a record only runs when the user asks for it and the
//! program is trusted in the configuration.

use std::io::Read;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The token a terminal hands to its first process and expects back, hashed, in reports.
pub struct ResumeToken(String);

const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_-";

impl ResumeToken {
    pub fn generate() -> ResumeToken {
        let mut bytes = [0u8; 32];
        let filled = std::fs::File::open("/dev/urandom")
            .and_then(|mut file| file.read_exact(&mut bytes))
            .is_ok();
        if !filled {
            // A clock and pid are not a cryptographic source; this only keeps the token
            // unique when the system has no random device at all.
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or_default();
            bytes = [nanos as u8; 32];
        }
        let token = bytes
            .iter()
            .map(|byte| ALPHABET[(byte & 63) as usize] as char)
            .collect();
        ResumeToken(token)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// One accepted resume report: what to run, where, and who reported it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ResumeRecord {
    pub argv: Vec<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    pub pid: u32,
    pub time: u64,
}

impl ResumeRecord {
    /// The program name the trust list matches: the bare name or the path's file name.
    pub fn program(&self) -> &str {
        let first = self.argv.first().map(String::as_str).unwrap_or_default();
        first.rsplit('/').next().unwrap_or(first)
    }
}

/// What a report did to the record.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    /// The mac or time failed, or the body was malformed: no effect at all.
    Ignored,
    /// Verified but not usable: the owner's record is removed.
    Rejected,
    /// A new record.
    Set,
    /// A `clear` report removed the record.
    Cleared,
}

/// Seconds since the Unix epoch, the protocol's clock.
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

#[cfg(test)]
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Compares a digest with its lowercase hex encoding in constant time: every byte of the
/// digest is always mixed in, so a matching prefix leaks nothing. The caller already
/// guarantees `mac_hex` is 64 lowercase-hex characters.
fn mac_eq(digest: &[u8], mac_hex: &str) -> bool {
    let mut diff = u8::from(mac_hex.len() != digest.len() * 2);
    for (i, byte) in digest.iter().enumerate() {
        let high = mac_hex.as_bytes().get(i * 2).copied().unwrap_or(0);
        let low = mac_hex.as_bytes().get(i * 2 + 1).copied().unwrap_or(0);
        diff |= byte ^ ((unhex(high) << 4) | unhex(low));
    }
    diff == 0
}

fn unhex(b: u8) -> u8 {
    match b {
        b'0'..=b'9' => b - b'0',
        b'a'..=b'f' => b - b'a' + 10,
        _ => 0,
    }
}

fn valid_value(value: &str) -> bool {
    value.bytes().all(|b| {
        b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b',' | b'+' | b'/' | b'=' | b'-')
    })
}

fn decode(value: &str) -> Option<String> {
    let bytes = STANDARD
        .decode(value)
        .or_else(|_| STANDARD_NO_PAD.decode(value))
        .ok()?;
    let text = String::from_utf8(bytes).ok()?;
    if text.chars().any(char::is_control) {
        return None;
    }
    Some(text)
}

fn valid_argv(argv: &[String]) -> bool {
    let Some(first) = argv.first() else {
        return false;
    };
    if first.is_empty() {
        return false;
    }
    if first.contains('/') || first.contains('\\') {
        first.starts_with('/')
    } else {
        !first.starts_with('-')
    }
}

/// Applies one OSC 7577 body. `record` is this terminal's single record (last write wins).
pub fn handle_report(
    body: &str,
    token: &str,
    now: u64,
    record: &mut Option<ResumeRecord>,
) -> Outcome {
    if body == "?" {
        return Outcome::Ignored;
    }
    let Some((payload, mac)) = body.rsplit_once(":mac=") else {
        return Outcome::Ignored;
    };
    if mac.len() != 64 || !mac.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Outcome::Ignored;
    }
    let mut hasher = Sha256::new();
    hasher.update(payload.as_bytes());
    hasher.update(b":");
    hasher.update(token.as_bytes());
    if !mac_eq(&hasher.finalize(), &mac.to_ascii_lowercase()) {
        return Outcome::Ignored;
    }

    let mut pid = None;
    let mut time = None;
    let mut argv = None;
    let mut cwd = None;
    let mut clear = false;
    let mut need = Vec::new();
    for pair in payload.split(':') {
        let Some((key, value)) = pair.split_once('=') else {
            return Outcome::Ignored;
        };
        if key.is_empty() || !key.bytes().all(|b| b.is_ascii_lowercase()) || !valid_value(value) {
            return Outcome::Ignored;
        }
        match key {
            "pid" => pid = value.parse::<u32>().ok(),
            "time" => time = value.parse::<u64>().ok(),
            "argv" => {
                let elements: Option<Vec<String>> =
                    value.split(',').map(decode).collect::<Option<_>>();
                argv = elements;
            }
            "cwd" => cwd = decode(value),
            "clear" if value == "1" => clear = true,
            "need" => need = value.split(',').map(str::to_string).collect(),
            // Unknown keys are ignored unless `need` names them.
            _ => {}
        }
    }

    // The owner is known only once pid parses; a rejected report removes its record.
    let owner = pid;
    let Some(pid) = pid else {
        return Outcome::Ignored;
    };
    let Some(time) = time else {
        return Outcome::Ignored;
    };
    if now.abs_diff(time) > 60 {
        return Outcome::Ignored;
    }
    if let Some(existing) = record
        && existing.pid == pid
        && time < existing.time
    {
        return Outcome::Ignored;
    }
    if need.iter().any(|key| {
        !matches!(
            key.as_str(),
            "pid" | "time" | "mac" | "argv" | "cwd" | "clear" | "need"
        )
    }) {
        return reject(record, owner);
    }
    if clear == argv.is_some() {
        return reject(record, owner);
    }
    if clear {
        *record = None;
        return Outcome::Cleared;
    }
    let Some(argv) = argv else {
        return reject(record, owner);
    };
    if argv.len() > 64 || argv.iter().any(|arg| arg.len() > 4096) || !valid_argv(&argv) {
        return reject(record, owner);
    }
    if let Some(dir) = &cwd
        && (!dir.starts_with('/') || dir.len() > 4096)
    {
        return reject(record, owner);
    }
    *record = Some(ResumeRecord {
        argv,
        cwd,
        pid,
        time,
    });
    Outcome::Set
}

/// A verified report the terminal does not accept removes its owner's record: the old
/// command is no longer what the program would resume.
fn reject(record: &mut Option<ResumeRecord>, owner: Option<u32>) -> Outcome {
    if record.as_ref().is_some_and(|r| Some(r.pid) == owner) {
        *record = None;
    }
    Outcome::Rejected
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(token: &str, payload: &str) -> String {
        let mut hasher = Sha256::new();
        hasher.update(payload.as_bytes());
        hasher.update(b":");
        hasher.update(token.as_bytes());
        format!("{payload}:mac={}", hex(&hasher.finalize()))
    }

    fn encoded(text: &str) -> String {
        STANDARD.encode(text)
    }

    #[test]
    fn mac_eq_accepts_only_the_exact_digest() {
        let digest = [0xabu8; 32];
        let good = hex(&digest);
        assert!(mac_eq(&digest, &good));

        // One flipped nibble anywhere fails.
        for i in 0..64 {
            let mut bad = good.clone().into_bytes();
            bad[i] = if bad[i] == b'a' { b'b' } else { b'a' };
            let bad = String::from_utf8(bad).unwrap();
            assert!(!mac_eq(&digest, &bad), "flipped nibble {i} accepted");
        }

        assert!(!mac_eq(&digest, "ab"));
        assert!(!mac_eq(&digest, ""));
    }

    #[test]
    fn a_signed_report_sets_a_record() {
        let token = "dummy-token-replace-me";
        let payload = format!(
            "pid=4242:time=1000:argv={},{}:cwd={}",
            encoded("nvim"),
            encoded("-S"),
            encoded("/home/user/project")
        );
        let mut record = None;
        assert_eq!(
            handle_report(&report(token, &payload), token, 1000, &mut record),
            Outcome::Set
        );
        let record = record.unwrap();
        assert_eq!(record.argv, vec!["nvim", "-S"]);
        assert_eq!(record.cwd.as_deref(), Some("/home/user/project"));
        assert_eq!(record.program(), "nvim");
    }

    #[test]
    fn a_bad_mac_or_stale_time_is_ignored() {
        let token = "dummy-token-replace-me";
        let payload = format!("pid=7:time=1000:argv={}", encoded("claude"));
        let mut record = None;
        assert_eq!(
            handle_report(&report("wrong", &payload), token, 1000, &mut record),
            Outcome::Ignored
        );
        assert!(record.is_none());
        assert_eq!(
            handle_report(&report(token, &payload), token, 1200, &mut record),
            Outcome::Ignored
        );
        assert!(record.is_none());
    }

    #[test]
    fn clear_removes_the_record_and_a_rejection_removes_the_owner() {
        let token = "dummy-token-replace-me";
        let mut record = None;
        let payload = format!("pid=7:time=1000:argv={}", encoded("claude"));
        handle_report(&report(token, &payload), token, 1000, &mut record);
        assert!(record.is_some());

        let clear = String::from("pid=7:time=1001:clear=1");
        assert_eq!(
            handle_report(&report(token, &clear), token, 1001, &mut record),
            Outcome::Cleared
        );
        assert!(record.is_none());

        handle_report(&report(token, &payload), token, 1000, &mut record);
        let bad = format!("pid=7:time=1002:argv={}", encoded("relative/path"));
        assert_eq!(
            handle_report(&report(token, &bad), token, 1002, &mut record),
            Outcome::Rejected
        );
        assert!(record.is_none(), "a rejection removes the owner's record");
    }

    #[test]
    fn need_rejects_unimplemented_keys() {
        let token = "dummy-token-replace-me";
        let mut record = None;
        let payload = format!("pid=7:time=1000:need=future:argv={}", encoded("claude"));
        assert_eq!(
            handle_report(&report(token, &payload), token, 1000, &mut record),
            Outcome::Rejected
        );
    }

    #[test]
    fn tokens_are_long_enough_and_unique() {
        let a = ResumeToken::generate();
        let b = ResumeToken::generate();
        assert!((22..=64).contains(&a.as_str().len()));
        assert_ne!(a.as_str(), b.as_str());
        assert!(
            a.as_str()
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        );
    }
}
