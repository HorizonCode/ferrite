//! The checks behind `fe doctor` and the dashboard's check panel.
//!
//! These need no live daemon: the home directory, the log files, the saved
//! apps, the interpreters on PATH, the container engine and the temp folder.

use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::paths::Paths;
use crate::util::format_bytes;

/// A probe must not hang on a broken binary or a stuck socket.
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// How a check ended. Only a failure changes the exit code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Ok,
    Warn,
    Fail,
}

impl Level {
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Ok => "ok",
            Level::Warn => "warn",
            Level::Fail => "fail",
        }
    }
}

/// One line of the report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    pub level: Level,
    pub name: String,
    pub text: String,
}

impl Check {
    pub fn new(level: Level, name: &str, text: impl Into<String>) -> Check {
        Check {
            level,
            name: name.to_string(),
            text: text.into(),
        }
    }
}

/// Every check that needs no daemon, in the order `fe doctor` prints them.
pub async fn run(paths: &Paths) -> Vec<Check> {
    let mut checks = Vec::new();

    match home_check(paths) {
        Ok(text) => checks.push(Check::new(Level::Ok, "home", text)),
        Err(error) => checks.push(Check::new(Level::Fail, "home", error)),
    }

    checks.push(logs_check(paths));

    match dump_check(paths) {
        Ok(None) => checks.push(Check::new(
            Level::Warn,
            "saved apps",
            "no dump; run `fe save` to keep the list across a reboot",
        )),
        Ok(Some(count)) => checks.push(Check::new(
            Level::Ok,
            "saved apps",
            format!(
                "{count} app{} in {}",
                if count == 1 { "" } else { "s" },
                paths.dump_file().display()
            ),
        )),
        Err(error) => checks.push(Check::new(Level::Fail, "saved apps", error)),
    }

    let interpreters = interpreter_line().await;
    let level = if interpreters.found == 0 {
        Level::Warn
    } else {
        Level::Ok
    };
    checks.push(Check::new(level, "interpreters", interpreters.text));

    match engine_line().await {
        Some(text) => checks.push(Check::new(Level::Ok, "containers", text)),
        None => checks.push(Check::new(
            Level::Warn,
            "containers",
            "no docker, podman or nerdctl on PATH; container apps cannot start",
        )),
    }

    match temp_check() {
        Ok(text) => checks.push(Check::new(Level::Ok, "temp", text)),
        Err(error) => checks.push(Check::new(Level::Fail, "temp", error)),
    }

    checks
}

/// The web token must be private to the user. None when the daemon did not
/// write one yet.
#[cfg(unix)]
pub fn token_check(paths: &Paths) -> Option<Check> {
    use std::os::unix::fs::PermissionsExt;
    let path = paths.web_token_file();
    let meta = std::fs::metadata(&path).ok()?;
    let mode = meta.permissions().mode() & 0o777;
    let text = format!("{} (mode {mode:03o})", path.display());
    if mode == 0o600 {
        Some(Check::new(
            Level::Ok,
            "web token",
            format!("{text}, private"),
        ))
    } else {
        Some(Check::new(
            Level::Fail,
            "web token",
            format!("{text}; run `chmod 600 {}`", path.display()),
        ))
    }
}

#[cfg(not(unix))]
pub fn token_check(paths: &Paths) -> Option<Check> {
    let path = paths.web_token_file();
    path.exists()
        .then(|| Check::new(Level::Ok, "web token", path.display().to_string()))
}

fn logs_check(paths: &Paths) -> Check {
    let logs = log_stats(&paths.logs_dir());
    if logs.files == 0 {
        return Check::new(
            Level::Warn,
            "logs",
            format!("no log files in {}", paths.logs_dir().display()),
        );
    }
    let largest = match &logs.largest {
        Some((name, size)) => format!(", largest {name} {}", format_bytes(*size)),
        None => String::new(),
    };
    Check::new(
        Level::Ok,
        "logs",
        format!(
            "{} file{}, {}{largest}",
            logs.files,
            if logs.files == 1 { "" } else { "s" },
            format_bytes(logs.total)
        ),
    )
}

/// Create the home directory when missing and prove it takes a write.
fn home_check(paths: &Paths) -> Result<String, String> {
    paths
        .ensure()
        .map_err(|error| format!("cannot create {}: {error}", paths.home().display()))?;
    let probe = paths.home().join(".doctor-probe");
    std::fs::write(&probe, b"ok").map_err(|error| format!("not writable: {error}"))?;
    let _ = std::fs::remove_file(&probe);
    Ok(format!("{} (writable)", paths.home().display()))
}

#[derive(Debug, Default, PartialEq)]
struct LogStats {
    files: usize,
    total: u64,
    largest: Option<(String, u64)>,
}

/// Sum the app log files without reading them.
fn log_stats(dir: &Path) -> LogStats {
    let mut stats = LogStats::default();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return stats;
    };
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let size = meta.len();
        stats.files += 1;
        stats.total += size;
        let name = entry.file_name().to_string_lossy().to_string();
        let bigger = stats
            .largest
            .as_ref()
            .map(|(_, s)| size > *s)
            .unwrap_or(true);
        if bigger {
            stats.largest = Some((name, size));
        }
    }
    stats
}

/// Number of apps in the saved dump, or None when no dump exists.
fn dump_check(paths: &Paths) -> Result<Option<usize>, String> {
    let path = paths.dump_file();
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Ok(None);
    };
    count_apps(&text).map(Some)
}

fn count_apps(text: &str) -> Result<usize, String> {
    let value: serde_json::Value = serde_json::from_str(text)
        .map_err(|error| format!("{} is not valid JSON: {error}", "dump"))?;
    Ok(value
        .get("apps")
        .and_then(|apps| apps.as_array())
        .map(Vec::len)
        .unwrap_or(0))
}

struct Interpreters {
    text: String,
    found: usize,
}

/// Report node, bun and python3 with the first line of `--version`.
async fn interpreter_line() -> Interpreters {
    let mut parts = Vec::new();
    let mut found = 0;
    for bin in ["node", "bun", "python3"] {
        match version_of(bin).await {
            Some(version) => {
                found += 1;
                parts.push(format!("{bin} {version}"));
            }
            None => parts.push(format!("{bin} missing")),
        }
    }
    Interpreters {
        text: parts.join(", "),
        found,
    }
}

/// The first container engine on PATH, with its version.
async fn engine_line() -> Option<String> {
    for engine in ["docker", "podman", "nerdctl"] {
        if let Some(version) = version_of(engine).await {
            return Some(format!("{engine} {version}"));
        }
    }
    None
}

fn temp_check() -> Result<String, String> {
    let dir = std::env::temp_dir();
    let probe = dir.join(format!(".ferrite-doctor-{}", std::process::id()));
    std::fs::write(&probe, b"ok").map_err(|error| format!("{}: {error}", dir.display()))?;
    let _ = std::fs::remove_file(&probe);
    Ok(format!("{} (writable)", dir.display()))
}

/// The first line of `<bin> --version`, or None when the binary is missing,
/// fails or takes too long.
async fn version_of(bin: &str) -> Option<String> {
    let mut command = tokio::process::Command::new(bin);
    command.arg("--version").kill_on_drop(true);
    let output = tokio::time::timeout(PROBE_TIMEOUT, command.output())
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let mut text = String::from_utf8_lossy(&output.stdout).to_string();
    if text.trim().is_empty() {
        text = String::from_utf8_lossy(&output.stderr).to_string();
    }
    text.lines()
        .next()
        .map(|line| line.trim().to_string())
        .filter(|line| !line.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ferrite-doctor-{tag}-{}-{}",
            std::process::id(),
            crate::util::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn log_stats_sum_files_and_pick_the_largest() {
        let dir = temp_dir("logs");
        std::fs::write(dir.join("a.log"), b"abc").unwrap();
        std::fs::write(dir.join("b.log"), b"12345").unwrap();
        let stats = log_stats(&dir);
        assert_eq!(stats.files, 2);
        assert_eq!(stats.total, 8);
        assert_eq!(stats.largest, Some(("b.log".to_string(), 5)));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn log_stats_of_a_missing_dir_is_empty() {
        let dir = temp_dir("empty").join("gone");
        let stats = log_stats(&dir);
        assert_eq!(stats, LogStats::default());
    }

    #[test]
    fn count_apps_reads_the_dump_shape() {
        assert_eq!(count_apps(r#"{"version":1,"apps":[{},{}]}"#).unwrap(), 2);
        assert_eq!(count_apps(r#"{"version":1}"#).unwrap(), 0);
        assert!(count_apps("not json").is_err());
    }

    #[test]
    fn home_check_creates_and_writes() {
        let dir = temp_dir("home");
        let home = dir.join("ferrite-home");
        let paths = Paths::at(&home);
        let text = home_check(&paths).unwrap();
        assert!(text.contains("writable"), "{text}");
        assert!(home.join("logs").is_dir());
        assert!(!home.join(".doctor-probe").exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn dump_check_reports_missing_then_counts() {
        let dir = temp_dir("dump");
        let paths = Paths::at(&dir);
        assert_eq!(dump_check(&paths).unwrap(), None);
        std::fs::write(
            paths.dump_file(),
            r#"{"version":1,"saved_at":0,"apps":[{"module":false,"opts":{}}]}"#,
        )
        .unwrap();
        assert_eq!(dump_check(&paths).unwrap(), Some(1));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn missing_binary_has_no_version() {
        assert!(version_of("ferrite-doctor-no-such-binary").await.is_none());
    }

    #[tokio::test]
    async fn a_run_reports_the_platform_checks() {
        let dir = temp_dir("run");
        let paths = Paths::at(dir.join("home"));
        let checks = run(&paths).await;
        let names: Vec<&str> = checks.iter().map(|check| check.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "home",
                "logs",
                "saved apps",
                "interpreters",
                "containers",
                "temp"
            ]
        );
        assert_eq!(checks[0].level, Level::Ok);
        assert_eq!(checks[2].level, Level::Warn, "no dump yet");
        std::fs::remove_dir_all(&dir).ok();
    }
}
