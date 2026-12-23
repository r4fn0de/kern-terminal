pub(crate) mod fsutil;
pub(crate) mod git_status;

pub(crate) fn notify(title: &str, body: &str) {
    #[cfg(target_os = "macos")]
    if mac_notify::post(title, body) {
        return;
    }
    let escape = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let script = format!(
        "display notification \"{}\" with title \"{}\"",
        escape(body),
        escape(title)
    );
    let _ = std::process::Command::new("osascript")
        .args(["-e", &script])
        .spawn();
}

/// Native macOS notifications through `UNUserNotificationCenter`. Only works for a bundled
/// app (Kern.app has an Info.plist bundle identifier); `post` returns false otherwise so the
/// caller can fall back to `osascript`.
#[cfg(target_os = "macos")]
mod mac_notify {
    use block2::RcBlock;
    use objc2::runtime::{AnyClass, AnyObject, Bool, NSObject};
    use objc2::{ClassType, define_class, msg_send};
    use objc2_foundation::NSString;
    use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
    use std::sync::{Mutex, OnceLock};

    #[link(name = "UserNotifications", kind = "framework")]
    unsafe extern "C" {}

    define_class!(
        #[unsafe(super(NSObject))]
        #[name = "KernNotificationDelegate"]
        struct NotifyDelegate;

        impl NotifyDelegate {
            #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
            fn will_present(
                &self,
                _center: &AnyObject,
                _notification: &AnyObject,
                completion: &block2::DynBlock<dyn Fn(usize)>,
            ) {
                // Banner | List | Sound | Badge: show even while Kern is frontmost.
                completion.call((27,));
            }
        }
    );

    const REQUESTING: u8 = 1;
    const GRANTED: u8 = 2;
    const DENIED: u8 = 3;

    static AUTH: AtomicU8 = AtomicU8::new(0);
    static PENDING: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    static DELEGATE: OnceLock<usize> = OnceLock::new();

    pub(super) fn post(title: &str, body: &str) -> bool {
        let Some(bundle_cls) = AnyClass::get(c"NSBundle") else {
            return false;
        };
        // SAFETY: AppKit singleton accessors return live objects; nil checks follow.
        // SAFETY: `mainBundle` is the process-lifetime NSBundle singleton; the receiver is
        // a live class object and the result is null-checked immediately.
        let main_bundle: *mut AnyObject = unsafe { msg_send![bundle_cls, mainBundle] };
        if main_bundle.is_null() {
            return false;
        }
        // SAFETY: `main_bundle` is the live NSBundle singleton (non-null above) and
        // `bundleIdentifier` returns a live or null object, checked immediately.
        let ident: *mut AnyObject = unsafe { msg_send![main_bundle, bundleIdentifier] };
        if ident.is_null() {
            return false;
        }
        let Some(center_cls) = AnyClass::get(c"UNUserNotificationCenter") else {
            return false;
        };
        // SAFETY: `currentNotificationCenter` returns the process-lifetime
        // UNUserNotificationCenter singleton; the result is null-checked immediately.
        let center: *mut AnyObject = unsafe { msg_send![center_cls, currentNotificationCenter] };
        if center.is_null() {
            return false;
        }
        install_delegate(center);

        if AUTH.load(Ordering::Acquire) == GRANTED {
            // SAFETY: `center` is the live process-lifetime `UNUserNotificationCenter`
            // singleton from `currentNotificationCenter` (non-null, checked above); `deliver`
            // only sends valid UserNotifications selectors to it and to objects it creates.
            unsafe { deliver(center, title, body) };
        } else {
            PENDING
                .lock()
                .unwrap()
                .push((title.to_owned(), body.to_owned()));
            let state = AUTH.load(Ordering::Acquire);
            if state != REQUESTING
                && AUTH
                    .compare_exchange(state, REQUESTING, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
            {
                request(center);
            }
        }
        true
    }

    fn install_delegate(center: *mut AnyObject) {
        DELEGATE.get_or_init(|| {
            // SAFETY: `new` returns a live instance; the pointer is kept for process lifetime
            // because `UNUserNotificationCenter.delegate` is weak.
            unsafe {
                let delegate: *mut AnyObject = msg_send![NotifyDelegate::class(), new];
                let _: () = msg_send![center, setDelegate: delegate];
                delegate as usize
            }
        });
    }

    fn request(center: *mut AnyObject) {
        let block = RcBlock::new(move |granted: Bool, _: *mut AnyObject| {
            // The block2 trampoline is `extern "C-unwind"`: it does not catch panics, so a
            // panic here would unwind across the UserNotifications framework's foreign
            // frames. Catch it and treat a failure as a dropped notification.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let granted = granted.as_bool();
                AUTH.store(if granted { GRANTED } else { DENIED }, Ordering::Release);
                // A poisoned mutex must never panic inside this foreign callback; the
                // pending queue it guards is recoverable from a poisoned state.
                let pending =
                    std::mem::take(&mut *PENDING.lock().unwrap_or_else(|e| e.into_inner()));
                if granted {
                    // The center is re-fetched here instead of carrying the raw pointer
                    // (as an integer) into the block: `currentNotificationCenter` returns
                    // the process-lifetime singleton, so re-fetching it is always live
                    // and needs no retain across the async boundary.
                    let Some(center_cls) = AnyClass::get(c"UNUserNotificationCenter") else {
                        return;
                    };
                    // SAFETY: `currentNotificationCenter` returns the process-lifetime
                    // UNUserNotificationCenter singleton; the result is null-checked
                    // immediately below.
                    let center: *mut AnyObject =
                        unsafe { msg_send![center_cls, currentNotificationCenter] };
                    if !center.is_null() {
                        for (title, body) in pending {
                            // SAFETY: `center` is the live singleton re-fetched and
                            // null-checked above; `deliver` only sends valid
                            // UserNotifications selectors to it and to objects it creates.
                            unsafe { deliver(center, &title, &body) }
                        }
                    }
                }
            }));
        });
        // SAFETY: `center` is live; options = Badge|Sound|Alert (1|2|4).
        unsafe {
            let _: () = msg_send![
                center,
                requestAuthorizationWithOptions: 7usize,
                completionHandler: &*block
            ];
        }
    }

    /// Posts a notification request to `center`.
    ///
    /// # Safety
    ///
    /// `center` must point to a live `UNUserNotificationCenter` for the duration of the
    /// call (the process-lifetime singleton from `currentNotificationCenter`). The message
    /// sends below rely on the UserNotifications API's selector/argument signatures, and
    /// `content` is retained by `new` and released exactly once here, so callers must not
    /// release it.
    unsafe fn deliver(center: *mut AnyObject, title: &str, body: &str) {
        // SAFETY: `center` is a live `UNUserNotificationCenter` per the caller contract
        // above; every selector and argument matches the UserNotifications API, and the
        // `content` object created by `new` is released exactly once at the end.
        unsafe {
            let Some(content_cls) = AnyClass::get(c"UNMutableNotificationContent") else {
                return;
            };
            let content: *mut AnyObject = msg_send![content_cls, new];
            if content.is_null() {
                return;
            }
            let title = NSString::from_str(title);
            let body = NSString::from_str(body);
            let _: () = msg_send![content, setTitle: &*title];
            let _: () = msg_send![content, setBody: &*body];
            if let Some(sound_cls) = AnyClass::get(c"UNNotificationSound") {
                let sound: *mut AnyObject = msg_send![sound_cls, defaultSound];
                if !sound.is_null() {
                    let _: () = msg_send![content, setSound: sound];
                }
            }
            let Some(req_cls) = AnyClass::get(c"UNNotificationRequest") else {
                return;
            };
            let ident =
                NSString::from_str(&format!("kern-{}", COUNTER.fetch_add(1, Ordering::Relaxed)));
            let req: *mut AnyObject = msg_send![
                req_cls,
                requestWithIdentifier: &*ident,
                content: content,
                trigger: std::ptr::null_mut::<AnyObject>()
            ];
            if !req.is_null() {
                let done = RcBlock::new(|_: *mut AnyObject| {});
                let _: () = msg_send![
                    center,
                    addNotificationRequest: req,
                    withCompletionHandler: &*done
                ];
            }
            let _: () = msg_send![content, release];
        }
    }
}

/// Opens a web URL with the system handler. Only `http`/`https` reach it: terminal links
/// are already restricted to them, and this keeps it that way for every future caller.
pub(crate) fn open_url(url: &str) {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        eprintln!("kern: refusing to open a non-web URL: {url}");
        return;
    }
    open_target(url);
}

/// Samples CPU percent and resident memory (KiB) for each pid through one `ps` call.
pub(crate) fn sample_process_usage(pids: &[u32]) -> Vec<(u32, f32, u64)> {
    if pids.is_empty() {
        return Vec::new();
    }
    let list = pids
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let Ok(output) = std::process::Command::new("ps")
        .args(["-o", "pid=,%cpu=,rss=", "-p", &list])
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let pid = parts.next()?.parse::<u32>().ok()?;
            let cpu = parts.next()?.parse::<f32>().ok()?;
            let rss = parts.next()?.parse::<u64>().ok()?;
            Some((pid, cpu, rss))
        })
        .collect()
}

/// Opens `path` at `line`/`col` in the configured editor (`editor`, then `$VISUAL`, then
/// `$EDITOR`). Without one, falls back to the platform's default text opener.
pub(crate) fn open_editor(
    path: &std::path::Path,
    line: u32,
    col: Option<u32>,
    configured: Option<&str>,
) {
    let editor = configured
        .map(str::to_string)
        .or_else(|| {
            std::env::var("VISUAL")
                .ok()
                .filter(|s| !s.trim().is_empty())
        })
        .or_else(|| {
            std::env::var("EDITOR")
                .ok()
                .filter(|s| !s.trim().is_empty())
        });
    let Some(editor) = editor else {
        let target = path.to_string_lossy();
        if cfg!(target_os = "macos") {
            let mut cmd = std::process::Command::new("open");
            cmd.arg("-t").arg(target.as_ref());
            if let Err(err) = cmd.spawn() {
                eprintln!("kern: could not open {target}: {err}");
            }
        } else {
            open_target(&target);
        }
        return;
    };
    let mut words = editor.split_whitespace();
    let Some(program) = words.next() else {
        return;
    };
    let base = std::path::Path::new(program)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(program);
    let mut cmd = std::process::Command::new(program);
    cmd.args(words);
    let spec = match col {
        Some(col) => format!("{}:{line}:{col}", path.display()),
        None => format!("{}:{line}", path.display()),
    };
    match base {
        "code" | "code-insiders" | "cursor" | "windsurf" | "codium" | "zed" => {
            cmd.arg("-g").arg(spec);
        }
        _ => {
            cmd.arg(format!("+{line}")).arg(path);
        }
    }
    if let Err(err) = cmd.spawn() {
        eprintln!(
            "kern: could not open {} in {program}: {err}",
            path.display()
        );
    }
}

/// Reveals a local path in the file manager (a directory or file the user already owns).
pub(crate) fn open_path(path: &str) {
    open_target(path);
}

fn open_target(target: &str) {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    if let Err(err) = std::process::Command::new(opener).arg(target).spawn() {
        eprintln!("kern: could not open {target}: {err}");
    }
}

/// Older persistent hosts expose the shell PID but not the foreground app.
#[cfg(target_os = "macos")]
pub(crate) fn tty_foreground_command(pid: u32) -> Option<String> {
    let pid = i32::try_from(pid).ok().filter(|id| *id > 0)?;
    // SAFETY: proc_bsdinfo contains only integer fields and arrays, valid when zeroed.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let len = std::mem::size_of_val(&info) as libc::c_int;
    // SAFETY: the pointer is aligned and writable for exactly one PROC_PIDTBSDINFO record.
    let written =
        unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), len) };
    if written != len
        || info.pbi_pid != pid as u32
        || info.e_tdev == u32::MAX
        || info.e_tpgid == info.pbi_pgid
    {
        return None;
    }
    let foreground = i32::try_from(info.e_tpgid).ok().filter(|id| *id > 0)?;
    process_command(foreground)
}

/// Resolves the real on-disk path of a process executable. Unlike the KERN_PROCARGS2
/// executable string this follows symlink chains, which is what disambiguates generic
/// launcher names (`agent`, `agent-host`) installed through versioned directories.
#[cfg(target_os = "macos")]
fn proc_real_path(pid: i32) -> Option<String> {
    use std::ffi::CStr;

    let mut buf = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: `buf` is valid writable memory for `buf.len()` bytes; proc_pidpath writes
    // at most that many bytes and returns the path length, or 0 on failure. The buffer
    // is zero-initialized beyond the written path, so a NUL terminator exists in bounds.
    let written = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    if written <= 0 {
        return None;
    }
    let path = CStr::from_bytes_until_nul(&buf).ok()?.to_string_lossy();
    (!path.is_empty()).then(|| path.into_owned())
}

#[cfg(target_os = "macos")]
pub(crate) fn process_command(pid: i32) -> Option<String> {
    use std::ffi::CStr;

    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    // The region is argc + executable + argv + envp with no separators, and when the
    // buffer is too small the kernel copies its TAIL — useless. Size it first; the
    // executable and argv live at the head, so a bounded region is fine to read fully.
    let mut needed: usize = 0;
    // SAFETY: null oldp queries the required size into `needed`.
    let sized = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as libc::c_uint,
            std::ptr::null_mut(),
            &mut needed,
            std::ptr::null_mut(),
            0,
        )
    } == 0;
    if !sized || needed > (1 << 20) {
        return proc_real_path(pid);
    }
    let mut buf = vec![0u8; needed.max(4096)];
    let mut len = buf.len();
    // SAFETY: `mib` names a valid sysctl, `buf` is valid writable memory for `len` bytes,
    // and sysctl updates `len` to the number of bytes actually written on success.
    let ok = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as libc::c_uint,
            buf.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    } == 0;
    if !ok || len < std::mem::size_of::<libc::c_int>() {
        // The argument block is privileged or gone; the executable path alone still
        // carries the identity for known launchers.
        return proc_real_path(pid);
    }

    let argc = i32::from_ne_bytes(buf[..4].try_into().ok()?).clamp(1, 32) as usize;
    let end = len.min(buf.len());
    let bytes = &buf[..end];
    let cstr_at = |start: usize| -> Option<&CStr> {
        let bytes = bytes.get(start..)?;
        CStr::from_bytes_until_nul(bytes).ok()
    };

    let mut pos = 4;
    let executable_c = cstr_at(pos)?;
    pos += executable_c.to_bytes().len() + 1;
    let executable = executable_c.to_string_lossy();
    while pos < end && bytes[pos] == 0 {
        pos += 1;
    }

    let mut words = vec![executable.into_owned()];
    for _ in 0..argc.min(6) {
        if pos >= end {
            break;
        }
        let Some(arg_c) = cstr_at(pos) else { break };
        pos += arg_c.to_bytes().len() + 1;
        let arg = arg_c.to_string_lossy();
        if !arg.is_empty() {
            words.push(arg.into_owned());
        }
    }
    // Pi rewrites Node's argv[0] to `pi`. Preserve that identity before flattening
    // executable + argv, where it would look like a script argument to Node.
    if matches!(words[0].rsplit('/').next(), Some("node" | "nodejs"))
        && words.get(1).is_some_and(|arg| arg.trim_end() == "pi")
    {
        return Some(String::from("pi"));
    }
    // Generic launcher names carry no identity of their own: when the executable is a
    // bare `agent`/`agent-host` outside any `.grok` tree, resolve the real binary once.
    // When KERN_PROCARGS2 already exposes the versioned `.grok` path this never runs.
    if let Some(executable) = words.first()
        && matches!(executable.rsplit('/').next(), Some("agent" | "agent-host"))
        && !executable.contains("/.grok/")
        && let Some(real) = proc_real_path(pid)
        && real.contains("/.grok/")
    {
        words[0] = real;
    }
    // Re-quote whitespace-bearing words (paths with spaces) so the joined string still
    // tokenizes back into the original arguments.
    let joined = words
        .iter()
        .map(|word| {
            if word.chars().any(char::is_whitespace) && !word.starts_with('"') {
                format!("\"{word}\"")
            } else {
                word.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    (!words.is_empty()).then_some(joined)
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn process_command(_pid: i32) -> Option<String> {
    None
}
