//! Persistent local sessions: one independent session-host subprocess per persistent pty.
//!
//! The host is the same binary re-executed with `--session-host`. It owns the shell's pty
//! and the authoritative terminal, so quitting or updating the app never kills running
//! programs. Clients attach over a private Unix socket in a per-user directory derived
//! from the config directory; the wire protocol is versioned length-prefixed JSON headers
//! with raw byte payloads. There is no daemon, no network access, and nothing persists
//! user output or tokens to disk.

pub(crate) mod client;
pub(crate) mod host;

pub(crate) use host::run_host;

use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::terminal::CommandBlock;
use crate::terminal::resume::ResumeRecord;

/// Every connection starts with this magic; a mismatch is never a kern peer.
pub(crate) const MAGIC: &[u8; 8] = b"KERNPTY1";
/// Frames larger than this are hostile or corrupt; nothing legitimate comes close.
const MAX_FRAME: u32 = 4 * 1024 * 1024;
/// One input or output chunk. Larger writes are split before sending.
pub(crate) const IO_CHUNK: usize = 64 * 1024;
/// The ghostty snapshot is bounded so a corrupt length can never exhaust memory.
pub(crate) const MAX_SNAPSHOT: u32 = 256 * 1024 * 1024;
/// How long a handshake or info query may take before the peer is considered dead.
pub(crate) const HANDSHAKE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// A fresh random session id: 12 bytes as 24 lowercase hex characters.
pub(crate) fn new_id() -> io::Result<String> {
    let mut bytes = [0u8; 12];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Only lowercase hex ids ever reach the filesystem or a socket path.
pub(crate) fn valid_id(id: &str) -> bool {
    id.len() == 24
        && id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn hex16(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The base directory every persistent session socket lives in, validated for exclusive
/// ownership. Derived from the config directory so test isolation just works.
pub(crate) fn session_dir() -> io::Result<PathBuf> {
    let config = crate::plugins::manifest::config_dir()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no config directory available"))?;
    session_dir_for(&config)
}

/// The short socket directory for one config namespace: Darwin's sun_path is small, so the
/// config path contributes only a hash. The directory must be a real (not symlinked)
/// directory owned by this user with no group or other access.
pub(crate) fn session_dir_for(config_dir: &Path) -> io::Result<PathBuf> {
    // SAFETY: geteuid is always safe to call; it has no preconditions.
    let euid = unsafe { libc::geteuid() };
    let hash = Sha256::digest(config_dir.as_os_str().as_encoded_bytes());
    let dir = PathBuf::from(format!("/tmp/kern-{euid}-{}", &hex16(&hash)[..16]));
    // Atomic create with private permissions; an existing directory is validated below.
    match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
        Err(err) => return Err(err),
    }
    // Refuse a symlink, a foreign directory, or one shared with other users rather than
    // chmodding a path we do not recognize.
    let meta = std::fs::symlink_metadata(&dir)?;
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("session path {} is not a plain directory", dir.display()),
        ));
    }
    if meta.uid() != euid || meta.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "session directory {} has wrong ownership or permissions",
                dir.display()
            ),
        ));
    }
    Ok(dir)
}

/// The socket path for one session id inside the validated directory.
pub(crate) fn socket_path(dir: &Path, id: &str) -> io::Result<PathBuf> {
    if !valid_id(id) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid session id",
        ));
    }
    Ok(dir.join(format!("{id}.sock")))
}

/// Spawns hosts for persisted shell specs whose socket is gone.
pub(crate) fn ensure_sessions() {
    client::ensure_sessions();
}

/// Installs (or refreshes) the macOS LaunchAgent that runs `kern --session-supervisor` at
/// login and keeps it alive. No-op on other platforms.
pub(crate) fn ensure_supervisor_agent() {
    #[cfg(target_os = "macos")]
    {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
            return;
        };
        let dir = home.join("Library").join("LaunchAgents");
        let path = dir.join("dev.kern.sessions.plist");
        let escape = |s: &str| {
            s.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
        };
        let plist = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\n  <key>Label</key><string>dev.kern.sessions</string>\n  <key>ProgramArguments</key><array><string>{}</string><string>--session-supervisor</string></array>\n  <key>RunAtLoad</key><true/>\n  <key>KeepAlive</key><true/>\n  <key>ProcessType</key><string>Background</string>\n</dict></plist>\n",
            escape(&exe.to_string_lossy())
        );
        let current = std::fs::read_to_string(&path).ok();
        if current.as_deref() == Some(plist.as_str()) {
            return;
        }
        if std::fs::create_dir_all(&dir).is_err()
            || crate::platform::fsutil::write_private_file(&path, plist).is_err()
        {
            return;
        }
        // SAFETY: getuid is always safe to call; it has no preconditions and cannot fail.
        let uid = unsafe { libc::getuid() };
        let domain = format!("gui/{uid}");
        let _ = std::process::Command::new("launchctl")
            .args(["bootout", &domain])
            .arg(&path)
            .output();
        let _ = std::process::Command::new("launchctl")
            .args(["bootstrap", &domain])
            .arg(&path)
            .output();
    }
}

/// Directory holding one persisted [`Launch`] spec per shell session so a supervisor can
/// bring shells back after a reboot.
pub(crate) fn spec_dir() -> io::Result<PathBuf> {
    crate::plugins::manifest::config_dir()
        .map(|dir| dir.join("sessions"))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no config directory"))
}

pub(crate) fn spec_path(dir: &Path, id: &str) -> io::Result<PathBuf> {
    if !valid_id(id) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid session id",
        ));
    }
    Ok(dir.join(format!("{id}.json")))
}

/// Persists a session's launch spec for reboot recovery.
pub(crate) fn save_spec(launch: &Launch) -> io::Result<()> {
    save_spec_in(&spec_dir()?, launch)
}

pub(crate) fn save_spec_in(dir: &Path, launch: &Launch) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let path = spec_path(dir, &launch.id)?;
    let text = serde_json::to_string_pretty(launch).map_err(io::Error::other)?;
    crate::platform::fsutil::write_private_file(&path, text)
}

/// Removes a session's persisted launch spec; missing files are fine.
pub(crate) fn remove_spec(id: &str) {
    if let Ok(dir) = spec_dir() {
        remove_spec_in(&dir, id);
    }
}

pub(crate) fn remove_spec_in(dir: &Path, id: &str) {
    if let Ok(path) = spec_path(dir, id) {
        let _ = std::fs::remove_file(path);
    }
}

/// Every persisted launch spec on disk; unreadable entries are skipped.
pub(crate) fn specs() -> Vec<Launch> {
    spec_dir().map(|dir| specs_in(&dir)).unwrap_or_default()
}

pub(crate) fn specs_in(dir: &Path) -> Vec<Launch> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .filter_map(|text| serde_json::from_str::<Launch>(&text).ok())
        .filter(|launch| valid_id(&launch.id) && !launch.argv.is_empty())
        .collect()
}

/// What a session lists as. `pid` is the shell or program inside the pty, never the host;
/// the struct is informational, not a control handle.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Info {
    pub id: String,
    pub pid: u32,
    pub attached: bool,
    pub cwd: Option<String>,
    pub title: String,
    /// Icon key of the app currently in the foreground, `shell` when idle. Older hosts
    /// omit it; on macOS the client then checks the PTY's foreground process group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Explicit terminal-reported activity (OSC 7501 / 9;4). Hosts older than this
    /// field simply omit it; nothing is ever synthesized here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<crate::terminal::program_status::TabActivity>,
}

/// Terminal colors in the host, so snapshots and detached output match the GUI theme.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Theme {
    pub dark: bool,
    pub fg: [u8; 3],
    pub bg: [u8; 3],
    pub cursor: [u8; 3],
    pub ansi: [[u8; 3]; 16],
}

/// Grid geometry; cell pixels keep kitty image placements consistent.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(crate) struct GridSize {
    pub cols: u16,
    pub rows: u16,
    pub cell_w: u32,
    pub cell_h: u32,
}

/// Scrollback limits applied to the authoritative terminal.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(crate) struct Limits {
    pub bytes: Option<usize>,
    pub lines: Option<usize>,
}

/// The private launch handshake. It only ever travels over the inherited socketpair, never
/// the published socket, so no client can ask a running host to execute anything.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Launch {
    pub id: String,
    pub argv: Vec<String>,
    pub shell: bool,
    pub pane: Option<usize>,
    pub cwd: Option<PathBuf>,
    pub integration: bool,
    /// Shell shims route agents into the native chat instead of their TUI.
    #[serde(default)]
    pub agents_as_chat: bool,
    pub size: GridSize,
    pub limits: Limits,
    pub theme: Option<Theme>,
    /// A resume record preserved across the restore, seeded into the fresh host so a
    /// missing session does not silently lose it. Never executed automatically.
    pub resume: Option<ResumeRecord>,
}

/// The first client frame on a published socket connection.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) enum Request {
    Info,
    Attach,
}

/// The host's answer to a request. `Ready` means the attach succeeded and server events
/// follow on the same stream.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) enum Reply {
    Info(Info),
    Busy,
    Error(String),
    Ready { generation: u64 },
}

/// Snapshot metadata mirrored next to the binary ghostty state: everything the terminal
/// bytes cannot carry. Blocks arrive as plain coordinates and are re-pinned on restore.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct AttachMeta {
    pub cwd: Option<String>,
    pub title: String,
    pub block_seq: usize,
    pub blocks: Vec<CommandBlock>,
    pub current: Option<CommandBlock>,
    /// How long the current command had already run when the snapshot was taken.
    pub current_elapsed: Option<std::time::Duration>,
    pub clear_command: bool,
    pub resume: Option<ResumeRecord>,
    pub program_status: Vec<(
        Option<String>,
        crate::terminal::program_status::ProgramRecord,
    )>,
    pub osc_scanner: crate::terminal::program_status::OscScanner,
    pub foreground_busy: bool,
    pub foreground_command: Option<String>,
}

/// Host to client events on an attached stream. `Snapshot` and `Output` carry raw bytes
/// after the header, sized by the embedded length.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) enum ServerEvent {
    Snapshot { len: u32, meta: Box<AttachMeta> },
    Output(u32),
    Foreground { busy: bool, command: Option<String> },
    Resume(Option<ResumeRecord>),
    Exited,
    Error(String),
}

/// Client to host commands on an attached stream. `Input` carries raw bytes after the
/// header, sized by the embedded length.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) enum ClientCommand {
    Input(u32),
    Resize(GridSize),
    Theme(Theme),
    Limits(Limits),
    Acknowledge,
    Close,
    TerminateForeground,
}

/// One length-prefixed JSON frame: u32 big-endian length then serde_json bytes.
pub(crate) fn write_json(w: &mut impl Write, m: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec(m).map_err(io::Error::other)?;
    if bytes.len() > MAX_FRAME as usize {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "frame too large to send",
        ));
    }
    w.write_all(&(bytes.len() as u32).to_be_bytes())?;
    w.write_all(&bytes)?;
    w.flush()
}

/// Reads one length-prefixed frame, rejecting zero and oversized lengths before allocating.
pub(crate) fn read_json<T: serde::de::DeserializeOwned>(r: &mut impl Read) -> io::Result<T> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len)?;
    let len = u32::from_be_bytes(len);
    if len == 0 || len > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid frame length {len}"),
        ));
    }
    let mut bytes = vec![0u8; len as usize];
    r.read_exact(&mut bytes)?;
    serde_json::from_slice(&bytes).map_err(io::Error::other)
}

/// Writes the protocol magic then one JSON frame: the start of every connection.
pub(crate) fn write_hello<T: Serialize>(w: &mut impl Write, m: &T) -> io::Result<()> {
    w.write_all(MAGIC)?;
    write_json(w, m)
}

/// Reads and verifies the protocol magic before any frame is accepted.
pub(crate) fn read_magic(r: &mut impl Read) -> io::Result<()> {
    let mut magic = [0u8; 8];
    r.read_exact(&mut magic)?;
    if &magic != MAGIC {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "not a kern session peer",
        ));
    }
    Ok(())
}

/// Reads exactly `len` payload bytes after a header, bounded by `cap`.
pub(crate) fn read_payload(r: &mut impl Read, len: u32, cap: u32) -> io::Result<Vec<u8>> {
    if len > cap {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("payload length {len} exceeds cap {cap}"),
        ));
    }
    let mut bytes = vec![0u8; len as usize];
    r.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// Sends one header plus optional raw payload as a single stream unit.
pub(crate) fn write_frame<H: Serialize>(
    w: &mut impl Write,
    header: &H,
    payload: Option<&[u8]>,
) -> io::Result<()> {
    write_json(w, header)?;
    if let Some(bytes) = payload {
        w.write_all(bytes)?;
        w.flush()?;
    }
    Ok(())
}

/// Lists live persistent sessions: validated sockets whose hosts answer a bounded private
/// info query. Dead, unresponsive, and foreign entries are skipped silently.
pub(crate) fn sessions() -> io::Result<Vec<Info>> {
    let dir = match session_dir() {
        Ok(dir) => dir,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    sessions_in(&dir)
}

pub(crate) fn sessions_in(dir: &Path) -> io::Result<Vec<Info>> {
    let mut out = Vec::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(out),
        Err(err) => return Err(err),
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(id) = name.strip_suffix(".sock") else {
            continue;
        };
        if !valid_id(id) {
            continue;
        }
        if let Ok(info) = client::query_info_in(dir, id) {
            out.push(info);
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(out)
}

/// Test harness support: the unit-test binary doubles as a session host when spawned with
/// the dedicated test name, so end-to-end tests exercise the real subprocess boundary
/// without a second binary. Child processes get the guard in their environment; nothing in
/// the test process itself is mutated.
#[cfg(test)]
pub(crate) mod testkit {
    use std::io;
    use std::os::unix::net::UnixStream;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};

    use super::{GridSize, Launch, Limits, new_id, write_hello};

    /// Spawns the test binary as a session host. `xdg` isolates the config namespace — and
    /// therefore the socket directory — per test.
    pub(crate) fn spawn_test_host(
        xdg: &Path,
        argv: &[String],
        shell: bool,
    ) -> io::Result<(String, UnixStream, Child)> {
        let id = new_id()?;
        let (mut parent_end, child_end) = UnixStream::pair()?;
        let exe = std::env::current_exe()?;
        let child = Command::new(exe)
            .arg("--exact")
            .arg("persistence::testkit::host_entry")
            .arg("--nocapture")
            .arg("--test-threads")
            .arg("1")
            .stdin(Stdio::from(std::os::unix::io::OwnedFd::from(child_end)))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .env("KERN_TEST_HOST", "1")
            .env("XDG_CONFIG_HOME", xdg)
            .env_remove("KERN_SESSION_ID")
            .env_remove("KERN_SOCKET")
            .env_remove("KERN_PANE")
            .spawn()?;
        let launch = Launch {
            id: id.clone(),
            argv: argv.to_vec(),
            shell,
            pane: None,
            cwd: None,
            integration: false,
            agents_as_chat: false,
            size: GridSize {
                cols: 80,
                rows: 24,
                cell_w: 8,
                cell_h: 17,
            },
            limits: Limits {
                bytes: None,
                lines: None,
            },
            theme: None,
            resume: None,
        };
        write_hello(&mut parent_end, &launch)?;
        Ok((id, parent_end, child))
    }

    /// The socket directory the spawned hosts use, matching their XDG namespace.
    pub(crate) fn test_dir(xdg: &Path) -> io::Result<PathBuf> {
        super::session_dir_for(&xdg.join("kern"))
    }

    /// Waits for a condition with a bounded timeout instead of sleeping fixed amounts.
    pub(crate) fn wait_for(mut condition: impl FnMut() -> bool, millis: u64) -> bool {
        let start = std::time::Instant::now();
        while start.elapsed() < std::time::Duration::from_millis(millis) {
            if condition() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        condition()
    }

    pub(crate) struct HostCleanup {
        pub child: Option<Child>,
    }

    impl HostCleanup {
        pub(crate) fn new(child: Child) -> Self {
            Self { child: Some(child) }
        }
    }

    impl Drop for HostCleanup {
        fn drop(&mut self) {
            // Only ever the host this test spawned: kill and reap so no test process is
            // left running, no matter how the test ended.
            if let Some(mut child) = self.child.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
    /// Writes one input command frame; chunking is never needed at test sizes.
    pub(crate) fn send_input(stream: &mut UnixStream, bytes: &[u8]) -> io::Result<()> {
        super::write_frame(
            stream,
            &super::ClientCommand::Input(bytes.len() as u32),
            Some(bytes),
        )
    }

    /// Reads one server event plus its raw payload from a raw stream, mirroring the client.
    pub(crate) fn read_server_event(
        stream: &mut UnixStream,
    ) -> io::Result<(super::ServerEvent, Vec<u8>)> {
        let event: super::ServerEvent = super::read_json(stream)?;
        let payload = match &event {
            super::ServerEvent::Snapshot { len, .. } => {
                super::read_payload(stream, *len, super::MAX_SNAPSHOT)?
            }
            super::ServerEvent::Output(len) => {
                super::read_payload(stream, *len, super::IO_CHUNK as u32)?
            }
            _ => Vec::new(),
        };
        Ok((event, payload))
    }

    /// Collects output text until `marker` appears or the timeout passes.
    pub(crate) fn read_until(
        stream: &mut UnixStream,
        text: &mut String,
        marker: &str,
        millis: u64,
    ) -> bool {
        stream
            .set_read_timeout(Some(std::time::Duration::from_millis(200)))
            .ok();
        let start = std::time::Instant::now();
        while start.elapsed() < std::time::Duration::from_millis(millis) {
            match read_server_event(stream) {
                Ok((_, payload)) if !payload.is_empty() => {
                    text.push_str(&String::from_utf8_lossy(&payload));
                    if text.contains(marker) {
                        return true;
                    }
                }
                Ok(_) => {}
                Err(_) => {
                    if text.contains(marker) {
                        return true;
                    }
                }
            }
        }
        text.contains(marker)
    }

    /// The host entry test: only ever does anything inside a spawned child carrying the
    /// guard. In a normal test run it returns immediately and passes vacuously.
    #[test]
    pub(crate) fn host_entry() {
        if std::env::var_os("KERN_TEST_HOST").is_some() {
            if let Err(err) = crate::persistence::run_host() {
                eprintln!("test host: {err}");
                std::process::exit(1);
            }
            std::process::exit(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::os::unix::net::UnixStream;

    use super::testkit::{
        HostCleanup, read_server_event, read_until, send_input, spawn_test_host, test_dir, wait_for,
    };
    use super::*;

    fn temp_xdg() -> tempfile::TempDir {
        tempfile::TempDir::new().expect("temp xdg")
    }

    #[test]
    fn ids_are_random_hex_and_validated() {
        let id = new_id().expect("id");
        assert_eq!(id.len(), 24);
        assert!(valid_id(&id));
        assert!(valid_id("0123456789abcdef01234567"));
        assert!(!valid_id("0123456789abcdef0123456"));
        assert!(!valid_id("0123456789abcdef012345678"));
        assert!(!valid_id("ABCDEF6789abcdef01234567"));
        assert!(!valid_id("0123456789abcdef0123456g"));
        assert!(!valid_id(""));
    }

    #[test]
    fn malformed_frames_and_magic_are_rejected() {
        // Zero and oversized lengths fail before any allocation.
        let zero: io::Result<serde_json::Value> = read_json(&mut &0u32.to_be_bytes()[..]);
        assert!(zero.is_err());
        let huge: io::Result<serde_json::Value> =
            read_json(&mut &(5 * 1024 * 1024u32).to_be_bytes()[..]);
        assert!(huge.is_err());
        // Wrong magic is not a kern peer.
        assert!(read_magic(&mut b"NOPESYN1".as_slice()).is_err());
        assert!(read_magic(&mut MAGIC.as_slice()).is_ok());
        // Garbage ids never produce socket paths.
        assert!(socket_path(Path::new("/tmp"), "not-an-id").is_err());
    }

    #[test]
    fn session_dir_is_private_and_rejects_loose_permissions() {
        let temp = tempfile::TempDir::new().expect("temp");
        let dir = session_dir_for(temp.path()).expect("session dir");
        assert!(dir.to_string_lossy().starts_with("/tmp/kern-"));
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&dir).expect("meta").permissions().mode() & 0o777,
            0o700
        );
        let hash_dir = session_dir_for(temp.path()).expect("again");
        assert_eq!(hash_dir, dir);

        // A loose or foreign-looking directory in its place is refused, never chmodded.
        std::fs::remove_dir(&dir).expect("remove dir");
        std::fs::create_dir(&dir).expect("recreate");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        assert!(
            session_dir_for(temp.path()).is_err(),
            "loose permissions are rejected"
        );
        assert_eq!(
            std::fs::metadata(&dir).expect("meta").permissions().mode() & 0o777,
            0o755,
            "unexpected permissions are never silently fixed"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn legacy_host_icons_follow_the_live_foreground_process() {
        let xdg = temp_xdg();
        let (id, mut stream, child) =
            spawn_test_host(xdg.path(), &[String::from("/bin/sh")], true).expect("spawn host");
        let _cleanup = HostCleanup::new(child);
        let dir = test_dir(xdg.path()).expect("dir");
        let _: Reply = read_json(&mut stream).expect("ready reply");
        let _ = read_server_event(&mut stream).expect("snapshot event");

        // Emulate a pre-upgrade host: same live shell, but no icon metadata at all.
        let mut legacy = client::query_info_in(&dir, &id).expect("info");
        legacy.icon = None;
        legacy.title = String::from("π - kern-terminal");
        assert!(
            client::with_legacy_icon(legacy.clone()).icon.is_none(),
            "an idle legacy shell stays iconless"
        );

        // A real foreground program in the test PTY is detected from the tty process
        // group — no titles, no resume history involved. Vim inside the isolated test
        // shell only: no user config, no swap, no writes.
        send_input(&mut stream, b"/usr/bin/vim -Nu NONE -i NONE -n\n").expect("input");
        assert!(
            wait_for(
                || client::with_legacy_icon(legacy.clone()).icon.as_deref() == Some("neovim"),
                4000
            ),
            "legacy host picks up the live foreground process"
        );
        // A conflicting known command never overrides an explicit shell report.
        let mut explicit = legacy.clone();
        explicit.icon = Some(String::from("shell"));
        assert_eq!(
            client::with_legacy_icon(explicit).icon.as_deref(),
            Some("shell")
        );
        // Quitting vim returns the legacy shell to iconless idle.
        send_input(&mut stream, b"\x1b:q!\r").expect("quit");
        assert!(
            wait_for(
                || client::with_legacy_icon(legacy.clone()).icon.is_none(),
                4000
            ),
            "legacy host goes back to idle when vim exits"
        );
    }

    #[test]
    fn detached_host_reports_current_app_then_idle_shell() {
        let xdg = temp_xdg();
        let (id, mut stream, child) =
            spawn_test_host(xdg.path(), &[String::from("/bin/sh")], true).expect("spawn host");
        let _cleanup = HostCleanup::new(child);
        let dir = test_dir(xdg.path()).expect("dir");
        let _: Reply = read_json(&mut stream).expect("ready reply");
        let _ = read_server_event(&mut stream).expect("snapshot event");
        // Simulated program signals only — no real Pi invocation anywhere.
        send_input(
            &mut stream,
            b"printf '\\033]7501;state=working:app=pi\\007'; sleep 1; printf '\\033]7501;state=done:app=pi\\007'\n",
        )
        .expect("input");
        let reports = |key: &str, detached: bool| {
            client::query_info_in(&dir, &id).is_ok_and(|info| {
                (!detached || !info.attached) && info.icon.as_deref() == Some(key)
            })
        };
        assert!(
            wait_for(|| reports("pi", false), 3000),
            "working app reported"
        );
        drop(stream);
        assert!(
            wait_for(|| reports("shell", true), 5000),
            "a finished program is history: the detached host is an idle shell"
        );
    }

    #[test]
    fn detached_host_uses_terminal_title_only_while_busy() {
        let xdg = temp_xdg();
        let (id, mut stream, child) =
            spawn_test_host(xdg.path(), &[String::from("/bin/sh")], true).expect("spawn host");
        let _cleanup = HostCleanup::new(child);
        let dir = test_dir(xdg.path()).expect("dir");
        let _: Reply = read_json(&mut stream).expect("ready reply");
        let _ = read_server_event(&mut stream).expect("snapshot event");
        send_input(&mut stream, b"printf '\\033]2;pnpm dev\\007'; sleep 2\n").expect("input");
        drop(stream);

        // Query the raw host reply: the macOS legacy compatibility layer must not mask
        // what the host itself reports.
        let raw_info = || -> io::Result<Info> {
            let path = socket_path(&dir, &id)?;
            let mut query = UnixStream::connect(&path)?;
            query.set_read_timeout(Some(std::time::Duration::from_millis(500)))?;
            write_hello(&mut query, &Request::Info)?;
            match read_json(&mut query)? {
                Reply::Info(info) => Ok(info),
                _ => Err(io::Error::other("unexpected info reply")),
            }
        };
        // Keep the same title through both checks: only the foreground job changes.
        let reports = |expected: &str| {
            let Ok(info) = raw_info() else { return false };
            if info.attached || info.title != "pnpm dev" || info.icon.as_deref() != Some(expected) {
                return false;
            }
            #[cfg(target_os = "macos")]
            for icon in [None, Some(String::from("shell"))] {
                let legacy = Info {
                    icon,
                    ..info.clone()
                };
                let resolved = client::with_legacy_icon(legacy);
                if resolved.icon.as_deref().unwrap_or("shell") != expected {
                    return false;
                }
            }
            true
        };
        assert!(
            wait_for(|| reports("pnpm"), 3500),
            "detached wrapper keeps the title-derived icon while the job runs"
        );
        assert!(
            wait_for(|| reports("shell"), 5000),
            "idle shell ignores the leftover title"
        );
    }

    #[test]
    fn host_echoes_input_and_busy_rejects_second_attach() {
        let xdg = temp_xdg();
        let (id, mut stream, child) =
            spawn_test_host(xdg.path(), &[String::from("/bin/sh")], true).expect("spawn host");
        let _cleanup = HostCleanup::new(child);
        let dir = test_dir(xdg.path()).expect("dir");

        // The initial inherited connection is attached: Ready, a snapshot, then output.
        let reply: Reply = read_json(&mut stream).expect("ready reply");
        assert!(matches!(reply, Reply::Ready { .. }), "ready, got {reply:?}");
        let (event, snapshot) = read_server_event(&mut stream).expect("snapshot event");
        assert!(
            matches!(event, ServerEvent::Snapshot { .. }),
            "snapshot first, got {event:?}"
        );
        assert!(
            !snapshot.is_empty(),
            "fresh hosts send a small empty snapshot"
        );

        // Typing into the shell produces the same bytes back on the stream.
        send_input(
            &mut stream,
            b"echo first-marker
",
        )
        .expect("input");
        let mut text = String::new();
        assert!(
            read_until(&mut stream, &mut text, "first-marker", 4000),
            "echo roundtrip, got {text:?}"
        );

        // While attached, a second client is told Busy and never steals the session.
        let path = socket_path(&dir, &id).expect("path");
        let mut second = UnixStream::connect(&path).expect("connect second");
        write_hello(&mut second, &Request::Attach).expect("hello");
        second
            .set_read_timeout(Some(std::time::Duration::from_secs(3)))
            .ok();
        let reply: Reply = read_json(&mut second).expect("busy reply");
        assert!(matches!(reply, Reply::Busy), "busy, got {reply:?}");

        // Info works even while attached, and its pid is the shell's, not the host's.
        let info = client::query_info_in(&dir, &id).expect("info");
        assert_eq!(info.id, id);
        assert!(info.attached, "info reports the attachment");
        assert!(info.pid > 0);
    }

    #[test]
    fn detach_reattach_keeps_pid_and_output_accumulates() {
        let xdg = temp_xdg();
        let (id, mut stream, child) =
            spawn_test_host(xdg.path(), &[String::from("/bin/sh")], true).expect("spawn host");
        let mut cleanup = HostCleanup::new(child);
        let dir = test_dir(xdg.path()).expect("dir");

        let _reply: Reply = read_json(&mut stream).expect("ready");
        let _snapshot = read_server_event(&mut stream).expect("snapshot");
        // The socket is private to this user.
        let socket = socket_path(&dir, &id).expect("path");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&socket)
                .expect("socket meta")
                .permissions()
                .mode()
                & 0o777,
            0o600,
            "the control socket is owner-only"
        );

        // Queue output that only appears after we are gone.
        send_input(
            &mut stream,
            b"sleep 1; echo detached-marker
",
        )
        .expect("input");
        let pid_before = client::query_info_in(&dir, &id).expect("info").pid;

        // EOF detaches without killing anything.
        drop(stream);
        assert!(
            wait_for(
                || client::query_info_in(&dir, &id).is_ok_and(|info| !info.attached),
                3000
            ),
            "host reports detached after EOF"
        );
        let pid_after = client::query_info_in(&dir, &id).expect("info").pid;
        assert_eq!(pid_before, pid_after, "same shell across the detach");
        // The shell kept running detached: give the queued output time to be produced.
        std::thread::sleep(std::time::Duration::from_millis(1100));

        // Reattach: the live stream continues on the same shell.
        let waker: rune::Waker = std::sync::Arc::new(|| {});
        let connection = client::attach_in(&dir, &id, waker).expect("reattach");
        connection
            .cmd_tx
            .try_send(crate::terminal::persistent::ClientFrame {
                header: ClientCommand::Input(
                    b"echo post-reattach
"
                    .len() as u32,
                ),
                payload: b"echo post-reattach
"
                .to_vec(),
            })
            .expect("queue input");
        // Events flow through the bounded queue: snapshot first, then output.
        let mut saw_snapshot = false;
        let mut snapshot_bytes = Vec::new();
        let mut output = String::new();
        let start = std::time::Instant::now();
        while start.elapsed() < std::time::Duration::from_millis(5000) {
            match connection.events.try_recv() {
                Ok(crate::terminal::persistent::ServerFrame::Snapshot(bytes, meta)) => {
                    saw_snapshot = true;
                    assert!(!bytes.is_empty());
                    assert_eq!(meta.program_status.len(), 0);
                    snapshot_bytes = bytes;
                }
                Ok(crate::terminal::persistent::ServerFrame::Output(bytes)) => {
                    output.push_str(&String::from_utf8_lossy(&bytes));
                }
                Ok(crate::terminal::persistent::ServerFrame::Exited) => break,
                Ok(_) => {}
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(20)),
            }
            if saw_snapshot && output.contains("post-reattach") {
                break;
            }
        }
        assert!(saw_snapshot, "reattach starts with a snapshot");
        // Output produced while detached is not re-streamed — it arrives inside the
        // snapshot. Grid text is stored as plain runs in the encoding, so a lossy scan is
        // a valid smoke check here; the mirror test in session::persistent verifies the
        // decoded grid properly.
        let snapshot_text = String::from_utf8_lossy(&snapshot_bytes).to_string();
        assert!(
            snapshot_text.contains("detached-marker"),
            "offline output is inside the snapshot grid"
        );
        assert!(
            output.contains("post-reattach"),
            "the same shell answers after reattach: {output:?}"
        );

        // An explicit close terminates the shell, the host, and the socket file.
        connection
            .cmd_tx
            .try_send(crate::terminal::persistent::ClientFrame {
                header: ClientCommand::Close,
                payload: Vec::new(),
            })
            .expect("close");
        drop(connection);
        let path = socket_path(&dir, &id).expect("path");
        assert!(
            wait_for(|| !path.exists(), 5000),
            "the host removes its socket when the session closes"
        );
        if let Some(mut child) = cleanup.child.take() {
            assert!(
                wait_for(|| child.try_wait().ok().flatten().is_some(), 5000),
                "the host process exits on close"
            );
            let _ = child.wait();
        }
    }

    #[test]
    fn terminate_under_busy_output_closes_host_and_socket() {
        // A shell flooding output while Close travels the other way: the writer only shuts
        // its write half down and the reader keeps draining, so the host never drops the
        // attachment for a failed output write before reading the Close.
        let xdg = temp_xdg();
        let (id, mut stream, child) =
            spawn_test_host(xdg.path(), &[String::from("/bin/sh")], true).expect("spawn host");
        let mut cleanup = HostCleanup::new(child);
        let dir = test_dir(xdg.path()).expect("dir");
        let _reply: Reply = read_json(&mut stream).expect("ready");
        let _snapshot = read_server_event(&mut stream).expect("snapshot");
        send_input(
            &mut stream,
            b"while true; do echo flood-line; done
",
        )
        .expect("input");
        // Let the flood start, then detach the initial connection entirely.
        let mut text = String::new();
        assert!(
            read_until(&mut stream, &mut text, "flood-line", 3000),
            "flood started"
        );
        drop(stream);
        assert!(wait_for(
            || client::query_info_in(&dir, &id).is_ok_and(|info| !info.attached),
            3000
        ));

        // Attach through a session mirror and terminate while the flood pours.
        let waker: rune::Waker = std::sync::Arc::new(|| {});
        let connection = client::attach_in(&dir, &id, waker).expect("attach");
        let mut session = crate::terminal::Session::new(80, 24).expect("mirror");
        session.install_link(id.clone(), connection);
        let start = std::time::Instant::now();
        while start.elapsed() < std::time::Duration::from_millis(3000) {
            session.drain();
            if session.persistent_connected() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            session.persistent_connected(),
            "mirror connected in the flood"
        );
        session.terminate_persistent();
        drop(session);

        // The host reads Close past the output flood: process exits, socket removed.
        let path = socket_path(&dir, &id).expect("path");
        assert!(
            wait_for(|| !path.exists(), 5000),
            "socket removed after terminate under load"
        );
        if let Some(mut child) = cleanup.child.take() {
            assert!(
                wait_for(|| child.try_wait().ok().flatten().is_some(), 5000),
                "host process exits after terminate under load"
            );
            let _ = child.wait();
        }
    }

    #[test]
    fn natural_shell_exit_ends_the_host() {
        let xdg = temp_xdg();
        let (id, mut stream, child) = spawn_test_host(
            xdg.path(),
            &[
                String::from("/bin/sh"),
                String::from("-c"),
                String::from("echo done; exit 0"),
            ],
            false,
        )
        .expect("spawn host");
        let mut cleanup = HostCleanup::new(child);
        let dir = test_dir(xdg.path()).expect("dir");
        let _reply: Reply = read_json(&mut stream).expect("ready");

        // The program exits on its own: final output, Exited, process ends, socket removed.
        let mut text = String::new();
        let mut saw_exited = false;
        let start = std::time::Instant::now();
        stream
            .set_read_timeout(Some(std::time::Duration::from_millis(300)))
            .ok();
        while start.elapsed() < std::time::Duration::from_millis(6000) {
            match read_server_event(&mut stream) {
                Ok((ServerEvent::Exited, _)) => {
                    saw_exited = true;
                    break;
                }
                Ok((_, payload)) => text.push_str(&String::from_utf8_lossy(&payload)),
                Err(_) => break,
            }
        }
        assert!(text.contains("done"), "final output is delivered: {text:?}");
        assert!(saw_exited, "Exited follows the final output");
        let path = socket_path(&dir, &id).expect("path");
        assert!(wait_for(|| !path.exists(), 5000), "socket cleaned on exit");
        if let Some(mut child) = cleanup.child.take() {
            assert!(
                wait_for(|| child.try_wait().ok().flatten().is_some(), 5000),
                "host exits with its shell"
            );
            let _ = child.wait();
        }
        // The dead session no longer appears in listings.
        assert!(
            sessions_in(&dir)
                .expect("list")
                .iter()
                .all(|info| info.id != id)
        );
    }
}

#[cfg(test)]
mod spec_tests {
    use super::*;

    #[test]
    fn launch_specs_round_trip_and_remove() {
        let dir = tempfile::TempDir::new().unwrap();
        let launch = Launch {
            id: new_id().unwrap(),
            argv: vec!["/bin/zsh".to_string(), "-l".to_string()],
            shell: true,
            pane: None,
            cwd: Some(std::path::PathBuf::from("/tmp")),
            integration: false,
            agents_as_chat: false,
            size: GridSize {
                cols: 80,
                rows: 24,
                cell_w: 8,
                cell_h: 16,
            },
            limits: Limits {
                bytes: None,
                lines: None,
            },
            theme: None,
            resume: None,
        };
        save_spec_in(dir.path(), &launch).unwrap();
        let loaded = specs_in(dir.path());
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].id, launch.id);
        assert_eq!(loaded[0].argv, launch.argv);
        remove_spec_in(dir.path(), &launch.id);
        assert!(specs_in(dir.path()).is_empty());
    }
}
