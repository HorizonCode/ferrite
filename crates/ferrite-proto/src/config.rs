//! Start options (CLI flags + ecosystem keys) and the global config store.

use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use crate::paths::Paths;
use crate::util::{
    available_cpus, default_log_name, expand_tilde, parse_memory, resolve_path, script_uses_bun,
    shell_split,
};

pub const DEFAULT_NAMESPACE: &str = "default";
pub const DEFAULT_MAX_RESTARTS: u32 = 16;
pub const DEFAULT_MIN_UPTIME_MS: u64 = 1000;
/// Wait before an automatic restart. PM2 defaults to 0, which lets a crash
/// loop flood the logs; Ferrite waits a second unless the user sets a value.
pub const DEFAULT_RESTART_DELAY_MS: u64 = 1000;
pub const DEFAULT_KILL_TIMEOUT_MS: u64 = 1600;
pub const DEFAULT_LISTEN_TIMEOUT_MS: u64 = 3000;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ExecMode {
    #[default]
    Fork,
    Cluster,
}

impl ExecMode {
    pub fn is_cluster(&self) -> bool {
        matches!(self, ExecMode::Cluster)
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            ExecMode::Fork => "fork",
            ExecMode::Cluster => "cluster",
        }
    }
}

impl fmt::Display for ExecMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ExecMode {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "fork" => Ok(ExecMode::Fork),
            "cluster" => Ok(ExecMode::Cluster),
            other => Err(format!(
                "unknown exec mode `{other}` (expected `fork` or `cluster`)"
            )),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Watch {
    #[default]
    Off,
    All,
    Paths(Vec<String>),
}

impl Watch {
    pub fn is_on(&self) -> bool {
        !matches!(self, Watch::Off)
    }

    pub fn paths(&self) -> Vec<String> {
        match self {
            Watch::Off => Vec::new(),
            Watch::All => vec![".".to_string()],
            Watch::Paths(p) => p.clone(),
        }
    }
}

impl Serialize for Watch {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Watch::Off => s.serialize_bool(false),
            Watch::All => s.serialize_bool(true),
            Watch::Paths(p) => p.serialize(s),
        }
    }
}

impl<'de> Deserialize<'de> for Watch {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        Ok(match v {
            Value::Bool(true) => Watch::All,
            Value::Bool(false) | Value::Null => Watch::Off,
            Value::String(s) => Watch::Paths(vec![s]),
            Value::Array(items) => {
                let mut out = Vec::new();
                for it in items {
                    match it {
                        Value::String(s) => out.push(s),
                        other => {
                            return Err(serde::de::Error::custom(format!(
                                "watch entries must be strings, got {other}"
                            )));
                        }
                    }
                }
                Watch::Paths(out)
            }
            other => {
                return Err(serde::de::Error::custom(format!(
                    "watch must be a boolean or an array of paths, got {other}"
                )));
            }
        })
    }
}

fn de_args<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    let v = Value::deserialize(d)?;
    match v {
        Value::Null => Ok(Vec::new()),
        Value::String(s) => Ok(shell_split(&s)),
        Value::Array(items) => {
            let mut out = Vec::new();
            for it in items {
                match it {
                    Value::String(s) => out.push(s),
                    other => out.push(value_to_string(other)),
                }
            }
            Ok(out)
        }
        other => Ok(vec![value_to_string(other)]),
    }
}

/// A string is one command line; an array holds one command line per entry.
/// Unlike `de_args`, a string is not split, so `bun run build` stays together.
fn commands_from_value(v: Value) -> Vec<String> {
    match v {
        Value::Null => Vec::new(),
        Value::String(s) => {
            if s.trim().is_empty() {
                Vec::new()
            } else {
                vec![s]
            }
        }
        Value::Array(items) => items.into_iter().map(value_to_string).collect(),
        other => vec![value_to_string(other)],
    }
}

fn de_commands<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    Ok(commands_from_value(Value::deserialize(d)?))
}

fn clean_text(value: Value) -> Option<String> {
    let text = value_to_string(value).trim().to_string();
    if text.is_empty() { None } else { Some(text) }
}

/// One task: a name shown in the status, an optional cron schedule and the
/// commands to run in order.
fn task_from_value(value: Value, cron: bool) -> Result<Task, String> {
    match value {
        Value::Null => Ok(Task::default()),
        Value::String(_) | Value::Number(_) | Value::Bool(_) => Ok(Task {
            name: None,
            schedule: None,
            commands: commands_from_value(value),
        }),
        Value::Object(mut map) => {
            let name = map.remove("name").and_then(clean_text);
            let schedule = map.remove("schedule").and_then(clean_text);
            if schedule.is_some() && !cron {
                return Err("only `cron_tasks` accept a `schedule`".into());
            }
            let mut commands = Vec::new();
            if let Some(commands_value) = map.remove("commands") {
                commands = commands_from_value(commands_value);
            }
            if let Some(command_value) = map.remove("command") {
                commands.extend(commands_from_value(command_value));
            }
            if let Some(key) = map.keys().next() {
                return Err(format!(
                    "task has an unknown key `{key}`; use `name`, `schedule`, `command` or `commands`"
                ));
            }
            Ok(Task {
                name,
                schedule,
                commands,
            })
        }
        Value::Array(_) => Err("a task must be a string or an object".into()),
    }
}

/// Accept one task (a string or an object), or a list of tasks. A plain
/// string is one unnamed task with one command.
fn tasks_from_value(value: Value, cron: bool) -> Result<Vec<Task>, String> {
    let tasks = match value {
        Value::Null => Vec::new(),
        Value::Array(items) => items
            .into_iter()
            .map(|item| task_from_value(item, cron))
            .collect::<Result<Vec<_>, _>>()?,
        other => vec![task_from_value(other, cron)?],
    };
    if cron {
        for task in &tasks {
            let schedule = task.schedule.as_deref().unwrap_or_default();
            if schedule.is_empty() {
                return Err("a cron task needs a `schedule`, for example `*/5 * * * *`".into());
            }
            crate::cron::CronExpr::parse(schedule)?;
        }
    }
    Ok(tasks)
}

fn de_tasks<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Task>, D::Error> {
    tasks_from_value(Value::deserialize(d)?, false).map_err(serde::de::Error::custom)
}

fn de_cron_tasks<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Task>, D::Error> {
    tasks_from_value(Value::deserialize(d)?, true).map_err(serde::de::Error::custom)
}

fn de_env<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<String, String>, D::Error> {
    let raw = BTreeMap::<String, Value>::deserialize(d)?;
    Ok(raw
        .into_iter()
        .map(|(k, v)| (k, value_to_string(v)))
        .collect())
}

fn de_instances<'de, D: Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
    let v = Value::deserialize(d)?;
    match v {
        Value::Null => Ok(1),
        Value::Number(n) => Ok(n.as_i64().unwrap_or(1)),
        Value::String(s) => {
            if s.eq_ignore_ascii_case("max") {
                Ok(0)
            } else {
                s.trim()
                    .parse::<i64>()
                    .map_err(|_| serde::de::Error::custom(format!("invalid instances `{s}`")))
            }
        }
        other => Err(serde::de::Error::custom(format!(
            "instances must be a number or \"max\", got {other}"
        ))),
    }
}

fn de_exit_codes<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<i32>, D::Error> {
    let v = Value::deserialize(d)?;
    match v {
        Value::Null => Ok(Vec::new()),
        Value::Number(n) => Ok(vec![n.as_i64().unwrap_or(0) as i32]),
        Value::String(s) => Ok(s
            .split(',')
            .filter_map(|p| p.trim().parse::<i32>().ok())
            .collect()),
        Value::Array(items) => Ok(items
            .into_iter()
            .filter_map(|i| i.as_i64().map(|n| n as i32))
            .collect()),
        other => Err(serde::de::Error::custom(format!(
            "stop_exit_codes must be a number or array, got {other}"
        ))),
    }
}

fn de_duration<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    let v = Value::deserialize(d)?;
    match v {
        Value::Number(n) => Ok(n.as_u64().unwrap_or(0)),
        Value::String(s) => crate::util::parse_duration_ms(&s)
            .ok_or_else(|| serde::de::Error::custom(format!("invalid duration `{s}`"))),
        other => Err(serde::de::Error::custom(format!(
            "expected a duration, got {other}"
        ))),
    }
}

fn de_duration_opt<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
    let v = Value::deserialize(d)?;
    match v {
        Value::Null => Ok(None),
        Value::Number(n) => Ok(n.as_u64()),
        Value::String(s) => crate::util::parse_duration_ms(&s)
            .map(Some)
            .ok_or_else(|| serde::de::Error::custom(format!("invalid duration `{s}`"))),
        other => Err(serde::de::Error::custom(format!(
            "expected a duration, got {other}"
        ))),
    }
}

pub fn value_to_string(v: Value) -> String {
    match v {
        Value::String(s) => s,
        Value::Null => String::new(),
        Value::Bool(b) => b.to_string(),
        other => other.to_string(),
    }
}

/// A container managed through a container engine CLI (`docker`, `podman` or
/// `nerdctl`). Ferrite owns the lifecycle: it creates the container, streams
/// its logs, restarts it and removes it on stop.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ContainerSpec {
    pub image: String,
    /// Engine binary; auto-detected (`docker`, then `podman`, then `nerdctl`).
    pub engine: Option<String>,
    /// Container name; defaults to `fe-<id>-<app>`.
    pub name: Option<String>,
    /// Command passed after the image, overriding the image CMD.
    #[serde(deserialize_with = "de_args")]
    pub command: Vec<String>,
    pub ports: Vec<String>,
    pub volumes: Vec<String>,
    pub network: Option<String>,
    /// `always`, `missing` or `never`.
    pub pull: Option<String>,
    pub workdir: Option<String>,
    pub user: Option<String>,
    /// Command the engine runs inside the container to check its health.
    pub healthcheck: Option<String>,
    /// Interval for the health check (`30s`, `1m`).
    pub health_interval: Option<String>,
    /// Memory limit, passed as `--memory` (`512m`, `1g`).
    pub memory: Option<String>,
    /// CPU limit, passed as `--cpus` (`1.5`).
    pub cpus: Option<String>,
    /// Members of the group that must start before this one.
    #[serde(deserialize_with = "de_args")]
    pub depends_on: Vec<String>,
    /// Extra `run` flags, passed through unchanged.
    #[serde(deserialize_with = "de_args")]
    pub extra_args: Vec<String>,
}

/// Accept `container: {...}` (one container) or `container: [{...}, ...]`
/// (a group), and the same shapes under `containers`.
fn de_containers<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<ContainerSpec>, D::Error> {
    let value = Value::deserialize(d)?;
    match value {
        Value::Null => Ok(Vec::new()),
        Value::Array(items) => items
            .into_iter()
            .map(|item| serde_json::from_value(item).map_err(serde::de::Error::custom))
            .collect(),
        other => serde_json::from_value(other)
            .map(|spec| vec![spec])
            .map_err(serde::de::Error::custom),
    }
}

/// Derive a readable app name from an image reference (`redis:7-alpine` →
/// `redis`, `ghcr.io/acme/api:1.4` → `api`).
pub fn image_name(image: &str) -> String {
    let image = image.trim();
    let no_digest = image.split('@').next().unwrap_or(image);
    let last = no_digest.rsplit('/').next().unwrap_or(no_digest);
    let base = last.split(':').next().unwrap_or(last);
    let name = crate::util::sanitize_name(base);
    if name == "app" && base.is_empty() {
        "container".to_string()
    } else {
        name
    }
}

/// A Compose project managed through `<engine> compose`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ComposeSpec {
    /// Compose file. When empty, a known file name is searched in the app cwd.
    pub file: String,
    pub project: Option<String>,
    pub engine: Option<String>,
    #[serde(deserialize_with = "de_args")]
    pub profiles: Vec<String>,
    #[serde(deserialize_with = "de_args")]
    pub services: Vec<String>,
    /// Extra flags for `compose down` (`--volumes` removes named volumes).
    #[serde(deserialize_with = "de_args")]
    pub down_args: Vec<String>,
}

/// One task: pre-start, post-start or cron. `name` is shown in the process
/// status while the task runs; `schedule` is the cron expression of a
/// `cron_tasks` entry; `commands` run in order.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Task {
    pub name: Option<String>,
    pub schedule: Option<String>,
    #[serde(deserialize_with = "de_commands")]
    pub commands: Vec<String>,
}

impl Task {
    /// The name to show, or the first command when the task has no name.
    pub fn label(&self) -> Option<&str> {
        self.name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .or_else(|| {
                self.commands
                    .iter()
                    .map(String::as_str)
                    .find(|command| !command.trim().is_empty())
            })
    }

    pub fn is_empty(&self) -> bool {
        self.commands
            .iter()
            .all(|command| command.trim().is_empty())
    }
}

/// What a health check does.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HealthKind {
    #[default]
    Http,
    Tcp,
    Command,
}

impl HealthKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            HealthKind::Http => "http",
            HealthKind::Tcp => "tcp",
            HealthKind::Command => "command",
        }
    }
}

/// A periodic check that a running app still answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HealthCheck {
    #[serde(alias = "type")]
    pub kind: HealthKind,
    pub url: String,
    pub port: u16,
    pub command: String,
    #[serde(deserialize_with = "de_duration")]
    pub interval: u64,
    #[serde(deserialize_with = "de_duration")]
    pub timeout: u64,
    pub retries: u32,
    /// Restart the app after `retries` failed checks.
    pub restart: bool,
}

const DEFAULT_HEALTH_INTERVAL_MS: u64 = 10_000;
const DEFAULT_HEALTH_TIMEOUT_MS: u64 = 2_000;
const DEFAULT_HEALTH_RETRIES: u32 = 3;

impl Default for HealthCheck {
    fn default() -> Self {
        HealthCheck {
            kind: HealthKind::Http,
            url: String::new(),
            port: 0,
            command: String::new(),
            interval: DEFAULT_HEALTH_INTERVAL_MS,
            timeout: DEFAULT_HEALTH_TIMEOUT_MS,
            retries: DEFAULT_HEALTH_RETRIES,
            restart: true,
        }
    }
}

impl HealthCheck {
    /// Read `http://host:port/path`, `tcp:<port>`, `<port>` or
    /// `cmd:<command>`.
    pub fn parse(spec: &str) -> Result<Self, String> {
        let text = spec.trim();
        if text.is_empty() {
            return Err("`--health-check` needs a target".into());
        }
        let mut check = HealthCheck::default();
        if text.starts_with("http://") || text.starts_with("https://") {
            check.kind = HealthKind::Http;
            check.url = text.to_string();
        } else if let Some(rest) = text.strip_prefix("tcp:") {
            check.kind = HealthKind::Tcp;
            check.port = rest
                .trim()
                .parse()
                .map_err(|_| format!("`{rest}` is not a TCP port"))?;
        } else if let Some(rest) = text
            .strip_prefix("cmd:")
            .or_else(|| text.strip_prefix("command:"))
        {
            check.kind = HealthKind::Command;
            check.command = rest.trim().to_string();
        } else if let Ok(port) = text.parse::<u16>() {
            check.kind = HealthKind::Tcp;
            check.port = port;
        } else {
            return Err(format!(
                "cannot read health check `{text}` (use http://…, tcp:<port> or cmd:<command>)"
            ));
        }
        Ok(check)
    }

    /// Short text for logs, `fe describe` and the dashboard.
    pub fn target(&self) -> String {
        match self.kind {
            HealthKind::Http => self.url.clone(),
            HealthKind::Tcp => format!("127.0.0.1:{}", self.port),
            HealthKind::Command => self.command.clone(),
        }
    }

    /// What is wrong with this check, if anything.
    pub fn problem(&self) -> Option<String> {
        match self.kind {
            HealthKind::Http if self.url.trim().is_empty() => {
                Some("`health_check` needs a `url`".into())
            }
            HealthKind::Http if self.url.starts_with("https://") => {
                Some("`health_check` supports http only; use http or tcp".into())
            }
            HealthKind::Http
                if !self.url.starts_with("http://") && !self.url.starts_with("https://") =>
            {
                Some(format!(
                    "`health_check` url `{}` must start with http://",
                    self.url
                ))
            }
            HealthKind::Tcp if self.port == 0 => Some("`health_check` needs a `port`".into()),
            HealthKind::Command if self.command.trim().is_empty() => {
                Some("`health_check` needs a `command`".into())
            }
            _ => None,
        }
    }
}

/// `health_check` takes a full object, a short string or `true`/`false`.
fn de_health<'de, D: Deserializer<'de>>(d: D) -> Result<Option<HealthCheck>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Raw {
        Text(String),
        Full(Box<HealthCheck>),
        Off(bool),
    }
    match Option::<Raw>::deserialize(d)? {
        None | Some(Raw::Off(false)) => Ok(None),
        Some(Raw::Off(true)) => Ok(Some(HealthCheck::default())),
        Some(Raw::Text(text)) => HealthCheck::parse(&text)
            .map(Some)
            .map_err(serde::de::Error::custom),
        Some(Raw::Full(check)) => Ok(Some(*check)),
    }
}

#[cfg(test)]
mod health_tests {
    use super::*;

    #[test]
    fn reads_short_specs() {
        let http = HealthCheck::parse("http://127.0.0.1:3000/health").unwrap();
        assert_eq!(http.kind, HealthKind::Http);
        assert_eq!(http.url, "http://127.0.0.1:3000/health");

        let tcp = HealthCheck::parse("tcp:5432").unwrap();
        assert_eq!(tcp.kind, HealthKind::Tcp);
        assert_eq!(tcp.port, 5432);

        let bare = HealthCheck::parse("8080").unwrap();
        assert_eq!(bare.kind, HealthKind::Tcp);
        assert_eq!(bare.port, 8080);

        let command = HealthCheck::parse("cmd:test -f ready").unwrap();
        assert_eq!(command.kind, HealthKind::Command);
        assert_eq!(command.command, "test -f ready");

        assert!(HealthCheck::parse("nonsense").is_err());
        assert!(HealthCheck::parse("tcp:http").is_err());
    }

    #[test]
    fn defaults_are_ten_seconds_and_three_retries() {
        let check = HealthCheck::default();
        assert_eq!(check.interval, 10_000);
        assert_eq!(check.timeout, 2_000);
        assert_eq!(check.retries, 3);
        assert!(check.restart);
    }

    #[test]
    fn ecosystem_takes_a_string_object_or_false() {
        #[derive(Deserialize)]
        struct Wrapper {
            #[serde(default, deserialize_with = "de_health")]
            health_check: Option<HealthCheck>,
        }

        let short: Wrapper = serde_json::from_str(r#"{"health_check": "tcp:9000"}"#).unwrap();
        assert_eq!(short.health_check.unwrap().port, 9000);

        let full: Wrapper = serde_json::from_str(
            r#"{"health_check": {"type": "command", "command": "true", "interval": "5s", "retries": 2}}"#,
        )
        .unwrap();
        let full = full.health_check.unwrap();
        assert_eq!(full.kind, HealthKind::Command);
        assert_eq!(full.interval, 5000);
        assert_eq!(full.retries, 2);

        let off: Wrapper = serde_json::from_str(r#"{"health_check": false}"#).unwrap();
        assert!(off.health_check.is_none());

        let missing: Wrapper = serde_json::from_str("{}").unwrap();
        assert!(missing.health_check.is_none());
    }

    #[test]
    fn modules_keep_their_flags_and_need_a_name_and_a_script() {
        let mut opts: StartOptions = serde_json::from_str(
            r#"{"script": "./a.js", "modules": [
                {"name": "tick", "script": "./tick.js"},
                {"name": "off", "script": "./off.js", "enabled": false},
                {"name": "tick", "script": "./dup.js"},
                {"name": "", "script": "./x.js"},
                {"name": "noscript"}
            ]}"#,
        )
        .unwrap();
        let warnings = opts.normalize();
        assert_eq!(opts.modules.len(), 2, "{warnings:?}");
        assert!(opts.modules[0].enabled, "a module is on unless it says off");
        assert!(!opts.modules[1].enabled);
        assert!(warnings.iter().any(|line| line.contains("declared twice")));
        assert!(
            warnings
                .iter()
                .any(|line| line.contains("`name` and a `script`"))
        );
    }

    #[test]
    fn normalize_turns_off_a_check_without_a_target() {
        let mut opts = StartOptions::new("server.js");
        opts.health_check = Some(HealthCheck::default());
        let warnings = opts.normalize();
        assert!(opts.health_check.is_none());
        assert!(
            warnings.iter().any(|line| line.contains("needs a `url`")),
            "{warnings:?}"
        );
    }
}

/// A module that runs for one app. It is a separate process, started and
/// stopped with the app, and the app can switch it off.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ProcessModule {
    pub name: String,
    pub script: String,
    #[serde(deserialize_with = "de_args")]
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    /// `false` starts nothing for this app; the entry stays in the list.
    pub enabled: bool,
}

impl Default for ProcessModule {
    fn default() -> Self {
        ProcessModule {
            name: String::new(),
            script: String::new(),
            args: Vec::new(),
            env: BTreeMap::new(),
            enabled: true,
        }
    }
}

/// Everything needed to launch and supervise an app. Every field is accepted
/// both as a CLI flag and as an ecosystem key.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct StartOptions {
    pub name: Option<String>,
    pub script: String,
    #[serde(deserialize_with = "de_args")]
    pub args: Vec<String>,
    pub cwd: Option<String>,
    pub interpreter: Option<String>,
    #[serde(alias = "node_args", deserialize_with = "de_args")]
    pub interpreter_args: Vec<String>,
    #[serde(alias = "execMode")]
    pub exec_mode: ExecMode,
    #[serde(alias = "instance", deserialize_with = "de_instances")]
    pub instances: i64,
    pub namespace: String,
    pub shell: bool,
    pub uid: Option<String>,
    pub gid: Option<String>,
    pub user: Option<String>,
    pub windows_hide: bool,
    pub automation: bool,

    pub autorestart: bool,
    pub max_restarts: u32,
    #[serde(deserialize_with = "de_duration")]
    pub min_uptime: u64,
    #[serde(deserialize_with = "de_duration")]
    pub restart_delay: u64,
    #[serde(deserialize_with = "de_duration_opt")]
    pub exp_backoff_restart_delay: Option<u64>,
    #[serde(deserialize_with = "de_exit_codes")]
    pub stop_exit_codes: Vec<i32>,
    pub max_memory_restart: Option<String>,
    pub cron_restart: Option<String>,
    pub autostart: bool,
    #[serde(deserialize_with = "de_duration")]
    pub kill_timeout: u64,
    #[serde(deserialize_with = "de_duration_opt")]
    pub kill_retry_time: Option<u64>,
    pub treekill: bool,
    pub force: bool,

    pub wait_ready: bool,
    #[serde(deserialize_with = "de_duration")]
    pub listen_timeout: u64,
    pub shutdown_with_message: bool,

    /// Periodically check that the app still answers, and restart it when it
    /// stops answering.
    #[serde(default, deserialize_with = "de_health")]
    pub health_check: Option<HealthCheck>,

    /// Shell tasks run in `cwd` before each start attempt. `pre_start` and
    /// `preStart` stay as aliases so older files keep working.
    #[serde(
        alias = "pre_start",
        alias = "pre_start_task",
        alias = "preStart",
        alias = "preStartTasks",
        deserialize_with = "de_tasks"
    )]
    pub pre_start_tasks: Vec<Task>,
    /// Tasks run after each start attempt.
    #[serde(
        alias = "post_start_tasks",
        alias = "post_start_task",
        alias = "postStartTasks",
        deserialize_with = "de_tasks"
    )]
    pub post_tasks: Vec<Task>,
    /// Tasks run on a cron schedule while the app is managed.
    #[serde(
        alias = "cron_task",
        alias = "cronTasks",
        deserialize_with = "de_cron_tasks"
    )]
    pub cron_tasks: Vec<Task>,

    pub watch: Watch,
    #[serde(deserialize_with = "de_args")]
    pub ignore_watch: Vec<String>,
    #[serde(deserialize_with = "de_duration")]
    pub watch_delay: u64,
    pub watch_options: Option<Value>,
    /// File extensions watched when `watch` is on (PM2 `ext`). Empty means all.
    #[serde(deserialize_with = "de_args")]
    pub ext: Vec<String>,

    pub out_file: Option<String>,
    pub error_file: Option<String>,
    pub log_file: Option<String>,
    pub pid_file: Option<String>,
    pub merge_logs: bool,
    pub log_date_format: Option<String>,
    pub time: bool,
    pub log_type: Option<String>,
    pub disable_logs: bool,
    pub combine_logs: bool,

    #[serde(deserialize_with = "de_env")]
    pub env: BTreeMap<String, String>,
    #[serde(deserialize_with = "de_args")]
    pub filter_env: Vec<String>,
    /// Secret names injected into the environment at start; `all` takes
    /// every secret.
    #[serde(deserialize_with = "de_args")]
    pub secrets: Vec<String>,
    pub instance_var: Option<String>,
    pub increment_var: Option<String>,
    pub source_map_support: bool,

    #[serde(deserialize_with = "de_args")]
    pub post_update: Vec<String>,
    pub vizion: bool,

    pub module: bool,

    /// Modules that run alongside this app, each one switched on or off here.
    #[serde(default)]
    pub modules: Vec<ProcessModule>,

    /// Run containers instead of a local script. One entry is a container
    /// app; several entries form a group started and stopped together.
    #[serde(default, alias = "container", deserialize_with = "de_containers")]
    pub containers: Vec<ContainerSpec>,

    /// Run a Compose project instead of a local script.
    pub compose: Option<ComposeSpec>,

    /// Unrecognised ecosystem keys, preserved and reported as warnings.
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Default for StartOptions {
    fn default() -> Self {
        StartOptions {
            name: None,
            script: String::new(),
            args: Vec::new(),
            cwd: None,
            interpreter: None,
            interpreter_args: Vec::new(),
            exec_mode: ExecMode::Fork,
            instances: 1,
            namespace: DEFAULT_NAMESPACE.to_string(),
            shell: false,
            uid: None,
            gid: None,
            user: None,
            windows_hide: false,
            automation: true,
            autorestart: true,
            max_restarts: DEFAULT_MAX_RESTARTS,
            min_uptime: DEFAULT_MIN_UPTIME_MS,
            restart_delay: DEFAULT_RESTART_DELAY_MS,
            exp_backoff_restart_delay: None,
            stop_exit_codes: Vec::new(),
            max_memory_restart: None,
            cron_restart: None,
            autostart: true,
            kill_timeout: DEFAULT_KILL_TIMEOUT_MS,
            kill_retry_time: None,
            treekill: true,
            force: false,
            wait_ready: false,
            listen_timeout: DEFAULT_LISTEN_TIMEOUT_MS,
            shutdown_with_message: false,
            health_check: None,
            pre_start_tasks: Vec::new(),
            post_tasks: Vec::new(),
            cron_tasks: Vec::new(),
            watch: Watch::Off,
            ignore_watch: Vec::new(),
            watch_delay: 1000,
            watch_options: None,
            ext: Vec::new(),
            out_file: None,
            error_file: None,
            log_file: None,
            pid_file: None,
            merge_logs: false,
            log_date_format: None,
            time: false,
            log_type: None,
            disable_logs: false,
            combine_logs: false,
            env: BTreeMap::new(),
            filter_env: Vec::new(),
            secrets: Vec::new(),
            instance_var: None,
            increment_var: None,
            source_map_support: false,
            post_update: Vec::new(),
            vizion: true,
            module: false,
            modules: Vec::new(),
            containers: Vec::new(),
            compose: None,
            extra: BTreeMap::new(),
        }
    }
}

impl StartOptions {
    pub fn new(script: impl Into<String>) -> Self {
        StartOptions {
            script: script.into(),
            ..Default::default()
        }
    }

    /// Normalise derived fields and return warnings for unrecognised keys.
    pub fn normalize(&mut self) -> Vec<String> {
        let mut warnings = Vec::new();
        for key in self.extra.keys() {
            let is_env_block = key.starts_with("env_") || key.starts_with("env-");
            let ignored = matches!(
                key.as_str(),
                "pmx" | "trace" | "vizion_id" | "version" | "execMode"
            );
            if is_env_block || ignored {
                continue;
            }
            warnings.push(format!("unknown option `{key}` ignored"));
        }
        // A module needs a name and a script, and a name is used once.
        let mut seen = std::collections::BTreeSet::new();
        self.modules.retain(|module| {
            if module.name.trim().is_empty() || module.script.trim().is_empty() {
                warnings.push("module needs a `name` and a `script`; skipped".into());
                return false;
            }
            if !seen.insert(module.name.clone()) {
                warnings.push(format!(
                    "module `{}` is declared twice; the first one is used",
                    module.name
                ));
                return false;
            }
            true
        });
        if let Some(check) = self.health_check.clone() {
            if let Some(problem) = check.problem() {
                warnings.push(format!("{problem}; the health check is off"));
                self.health_check = None;
            }
        }
        if self.name.is_none() {
            let base = if !self.script.is_empty() {
                default_log_name(&self.script)
            } else if let Some(container) = self.containers.first() {
                image_name(&container.image)
            } else if self.compose.is_some() {
                self.default_compose_name()
            } else {
                "app".to_string()
            };
            self.name = Some(base);
        }
        if self.compose.is_some() {
            if !self.containers.is_empty() {
                warnings.push("an app cannot use both `containers` and `compose`".into());
            }
            if self.instances != 1 {
                warnings.push("compose apps run one instance; `instances` is ignored".into());
                self.instances = 1;
            }
            if self.exec_mode.is_cluster() {
                warnings.push("compose apps run in fork mode; `exec_mode` is ignored".into());
                self.exec_mode = ExecMode::Fork;
            }
            if self.watch.is_on() {
                warnings.push("`watch` is not supported for compose apps; it is disabled".into());
                self.watch = Watch::Off;
            }
            if self.script.is_empty() {
                self.script = self
                    .compose
                    .as_ref()
                    .map(|compose| compose.file.clone())
                    .filter(|file| !file.trim().is_empty())
                    .unwrap_or_else(|| "compose.yaml".to_string());
            }
        }
        if !self.containers.is_empty() {
            for (index, container) in self.containers.iter().enumerate() {
                if container.image.trim().is_empty() {
                    warnings.push(format!("container #{index} has no `image`"));
                }
            }
            if self.containers.len() > 1 && self.containers.iter().any(|c| c.name.is_none()) {
                warnings.push(
                    "group members without `name` are named after their image; set `name` when two members use the same image"
                        .into(),
                );
            }
            if self.instances != 1 {
                warnings.push("container apps run one instance; `instances` is ignored".into());
                self.instances = 1;
            }
            if self.exec_mode.is_cluster() {
                warnings.push("container apps run in fork mode; `exec_mode` is ignored".into());
                self.exec_mode = ExecMode::Fork;
            }
            if self.watch.is_on() {
                warnings.push("`watch` is not supported for container apps; it is disabled".into());
                self.watch = Watch::Off;
            }
            if self.script.is_empty() {
                self.script = self.containers[0].image.clone();
            }
        }
        if self.namespace.is_empty() {
            self.namespace = DEFAULT_NAMESPACE.to_string();
        }
        warnings
    }

    pub fn app_name(&self) -> String {
        self.name.clone().unwrap_or_else(|| {
            if !self.script.is_empty() {
                default_log_name(&self.script)
            } else if let Some(container) = self.containers.first() {
                image_name(&container.image)
            } else if self.compose.is_some() {
                self.default_compose_name()
            } else {
                "app".to_string()
            }
        })
    }

    /// Name for a compose app: the project, then the directory, then the file.
    fn default_compose_name(&self) -> String {
        let spec = self.compose.as_ref();
        if let Some(project) = spec
            .and_then(|spec| spec.project.as_deref())
            .map(str::trim)
            .filter(|project| !project.is_empty())
        {
            return crate::util::sanitize_name(project);
        }
        if let Some(dir) = self.cwd.as_deref() {
            if let Some(name) = Path::new(dir).file_name().and_then(|name| name.to_str()) {
                return crate::util::sanitize_name(name);
            }
        }
        if let Some(file) = spec
            .map(|spec| spec.file.as_str())
            .map(str::trim)
            .filter(|file| !file.is_empty())
        {
            return default_log_name(file);
        }
        "compose".to_string()
    }

    /// True when this app is a container managed through an engine CLI.
    pub fn is_container(&self) -> bool {
        !self.containers.is_empty()
    }

    /// True when one app owns several containers.
    pub fn is_group(&self) -> bool {
        self.containers.len() > 1
    }

    /// True when the app runs a Compose project.
    pub fn is_compose(&self) -> bool {
        self.compose.is_some()
    }

    /// True when the app is backed by a container engine at all.
    pub fn is_engine_app(&self) -> bool {
        self.is_container() || self.is_compose()
    }

    /// Names of the `env_<name>` blocks defined in the ecosystem entry.
    pub fn env_block_names(&self) -> Vec<String> {
        self.extra
            .keys()
            .filter_map(|k| {
                k.strip_prefix("env_")
                    .or_else(|| k.strip_prefix("env-"))
                    .map(|s| s.to_string())
            })
            .collect()
    }

    /// Environment variables of an `env_<name>` block.
    pub fn env_block(&self, name: &str) -> BTreeMap<String, String> {
        let key = format!("env_{name}");
        let alt = format!("env-{name}");
        match self.extra.get(&key).or_else(|| self.extra.get(&alt)) {
            Some(Value::Object(map)) => map
                .iter()
                .map(|(k, v)| (k.clone(), value_to_string(v.clone())))
                .collect(),
            _ => BTreeMap::new(),
        }
    }

    /// Merge `env` with the selected deployment environment block.
    pub fn merge_env(&self, selected: Option<&str>) -> BTreeMap<String, String> {
        let mut env = self.env.clone();
        if let Some(name) = selected {
            for (k, v) in self.env_block(name) {
                env.insert(k, v);
            }
        }
        env
    }

    /// True when this app will be launched through Ferrite's Node or Bun
    /// cluster wrapper (one process that forks workers and merges their output).
    pub fn is_wrapper_cluster(&self) -> bool {
        if !self.exec_mode.is_cluster() {
            return false;
        }
        if let Some(interpreter) = self.interpreter.as_deref().map(str::trim) {
            // An explicit `none` (or empty) interpreter disables inference, so
            // a .js script is executed directly rather than through Node.
            if interpreter.is_empty() || interpreter.eq_ignore_ascii_case("none") {
                return false;
            }
            let name = Path::new(interpreter)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(interpreter);
            return name.eq_ignore_ascii_case("node")
                || name.eq_ignore_ascii_case("nodejs")
                || name.eq_ignore_ascii_case("bun");
        }
        let cwd = self
            .cwd
            .as_deref()
            .filter(|cwd| !cwd.trim().is_empty())
            .map(expand_tilde)
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
        if script_uses_bun(&resolve_path(&cwd, &self.script)) {
            return true;
        }
        matches!(
            Path::new(&self.script)
                .extension()
                .and_then(|extension| extension.to_str())
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str(),
            "js" | "mjs" | "cjs"
        )
    }

    pub fn resolved_instances(&self) -> usize {
        if !self.exec_mode.is_cluster() {
            return 1;
        }
        let cpus = available_cpus() as i64;
        let want = if self.instances == 0 {
            cpus
        } else if self.instances < 0 {
            cpus + self.instances
        } else {
            self.instances
        };
        want.max(1) as usize
    }

    pub fn max_memory_bytes(&self) -> Option<u64> {
        self.max_memory_restart.as_deref().and_then(parse_memory)
    }

    pub fn instance_var(&self) -> &str {
        self.instance_var.as_deref().unwrap_or("NODE_APP_INSTANCE")
    }

    /// Resolve the pid file path for this app.
    pub fn pid_path(&self, paths: &Paths, id: i64) -> std::path::PathBuf {
        match &self.pid_file {
            Some(p) if !p.is_empty() => crate::util::expand_tilde(p),
            _ => paths.pid_path(&self.app_name(), id),
        }
    }
}

/// A global key that `fe set` accepts, with its default and one-line meaning.
pub struct Setting {
    pub key: &'static str,
    pub default: &'static str,
    pub description: &'static str,
}

/// The settings users can change with `fe set <key> <value>`.
pub const SETTINGS: &[Setting] = &[
    Setting {
        key: "ferrite:sample_interval",
        default: "1000",
        description: "metrics sample interval, ms",
    },
    Setting {
        key: "ferrite-logrotate:enabled",
        default: "true",
        description: "rotate app logs",
    },
    Setting {
        key: "ferrite-logrotate:max_size",
        default: "10M",
        description: "rotate above this size",
    },
    Setting {
        key: "ferrite-logrotate:retain",
        default: "30",
        description: "old files to keep",
    },
    Setting {
        key: "ferrite-logrotate:compress",
        default: "false",
        description: "gzip rotated files",
    },
    Setting {
        key: "ferrite-logrotate:dateFormat",
        default: "off",
        description: "date suffix format",
    },
    Setting {
        key: "ferrite-logrotate:rotateInterval",
        default: "off",
        description: "scheduled rotate cron",
    },
    Setting {
        key: "ferrite-logrotate:workerInterval",
        default: "30",
        description: "rotation check, seconds",
    },
    Setting {
        key: "web:host",
        default: "127.0.0.1",
        description: "dashboard bind address",
    },
    Setting {
        key: "web:port",
        default: "9615",
        description: "dashboard port",
    },
    Setting {
        key: "web:enabled",
        default: "true",
        description: "dashboard and HTTP API",
    },
    Setting {
        key: "setup:prompt",
        default: "true",
        description: "ask to migrate on first run",
    },
    Setting {
        key: "alert:command",
        default: "",
        description: "shell command to run on an event",
    },
    Setting {
        key: "alert:events",
        default: "error,restart,memory-restart,health-failed",
        description: "events that alert",
    },
    Setting {
        key: "alert:discord",
        default: "",
        description: "Discord webhook URL; posts an embed per alert",
    },
    Setting {
        key: "alert:embed:author",
        default: "",
        description: "small line above the embed title",
    },
    Setting {
        key: "alert:embed:author:icon",
        default: "",
        description: "icon URL of the author line",
    },
    Setting {
        key: "alert:embed:author:url",
        default: "",
        description: "link of the author line",
    },
    Setting {
        key: "alert:embed:title",
        default: "{app} · {event}",
        description: "Discord embed title template",
    },
    Setting {
        key: "alert:embed:url",
        default: "",
        description: "link the embed title opens",
    },
    Setting {
        key: "alert:embed:description",
        default: "{message}",
        description: "Discord embed description template",
    },
    Setting {
        key: "alert:embed:footer",
        default: "Ferrite",
        description: "Discord embed footer text",
    },
    Setting {
        key: "alert:embed:fields",
        default: "app,event,code,host",
        description: "embed fields: names, or `Label=value` entries",
    },
    Setting {
        key: "alert:embed:thumbnail",
        default: "",
        description: "Discord embed thumbnail URL",
    },
    Setting {
        key: "alert:embed:image",
        default: "card",
        description: "card, off or an image URL",
    },
    Setting {
        key: "alert:embed:timestamp",
        default: "true",
        description: "show the time under the embed",
    },
    Setting {
        key: "alert:embed:footer:icon",
        default: "",
        description: "icon URL of the footer",
    },
    Setting {
        key: "alert:embed:card:size",
        default: "1200x400",
        description: "size of the drawn card",
    },
    Setting {
        key: "alert:embed:card:background",
        default: "19191D",
        description: "background colour of the card",
    },
    Setting {
        key: "alert:embed:card:accent",
        default: "",
        description: "card accent colour; empty uses the event colour",
    },
    Setting {
        key: "alert:embed:color:error",
        default: "E5484D",
        description: "colour for error and health-failed",
    },
    Setting {
        key: "alert:embed:color:restart",
        default: "F5A524",
        description: "colour for restart events",
    },
    Setting {
        key: "alert:embed:color:other",
        default: "5B8DEF",
        description: "colour for other events",
    },
];

/// Global settings stored in `~/.ferrite/config`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct GlobalConfig {
    #[serde(flatten)]
    pub values: BTreeMap<String, Value>,
}

impl GlobalConfig {
    pub fn load(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
            Err(_) => GlobalConfig::default(),
        }
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self).map_err(io::Error::other)?;
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(tmp, path)
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.values.get(key)
    }

    pub fn get_string(&self, key: &str) -> Option<String> {
        self.values.get(key).map(|v| value_to_string(v.clone()))
    }

    /// Look up by full key, then by suffix (`logrotate:max_size`).
    pub fn lookup(&self, key: &str) -> Option<String> {
        if let Some(v) = self.get_string(key) {
            return Some(v);
        }
        self.values
            .iter()
            .find(|(k, _)| k.ends_with(key))
            .map(|(_, v)| value_to_string(v.clone()))
    }

    pub fn set(&mut self, key: &str, value: Value) {
        self.values.insert(key.to_string(), value);
    }

    pub fn unset(&mut self, key: &str) -> bool {
        self.values.remove(key).is_some()
    }

    pub fn sample_interval_ms(&self) -> u64 {
        self.lookup("sample_interval")
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map(|v| v.clamp(100, 60_000))
            .unwrap_or(1000)
    }

    /// The first-run wizard is offered unless explicitly turned off.
    pub fn setup_prompt(&self) -> bool {
        let Some(value) = self.lookup("setup:prompt") else {
            return true;
        };
        !matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "false" | "0" | "no" | "off"
        )
    }

    /// The embedded dashboard/API is enabled unless explicitly turned off.
    pub fn web_enabled(&self) -> bool {
        let Some(value) = self.lookup("web:enabled") else {
            return true;
        };
        !matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "false" | "0" | "no" | "off"
        )
    }

    pub fn rotation(&self) -> RotationSettings {
        let enabled = !matches!(
            self.lookup("logrotate:enabled").as_deref(),
            Some("false") | Some("0") | Some("no")
        );
        let max_size = self
            .lookup("logrotate:max_size")
            .and_then(|v| parse_memory(&v))
            .unwrap_or(10 * 1024 * 1024);
        let retain = self
            .lookup("logrotate:retain")
            .and_then(|v| v.trim().parse::<usize>().ok())
            .unwrap_or(30);
        let compress = matches!(
            self.lookup("logrotate:compress").as_deref(),
            Some("true") | Some("1") | Some("yes")
        );
        let date_format = self.lookup("logrotate:dateFormat");
        let rotate_interval = self.lookup("logrotate:rotateInterval");
        let worker_interval_ms = self
            .lookup("logrotate:workerInterval")
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map(|s| s.saturating_mul(1000))
            .unwrap_or(30_000);
        RotationSettings {
            enabled,
            max_size,
            retain,
            compress,
            date_format,
            rotate_interval,
            worker_interval_ms,
        }
    }
}

#[derive(Clone, Debug)]
pub struct RotationSettings {
    pub enabled: bool,
    pub max_size: u64,
    pub retain: usize,
    pub compress: bool,
    pub date_format: Option<String>,
    pub rotate_interval: Option<String>,
    pub worker_interval_ms: u64,
}

impl Default for RotationSettings {
    fn default() -> Self {
        RotationSettings {
            enabled: true,
            max_size: 10 * 1024 * 1024,
            retain: 30,
            compress: false,
            date_format: None,
            rotate_interval: None,
            worker_interval_ms: 30_000,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ecosystem_defaults_and_aliases() {
        let opts: StartOptions = serde_json::from_value(json!({
            "name": "api",
            "script": "./server.js",
            "node_args": "--max-old-space-size=512",
            "instances": "max",
            "exec_mode": "cluster",
            "max_memory_restart": "300M",
            "watch": ["src"],
            "ignore_watch": ["node_modules"],
            "env": { "PORT": 3000, "NODE_ENV": "production" },
            "env_staging": { "NODE_ENV": "staging" }
        }))
        .unwrap();
        assert_eq!(opts.app_name(), "api");
        assert_eq!(opts.exec_mode, ExecMode::Cluster);
        assert_eq!(opts.interpreter_args, vec!["--max-old-space-size=512"]);
        assert_eq!(opts.instances, 0);
        assert_eq!(opts.max_memory_bytes(), Some(300 * 1024 * 1024));
        assert_eq!(opts.env.get("PORT").unwrap(), "3000");
        assert_eq!(
            opts.env_block("staging").get("NODE_ENV").unwrap(),
            "staging"
        );
        assert_eq!(opts.watch, Watch::Paths(vec!["src".into()]));
        assert_eq!(opts.resolved_instances(), available_cpus());
        assert_eq!(
            opts.merge_env(Some("staging")).get("NODE_ENV").unwrap(),
            "staging"
        );
    }

    #[test]
    fn defaults_are_pm2_like() {
        let opts = StartOptions::default();
        assert!(opts.autorestart);
        assert_eq!(opts.max_restarts, 16);
        assert_eq!(opts.min_uptime, 1000);
        assert_eq!(opts.kill_timeout, 1600);
        assert!(opts.treekill);
        assert!(opts.autostart);
        assert_eq!(opts.namespace, "default");
        assert_eq!(
            opts.resolved_instances(),
            1,
            "fork mode is always one instance"
        );
    }

    #[test]
    fn node_cluster_detection_honours_explicit_interpreter() {
        let mut opts = StartOptions::new("server.js");
        opts.exec_mode = ExecMode::Cluster;
        assert!(
            opts.is_wrapper_cluster(),
            "a .js cluster app uses the Node wrapper"
        );

        opts.interpreter = Some("none".into());
        assert!(
            !opts.is_wrapper_cluster(),
            "an explicit none interpreter must not fall back to the script extension"
        );

        opts.interpreter = Some("node".into());
        assert!(opts.is_wrapper_cluster());

        opts.interpreter = Some("bun".into());
        assert!(
            opts.is_wrapper_cluster(),
            "an explicit bun interpreter uses the Bun wrapper"
        );

        let dir = std::env::temp_dir().join(format!("ferrite-bun-shebang-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("server.ts");
        std::fs::write(&script, "#!/usr/bin/env bun\n").unwrap();
        let mut shebang = StartOptions::new(script.to_string_lossy().as_ref());
        shebang.exec_mode = ExecMode::Cluster;
        assert!(
            shebang.is_wrapper_cluster(),
            "a bun shebang uses the Bun wrapper"
        );
        let _ = std::fs::remove_dir_all(&dir);

        opts.interpreter = None;
        opts.script = "worker.py".into();
        assert!(!opts.is_wrapper_cluster());

        opts.exec_mode = ExecMode::Fork;
        opts.script = "server.js".into();
        assert!(
            !opts.is_wrapper_cluster(),
            "fork apps never use the wrapper"
        );
    }

    #[test]
    fn durations_accept_strings() {
        let opts: StartOptions = serde_json::from_value(json!({
            "script": "a.js",
            "min_uptime": "2s",
            "kill_timeout": 500
        }))
        .unwrap();
        assert_eq!(opts.min_uptime, 2000);
        assert_eq!(opts.kill_timeout, 500);
    }

    #[test]
    fn pre_start_tasks_accept_names_and_many_commands() {
        let opts: StartOptions = serde_json::from_value(json!({
            "script": "a.js",
            "pre_start_tasks": [
                "bun install",
                { "name": "build", "commands": ["bun run lint", "bun run build"] },
                { "name": "test", "command": "bun test" }
            ]
        }))
        .unwrap();
        assert_eq!(opts.pre_start_tasks.len(), 3);
        assert_eq!(opts.pre_start_tasks[0].name, None);
        assert_eq!(opts.pre_start_tasks[0].commands, vec!["bun install"]);
        assert_eq!(opts.pre_start_tasks[1].name.as_deref(), Some("build"));
        assert_eq!(
            opts.pre_start_tasks[1].commands,
            vec!["bun run lint", "bun run build"]
        );
        assert_eq!(opts.pre_start_tasks[2].label(), Some("test"));
        assert_eq!(opts.pre_start_tasks[2].commands, vec!["bun test"]);

        let opts: StartOptions = serde_json::from_value(json!({
            "script": "a.js",
            "pre_start_tasks": "bun run build"
        }))
        .unwrap();
        assert_eq!(opts.pre_start_tasks[0].commands, vec!["bun run build"]);
        assert_eq!(opts.pre_start_tasks[0].label(), Some("bun run build"));

        let opts: StartOptions = serde_json::from_value(json!({
            "script": "a.js",
            "pre_start_tasks": { "name": "build", "commands": "bun run build" }
        }))
        .unwrap();
        assert_eq!(opts.pre_start_tasks[0].label(), Some("build"));
        assert!(StartOptions::default().pre_start_tasks.is_empty());
    }

    #[test]
    fn a_task_with_an_unknown_key_is_rejected() {
        let result = serde_json::from_value::<StartOptions>(json!({
            "script": "a.js",
            "pre_start_tasks": [{ "name": "build", "run": "bun run build" }]
        }));
        let error = result.unwrap_err().to_string();
        assert!(error.contains("unknown key `run`"), "{error}");
    }

    #[test]
    fn older_pre_start_keys_still_work() {
        for key in ["pre_start", "pre_start_task", "preStart", "preStartTasks"] {
            let opts: StartOptions = serde_json::from_value(json!({
                "script": "a.js",
                key: ["bun run build"]
            }))
            .unwrap();
            assert_eq!(
                opts.pre_start_tasks[0].commands,
                vec!["bun run build"],
                "{key}"
            );
        }
    }

    #[test]
    fn post_tasks_share_the_task_shapes() {
        let opts: StartOptions = serde_json::from_value(json!({
            "script": "a.js",
            "post_tasks": [
                { "name": "notify", "commands": ["echo done", "echo bye"] },
                "echo bye"
            ]
        }))
        .unwrap();
        assert_eq!(opts.post_tasks.len(), 2);
        assert_eq!(opts.post_tasks[0].label(), Some("notify"));
        assert_eq!(opts.post_tasks[0].commands.len(), 2);
        assert_eq!(opts.post_tasks[1].commands, vec!["echo bye"]);

        let error = serde_json::from_value::<StartOptions>(json!({
            "script": "a.js",
            "post_tasks": [{ "schedule": "* * * * *", "commands": "echo" }]
        }))
        .unwrap_err()
        .to_string();
        assert!(error.contains("only `cron_tasks`"), "{error}");
    }

    #[test]
    fn cron_tasks_need_a_valid_schedule() {
        let opts: StartOptions = serde_json::from_value(json!({
            "script": "a.js",
            "cron_tasks": [
                { "name": "backup", "schedule": "*/5 * * * *", "commands": "bun run backup" }
            ]
        }))
        .unwrap();
        assert_eq!(opts.cron_tasks[0].schedule.as_deref(), Some("*/5 * * * *"));
        assert_eq!(opts.cron_tasks[0].label(), Some("backup"));

        let error = serde_json::from_value::<StartOptions>(json!({
            "script": "a.js",
            "cron_tasks": ["bun run backup"]
        }))
        .unwrap_err()
        .to_string();
        assert!(error.contains("needs a `schedule`"), "{error}");

        let error = serde_json::from_value::<StartOptions>(json!({
            "script": "a.js",
            "cron_tasks": [{ "schedule": "every 5", "commands": "bun run backup" }]
        }))
        .unwrap_err()
        .to_string();
        assert!(error.contains("cron expression"), "{error}");
        assert!(StartOptions::default().cron_tasks.is_empty());
    }

    #[test]
    fn unknown_keys_warn() {
        let mut opts: StartOptions = serde_json::from_value(json!({
            "script": "a.js",
            "totally_unknown": 1,
            "env_production": { "A": "b" }
        }))
        .unwrap();
        let warnings = opts.normalize();
        assert_eq!(warnings, vec!["unknown option `totally_unknown` ignored"]);
    }

    #[test]
    fn restart_delay_defaults_to_one_second() {
        assert_eq!(
            StartOptions::new("a.js").restart_delay,
            DEFAULT_RESTART_DELAY_MS
        );
        // An ecosystem entry that does not name the key gets the default too.
        let opts: StartOptions = serde_json::from_str(r#"{"script":"a.js"}"#).unwrap();
        assert_eq!(opts.restart_delay, DEFAULT_RESTART_DELAY_MS);
        // An explicit value wins; 0 means restart at once.
        let opts: StartOptions =
            serde_json::from_str(r#"{"script":"a.js","restart_delay":0}"#).unwrap();
        assert_eq!(opts.restart_delay, 0);
    }

    #[test]
    fn names_derive_from_script() {
        let mut opts = StartOptions::new("./build/worker.py");
        opts.normalize();
        assert_eq!(opts.app_name(), "worker");
    }

    #[test]
    fn global_config_lookup_and_rotation() {
        let mut cfg = GlobalConfig::default();
        cfg.set("ferrite:sample_interval", json!("250"));
        cfg.set("ferrite-logrotate:max_size", json!("1M"));
        cfg.set("ferrite-logrotate:retain", json!(5));
        assert_eq!(cfg.sample_interval_ms(), 250);
        let rot = cfg.rotation();
        assert_eq!(rot.max_size, 1024 * 1024);
        assert_eq!(rot.retain, 5);
        assert!(rot.enabled);
    }

    #[test]
    fn web_is_enabled_by_default_and_can_be_disabled() {
        let mut cfg = GlobalConfig::default();
        assert!(cfg.web_enabled());

        cfg.set("web:enabled", json!(false));
        assert!(!cfg.web_enabled());

        cfg.set("web:enabled", json!("off"));
        assert!(!cfg.web_enabled());

        cfg.set("web:enabled", json!(true));
        assert!(cfg.web_enabled());
    }
}
