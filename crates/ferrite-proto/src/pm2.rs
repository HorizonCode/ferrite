//! Import the process list written by `pm2 save` (`dump.pm2`).
//!
//! PM2 stores one JSON object per saved process with its resolved runtime
//! settings (`pm_exec_path`, `pm_cwd`, `exec_interpreter`, ...). Cluster apps
//! are saved once per worker, so entries with the same name and namespace are
//! merged back into one app here, with their per-instance log paths preserved.
//! PM2 modules (`pmx_module`, `axm_options.isModule`, or `pm2-logrotate`) are
//! reported separately instead of being started as ordinary apps.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};
use serde_json::{Map, Value};

use crate::config::StartOptions;

/// Keys copied verbatim when the PM2 entry has them.
const COPIED_KEYS: &[&str] = &[
    "name",
    "args",
    "exec_mode",
    "autorestart",
    "max_restarts",
    "min_uptime",
    "restart_delay",
    "exp_backoff_restart_delay",
    "stop_exit_codes",
    "cron_restart",
    "autostart",
    "kill_timeout",
    "treekill",
    "wait_ready",
    "listen_timeout",
    "shutdown_with_message",
    "watch",
    "ignore_watch",
    "watch_delay",
    "merge_logs",
    "log_date_format",
    "time",
    "log_type",
    "disable_logs",
    "combine_logs",
    "filter_env",
    "instance_var",
    "source_map_support",
    "vizion",
    "user",
    "uid",
    "gid",
    "namespace",
];

/// Variables PM2 injects at runtime; they are not part of the app's config.
const PM2_ENV_KEYS: &[&str] = &[
    "PM2_HOME",
    "PM2_USAGE",
    "pm_id",
    "pm_uptime",
    "unique_id",
    "NODE_APP_INSTANCE",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogKind {
    Out,
    Err,
}

#[derive(Clone, Debug)]
pub struct LogFile {
    pub path: PathBuf,
    pub kind: LogKind,
    /// Zero-based instance index, when the file belongs to a cluster instance.
    pub instance: Option<usize>,
}

/// A PM2 module that cannot be imported as an ordinary Ferrite app.
#[derive(Clone, Debug)]
pub struct ModuleInfo {
    pub name: String,
    pub version: Option<String>,
    pub logrotate: bool,
}

/// One app parsed from the dump, with the PM2 log files that belong to it.
#[derive(Clone, Debug)]
pub struct ImportedApp {
    pub options: StartOptions,
    pub logs: Vec<LogFile>,
}

/// Parsed dump: importable apps, detected modules, and non-fatal warnings.
#[derive(Clone, Debug, Default)]
pub struct Dump {
    pub apps: Vec<ImportedApp>,
    pub modules: Vec<ModuleInfo>,
    pub warnings: Vec<String>,
}

struct RawEntry {
    options: StartOptions,
    logs: Vec<LogFile>,
    warnings: Vec<String>,
    instance: Option<usize>,
    declared_instances: Option<i64>,
}

/// `$PM2_HOME/dump.pm2`, or `~/.pm2/dump.pm2`.
pub fn default_dump_path() -> PathBuf {
    if let Some(home) = std::env::var_os("PM2_HOME").filter(|value| !value.is_empty()) {
        return PathBuf::from(home).join("dump.pm2");
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    home.join(".pm2").join("dump.pm2")
}

/// Read every process saved by `pm2 save`. Modules are omitted.
pub fn load(path: &Path) -> Result<Vec<StartOptions>> {
    Ok(load_dump(path)?
        .apps
        .into_iter()
        .map(|app| app.options)
        .collect())
}

/// Read the dump with modules, warnings and per-instance log sources.
pub fn load_dump(path: &Path) -> Result<Dump> {
    let entries = read_entries(path)?;
    let mut dump = Dump::default();
    let mut groups: Vec<((String, String), Vec<RawEntry>)> = Vec::new();

    for (index, value) in entries.into_iter().enumerate() {
        let Value::Object(entry) = value else {
            return Err(anyhow!(
                "invalid process #{index} in {}: expected a JSON object",
                path.display()
            ));
        };
        if let Some(module) = module_from_raw(&entry) {
            dump.modules.push(module);
            continue;
        }
        let raw = parse_entry(Value::Object(entry))
            .with_context(|| format!("invalid process #{index} in {}", path.display()))?;
        for warning in &raw.warnings {
            dump.warnings
                .push(format!("{}: {warning}", raw.options.app_name()));
        }
        let key = (raw.options.namespace.clone(), raw.options.app_name());
        if let Some((_, group)) = groups.iter_mut().find(|(existing, _)| *existing == key) {
            group.push(raw);
        } else {
            groups.push((key, vec![raw]));
        }
    }

    for (_, entries) in groups {
        dump.apps.push(merge_entries(entries, &mut dump.warnings)?);
    }
    Ok(dump)
}

fn read_entries(path: &Path) -> Result<Vec<Value>> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("cannot read PM2 dump {}", path.display()))?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|error| anyhow!("invalid PM2 dump {}: {error}", path.display()))?;
    match value {
        Value::Array(entries) => Ok(entries),
        Value::Object(mut map) => match map.remove("apps") {
            Some(Value::Array(entries)) => Ok(entries),
            _ => Err(anyhow!(
                "{} is not a PM2 dump (expected a JSON array of processes)",
                path.display()
            )),
        },
        _ => Err(anyhow!(
            "{} is not a PM2 dump (expected a JSON array of processes)",
            path.display()
        )),
    }
}

fn parse_entry(value: Value) -> Result<RawEntry> {
    let Value::Object(entry) = value else {
        return Err(anyhow!("expected a JSON object"));
    };
    let declared_instances = entry.get("instances").and_then(parse_instance_count);
    let instance = entry_instance(&entry);
    let mut options = convert(Value::Object(entry.clone()))?;
    let warnings = options.normalize();
    let logs = entry_logs(&entry, &options);
    Ok(RawEntry {
        options,
        logs,
        warnings,
        instance,
        declared_instances,
    })
}

fn merge_entries(mut entries: Vec<RawEntry>, warnings: &mut Vec<String>) -> Result<ImportedApp> {
    // PM2 appends cluster workers in pm_id order. Use NODE_APP_INSTANCE when
    // present, otherwise keep dump order.
    entries.sort_by_key(|entry| {
        (
            entry.instance.unwrap_or(usize::MAX),
            entry.declared_instances.unwrap_or(1),
        )
    });
    let first = entries
        .first()
        .ok_or_else(|| anyhow!("cannot merge an empty process group"))?;
    let name = first.options.app_name();
    let mut options = first.options.clone();
    let declared = first.declared_instances;
    let duplicate = entries.len() > 1;

    if entries
        .iter()
        .any(|entry| entry.options.exec_mode.is_cluster())
    {
        options.exec_mode = crate::config::ExecMode::Cluster;
    }

    if duplicate {
        if options.exec_mode.is_cluster() {
            options.instances = entries.len() as i64;
        } else {
            warnings.push(format!(
                "`{name}` appears {} times in the dump; importing one fork process",
                entries.len()
            ));
            options.instances = 1;
        }
    } else if let Some(instances) = declared {
        options.instances = if instances < 0 { 0 } else { instances };
    }

    if entries
        .iter()
        .any(|entry| entry.options.script != options.script)
    {
        warnings.push(format!(
            "`{name}` has different scripts across its dump entries; using `{}`",
            options.script
        ));
    }

    let cluster = options.exec_mode.is_cluster();
    let mut logs = Vec::new();
    for (ordinal, entry) in entries.into_iter().enumerate() {
        for mut log in entry.logs {
            log.instance = Some(if cluster { ordinal } else { 0 });
            logs.push(log);
        }
    }

    Ok(ImportedApp { options, logs })
}

fn module_from_raw(entry: &Map<String, Value>) -> Option<ModuleInfo> {
    let script = entry
        .get("pm_exec_path")
        .or_else(|| entry.get("script"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let name = entry
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| !name.trim().is_empty())
        .map(str::to_string)
        .or_else(|| {
            Path::new(script)
                .file_stem()
                .and_then(|stem| stem.to_str())
                .map(str::to_string)
        })
        .unwrap_or_else(|| "unnamed-module".to_string());

    let marked = truthy(entry.get("pmx_module"))
        || truthy(entry.get("pm2_module"))
        || truthy(entry.get("module"))
        || entry
            .get("axm_options")
            .and_then(Value::as_object)
            .and_then(|options| options.get("isModule"))
            .is_some_and(|value| truthy(Some(value)));
    let logrotate = name.eq_ignore_ascii_case("pm2-logrotate") || script.contains("pm2-logrotate");

    if !marked && !logrotate {
        return None;
    }
    Some(ModuleInfo {
        name,
        version: entry
            .get("version")
            .and_then(Value::as_str)
            .map(str::to_string),
        logrotate,
    })
}

fn truthy(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(value)) => *value,
        Some(Value::Number(value)) => value.as_i64().is_some_and(|n| n != 0),
        Some(Value::String(value)) => !matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "" | "0" | "false" | "no"
        ),
        Some(Value::Array(value)) => !value.is_empty(),
        Some(Value::Object(value)) => !value.is_empty(),
        Some(Value::Null) | None => false,
    }
}

fn parse_instance_count(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64(),
        Value::String(text) if text.eq_ignore_ascii_case("max") => Some(0),
        Value::String(text) => text.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn entry_instance(entry: &Map<String, Value>) -> Option<usize> {
    let instance_var = entry
        .get("instance_var")
        .and_then(Value::as_str)
        .unwrap_or("NODE_APP_INSTANCE");
    let env = entry.get("env").and_then(Value::as_object);

    value_usize(entry.get(instance_var))
        .or_else(|| value_usize(entry.get("NODE_APP_INSTANCE")))
        .or_else(|| env.and_then(|env| value_usize(env.get(instance_var))))
        .or_else(|| env.and_then(|env| value_usize(env.get("NODE_APP_INSTANCE"))))
        .or_else(|| value_usize(entry.get("pm_id")))
        .or_else(|| log_path_instance(entry.get("pm_out_log_path")))
        .or_else(|| log_path_instance(entry.get("pm_err_log_path")))
}

fn value_usize(value: Option<&Value>) -> Option<usize> {
    match value? {
        Value::Number(number) => number.as_u64().map(|value| value as usize),
        Value::String(text) => text.trim().parse::<usize>().ok(),
        _ => None,
    }
}

fn log_path_instance(value: Option<&Value>) -> Option<usize> {
    let path = Path::new(value?.as_str()?);
    let stem = path.file_stem()?.to_str()?;
    stem.rsplit_once('-')?.1.parse::<usize>().ok()
}

fn entry_logs(entry: &Map<String, Value>, options: &StartOptions) -> Vec<LogFile> {
    let cwd = options.cwd.clone().unwrap_or_default();
    let mut logs = Vec::new();
    for (kind, key) in [
        (LogKind::Out, "pm_out_log_path"),
        (LogKind::Err, "pm_err_log_path"),
    ] {
        let Some(value) = entry.get(key).and_then(Value::as_str) else {
            continue;
        };
        let value = value.trim();
        if value.is_empty() || value == "NULL" || value == "/dev/null" {
            continue;
        }
        logs.push(LogFile {
            path: crate::util::resolve_path(Path::new(&cwd), value),
            kind,
            instance: None,
        });
    }
    logs
}

fn normalize_exec_mode(mode: &str) -> Option<&'static str> {
    let mode = mode.trim().to_ascii_lowercase();
    if mode.starts_with("cluster") {
        Some("cluster")
    } else if mode.starts_with("fork") {
        Some("fork")
    } else {
        None
    }
}

/// Log files PM2 saved for `name` in `<pm2_home>/logs`, oldest name first.
pub fn log_files(pm2_home: &Path, name: &str) -> Vec<LogFile> {
    let dir = pm2_home.join("logs");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut prefixes = vec![name.to_string()];
    let sanitized = crate::util::sanitize_name(name);
    if sanitized != name {
        prefixes.push(sanitized);
    }

    let mut found: Vec<LogFile> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        for prefix in &prefixes {
            for (kind, tag) in [(LogKind::Out, "out"), (LogKind::Err, "error")] {
                if file_name == format!("{prefix}-{tag}.log") {
                    found.push(LogFile {
                        path: path.clone(),
                        kind,
                        instance: None,
                    });
                    continue;
                }
                let numbered = format!("{prefix}-{tag}-");
                if let Some(rest) = file_name.strip_prefix(&numbered) {
                    if let Some(index) = rest
                        .strip_suffix(".log")
                        .and_then(|n| n.parse::<usize>().ok())
                    {
                        found.push(LogFile {
                            path: path.clone(),
                            kind,
                            instance: Some(index),
                        });
                    }
                }
            }
        }
    }

    // PM2 numbers per-instance logs with the global pm_id. When those ids are
    // not 0..n-1 (the app was started after others), map them onto instance
    // ordinals instead of leaving gaps.
    for kind in [LogKind::Out, LogKind::Err] {
        let mut suffixes: Vec<usize> = found
            .iter()
            .filter(|file| file.kind == kind)
            .filter_map(|file| file.instance)
            .collect();
        suffixes.sort_unstable();
        suffixes.dedup();
        let contiguous = suffixes
            .iter()
            .enumerate()
            .all(|(ordinal, suffix)| *suffix == ordinal);
        if !contiguous {
            let ordinals: BTreeMap<usize, usize> = suffixes
                .iter()
                .enumerate()
                .map(|(ordinal, suffix)| (*suffix, ordinal))
                .collect();
            for file in &mut found {
                if file.kind == kind {
                    if let Some(suffix) = file.instance {
                        file.instance = ordinals.get(&suffix).copied();
                    }
                }
            }
        }
    }

    found.sort_by(|a, b| {
        let kind = |file: &LogFile| u8::from(matches!(file.kind, LogKind::Err));
        kind(a)
            .cmp(&kind(b))
            .then(
                (a.instance.is_some(), a.instance.unwrap_or(0))
                    .cmp(&(b.instance.is_some(), b.instance.unwrap_or(0))),
            )
            .then_with(|| a.path.cmp(&b.path))
    });
    found.dedup_by(|a, b| a.path == b.path);
    found
}

/// Combine log files named in the dump with legacy files found in PM2's log
/// directory. Explicit dump paths win on duplicates.
pub fn collect_logs(pm2_home: Option<&Path>, name: &str, explicit: &[LogFile]) -> Vec<LogFile> {
    let mut files = explicit.to_vec();
    if let Some(home) = pm2_home {
        for file in log_files(home, name) {
            if !files.iter().any(|existing| existing.path == file.path) {
                files.push(file);
            }
        }
    }
    files.sort_by(|a, b| {
        let kind = |file: &LogFile| u8::from(matches!(file.kind, LogKind::Err));
        kind(a)
            .cmp(&kind(b))
            .then(
                (a.instance.is_some(), a.instance.unwrap_or(0))
                    .cmp(&(b.instance.is_some(), b.instance.unwrap_or(0))),
            )
            .then_with(|| a.path.cmp(&b.path))
    });
    files
}

/// Append PM2's saved logs for `name` to one Ferrite log pair.
pub fn append_logs(
    pm2_home: &Path,
    name: &str,
    out_target: &Path,
    err_target: &Path,
) -> io::Result<u64> {
    append_sources(
        &log_files(pm2_home, name),
        &[out_target.to_path_buf()],
        &[err_target.to_path_buf()],
    )
}

/// Append each source log to its mapped Ferrite target. A single target
/// receives every file (merged logs); otherwise numbered instances map to the
/// matching target, with extra files appended to the last target.
pub fn append_sources(
    sources: &[LogFile],
    out_targets: &[PathBuf],
    err_targets: &[PathBuf],
) -> io::Result<u64> {
    if out_targets.is_empty() || err_targets.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "at least one log target is required",
        ));
    }
    let mut copied = 0u64;
    for file in sources {
        let targets = match file.kind {
            LogKind::Out => out_targets,
            LogKind::Err => err_targets,
        };
        let target = if targets.len() == 1 {
            &targets[0]
        } else {
            &targets[file.instance.unwrap_or(0).min(targets.len() - 1)]
        };
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut source = match std::fs::File::open(&file.path) {
            Ok(source) => source,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        let mut destination = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(target)?;
        copied += io::copy(&mut source, &mut destination)?;
    }
    Ok(copied)
}

fn convert(entry: Value) -> Result<StartOptions> {
    let Value::Object(entry) = entry else {
        return Err(anyhow!("expected a JSON object"));
    };

    let script = entry
        .get("pm_exec_path")
        .and_then(Value::as_str)
        .or_else(|| entry.get("script").and_then(Value::as_str))
        .map(str::trim)
        .filter(|script| !script.is_empty())
        .ok_or_else(|| anyhow!("entry has no `pm_exec_path` (is this a PM2 dump?)"))?
        .to_string();

    let mut app = Map::new();
    app.insert("script".into(), Value::String(script));

    if let Some(cwd) = entry
        .get("pm_cwd")
        .and_then(Value::as_str)
        .filter(|cwd| !cwd.trim().is_empty())
    {
        app.insert("cwd".into(), Value::String(cwd.to_string()));
    }

    for key in COPIED_KEYS {
        let Some(value) = entry.get(*key) else {
            continue;
        };
        if value.is_null() {
            continue;
        }
        if value.as_str().is_some_and(str::is_empty) {
            continue;
        }
        app.insert((*key).to_string(), value.clone());
    }

    if let Some(mode) = app
        .get("exec_mode")
        .and_then(Value::as_str)
        .and_then(normalize_exec_mode)
    {
        app.insert("exec_mode".into(), Value::String(mode.to_string()));
    }

    if let Some(value) = entry.get("instances") {
        let instances = parse_instance_count(value).unwrap_or(1);
        // PM2 uses -1 (or any negative) for "one per CPU"; Ferrite uses 0.
        let instances = if instances < 0 { 0 } else { instances };
        app.insert("instances".into(), Value::from(instances));
    }

    if let Some(interpreter) = entry.get("exec_interpreter").and_then(Value::as_str) {
        let interpreter = interpreter.trim();
        // `node` is detected from the script extension, so leave it unset.
        if !interpreter.is_empty()
            && !interpreter.eq_ignore_ascii_case("node")
            && !interpreter.eq_ignore_ascii_case("nodejs")
        {
            app.insert("interpreter".into(), Value::String(interpreter.to_string()));
        }
    }

    if let Some(value) = entry.get("node_args") {
        app.insert("interpreter_args".into(), value.clone());
    }

    if let Some(value) = entry.get("max_memory_restart") {
        match value {
            // PM2 stores the parsed limit in bytes.
            Value::Number(number) => {
                if let Some(bytes) = number.as_u64().filter(|bytes| *bytes > 0) {
                    app.insert(
                        "max_memory_restart".into(),
                        Value::String(format!("{bytes}b")),
                    );
                }
            }
            Value::String(text) if !text.trim().is_empty() => {
                app.insert("max_memory_restart".into(), Value::String(text.clone()));
            }
            _ => {}
        }
    }

    if let Some(value) = entry
        .get("windowsHide")
        .or_else(|| entry.get("windows_hide"))
    {
        app.insert("windows_hide".into(), value.clone());
    }

    if let Some(Value::Object(env)) = entry.get("env") {
        let instance_var = entry.get("instance_var").and_then(Value::as_str);
        let mut filtered = Map::new();
        for (key, value) in env {
            if PM2_ENV_KEYS.contains(&key.as_str()) || instance_var == Some(key.as_str()) {
                continue;
            }
            filtered.insert(key.clone(), value.clone());
        }
        app.insert("env".into(), Value::Object(filtered));
    }

    let opts: StartOptions = serde_json::from_value(Value::Object(app))
        .map_err(|error| anyhow!("cannot convert PM2 entry: {error}"))?;
    Ok(opts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn converts_a_pm2_dump() {
        let dir = std::env::temp_dir().join(format!(
            "ferrite-pm2-{}-{}",
            std::process::id(),
            crate::util::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("dump.pm2");
        let dump = json!([
            {
                "name": "api",
                "pm_exec_path": "/srv/app/server.js",
                "pm_cwd": "/srv/app",
                "exec_interpreter": "node",
                "exec_mode": "cluster",
                "instances": 2,
                "args": ["--port", "3000"],
                "node_args": ["--max-old-space-size=512"],
                "max_memory_restart": 314_572_800,
                "min_uptime": 2000,
                "restart_delay": 100,
                "kill_timeout": 5000,
                "listen_timeout": 4000,
                "namespace": "prod",
                "cron_restart": "",
                "env": {
                    "NODE_ENV": "production",
                    "PORT": 3000,
                    "PM2_HOME": "/home/u/.pm2",
                    "pm_id": 0,
                    "NODE_APP_INSTANCE": 0
                },
                "out_file": "/home/u/.pm2/logs/api-out.log"
            },
            {
                "name": "worker",
                "pm_exec_path": "/srv/app/worker.py",
                "exec_interpreter": "python3",
                "instances": -1
            }
        ]);
        std::fs::write(&path, serde_json::to_vec(&dump).unwrap()).unwrap();

        let apps = load(&path).unwrap();
        assert_eq!(apps.len(), 2);

        let api = &apps[0];
        assert_eq!(api.app_name(), "api");
        assert_eq!(api.script, "/srv/app/server.js");
        assert_eq!(api.cwd.as_deref(), Some("/srv/app"));
        assert_eq!(api.exec_mode, crate::config::ExecMode::Cluster);
        assert_eq!(api.instances, 2);
        assert_eq!(api.args, vec!["--port", "3000"]);
        assert_eq!(api.interpreter_args, vec!["--max-old-space-size=512"]);
        assert_eq!(api.max_memory_bytes(), Some(300 * 1024 * 1024));
        assert_eq!(api.min_uptime, 2000);
        assert_eq!(api.restart_delay, 100);
        assert_eq!(api.kill_timeout, 5000);
        assert_eq!(api.listen_timeout, 4000);
        assert_eq!(api.namespace, "prod");
        assert_eq!(api.cron_restart, None);
        assert_eq!(
            api.env.get("NODE_ENV").map(String::as_str),
            Some("production")
        );
        assert_eq!(api.env.get("PORT").map(String::as_str), Some("3000"));
        assert!(!api.env.contains_key("PM2_HOME"));
        assert!(!api.env.contains_key("pm_id"));
        assert!(!api.env.contains_key("NODE_APP_INSTANCE"));
        assert_eq!(api.out_file, None, "log paths are re-derived by Ferrite");

        let worker = &apps[1];
        assert_eq!(worker.interpreter.as_deref(), Some("python3"));
        assert_eq!(worker.instances, 0, "-1 becomes max CPUs");
    }

    #[test]
    fn groups_cluster_entries_and_keeps_instance_logs() {
        let dir = std::env::temp_dir().join(format!(
            "ferrite-pm2-group-{}-{}",
            std::process::id(),
            crate::util::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("dump.pm2");
        let dump = json!([
            {
                "name": "api",
                "pm_exec_path": "/srv/api/server.js",
                "exec_mode": "cluster_mode",
                "NODE_APP_INSTANCE": 0,
                "pm_out_log_path": "/srv/.pm2/logs/api-out-4.log",
                "pm_err_log_path": "/srv/.pm2/logs/api-error-4.log",
                "env": {"NODE_APP_INSTANCE": 0}
            },
            {
                "name": "api",
                "pm_exec_path": "/srv/api/server.js",
                "exec_mode": "cluster_mode",
                "NODE_APP_INSTANCE": 1,
                "pm_out_log_path": "/srv/.pm2/logs/api-out-5.log",
                "pm_err_log_path": "/srv/.pm2/logs/api-error-5.log",
                "env": {"NODE_APP_INSTANCE": 1}
            }
        ]);
        std::fs::write(&path, serde_json::to_vec(&dump).unwrap()).unwrap();

        let dump = load_dump(&path).unwrap();
        assert_eq!(dump.apps.len(), 1);
        let app = &dump.apps[0];
        assert_eq!(app.options.instances, 2);
        assert_eq!(app.options.exec_mode, crate::config::ExecMode::Cluster);
        assert_eq!(app.logs.len(), 4);
        assert_eq!(app.logs[0].kind, LogKind::Out);
        assert_eq!(app.logs[0].instance, Some(0));
        assert!(app.logs[0].path.ends_with("api-out-4.log"));
        assert_eq!(app.logs[2].instance, Some(1));
        assert!(app.logs[2].path.ends_with("api-out-5.log"));
        assert!(!app.options.env.contains_key("NODE_APP_INSTANCE"));

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn detects_pm2_modules() {
        let dir = std::env::temp_dir().join(format!(
            "ferrite-pm2-modules-{}-{}",
            std::process::id(),
            crate::util::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("dump.pm2");
        let dump = json!([
            {
                "name": "pm2-logrotate",
                "pm_exec_path": "/usr/lib/node_modules/pm2-logrotate/app.js",
                "exec_mode": "fork_mode",
                "pmx_module": true,
                "version": "2.7.0"
            },
            {
                "name": "some-module",
                "pm_exec_path": "/srv/modules/some/index.js",
                "axm_options": {"isModule": true}
            },
            {
                "name": "site",
                "pm_exec_path": "/srv/site/app.js",
                "exec_mode": "fork_mode"
            }
        ]);
        std::fs::write(&path, serde_json::to_vec(&dump).unwrap()).unwrap();

        let dump = load_dump(&path).unwrap();
        assert_eq!(dump.modules.len(), 2);
        assert_eq!(dump.modules[0].name, "pm2-logrotate");
        assert!(dump.modules[0].logrotate);
        assert!(!dump.modules[1].logrotate);
        assert_eq!(dump.apps.len(), 1);
        assert_eq!(dump.apps[0].options.app_name(), "site");
        assert_eq!(load(&path).unwrap().len(), 1);

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn finds_and_appends_saved_logs() {
        let dir = std::env::temp_dir().join(format!(
            "ferrite-pm2-logs-{}-{}",
            std::process::id(),
            crate::util::now_ms()
        ));
        let logs = dir.join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        std::fs::write(logs.join("api-out.log"), "old out\n").unwrap();
        std::fs::write(logs.join("api-out-1.log"), "worker out\n").unwrap();
        std::fs::write(logs.join("api-error.log"), "old err\n").unwrap();
        std::fs::write(logs.join("other-out.log"), "nope\n").unwrap();

        let files = log_files(&dir, "api");
        assert_eq!(files.len(), 3);
        assert_eq!(files[0].kind, LogKind::Out);
        assert!(files[0].path.ends_with("api-out.log"));
        assert_eq!(files[0].instance, None);
        assert!(files[1].path.ends_with("api-out-1.log"));
        assert_eq!(files[1].instance, Some(0));
        assert_eq!(files[2].kind, LogKind::Err);

        let out = dir.join("ferrite/api-out.log");
        let err = dir.join("ferrite/api-error.log");
        let copied = append_logs(&dir, "api", &out, &err).unwrap();
        assert!(copied > 0);
        let text = std::fs::read_to_string(&out).unwrap();
        assert_eq!(text, "old out\nworker out\n");
        assert_eq!(std::fs::read_to_string(&err).unwrap(), "old err\n");

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn maps_sources_to_instance_targets() {
        let dir = std::env::temp_dir().join(format!(
            "ferrite-pm2-map-{}-{}",
            std::process::id(),
            crate::util::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let zero = dir.join("zero.log");
        let one = dir.join("one.log");
        std::fs::write(&zero, "zero\n").unwrap();
        std::fs::write(&one, "one\n").unwrap();
        let sources = vec![
            LogFile {
                path: zero,
                kind: LogKind::Out,
                instance: Some(0),
            },
            LogFile {
                path: one,
                kind: LogKind::Out,
                instance: Some(1),
            },
        ];
        let out0 = dir.join("out-0.log");
        let out1 = dir.join("out-1.log");
        append_sources(
            &sources,
            &[out0.clone(), out1.clone()],
            &[dir.join("err.log")],
        )
        .unwrap();
        assert_eq!(std::fs::read_to_string(&out0).unwrap(), "zero\n");
        assert_eq!(std::fs::read_to_string(&out1).unwrap(), "one\n");

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn rejects_files_that_are_not_pm2_dumps() {
        let dir = std::env::temp_dir().join(format!(
            "ferrite-pm2-bad-{}-{}",
            std::process::id(),
            crate::util::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("dump.pm2");
        std::fs::write(&path, r#"{"hello":"world"}"#).unwrap();
        assert!(load(&path).is_err());

        std::fs::write(&path, "[]").unwrap();
        assert!(load(&path).unwrap().is_empty());

        std::fs::remove_dir_all(&dir).ok();
    }
}
