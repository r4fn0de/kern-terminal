//! Granular plugin permissions: what a plugin declares, what the user approved, and the
//! guard every sensitive API checks before acting.

use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Permission {
    Commands,
    Keybindings,
    Events,
    Ui,
    Themes,
    Icons,
    Links,
    Storage,
    PtyWrite,
    PtyRead,
    Clipboard,
    Notifications,
    FsRead,
    FsWrite,
    FsReadAny,
    ProcessExec,
    NetHttp,
}

impl Permission {
    pub const ALL: &[Permission] = &[
        Permission::Commands,
        Permission::Keybindings,
        Permission::Events,
        Permission::Ui,
        Permission::Themes,
        Permission::Icons,
        Permission::Links,
        Permission::Storage,
        Permission::PtyWrite,
        Permission::PtyRead,
        Permission::Clipboard,
        Permission::Notifications,
        Permission::FsRead,
        Permission::FsWrite,
        Permission::FsReadAny,
        Permission::ProcessExec,
        Permission::NetHttp,
    ];

    /// Permissions that can read data out of, or act on, the user's machine: these need an
    /// explicit approval for plugins installed from Git, and are never auto-granted there.
    pub fn is_sensitive(&self) -> bool {
        matches!(
            self,
            Permission::PtyWrite
                | Permission::PtyRead
                | Permission::Clipboard
                | Permission::Notifications
                | Permission::FsRead
                | Permission::FsWrite
                | Permission::FsReadAny
                | Permission::ProcessExec
                | Permission::NetHttp
        )
    }

    /// The safe set auto-granted to local plugins: nothing here can leave the app or
    /// touch the pty, files, network, or clipboard.
    pub fn local_safe_defaults() -> BTreeSet<Permission> {
        [
            Permission::Commands,
            Permission::Keybindings,
            Permission::Events,
            Permission::Ui,
            Permission::Themes,
            Permission::Icons,
            Permission::Links,
            Permission::Storage,
        ]
        .into_iter()
        .collect()
    }

    /// Single-file scripts are quick personal automation: they default-request pty write
    /// and clipboard on top of the safe set, since that is what most snippets exist for.
    pub fn script_defaults() -> BTreeSet<Permission> {
        let mut set = Self::local_safe_defaults();
        set.insert(Permission::PtyWrite);
        set.insert(Permission::Clipboard);
        set
    }
}

impl fmt::Display for Permission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Permission::Commands => "commands",
            Permission::Keybindings => "keybindings",
            Permission::Events => "events",
            Permission::Ui => "ui",
            Permission::Themes => "themes",
            Permission::Icons => "icons",
            Permission::Links => "links",
            Permission::Storage => "storage",
            Permission::PtyWrite => "pty.write",
            Permission::PtyRead => "pty.read",
            Permission::Clipboard => "clipboard",
            Permission::Notifications => "notifications",
            Permission::FsRead => "fs.read",
            Permission::FsWrite => "fs.write",
            Permission::FsReadAny => "fs.read_any",
            Permission::ProcessExec => "process.exec",
            Permission::NetHttp => "net.http",
        };
        f.write_str(s)
    }
}

impl FromStr for Permission {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "commands" => Ok(Permission::Commands),
            "keybindings" => Ok(Permission::Keybindings),
            "events" => Ok(Permission::Events),
            "ui" => Ok(Permission::Ui),
            "themes" => Ok(Permission::Themes),
            "icons" => Ok(Permission::Icons),
            "links" => Ok(Permission::Links),
            "storage" => Ok(Permission::Storage),
            "pty.write" | "pty_write" => Ok(Permission::PtyWrite),
            "pty.read" | "pty_read" => Ok(Permission::PtyRead),
            "clipboard" => Ok(Permission::Clipboard),
            "notifications" => Ok(Permission::Notifications),
            "fs.read" | "fs_read" => Ok(Permission::FsRead),
            "fs.write" | "fs_write" => Ok(Permission::FsWrite),
            "fs.read_any" | "fs_read_any" => Ok(Permission::FsReadAny),
            "process.exec" | "process_exec" => Ok(Permission::ProcessExec),
            "net.http" | "net_http" => Ok(Permission::NetHttp),
            other => Err(format!("unknown permission: {other}")),
        }
    }
}

/// A plugin's resolved permission state: granted minus denied.
#[derive(Clone, Debug, Default)]
pub struct PermissionSet {
    pub granted: BTreeSet<Permission>,
    pub denied: BTreeSet<Permission>,
}

impl PermissionSet {
    pub fn is_granted(&self, perm: Permission) -> bool {
        self.granted.contains(&perm) && !self.denied.contains(&perm)
    }
}

/// The live guard a plugin's `kern.*` bindings close over.
pub struct PermissionGuard {
    set: std::cell::RefCell<PermissionSet>,
}

impl PermissionGuard {
    pub fn new(set: PermissionSet) -> Self {
        Self {
            set: std::cell::RefCell::new(set),
        }
    }

    pub fn is_granted(&self, perm: Permission) -> bool {
        self.set.borrow().is_granted(perm)
    }

    pub fn approve(&self, perm: Permission) {
        let mut set = self.set.borrow_mut();
        set.granted.insert(perm);
        set.denied.remove(&perm);
    }

    pub fn deny(&self, perm: Permission) {
        let mut set = self.set.borrow_mut();
        set.denied.insert(perm);
    }

    pub fn snapshot(&self) -> PermissionSet {
        self.set.borrow().clone()
    }
}

impl Serialize for Permission {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for Permission {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Permission::from_str(&s).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_string_round_trip() {
        for perm in Permission::ALL {
            let s = perm.to_string();
            assert_eq!(&Permission::from_str(&s).unwrap(), perm, "round trip {s}");
        }
    }

    #[test]
    fn sensitivity_classification() {
        assert!(!Permission::Commands.is_sensitive());
        assert!(!Permission::Storage.is_sensitive());
        assert!(Permission::PtyWrite.is_sensitive());
        assert!(Permission::NetHttp.is_sensitive());
        assert!(Permission::ProcessExec.is_sensitive());
        assert!(Permission::FsReadAny.is_sensitive());
    }

    #[test]
    fn script_defaults_include_pty_write_and_clipboard() {
        let set = Permission::script_defaults();
        assert!(set.contains(&Permission::PtyWrite));
        assert!(set.contains(&Permission::Clipboard));
        assert!(set.contains(&Permission::Commands));
        assert!(!set.contains(&Permission::NetHttp));
    }

    #[test]
    fn guard_approve_and_deny() {
        let guard = PermissionGuard::new(PermissionSet::default());
        assert!(!guard.is_granted(Permission::PtyWrite));
        guard.approve(Permission::PtyWrite);
        assert!(guard.is_granted(Permission::PtyWrite));
        guard.deny(Permission::PtyWrite);
        assert!(!guard.is_granted(Permission::PtyWrite));
        guard.approve(Permission::PtyWrite);
        assert!(guard.is_granted(Permission::PtyWrite));
    }

    #[test]
    fn unknown_permission_is_rejected() {
        assert!(Permission::from_str("root").is_err());
    }
}
