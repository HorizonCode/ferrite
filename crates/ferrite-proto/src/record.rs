//! Process records and states as shown by `fe list` / `fe jlist`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::config::{ComposeSpec, ContainerSpec, ExecMode, HealthKind, Task};

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProcStatus {
    #[serde(rename = "launching")]
    Launching,
    /// The container engine is building an image.
    #[serde(rename = "building")]
    Building,
    /// The container engine is pulling an image.
    #[serde(rename = "pulling")]
    Pulling,
    #[serde(rename = "online")]
    Online,
    #[serde(rename = "stopping")]
    Stopping,
    #[default]
    #[serde(rename = "stopped")]
    Stopped,
    #[serde(rename = "errored")]
    Errored,
    #[serde(rename = "one-launch-status")]
    OneLaunchStatus,
}

impl ProcStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            ProcStatus::Launching => "launching",
            ProcStatus::Building => "building",
            ProcStatus::Pulling => "pulling",
            ProcStatus::Online => "online",
            ProcStatus::Stopping => "stopping",
            ProcStatus::Stopped => "stopped",
            ProcStatus::Errored => "errored",
            ProcStatus::OneLaunchStatus => "one-launch-status",
        }
    }

    pub fn is_running(&self) -> bool {
        matches!(
            self,
            ProcStatus::Online | ProcStatus::Launching | ProcStatus::Building | ProcStatus::Pulling
        )
    }
}

impl std::fmt::Display for ProcStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct VcsInfo {
    pub branch: Option<String>,
    pub revision: Option<String>,
    pub remote: Option<String>,
    pub dirty: bool,
    pub last_commit: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct HistorySample {
    pub cpu: f64,
    pub memory: u64,
}

/// The result of the last health check.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HealthStatus {
    #[default]
    Unknown,
    Healthy,
    Unhealthy,
}

impl HealthStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            HealthStatus::Unknown => "unknown",
            HealthStatus::Healthy => "healthy",
            HealthStatus::Unhealthy => "unhealthy",
        }
    }
}

/// Live health of one app: the target, the counters and the last error.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct HealthReport {
    pub status: HealthStatus,
    pub kind: HealthKind,
    pub target: String,
    pub checks: u64,
    pub failures: u32,
    /// Restarts caused by failed checks since the last healthy result.
    pub restarts: u32,
    pub last_check_at: i64,
    pub last_ok_at: Option<i64>,
    pub detail: Option<String>,
}

/// One module of an app, as the app declares it and as it runs now.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ModuleRecord {
    pub name: String,
    pub script: String,
    /// Arguments for the module script.
    #[serde(default)]
    pub args: Vec<String>,
    /// Extra environment keys of this module only.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    pub enabled: bool,
    /// `stopped` when the module is off or not running.
    pub status: ProcStatus,
    pub pid: Option<u32>,
    pub restarts: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProcessRecord {
    pub id: i64,
    pub name: String,
    pub namespace: String,
    pub pid: Option<u32>,
    pub pids: Vec<u32>,
    pub status: ProcStatus,
    pub restart_count: u32,
    pub unstable_restarts: u32,
    /// Epoch milliseconds of the next automatic restart, while one is pending.
    pub next_restart_at: Option<i64>,
    pub created_at: i64,
    pub uptime: u64,
    pub cpu: f64,
    pub memory: u64,

    pub exec_mode: ExecMode,
    pub script: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub interpreter: Option<String>,
    pub interpreter_args: Vec<String>,
    pub env: BTreeMap<String, String>,

    pub out_log_path: String,
    pub err_log_path: String,
    pub pid_path: String,
    pub version: Option<String>,
    pub vcs: Option<VcsInfo>,
    pub watching: bool,
    pub instances: i64,
    pub module: bool,

    /// The modules that run for this app, with their live status.
    pub modules: Vec<ModuleRecord>,

    pub autostart: bool,
    pub autorestart: bool,
    pub max_restarts: u32,
    pub min_uptime: u64,
    pub restart_delay: u64,
    pub exp_backoff_restart_delay: Option<u64>,
    pub max_memory_restart: Option<String>,
    pub cron_restart: Option<String>,
    pub kill_timeout: u64,
    pub treekill: bool,
    pub watch: bool,
    pub ignore_watch: Vec<String>,
    pub listen_timeout: u64,
    pub wait_ready: bool,
    pub shutdown_with_message: bool,
    pub pre_start_tasks: Vec<Task>,
    pub post_tasks: Vec<Task>,
    pub cron_tasks: Vec<Task>,
    /// Label of the task that is running now, when one is.
    pub current_task: Option<String>,
    /// The last health check, when the app has one.
    pub health: Option<HealthReport>,
    pub user: Option<String>,

    pub exit_code: Option<i32>,
    pub exit_signal: Option<String>,
    pub history: Vec<HistorySample>,

    /// Set for container apps and container groups.
    pub containers: Vec<ContainerSpec>,

    /// Set for Compose apps.
    pub compose: Option<ComposeSpec>,
}

impl ProcessRecord {
    pub fn status_str(&self) -> &'static str {
        self.status.as_str()
    }

    pub fn uptime_text(&self) -> String {
        crate::util::format_uptime(self.uptime)
    }

    pub fn memory_text(&self) -> String {
        crate::util::format_bytes(self.memory)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_serializes_like_pm2() {
        let json = serde_json::to_string(&ProcStatus::OneLaunchStatus).unwrap();
        assert_eq!(json, "\"one-launch-status\"");
        assert_eq!(ProcStatus::Online.as_str(), "online");
        assert_eq!(ProcStatus::Building.as_str(), "building");
        assert_eq!(ProcStatus::Pulling.as_str(), "pulling");
        assert!(ProcStatus::Online.is_running());
        assert!(ProcStatus::Building.is_running());
        assert!(ProcStatus::Pulling.is_running());
        assert!(!ProcStatus::Stopped.is_running());
    }

    #[test]
    fn record_round_trips_with_all_spec_fields() {
        let rec = ProcessRecord {
            id: 2,
            name: "api".into(),
            namespace: "default".into(),
            pid: Some(1234),
            status: ProcStatus::Online,
            exec_mode: ExecMode::Cluster,
            script: "server.js".into(),
            cwd: "/srv/app".into(),
            out_log_path: "/home/u/.ferrite/logs/api-out.log".into(),
            err_log_path: "/home/u/.ferrite/logs/api-error.log".into(),
            pid_path: "/home/u/.ferrite/pids/api-2.pid".into(),
            version: Some("1.2.3".into()),
            vcs: Some(VcsInfo {
                branch: Some("main".into()),
                revision: Some("abc".into()),
                ..Default::default()
            }),
            max_memory_restart: Some("300M".into()),
            ..Default::default()
        };
        let json = serde_json::to_string(&rec).unwrap();
        let back: ProcessRecord = serde_json::from_str(&json).unwrap();
        assert_eq!(back.name, "api");
        assert_eq!(back.vcs.unwrap().branch.as_deref(), Some("main"));
        for field in [
            "restart_count",
            "unstable_restarts",
            "next_restart_at",
            "created_at",
            "uptime",
            "cpu",
            "memory",
            "interpreter",
            "interpreter_args",
            "env",
            "pid_path",
            "watching",
            "exec_mode",
            "script",
            "args",
            "cwd",
        ] {
            assert!(json.contains(&format!("\"{field}\"")), "missing {field}");
        }
    }
}
