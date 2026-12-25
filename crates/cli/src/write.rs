//! Writes results so that a failure never leaves a half-written image behind.

use std::fs::{self, File, Metadata, OpenOptions};
use std::hash::{BuildHasher, Hasher};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Checks that the existing file at `path` may be replaced.
///
/// Replacing is a rename, which needs permission for the directory only. That
/// would silently replace a write-protected file, so its own permission is
/// checked too.
pub(crate) fn check_replaceable(path: &Path) -> Result<(), String> {
    let shown = path.to_string_lossy();
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if fs::symlink_metadata(path).is_ok_and(|m| m.is_symlink()) => {
            return Err(format!("{shown} is a symbolic link that cannot be followed: {error}"));
        }
        // An input that does not exist: reading it gives the better message.
        Err(_) => return Ok(()),
    };
    if !metadata.is_file() {
        return Err(format!("{shown} is not a regular file"));
    }
    if metadata.permissions().readonly() {
        return Err(format!("{shown} is read-only"));
    }
    match OpenOptions::new().write(true).open(path) {
        Ok(_) => Ok(()),
        Err(error) => Err(format!("cannot write {shown}: {error}")),
    }
}

/// Writes `bytes` to a temporary file next to `path`, then renames it into
/// place. A symbolic link stays a link: the file it points to is replaced. The
/// new file has the permissions of the one it replaces, but other hard links
/// to the old file keep the old contents.
pub(crate) fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let is_link = fs::symlink_metadata(path).is_ok_and(|m| m.is_symlink());
    let target = if is_link { fs::canonicalize(path)? } else { path.to_path_buf() };
    if let Some(dir) = target.parent().filter(|d| !d.as_os_str().is_empty()) {
        fs::create_dir_all(dir)?;
    }
    let replaced = fs::metadata(&target).ok();
    let (temp, file) = create_temp(&target, replaced.is_some())?;
    let result = fill(file, bytes, replaced.as_ref()).and_then(|()| fs::rename(&temp, &target));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// Creates a new file next to `target`. Its name is short, so that it fits
/// wherever the target's does, and random, so that nobody can put a file or a
/// link there first; `create_new` refuses one that exists.
fn create_temp(target: &Path, private: bool) -> io::Result<(PathBuf, File)> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::OpenOptionsExt as _;
        // The replaced file may be private: closed to others until `fill`
        // copies its permissions.
        options.mode(0o600);
    }
    #[cfg(not(unix))]
    let _ = private;
    let mut attempts = 0_u8;
    loop {
        // The standard library seeds each `RandomState` from the system.
        let random = std::hash::RandomState::new().build_hasher().finish();
        let temp = target.with_file_name(format!(".{random:016x}.tmp"));
        match options.open(&temp) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && attempts < 8 => {
                attempts = attempts.saturating_add(1);
            }
            result => return result.map(|file| (temp, file)),
        }
    }
}

/// Writes `bytes`, takes over the owner and permissions of the replaced file,
/// and waits until everything is on disk: the rename must never come first.
fn fill(mut file: File, bytes: &[u8], replaced: Option<&Metadata>) -> io::Result<()> {
    file.write_all(bytes)?;
    #[cfg(unix)]
    if let Some(replaced) = replaced {
        use std::os::unix::fs::MetadataExt as _;
        // Only root may give files away, so this usually changes nothing. It
        // comes first because it can clear permission bits.
        let _ = std::os::unix::fs::fchown(&file, Some(replaced.uid()), Some(replaced.gid()));
        file.set_permissions(replaced.permissions())?;
    }
    #[cfg(not(unix))]
    let _ = replaced;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::write_atomically;
    use std::fs;

    #[test]
    fn a_failed_write_leaves_no_temporary_file() {
        let dir = std::env::temp_dir().join(format!("rupa-image-write-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        // A directory cannot be replaced by a file, so the rename fails.
        let taken = dir.join("taken");
        fs::create_dir_all(taken.join("child")).unwrap();
        assert!(write_atomically(&taken, b"data").is_err());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "only the directory is left");

        // Names of the longest allowed length work: the temporary name is short.
        let long = dir.join("x".repeat(200));
        write_atomically(&long, b"one").unwrap();
        write_atomically(&long, b"two").unwrap();
        assert_eq!(fs::read(&long).unwrap(), b"two");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        fs::remove_dir_all(&dir).unwrap();
    }
}
