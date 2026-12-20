//! Advisory locks restorekit processes on one host hold on a device, for each
//! other to see. A lock goes with its process, so one that dies leaves none.
//!
//! Every local user shares the files, so any of them can take a lock, and can
//! change or clear the note its holder leaves in the file. A note is advice
//! between restorekit processes, not something to trust, and a local user can
//! keep others from a lock by holding it, or by leaving a file in its place
//! that only they can open.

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

/// Open the file of the lock `name`, creating it when it's missing. Without
/// `note`, the holder writes nothing to it, so a file this process may only
/// read will do.
fn open(name: &str, note: bool) -> io::Result<File> {
    let path = path(name);
    let annotate = |e: io::Error| io::Error::new(e.kind(), format!("{}: {e}", path.display()));
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(0o666)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    for _ in 0..3 {
        match options.clone().create_new(true).open(&path) {
            Ok(file) => {
                // The umask narrows the mode on creation. Widen it so a process
                // of another user can take the lock later; only the file's
                // owner can.
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = file.set_permissions(std::fs::Permissions::from_mode(0o666));
                }
                return Ok(file);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(annotate(e)),
        }
        // Open the file that's there without creating it: Linux won't open
        // another user's file in a sticky directory such as /tmp for creating,
        // even for root (`fs.protected_regular`).
        let opened = match options.open(&path) {
            // One an older restorekit left, say, writable only by its owner. A
            // lock works on a file opened only for reading.
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied && !note => {
                options.clone().write(false).open(&path)
            }
            opened => opened,
        };
        match opened {
            Ok(file) => {
                check(&file).map_err(annotate)?;
                return Ok(file);
            }
            // Removed since: create it again.
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                return Err(io::Error::new(
                    e.kind(),
                    format!(
                    "{}: {e}; another user's restorekit left it. Delete it (with sudo) and retry",
                    path.display()
                ),
                ))
            }
            Err(e) => return Err(annotate(e)),
        }
    }
    Err(annotate(io::ErrorKind::NotFound.into()))
}

/// Refuse a file that isn't a lock file: one that's no regular file, or that
/// has another name, which a lock file never does. A user who can't write to
/// a file can still link it into /tmp under a lock's name, and its new owner
/// would then write over it, or truncate it.
#[cfg(unix)]
fn check(file: &File) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let meta = file.metadata()?;
    if meta.file_type().is_file() && meta.nlink() == 1 {
        return Ok(());
    }
    Err(io::Error::other(
        "not a restorekit lock file (not a regular file, or linked elsewhere); delete it and retry",
    ))
}

#[cfg(not(unix))]
fn check(_: &File) -> io::Result<()> {
    Ok(())
}

fn lock(file: File) -> io::Result<Lock> {
    match file.try_lock() {
        Ok(()) => Ok(Lock::Taken(file)),
        Err(TryLockError::WouldBlock) => Ok(Lock::Held(file)),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

/// Take the lock `name`, to leave a note in its file, until the file is
/// dropped, unless another process holds it.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn try_take(name: &str) -> io::Result<Lock> {
    lock(open(name, true)?)
}

/// Take the lock `name` until the file is dropped, waiting up to a second for
/// a process that holds it for a moment, such as one checking it. The file may
/// be open only for reading: leave no note in it.
pub(crate) fn take(name: &str) -> io::Result<Lock> {
    for _ in 0..20 {
        if let Lock::Taken(file) = lock(open(name, false)?)? {
            return Ok(Lock::Taken(file));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    lock(open(name, false)?)
}

/// The file of the lock `name`, when a process holds it. Not for a lock this
/// process holds itself.
pub(crate) fn held(name: &str) -> Option<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path(name)).ok()?;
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

    #[cfg(unix)]
    mod unix {
        use super::*;
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        use std::path::Path;

        fn mode(path: &Path) -> u32 {
            std::fs::metadata(path).unwrap().mode() & 0o777
        }

        fn chmod(path: &Path, mode: u32) {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        }

        #[test]
        fn a_new_lock_file_is_open_to_every_user() {
            let name = format!("test-new-{}", std::process::id());
            let _ = std::fs::remove_file(path(&name));
            let Lock::Taken(_file) = try_take(&name).unwrap() else {
                panic!("the lock is free");
            };
            assert_eq!(mode(&path(&name)), 0o666);
            std::fs::remove_file(path(&name)).unwrap();
        }

        #[test]
        fn an_existing_lock_file_is_opened_as_it_is() {
            let name = format!("test-existing-{}", std::process::id());
            std::fs::write(path(&name), "note").unwrap();
            chmod(&path(&name), 0o644);
            let Lock::Taken(_file) = try_take(&name).unwrap() else {
                panic!("the lock is free");
            };
            assert_eq!(mode(&path(&name)), 0o644);
            assert_eq!(std::fs::read_to_string(path(&name)).unwrap(), "note");
            std::fs::remove_file(path(&name)).unwrap();
        }

        #[test]
        fn a_hard_link_in_a_locks_place_is_refused_and_left_alone() {
            let name = format!("test-link-{}", std::process::id());
            let target = PathBuf::from(format!(
                "/tmp/restorekit-test-target-{}",
                std::process::id()
            ));
            std::fs::write(&target, "keep").unwrap();
            chmod(&target, 0o600);
            let _ = std::fs::remove_file(path(&name));
            std::fs::hard_link(&target, path(&name)).unwrap();
            assert!(try_take(&name).is_err());
            assert!(take(&name).is_err());
            assert_eq!(mode(&target), 0o600);
            assert_eq!(std::fs::read_to_string(&target).unwrap(), "keep");
            std::fs::remove_file(path(&name)).unwrap();
            std::fs::remove_file(&target).unwrap();
        }

        #[test]
        fn a_lock_file_this_user_cant_write_still_locks_without_a_note() {
            // Root may write to any file.
            if unsafe { libc::geteuid() } == 0 {
                return;
            }
            let name = format!("test-readonly-{}", std::process::id());
            std::fs::write(path(&name), "").unwrap();
            chmod(&path(&name), 0o444);
            let Lock::Taken(_file) = take(&name).unwrap() else {
                panic!("the lock is free");
            };
            let e = try_take(&name).unwrap_err();
            assert!(e.to_string().contains(&*path(&name).to_string_lossy()));
            std::fs::remove_file(path(&name)).unwrap();
        }
    }
}
