//! Native file notification backend for the watcher.
//!
//! The watcher compares file times to decide whether something changed. This
//! module only provides the wake-up: it reports the directories that changed,
//! so the caller can rescan them instead of scanning on a timer.
//!
//! - Linux uses `inotify`.
//! - macOS and the BSDs use `kqueue`.
//! - Other platforms report no support and the caller keeps polling.

#[cfg(any(
    target_os = "linux",
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "dragonfly"
))]
mod imp {
    use std::ffi::CString;
    use std::io;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    #[cfg(target_os = "linux")]
    use std::os::unix::ffi::OsStrExt;

    #[cfg(target_os = "linux")]
    const WATCH_MASK: u32 = libc::IN_CLOSE_WRITE
        | libc::IN_MOVED_TO
        | libc::IN_MOVED_FROM
        | libc::IN_CREATE
        | libc::IN_DELETE
        | libc::IN_ATTRIB;

    #[cfg(target_os = "linux")]
    pub struct NativeWatcher {
        fd: libc::c_int,
        /// Watch descriptor to directory.
        dirs: Vec<(PathBuf, libc::c_int)>,
    }

    #[cfg(target_os = "linux")]
    impl NativeWatcher {
        pub fn new() -> io::Result<Self> {
            let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(NativeWatcher {
                fd,
                dirs: Vec::new(),
            })
        }

        pub fn add(&mut self, dir: &Path) -> io::Result<()> {
            if self.dirs.iter().any(|(path, _)| path == dir) {
                return Ok(());
            }
            let raw = CString::new(dir.as_os_str().as_bytes())?;
            let wd = unsafe { libc::inotify_add_watch(self.fd, raw.as_ptr(), WATCH_MASK) };
            if wd < 0 {
                return Err(io::Error::last_os_error());
            }
            // A descriptor already used by another path replaces that path.
            self.dirs.retain(|(_, other)| *other != wd);
            self.dirs.push((dir.to_path_buf(), wd));
            Ok(())
        }

        pub fn wait(&mut self, timeout: Duration) -> io::Result<Vec<PathBuf>> {
            let millis = timeout.as_millis().min(i32::MAX as u128) as libc::c_int;
            let mut poll = libc::pollfd {
                fd: self.fd,
                events: libc::POLLIN,
                revents: 0,
            };
            let ready = unsafe { libc::poll(&mut poll, 1, millis) };
            if ready < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    return Ok(Vec::new());
                }
                return Err(error);
            }
            if ready == 0 {
                return Ok(Vec::new());
            }
            self.drain()
        }

        /// Read every queued event and return the changed directories.
        fn drain(&mut self) -> io::Result<Vec<PathBuf>> {
            let mut changed: Vec<PathBuf> = Vec::new();
            // The event header must be aligned, so read through a word buffer.
            let mut buffer = [0u64; 256];
            loop {
                let read = unsafe {
                    libc::read(
                        self.fd,
                        buffer.as_mut_ptr() as *mut libc::c_void,
                        std::mem::size_of_val(&buffer),
                    )
                };
                if read < 0 {
                    let error = io::Error::last_os_error();
                    match error.kind() {
                        io::ErrorKind::WouldBlock => break,
                        io::ErrorKind::Interrupted => continue,
                        _ => return Err(error),
                    }
                }
                if read == 0 {
                    break;
                }
                let mut offset = 0usize;
                let total = read as usize;
                while offset + std::mem::size_of::<libc::inotify_event>() <= total {
                    // Safe: the kernel returns whole events inside the buffer.
                    let event = unsafe {
                        std::ptr::read_unaligned(
                            buffer.as_ptr().add(offset) as *const libc::inotify_event
                        )
                    };
                    if event.mask & libc::IN_Q_OVERFLOW != 0 {
                        return Ok(self.all_dirs());
                    }
                    if let Some((path, _)) = self.dirs.iter().find(|(_, wd)| *wd == event.wd) {
                        if !changed.iter().any(|seen| seen == path) {
                            changed.push(path.clone());
                        }
                    }
                    offset += std::mem::size_of::<libc::inotify_event>() + event.len as usize;
                }
            }
            Ok(changed)
        }

        fn all_dirs(&self) -> Vec<PathBuf> {
            self.dirs.iter().map(|(path, _)| path.clone()).collect()
        }
    }

    #[cfg(target_os = "linux")]
    impl Drop for NativeWatcher {
        fn drop(&mut self) {
            unsafe {
                libc::close(self.fd);
            }
        }
    }

    #[cfg(all(unix, not(target_os = "linux")))]
    pub struct NativeWatcher {
        kq: libc::c_int,
        /// Directory and the descriptor that keeps its watch alive.
        dirs: Vec<(PathBuf, libc::c_int)>,
    }

    #[cfg(all(unix, not(target_os = "linux")))]
    impl NativeWatcher {
        pub fn new() -> io::Result<Self> {
            let kq = unsafe { libc::kqueue() };
            if kq < 0 {
                return Err(io::Error::last_os_error());
            }
            unsafe {
                libc::fcntl(kq, libc::F_SETFD, libc::FD_CLOEXEC);
            }
            Ok(NativeWatcher {
                kq,
                dirs: Vec::new(),
            })
        }

        pub fn add(&mut self, dir: &Path) -> io::Result<()> {
            if self.dirs.iter().any(|(path, _)| path == dir) {
                return Ok(());
            }
            let fd = open_dir(dir)?;
            // `udata` carries the index of the directory in `dirs`.
            let slot = (self.dirs.len() + 1) as *mut libc::c_void;
            let result = change(self.kq, fd, libc::EV_ADD | libc::EV_CLEAR, slot);
            if result < 0 {
                let error = io::Error::last_os_error();
                unsafe {
                    libc::close(fd);
                }
                return Err(error);
            }
            self.dirs.push((dir.to_path_buf(), fd));
            Ok(())
        }

        pub fn wait(&mut self, timeout: Duration) -> io::Result<Vec<PathBuf>> {
            let mut events: [libc::kevent; 32] = unsafe { std::mem::zeroed() };
            let timeout = libc::timespec {
                tv_sec: timeout.as_secs().min(libc::time_t::MAX as u64) as libc::time_t,
                tv_nsec: timeout.subsec_nanos() as libc::c_long,
            };
            let count = unsafe {
                libc::kevent(
                    self.kq,
                    std::ptr::null(),
                    0,
                    events.as_mut_ptr(),
                    events.len() as libc::c_int,
                    &timeout,
                )
            };
            if count < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    return Ok(Vec::new());
                }
                return Err(error);
            }
            let mut changed: Vec<PathBuf> = Vec::new();
            for event in events.iter().take(count as usize) {
                // A revoked or deleted directory hides what changed; rescan all.
                if event.fflags & (libc::NOTE_REVOKE | libc::NOTE_DELETE) != 0 {
                    return Ok(self.all_dirs());
                }
                let slot = event.udata as usize;
                if slot == 0 {
                    continue;
                }
                if let Some((path, _)) = self.dirs.get(slot - 1) {
                    if !changed.iter().any(|seen| seen == path) {
                        changed.push(path.clone());
                    }
                }
            }
            Ok(changed)
        }

        fn all_dirs(&self) -> Vec<PathBuf> {
            self.dirs.iter().map(|(path, _)| path.clone()).collect()
        }
    }

    #[cfg(all(unix, not(target_os = "linux")))]
    impl Drop for NativeWatcher {
        fn drop(&mut self) {
            unsafe {
                for (_, fd) in &self.dirs {
                    libc::close(*fd);
                }
                libc::close(self.kq);
            }
        }
    }

    /// Open a directory without read permission on its contents.
    #[cfg(all(unix, not(target_os = "linux")))]
    fn open_dir(dir: &Path) -> io::Result<libc::c_int> {
        use std::os::unix::ffi::OsStrExt;
        let raw = CString::new(dir.as_os_str().as_bytes())?;
        let flags = {
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            {
                libc::O_EVTONLY
            }
            #[cfg(not(any(target_os = "macos", target_os = "ios")))]
            {
                libc::O_RDONLY
            }
        };
        let fd = unsafe { libc::open(raw.as_ptr(), flags | libc::O_CLOEXEC) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(fd)
    }

    /// Register one directory with `kqueue`.
    #[cfg(all(unix, not(target_os = "linux")))]
    fn change(
        kq: libc::c_int,
        fd: libc::c_int,
        flags: u16,
        udata: *mut libc::c_void,
    ) -> libc::c_int {
        let fflags = libc::NOTE_WRITE
            | libc::NOTE_DELETE
            | libc::NOTE_RENAME
            | libc::NOTE_EXTEND
            | libc::NOTE_ATTRIB;
        let event = libc::kevent {
            ident: fd as libc::uintptr_t,
            filter: libc::EVFILT_VNODE,
            flags,
            fflags,
            data: 0,
            udata,
        };
        unsafe { libc::kevent(kq, &event, 1, std::ptr::null_mut(), 0, std::ptr::null()) }
    }

    pub fn supported() -> bool {
        true
    }
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "dragonfly"
)))]
mod imp {
    use std::io;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    pub struct NativeWatcher;

    impl NativeWatcher {
        pub fn new() -> io::Result<Self> {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "this platform has no native file watcher",
            ))
        }

        pub fn add(&mut self, _dir: &Path) -> io::Result<()> {
            Err(io::Error::new(io::ErrorKind::Unsupported, "unsupported"))
        }

        pub fn wait(&mut self, _timeout: Duration) -> io::Result<Vec<PathBuf>> {
            Err(io::Error::new(io::ErrorKind::Unsupported, "unsupported"))
        }
    }

    pub fn supported() -> bool {
        false
    }
}

pub use imp::{supported, NativeWatcher};

#[cfg(all(
    unix,
    test,
    any(
        target_os = "linux",
        target_os = "macos",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd",
        target_os = "dragonfly"
    )
))]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    fn temp_dir(tag: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "ferrite-watch-native-{}-{}-{}",
            tag,
            std::process::id(),
            ferrite_proto::util::now_ms()
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn reports_a_new_file_in_a_watched_dir() {
        if !supported() {
            return;
        }
        let dir = temp_dir("create");
        let mut watcher = NativeWatcher::new().unwrap();
        watcher.add(&dir).unwrap();
        // macOS reports the change on the directory itself, so retry a few
        // times: a second create is cheap and keeps the test free of timing
        // assumptions.
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut seen: Vec<PathBuf> = Vec::new();
        let mut counter = 0;
        while Instant::now() < deadline && seen.is_empty() {
            std::fs::write(dir.join(format!("file-{counter}.txt")), "data").unwrap();
            counter += 1;
            seen = watcher.wait(Duration::from_millis(200)).unwrap();
        }
        assert!(
            seen.iter().any(|path| path == &dir),
            "watcher saw {seen:?}, expected {dir:?}"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn adding_the_same_dir_twice_is_fine() {
        if !supported() {
            return;
        }
        let dir = temp_dir("twice");
        let mut watcher = NativeWatcher::new().unwrap();
        watcher.add(&dir).unwrap();
        watcher.add(&dir).unwrap();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_timeout_returns_no_change() {
        if !supported() {
            return;
        }
        let dir = temp_dir("quiet");
        let mut watcher = NativeWatcher::new().unwrap();
        watcher.add(&dir).unwrap();
        let seen = watcher.wait(Duration::from_millis(50)).unwrap();
        assert!(seen.is_empty(), "unexpected change: {seen:?}");
        std::fs::remove_dir_all(&dir).ok();
    }
}
