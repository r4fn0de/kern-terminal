//! Plugin discovery and manifests: structured `<id>/plugin.toml` plugins, single-file
//! `.lua` scripts with `-- @kern-*` headers, and the persisted `plugins.toml` registry.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use super::permissions::Permission;

/// One entry of a plugin's `[settings_schema]`: a declared configuration key.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SettingSchema {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_setting_type")]
    pub kind: String,
    #[serde(default)]
    pub default: Option<toml::Value>,
}

fn default_setting_type() -> String {
    String::from("string")
}

fn default_entry() -> String {
    String::from("init.lua")
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PluginManifest {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    #[serde(default = "default_entry")]
    pub entry: String,
    #[serde(default)]
    pub min_kern_version: Option<String>,
    #[serde(default)]
    pub permissions: Vec<Permission>,
    #[serde(default)]
    pub settings_schema: BTreeMap<String, SettingSchema>,
}

impl PluginManifest {
    pub fn parse(text: &str) -> Result<Self, String> {
        let manifest: PluginManifest = toml::from_str(text).map_err(|e| e.to_string())?;
        if manifest.id.trim().is_empty() {
            return Err(String::from("plugin.toml: missing id"));
        }
        if manifest.entry.trim().is_empty() {
            return Err(String::from("plugin.toml: missing entry"));
        }
        // The entrypoint must stay inside the plugin directory: only plain path segments
        // are allowed, never absolute/rooted paths, prefixes, `.` or `..`.
        if !Path::new(&manifest.entry)
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
        {
            return Err(format!(
                "plugin.toml: unsafe entry path {:?}",
                manifest.entry
            ));
        }
        Ok(manifest)
    }

    /// Parses the `-- @kern-*` header comments of a single-file script.
    pub fn from_script(id: &str, source: &str) -> Self {
        let mut name = id.to_string();
        let mut description = String::new();
        let mut version = String::new();
        let mut permissions: Vec<Permission> = Permission::script_defaults().into_iter().collect();
        let mut header_permissions: Option<Vec<Permission>> = None;
        for line in source.lines().take(40) {
            let line = line.trim();
            if !line.starts_with("--") {
                if line.is_empty() {
                    continue;
                }
                break;
            }
            let Some(rest) = line.trim_start_matches('-').trim().strip_prefix("@kern-") else {
                continue;
            };
            let Some((key, value)) = rest.split_once(':') else {
                continue;
            };
            let value = value.trim();
            match key.trim() {
                "name" => name = value.to_string(),
                "description" => description = value.to_string(),
                "version" => version = value.to_string(),
                "permissions" => {
                    let parsed: Vec<Permission> = value
                        .split(',')
                        .filter_map(|p| Permission::from_str(p).ok())
                        .collect();
                    header_permissions = Some(parsed);
                }
                _ => {}
            }
        }
        if let Some(extra) = header_permissions {
            for perm in extra {
                if !permissions.contains(&perm) {
                    permissions.push(perm);
                }
            }
        }
        permissions.sort();
        permissions.dedup();
        PluginManifest {
            id: id.to_string(),
            name,
            version,
            description,
            author: String::new(),
            entry: default_entry(),
            min_kern_version: None,
            permissions,
            settings_schema: BTreeMap::new(),
        }
    }
}

/// Where a plugin came from; persisted in `plugins.toml`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum PluginSource {
    #[default]
    Local,
    Git {
        url: String,
        #[serde(default)]
        branch: Option<String>,
        #[serde(default)]
        rev: Option<String>,
        #[serde(default)]
        installed_at: Option<String>,
    },
}

/// Per-plugin persisted state in `~/.config/kern/plugins.toml`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PluginState {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub approved_permissions: Vec<Permission>,
    #[serde(default)]
    pub denied_permissions: Vec<Permission>,
    #[serde(default)]
    pub source: PluginSource,
    #[serde(default)]
    pub config: toml::Table,
}

fn default_true() -> bool {
    true
}

impl Default for PluginState {
    fn default() -> Self {
        Self {
            enabled: true,
            approved_permissions: Vec::new(),
            denied_permissions: Vec::new(),
            source: PluginSource::Local,
            config: toml::Table::new(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PluginRegistry {
    #[serde(default)]
    pub plugins: BTreeMap<String, PluginState>,
}

impl PluginRegistry {
    /// Only consulted in production paths that tests compile out.
    #[cfg_attr(test, allow(dead_code))]
    pub fn path() -> Option<PathBuf> {
        config_dir().map(|dir| dir.join("plugins.toml"))
    }

    pub fn load() -> Self {
        #[cfg(test)]
        {
            Self::default()
        }
        #[cfg(not(test))]
        {
            let Some(path) = Self::path() else {
                return Self::default();
            };
            let Ok(text) = std::fs::read_to_string(path) else {
                return Self::default();
            };
            toml::from_str(&text).unwrap_or_default()
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        #[cfg(test)]
        {
            Ok(())
        }
        #[cfg(not(test))]
        {
            let Some(path) = Self::path() else {
                return Ok(());
            };
            let text = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
            crate::platform::fsutil::write_private_file(&path, text)
        }
    }
}

/// `$XDG_CONFIG_HOME/kern` or `~/.config/kern`.
pub fn config_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .map(|dir| dir.join("kern"))
}

pub fn plugins_dir() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join("plugins"))
}

/// A plugin found on disk: its manifest and the entrypoint's path.
#[derive(Clone, Debug)]
pub struct DiscoveredPlugin {
    pub manifest: PluginManifest,
    pub dir: PathBuf,
    pub entry_path: PathBuf,
    /// Single-file scripts are the quick personal kind.
    pub single_file: bool,
}

/// Scans `dir` for structured plugins (`<id>/plugin.toml` + entry) and single `.lua` files.
pub fn discover_plugins(dir: &Path) -> Vec<DiscoveredPlugin> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let manifest_path = path.join("plugin.toml");
            let Ok(text) = std::fs::read_to_string(&manifest_path) else {
                continue;
            };
            let Ok(manifest) = PluginManifest::parse(&text) else {
                continue;
            };
            let entry_path = path.join(&manifest.entry);
            let (Ok(canon_dir), Ok(canon_entry)) = (path.canonicalize(), entry_path.canonicalize())
            else {
                continue;
            };
            if !canon_entry.starts_with(&canon_dir) || !canon_entry.is_file() {
                continue;
            }
            out.push(DiscoveredPlugin {
                manifest,
                dir: path,
                entry_path: canon_entry,
                single_file: false,
            });
        } else if path.extension().is_some_and(|ext| ext == "lua")
            && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
        {
            let Ok(source) = std::fs::read_to_string(&path) else {
                continue;
            };
            let manifest = PluginManifest::from_script(stem, &source);
            out.push(DiscoveredPlugin {
                manifest,
                dir: dir.to_path_buf(),
                entry_path: path,
                single_file: true,
            });
        }
    }
    out.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_full_plugin_toml() {
        let text = r#"
id = "git-status"
name = "Git Status"
version = "1.2.0"
description = "Branch badge"
author = "kern"
permissions = ["pty.write", "process.exec"]

[settings_schema.interval]
title = "Poll interval"
kind = "number"
default = 5000
"#;
        let manifest = PluginManifest::parse(text).unwrap();
        assert_eq!(manifest.id, "git-status");
        assert_eq!(manifest.name, "Git Status");
        assert_eq!(manifest.entry, "init.lua");
        assert_eq!(
            manifest.permissions,
            vec![Permission::PtyWrite, Permission::ProcessExec]
        );
        assert_eq!(
            manifest.settings_schema["interval"].default,
            Some(toml::Value::Integer(5000))
        );
    }

    #[test]
    fn plugin_toml_requires_id() {
        assert!(PluginManifest::parse("name = \"x\"").is_err());
    }

    #[test]
    fn script_header_parsing() {
        let source = "-- @kern-name: Quick Snippets\n-- @kern-description: Sends favorites\n-- @kern-version: 0.3\n-- @kern-permissions: net.http, pty.write\n\nkern.log.info(\"hi\")\n";
        let manifest = PluginManifest::from_script("quick", source);
        assert_eq!(manifest.id, "quick");
        assert_eq!(manifest.name, "Quick Snippets");
        assert_eq!(manifest.description, "Sends favorites");
        assert_eq!(manifest.version, "0.3");
        assert!(manifest.permissions.contains(&Permission::NetHttp));
        assert!(manifest.permissions.contains(&Permission::PtyWrite));
        assert!(manifest.permissions.contains(&Permission::Clipboard));
    }

    #[test]
    fn script_without_header_gets_defaults() {
        let manifest = PluginManifest::from_script("plain", "kern.log.info('x')");
        assert_eq!(manifest.name, "plain");
        assert!(manifest.permissions.contains(&Permission::PtyWrite));
        assert!(manifest.permissions.contains(&Permission::Commands));
    }

    #[test]
    fn registry_round_trip() {
        let mut registry = PluginRegistry::default();
        let mut state = PluginState {
            enabled: false,
            approved_permissions: vec![Permission::NetHttp, Permission::PtyWrite],
            denied_permissions: vec![Permission::Clipboard],
            source: PluginSource::Git {
                url: String::from("https://github.com/x/y.git"),
                branch: Some(String::from("main")),
                rev: Some(String::from("abc123")),
                installed_at: Some(String::from("2026-01-01")),
            },
            config: toml::Table::new(),
        };
        state
            .config
            .insert(String::from("interval"), toml::Value::Integer(5000));
        registry.plugins.insert(String::from("git-status"), state);
        let text = toml::to_string_pretty(&registry).unwrap();
        let back: PluginRegistry = toml::from_str(&text).unwrap();
        let got = &back.plugins["git-status"];
        assert!(!got.enabled);
        assert_eq!(
            got.approved_permissions,
            vec![Permission::NetHttp, Permission::PtyWrite]
        );
        assert_eq!(got.denied_permissions, vec![Permission::Clipboard]);
        assert_eq!(
            got.config.get("interval"),
            Some(&toml::Value::Integer(5000))
        );
        match &got.source {
            PluginSource::Git { url, rev, .. } => {
                assert_eq!(url, "https://github.com/x/y.git");
                assert_eq!(rev.as_deref(), Some("abc123"));
            }
            PluginSource::Local => panic!("source lost"),
        }
    }

    #[test]
    fn discovers_both_formats() {
        let dir = std::env::temp_dir().join(format!("kern-discover-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("myplug")).unwrap();
        std::fs::write(
            dir.join("myplug/plugin.toml"),
            "id = \"myplug\"\npermissions = [\"ui\"]\n",
        )
        .unwrap();
        std::fs::write(dir.join("myplug/init.lua"), "kern.log.info('x')").unwrap();
        std::fs::write(
            dir.join("scratch.lua"),
            "-- @kern-name: Scratch\nkern.log.info('y')\n",
        )
        .unwrap();
        std::fs::write(dir.join("notes.txt"), "not a plugin").unwrap();

        let found = discover_plugins(&dir);
        assert_eq!(found.len(), 2);
        let script = found.iter().find(|p| p.single_file).unwrap();
        assert_eq!(script.manifest.id, "scratch");
        assert_eq!(script.manifest.name, "Scratch");
        let structured = found.iter().find(|p| !p.single_file).unwrap();
        assert_eq!(structured.manifest.id, "myplug");
        assert_eq!(structured.manifest.permissions, vec![Permission::Ui]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
