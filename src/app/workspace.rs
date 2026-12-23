//! The saved workspace: which tabs and panes were open, where their shells were, and how
//! their split layout was arranged. Restored on the next launch when `restore_session` is on.

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::app::state::State;

fn one() -> f32 {
    1.0
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Workspace {
    /// The named session this workspace belongs to; `None` in legacy files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default)]
    pub tabs: Vec<SavedTab>,
    #[serde(default)]
    pub active_pane: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub session_order: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SavedTab {
    pub id: usize,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub panes: Vec<SavedPane>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) layout: Option<crate::app::pane_layout::Layout>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) custom_name: Option<String>,
    /// A display hint only — terminal-supplied titles may contain argv or shell output,
    /// so they are never written to disk and never seed a real pane title.
    #[serde(skip)]
    pub(crate) title: Option<String>,
    /// The currently observed running app — transient because a saved file can never
    /// prove what is running now. Only persistent panes keep one across a session
    /// switch, and the live host refresh corrects it within seconds.
    #[serde(skip)]
    pub(crate) icon: Option<crate::ui::terminal::app_icon::AppKind>,
    /// The live host's explicit terminal-reported activity — transient for the same
    /// reason as the icon: a saved file can never prove what is happening now.
    #[serde(skip)]
    pub(crate) activity: Option<crate::terminal::program_status::TabActivity>,
}

impl SavedTab {
    /// Prefer a custom name or title, then the live app, directory basename, or shell.
    /// A resume command is history, not a label.
    pub(crate) fn display_label(&self) -> &str {
        if let Some(custom) = self.custom_name.as_deref().filter(|name| !name.is_empty()) {
            return custom;
        }
        if let Some(title) = self.title.as_deref().filter(|title| !title.is_empty()) {
            return title;
        }
        if let Some(icon) = self
            .icon
            .filter(|icon| *icon != crate::ui::terminal::app_icon::AppKind::Shell)
        {
            return icon.display_name();
        }
        self.panes
            .iter()
            .filter_map(|pane| pane.cwd.as_deref())
            .next()
            .and_then(|cwd| cwd.trim_end_matches('/').rsplit('/').next())
            .filter(|name| !name.is_empty())
            .unwrap_or("shell")
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SavedPane {
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default = "one")]
    pub weight: f32,
    #[serde(default)]
    pub resume: Option<crate::terminal::resume::ResumeRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
}

impl Workspace {
    pub fn path() -> Option<PathBuf> {
        crate::plugins::manifest::config_dir().map(|dir| dir.join("workspace.json"))
    }

    /// Removes one tab, keeping `active_pane` pointing at the same surviving pane in
    /// the flattened order: panes after the gap shift down, a pane inside the removed
    /// tab lands on the tab's former position, clamped to the last pane.
    pub(crate) fn remove_tab(&mut self, index: usize) -> SavedTab {
        let start: usize = self.tabs[..index].iter().map(|tab| tab.panes.len()).sum();
        let removed = self.tabs.remove(index);
        let end = start + removed.panes.len();
        if self.active_pane >= end {
            self.active_pane -= removed.panes.len();
        } else if self.active_pane >= start {
            self.active_pane = start;
        }
        let remaining: usize = self.tabs.iter().map(|tab| tab.panes.len()).sum();
        self.active_pane = self.active_pane.min(remaining.saturating_sub(1));
        removed
    }

    pub fn load() -> Option<Workspace> {
        let text = std::fs::read_to_string(Self::path()?).ok()?;
        serde_json::from_str(&text).ok()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let Some(path) = Self::path() else {
            return Ok(());
        };
        self.write_to(&path)
    }

    fn write_to(&self, path: &std::path::Path) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        // Atomic within the private config dir: a quit interrupted mid-write never leaves
        // half a workspace behind.
        let dir = path.parent().unwrap_or_else(|| std::path::Path::new("."));
        crate::platform::fsutil::ensure_private_dir(dir)?;
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        temp.write_all(text.as_bytes())?;
        temp.flush()?;
        std::fs::set_permissions(temp.path(), std::fs::Permissions::from_mode(0o600))?;
        temp.persist(path).map_err(|err| err.error)?;
        Ok(())
    }

    /// Names map directly to filenames. Allow internal spaces but not ambiguous padding.
    pub fn validate_name(name: &str) -> Result<(), String> {
        if name.is_empty() || name.len() > 64 {
            return Err(String::from("workspace name must be 1-64 characters"));
        }
        if name.trim() != name
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_'))
        {
            return Err(String::from(
                "workspace names allow ASCII letters, digits, internal spaces, '-' and '_'",
            ));
        }
        Ok(())
    }

    pub fn named_dir() -> Option<PathBuf> {
        crate::plugins::manifest::config_dir().map(|dir| dir.join("workspaces"))
    }

    pub fn named_path(name: &str) -> Result<PathBuf, String> {
        Self::validate_name(name)?;
        let dir = Self::named_dir().ok_or("no config directory")?;
        Ok(dir.join(format!("{name}.json")))
    }

    pub fn save_named(&self, name: &str) -> Result<(), String> {
        let path = Self::named_path(name)?;
        self.write_to(&path).map_err(|err| err.to_string())
    }

    pub fn load_named(name: &str) -> Result<Workspace, String> {
        let path = Self::named_path(name)?;
        let text =
            std::fs::read_to_string(&path).map_err(|err| format!("no workspace {name}: {err}"))?;
        serde_json::from_str(&text).map_err(|err| format!("workspace {name} is invalid: {err}"))
    }

    pub fn delete_named(name: &str) -> Result<(), String> {
        let path = Self::named_path(name)?;
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err.to_string()),
        }
    }

    pub fn list_named() -> Vec<String> {
        let Some(dir) = Self::named_dir() else {
            return Vec::new();
        };
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                if path.extension()? != "json" {
                    return None;
                }
                let stem = path.file_stem()?.to_str()?;
                Self::validate_name(stem).ok()?;
                Some(stem.to_string())
            })
            .collect();
        names.sort();
        names
    }

    pub fn from_state(s: &State) -> Workspace {
        // Tabs serialize in the user's visible (drag) order — raw, not the sidebar's
        // pinned-first view — and panes in their visual slot order inside each tab.
        let mut flattened = 0;
        let mut active_pane = 0;
        let tabs = s
            .tab_order
            .iter()
            .copied()
            .map(|id| {
                let indexes = s.group_local_indexes(id);
                let panes: Vec<SavedPane> = indexes
                    .iter()
                    .map(|index| {
                        if *index == s.active {
                            active_pane = flattened;
                        }
                        flattened += 1;
                        let pane = &s.panes[*index];
                        SavedPane {
                            cwd: pane.session.cwd().map(str::to_string),
                            weight: pane.weight,
                            resume: pane.session.resume().cloned(),
                            session_id: pane.session.persistent_id().map(str::to_owned),
                        }
                    })
                    .collect();
                // Persist only explicit terminal titles — never process or directory
                // labels synthesized for display.
                let raw_title = s.tab_title_pane(id).map_or("", |pane| pane.title.as_str());
                let title = crate::ui::chrome::tab_bar::compact_tab_title(raw_title);
                let title = (!matches!(raw_title.trim(), "" | "kern" | "shell"))
                    .then(|| title.chars().take(256).collect::<String>());
                let icon = indexes
                    .iter()
                    .filter_map(|&index| {
                        let pane = &s.panes[index];
                        let session = &pane.session;
                        session.persistent_id()?;
                        // Match the live tab's title fallback only after an authoritative snapshot.
                        Some(if session.persistent_connected() {
                            crate::ui::terminal::app_icon::pane_app_kind(pane)
                        } else {
                            crate::ui::terminal::app_icon::running_app_kind(session)
                        })
                    })
                    .find(|kind| *kind != crate::ui::terminal::app_icon::AppKind::Shell)
                    .or_else(|| s.reconnecting_tab_icon(id));
                let activity = indexes
                    .iter()
                    .filter_map(|&index| {
                        let session = &s.panes[index].session;
                        session.persistent_id()?;
                        session.tab_activity()
                    })
                    .min_by_key(|activity| activity.priority());
                SavedTab {
                    id,
                    activity,
                    pinned: s.tabs.get(&id).is_some_and(|meta| meta.pinned),
                    layout: s
                        .layouts
                        .get(&id)
                        .filter(|layout| layout.valid(panes.len()))
                        .cloned(),
                    custom_name: s.tabs.get(&id).and_then(|meta| meta.custom_name.clone()),
                    title,
                    icon,
                    panes,
                }
            })
            .collect();
        Workspace {
            name: None,
            tabs,
            active_pane,
            session_order: s.session_order.clone(),
        }
    }
}
