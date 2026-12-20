pub(crate) fn notify(title: &str, body: &str) {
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

/// Opens a web URL with the system handler. Only `http`/`https` reach it: terminal links
/// are already restricted to them, and this keeps it that way for every future caller.
pub(crate) fn open_url(url: &str) {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        eprintln!("kern: refusing to open a non-web URL: {url}");
        return;
    }
    open_target(url);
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
