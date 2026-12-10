//! Filesystem layout of the Ferrite home directory.
//!
//! ```text
//! ~/.ferrite/
//!   rpc.sock          request/response socket
//!   pub.sock          event pub/sub socket
//!   ferrite.pid       daemon pid
//!   ferrite.lock      daemon singleton lock
//!   ferrite.log       daemon log
//!   dump.ferrite      saved process list
//!   dump.ferrite.bak  previous dump
//!   config            global settings
//!   web.token         web API access token
//!   web.url           bound web UI address
//!   setup.done        first-run setup was finished or skipped
//!   logs/             <name>-out.log, <name>-error.log
//!   pids/             <name>-<id>.pid
//!   modules/          installed modules
//! ```

#[cfg(unix)]
use std::collections::hash_map::DefaultHasher;
use std::env;
use std::fs;
#[cfg(unix)]
use std::hash::{Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};

pub const ENV_HOME: &str = "FERRITE_HOME";
pub const ENV_HOME_FALLBACK: &str = "PM2_HOME";
pub const DEFAULT_DIR: &str = ".ferrite";

fn user_home() -> PathBuf {
    if let Some(h) = env::var_os("HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(h);
    }
    if let Some(h) = env::var_os("USERPROFILE").filter(|v| !v.is_empty()) {
        return PathBuf::from(h);
    }
    PathBuf::from(".")
}

/// Resolve the home directory honouring `FERRITE_HOME`, then `PM2_HOME`.
pub fn resolve_home() -> PathBuf {
    for key in [ENV_HOME, ENV_HOME_FALLBACK] {
        if let Some(v) = env::var_os(key).filter(|v| !v.is_empty()) {
            return PathBuf::from(v);
        }
    }
    user_home().join(DEFAULT_DIR)
}

#[cfg(unix)]
fn uid() -> u32 {
    unsafe { libc::getuid() }
}

/// Windows does not use socket files; the daemon records its TCP ports in
/// `daemon.json` instead. These paths are kept for messages and legacy files.
#[cfg(not(unix))]
fn socket_path(home: &Path, file: &str) -> PathBuf {
    home.join(file)
}

/// Unix socket paths are limited to ~104 bytes; fall back to the temp dir for
/// very deep home directories.
#[cfg(unix)]
fn socket_path(home: &Path, file: &str) -> PathBuf {
    let candidate = home.join(file);
    if candidate.as_os_str().len() < 100 {
        return candidate;
    }
    let mut hasher = DefaultHasher::new();
    home.hash(&mut hasher);
    env::temp_dir().join(format!("fe-{}-{:x}-{}", uid(), hasher.finish(), file))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    home: PathBuf,
}

impl Default for Paths {
    fn default() -> Self {
        Paths::new()
    }
}

impl Paths {
    pub fn new() -> Self {
        Paths {
            home: resolve_home(),
        }
    }

    pub fn at(home: impl Into<PathBuf>) -> Self {
        Paths { home: home.into() }
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    pub fn ensure(&self) -> io::Result<()> {
        fs::create_dir_all(&self.home)?;
        fs::create_dir_all(self.logs_dir())?;
        fs::create_dir_all(self.pids_dir())?;
        fs::create_dir_all(self.modules_dir())?;
        Ok(())
    }

    pub fn rpc_socket(&self) -> PathBuf {
        socket_path(&self.home, "rpc.sock")
    }

    pub fn pub_socket(&self) -> PathBuf {
        socket_path(&self.home, "pub.sock")
    }

    /// Ports and token of the Windows daemon; unused on Unix.
    pub fn endpoint_file(&self) -> PathBuf {
        self.home.join("daemon.json")
    }

    pub fn pid_file(&self) -> PathBuf {
        self.home.join("ferrite.pid")
    }

    pub fn lock_file(&self) -> PathBuf {
        self.home.join("ferrite.lock")
    }

    pub fn daemon_log(&self) -> PathBuf {
        self.home.join("ferrite.log")
    }

    pub fn dump_file(&self) -> PathBuf {
        self.home.join("dump.ferrite")
    }

    pub fn dump_backup(&self) -> PathBuf {
        self.home.join("dump.ferrite.bak")
    }

    pub fn config_file(&self) -> PathBuf {
        self.home.join("config")
    }

    pub fn web_token_file(&self) -> PathBuf {
        self.home.join("web.token")
    }

    pub fn web_url_file(&self) -> PathBuf {
        self.home.join("web.url")
    }

    /// Marker written when first-run setup is finished or skipped.
    pub fn setup_file(&self) -> PathBuf {
        self.home.join("setup.done")
    }

    /// Lock held while a setup run is active.
    pub fn setup_lock_file(&self) -> PathBuf {
        self.home.join("setup.lock")
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.home.join("logs")
    }

    pub fn pids_dir(&self) -> PathBuf {
        self.home.join("pids")
    }

    pub fn modules_dir(&self) -> PathBuf {
        self.home.join("modules")
    }

    pub fn pid_path(&self, name: &str, id: i64) -> PathBuf {
        self.pids_dir()
            .join(format!("{}-{}.pid", crate::util::sanitize_name(name), id))
    }

    /// Default log paths for an app. `instance` selects a per-instance name for
    /// non-merged cluster logs.
    pub fn log_paths(&self, name: &str, instance: Option<usize>) -> (PathBuf, PathBuf) {
        let base = crate::util::sanitize_name(name);
        let suffix = match instance {
            Some(i) => format!("-{i}"),
            None => String::new(),
        };
        (
            self.logs_dir().join(format!("{base}{suffix}-out.log")),
            self.logs_dir().join(format!("{base}{suffix}-error.log")),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_override_is_honoured() {
        let home = env::temp_dir().join("ferrite-paths-test");
        let paths = Paths::at(&home);
        assert_eq!(paths.home(), home.as_path());
        assert_eq!(paths.dump_file(), home.join("dump.ferrite"));
        assert_eq!(paths.logs_dir(), home.join("logs"));
    }

    #[test]
    fn pid_names_are_sanitized() {
        let paths = Paths::at("/tmp/x");
        let p = paths.pid_path("my/app name", 3);
        assert_eq!(
            p.file_name().unwrap().to_string_lossy(),
            "my-app-name-3.pid"
        );
    }

    #[test]
    fn sockets_are_short_enough() {
        let paths = Paths::at("/tmp/ferrite-home-test");
        let sock = paths.rpc_socket();
        assert!(
            sock.as_os_str().len() < 104,
            "socket path too long: {sock:?}"
        );
    }
}
