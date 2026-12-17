//! Hot reload: a lightweight polling thread watching `mtime` of every `.lua` and
//! `plugin.toml` in the plugins directory. Changes produce `FileChanged` events that wake
//! the app, which reloads the owning plugin on the next `poll`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, SystemTime};

use rune::Waker;

use super::PluginAsyncEvent;

pub struct PluginWatcher {
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl PluginWatcher {
    /// Tests never start the watcher (filesystem isolation), so it is dead there.
    #[cfg_attr(test, allow(dead_code))]
    pub fn start(dir: PathBuf, tx: Sender<PluginAsyncEvent>, waker: Waker) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = stop.clone();
        let handle = std::thread::spawn(move || {
            let mut mtimes: HashMap<PathBuf, SystemTime> = snapshot(&dir);
            while !stop_thread.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_secs(1));
                if stop_thread.load(Ordering::Relaxed) {
                    break;
                }
                let now = snapshot(&dir);
                let mut changed = false;
                for (path, mtime) in &now {
                    match mtimes.get(path) {
                        Some(old) if old == mtime => {}
                        _ => changed = true,
                    }
                }
                if now.len() != mtimes.len() {
                    changed = true;
                }
                mtimes = now;
                if changed {
                    // Reload everything: mapping files to plugin ids is unnecessary work
                    // when a full rescan is cheap and always correct.
                    if tx
                        .send(PluginAsyncEvent::FileChanged(String::from("*")))
                        .is_ok()
                    {
                        waker();
                    }
                }
            }
        });
        Self {
            stop,
            handle: Some(handle),
        }
    }

    pub fn stop(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg_attr(test, allow(dead_code))]
fn snapshot(dir: &Path) -> HashMap<PathBuf, SystemTime> {
    let mut out = HashMap::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let Ok(inner) = std::fs::read_dir(&path) else {
                continue;
            };
            for file in inner.flatten() {
                collect(file.path(), &mut out);
            }
        } else {
            collect(path, &mut out);
        }
    }
    out
}

#[cfg_attr(test, allow(dead_code))]
fn collect(path: PathBuf, out: &mut HashMap<PathBuf, SystemTime>) {
    let watched = path
        .extension()
        .is_some_and(|ext| ext == "lua" || ext == "toml");
    if !watched {
        return;
    }
    if let Ok(meta) = path.metadata()
        && let Ok(mtime) = meta.modified()
    {
        out.insert(path, mtime);
    }
}
