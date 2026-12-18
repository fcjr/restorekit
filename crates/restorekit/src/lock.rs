//! Advisory locks restorekit processes on one host hold on a device, for each
//! other to see. A lock goes with its process, so one that dies leaves none.

use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::PathBuf;
use std::time::Duration;

/// A lock's file, and whether this process took the lock or another holds it.
/// The holder may leave a note in the file for others to read.
#[derive(Debug)]
pub(crate) enum Lock {
    Taken(File),
    Held(#[cfg_attr(not(target_os = "macos"), allow(dead_code))] File),
}

/// On Unix in /tmp rather than the per-user temporary directory, so a restore
/// run as root and one run as the user see each other's.
fn path(name: &str) -> PathBuf {
    let dir = if cfg!(unix) {
        PathBuf::from("/tmp")
    } else {
        std::env::temp_dir()
    };
    dir.join(format!("restorekit-{name}.lock"))
}

fn open(name: &str) -> io::Result<File> {
    let path = path(name);
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o666).custom_flags(libc::O_NOFOLLOW);
    }
    // Create the file only when it's missing: Linux won't open another user's
    // file in a sticky directory such as /tmp for creating, even for root
    // (`fs.protected_regular`).
    let file = match options.open(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            options.create(true).truncate(false).open(&path)
        }
        opened => opened,
    }
    .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
    // The umask narrows the mode on creation. Widen it so a process of another
    // user can take the lock later; only the file's owner can.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = file.set_permissions(std::fs::Permissions::from_mode(0o666));
    }
    Ok(file)
}

/// Take the lock `name` until the file is dropped, unless another process
/// holds it.
pub(crate) fn try_take(name: &str) -> io::Result<Lock> {
    let file = open(name)?;
    match file.try_lock() {
        Ok(()) => Ok(Lock::Taken(file)),
        Err(TryLockError::WouldBlock) => Ok(Lock::Held(file)),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

/// Take the lock `name` until the file is dropped, waiting up to a second for
/// a process that holds it for a moment, such as one checking it.
pub(crate) fn take(name: &str) -> io::Result<Lock> {
    for _ in 0..20 {
        if let Lock::Taken(file) = try_take(name)? {
            return Ok(Lock::Taken(file));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    try_take(name)
}

/// The file of the lock `name`, when a process holds it. Not for a lock this
/// process holds itself.
pub(crate) fn held(name: &str) -> Option<File> {
    let file = File::open(path(name)).ok()?;
    matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock)).then_some(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lock_is_held_until_its_file_drops() {
        let name = format!("test-{}", std::process::id());
        assert!(held(&name).is_none());
        let Lock::Taken(file) = take(&name).unwrap() else {
            panic!("the lock is free");
        };
        assert!(held(&name).is_some());
        assert!(matches!(try_take(&name).unwrap(), Lock::Held(_)));
        drop(file);
        assert!(held(&name).is_none());
        assert!(matches!(try_take(&name).unwrap(), Lock::Taken(_)));
        std::fs::remove_file(path(&name)).unwrap();
    }
}
