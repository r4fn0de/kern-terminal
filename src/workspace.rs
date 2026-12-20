//! The saved workspace: which tabs and panes were open, where their shells were, and how
//! their split layout was arranged. Restored on the next launch when `restore_session` is on.

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::state::State;

fn one() -> f32 {
    1.0
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Workspace {
    #[serde(default)]
    pub tabs: Vec<SavedTab>,
    #[serde(default)]
    pub active_pane: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SavedTab {
    pub id: usize,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub panes: Vec<SavedPane>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) layout: Option<crate::pane_layout::Layout>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SavedPane {
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default = "one")]
    pub weight: f32,
    #[serde(default)]
    pub resume: Option<crate::resume::ResumeRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
}

impl Workspace {
    pub fn path() -> Option<PathBuf> {
        crate::plugins::manifest::config_dir().map(|dir| dir.join("workspace.json"))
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
        crate::fsutil::ensure_private_dir(dir)?;
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        temp.write_all(text.as_bytes())?;
        temp.flush()?;
        std::fs::set_permissions(temp.path(), std::fs::Permissions::from_mode(0o600))?;
        temp.persist(path).map_err(|err| err.error)?;
        Ok(())
    }

    /// Names are restricted to letters, digits, `-` and `_` so they map straight to a
    /// filename inside the workspaces directory.
    pub fn validate_name(name: &str) -> Result<(), String> {
        if name.is_empty() || name.len() > 64 {
            return Err(String::from("workspace name must be 1-64 characters"));
        }
        if !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        {
            return Err(String::from(
                "workspace name may only use letters, digits, '-' and '_'",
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
                SavedTab {
                    id,
                    pinned: s.tabs.get(&id).is_some_and(|meta| meta.pinned),
                    layout: s
                        .layouts
                        .get(&id)
                        .filter(|layout| layout.valid(panes.len()))
                        .cloned(),
                    panes,
                }
            })
            .collect();
        Workspace { tabs, active_pane }
    }
}
