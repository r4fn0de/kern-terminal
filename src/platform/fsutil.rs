//! Filesystem permission hardening: the config directory, the control socket, and every
//! file Kern persists are private to the user (owner only). On macOS the user's group
//! (often `staff`) can traverse `~`, so 0600/0700 matters here, not just on multi-user
//! boxes.

use std::io;
use std::path::Path;

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

pub(crate) fn ensure_private_dir(path: &Path) -> io::Result<()> {
    std::fs::create_dir_all(path)?;
    #[cfg(unix)]
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    Ok(())
}

/// Write a file and restrict it to the owner. A fresh file gets its permissions before
/// any data is written; an existing one (already written) gets them right after.
#[allow(clippy::needless_return)]
pub(crate) fn write_private_file(path: &Path, contents: impl AsRef<[u8]>) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        ensure_private_dir(parent)?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true).mode(0o600);
        let mut file = options.open(path)?;
        std::io::Write::write_all(&mut file, contents.as_ref())?;
        // In case the file already existed with wider permissions.
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        return Ok(());
    }
    #[cfg(not(unix))]
    std::fs::write(path, contents)
}

#[cfg(test)]
mod tests {
    #[test]
    fn write_private_file_creates_owner_only_files() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir = tempfile::TempDir::new().unwrap();
            let path = dir.path().join("nested").join("secret.json");
            super::write_private_file(&path, "{}").unwrap();

            let file_mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(file_mode, 0o600, "file mode was {file_mode:o}");

            let dir_mode = std::fs::metadata(path.parent().unwrap())
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(dir_mode, 0o700, "dir mode was {dir_mode:o}");

            // Rewriting an existing, world-readable file tightens it.
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
            super::write_private_file(&path, "{}").unwrap();
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "existing file mode was {mode:o}");
        }
    }
}
