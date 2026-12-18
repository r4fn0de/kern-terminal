//! The saved workspace: which tabs and panes were open, where their shells were, and how
//! their split layout was arranged. Restored on the next launch when `restore_session` is on.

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
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        crate::fsutil::write_private_file(&path, text)
    }

    pub fn from_state(s: &State) -> Workspace {
        let tabs = s
            .groups()
            .into_iter()
            .map(|id| {
                let panes: Vec<SavedPane> = s
                    .panes
                    .iter()
                    .filter(|pane| pane.group == id)
                    .map(|pane| SavedPane {
                        cwd: pane.session.cwd().map(str::to_string),
                        weight: pane.weight,
                        resume: pane.session.resume().cloned(),
                    })
                    .collect();
                SavedTab {
                    id,
                    layout: s
                        .layouts
                        .get(&id)
                        .filter(|layout| layout.valid(panes.len()))
                        .cloned(),
                    panes,
                }
            })
            .collect();
        Workspace {
            tabs,
            active_pane: s.active,
        }
    }
}
