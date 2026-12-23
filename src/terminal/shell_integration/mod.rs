//! Startup hooks for supported interactive shells.

use std::ffi::{OsStr, OsString};
use std::path::Path;

use portable_pty::CommandBuilder;
use tempfile::TempDir;

/// Adds Kern's command and directory reporting to a supported login shell command.
///
/// The returned temporary directory owns Zsh's shim startup files and must remain alive for
/// the duration of the shell session. Unsupported shells and setup errors leave the command
/// as an ordinary `-l` launch.
pub(crate) fn configure(cmd: &mut CommandBuilder, shell: &str) -> Option<TempDir> {
    configure_with_environment(
        cmd,
        shell,
        std::env::var_os("ZDOTDIR"),
        std::env::var_os("PROMPT_COMMAND"),
    )
}

pub(crate) fn configure_with_environment(
    cmd: &mut CommandBuilder,
    shell: &str,
    original_zdotdir: Option<OsString>,
    original_prompt_command: Option<OsString>,
) -> Option<TempDir> {
    match Path::new(shell).file_name().and_then(OsStr::to_str) {
        Some("zsh") => configure_zsh(cmd, original_zdotdir),
        Some("bash") => {
            if let Some(prompt_command) = original_prompt_command {
                cmd.env("KERN_ORIG_PROMPT_COMMAND", prompt_command);
            }
            cmd.env("PROMPT_COMMAND", include_str!("bash.sh"));
            None
        }
        Some("fish") => {
            cmd.arg("-C");
            cmd.arg(include_str!("fish.fish"));
            None
        }
        _ => None,
    }
}

fn configure_zsh(cmd: &mut CommandBuilder, original_zdotdir: Option<OsString>) -> Option<TempDir> {
    let dir = TempDir::new().ok()?;
    write_zsh_shims(dir.path()).ok()?;
    cmd.env("ZDOTDIR", dir.path());
    if let Some(zdotdir) = original_zdotdir {
        cmd.env("KERN_ORIG_ZDOTDIR", zdotdir);
    }
    Some(dir)
}

fn write_zsh_shims(dir: &Path) -> std::io::Result<()> {
    let zdotdir = zsh_quote(&dir.to_string_lossy());
    for (name, template) in [
        (".zshenv", include_str!("zshenv.zsh")),
        (".zprofile", include_str!("zprofile.zsh")),
        (".zshrc", include_str!("zshrc.zsh")),
        (".zlogin", include_str!("zlogin.zsh")),
    ] {
        std::fs::write(
            dir.join(name),
            template.replace("__KERN_ZDOTDIR__", &zdotdir),
        )?;
    }
    Ok(())
}

fn zsh_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::path::PathBuf;
    use std::sync::mpsc::{Receiver, channel};
    use std::time::{Duration, Instant};

    use portable_pty::{Child, MasterPty, PtySize, native_pty_system};

    use super::*;

    struct PtyHarness {
        _master: Box<dyn MasterPty + Send>,
        writer: Box<dyn Write + Send>,
        child: Box<dyn Child + Send + Sync>,
        rx: Receiver<Vec<u8>>,
        output: Vec<u8>,
        _root: TempDir,
        cwd: PathBuf,
        integration_dir: Option<TempDir>,
    }

    impl PtyHarness {
        fn pump(&mut self) {
            while let Ok(chunk) = self.rx.try_recv() {
                self.output.extend_from_slice(&chunk);
            }
        }

        fn wait_for(&mut self, needle: &[u8], timeout: Duration) -> bool {
            let start = Instant::now();
            while start.elapsed() < timeout {
                self.pump();
                if contains(&self.output, needle).is_some() {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            false
        }

        fn wait_after(&mut self, offset: usize, needle: &[u8], timeout: Duration) -> bool {
            let start = Instant::now();
            while start.elapsed() < timeout {
                self.pump();
                if self.output.len() >= offset && contains(&self.output[offset..], needle).is_some()
                {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            false
        }

        fn write_line(&mut self, line: &str) {
            self.writer.write_all(line.as_bytes()).unwrap();
            self.writer.write_all(b"\n").unwrap();
            self.writer.flush().unwrap();
        }

        fn output_text(&mut self) -> String {
            self.pump();
            String::from_utf8_lossy(&self.output).into_owned()
        }
    }

    impl Drop for PtyHarness {
        fn drop(&mut self) {
            let _ = self.child.kill();
            self.writer = Box::new(std::io::sink());
        }
    }

    fn contains(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        if needle.is_empty() || haystack.len() < needle.len() {
            return None;
        }
        haystack
            .windows(needle.len())
            .position(|window| window == needle)
    }

    fn count(haystack: &[u8], needle: &[u8]) -> usize {
        let mut total = 0;
        let mut start = 0;
        while let Some(at) = contains(&haystack[start..], needle) {
            total += 1;
            start += at + needle.len();
        }
        total
    }

    fn url_encode(value: &str) -> String {
        let mut out = String::new();
        for byte in value.as_bytes() {
            match byte {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'.' | b'_' | b'~' | b'/' | b'-' => {
                    out.push(*byte as char);
                }
                _ => out.push_str(&format!("%{byte:02X}")),
            }
        }
        out
    }

    fn available(path: &str) -> bool {
        Path::new(path).exists()
    }

    fn fish_path() -> Option<&'static str> {
        [
            "/opt/homebrew/bin/fish",
            "/usr/local/bin/fish",
            "/usr/bin/fish",
        ]
        .into_iter()
        .find(|path| available(path))
    }

    fn spawn_test_shell(
        root: TempDir,
        shell: &str,
        integration: bool,
        original_zdotdir: Option<OsString>,
        original_prompt_command: Option<OsString>,
    ) -> PtyHarness {
        let home = root.path().join("home");
        let xdg = root.path().join("xdg");
        let cwd = root.path().join("cwd with space-é");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&xdg).unwrap();
        std::fs::create_dir_all(&cwd).unwrap();
        let cwd = cwd.canonicalize().unwrap();

        let mut cmd = CommandBuilder::new(shell);
        cmd.env_clear();
        cmd.env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin");
        cmd.env("TERM", "xterm-256color");
        cmd.env("LC_ALL", "en_US.UTF-8");
        cmd.arg("-l");
        let integration_dir = integration.then(|| {
            configure_with_environment(&mut cmd, shell, original_zdotdir, original_prompt_command)
        });
        cmd.env("HOME", &home);
        cmd.env("XDG_CONFIG_HOME", &xdg);
        cmd.cwd(&cwd);

        let pair = native_pty_system()
            .openpty(PtySize {
                rows: 24,
                cols: 100,
                pixel_width: 0,
                pixel_height: 0,
            })
            .unwrap();
        let child = pair.slave.spawn_command(cmd).unwrap();
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().unwrap();
        let writer = pair.master.take_writer().unwrap();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) if tx.send(buf[..n].to_vec()).is_ok() => {}
                    Ok(_) => break,
                }
            }
        });
        PtyHarness {
            _master: pair.master,
            writer,
            child,
            rx,
            output: Vec::new(),
            _root: root,
            cwd,
            integration_dir: integration_dir.flatten(),
        }
    }

    fn cwd_osc(harness: &PtyHarness) -> Vec<u8> {
        let cwd = harness.cwd.to_string_lossy();
        format!("\x1b]7;file://{}\x07", url_encode(&cwd)).into_bytes()
    }

    fn assert_command_cycle(harness: &mut PtyHarness) {
        assert!(
            contains(&harness.output, &cwd_osc(harness)).is_some(),
            "missing encoded cwd in startup output:\n{}",
            harness.output_text()
        );
        assert!(
            contains(&harness.output, b"\x1b]133;C").is_none(),
            "startup emitted a command-start mark:\n{}",
            harness.output_text()
        );
        assert!(
            contains(&harness.output, b"\x1b]133;D").is_none(),
            "startup emitted a command-end mark:\n{}",
            harness.output_text()
        );

        let before_false = harness.output.len();
        harness.write_line("false");
        assert!(
            harness.wait_after(before_false, b"\x1b]133;D;1\x07", Duration::from_secs(4)),
            "false never produced D;1:\n{}",
            harness.output_text()
        );
        harness.wait_after(before_false, b"\x1b]133;A\x07", Duration::from_millis(500));
        let output = harness.output.clone();
        let c = contains(&output[before_false..], b"\x1b]133;C").map(|at| before_false + at);
        let d = contains(&output[before_false..], b"\x1b]133;D;1\x07").map(|at| before_false + at);
        let a = contains(&output[before_false..], b"\x1b]133;A\x07").map(|at| before_false + at);
        let (Some(c), Some(d), Some(a)) = (c, d, a) else {
            panic!("missing false marks: c={c:?} d={d:?} a={a:?}");
        };
        assert!(c < d && d < a, "wrong false mark order");

        let before_echo = harness.output.len();
        harness.write_line("echo é% /");
        assert!(
            harness.wait_after(before_echo, b"\x1b]133;D;0\x07", Duration::from_secs(4)),
            "echo never produced D;0:\n{}",
            harness.output_text()
        );
        assert!(
            contains(
                &harness.output[before_echo..],
                b"cmdline_url=echo%20%C3%A9%25%20/"
            )
            .is_some(),
            "typed command was not byte-percent-encoded:\n{}",
            harness.output_text()
        );

        let before_true = harness.output.len();
        harness.write_line("true");
        assert!(
            harness.wait_after(before_true, b"\x1b]133;D;0\x07", Duration::from_secs(4)),
            "true never produced D;0:\n{}",
            harness.output_text()
        );

        harness.write_line("env");
        assert!(
            harness.wait_after(
                harness.output.len(),
                b"\x1b]133;D;0\x07",
                Duration::from_secs(4)
            ),
            "env never finished:\n{}",
            harness.output_text()
        );
        assert!(
            !harness.output_text().contains("KERN_ORIG"),
            "integration variables leaked into the shell environment"
        );
        assert_eq!(count(&harness.output, b"\x1b]133;C"), 4);
        assert_eq!(count(&harness.output, b"\x1b]133;D"), 4);
    }

    fn write_zsh_user_files(zdotdir: &Path) {
        for (name, marker) in [
            (".zshenv", "KERN_TEST_ZSHENV"),
            (".zprofile", "KERN_TEST_ZPROFILE"),
            (
                ".zshrc",
                "KERN_TEST_ZSHRC\n_kern_user_precmd() { print USER_RC:$? }\nautoload -Uz add-zsh-hook\nadd-zsh-hook precmd _kern_user_precmd",
            ),
            (".zlogin", "KERN_TEST_ZLOGIN"),
        ] {
            std::fs::write(zdotdir.join(name), format!("print {marker}\n")).unwrap();
        }
    }

    #[test]
    fn shell_integration_zsh_reports_commands_and_cwd() {
        if !available("/bin/zsh") {
            return;
        }
        let root = TempDir::new().unwrap();
        let zdotdir = root.path().join("user-zdotdir");
        std::fs::create_dir_all(&zdotdir).unwrap();
        write_zsh_user_files(&zdotdir);
        let mut harness =
            spawn_test_shell(root, "/bin/zsh", true, Some(zdotdir.into_os_string()), None);
        assert!(
            harness.wait_for(b"\x1b]133;A\x07", Duration::from_secs(4)),
            "zsh never reached an integrated prompt:\n{}",
            harness.output_text()
        );
        harness.pump();
        for marker in [
            &b"KERN_TEST_ZSHENV"[..],
            &b"KERN_TEST_ZPROFILE"[..],
            &b"KERN_TEST_ZSHRC"[..],
            &b"KERN_TEST_ZLOGIN"[..],
        ] {
            assert_eq!(count(&harness.output, marker), 1);
        }
        assert!(harness.integration_dir.is_some());
        assert_command_cycle(&mut harness);
        assert!(
            contains(&harness.output, b"USER_RC:1").is_some(),
            "the integration precmd hook did not preserve the command status"
        );
        let shim = harness
            .integration_dir
            .as_ref()
            .unwrap()
            .path()
            .to_string_lossy()
            .into_owned();
        assert!(
            !harness.output_text().contains(&shim),
            "temporary ZDOTDIR leaked into the shell environment"
        );
    }

    #[test]
    fn shell_integration_zsh_without_original_zdotdir_uses_home_files() {
        if !available("/bin/zsh") {
            return;
        }
        let root = TempDir::new().unwrap();
        let home = root.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        write_zsh_user_files(&home);
        let mut harness = spawn_test_shell(root, "/bin/zsh", true, None, None);
        assert!(
            harness.wait_for(b"\x1b]133;A\x07", Duration::from_secs(4)),
            "zsh never reached an integrated prompt:\n{}",
            harness.output_text()
        );
        harness.pump();
        assert_eq!(count(&harness.output, b"KERN_TEST_ZSHENV"), 1);
        assert_eq!(count(&harness.output, b"KERN_TEST_ZPROFILE"), 1);
        assert_eq!(count(&harness.output, b"KERN_TEST_ZSHRC"), 1);
        assert_eq!(count(&harness.output, b"KERN_TEST_ZLOGIN"), 1);
    }

    #[test]
    fn shell_integration_zsh_follows_user_zdotdir_changes_between_startup_files() {
        if !available("/bin/zsh") {
            return;
        }
        let root = TempDir::new().unwrap();
        let initial = root.path().join("initial-zdotdir");
        let changed = root.path().join("changed-zdotdir");
        std::fs::create_dir_all(&initial).unwrap();
        std::fs::create_dir_all(&changed).unwrap();
        std::fs::write(
            initial.join(".zshenv"),
            format!("print KERN_INITIAL_ZSHENV\nZDOTDIR={}\n", changed.display()),
        )
        .unwrap();
        for (name, marker) in [
            (".zprofile", "KERN_CHANGED_ZPROFILE"),
            (".zshrc", "KERN_CHANGED_ZSHRC"),
            (".zlogin", "KERN_CHANGED_ZLOGIN"),
        ] {
            std::fs::write(changed.join(name), format!("print {marker}\n")).unwrap();
        }
        let mut harness =
            spawn_test_shell(root, "/bin/zsh", true, Some(initial.into_os_string()), None);
        assert!(
            harness.wait_for(b"\x1b]133;A\x07", Duration::from_secs(4)),
            "zsh never reached an integrated prompt:\n{}",
            harness.output_text()
        );
        harness.pump();
        assert_eq!(count(&harness.output, b"KERN_INITIAL_ZSHENV"), 1);
        assert_eq!(count(&harness.output, b"KERN_CHANGED_ZPROFILE"), 1);
        assert_eq!(count(&harness.output, b"KERN_CHANGED_ZSHRC"), 1);
        assert_eq!(count(&harness.output, b"KERN_CHANGED_ZLOGIN"), 1);
    }

    #[test]
    fn shell_integration_bash_reports_commands_and_cwd() {
        if !available("/bin/bash") {
            return;
        }
        let root = TempDir::new().unwrap();
        let home = root.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(
            home.join(".bash_profile"),
            "printf 'KERN_TEST_BASH_PROFILE\\n'\n",
        )
        .unwrap();
        let mut harness = spawn_test_shell(
            root,
            "/bin/bash",
            true,
            None,
            Some(OsString::from("printf 'KERN_INHERITED_PROMPT\\n'")),
        );
        assert!(
            harness.wait_for(b"\x1b]133;A\x07", Duration::from_secs(4)),
            "bash never reached an integrated prompt:\n{}",
            harness.output_text()
        );
        harness.pump();
        assert_eq!(count(&harness.output, b"KERN_TEST_BASH_PROFILE"), 1);
        assert_command_cycle(&mut harness);
        assert!(count(&harness.output, b"KERN_INHERITED_PROMPT") > 0);
    }

    #[test]
    fn shell_integration_fish_reports_commands_and_cwd() {
        let Some(fish) = fish_path() else { return };
        let root = TempDir::new().unwrap();
        let config = root.path().join("xdg").join("fish");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(config.join("config.fish"), "echo KERN_TEST_FISH_CONFIG\n").unwrap();
        let mut harness = spawn_test_shell(root, fish, true, None, None);
        assert!(
            harness.wait_for(b"\x1b]133;A\x07", Duration::from_secs(4)),
            "fish never reached an integrated prompt:\n{}",
            harness.output_text()
        );
        harness.pump();
        assert_eq!(count(&harness.output, b"KERN_TEST_FISH_CONFIG"), 1);
        assert_command_cycle(&mut harness);
    }

    fn exercise_integrated_shell(shell: &str) {
        let root = TempDir::new().unwrap();
        let mut harness = spawn_test_shell(root, shell, true, None, None);
        assert!(
            harness.wait_for(b"\x1b]133;A\x07", Duration::from_secs(4)),
            "{shell} never reached an integrated prompt:\n{}",
            harness.output_text()
        );
        let inner = harness.cwd.join("inner dir-é");
        std::fs::create_dir_all(&inner).unwrap();
        let before_cd = harness.output.len();
        harness.write_line("cd 'inner dir-é'");
        assert!(
            harness.wait_after(before_cd, b"\x1b]133;D;0\x07", Duration::from_secs(4)),
            "{shell} cd never finished:\n{}",
            harness.output_text()
        );
        let before_echo = harness.output.len();
        harness.write_line("echo hi");
        assert!(
            harness.wait_after(before_echo, b"\x1b]133;D;0\x07", Duration::from_secs(4)),
            "{shell} echo never finished:\n{}",
            harness.output_text()
        );
        harness.pump();

        let raw = harness.output.clone();
        let expected_cwd = inner.canonicalize().unwrap();
        let mut session = crate::terminal::Session::new(100, 24).unwrap();
        for chunk in raw.chunks(7) {
            session.feed(chunk);
        }
        session.flush_events_for_test();
        assert_eq!(
            session.cwd(),
            Some(expected_cwd.to_string_lossy().as_ref()),
            "{shell} cwd was not decoded from the real byte stream"
        );
        let block = session
            .blocks()
            .into_iter()
            .rev()
            .find(|block| block.end.is_some() && block.command.as_deref() == Some("echo hi"))
            .unwrap_or_else(|| panic!("{shell} produced no finished echo hi block"));
        assert_eq!(block.exit_code, Some(0));
        let text = session.block_text(block.id).unwrap();
        assert!(text.contains("hi"), "{shell} block text was {text:?}");
    }

    #[test]
    fn real_zsh_integration_bytes_build_cwd_and_command_blocks() {
        if available("/bin/zsh") {
            exercise_integrated_shell("/bin/zsh");
        }
    }

    #[test]
    fn real_bash_integration_bytes_build_cwd_and_command_blocks() {
        if available("/bin/bash") {
            exercise_integrated_shell("/bin/bash");
        }
    }

    #[test]
    fn shell_integration_disabled_and_unsupported_shells_stay_plain() {
        if available("/bin/zsh") {
            let root = TempDir::new().unwrap();
            let home = root.path().join("home");
            std::fs::create_dir_all(&home).unwrap();
            std::fs::write(home.join(".zshrc"), "print KERN_TEST_UNINTEGRATED\n").unwrap();
            let mut harness = spawn_test_shell(root, "/bin/zsh", false, None, None);
            assert!(
                harness.wait_for(b"KERN_TEST_UNINTEGRATED", Duration::from_secs(4)),
                "unintegrated zsh did not start:\n{}",
                harness.output_text()
            );
            std::thread::sleep(Duration::from_millis(150));
            harness.pump();
            assert!(contains(&harness.output, b"\x1b]133;A").is_none());
        }

        if available("/bin/sh") {
            let root = TempDir::new().unwrap();
            let mut harness = spawn_test_shell(root, "/bin/sh", true, None, None);
            std::thread::sleep(Duration::from_millis(300));
            harness.pump();
            assert!(contains(&harness.output, b"\x1b]133;A").is_none());
        }
    }

    #[test]
    fn shell_integration_zsh_environment_distinguishes_unset_zdotdir() {
        let mut unset = CommandBuilder::new("/bin/zsh");
        configure_with_environment(&mut unset, "/bin/zsh", None, None);
        assert!(unset.get_env("ZDOTDIR").is_some());
        assert!(unset.get_env("KERN_ORIG_ZDOTDIR").is_none());

        let mut empty = CommandBuilder::new("/bin/zsh");
        configure_with_environment(&mut empty, "/bin/zsh", Some(OsString::new()), None);
        assert_eq!(empty.get_env("KERN_ORIG_ZDOTDIR"), Some(OsStr::new("")));
    }

    #[test]
    fn shell_integration_unsupported_shell_leaves_command_unmodified() {
        let mut cmd = CommandBuilder::new("/bin/sh");
        cmd.arg("-l");
        let before = cmd.clone();
        assert!(configure_with_environment(&mut cmd, "/bin/sh", None, None).is_none());
        assert_eq!(cmd, before);
    }
}
