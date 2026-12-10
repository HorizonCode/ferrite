//! First-run setup: find apps that can be migrated and remember that the
//! welcome flow has run.
//!
//! The marker is a small file in the Ferrite home. It is written when the user
//! finishes or skips setup, so the questions are asked only once.

use std::io;
#[allow(unused_imports)]
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::paths::Paths;

/// Container engines tried, in order, when setup looks for containers.
pub const ENGINES: [&str; 3] = ["docker", "podman", "nerdctl"];

/// How long a detection command may run before it is stopped.
const PROBE_TIMEOUT: Duration = Duration::from_secs(2);

/// What first-run setup found on this machine.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Status {
    /// True until setup is finished or skipped.
    pub first_run: bool,
    /// A PM2 dump or a live PM2 install was found.
    pub pm2: bool,
    /// The PM2 home that was found.
    pub pm2_home: Option<String>,
    /// At least one running container was found.
    pub containers: bool,
    /// The engine that holds the containers.
    pub engine: Option<String>,
    /// Full path of the engine binary.
    pub engine_path: Option<String>,
    /// True when the engine answers `info`.
    pub engine_running: bool,
    /// Problems the user should know before migrating.
    pub warnings: Vec<String>,
}

/// True when setup was finished or skipped.
pub fn is_done(paths: &Paths) -> bool {
    paths.setup_file().is_file()
}

/// Remember that setup was finished or skipped.
pub fn mark_done(paths: &Paths) -> io::Result<()> {
    paths.ensure()?;
    std::fs::write(paths.setup_file(), "done\n")
}

/// Remove the marker so the next command asks again.
pub fn reset(paths: &Paths) -> io::Result<()> {
    match std::fs::remove_file(paths.setup_file()) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// Read the marker and look for PM2 and container apps.
pub fn status(paths: &Paths) -> Status {
    let (pm2, pm2_home) = detect_pm2();
    let (containers, engine, engine_path, engine_running, warnings) = detect_containers();
    Status {
        first_run: !is_done(paths),
        pm2,
        pm2_home,
        containers,
        engine,
        engine_path,
        engine_running,
        warnings,
    }
}

/// `$PM2_HOME`, or `~/.pm2`.
pub fn pm2_home() -> PathBuf {
    if let Some(home) = std::env::var_os("PM2_HOME").filter(|value| !value.is_empty()) {
        return PathBuf::from(home);
    }
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join(".pm2")
}

/// True when PM2 has a pid file whose process still exists.
pub fn pm2_live() -> bool {
    let Ok(text) = std::fs::read_to_string(pm2_home().join("pm2.pid")) else {
        return false;
    };
    let Ok(pid) = text.trim().parse::<i32>() else {
        return false;
    };
    pid_is_live(pid)
}

#[cfg(unix)]
fn pid_is_live(pid: i32) -> bool {
    if pid <= 0 {
        return false;
    }
    let rc = unsafe { libc::kill(pid, 0) };
    rc == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

#[cfg(not(unix))]
fn pid_is_live(pid: i32) -> bool {
    pid > 0
}

fn which(binary: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path)
            .map(|dir| dir.join(binary))
            .find(|candidate| candidate.is_file())
    })
}

/// Run a command with a short timeout. Detection must never hang a command.
fn output_with_timeout(command: &mut Command, timeout: Duration) -> Option<Output> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return child.wait_with_output().ok(),
            Ok(None) => {}
            Err(_) => return None,
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn detect_pm2() -> (bool, Option<String>) {
    let home = pm2_home();
    let dump = home.join("dump.pm2").is_file();
    let live = pm2_live() && which("pm2").is_some();
    let found = dump || live;
    (
        found,
        if found {
            Some(home.to_string_lossy().to_string())
        } else {
            None
        },
    )
}

fn detect_containers() -> (bool, Option<String>, Option<String>, bool, Vec<String>) {
    let mut warnings = Vec::new();
    let mut installed: Option<(String, String)> = None;
    for engine in ENGINES {
        let Some(path) = which(engine) else {
            continue;
        };
        let path_text = path.to_string_lossy().to_string();
        if installed.is_none() {
            installed = Some((engine.to_string(), path_text.clone()));
        }
        let running = output_with_timeout(Command::new(&path).arg("info"), PROBE_TIMEOUT)
            .map(|output| output.status.success())
            .unwrap_or(false);
        if !running {
            warnings.push(format!("{engine} is installed but not running"));
            continue;
        }
        let containers = output_with_timeout(
            Command::new(&path).args(["ps", "-q", "--no-trunc"]),
            PROBE_TIMEOUT,
        )
        .map(|output| {
            output.status.success() && !String::from_utf8_lossy(&output.stdout).trim().is_empty()
        })
        .unwrap_or(false);
        if engine == "docker" {
            warnings.extend(docker_socket_warnings());
        }
        return (
            containers,
            Some(engine.to_string()),
            Some(path_text),
            true,
            warnings,
        );
    }
    match installed {
        Some((engine, path)) => (false, Some(engine), Some(path), false, warnings),
        None => (false, None, None, false, warnings),
    }
}

/// Warn when the Docker socket belongs to another user. On Linux this is the
/// common reason a container command fails with a permission error.
#[cfg(unix)]
fn docker_socket_warnings() -> Vec<String> {
    use std::os::unix::fs::MetadataExt;

    let path = Path::new("/var/run/docker.sock");
    let Ok(metadata) = std::fs::metadata(path) else {
        return Vec::new();
    };
    let uid = unsafe { libc::getuid() };
    if metadata.uid() != uid && uid != 0 {
        return vec![format!(
            "{} is owned by uid {}; run Ferrite as that user or join the docker group",
            path.display(),
            metadata.uid()
        )];
    }
    Vec::new()
}

#[cfg(not(unix))]
fn docker_socket_warnings() -> Vec<String> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_paths(tag: &str) -> Paths {
        let dir = std::env::temp_dir().join(format!(
            "ferrite-setup-{}-{}-{}",
            std::process::id(),
            tag,
            crate::util::now_ms()
        ));
        Paths::at(dir)
    }

    #[test]
    fn marker_starts_unset_and_can_be_reset() {
        let paths = temp_paths("marker");
        assert!(!is_done(&paths));
        mark_done(&paths).unwrap();
        assert!(is_done(&paths));
        reset(&paths).unwrap();
        assert!(!is_done(&paths));
        reset(&paths).unwrap();
        std::fs::remove_dir_all(paths.home()).ok();
    }

    #[cfg(unix)]
    #[test]
    fn a_live_pid_is_detected() {
        assert!(pid_is_live(std::process::id() as i32));
        assert!(!pid_is_live(999_999_999));
        assert!(!pid_is_live(0));
    }

    #[test]
    fn status_reports_the_marker() {
        let paths = temp_paths("status");
        assert!(status(&paths).first_run);
        mark_done(&paths).unwrap();
        assert!(!status(&paths).first_run);
        std::fs::remove_dir_all(paths.home()).ok();
    }
}
