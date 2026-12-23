//! Local Git status for pane badges: a read-only probe of the working directory plus a
//! single background worker that scans visible panes off the UI thread. No fetches, no
//! network, no writes to the repository, and no filesystem work on the UI thread.

use std::collections::HashMap;
use std::io::BufRead;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// A snapshot of one repository as seen from a pane's working directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GitStatus {
    /// Absolute repository root (the working tree top level).
    pub root: String,
    /// Branch name, or `None` when HEAD is detached.
    pub branch: Option<String>,
    /// Short commit id, for describing a detached HEAD; empty before the first commit.
    pub head: String,
    /// Changed files: staged, unstaged, unmerged and untracked, each file counted once.
    pub changed: usize,
    /// The upstream ref when the branch tracks one.
    pub upstream: Option<String>,
    /// `(ahead, behind)` relative to the upstream, when it is known.
    pub divergence: Option<(usize, usize)>,
    /// The registered name of a linked worktree (`git worktree add`), `None` in the main tree.
    pub worktree: Option<String>,
}

fn git(dir: &str, args: &[&str]) -> Command {
    let mut command = Command::new("git");
    command
        .arg("--no-optional-locks")
        .arg("-c")
        .arg("core.fsmonitor=false")
        .arg("-c")
        .arg("core.hooksPath=/dev/null")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    command
}

/// Reads the status of the repository containing `cwd`, or `None` outside a work tree or on
/// any failure. Runs several git processes; never call this on the UI thread.
fn inspect(cwd: &str) -> Option<GitStatus> {
    if !cwd.starts_with('/') {
        return None;
    }
    let identity = git(
        cwd,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--show-toplevel",
            "--absolute-git-dir",
            "--git-common-dir",
        ],
    )
    .output()
    .ok()?;
    if !identity.status.success() {
        return None;
    }
    let stdout = String::from_utf8(identity.stdout).ok()?;
    let mut lines = stdout.lines();
    let (root, git_dir, common_dir) = (lines.next()?, lines.next()?, lines.next()?);
    if lines.next().is_some()
        || ![root, git_dir, common_dir]
            .iter()
            .all(|path| path.starts_with('/'))
    {
        return None;
    }
    let worktree = (git_dir != common_dir)
        .then(|| {
            std::path::Path::new(git_dir)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .flatten();

    let mut child = git(
        cwd,
        &[
            "status",
            "--porcelain=v2",
            "--branch",
            "--ahead-behind",
            "--untracked-files=all",
            "--ignore-submodules=none",
            "-z",
        ],
    )
    .stdout(Stdio::piped())
    .spawn()
    .ok()?;
    let mut parsed = Porcelain::default();
    if let Some(stdout_pipe) = child.stdout.take() {
        parsed = parse_porcelain(stdout_pipe);
    }
    if !child.wait().ok()?.success() {
        return None;
    }
    let (branch, oid, upstream, divergence, changed) = (
        parsed.branch,
        parsed.oid,
        parsed.upstream,
        parsed.divergence,
        parsed.changed,
    );
    let head = if oid.chars().all(|c| c.is_ascii_hexdigit()) && oid.len() >= 7 {
        oid.chars().take(7).collect()
    } else {
        String::new()
    };
    Some(GitStatus {
        root: root.to_string(),
        branch,
        head,
        changed,
        upstream,
        divergence,
        worktree,
    })
}

#[derive(Default)]
struct Porcelain {
    branch: Option<String>,
    oid: String,
    upstream: Option<String>,
    divergence: Option<(usize, usize)>,
    changed: usize,
}

/// Walks NUL-terminated `status --porcelain=v2 -z` output. Only counters and branch headers
/// are read; filenames are never decoded, stored or printed.
fn parse_porcelain(output: impl std::io::Read) -> Porcelain {
    let mut parsed = Porcelain::default();
    let mut pending_rename_orig = false;
    for record in std::io::BufReader::new(output).split(0) {
        let Ok(record) = record else { break };
        if pending_rename_orig {
            // The original path of a rename/copy follows as its own NUL record in -z output;
            // it carries no status of its own even when it starts with '?'.
            pending_rename_orig = false;
            continue;
        }
        if record.is_empty() {
            continue;
        }
        if let Ok(text) = std::str::from_utf8(&record)
            && let Some(header) = text.strip_prefix("# ")
        {
            if let Some(value) = header.strip_prefix("branch.oid ") {
                parsed.oid = value.trim().to_string();
            } else if let Some(value) = header.strip_prefix("branch.head ") {
                if value.trim() != "(detached)" {
                    parsed.branch = Some(value.trim().to_string());
                }
            } else if let Some(value) = header.strip_prefix("branch.upstream ") {
                parsed.upstream = Some(value.trim().to_string());
            } else if let Some(value) = header.strip_prefix("branch.ab ") {
                parsed.divergence = parse_ahead_behind(value);
            }
            continue;
        }
        match record[0] {
            b'1' | b'u' | b'?' => parsed.changed += 1,
            b'2' => {
                parsed.changed += 1;
                pending_rename_orig = true;
            }
            _ => {}
        }
    }
    parsed
}

fn parse_ahead_behind(value: &str) -> Option<(usize, usize)> {
    let mut ahead = None;
    let mut behind = None;
    for part in value.split_whitespace() {
        if let Some(a) = part.strip_prefix('+') {
            ahead = a.parse::<usize>().ok();
        } else if let Some(b) = part.strip_prefix('-') {
            behind = b.parse::<usize>().ok();
        }
    }
    Some((ahead?, behind?))
}

type Job = Vec<String>;
type Batch = Vec<(String, Option<GitStatus>)>;

/// One background worker scanning the visible panes' repositories, coalesced so at most one
/// batch is ever outstanding. Results — including negative ones — land in a cache keyed by
/// exact cwd; entries leave with their pane so a stale badge is never shown.
#[derive(Debug)]
pub(crate) struct GitMonitor {
    jobs: Option<mpsc::Sender<Job>>,
    results: Option<mpsc::Receiver<Batch>>,
    cache: HashMap<String, Option<GitStatus>>,
    fixtures: HashMap<String, GitStatus>,
    outstanding: bool,
    next_scan: Instant,
}

impl Default for GitMonitor {
    fn default() -> Self {
        GitMonitor {
            jobs: None,
            results: None,
            cache: HashMap::new(),
            fixtures: HashMap::new(),
            outstanding: false,
            next_scan: Instant::now(),
        }
    }
}

impl GitMonitor {
    /// The status for an exact cwd, fixtures first so scenes and tests stay deterministic.
    pub(crate) fn get(&self, cwd: Option<&str>) -> Option<&GitStatus> {
        let cwd = cwd?;
        if let Some(status) = self.fixtures.get(cwd) {
            return Some(status);
        }
        self.cache.get(cwd)?.as_ref()
    }

    /// Deterministic status injection for headless scenes and tests. Fixture cwds are never
    /// scanned by the worker.
    pub(crate) fn insert_fixture(&mut self, cwd: &str, status: GitStatus) {
        self.fixtures.insert(cwd.to_string(), status);
    }

    /// Merges one finished scan batch, skipping results for cwds that are no longer visible.
    /// Returns true when any visible status changed.
    fn merge(&mut self, batch: Batch, visible: &dyn Fn(&str) -> bool) -> bool {
        let mut changed = false;
        for (cwd, status) in batch {
            if !visible(&cwd) {
                continue;
            }
            changed |= self.cache.get(&cwd).and_then(Option::as_ref) != status.as_ref();
            self.cache.insert(cwd, status);
        }
        self.outstanding = false;
        self.next_scan = Instant::now() + Duration::from_secs(3);
        changed
    }

    /// Call from the app poll. Returns true when the visible badges changed.
    pub(crate) fn poll(
        &mut self,
        panes: &[crate::app::state::Pane],
        active: usize,
        zoomed: Option<usize>,
        waker: &rune::Waker,
        tx: &mut rune::Tx,
    ) -> bool {
        let mut changed = false;
        let active_group = panes.get(active).map(|pane| pane.group);
        let visible = |cwd: &str| {
            panes.iter().enumerate().any(|(index, pane)| {
                Some(pane.group) == active_group
                    && zoomed.is_none_or(|zoomed_pane| zoomed_pane == index)
                    && pane.session.cwd() == Some(cwd)
            })
        };

        // Hide badges the moment their cwd leaves the visible set.
        self.cache.retain(|cwd, status| {
            let keep = visible(cwd);
            changed |= !keep && status.is_some();
            keep
        });

        // Drain finished batches; a disconnected worker is dropped and lazily recreated.
        let mut batches = Vec::new();
        let mut disconnected = false;
        if let Some(rx) = &self.results {
            loop {
                match rx.try_recv() {
                    Ok(batch) => batches.push(batch),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }
        if disconnected {
            self.jobs = None;
            self.results = None;
            self.outstanding = false;
        }
        for batch in batches {
            changed |= self.merge(batch, &visible);
        }

        if self.outstanding {
            // The worker wakes the app when its batch completes; no polling needed.
            return changed;
        }

        // Scan immediately for newly visible paths, otherwise on the 3s cadence.
        let now = Instant::now();
        let due = now >= self.next_scan;
        let mut jobs: Job = Vec::new();
        let mut tracked = false;
        for (index, pane) in panes.iter().enumerate() {
            if Some(pane.group) != active_group || !zoomed.is_none_or(|z| z == index) {
                continue;
            }
            let Some(cwd) = pane.session.cwd() else {
                continue;
            };
            if !cwd.starts_with('/') || self.fixtures.contains_key(cwd) {
                continue;
            }
            tracked = true;
            if (!self.cache.contains_key(cwd) || due) && !jobs.iter().any(|job| job == cwd) {
                jobs.push(cwd.to_string());
            }
        }
        if jobs.is_empty() {
            if tracked && now < self.next_scan {
                tx.wake_after((self.next_scan - now).min(Duration::from_secs(3)));
            }
            return changed;
        }

        if self.jobs.is_none() {
            let (job_tx, job_rx) = mpsc::channel::<Job>();
            let (result_tx, result_rx) = mpsc::channel::<Batch>();
            let waker = waker.clone();
            if std::thread::Builder::new()
                .name(String::from("kern-git-status"))
                .spawn(move || {
                    while let Ok(cwds) = job_rx.recv() {
                        let batch: Batch = cwds
                            .into_iter()
                            .map(|cwd| {
                                let status = inspect(&cwd);
                                (cwd, status)
                            })
                            .collect();
                        if result_tx.send(batch).is_err() {
                            return;
                        }
                        waker();
                    }
                })
                .is_err()
            {
                return changed;
            }
            self.jobs = Some(job_tx);
            self.results = Some(result_rx);
        }

        if let Some(jobs_tx) = &self.jobs {
            if jobs_tx.send(jobs).is_ok() {
                self.outstanding = true;
            } else {
                self.jobs = None;
                self.results = None;
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_status_output(records: &[&[u8]]) -> (usize, Option<String>, Option<(usize, usize)>) {
        let mut bytes = Vec::new();
        for record in records {
            bytes.extend_from_slice(record);
            bytes.push(0);
        }
        let parsed = parse_porcelain(bytes.as_slice());
        (parsed.changed, parsed.branch, parsed.divergence)
    }

    #[test]
    fn parser_counts_entries_and_skips_rename_origins() {
        // A rename whose original path starts with '?' must not count as an untracked file.
        let (changed, _, _) = parse_status_output(&[
            b"2 R. N... 100644 100644 100644 abc def R100 new-name",
            b"?suspicious-looking-orig-path",
        ]);
        assert_eq!(changed, 1);
    }

    #[test]
    fn parser_counts_staged_unstaged_conflicts_and_untracked() {
        let (changed, branch, divergence) = parse_status_output(&[
            b"# branch.oid 0123456789abcdef",
            b"# branch.head feature/x",
            b"# branch.upstream origin/feature/x",
            b"# branch.ab +3 -2",
            b"1 M. N... 100644 100644 000000 abc def staged",
            b"1 .M N... 100644 100644 100644 abc def unstaged",
            b"1 MM N... 100644 100644 100644 abc def both-counted-once",
            b"u UU N... 100644 100644 100644 100644 abc def def conflicted",
            b"? untracked file with spaces",
            b"! ignored",
        ]);
        assert_eq!(changed, 5);
        assert_eq!(branch.as_deref(), Some("feature/x"));
        assert_eq!(divergence, Some((3, 2)));
    }

    #[test]
    fn parser_handles_detached_unborn_and_nonutf8() {
        let (changed, branch, divergence) = parse_status_output(&[
            b"# branch.oid (initial)",
            b"# branch.head main",
            b"? \xff\xfe nonutf8 bytes",
        ]);
        assert_eq!(changed, 1);
        assert_eq!(branch.as_deref(), Some("main"));
        assert_eq!(divergence, None);

        let (_, branch, _) = parse_status_output(&[
            b"# branch.oid 0123456789abcdef0123",
            b"# branch.head (detached)",
        ]);
        assert_eq!(branch, None);
    }

    #[test]
    fn parser_handles_unicode_and_ahead_only() {
        let (_, branch, divergence) =
            parse_status_output(&[b"# branch.head caf\xc3\xa9/\xce\xb8", b"# branch.ab +5 -0"]);
        assert_eq!(branch.as_deref(), Some("café/θ"));
        assert_eq!(divergence, Some((5, 0)));
    }

    fn run_git(dir: &std::path::Path, args: &[&str]) {
        let output = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_COMMON_DIR")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C")
            .output()
            .expect("git runs");
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn commit_file(dir: &std::path::Path, name: &str, content: &str) {
        std::fs::write(dir.join(name), content).unwrap();
        run_git(dir, &["add", name]);
        run_git(
            dir,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-m",
                "commit",
            ],
        );
    }

    #[test]
    fn inspect_reads_a_real_repository_in_a_path_with_spaces() {
        let temp = tempfile::Builder::new()
            .prefix("kern git test ")
            .tempdir()
            .unwrap();
        let dir = temp.path().join("repo with spaces");
        std::fs::create_dir(&dir).unwrap();
        run_git(&dir, &["init", "-b", "main"]);
        assert_eq!(inspect("relative/path"), None);
        commit_file(&dir, "file.txt", "one");
        let status = inspect(dir.to_str().unwrap()).expect("inside a repository");
        // macOS tempdirs symlink /var to /private/var; git reports the canonical root.
        let canonical = std::fs::canonicalize(&dir).unwrap();
        assert_eq!(status.root, canonical.to_str().unwrap());
        assert_eq!(status.branch.as_deref(), Some("main"));
        assert!(!status.head.is_empty(), "short oid after a commit");
        assert_eq!(status.changed, 0);
        assert_eq!(status.divergence, None, "no upstream configured");
        assert_eq!(status.upstream, None);
        assert_eq!(status.worktree, None);

        std::fs::write(dir.join("file.txt"), "two").unwrap();
        std::fs::write(dir.join("untracked.txt"), "new").unwrap();
        let status = inspect(dir.to_str().unwrap()).unwrap();
        assert_eq!(status.changed, 2, "modified plus untracked");

        // The same file staged and modified still counts once; a nested cwd resolves.
        run_git(&dir, &["add", "file.txt"]);
        std::fs::write(dir.join("file.txt"), "three").unwrap();
        let nested = dir.join("sub dir");
        std::fs::create_dir(&nested).unwrap();
        let status = inspect(nested.to_str().unwrap()).unwrap();
        assert_eq!(status.changed, 2, "staged+unstaged once plus untracked");
    }

    #[test]
    fn inspect_reports_detached_unborn_and_linked_worktrees() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("main-repo");
        std::fs::create_dir(&dir).unwrap();
        run_git(&dir, &["init", "-b", "main"]);

        // Unborn branch: no commit yet, branch name still known, no fake divergence.
        let status = inspect(dir.to_str().unwrap()).unwrap();
        assert_eq!(status.branch.as_deref(), Some("main"));
        assert_eq!(status.head, "");
        assert_eq!(status.divergence, None);

        commit_file(&dir, "file.txt", "one");
        // Detached HEAD has no branch but a short id.
        run_git(&dir, &["checkout", "--detach"]);
        let status = inspect(dir.to_str().unwrap()).unwrap();
        assert_eq!(status.branch, None);
        assert_eq!(status.head.len(), 7);
        run_git(&dir, &["checkout", "main"]);

        // A linked worktree is identified by its registered name.
        let linked = temp.path().join("linked-wt");
        run_git(
            &dir,
            &[
                "worktree",
                "add",
                linked.to_str().unwrap(),
                "-b",
                "wt-branch",
            ],
        );
        let status = inspect(linked.to_str().unwrap()).unwrap();
        assert_eq!(status.branch.as_deref(), Some("wt-branch"));
        assert_eq!(status.worktree.as_deref(), Some("linked-wt"));
        // The main tree is not marked as a linked worktree.
        let status = inspect(dir.to_str().unwrap()).unwrap();
        assert_eq!(status.worktree, None);
    }

    fn status(branch: &str) -> GitStatus {
        GitStatus {
            root: String::from("/repo"),
            branch: Some(branch.to_string()),
            head: String::from("a1b2c3d"),
            changed: 1,
            upstream: Some(format!("origin/{branch}")),
            divergence: Some((1, 0)),
            worktree: None,
        }
    }

    #[test]
    fn merge_reports_change_only_for_visible_updates() {
        let visible = |cwd: &str| cwd == "/repo";
        let mut monitor = GitMonitor::default();

        // First result inserts: a change.
        assert!(monitor.merge(
            vec![(String::from("/repo"), Some(status("main")))],
            &visible
        ));
        // The identical batch repaints nothing.
        assert!(!monitor.merge(
            vec![(String::from("/repo"), Some(status("main")))],
            &visible
        ));
        // A negative result after a positive one is a change (left the repository).
        assert!(monitor.merge(vec![(String::from("/repo"), None)], &visible));
        // Negative after negative is quiet.
        assert!(!monitor.merge(vec![(String::from("/repo"), None)], &visible));
        // Results for cwds that left the visible set are dropped entirely.
        assert!(!monitor.merge(
            vec![(String::from("/departed"), Some(status("main")))],
            &visible
        ));
        assert!(
            !monitor.cache.contains_key("/departed"),
            "stale keys are never inserted"
        );
    }

    #[test]
    fn merge_after_cache_prune_scans_reentry_fresh() {
        // Simulates a cwd leaving (cache pruned by poll) then re-entering: the key is absent,
        // so the next batch result inserts and reports a change again.
        let visible = |_: &str| true;
        let mut monitor = GitMonitor::default();
        assert!(monitor.merge(
            vec![(String::from("/repo"), Some(status("main")))],
            &visible
        ));
        monitor.cache.retain(|_, _| false); // what poll does when the cwd departs
        assert!(monitor.merge(
            vec![(String::from("/repo"), Some(status("main")))],
            &visible
        ));
    }

    #[test]
    fn inspect_reports_real_ahead_behind_divergence() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("divergence-repo");
        std::fs::create_dir(&dir).unwrap();
        run_git(&dir, &["init", "-b", "main"]);
        commit_file(&dir, "base.txt", "base");
        run_git(&dir, &["branch", "upstream-test"]);
        run_git(&dir, &["branch", "--set-upstream-to=upstream-test", "main"]);

        // One commit on main only: ahead 1, behind 0.
        commit_file(&dir, "main-only.txt", "main");
        let status = inspect(dir.to_str().unwrap()).unwrap();
        assert_eq!(status.divergence, Some((1, 0)));

        // A different commit on the upstream branch: diverged 1 ahead, 1 behind.
        run_git(&dir, &["checkout", "upstream-test"]);
        commit_file(&dir, "upstream-only.txt", "upstream");
        run_git(&dir, &["checkout", "main"]);
        let status = inspect(dir.to_str().unwrap()).unwrap();
        assert_eq!(status.divergence, Some((1, 1)));
    }

    #[test]
    fn inspect_is_none_outside_a_repository() {
        let temp = tempfile::tempdir().unwrap();
        assert_eq!(inspect(temp.path().to_str().unwrap()), None);
        assert_eq!(inspect("/definitely/not/a/repository"), None);
    }
}
