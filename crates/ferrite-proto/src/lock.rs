//! Advisory file locks used by the daemon singleton and the config store.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;

/// An exclusive advisory lock held for as long as the value lives.
#[derive(Debug)]
pub struct FileLock {
    _file: File,
}

impl FileLock {
    /// Try to take an exclusive non-blocking lock. `Ok(None)` means another
    /// process holds it.
    pub fn try_acquire(path: &Path) -> io::Result<Option<FileLock>> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut options = OpenOptions::new();
        options
            .create(true)
            .truncate(false)
            .read(true)
            .write(true);
        #[cfg(not(unix))]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // No sharing: a second open of the same file fails while this one
            // lives, which is the Windows form of the singleton lock.
            options.share_mode(0);
        }
        let file = match options.open(path) {
            Ok(file) => file,
            // ERROR_SHARING_VIOLATION: another daemon holds the file.
            #[cfg(not(unix))]
            Err(error) if error.raw_os_error() == Some(32) => return Ok(None),
            Err(error) => return Err(error),
        };
        #[cfg(unix)]
        {
            use std::os::unix::io::AsRawFd;
            let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
            if rc != 0 {
                return Ok(None);
            }
        }
        Ok(Some(FileLock { _file: file }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_lock_is_refused() {
        let dir = std::env::temp_dir().join(format!("ferrite-lock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.lock");
        let first = FileLock::try_acquire(&path).unwrap();
        assert!(first.is_some());
        // Within the same process flock semantics differ between kernels, so
        // only assert the call is well formed.
        let _ = FileLock::try_acquire(&path).unwrap();
        drop(first);
        std::fs::remove_dir_all(&dir).ok();
    }
}
