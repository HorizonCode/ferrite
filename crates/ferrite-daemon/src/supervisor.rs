//! The per-app supervisor: launch, restart policy, log pumping, watching,
//! cron restarts, scaling and graceful stop.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ferrite_assets::CONTROL_SENTINEL;
use ferrite_proto::config::{StartOptions, Task};
use ferrite_proto::cron::CronExpr;
use ferrite_proto::events::Event;
use ferrite_proto::paths::Paths;
use ferrite_proto::record::{HealthReport, HealthStatus, HistorySample, ProcStatus};
use ferrite_proto::util::{format_date, now_ms};
use serde_json::Value;
use tokio::io::AsyncWriteExt;
use tokio::sync::{Mutex, RwLock, broadcast, mpsc, oneshot};

use crate::container;
use crate::health;
use crate::logs::LogRegistry;
use crate::proc;
pub use crate::proc::uses_ipc;
use crate::watch::{self, WatchConfig};

/// A task must finish within this time, so a hung build cannot block stop and
/// restart messages forever.
const TASK_TIMEOUT: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone, Copy)]
pub struct Exit {
    pub pid: u32,
    pub code: Option<i32>,
    pub signal: Option<i32>,
}

pub enum Ctl {
    Stop {
        reply: oneshot::Sender<()>,
    },
    Restart {
        env: Option<BTreeMap<String, String>>,
        reply: oneshot::Sender<()>,
    },
    Reload {
        graceful: bool,
        env: Option<BTreeMap<String, String>>,
        reply: oneshot::Sender<()>,
    },
    Scale {
        spec: String,
        reply: oneshot::Sender<Result<usize, String>>,
    },
    Reset {
        reply: oneshot::Sender<()>,
    },
    Signal {
        sig: i32,
        reply: oneshot::Sender<Result<(), String>>,
    },
    Send {
        message: String,
        reply: oneshot::Sender<Result<(), String>>,
    },
    Broadcast {
        message: String,
        reply: oneshot::Sender<Result<(), String>>,
    },
    Trigger {
        action: String,
        params: Value,
        reply: oneshot::Sender<Result<Value, String>>,
    },
    Delete {
        reply: oneshot::Sender<()>,
    },
}

pub enum Internal {
    FileChanged,
    MemoryLimit,
    CronRestart,
    /// The cron task at this index of `cron_tasks` is due.
    CronTask(usize),
    Wrapper(Value),
    /// A container engine reported a startup phase.
    Phase(Phase),
    /// A health check finished.
    HealthProbe {
        ok: bool,
        detail: Option<String>,
    },
}

/// Startup phases reported by a container engine.
#[derive(Clone, Copy, Debug)]
pub enum Phase {
    Building,
    Pulling,
    Starting,
}

/// The key used for the background run of `post_tasks` in [`TaskRuns`].
const POST_TASKS_KEY: usize = usize::MAX;

/// The key of every task list with a run in progress, so one task never runs
/// twice at the same time. Cron tasks use their index; post-start tasks use
/// [`POST_TASKS_KEY`].
#[derive(Clone, Default)]
pub struct TaskRuns(Arc<Mutex<HashSet<usize>>>);

impl TaskRuns {
    /// Mark a run of `key` as started. `false` means a run is still going.
    async fn begin(&self, key: usize) -> bool {
        self.0.lock().await.insert(key)
    }

    async fn end(&self, key: usize) {
        self.0.lock().await.remove(&key);
    }
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub status: ProcStatus,
    pub pid: Option<u32>,
    pub pids: Vec<u32>,
    pub restart_count: u32,
    pub unstable_restarts: u32,
    /// Epoch milliseconds of the next automatic start, while one is pending.
    pub next_restart_at: Option<i64>,
    pub created_at: i64,
    pub started_at: Option<Instant>,
    pub cpu: f64,
    pub memory: u64,
    pub exit_code: Option<i32>,
    pub exit_signal: Option<String>,
    pub out_log: PathBuf,
    pub err_log: PathBuf,
    pub pid_path: PathBuf,
    pub history: Vec<HistorySample>,
    pub wrapper_pid: Option<u32>,
    pub last_start: Option<Instant>,
    /// Desired instance count after a runtime `scale`; `None` means use the
    /// start options.
    pub instances: Option<usize>,
    /// Running containers of a container app or group.
    pub containers: Vec<container::Runtime>,
    /// Running Compose project, when the app is a compose file.
    pub compose: Option<container::ComposeRuntime>,
    /// Label of the pre-start task that is running now.
    pub current_task: Option<String>,
    /// Live health of an app with a `health_check`.
    pub health: Option<HealthReport>,
    /// Health restarts since the last healthy result. Kept across starts, so a
    /// check that keeps failing cannot restart the app forever.
    pub health_restarts: u32,
}

impl Default for Snapshot {
    fn default() -> Self {
        Snapshot {
            status: ProcStatus::Stopped,
            pid: None,
            pids: Vec::new(),
            restart_count: 0,
            unstable_restarts: 0,
            next_restart_at: None,
            created_at: now_ms(),
            started_at: None,
            cpu: 0.0,
            memory: 0,
            exit_code: None,
            exit_signal: None,
            out_log: PathBuf::new(),
            err_log: PathBuf::new(),
            pid_path: PathBuf::new(),
            history: Vec::new(),
            wrapper_pid: None,
            last_start: None,
            instances: None,
            containers: Vec::new(),
            compose: None,
            current_task: None,
            health: None,
            health_restarts: 0,
        }
    }
}

struct Running {
    pid: u32,
    stdin: Option<tokio::process::ChildStdin>,
    started: Instant,
    is_wrapper: bool,
}

pub struct Supervisor {
    pub id: i64,
    pub opts: StartOptions,
    pub namespace: String,
    pub paths: Paths,
    pub events: broadcast::Sender<Event>,
    pub snap: Arc<RwLock<Snapshot>>,
    pub shutdown: broadcast::Receiver<()>,
    pub logs: Arc<LogRegistry>,
    pub wrapper_path: PathBuf,
    pub selected_env: Option<String>,
    pub env_display: BTreeMap<String, String>,
    /// True for Node cluster apps: one wrapper primary owns all workers.
    pub node_cluster: bool,
    /// Set by `run` so spawned log pumps can forward wrapper control lines.
    pub int_tx: Option<mpsc::Sender<Internal>>,
    /// Task lists that have a background run in progress.
    pub task_runs: TaskRuns,
}

enum Action {
    Ctl(Ctl),
    Internal(Internal),
    Exit(Exit),
    Timer,
    TriggerTimeout,
    Shutdown,
}

/// What a health result asks the supervisor to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HealthAction {
    None,
    Restart,
    GiveUp,
}

/// The counters and the decision after one probe. A health restart counts
/// against `max_restarts`, so a failing check cannot loop forever.
fn health_step(
    ok: bool,
    failures: u32,
    restarts: u32,
    retries: u32,
    max_restarts: u32,
    restart: bool,
) -> (u32, u32, HealthAction) {
    if ok {
        return (0, 0, HealthAction::None);
    }
    let failures = failures + 1;
    if !restart || failures < retries {
        return (failures, restarts, HealthAction::None);
    }
    if restarts >= max_restarts {
        return (failures, restarts, HealthAction::GiveUp);
    }
    (failures, restarts + 1, HealthAction::Restart)
}

async fn sleep_until_opt(deadline: Option<Instant>) {
    match deadline {
        Some(d) => tokio::time::sleep_until(tokio::time::Instant::from_std(d)).await,
        None => std::future::pending::<()>().await,
    }
}

impl Supervisor {
    fn name(&self) -> String {
        self.opts.app_name()
    }

    fn event(
        &self,
        name: &str,
        pid: Option<u32>,
        code: Option<i32>,
        signal: Option<String>,
        message: Option<String>,
    ) {
        let _ = self.events.send(Event::Process {
            id: self.id,
            name: self.name(),
            event: name.to_string(),
            pid,
            code,
            signal,
            message,
        });
    }

    async fn set_status(&self, status: ProcStatus, pid: Option<u32>) {
        {
            let mut snap = self.snap.write().await;
            snap.status = status;
            snap.current_task = None;
            match status {
                ProcStatus::Stopped | ProcStatus::Errored => {
                    snap.pid = None;
                    snap.pids.clear();
                    snap.started_at = None;
                    snap.cpu = 0.0;
                    snap.memory = 0;
                }
                ProcStatus::Online
                | ProcStatus::Launching
                | ProcStatus::Building
                | ProcStatus::Pulling
                | ProcStatus::OneLaunchStatus => {
                    if let Some(pid) = pid {
                        snap.pid = Some(pid);
                    }
                }
                ProcStatus::Stopping => {}
            }
            match status {
                ProcStatus::Online => {
                    let restarts = snap.health_restarts;
                    snap.health = self.opts.health_check.as_ref().map(|check| HealthReport {
                        kind: check.kind,
                        target: check.target(),
                        restarts,
                        ..Default::default()
                    });
                }
                ProcStatus::Stopped | ProcStatus::Errored => snap.health = None,
                _ => {}
            }
        }
        let event = match status {
            ProcStatus::Online => "online",
            ProcStatus::Stopped => "stop",
            ProcStatus::Errored => "error",
            ProcStatus::Stopping => "stopping",
            ProcStatus::Launching => "launching",
            ProcStatus::Building => "building",
            ProcStatus::Pulling => "pulling",
            ProcStatus::OneLaunchStatus => "one-launch-status",
        };
        self.event(event, pid, None, None, None);
    }

    /// Write a supervisor message into the app's error log.
    async fn log_internal(&self, message: &str) {
        log_internal_line(&self.paths, &self.snap, &self.logs, &self.name(), message).await;
    }

    /// Apply one probe result and decide what to do next.
    async fn record_health(&self, ok: bool, detail: Option<String>) -> HealthAction {
        let Some(check) = self.opts.health_check.clone() else {
            return HealthAction::None;
        };
        let retries = check.retries.max(1);
        let target = check.target();
        let mut recovered = false;
        let (failures, restarts, action) = {
            let mut snap = self.snap.write().await;
            let mut restarts = snap.health_restarts;
            // Both are set by the inner block on every path.
            let action;
            let failures;
            {
                let report = snap.health.get_or_insert_with(|| HealthReport {
                    kind: check.kind,
                    target: target.clone(),
                    restarts,
                    ..Default::default()
                });
                report.checks += 1;
                report.last_check_at = now_ms();
                if ok {
                    recovered = report.status == HealthStatus::Unhealthy;
                }
                let (new_failures, new_restarts, step) = health_step(
                    ok,
                    report.failures,
                    restarts,
                    retries,
                    self.opts.max_restarts,
                    check.restart,
                );
                failures = new_failures;
                restarts = new_restarts;
                action = step;
                if ok {
                    report.status = HealthStatus::Healthy;
                    report.failures = 0;
                    report.last_ok_at = Some(report.last_check_at);
                    report.detail = None;
                } else {
                    report.status = HealthStatus::Unhealthy;
                    report.failures = new_failures;
                    report.detail = detail.clone();
                }
                report.restarts = restarts;
            }
            snap.health_restarts = restarts;
            (failures, restarts, action)
        };
        if recovered {
            self.log_internal(&format!("health check for {target} recovered"))
                .await;
        } else if failures == 1 || failures == retries {
            let error = detail.clone().unwrap_or_default();
            self.log_internal(&format!("health check for {target} failed: {error}"))
                .await;
        }
        match action {
            HealthAction::Restart => {
                self.log_internal(&format!(
                    "health check failed {failures} times, restarting ({restarts}/{})",
                    self.opts.max_restarts
                ))
                .await;
                self.event(
                    "health-failed",
                    None,
                    None,
                    None,
                    Some(detail.unwrap_or_default()),
                );
            }
            HealthAction::GiveUp => {
                self.log_internal(&format!(
                    "health check failed {failures} times and {restarts} restarts did not help, giving up"
                ))
                .await;
                self.event(
                    "health-failed",
                    None,
                    None,
                    None,
                    Some(detail.unwrap_or_default()),
                );
            }
            HealthAction::None => {}
        }
        action
    }

    /// App environment plus the secrets the app asks for.
    fn merged_env(&self, selected: Option<&str>) -> BTreeMap<String, String> {
        let mut env = self.opts.merge_env(selected);
        if !self.opts.secrets.is_empty() {
            env.extend(ferrite_proto::secrets::load_selected(
                &self.paths,
                &self.opts.secrets,
            ));
        }
        env
    }

    /// App environment plus the keys of `--reload-env`, for the tasks.
    fn task_env(&self, env_extra: Option<&BTreeMap<String, String>>) -> BTreeMap<String, String> {
        let mut env = self.merged_env(self.selected_env.as_deref());
        if let Some(extra) = env_extra {
            env.extend(
                extra
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone())),
            );
        }
        env
    }

    async fn run_tasks(
        &self,
        label: &str,
        tasks: &[Task],
        env: &BTreeMap<String, String>,
    ) -> Result<(), String> {
        run_task_list(
            &self.opts,
            &self.paths,
            &self.snap,
            &self.logs,
            label,
            tasks,
            env,
        )
        .await
    }

    /// Run a task list off the supervisor loop, so a slow task never delays a
    /// stop or restart. A failure goes to the error log and the event stream;
    /// the app keeps running.
    fn spawn_tasks(
        &self,
        key: usize,
        label: &'static str,
        tasks: Vec<Task>,
        env: BTreeMap<String, String>,
    ) {
        let app = self.name();
        let id = self.id;
        let opts = self.opts.clone();
        let paths = self.paths.clone();
        let snap = self.snap.clone();
        let logs = self.logs.clone();
        let events = self.events.clone();
        let runs = self.task_runs.clone();
        tokio::spawn(async move {
            if let Err(error) =
                run_task_list(&opts, &paths, &snap, &logs, label, &tasks, &env).await
            {
                log_internal_line(&paths, &snap, &logs, &app, &error).await;
                let _ = events.send(Event::Process {
                    id,
                    name: app,
                    event: "error".to_string(),
                    pid: None,
                    code: None,
                    signal: None,
                    message: Some(error),
                });
            }
            runs.end(key).await;
        });
    }

    fn log_prefix(&self) -> Option<String> {
        if let Some(fmt) = &self.opts.log_date_format {
            return Some(fmt.clone());
        }
        if self.opts.time {
            return Some("YYYY-MM-DD HH:mm:ss.SSS".to_string());
        }
        None
    }

    fn instance_log_paths(&self, instance: usize, instances: usize) -> (PathBuf, PathBuf) {
        if let Some(combined) = &self.opts.log_file {
            if !combined.is_empty() {
                let cwd = proc::resolve_cwd(&self.opts);
                let p = ferrite_proto::util::resolve_path(&cwd, combined);
                return (p.clone(), p);
            }
        }
        let cwd = proc::resolve_cwd(&self.opts);
        let per_instance = self.opts.exec_mode.is_cluster()
            && !self.node_cluster
            && instances > 1
            && !self.opts.merge_logs;
        let default_suffix = if per_instance { Some(instance) } else { None };
        let (def_out, def_err) = self.paths.log_paths(&self.name(), default_suffix);
        let out = match &self.opts.out_file {
            Some(f) if !f.is_empty() => ferrite_proto::util::resolve_path(&cwd, f),
            _ => def_out,
        };
        let err = match &self.opts.error_file {
            Some(f) if !f.is_empty() => ferrite_proto::util::resolve_path(&cwd, f),
            _ => def_err,
        };
        (out, err)
    }

    pub async fn run(
        mut self,
        mut ctl: mpsc::Receiver<Ctl>,
        int_tx: mpsc::Sender<Internal>,
        mut int_rx: mpsc::Receiver<Internal>,
    ) {
        let (exit_tx, mut exit_rx) = mpsc::channel::<Exit>(128);
        self.int_tx = Some(int_tx.clone());

        let mut running: Vec<Running> = Vec::new();
        let mut next_start: Option<Instant> = None;
        let mut backoff_attempt: u32 = 0;
        let mut trigger_reply: Option<oneshot::Sender<Result<Value, String>>> = None;
        let mut trigger_deadline: Option<Instant> = None;

        // File watcher.
        if self.opts.watch.is_on() {
            let cwd = proc::resolve_cwd(&self.opts);
            let roots: Vec<PathBuf> = self
                .opts
                .watch
                .paths()
                .into_iter()
                .map(|p| ferrite_proto::util::resolve_path(&cwd, &p))
                .collect();
            let mut ignore = vec![
                "node_modules".to_string(),
                ".git".to_string(),
                ".svg".to_string(),
                "*.log".to_string(),
                self.paths.logs_dir().to_string_lossy().to_string(),
                self.paths.pids_dir().to_string_lossy().to_string(),
            ];
            ignore.extend(self.opts.ignore_watch.iter().cloned());
            let cfg = WatchConfig {
                roots,
                ignore,
                delay: Duration::from_millis(self.opts.watch_delay.max(50)),
                extensions: self.opts.ext.clone(),
            };
            tokio::spawn(watch::run(cfg, int_tx.clone()));
        }

        // Cron restart.
        if let Some(expr) = self.opts.cron_restart.clone() {
            tokio::spawn(cron_loop(expr, int_tx.clone()));
        }

        // Cron tasks: each one keeps its own timer.
        for (index, task) in self.opts.cron_tasks.iter().enumerate() {
            if let Some(schedule) = task.schedule.clone() {
                tokio::spawn(cron_task_loop(schedule, index, int_tx.clone()));
            }
        }

        // Health checks probe only while the app is online.
        if let Some(check) = self.opts.health_check.clone() {
            health::spawn(
                check,
                proc::resolve_cwd(&self.opts),
                self.snap.clone(),
                int_tx.clone(),
            );
        }

        self.start_all(&mut running, &exit_tx, &mut int_rx, None)
            .await;

        loop {
            let action = tokio::select! {
                biased;
                _ = self.shutdown.recv() => Action::Shutdown,
                maybe = ctl.recv() => match maybe { Some(m) => Action::Ctl(m), None => Action::Shutdown },
                maybe = int_rx.recv() => match maybe { Some(m) => Action::Internal(m), None => Action::Shutdown },
                maybe = exit_rx.recv() => match maybe { Some(m) => Action::Exit(m), None => Action::Shutdown },
                _ = sleep_until_opt(next_start) => Action::Timer,
                _ = sleep_until_opt(trigger_deadline) => Action::TriggerTimeout,
            };

            match action {
                Action::Shutdown => {
                    self.stop_all(&mut running, &mut exit_rx).await;
                    break;
                }
                Action::TriggerTimeout => {
                    trigger_deadline = None;
                    if let Some(reply) = trigger_reply.take() {
                        let _ = reply.send(Err("trigger timed out".into()));
                    }
                }
                Action::Timer => {
                    next_start = None;
                    // A restart cancels any trigger still waiting on the old
                    // process; resolve it instead of leaving the caller stuck.
                    if let Some(reply) = trigger_reply.take() {
                        let _ =
                            reply.send(Err("app restarted before answering the trigger".into()));
                    }
                    trigger_deadline = None;
                    self.start_all(&mut running, &exit_tx, &mut int_rx, None)
                        .await;
                }
                Action::Internal(internal) => match internal {
                    Internal::FileChanged => {
                        self.log_internal("file change detected, restarting").await;
                        self.restart(&mut running, &mut exit_rx, &exit_tx, &mut int_rx, None)
                            .await;
                    }
                    Internal::MemoryLimit => {
                        self.log_internal("memory limit exceeded, restarting").await;
                        self.event("memory-restart", None, None, None, None);
                        self.restart(&mut running, &mut exit_rx, &exit_tx, &mut int_rx, None)
                            .await;
                    }
                    Internal::HealthProbe { ok, detail } => {
                        match self.record_health(ok, detail).await {
                            HealthAction::Restart => {
                                self.restart(
                                    &mut running,
                                    &mut exit_rx,
                                    &exit_tx,
                                    &mut int_rx,
                                    None,
                                )
                                .await;
                            }
                            HealthAction::GiveUp => {
                                // Keep the report after the stop, so `fe
                                // describe` still shows why the app gave up.
                                let health = self.snap.read().await.health.clone();
                                self.stop_all(&mut running, &mut exit_rx).await;
                                self.set_status(ProcStatus::Errored, None).await;
                                self.snap.write().await.health = health;
                            }
                            HealthAction::None => {}
                        }
                    }
                    Internal::CronRestart => {
                        self.log_internal("cron restart triggered").await;
                        self.restart(&mut running, &mut exit_rx, &exit_tx, &mut int_rx, None)
                            .await;
                    }
                    Internal::CronTask(index) => {
                        // Tasks belong to a running app: a stopped app runs none.
                        if running.is_empty() {
                            continue;
                        }
                        let Some(task) = self.opts.cron_tasks.get(index).cloned() else {
                            continue;
                        };
                        if !self.task_runs.begin(index).await {
                            let label = task.label().unwrap_or_default();
                            self.log_internal(&format!(
                                "cron task `{label}` is still running; this run is skipped"
                            ))
                            .await;
                            continue;
                        }
                        let env = self.task_env(None);
                        self.spawn_tasks(index, "cron", vec![task], env);
                    }
                    Internal::Wrapper(value) => {
                        let kind = value.get("t").and_then(|v| v.as_str()).unwrap_or("");
                        match kind {
                            "msg" => {
                                let data = value.get("data").cloned().unwrap_or(Value::Null);
                                if data.get("type").and_then(|v| v.as_str()) == Some("ready") {
                                    let mut snap = self.snap.write().await;
                                    snap.status = ProcStatus::Online;
                                }
                                let _ = self.events.send(Event::Msg {
                                    id: self.id,
                                    name: self.name(),
                                    data,
                                });
                            }
                            "trigger-reply" => {
                                trigger_deadline = None;
                                if let Some(reply) = trigger_reply.take() {
                                    let error = value
                                        .get("error")
                                        .and_then(|v| v.as_str())
                                        .map(str::to_string);
                                    match error {
                                        Some(e) => {
                                            let _ = reply.send(Err(e));
                                        }
                                        None => {
                                            let _ = reply.send(Ok(value
                                                .get("data")
                                                .cloned()
                                                .unwrap_or(Value::Null)));
                                        }
                                    }
                                }
                            }
                            "wrapper" => {
                                if let Some(pid) = value.get("childPid").and_then(|v| v.as_u64()) {
                                    self.snap.write().await.wrapper_pid = Some(pid as u32);
                                }
                            }
                            "error" => {
                                if let Some(message) = value.get("message").and_then(|v| v.as_str())
                                {
                                    self.log_internal(message).await;
                                }
                            }
                            _ => {}
                        }
                    }
                    Internal::Phase(phase) => {
                        let status = match phase {
                            Phase::Building => ProcStatus::Building,
                            Phase::Pulling => ProcStatus::Pulling,
                            Phase::Starting => ProcStatus::Launching,
                        };
                        // Only refine a startup status; once the app is online
                        // or stopping, engine chatter must not change it.
                        let startup = {
                            let snap = self.snap.read().await;
                            matches!(
                                snap.status,
                                ProcStatus::Launching | ProcStatus::Building | ProcStatus::Pulling
                            )
                        };
                        if startup {
                            self.set_status(status, None).await;
                        }
                    }
                },
                Action::Exit(exit) => {
                    let index = running.iter().position(|r| r.pid == exit.pid);
                    let Some(index) = index else { continue };
                    let child = running.remove(index);
                    let uptime = child.started.elapsed();
                    self.record_exit(&exit).await;
                    if running.is_empty() {
                        self.on_all_exited(
                            uptime,
                            exit.code,
                            &mut next_start,
                            &mut backoff_attempt,
                        )
                        .await;
                    } else if self.opts.is_group() {
                        // One container of the group died: stop the rest so the
                        // whole group restarts together.
                        self.log_internal("a group member exited, stopping the group")
                            .await;
                        self.stop_all(&mut running, &mut exit_rx).await;
                        self.on_all_exited(
                            uptime,
                            exit.code,
                            &mut next_start,
                            &mut backoff_attempt,
                        )
                        .await;
                    }
                }
                Action::Ctl(msg) => match msg {
                    Ctl::Stop { reply } => {
                        self.stop_all(&mut running, &mut exit_rx).await;
                        let _ = reply.send(());
                    }
                    Ctl::Delete { reply } => {
                        self.stop_all(&mut running, &mut exit_rx).await;
                        let _ = reply.send(());
                        break;
                    }
                    Ctl::Restart { env, reply } => {
                        // A manual restart gets a fresh health budget.
                        self.snap.write().await.health_restarts = 0;
                        self.restart(&mut running, &mut exit_rx, &exit_tx, &mut int_rx, env)
                            .await;
                        let _ = reply.send(());
                    }
                    Ctl::Reload {
                        graceful,
                        env,
                        reply,
                    } => {
                        self.reload(
                            &mut running,
                            &mut exit_rx,
                            &exit_tx,
                            &mut int_rx,
                            graceful,
                            env,
                        )
                        .await;
                        let _ = reply.send(());
                    }
                    Ctl::Scale { spec, reply } => {
                        let result = self
                            .scale(&mut running, &spec, &exit_tx, &mut exit_rx, &mut int_rx)
                            .await;
                        let _ = reply.send(result);
                    }
                    Ctl::Reset { reply } => {
                        {
                            let mut snap = self.snap.write().await;
                            snap.restart_count = 0;
                            snap.unstable_restarts = 0;
                            snap.next_restart_at = None;
                            snap.created_at = now_ms();
                            snap.exit_code = None;
                            snap.exit_signal = None;
                            snap.history.clear();
                            snap.health_restarts = 0;
                            if let Some(report) = snap.health.as_mut() {
                                report.failures = 0;
                                report.restarts = 0;
                            }
                        }
                        let _ = reply.send(());
                    }
                    Ctl::Signal { sig, reply } => {
                        let mut result = Err("app is not running".to_string());
                        for child in &running {
                            if proc::signal(child.pid, sig) {
                                result = Ok(());
                            }
                        }
                        let _ = reply.send(result);
                    }
                    Ctl::Send { message, reply } => {
                        if self.node_cluster && !running.is_empty() {
                            let _ = reply.send(Err(
                                "`send` writes to stdin, which Node cluster workers share; use \
                                 `fe trigger` for actions"
                                    .to_string(),
                            ));
                            continue;
                        }
                        let mut result = Err("app is not running".to_string());
                        if let Some(child) = running.first_mut() {
                            if let Some(stdin) = child.stdin.as_mut() {
                                // Wrapper apps read JSON control lines on stdin;
                                // the wrapper forwards the message to the app.
                                let line = if child.is_wrapper {
                                    format!(
                                        "{}\n",
                                        serde_json::json!({"cmd": "send", "message": message})
                                    )
                                } else {
                                    format!("{message}\n")
                                };
                                result = match stdin.write_all(line.as_bytes()).await {
                                    Ok(_) => {
                                        let _ = stdin.flush().await;
                                        Ok(())
                                    }
                                    Err(e) => Err(format!("cannot write to app stdin: {e}")),
                                };
                            } else {
                                result = Err("app has no writable stdin".to_string());
                            }
                        }
                        let _ = reply.send(result);
                    }
                    Ctl::Broadcast { message, reply } => {
                        let result = if running.is_empty() {
                            Err("app is not running".to_string())
                        } else if self.node_cluster {
                            // Cluster workers share stdin, so one line would be
                            // read by only one worker. Broadcast over the
                            // wrapper's IPC channel instead.
                            match running.first_mut() {
                                Some(child) if child.is_wrapper => {
                                    if let Some(stdin) = child.stdin.as_mut() {
                                        let line = format!(
                                            "{}\n",
                                            serde_json::json!({
                                                "cmd": "broadcast",
                                                "message": &message
                                            })
                                        );
                                        match stdin.write_all(line.as_bytes()).await {
                                            Ok(_) => {
                                                let _ = stdin.flush().await;
                                                Ok(())
                                            }
                                            Err(e) => {
                                                Err(format!("cannot write to app stdin: {e}"))
                                            }
                                        }
                                    } else {
                                        Err("app has no writable stdin".to_string())
                                    }
                                }
                                _ => Err("cluster app has no Node wrapper to broadcast through"
                                    .to_string()),
                            }
                        } else {
                            let mut delivered = 0usize;
                            let mut last_error = None;
                            for child in running.iter_mut() {
                                let line = if child.is_wrapper {
                                    format!(
                                        "{}\n",
                                        serde_json::json!({"cmd": "send", "message": &message})
                                    )
                                } else {
                                    format!("{message}\n")
                                };
                                let Some(stdin) = child.stdin.as_mut() else {
                                    continue;
                                };
                                match stdin.write_all(line.as_bytes()).await {
                                    Ok(_) => {
                                        let _ = stdin.flush().await;
                                        delivered += 1;
                                    }
                                    Err(e) => last_error = Some(e),
                                }
                            }
                            match (delivered, last_error) {
                                (0, Some(e)) => Err(format!("cannot write to app stdin: {e}")),
                                (0, None) => Err("app has no writable stdin".to_string()),
                                _ => Ok(()),
                            }
                        };
                        let _ = reply.send(result);
                    }
                    Ctl::Trigger {
                        action,
                        params,
                        reply,
                    } => {
                        if running.is_empty() {
                            let _ = reply.send(Err("app is not running".into()));
                            continue;
                        }
                        let mut sent = false;
                        if let Some(child) = running.first_mut() {
                            if child.is_wrapper {
                                if let Some(stdin) = child.stdin.as_mut() {
                                    let line = format!(
                                        "{}\n",
                                        serde_json::json!({
                                            "cmd": "trigger",
                                            "action": action,
                                            "params": params
                                        })
                                    );
                                    if stdin.write_all(line.as_bytes()).await.is_ok() {
                                        let _ = stdin.flush().await;
                                        sent = true;
                                    }
                                }
                            }
                        }
                        if sent {
                            trigger_reply = Some(reply);
                            trigger_deadline = Some(Instant::now() + Duration::from_secs(5));
                        } else {
                            let _ = reply.send(Err(format!(
                                "`{}` was not started with the Node IPC wrapper; triggers require a Node app",
                                self.name()
                            )));
                        }
                    }
                },
            }
        }

        // Leave the registry in a clean state.
        self.set_status(ProcStatus::Stopped, None).await;
    }

    async fn record_exit(&self, exit: &Exit) {
        {
            let mut snap = self.snap.write().await;
            snap.exit_code = exit.code;
            snap.exit_signal = exit.signal.map(ferrite_proto::util::signal_name);
            snap.started_at = None;
            snap.pid = None;
            snap.pids.clear();
        }
        self.event(
            "exit",
            Some(exit.pid),
            exit.code,
            exit.signal.map(ferrite_proto::util::signal_name),
            None,
        );
    }

    async fn on_all_exited(
        &mut self,
        uptime: Duration,
        code: Option<i32>,
        next_start: &mut Option<Instant>,
        backoff_attempt: &mut u32,
    ) {
        let uptime_ms = uptime.as_millis() as u64;
        let exit_code = code.unwrap_or(-1);
        if !self.opts.autorestart || self.opts.stop_exit_codes.contains(&exit_code) {
            self.snap.write().await.next_restart_at = None;
            self.set_status(ProcStatus::Stopped, None).await;
            self.event(
                "stop",
                None,
                code,
                None,
                Some("autorestart disabled or exit code in stop_exit_codes".into()),
            );
            return;
        }

        let unstable = uptime_ms < self.opts.min_uptime;
        if unstable {
            self.snap.write().await.unstable_restarts += 1;
        }
        let unstable_count = self.snap.read().await.unstable_restarts;
        if unstable_count > self.opts.max_restarts {
            self.snap.write().await.next_restart_at = None;
            self.set_status(ProcStatus::Errored, None).await;
            self.log_internal(&format!(
                "app exceeded max_restarts ({}), not restarting",
                self.opts.max_restarts
            ))
            .await;
            self.event(
                "error",
                None,
                code,
                None,
                Some(format!(
                    "exceeded max_restarts ({})",
                    self.opts.max_restarts
                )),
            );
            return;
        }

        let delay = match self.opts.exp_backoff_restart_delay {
            Some(exp) if exp > 0 => {
                if uptime.as_secs() >= 30 {
                    *backoff_attempt = 0;
                }
                let shift = (*backoff_attempt).min(10);
                *backoff_attempt += 1;
                exp.saturating_mul(1u64 << shift).min(15_000)
            }
            _ => {
                if uptime.as_secs() >= 30 {
                    *backoff_attempt = 0;
                }
                self.opts.restart_delay
            }
        };

        let wait = delay.max(1);
        {
            let mut snap = self.snap.write().await;
            snap.restart_count += 1;
            snap.next_restart_at = Some(now_ms() + wait as i64);
        }
        self.event("restart", None, code, None, None);
        *next_start = Some(Instant::now() + Duration::from_millis(wait));
        self.set_status(ProcStatus::Launching, None).await;
    }

    async fn restart(
        &mut self,
        running: &mut Vec<Running>,
        exit_rx: &mut mpsc::Receiver<Exit>,
        exit_tx: &mpsc::Sender<Exit>,
        int_rx: &mut mpsc::Receiver<Internal>,
        env: Option<BTreeMap<String, String>>,
    ) {
        self.stop_all(running, exit_rx).await;
        // `--reload-env` values are applied last so they win over the
        // ecosystem `env`/`env_<name>` blocks.
        let env_override = env.clone();
        self.apply_env_override(&env);
        self.snap.write().await.restart_count += 1;
        self.start_all(running, exit_tx, int_rx, env_override).await;
    }

    fn apply_env_override(&mut self, env: &Option<BTreeMap<String, String>>) {
        let Some(env) = env else {
            return;
        };
        for (key, value) in env {
            self.opts.env.insert(key.clone(), value.clone());
        }
        let selected = self.selected_env.clone();
        self.env_display = proc::injected_env(
            &self.paths,
            &self.opts,
            self.id,
            0,
            &BTreeMap::new(),
            selected.as_deref(),
        );
    }

    async fn reload(
        &mut self,
        running: &mut Vec<Running>,
        exit_rx: &mut mpsc::Receiver<Exit>,
        exit_tx: &mpsc::Sender<Exit>,
        int_rx: &mut mpsc::Receiver<Internal>,
        graceful: bool,
        env: Option<BTreeMap<String, String>>,
    ) {
        if env.is_some() {
            if graceful {
                self.stop_all_graceful(running, exit_rx).await;
                let env_override = env.clone();
                self.apply_env_override(&env);
                self.snap.write().await.restart_count += 1;
                self.start_all(running, exit_tx, int_rx, env_override).await;
            } else {
                self.restart(running, exit_rx, exit_tx, int_rx, env).await;
            }
            return;
        }
        if self.opts.exec_mode.is_cluster() {
            let mut sent = false;
            if let Some(child) = running.first_mut() {
                if child.is_wrapper {
                    if let Some(stdin) = child.stdin.as_mut() {
                        let line = format!(
                            "{}\n",
                            serde_json::json!({"cmd": "reload", "graceful": graceful})
                        );
                        if stdin.write_all(line.as_bytes()).await.is_ok() {
                            let _ = stdin.flush().await;
                            sent = true;
                        }
                    }
                }
            }
            if sent {
                let wait = self.opts.listen_timeout.max(100);
                tokio::time::sleep(Duration::from_millis(wait)).await;
                self.snap.write().await.restart_count += 1;
                self.event("restart", None, None, None, Some("rolling reload".into()));
                return;
            }
            // Non-Node cluster apps: rolling restart of each instance.
            let old = std::mem::take(running);
            let total = old.len();
            for instance in 0..total {
                let replacement = self
                    .spawn_instance(instance, total, exit_tx.clone())
                    .await
                    .ok();
                if let Some(child) = replacement {
                    if let Some(previous) = old.get(instance) {
                        proc::interrupt(previous.pid);
                    }
                    running.push(child);
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            if running.is_empty() {
                self.start_all(running, exit_tx, int_rx, None).await;
            }
            self.snap.write().await.restart_count += 1;
            return;
        }
        if graceful {
            self.stop_all_graceful(running, exit_rx).await;
            self.snap.write().await.restart_count += 1;
            self.start_all(running, exit_tx, int_rx, None).await;
        } else {
            self.restart(running, exit_rx, exit_tx, int_rx, None).await;
        }
    }

    async fn scale(
        &mut self,
        running: &mut Vec<Running>,
        spec: &str,
        exit_tx: &mpsc::Sender<Exit>,
        exit_rx: &mut mpsc::Receiver<Exit>,
        int_rx: &mut mpsc::Receiver<Internal>,
    ) -> Result<usize, String> {
        if !self.opts.exec_mode.is_cluster() {
            return Err(format!(
                "`{}` runs in fork mode; start it with `--exec-mode cluster` to scale",
                self.name()
            ));
        }
        let current = self.opts.resolved_instances() as i64;
        let raw = spec.trim();
        let target = if let Some(rest) = raw.strip_prefix('+') {
            current
                + rest
                    .trim()
                    .parse::<i64>()
                    .map_err(|_| format!("invalid scale value `{spec}`"))?
        } else if let Some(rest) = raw.strip_prefix('-') {
            current
                - rest
                    .trim()
                    .parse::<i64>()
                    .map_err(|_| format!("invalid scale value `{spec}`"))?
        } else {
            raw.parse::<i64>()
                .map_err(|_| format!("invalid scale value `{spec}`"))?
        };
        if target < 1 {
            return Err("cannot scale below one instance".into());
        }
        self.opts.instances = target;
        self.snap.write().await.instances = Some(target as usize);

        // Node apps delegate to the cluster primary so workers keep serving.
        let mut delegated = false;
        if let Some(child) = running.first_mut() {
            if child.is_wrapper {
                if let Some(stdin) = child.stdin.as_mut() {
                    let line = format!("{{\"cmd\":\"scale\",\"instances\":{target}}}\n");
                    if stdin.write_all(line.as_bytes()).await.is_ok() {
                        let _ = stdin.flush().await;
                        delegated = true;
                    }
                }
            }
        }
        if !delegated {
            // Other cluster apps are restarted with the new instance count.
            self.restart(running, exit_rx, exit_tx, int_rx, None).await;
        }
        self.event(
            "restart",
            None,
            None,
            None,
            Some(format!("scaled to {target} instance(s)")),
        );
        Ok(target as usize)
    }

    /// Run the configured pre-start tasks in order. Their output goes to
    /// the app's error log, so a failed build is visible in `fe logs`.
    async fn run_pre_start(
        &self,
        env_extra: Option<&BTreeMap<String, String>>,
    ) -> Result<(), String> {
        if self.opts.pre_start_tasks.is_empty() {
            return Ok(());
        }
        let env = self.task_env(env_extra);
        self.run_tasks("pre-start", &self.opts.pre_start_tasks, &env)
            .await
    }

    async fn start_all(
        &mut self,
        running: &mut Vec<Running>,
        exit_tx: &mpsc::Sender<Exit>,
        int_rx: &mut mpsc::Receiver<Internal>,
        env_extra: Option<BTreeMap<String, String>>,
    ) {
        if !running.is_empty() {
            return;
        }
        // The wait for an automatic restart is over once a start begins.
        self.snap.write().await.next_restart_at = None;
        // A Node cluster app is one wrapper primary that forks all workers.
        let instances = if self.opts.is_container() {
            self.opts.containers.len()
        } else if self.node_cluster {
            1
        } else {
            self.opts.resolved_instances()
        };
        // Groups start dependencies first; other apps keep declaration order.
        let order = if self.opts.is_container() {
            match container::order(&self.opts) {
                Ok(order) => order,
                Err(error) => {
                    self.log_internal(&error).await;
                    self.set_status(ProcStatus::Errored, None).await;
                    self.event("error", None, None, None, Some(error));
                    return;
                }
            }
        } else {
            (0..instances).collect()
        };
        self.set_status(ProcStatus::Launching, None).await;
        if let Err(error) = self.run_pre_start(env_extra.as_ref()).await {
            self.log_internal(&error).await;
            self.set_status(ProcStatus::Errored, None).await;
            self.event("error", None, None, None, Some(error));
            return;
        }
        {
            let mut snap = self.snap.write().await;
            snap.containers.clear();
            snap.compose = None;
        }

        let mut spawned = Vec::new();
        for instance in order {
            match self
                .spawn_instance_with_env(instance, instances, exit_tx.clone(), env_extra.clone())
                .await
            {
                Ok(child) => spawned.push(child),
                Err(e) => {
                    self.log_internal(&e).await;
                    for child in &spawned {
                        proc::terminate(child.pid);
                    }
                    for runtime in self.snap.read().await.containers.clone().iter().rev() {
                        container::remove(&runtime.engine, &runtime.name).await;
                    }
                    self.set_status(ProcStatus::Errored, None).await;
                    self.event("error", None, None, None, Some(e));
                    return;
                }
            }
        }

        let first_pid = spawned.first().map(|r| r.pid);
        // A container engine may still pull or build after it starts, so the
        // app is not online yet. Keep a startup status until the engine reports
        // a running container.
        let container_app = self.opts.is_container() || self.opts.is_compose();
        {
            let mut snap = self.snap.write().await;
            snap.pids = spawned.iter().map(|r| r.pid).collect();
            snap.pid = first_pid;
            snap.started_at = Some(Instant::now());
            snap.last_start = Some(Instant::now());
            snap.status = if container_app {
                ProcStatus::Launching
            } else {
                ProcStatus::Online
            };
            snap.current_task = None;
            // Every start begins with a fresh, unchecked health report.
            let restarts = snap.health_restarts;
            snap.health = self.opts.health_check.as_ref().map(|check| HealthReport {
                kind: check.kind,
                target: check.target(),
                restarts,
                ..Default::default()
            });
        }
        *running = spawned;
        // Post-start tasks run in the background, so a slow task never delays
        // a stop or restart. One batch at a time, and the app stays online
        // when a task fails.
        if !self.opts.post_tasks.is_empty() {
            if self.task_runs.begin(POST_TASKS_KEY).await {
                let env = self.task_env(env_extra.as_ref());
                self.spawn_tasks(
                    POST_TASKS_KEY,
                    "post-start",
                    self.opts.post_tasks.clone(),
                    env,
                );
            } else {
                self.log_internal("post-start tasks are still running; this run is skipped")
                    .await;
            }
        }
        if container_app {
            self.event("launching", first_pid, None, None, None);
            let (containers, compose) = {
                let snap = self.snap.read().await;
                (snap.containers.clone(), snap.compose.clone())
            };
            tokio::spawn(watch_start(
                self.snap.clone(),
                self.events.clone(),
                self.id,
                self.name(),
                containers,
                compose,
            ));
        } else {
            self.event("online", first_pid, None, None, None);
        }

        if self.opts.wait_ready {
            let deadline = Instant::now() + Duration::from_millis(self.opts.listen_timeout.max(50));
            loop {
                if Instant::now() >= deadline {
                    break;
                }
                let remaining = deadline.saturating_duration_since(Instant::now());
                match tokio::time::timeout(remaining, int_rx.recv()).await {
                    Ok(Some(Internal::Wrapper(value))) => {
                        let data = value.get("data").cloned().unwrap_or(Value::Null);
                        if data.get("type").and_then(|v| v.as_str()) == Some("ready") {
                            break;
                        }
                    }
                    Ok(Some(_)) => continue,
                    Ok(None) | Err(_) => break,
                }
            }
        }
    }

    async fn spawn_instance(
        &mut self,
        instance: usize,
        instances: usize,
        exit_tx: mpsc::Sender<Exit>,
    ) -> Result<Running, String> {
        self.spawn_instance_with_env(instance, instances, exit_tx, None)
            .await
    }

    async fn spawn_instance_with_env(
        &mut self,
        instance: usize,
        instances: usize,
        exit_tx: mpsc::Sender<Exit>,
        env_extra: Option<BTreeMap<String, String>>,
    ) -> Result<Running, String> {
        let cwd = proc::resolve_cwd(&self.opts);
        let mut container_runtime: Option<container::Runtime> = None;
        let mut interpreter: Option<String> = None;
        let mut is_wrapper = false;
        let mut compose_runtime: Option<container::ComposeRuntime> = None;
        let mut command = if self.opts.is_container() {
            let env = {
                let mut env = self.merged_env(self.selected_env.as_deref());
                if let Some(extra) = env_extra.as_ref() {
                    for (key, value) in extra {
                        env.insert(key.clone(), value.clone());
                    }
                }
                env
            };
            let (engine, args) = container::run_args(&self.opts, self.id, instance, &env)?;
            let name = container::container_name(&self.opts, self.id, instance);
            // A hard-killed engine leaves its container behind, and `--name`
            // rejects duplicates, so drop a stale one first.
            container::remove(&engine, &name).await;
            let member = container::member_names(&self.opts)
                .get(instance)
                .cloned()
                .unwrap_or_else(|| format!("container-{instance}"));
            container_runtime = Some(container::Runtime {
                engine: engine.clone(),
                name,
                member,
            });
            let built = proc::build_engine_command(&engine, &args, &cwd)
                .map_err(|e| format!("cannot run `{engine}`: {e}"))?;
            tokio::process::Command::from(built)
        } else if self.opts.is_compose() {
            let (engine, args, runtime) = container::compose_up_args(&self.opts, &cwd)?;
            let built = proc::build_engine_command(&engine, &args, &cwd)
                .map_err(|e| format!("cannot run `{engine} compose`: {e}"))?;
            compose_runtime = Some(runtime);
            tokio::process::Command::from(built)
        } else {
            interpreter = proc::detect_interpreter(&self.opts)?;
            let launch = proc::plan_launch(
                &self.opts,
                interpreter.as_deref(),
                &self.wrapper_path,
                self.opts.resolved_instances(),
            );
            is_wrapper = launch.is_wrapper();
            let mut env = proc::injected_env(
                &self.paths,
                &self.opts,
                self.id,
                instance,
                env_extra.as_ref().unwrap_or(&BTreeMap::new()),
                self.selected_env.as_deref(),
            );
            if !self.opts.secrets.is_empty() {
                env.extend(ferrite_proto::secrets::load_selected(
                    &self.paths,
                    &self.opts.secrets,
                ));
            }
            let built = proc::build_command(&self.opts, &cwd, &env, &launch)
                .map_err(|e| format!("cannot build command for `{}`: {e}", self.name()))?;
            tokio::process::Command::from(built)
        };

        let mut child = command.spawn().map_err(|e| {
            let how = if container_runtime.is_some() {
                "container engine".to_string()
            } else {
                interpreter
                    .as_deref()
                    .unwrap_or("direct execution")
                    .to_string()
            };
            format!("failed to spawn `{}` ({how}): {e}", self.opts.script)
        })?;

        let pid = child
            .id()
            .ok_or_else(|| "spawned process has no pid".to_string())?;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        tokio::spawn(async move {
            let status = child.wait().await;
            let (code, signal) = match status {
                Ok(status) => {
                    #[cfg(unix)]
                    {
                        use std::os::unix::process::ExitStatusExt;
                        (status.code(), status.signal())
                    }
                    #[cfg(not(unix))]
                    {
                        (status.code(), None)
                    }
                }
                Err(_) => (None, None),
            };
            let _ = exit_tx.send(Exit { pid, code, signal }).await;
        });

        let (out_path, err_path) = self.instance_log_paths(instance, instances);
        let log_format = LogFormat {
            prefix: self.log_prefix(),
            json: self
                .opts
                .log_type
                .as_deref()
                .map(|t| t.eq_ignore_ascii_case("json"))
                .unwrap_or(false),
            disable: self.opts.disable_logs,
        };
        let name = self.name();
        // Group members label their log lines so `fe logs` names the container.
        let label = container_runtime
            .as_ref()
            .map(|runtime| runtime.member.clone());
        // Wrapper control lines arrive on stdout and must reach the supervisor.
        let control = self.int_tx.clone();
        let phases = self.opts.is_container() || self.opts.is_compose();
        if let Some(out) = stdout {
            spawn_log_pump(
                out,
                self.logs.clone(),
                out_path.clone(),
                self.events.clone(),
                self.id,
                name.clone(),
                false,
                log_format.clone(),
                control.clone(),
                label.clone(),
                phases,
            );
        }
        if let Some(err) = stderr {
            spawn_log_pump(
                err,
                self.logs.clone(),
                err_path.clone(),
                self.events.clone(),
                self.id,
                name.clone(),
                true,
                log_format,
                control,
                label,
                phases,
            );
        }

        if !self.opts.disable_logs && instance == 0 {
            let mut snap = self.snap.write().await;
            snap.out_log = out_path;
            snap.err_log = err_path;
        }

        let pid_path = self.opts.pid_path(&self.paths, self.id);
        let _ = std::fs::create_dir_all(pid_path.parent().unwrap_or(Path::new(".")));
        let _ = std::fs::write(&pid_path, pid.to_string());
        {
            let mut snap = self.snap.write().await;
            snap.pid_path = pid_path;
            if !snap.pids.contains(&pid) {
                snap.pids.push(pid);
            }
            snap.pid = snap.pids.first().copied();
        }

        if let Some(runtime) = container_runtime {
            self.snap.write().await.containers.push(runtime);
        }
        if let Some(mut runtime) = compose_runtime {
            if runtime.services.is_empty() {
                runtime.services = container::compose_services(&runtime).await;
            }
            self.snap.write().await.compose = Some(runtime);
        }

        Ok(Running {
            pid,
            stdin,
            started: Instant::now(),
            is_wrapper,
        })
    }

    /// Stop group members one at a time, in reverse start order, so a service
    /// is stopped before the services it depends on.
    async fn stop_group(&mut self, running: &mut Vec<Running>, exit_rx: &mut mpsc::Receiver<Exit>) {
        self.set_status(ProcStatus::Stopping, None).await;
        while let Some(child) = running.pop() {
            let pid = child.pid;
            proc::interrupt(pid);
            let deadline =
                tokio::time::Instant::now() + Duration::from_millis(self.opts.kill_timeout.max(1));
            let mut exited = false;
            while !exited {
                match tokio::time::timeout_at(deadline, exit_rx.recv()).await {
                    Ok(Some(exit)) => {
                        self.record_exit(&exit).await;
                        exited = exit.pid == pid;
                    }
                    _ => break,
                }
            }
            if !exited {
                proc::terminate(pid);
                let hard = tokio::time::Instant::now() + Duration::from_secs(2);
                while let Ok(Some(exit)) = tokio::time::timeout_at(hard, exit_rx.recv()).await {
                    self.record_exit(&exit).await;
                    if exit.pid == pid {
                        break;
                    }
                }
            }
        }
        {
            let containers = self.snap.read().await.containers.clone();
            for runtime in containers.iter().rev() {
                container::remove(&runtime.engine, &runtime.name).await;
            }
        }
        if let Some(runtime) = self.snap.read().await.compose.clone() {
            container::compose_down(&runtime).await;
        }
        let pid_path = self.opts.pid_path(&self.paths, self.id);
        let _ = std::fs::remove_file(pid_path);
        self.set_status(ProcStatus::Stopped, None).await;
        self.event("stop", None, None, None, None);
    }

    async fn stop_all(&mut self, running: &mut Vec<Running>, exit_rx: &mut mpsc::Receiver<Exit>) {
        self.stop_all_with(running, exit_rx, false).await;
    }

    async fn stop_all_graceful(
        &mut self,
        running: &mut Vec<Running>,
        exit_rx: &mut mpsc::Receiver<Exit>,
    ) {
        self.stop_all_with(running, exit_rx, true).await;
    }

    async fn stop_all_with(
        &mut self,
        running: &mut Vec<Running>,
        exit_rx: &mut mpsc::Receiver<Exit>,
        graceful: bool,
    ) {
        if running.is_empty() {
            self.set_status(ProcStatus::Stopped, None).await;
            return;
        }
        if self.opts.is_group() {
            // Groups stop in reverse start order, one member at a time.
            self.stop_group(running, exit_rx).await;
            return;
        }
        self.set_status(ProcStatus::Stopping, None).await;
        let group_pids: Vec<u32> = running.iter().map(|r| r.pid).collect();

        for child in running.iter_mut() {
            let use_message = self.opts.shutdown_with_message || (graceful && child.is_wrapper);
            if use_message {
                if let Some(stdin) = child.stdin.as_mut() {
                    let line = if graceful && child.is_wrapper {
                        "{\"cmd\":\"shutdown\",\"graceful\":true}\n"
                    } else {
                        "{\"cmd\":\"shutdown\"}\n"
                    };
                    let _ = stdin.write_all(line.as_bytes()).await;
                    let _ = stdin.flush().await;
                }
            } else {
                proc::interrupt(child.pid);
            }
        }

        let mut pending: Vec<u32> = running.iter().map(|r| r.pid).collect();
        let deadline =
            tokio::time::Instant::now() + Duration::from_millis(self.opts.kill_timeout.max(1));
        while !pending.is_empty() {
            match tokio::time::timeout_at(deadline, exit_rx.recv()).await {
                Ok(Some(exit)) => {
                    pending.retain(|p| *p != exit.pid);
                    self.record_exit(&exit).await;
                }
                _ => break,
            }
        }

        if !pending.is_empty() {
            for pid in &pending {
                proc::terminate(*pid);
            }
            let hard = tokio::time::Instant::now() + Duration::from_secs(2);
            while !pending.is_empty() {
                match tokio::time::timeout_at(hard, exit_rx.recv()).await {
                    Ok(Some(exit)) => {
                        pending.retain(|p| *p != exit.pid);
                        self.record_exit(&exit).await;
                    }
                    _ => break,
                }
            }
        }

        // `treekill` also cleans up children that outlived the direct process
        // (for example background jobs that ignore SIGINT).
        if self.opts.treekill {
            for pid in &group_pids {
                proc::terminate(*pid);
            }
        }

        // A killed engine CLI does not stop its containers, so remove them here.
        {
            let containers = self.snap.read().await.containers.clone();
            for runtime in containers.iter().rev() {
                container::remove(&runtime.engine, &runtime.name).await;
            }
        }
        if let Some(runtime) = self.snap.read().await.compose.clone() {
            container::compose_down(&runtime).await;
        }

        let pid_path = self.opts.pid_path(&self.paths, self.id);
        let _ = std::fs::remove_file(pid_path);
        running.clear();
        self.set_status(ProcStatus::Stopped, None).await;
        self.event("stop", None, None, None, None);
    }
}

#[allow(clippy::too_many_arguments)]
#[derive(Clone, Default)]
struct LogFormat {
    prefix: Option<String>,
    json: bool,
    disable: bool,
}

/// Map an engine output line to a startup phase.
fn phase_of(line: &str) -> Option<Phase> {
    let lower = line.to_ascii_lowercase();
    if lower.contains("building") {
        Some(Phase::Building)
    } else if lower.contains("pulling") {
        Some(Phase::Pulling)
    } else if lower.contains("creating")
        || lower.contains("starting")
        || lower.contains("started")
        || lower.contains("attaching to")
    {
        Some(Phase::Starting)
    } else {
        None
    }
}

/// Wait until the engine reports every container as running, then mark the app
/// online. Returns early when the app leaves a startup status.
async fn watch_start(
    snap: Arc<RwLock<Snapshot>>,
    events: broadcast::Sender<Event>,
    id: i64,
    name: String,
    containers: Vec<container::Runtime>,
    compose: Option<container::ComposeRuntime>,
) {
    let deadline = Instant::now() + Duration::from_secs(900);
    loop {
        let status = snap.read().await.status;
        if !matches!(
            status,
            ProcStatus::Launching | ProcStatus::Building | ProcStatus::Pulling
        ) {
            return;
        }
        let ready = if let Some(runtime) = &compose {
            container::compose_running(runtime).await
        } else {
            let mut ready = !containers.is_empty();
            for runtime in &containers {
                if !container::running(&runtime.engine, &runtime.name).await {
                    ready = false;
                    break;
                }
            }
            ready
        };
        if ready {
            let mut snap = snap.write().await;
            if matches!(
                snap.status,
                ProcStatus::Launching | ProcStatus::Building | ProcStatus::Pulling
            ) {
                snap.status = ProcStatus::Online;
                drop(snap);
                let _ = events.send(Event::Process {
                    id,
                    name,
                    event: "online".to_string(),
                    pid: None,
                    code: None,
                    signal: None,
                    message: None,
                });
            }
            return;
        }
        if Instant::now() >= deadline {
            return;
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_log_pump<R>(
    reader: R,
    logs: Arc<LogRegistry>,
    path: PathBuf,
    events: broadcast::Sender<Event>,
    id: i64,
    name: String,
    is_err: bool,
    format: LogFormat,
    control: Option<mpsc::Sender<Internal>>,
    label: Option<String>,
    phases: bool,
) where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        use tokio::io::AsyncBufReadExt;
        let mut lines = tokio::io::BufReader::new(reader);
        let mut buf: Vec<u8> = Vec::new();
        loop {
            buf.clear();
            match lines.read_until(b'\n', &mut buf).await {
                Ok(0) => break,
                Ok(_) => {}
                Err(_) => break,
            }
            if let Some(rest) = buf.strip_prefix(CONTROL_SENTINEL.as_bytes()) {
                if let Ok(value) = serde_json::from_slice::<Value>(rest) {
                    if let Some(tx) = &control {
                        let _ = tx.send(Internal::Wrapper(value)).await;
                    }
                }
                continue;
            }
            let text = String::from_utf8_lossy(&buf)
                .trim_end_matches(['\n', '\r'])
                .to_string();
            if phases {
                if let Some(phase) = phase_of(&text) {
                    if let Some(tx) = &control {
                        let _ = tx.send(Internal::Phase(phase)).await;
                    }
                }
            }
            let line = if format.json {
                format!(
                    "{}\n",
                    serde_json::json!({
                        "timestamp": format_date("YYYY-MM-DD HH:mm:ss.SSS", &jiff::ZonedDateTime::now()),
                        "type": if is_err { "err" } else { "out" },
                        "process_id": id,
                        "app_name": name,
                        "message": text,
                    })
                )
            } else if let Some(label) = &label {
                match &format.prefix {
                    Some(fmt) => format!(
                        "{}: {label} | {text}\n",
                        format_date(fmt, &jiff::ZonedDateTime::now())
                    ),
                    None => format!("{label} | {text}\n"),
                }
            } else {
                match &format.prefix {
                    Some(fmt) => format!(
                        "{}: {}\n",
                        format_date(fmt, &jiff::ZonedDateTime::now()),
                        text
                    ),
                    None => format!("{text}\n"),
                }
            };
            if !format.disable {
                logs.write(&path, line.as_bytes()).await;
            }
            let source = label.clone().unwrap_or_else(|| name.clone());
            let event = if is_err {
                Event::LogErr {
                    id,
                    name: source,
                    line: text,
                }
            } else {
                Event::LogOut {
                    id,
                    name: source,
                    line: text,
                }
            };
            let _ = events.send(event);
        }
    });
}

/// Run tasks in order. Output goes to the app's error log, and the process
/// status shows the task that runs now.
async fn run_task_list(
    opts: &StartOptions,
    paths: &Paths,
    snap: &RwLock<Snapshot>,
    logs: &LogRegistry,
    label: &str,
    tasks: &[Task],
    env: &BTreeMap<String, String>,
) -> Result<(), String> {
    let app = opts.app_name();
    let cwd = proc::resolve_cwd(opts);
    // The label this list put in the status, so a concurrent list that finishes
    // does not clear another task's label.
    let mut shown: Option<String> = None;
    for task in tasks {
        if task.is_empty() {
            continue;
        }
        let name = task
            .name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty());
        if let Some(name) = name {
            let name = name.to_string();
            snap.write().await.current_task = Some(name.clone());
            shown = Some(name);
        }
        let prefix = match name {
            Some(name) => format!("{label} task {name}"),
            None => label.to_string(),
        };
        for command_line in &task.commands {
            let line = command_line.trim();
            if line.is_empty() {
                continue;
            }
            log_internal_line(paths, snap, logs, &app, &format!("{prefix}: {line}")).await;
            let mut command = proc::shell_command(line);
            command
                .current_dir(&cwd)
                .envs(env)
                .stdin(std::process::Stdio::null())
                .kill_on_drop(true);
            let output = match tokio::time::timeout(TASK_TIMEOUT, command.output()).await {
                Ok(Ok(output)) => output,
                Ok(Err(error)) => return Err(format!("cannot run {label} task `{line}`: {error}")),
                Err(_) => {
                    return Err(format!(
                        "{label} task timed out after {}s: {line}",
                        TASK_TIMEOUT.as_secs()
                    ));
                }
            };
            for stream in [&output.stdout, &output.stderr] {
                for row in String::from_utf8_lossy(stream).lines() {
                    if !row.trim().is_empty() {
                        log_internal_line(paths, snap, logs, &app, &format!("{prefix}: {row}"))
                            .await;
                    }
                }
            }
            if !output.status.success() {
                return Err(match output.status.code() {
                    Some(code) => format!("{label} task exited with code {code}: {line}"),
                    None => format!("{label} task was killed: {line}"),
                });
            }
        }
    }
    if let Some(shown) = shown {
        let mut snap = snap.write().await;
        if snap.current_task.as_deref() == Some(shown.as_str()) {
            snap.current_task = None;
        }
    }
    Ok(())
}

/// Write one `ferrite:` line into the app's error log.
async fn log_internal_line(
    paths: &Paths,
    snap: &RwLock<Snapshot>,
    logs: &LogRegistry,
    app: &str,
    message: &str,
) {
    let path = {
        let snap = snap.read().await;
        if snap.err_log.as_os_str().is_empty() {
            paths.logs_dir().join(format!("{app}-error.log"))
        } else {
            snap.err_log.clone()
        }
    };
    let line = format!(
        "{} ferrite: {message}\n",
        format_date("%Y-%m-%dT%H:%M:%S", &jiff::ZonedDateTime::now())
    );
    logs.write(&path, line.as_bytes()).await;
}

async fn cron_loop(expr: String, tx: mpsc::Sender<Internal>) {
    cron_ticks(expr, tx, || Internal::CronRestart).await;
}

async fn cron_task_loop(expr: String, index: usize, tx: mpsc::Sender<Internal>) {
    cron_ticks(expr, tx, move || Internal::CronTask(index)).await;
}

/// Sleep until the next match of `expr`, then send one message, forever.
async fn cron_ticks(expr: String, tx: mpsc::Sender<Internal>, message: impl Fn() -> Internal) {
    let parsed = match CronExpr::parse(&expr) {
        Ok(parsed) => parsed,
        Err(_) => return,
    };
    loop {
        let now = jiff::ZonedDateTime::now();
        let Some(next) = parsed.next_in(&now, &jiff::tz::TimeZone::system()) else {
            tokio::time::sleep(Duration::from_secs(30)).await;
            continue;
        };
        let wait_ms = (next.timestamp().as_millisecond() - jiff::Timestamp::now().as_millisecond())
            .max(0) as u64;
        tokio::time::sleep(Duration::from_millis(wait_ms)).await;
        if tx.send(message()).await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_cron_task_runs_once_at_a_time() {
        let runs = TaskRuns::default();
        assert!(runs.begin(1).await);
        assert!(!runs.begin(1).await, "a second run must wait its turn");
        assert!(runs.begin(2).await, "other tasks are independent");
        runs.end(1).await;
        assert!(runs.begin(1).await, "the next run may start when one ends");
    }

    #[test]
    fn engine_lines_map_to_startup_phases() {
        assert!(matches!(
            phase_of(" Container immich-server  Building"),
            Some(Phase::Building)
        ));
        assert!(matches!(
            phase_of(" Image redis:7 Pulling"),
            Some(Phase::Pulling)
        ));
        assert!(matches!(
            phase_of(" Container immich-server  Started"),
            Some(Phase::Starting)
        ));
        assert!(phase_of("listening on 3000").is_none());
    }

    #[test]
    fn snapshot_defaults_are_stopped() {
        let snap = Snapshot::default();
        assert_eq!(snap.status, ProcStatus::Stopped);
        assert!(snap.pid.is_none());
        assert!(snap.history.is_empty());
    }
}

#[cfg(test)]
mod health_step_tests {
    use super::*;

    #[test]
    fn a_healthy_probe_resets_the_counters() {
        assert_eq!(
            health_step(true, 2, 3, 3, 16, true),
            (0, 0, HealthAction::None)
        );
    }

    #[test]
    fn failures_below_the_retry_budget_do_nothing() {
        assert_eq!(
            health_step(false, 1, 0, 3, 16, true),
            (2, 0, HealthAction::None)
        );
    }

    #[test]
    fn the_retry_budget_triggers_one_restart() {
        assert_eq!(
            health_step(false, 2, 0, 3, 16, true),
            (3, 1, HealthAction::Restart)
        );
    }

    #[test]
    fn max_restarts_stops_the_loop() {
        assert_eq!(
            health_step(false, 2, 1, 3, 1, true),
            (3, 1, HealthAction::GiveUp)
        );
    }

    #[test]
    fn restart_off_never_restarts() {
        assert_eq!(
            health_step(false, 99, 0, 3, 16, false),
            (100, 0, HealthAction::None)
        );
    }
}
