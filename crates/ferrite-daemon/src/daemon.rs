//! Daemon state: the app registry, target resolution, RPC dispatch and the
//! background sampling/rotation loops.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use ferrite_proto::config::{GlobalConfig, ProcessModule, StartOptions};
use ferrite_proto::events::Event;
use ferrite_proto::paths::Paths;
use ferrite_proto::record::{ModuleRecord, ProcStatus, ProcessRecord};
use ferrite_proto::rpc::{Command, Reply};
use ferrite_proto::util::{self, now_ms};
use ferrite_proto::{HistorySample, VERSION};
use serde_json::json;
use tokio::sync::{Mutex, RwLock, broadcast, mpsc, oneshot};

use crate::dump::{self, DumpApp};
use crate::logs::LogRegistry;

/// How long a shutdown may wait for the apps to stop, in total.
const SHUTDOWN_BUDGET_SECS: u64 = 15;
use crate::supervisor::{Ctl, Internal, Supervisor};
use crate::{metrics, proc};

#[derive(Clone)]
pub struct App {
    pub id: i64,
    pub opts: Arc<StartOptions>,
    pub module: bool,
    /// Modules declared by this app, with their live enabled flags.
    pub modules: Arc<RwLock<Vec<ProcessModule>>>,
    /// The app that owns this process, when the process is a module of it.
    pub parent: Option<i64>,
    pub ctl: mpsc::Sender<Ctl>,
    pub internal: mpsc::Sender<Internal>,
    pub snap: Arc<RwLock<crate::supervisor::Snapshot>>,
    pub created_at: i64,
    pub out_log: PathBuf,
    pub err_log: PathBuf,
    pub pid_path: PathBuf,
    pub interpreter: Option<String>,
    pub version: Option<String>,
    pub vcs: Option<ferrite_proto::VcsInfo>,
    pub env: BTreeMap<String, String>,
}

/// Name of the module process that runs for one app.
fn child_name(app: &App, module: &ProcessModule) -> String {
    format!("{}-{}", app.opts.app_name(), module.name)
}

impl App {
    pub async fn record(&self) -> ProcessRecord {
        let snap = self.snap.read().await;
        let opts = &self.opts;
        let uptime = snap
            .started_at
            .map(|s| s.elapsed().as_millis() as u64)
            .unwrap_or(0);
        ProcessRecord {
            id: self.id,
            name: opts.app_name(),
            namespace: opts.namespace.clone(),
            pid: snap.pid,
            pids: snap.pids.clone(),
            status: snap.status,
            restart_count: snap.restart_count,
            unstable_restarts: snap.unstable_restarts,
            next_restart_at: snap.next_restart_at,
            created_at: snap.created_at,
            uptime,
            cpu: snap.cpu,
            memory: snap.memory,
            exec_mode: opts.exec_mode,
            script: opts.script.clone(),
            args: opts.args.clone(),
            cwd: proc::resolve_cwd(opts).to_string_lossy().to_string(),
            interpreter: self.interpreter.clone(),
            interpreter_args: opts.interpreter_args.clone(),
            env: if self.env.is_empty() {
                opts.merge_env(None)
            } else {
                self.env.clone()
            },
            out_log_path: self.out_log.to_string_lossy().to_string(),
            err_log_path: self.err_log.to_string_lossy().to_string(),
            pid_path: self.pid_path.to_string_lossy().to_string(),
            version: self.version.clone(),
            vcs: self.vcs.clone(),
            watching: opts.watch.is_on(),
            instances: snap.instances.unwrap_or_else(|| opts.resolved_instances()) as i64,
            module: self.module,
            modules: Vec::new(),
            autostart: opts.autostart,
            autorestart: opts.autorestart,
            max_restarts: opts.max_restarts,
            min_uptime: opts.min_uptime,
            restart_delay: opts.restart_delay,
            exp_backoff_restart_delay: opts.exp_backoff_restart_delay,
            max_memory_restart: opts.max_memory_restart.clone(),
            cron_restart: opts.cron_restart.clone(),
            kill_timeout: opts.kill_timeout,
            treekill: opts.treekill,
            watch: opts.watch.is_on(),
            ignore_watch: opts.ignore_watch.clone(),
            listen_timeout: opts.listen_timeout,
            wait_ready: opts.wait_ready,
            shutdown_with_message: opts.shutdown_with_message,
            pre_start_tasks: opts.pre_start_tasks.clone(),
            post_tasks: opts.post_tasks.clone(),
            cron_tasks: opts.cron_tasks.clone(),
            current_task: snap.current_task.clone(),
            health: snap.health.clone(),
            user: opts.user.clone(),
            exit_code: snap.exit_code,
            exit_signal: snap.exit_signal.clone(),
            history: snap.history.clone(),
            containers: opts.containers.clone(),
            compose: opts.compose.clone(),
        }
    }
}

pub struct Daemon {
    pub paths: Paths,
    pub started_at: i64,
    pub apps: Mutex<Vec<App>>,
    pub events: broadcast::Sender<Event>,
    pub shutdown: broadcast::Sender<()>,
    pub logs: Arc<LogRegistry>,
    pub config: RwLock<GlobalConfig>,
    pub wrapper_path: PathBuf,
    /// The token the web UI checks; `fe web:rotate` replaces it.
    pub web_token: ferrite_api::web::TokenState,
}

impl Daemon {
    pub fn new(paths: Paths) -> Arc<Self> {
        let (events, _) = broadcast::channel(4096);
        let (shutdown, _) = broadcast::channel(16);
        let config = GlobalConfig::load(&paths.config_file());
        let rotation = config.rotation();
        let wrapper_path = paths.home().join("lib").join("wrapper.js");
        write_wrapper(&wrapper_path);
        crate::alerts::spawn(events.subscribe(), paths.clone());
        Arc::new(Daemon {
            paths,
            started_at: now_ms(),
            apps: Mutex::new(Vec::new()),
            events,
            shutdown,
            logs: Arc::new(LogRegistry::new(rotation)),
            config: RwLock::new(config),
            wrapper_path,
            web_token: ferrite_api::web::TokenState::new(None),
        })
    }

    pub async fn app_list(&self) -> Vec<App> {
        self.apps.lock().await.clone()
    }

    pub async fn sample_interval(&self) -> Duration {
        Duration::from_millis(self.config.read().await.sample_interval_ms())
    }

    pub async fn reload_config(&self) {
        let cfg = GlobalConfig::load(&self.paths.config_file());
        self.logs.set_rotation(cfg.rotation());
        *self.config.write().await = cfg;
    }

    async fn next_id(&self) -> i64 {
        let apps = self.apps.lock().await;
        let mut id = 0;
        loop {
            if !apps.iter().any(|a| a.id == id) {
                return id;
            }
            id += 1;
        }
    }

    pub async fn resolve(&self, targets: &[String]) -> Result<Vec<App>, String> {
        let apps = self.app_list().await;
        let mut selected: Vec<App> = Vec::new();
        let mut missing: Vec<String> = Vec::new();
        let words: Vec<String> = targets
            .iter()
            .flat_map(|t| t.split([',', ' ']))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if words.is_empty() {
            return Err("no process specified".into());
        }
        for word in words {
            if word.eq_ignore_ascii_case("all") {
                selected.extend(apps.iter().cloned());
                continue;
            }
            let mut matched = false;
            if let Ok(id) = word.parse::<i64>() {
                if let Some(app) = apps.iter().find(|a| a.id == id) {
                    selected.push(app.clone());
                    matched = true;
                }
            }
            if !matched {
                for app in &apps {
                    if app.opts.app_name() == word || app.opts.namespace == word {
                        selected.push(app.clone());
                        matched = true;
                    }
                }
            }
            if !matched {
                missing.push(word);
            }
        }
        if !missing.is_empty() {
            return Err(format!("process {} not found", missing.join(", ")));
        }
        selected.sort_by_key(|a| a.id);
        selected.dedup_by_key(|a| a.id);
        if selected.is_empty() {
            return Err("no process selected".into());
        }
        Ok(selected)
    }

    async fn start_one(
        &self,
        mut opts: StartOptions,
        selected_env: Option<String>,
        force: bool,
        module: bool,
        parent: Option<i64>,
    ) -> Result<App, String> {
        opts.normalize();
        if opts.script.trim().is_empty() {
            return Err("cannot start an app without a script".into());
        }
        if opts.is_engine_app() {
            crate::container::validate(&opts, &proc::resolve_cwd(&opts))?;
        }
        let name = opts.app_name();
        if !force {
            let apps = self.apps.lock().await;
            if apps.iter().any(|a| a.opts.app_name() == name) {
                return Err(format!(
                    "app name `{name}` is already in use (pass --force to allow duplicates)"
                ));
            }
        }
        let module_requested = module || opts.module;
        let id = self.next_id().await;
        let cwd = proc::resolve_cwd(&opts);
        if !opts.shell && !opts.is_engine_app() {
            let script_path = proc::resolve_script(&opts, &cwd);
            let looks_like_path = opts.script.contains('/') || opts.script.contains('.');
            if looks_like_path && !script_path.exists() {
                return Err(format!(
                    "script `{}` was not found (looked in {})",
                    opts.script,
                    script_path.display()
                ));
            }
        }
        let interpreter = proc::detect_interpreter(&opts).ok().flatten();
        let node_cluster = opts.exec_mode.is_cluster()
            && interpreter
                .as_deref()
                .map(proc::has_wrapper)
                .unwrap_or(false);
        let instances = opts.resolved_instances();
        let (out_log, err_log) = if let Some(combined) = opts.log_file.as_deref() {
            let p = util::resolve_path(&cwd, combined);
            (p.clone(), p)
        } else {
            // The Node cluster wrapper is one process: its workers inherit
            // stdout/stderr, so Ferrite writes a single merged log. Direct
            // cluster apps write one log per instance.
            let suffix = if opts.exec_mode.is_cluster()
                && !node_cluster
                && instances > 1
                && !opts.merge_logs
            {
                Some(0)
            } else {
                None
            };
            let (out, err) = self.paths.log_paths(&name, suffix);
            let out = opts
                .out_file
                .as_deref()
                .filter(|f| !f.is_empty())
                .map(|f| util::resolve_path(&cwd, f))
                .unwrap_or(out);
            let err = opts
                .error_file
                .as_deref()
                .filter(|f| !f.is_empty())
                .map(|f| util::resolve_path(&cwd, f))
                .unwrap_or(err);
            (out, err)
        };
        let pid_path = opts.pid_path(&self.paths, id);
        let version = if opts.automation {
            util::package_version(Path::new(&opts.script), &cwd)
        } else {
            None
        };
        let vcs = if opts.vizion {
            util::git_info(&cwd)
        } else {
            None
        };
        let env = proc::injected_env(
            &self.paths,
            &opts,
            id,
            0,
            &BTreeMap::new(),
            selected_env.as_deref(),
        );
        let created_at = now_ms();

        let snapshot = Arc::new(RwLock::new(crate::supervisor::Snapshot {
            status: ProcStatus::Launching,
            created_at,
            out_log: out_log.clone(),
            err_log: err_log.clone(),
            pid_path: pid_path.clone(),
            ..Default::default()
        }));

        let (ctl_tx, ctl_rx) = mpsc::channel::<Ctl>(64);
        let (internal_tx, internal_rx) = mpsc::channel::<Internal>(64);
        let supervisor = Supervisor {
            id,
            opts: opts.clone(),
            namespace: opts.namespace.clone(),
            paths: self.paths.clone(),
            events: self.events.clone(),
            snap: snapshot.clone(),
            shutdown: self.shutdown.subscribe(),
            logs: self.logs.clone(),
            wrapper_path: self.wrapper_path.clone(),
            selected_env: selected_env.clone(),
            env_display: env.clone(),
            node_cluster,
            int_tx: None,
            task_runs: Default::default(),
        };
        tokio::spawn(supervisor.run(ctl_rx, internal_tx.clone(), internal_rx));

        let modules = Arc::new(RwLock::new(opts.modules.clone()));
        let app = App {
            id,
            opts: Arc::new(opts),
            module: module_requested,
            modules,
            parent,
            ctl: ctl_tx,
            internal: internal_tx,
            snap: snapshot,
            created_at,
            out_log,
            err_log,
            pid_path,
            interpreter,
            version,
            vcs,
            env,
        };
        self.apps.lock().await.push(app.clone());
        let _ = self.events.send(Event::Process {
            id,
            name: app.opts.app_name(),
            event: "start".into(),
            pid: None,
            code: None,
            signal: None,
            message: None,
        });
        Ok(app)
    }

    async fn remove(&self, id: i64) -> Option<App> {
        let mut apps = self.apps.lock().await;
        let index = apps.iter().position(|a| a.id == id)?;
        Some(apps.remove(index))
    }

    async fn control_stop(&self, app: &App) {
        let (tx, rx) = oneshot::channel();
        if app.ctl.send(Ctl::Stop { reply: tx }).await.is_ok() {
            let _ = tokio::time::timeout(Duration::from_secs(60), rx).await;
        }
    }

    /// Start the enabled modules of an app, and remove the module processes
    /// that are off or no longer declared. Used on start, restart and toggle.
    async fn sync_modules(&self, app: &App) -> Vec<String> {
        let mut warnings = Vec::new();
        if app.module {
            return warnings;
        }
        if app.opts.is_engine_app() {
            if !app.opts.modules.is_empty() {
                warnings.push(format!(
                    "modules are not supported on container apps (`{}`)",
                    app.opts.app_name()
                ));
            }
            return warnings;
        }
        let declared = app.modules.read().await.clone();
        for child in self.children_of(app.id).await {
            // A changed script counts as a new module process: stop the old one
            // and start the new one.
            let wanted = declared.iter().any(|m| {
                m.enabled
                    && child_name(app, m) == child.opts.app_name()
                    && m.script == child.opts.script
            });
            if !wanted {
                self.drop_child(&child).await;
            }
        }
        // A stopped app must not get new module processes; a toggle in the
        // dashboard or `fe module` can land on a stopped app.
        let status = app.snap.read().await.status;
        if !matches!(status, ProcStatus::Launching | ProcStatus::Online) {
            return warnings;
        }
        let running: Vec<String> = self
            .children_of(app.id)
            .await
            .iter()
            .map(|a| a.opts.app_name())
            .collect();
        for module in declared.iter().filter(|m| m.enabled) {
            if running.iter().any(|name| *name == child_name(app, module)) {
                continue;
            }
            if let Err(e) = self.start_child(app, module).await {
                warnings.push(format!(
                    "module `{}` of `{}` did not start: {e}",
                    module.name,
                    app.opts.app_name()
                ));
            }
        }
        warnings
    }

    async fn children_of(&self, id: i64) -> Vec<App> {
        self.app_list()
            .await
            .into_iter()
            .filter(|a| a.parent == Some(id))
            .collect()
    }

    /// Start one module as a hidden app of its own, owned by the parent app.
    async fn start_child(&self, app: &App, module: &ProcessModule) -> Result<App, String> {
        let mut opts = StartOptions::new(module.script.clone());
        opts.name = Some(child_name(app, module));
        opts.cwd = Some(
            crate::proc::resolve_cwd(&app.opts)
                .to_string_lossy()
                .to_string(),
        );
        opts.args = module.args.clone();
        opts.env = module.env.clone();
        opts.env
            .insert("FERRITE_PARENT_ID".into(), app.id.to_string());
        opts.env
            .insert("FERRITE_PARENT_NAME".into(), app.opts.app_name());
        opts.autostart = false;
        opts.vizion = false;
        opts.normalize();
        self.start_one(opts, None, true, true, Some(app.id)).await
    }

    /// Stop and remove one module process. Its log files stay in place.
    async fn drop_child(&self, child: &App) {
        let (tx, rx) = oneshot::channel();
        if child.ctl.send(Ctl::Delete { reply: tx }).await.is_ok() {
            let _ = tokio::time::timeout(Duration::from_secs(30), rx).await;
        }
        self.remove(child.id).await;
    }

    /// Stop and remove every module process of one app.
    async fn stop_children(&self, id: i64) {
        for child in self.children_of(id).await {
            self.drop_child(&child).await;
        }
    }

    async fn module_records(&self, app: &App, all: &[App]) -> Vec<ModuleRecord> {
        let declared = app.modules.read().await.clone();
        let mut out = Vec::with_capacity(declared.len());
        for module in declared {
            let name = child_name(app, &module);
            let child = all
                .iter()
                .find(|a| a.parent == Some(app.id) && a.opts.app_name() == name);
            let (status, pid, restarts) = match child {
                Some(child) => {
                    let record = child.record().await;
                    (record.status, record.pid, record.restart_count)
                }
                None => (ProcStatus::Stopped, None, 0),
            };
            out.push(ModuleRecord {
                name: module.name,
                script: module.script,
                args: module.args,
                env: module.env,
                enabled: module.enabled,
                status,
                pid,
                restarts,
            });
        }
        out
    }

    /// Records with the module list of each app filled in.
    async fn records(&self, apps: Vec<App>) -> Vec<ProcessRecord> {
        let all = self.app_list().await;
        let mut out = Vec::with_capacity(apps.len());
        for app in apps {
            let mut record = app.record().await;
            record.modules = self.module_records(&app, &all).await;
            out.push(record);
        }
        out
    }

    pub async fn save(&self) -> Result<usize, String> {
        let apps = self.apps.lock().await;
        let mut dump_apps = Vec::with_capacity(apps.len());
        for app in apps.iter() {
            // Module processes start again with their app, so they are not saved
            // as standalone entries.
            if app.parent.is_some() {
                continue;
            }
            let mut opts = (*app.opts).clone();
            // Keep the flags last set from the CLI or the dashboard.
            opts.modules = app.modules.read().await.clone();
            // Persist the count last set by `fe scale`, not the start value.
            if let Some(instances) = app.snap.read().await.instances {
                opts.instances = instances as i64;
            }
            // Store the folder the app runs in, and the full script path, so
            // `resurrect` works from any folder. The Windows logon task starts
            // the daemon in its own folder, not in the one used by `fe start`.
            let cwd = crate::proc::resolve_cwd(&opts);
            if !opts.shell
                && !opts.script.is_empty()
                && !std::path::Path::new(&opts.script).is_absolute()
            {
                let script = crate::proc::resolve_script(&opts, &cwd);
                if script.is_file() {
                    opts.script = script.to_string_lossy().to_string();
                }
            }
            opts.cwd = Some(cwd.to_string_lossy().to_string());
            dump_apps.push(DumpApp {
                module: app.module,
                opts,
            });
        }
        let count = dump_apps.len();
        dump::save(&self.paths, dump_apps).map_err(|e| format!("cannot write dump: {e}"))?;
        Ok(count)
    }

    pub async fn resurrect(
        &self,
        force: bool,
    ) -> Result<(Vec<ProcessRecord>, Vec<String>), String> {
        let dump = dump::load(&self.paths)
            .map_err(|e| format!("cannot read {}: {e}", self.paths.dump_file().display()))?;
        let mut records = Vec::new();
        let mut errors = Vec::new();
        let mut warnings = Vec::new();
        for entry in dump.apps {
            let name = entry.opts.app_name();
            if let Some(existing) = self
                .app_list()
                .await
                .into_iter()
                .find(|a| a.opts.app_name() == name)
            {
                if !force {
                    warnings.push(format!("`{name}` is already managed, skipped"));
                    continue;
                }
                let (tx, rx) = oneshot::channel();
                if existing.ctl.send(Ctl::Delete { reply: tx }).await.is_ok() {
                    let _ = tokio::time::timeout(Duration::from_secs(60), rx).await;
                }
                self.stop_children(existing.id).await;
                self.remove(existing.id).await;
            }
            match self
                .start_one(entry.opts, None, false, entry.module, None)
                .await
            {
                Ok(app) => {
                    warnings.extend(self.sync_modules(&app).await);
                    records.extend(self.records(vec![app]).await);
                }
                Err(e) => errors.push(e),
            }
        }
        if records.is_empty() && !errors.is_empty() {
            return Err(errors.join("; "));
        }
        Ok((records, warnings))
    }

    pub async fn shutdown_all(&self) {
        let apps = self.app_list().await;
        // Ask every app to stop at the same time, then wait for all of them
        // inside one budget: one slow app must not delay the rest, and the
        // daemon must go down even when a child ignores the stop request.
        let mut waits = Vec::new();
        for app in apps {
            let (tx, rx) = oneshot::channel();
            if app.ctl.send(Ctl::Stop { reply: tx }).await.is_ok() {
                waits.push(rx);
            }
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(SHUTDOWN_BUDGET_SECS);
        for mut rx in waits {
            let _ = tokio::time::timeout_at(deadline, &mut rx).await;
        }
        let _ = self.shutdown.send(());
    }

    pub async fn dispatch(&self, cmd: Command) -> Result<(Reply, Vec<String>), String> {
        match cmd {
            Command::Ping => Ok((
                Reply::Pong {
                    pid: std::process::id(),
                    version: VERSION.to_string(),
                },
                Vec::new(),
            )),
            Command::Info => {
                let apps = self.app_list().await;
                Ok((
                    Reply::Json {
                        value: json!({
                            "version": VERSION,
                            "protocol": ferrite_proto::PROTOCOL_VERSION,
                            "home": self.paths.home().to_string_lossy(),
                            "pid": std::process::id(),
                            "started_at": self.started_at,
                            "apps": apps.len(),
                        }),
                    },
                    Vec::new(),
                ))
            }
            Command::List { include_modules } => {
                let mut apps = Vec::new();
                for app in self.app_list().await {
                    if app.module && !include_modules {
                        continue;
                    }
                    apps.push(app);
                }
                Ok((
                    Reply::Records {
                        records: self.records(apps).await,
                    },
                    Vec::new(),
                ))
            }
            Command::Describe { targets } => {
                let apps = self.resolve(&targets).await?;
                Ok((
                    Reply::Records {
                        records: self.records(apps).await,
                    },
                    Vec::new(),
                ))
            }
            Command::Start {
                apps,
                env,
                only,
                force,
            } => {
                let mut warnings = Vec::new();
                let mut records = Vec::new();
                let mut first_error: Option<String> = None;
                for mut opts in apps {
                    if !only.is_empty() && !only.iter().any(|o| *o == opts.app_name()) {
                        continue;
                    }
                    warnings.extend(opts.normalize());
                    match self.start_one(opts, env.clone(), force, false, None).await {
                        Ok(app) => {
                            warnings.extend(self.sync_modules(&app).await);
                            records.extend(self.records(vec![app]).await);
                        }
                        Err(e) => {
                            if first_error.is_none() {
                                first_error = Some(e.clone());
                            }
                            warnings.push(e);
                        }
                    }
                }
                if records.is_empty() {
                    return Err(first_error.unwrap_or_else(|| "no app matched --only".into()));
                }
                Ok((Reply::Records { records }, warnings))
            }
            Command::Stop { targets } => {
                let apps = self.resolve(&targets).await?;
                for app in apps {
                    self.stop_children(app.id).await;
                    self.control_stop(&app).await;
                }
                Ok((Reply::Ok, Vec::new()))
            }
            Command::Restart { targets, env } => {
                let apps = self.resolve(&targets).await?;
                let mut warnings = Vec::new();
                for app in apps {
                    let (tx, rx) = oneshot::channel();
                    if app
                        .ctl
                        .send(Ctl::Restart {
                            env: env.clone(),
                            reply: tx,
                        })
                        .await
                        .is_ok()
                    {
                        let _ = tokio::time::timeout(Duration::from_secs(60), rx).await;
                    }
                    warnings.extend(self.sync_modules(&app).await);
                }
                Ok((Reply::Ok, warnings))
            }
            Command::Reload {
                targets,
                graceful,
                env,
            } => {
                let apps = self.resolve(&targets).await?;
                for app in apps {
                    let (tx, rx) = oneshot::channel();
                    if app
                        .ctl
                        .send(Ctl::Reload {
                            graceful,
                            env: env.clone(),
                            reply: tx,
                        })
                        .await
                        .is_ok()
                    {
                        let timeout =
                            Duration::from_millis(app.opts.listen_timeout.max(1000) + 5000);
                        let _ = tokio::time::timeout(timeout, rx).await;
                    }
                }
                Ok((Reply::Ok, Vec::new()))
            }
            Command::SetModule {
                target,
                module,
                enabled,
            } => {
                let app = self
                    .resolve(std::slice::from_ref(&target))
                    .await?
                    .into_iter()
                    .next()
                    .ok_or_else(|| "no process selected".to_string())?;
                if app.module {
                    return Err(format!(
                        "`{}` is a module; only apps can own modules",
                        app.opts.app_name()
                    ));
                }
                {
                    let mut declared = app.modules.write().await;
                    let entry =
                        declared
                            .iter_mut()
                            .find(|m| m.name == module)
                            .ok_or_else(|| {
                                format!("`{}` has no module `{module}`", app.opts.app_name())
                            })?;
                    entry.enabled = enabled;
                }
                let warnings = self.sync_modules(&app).await;
                let records = self.records(vec![app]).await;
                Ok((Reply::Records { records }, warnings))
            }
            Command::SetModules { target, modules } => {
                let app = self
                    .resolve(&[target])
                    .await?
                    .into_iter()
                    .next()
                    .ok_or_else(|| "no process selected".to_string())?;
                if app.module {
                    return Err(format!(
                        "`{}` is a module; only apps can own modules",
                        app.opts.app_name()
                    ));
                }
                if app.opts.is_engine_app() {
                    return Err("container apps take no modules".to_string());
                }
                // The same rules as an ecosystem file: a name, a script, one
                // entry per name.
                let mut candidate = StartOptions {
                    modules,
                    ..Default::default()
                };
                let mut warnings = candidate.normalize();
                let next = std::mem::take(&mut candidate.modules);
                *app.modules.write().await = next;
                warnings.extend(self.sync_modules(&app).await);
                let records = self.records(vec![app]).await;
                Ok((Reply::Records { records }, warnings))
            }
            Command::Delete {
                targets,
                containers,
                volumes,
            } => {
                let apps = self.resolve(&targets).await?;
                let mut warnings = Vec::new();
                for app in apps {
                    self.stop_children(app.id).await;
                    let (tx, rx) = oneshot::channel();
                    if app.ctl.send(Ctl::Delete { reply: tx }).await.is_ok() {
                        let _ = tokio::time::timeout(Duration::from_secs(60), rx).await;
                    }
                    // A stopped app has no tracked containers, so remove any
                    // that the engine still holds by name.
                    if containers || volumes {
                        let cwd = crate::proc::resolve_cwd(&app.opts);
                        crate::container::remove_all(&app.opts, app.id, &cwd, volumes).await;
                    }
                    self.remove(app.id).await;
                    let _ = tokio::fs::remove_file(&app.out_log).await;
                    let _ = tokio::fs::remove_file(&app.err_log).await;
                    let _ = tokio::fs::remove_file(&app.pid_path).await;
                    warnings.push(format!(
                        "deleted app `{}` (id {})",
                        app.opts.app_name(),
                        app.id
                    ));
                }
                Ok((Reply::Ok, warnings))
            }
            Command::Scale { name, spec } => {
                let apps = self.resolve(&[name]).await?;
                let app = apps
                    .into_iter()
                    .next()
                    .ok_or_else(|| "no process selected".to_string())?;
                let (tx, rx) = oneshot::channel();
                app.ctl
                    .send(Ctl::Scale { spec, reply: tx })
                    .await
                    .map_err(|e| format!("cannot reach app: {e}"))?;
                let result = rx.await.map_err(|e| format!("cannot reach app: {e}"))?;
                match result {
                    Ok(n) => Ok((
                        Reply::Text {
                            text: format!("scaled `{}` to {} instances", app.opts.app_name(), n),
                        },
                        Vec::new(),
                    )),
                    Err(e) => Err(e),
                }
            }
            Command::Reset { targets } => {
                let apps = self.resolve(&targets).await?;
                for app in apps {
                    let (tx, rx) = oneshot::channel();
                    if app.ctl.send(Ctl::Reset { reply: tx }).await.is_ok() {
                        let _ = tokio::time::timeout(Duration::from_secs(10), rx).await;
                    }
                }
                Ok((Reply::Ok, Vec::new()))
            }
            Command::Kill => {
                self.shutdown_all().await;
                Ok((Reply::Ok, Vec::new()))
            }
            Command::Save { force } => {
                if !force && self.app_list().await.is_empty() {
                    return Err(
                        "no process to save; use `fe save --force` to overwrite the dump with an empty list"
                            .into(),
                    );
                }
                let count = self.save().await?;
                Ok((
                    Reply::Text {
                        text: format!(
                            "Saved {count} process{} to {}",
                            if count == 1 { "" } else { "es" },
                            self.paths.dump_file().display()
                        ),
                    },
                    Vec::new(),
                ))
            }
            Command::Resurrect { force } => {
                let (records, warnings) = self.resurrect(force).await?;
                Ok((
                    Reply::Text {
                        text: format!(
                            "Resurrected {} process{}",
                            records.len(),
                            if records.len() == 1 { "" } else { "es" }
                        ),
                    },
                    warnings,
                ))
            }
            Command::Flush { targets } => {
                let apps = if targets.is_empty() {
                    self.app_list().await
                } else {
                    self.resolve(&targets).await?
                };
                for app in apps {
                    self.logs.truncate(&app.out_log).await;
                    if app.err_log != app.out_log {
                        self.logs.truncate(&app.err_log).await;
                    }
                }
                Ok((Reply::Ok, Vec::new()))
            }
            Command::ReloadLogs => {
                self.reload_config().await;
                self.logs.reopen_all();
                Ok((Reply::Ok, Vec::new()))
            }
            Command::SendSignal { signal, targets } => {
                let sig = util::signal_from_str(&signal)
                    .ok_or_else(|| format!("unknown signal `{signal}`"))?;
                let apps = self.resolve(&targets).await?;
                let mut failures = Vec::new();
                for app in apps {
                    let (tx, rx) = oneshot::channel();
                    if app.ctl.send(Ctl::Signal { sig, reply: tx }).await.is_ok() {
                        match rx.await {
                            Ok(Ok(())) => {}
                            Ok(Err(e)) => failures.push(format!("{}: {e}", app.opts.app_name())),
                            Err(_) => {}
                        }
                    }
                }
                if !failures.is_empty() {
                    return Err(failures.join("; "));
                }
                Ok((Reply::Ok, Vec::new()))
            }
            Command::Send { targets, message } => {
                let apps = self.resolve(&targets).await?;
                let app = apps
                    .into_iter()
                    .next()
                    .ok_or_else(|| "no process selected".to_string())?;
                let (tx, rx) = oneshot::channel();
                app.ctl
                    .send(Ctl::Send { message, reply: tx })
                    .await
                    .map_err(|e| format!("cannot reach app: {e}"))?;
                rx.await
                    .map_err(|e| format!("cannot reach app: {e}"))?
                    .map(|_| (Reply::Ok, Vec::new()))
            }
            Command::Broadcast { targets, message } => {
                let apps = self.resolve(&targets).await?;
                let app = apps
                    .into_iter()
                    .next()
                    .ok_or_else(|| "no process selected".to_string())?;
                let (tx, rx) = oneshot::channel();
                app.ctl
                    .send(Ctl::Broadcast { message, reply: tx })
                    .await
                    .map_err(|e| format!("cannot reach app: {e}"))?;
                rx.await
                    .map_err(|e| format!("cannot reach app: {e}"))?
                    .map(|_| (Reply::Ok, Vec::new()))
            }
            Command::Trigger {
                targets,
                action,
                params,
            } => {
                let apps = self.resolve(&targets).await?;
                let app = apps
                    .into_iter()
                    .next()
                    .ok_or_else(|| "no process selected".to_string())?;
                // Triggers travel over the app's stdin control channel; only
                // the Node wrapper understands them.
                let (tx, rx) = oneshot::channel();
                app.ctl
                    .send(Ctl::Trigger {
                        action,
                        params,
                        reply: tx,
                    })
                    .await
                    .map_err(|e| format!("cannot reach app: {e}"))?;
                match rx.await {
                    Ok(Ok(value)) => Ok((
                        Reply::Text {
                            text: serde_json::to_string(&value).unwrap_or_default(),
                        },
                        Vec::new(),
                    )),
                    Ok(Err(error)) => Err(error),
                    Err(_) => Err("the app did not answer the trigger".into()),
                }
            }
            Command::RotateWebToken => {
                let token = ferrite_api::web::rotate_token(&self.paths.web_token_file())
                    .map_err(|error| format!("{error:#}"))?;
                // The new token also ends every open event stream.
                self.web_token.replace(token.clone());
                Ok((Reply::Text { text: token }, Vec::new()))
            }
            Command::Env { targets } => {
                let apps = self.resolve(&targets).await?;
                let mut map = serde_json::Map::new();
                for app in apps {
                    map.insert(
                        app.opts.app_name(),
                        serde_json::to_value(&app.env).unwrap_or(json!({})),
                    );
                }
                Ok((
                    Reply::Json {
                        value: serde_json::Value::Object(map),
                    },
                    Vec::new(),
                ))
            }
        }
    }
}

fn write_wrapper(path: &Path) {
    let Some(parent) = path.parent() else {
        return;
    };
    let _ = std::fs::create_dir_all(parent);
    // Homes from older versions hold one wrapper per runtime; drop them.
    for legacy in ["node_wrapper.js", "bun_wrapper.js"] {
        let _ = std::fs::remove_file(parent.join(legacy));
    }
    let _ = std::fs::write(path, ferrite_assets::WRAPPER);
    // The preload sits beside the wrapper; Bun cluster apps load it by path.
    let _ = std::fs::write(parent.join("http_share.js"), ferrite_assets::HTTP_SHARE);
}

async fn apply_sample(app: &App, cpu: f64, mem: u64) {
    {
        let mut snap = app.snap.write().await;
        snap.cpu = cpu;
        snap.memory = mem;
        snap.history.push(HistorySample { cpu, memory: mem });
        if snap.history.len() > 60 {
            let excess = snap.history.len() - 60;
            snap.history.drain(0..excess);
        }
    }
    if let Some(limit) = app.opts.max_memory_bytes() {
        if mem > limit {
            let _ = app.internal.try_send(Internal::MemoryLimit);
        }
    }
}

/// Background CPU/RSS sampling loop.
pub async fn sample_loop(daemon: Arc<Daemon>) {
    loop {
        let interval = daemon.sample_interval().await;
        tokio::time::sleep(interval).await;
        let table = metrics::read_ps().await;
        let apps = daemon.app_list().await;
        for app in apps {
            let (roots, containers, compose) = {
                let snap = app.snap.read().await;
                (
                    snap.pids.clone(),
                    snap.containers.clone(),
                    snap.compose.clone(),
                )
            };
            // Container processes live in their own namespaces, so ask the
            // engine instead of reading the host process table.
            if !containers.is_empty() {
                let mut cpu = 0.0;
                let mut mem = 0;
                let mut sampled = false;
                for runtime in &containers {
                    if let Some((member_cpu, member_mem)) =
                        crate::container::stats(&runtime.engine, &runtime.name).await
                    {
                        cpu += member_cpu;
                        mem += member_mem;
                        sampled = true;
                    }
                }
                if sampled {
                    apply_sample(&app, cpu, mem).await;
                }
                continue;
            }
            if let Some(runtime) = compose {
                if let Some((cpu, mem)) = crate::container::compose_stats(&runtime).await {
                    apply_sample(&app, cpu, mem).await;
                }
                continue;
            }
            if table.is_empty() || roots.is_empty() {
                continue;
            }
            let (cpu, mem) = metrics::aggregate(&roots, &table);
            apply_sample(&app, cpu, mem).await;
        }
    }
}

/// Periodic log rotation check.
pub async fn rotation_loop(daemon: Arc<Daemon>) {
    loop {
        let wait = daemon
            .config
            .read()
            .await
            .rotation()
            .worker_interval_ms
            .max(1000);
        tokio::time::sleep(Duration::from_millis(wait)).await;
        daemon.logs.rotate_all().await;
    }
}
