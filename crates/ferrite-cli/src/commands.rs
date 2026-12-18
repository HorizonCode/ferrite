//! Implementations of the `fe` commands.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use ferrite_api::Client;
use ferrite_assets::{ECOSYSTEM_JS, ECOSYSTEM_JSON, MODULE_INDEX_JS, MODULE_PACKAGE_JSON};
use ferrite_proto::compose::{is_compose_file, COMPOSE_FILES};
use ferrite_proto::config::{
    ComposeSpec, GlobalConfig, ProcessModule, StartOptions, Task, Watch, SETTINGS,
};
use ferrite_proto::ecosystem::Ecosystem;
use ferrite_proto::events::{Event, Subscription};
use ferrite_proto::lock::FileLock;
use ferrite_proto::paths::Paths;
use ferrite_proto::pm2;
use ferrite_proto::record::{ProcStatus, ProcessRecord};
use ferrite_proto::rpc::{Command, Reply};
use ferrite_proto::util::{self, shell_split};
use ferrite_proto::{ExecMode, VERSION};
use ferrite_startup::{
    detect as detect_init, pm2_autostart_configured, InitSystem, StartupOptions,
};
use serde_json::Value;

use crate::render;
use crate::{Global, StartArgs, UpgradeArgs};

pub async fn connect(global: &Global) -> Result<Client> {
    connect_mode(global, true).await
}

/// Connect to the daemon. With `verify_version` false, an older daemon is
/// accepted so `fe update` can replace it.
async fn connect_mode(global: &Global, verify_version: bool) -> Result<Client> {
    if global.no_daemon {
        let paths = Paths::new();
        paths.ensure()?;
        let color = global.color();
        tokio::spawn(async move {
            if let Err(error) = ferrite_daemon::server::run().await {
                render::warn(format!("daemon exited: {error:#}"), color);
            }
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while std::time::Instant::now() < deadline {
            if ferrite_api::client::daemon_alive(&paths).await {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
    if verify_version {
        Client::connect().await
    } else {
        Client::connect_unchecked().await
    }
}

fn parse_instances(value: &str) -> Result<i64> {
    if value.eq_ignore_ascii_case("max") {
        return Ok(0);
    }
    value
        .trim()
        .parse::<i64>()
        .map_err(|_| anyhow!("invalid instances value `{value}`"))
}

/// The flags take one command line per use and have no name; a task with a
/// name, a schedule or several commands comes from an ecosystem file.
fn command_tasks(commands: &[String]) -> Vec<Task> {
    commands
        .iter()
        .map(|command| Task {
            name: None,
            schedule: None,
            commands: vec![command.clone()],
        })
        .collect()
}

fn apply_flags(opts: &mut StartOptions, args: &StartArgs) -> Result<()> {
    if let Some(name) = &args.name {
        opts.name = Some(name.clone());
    }
    if let Some(instances) = &args.instances {
        opts.instances = parse_instances(instances)?;
    }
    if let Some(mode) = &args.exec_mode {
        opts.exec_mode = mode.parse::<ExecMode>().map_err(|e| anyhow!(e))?;
    }
    if let Some(cwd) = &args.cwd {
        opts.cwd = Some(cwd.clone());
    }
    if let Some(interpreter) = &args.interpreter {
        opts.interpreter = Some(interpreter.clone());
    }
    if let Some(interpreter_args) = &args.interpreter_args {
        opts.interpreter_args = shell_split(interpreter_args);
    }
    if args.shell {
        opts.shell = true;
    }
    if args.watch {
        opts.watch = Watch::All;
    }
    if !args.ignore_watch.is_empty() {
        opts.ignore_watch = args.ignore_watch.clone();
    }
    if let Some(delay) = args.watch_delay {
        opts.watch_delay = delay;
    }
    if let Some(memory) = &args.max_memory_restart {
        if util::parse_memory(memory).is_none() {
            bail!("invalid --max-memory-restart value `{memory}`");
        }
        opts.max_memory_restart = Some(memory.clone());
    }
    if let Some(restarts) = args.max_restarts {
        opts.max_restarts = restarts;
    }
    if let Some(min_uptime) = &args.min_uptime {
        opts.min_uptime = util::parse_duration_ms(min_uptime)
            .ok_or_else(|| anyhow!("invalid --min-uptime `{min_uptime}`"))?;
    }
    if let Some(delay) = args.restart_delay {
        opts.restart_delay = delay;
    }
    if let Some(delay) = args.exp_backoff_restart_delay {
        opts.exp_backoff_restart_delay = Some(delay);
    }
    if let Some(cron) = &args.cron_restart {
        ferrite_proto::cron::CronExpr::parse(cron).map_err(|e| anyhow!(e))?;
        opts.cron_restart = Some(cron.clone());
    }
    if args.no_autorestart {
        opts.autorestart = false;
    }
    if !args.stop_exit_codes.is_empty() {
        opts.stop_exit_codes = args.stop_exit_codes.clone();
    }
    if let Some(timeout) = args.kill_timeout {
        opts.kill_timeout = timeout;
    }
    if args.no_treekill {
        opts.treekill = false;
    }
    if args.wait_ready {
        opts.wait_ready = true;
    }
    if let Some(timeout) = args.listen_timeout {
        opts.listen_timeout = timeout;
    }
    if args.shutdown_with_message {
        opts.shutdown_with_message = true;
    }
    if !args.secret.is_empty() {
        opts.secrets = args.secret.clone();
    }
    if let Some(spec) = &args.health_check {
        let mut check = ferrite_proto::config::HealthCheck::parse(spec).map_err(|e| anyhow!(e))?;
        if let Some(interval) = args.health_interval {
            check.interval = interval;
        }
        if let Some(timeout) = args.health_timeout {
            check.timeout = timeout;
        }
        if let Some(retries) = args.health_retries {
            check.retries = retries;
        }
        if args.no_health_restart {
            check.restart = false;
        }
        opts.health_check = Some(check);
    }
    if !args.pre_start_task.is_empty() {
        opts.pre_start_tasks = command_tasks(&args.pre_start_task);
    }
    if !args.post_task.is_empty() {
        opts.post_tasks = command_tasks(&args.post_task);
    }
    if let Some(path) = &args.out_file {
        opts.out_file = Some(path.clone());
    }
    if let Some(path) = &args.error_file {
        opts.error_file = Some(path.clone());
    }
    if let Some(path) = &args.log_file {
        opts.log_file = Some(path.clone());
    }
    if args.merge_logs {
        opts.merge_logs = true;
    }
    if let Some(fmt) = &args.log_date_format {
        opts.log_date_format = Some(fmt.clone());
    }
    if args.time {
        opts.time = true;
    }
    if args.force {
        opts.force = true;
    }
    if let Some(user) = &args.user {
        opts.user = Some(user.clone());
    }
    if let Some(uid) = &args.uid {
        opts.uid = Some(uid.clone());
    }
    if let Some(gid) = &args.gid {
        opts.gid = Some(gid.clone());
    }
    if args.no_automation {
        opts.automation = false;
    }
    if !args.ext.is_empty() {
        opts.ext = args.ext.clone();
    }
    if !args.filter_env.is_empty() {
        opts.filter_env = args.filter_env.clone();
    }
    if args.no_autostart {
        opts.autostart = false;
    }
    if args.no_vizion {
        opts.vizion = false;
    }
    if args.execute_command {
        opts.interpreter = Some("none".into());
    }
    if args.source_map_support {
        opts.source_map_support = true;
    }
    if args.disable_source_map_support {
        opts.source_map_support = false;
    }
    if let Some(kind) = &args.log_type {
        if !kind.eq_ignore_ascii_case("raw") && !kind.eq_ignore_ascii_case("json") {
            bail!("invalid --log-type `{kind}` (use raw or json)");
        }
        opts.log_type = Some(kind.clone());
    }
    if args.disable_logs {
        opts.disable_logs = true;
    }
    if let Some(path) = &args.pid_file {
        opts.pid_file = Some(path.clone());
    }
    if !args.args.is_empty() {
        opts.args = args.args.clone();
    }
    if args.image.is_some()
        || args.engine.is_some()
        || !args.container_port.is_empty()
        || !args.container_volume.is_empty()
        || args.network.is_some()
        || args.pull.is_some()
        || args.container_name.is_some()
        || args.container_workdir.is_some()
        || args.container_healthcheck.is_some()
        || args.container_health_interval.is_some()
        || args.container_memory.is_some()
        || args.container_cpus.is_some()
    {
        let mut spec = opts.containers.first().cloned().unwrap_or_default();
        if let Some(image) = &args.image {
            spec.image = image.clone();
        }
        if let Some(engine) = &args.engine {
            spec.engine = Some(engine.clone());
        }
        if !args.container_port.is_empty() {
            spec.ports = args.container_port.clone();
        }
        if !args.container_volume.is_empty() {
            spec.volumes = args.container_volume.clone();
        }
        if let Some(network) = &args.network {
            spec.network = Some(network.clone());
        }
        if let Some(pull) = &args.pull {
            spec.pull = Some(pull.clone());
        }
        if let Some(name) = &args.container_name {
            spec.name = Some(name.clone());
        }
        if let Some(healthcheck) = &args.container_healthcheck {
            spec.healthcheck = Some(healthcheck.clone());
        }
        if let Some(interval) = &args.container_health_interval {
            spec.health_interval = Some(interval.clone());
        }
        if let Some(memory) = &args.container_memory {
            spec.memory = Some(memory.clone());
        }
        if let Some(cpus) = &args.container_cpus {
            spec.cpus = Some(cpus.clone());
        }
        if let Some(workdir) = &args.container_workdir {
            spec.workdir = Some(workdir.clone());
        }
        opts.containers = vec![spec];
    }
    Ok(())
}

/// Turn a Compose file path into an app. The file is used from its own
/// directory, so relative `env_file`, volumes and build paths keep working.
fn compose_opts(path: &Path) -> StartOptions {
    let mut opts = StartOptions::new("");
    opts.compose = Some(ComposeSpec {
        file: path.to_string_lossy().to_string(),
        ..Default::default()
    });
    // A bare file name has no usable parent; use the current directory so the
    // app name comes from the directory, not from "compose".
    let dir = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() && parent != Path::new(".") => {
            parent.to_path_buf()
        }
        _ => std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
    };
    opts.cwd = Some(dir.to_string_lossy().to_string());
    opts
}

fn report_warnings(eco: &Ecosystem, global: &Global) {
    if global.silent {
        return;
    }
    for warning in &eco.warnings {
        render::warn(warning, global.color());
    }
}

fn looks_like_ecosystem(path: &Path) -> bool {
    if Ecosystem::is_ecosystem_path(path) {
        return true;
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if name.starts_with("ecosystem") || name.starts_with("pm2") || name.starts_with("ferrite") {
        return true;
    }
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str(),
        "json" | "yaml" | "yml" | "toml"
    )
}

fn expand_targets(targets: &[String]) -> Result<(Vec<String>, Vec<StartOptions>)> {
    let mut tokens = Vec::new();
    let mut apps = Vec::new();
    for target in targets {
        let path = Path::new(target);
        if path.is_file() && is_compose_file(path) {
            let mut opts = compose_opts(path);
            opts.normalize();
            tokens.push(opts.app_name());
            apps.push(opts);
        } else if path.is_file() && looks_like_ecosystem(path) {
            let eco = Ecosystem::load(path)?;
            for app in eco.apps {
                tokens.push(app.app_name());
                apps.push(app);
            }
        } else {
            tokens.push(target.clone());
        }
    }
    Ok((tokens, apps))
}

/// Wait briefly for a freshly started app to leave its startup status, so the
/// start output shows the real status and pid. Container apps are returned at
/// once: a build or pull can take minutes.
async fn settle_start(client: &mut Client, records: Vec<ProcessRecord>) -> Vec<ProcessRecord> {
    if records
        .iter()
        .any(|record| !record.containers.is_empty() || record.compose.is_some())
    {
        return records;
    }
    let ids: Vec<i64> = records.iter().map(|record| record.id).collect();
    let deadline = Instant::now() + Duration::from_millis(2000);
    let mut latest = records;
    loop {
        let current = match client.list_with_modules(true).await {
            Ok(current) => current,
            Err(_) => return latest,
        };
        let selected: Vec<ProcessRecord> = current
            .into_iter()
            .filter(|record| ids.contains(&record.id))
            .collect();
        if selected.len() == ids.len() {
            latest = selected;
            let settled = latest.iter().all(|record| {
                !matches!(
                    record.status,
                    ProcStatus::Launching | ProcStatus::Building | ProcStatus::Pulling
                )
            });
            if settled {
                return latest;
            }
        }
        if Instant::now() >= deadline {
            return latest;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn select_records(records: &[ProcessRecord], tokens: &[String]) -> Vec<ProcessRecord> {
    records
        .iter()
        .filter(|record| {
            tokens.iter().any(|token| {
                token.eq_ignore_ascii_case("all")
                    || token == &record.name
                    || token == &record.namespace
                    || token.parse::<i64>().ok() == Some(record.id)
            })
        })
        .cloned()
        .collect()
}

fn filter_existing(tokens: &[String], existing: &[ProcessRecord], global: &Global) -> Vec<String> {
    let mut keep = Vec::new();
    for token in tokens {
        let is_all = token.eq_ignore_ascii_case("all");
        let is_id = token.parse::<i64>().is_ok();
        let is_name = existing
            .iter()
            .any(|r| r.name == *token || r.namespace == *token);
        if is_all || is_id || is_name {
            keep.push(token.clone());
        } else if !global.silent {
            render::warn(
                format!("process `{token}` is not managed, skipping"),
                global.color(),
            );
        }
    }
    keep
}

pub async fn start(args: StartArgs, global: &Global) -> Result<()> {
    let only: Vec<String> = args
        .only
        .as_deref()
        .map(|v| v.split(',').map(|s| s.trim().to_string()).collect())
        .unwrap_or_default();
    let mut apps: Vec<StartOptions> = Vec::new();

    if args.targets.is_empty() {
        if args.image.is_some() {
            let mut opts = StartOptions::new("");
            apply_flags(&mut opts, &args)?;
            apps.push(opts);
        } else {
            let cwd = std::env::current_dir()?;
            match Ecosystem::find_in_dir(&cwd) {
                Some(path) => {
                    let eco = Ecosystem::load(&path)?;
                    report_warnings(&eco, global);
                    let mut selected = eco.select(&only);
                    for app in &mut selected {
                        apply_flags(app, &args)?;
                    }
                    apps = selected;
                }
                // A directory with a Compose file starts that stack.
                None => match COMPOSE_FILES
                    .iter()
                    .map(|name| cwd.join(name))
                    .find(|path| path.is_file())
                {
                    Some(path) => apps.push(compose_opts(&path)),
                    None => bail!(
                        "no script, image, ecosystem or compose file given, and none found in {}",
                        cwd.display()
                    ),
                },
            }
        }
    } else if args.image.is_some() {
        bail!("`--image` cannot be combined with a script or ecosystem target");
    } else {
        let mut scripts: Vec<String> = Vec::new();
        for target in &args.targets {
            let path = Path::new(target);
            if path.is_file() && is_compose_file(path) {
                apps.push(compose_opts(path));
            } else if path.is_file() && looks_like_ecosystem(path) {
                let eco = Ecosystem::load(path)?;
                report_warnings(&eco, global);
                let mut selected = eco.select(&only);
                for app in &mut selected {
                    apply_flags(app, &args)?;
                }
                apps.extend(selected);
            } else {
                scripts.push(target.clone());
            }
        }
        if let Some(first) = scripts.first() {
            let mut opts = StartOptions::new(first.clone());
            if scripts.len() > 1 {
                opts.args = scripts[1..].to_vec();
            }
            apply_flags(&mut opts, &args)?;
            apps.push(opts);
        }
    }

    if apps.is_empty() {
        bail!("no app matched the request (check --only)");
    }
    for app in &mut apps {
        if let Some(namespace) = &global.namespace {
            app.namespace = namespace.clone();
        }
        let warnings = app.normalize();
        for warning in warnings {
            if !global.silent {
                render::warn(warning, global.color());
            }
        }
    }

    let env = args.env.clone();
    let mut client = connect(global).await?;
    let records = client.start(apps, env, only, args.force).await?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&records)?);
    } else if !global.silent {
        let records = settle_start(&mut client, records).await;
        render::started(&records, global.color());
        if args.attach {
            if let Some(first) = records.iter().find(|record| !record.module) {
                let target = first.name.clone();
                attach(target, global).await?;
            }
        }
    }
    Ok(())
}

pub async fn stop(targets: Vec<String>, global: &Global) -> Result<()> {
    let mut client = connect(global).await?;
    let (tokens, _apps) = expand_targets(&targets)?;
    let existing = client.list_with_modules(true).await?;
    let keep = filter_existing(&tokens, &existing, global);
    if keep.is_empty() {
        bail!("no matching process to stop (run `fe list` to see managed processes)");
    }
    client.stop(keep.clone()).await?;
    if !global.silent {
        let records = client.list_with_modules(true).await?;
        render::changed("Stopped", &select_records(&records, &keep), global.color());
    }
    Ok(())
}

pub async fn restart(targets: Vec<String>, update_env: bool, global: &Global) -> Result<()> {
    let mut client = connect(global).await?;
    let (tokens, apps) = expand_targets(&targets)?;
    let existing = client.list_with_modules(true).await?;
    let mut to_restart = filter_existing(&tokens, &existing, global);
    let mut to_start = Vec::new();
    for app in apps {
        if existing.iter().any(|r| r.name == app.app_name()) {
            to_restart.push(app.app_name());
        } else {
            to_start.push(app);
        }
    }
    to_restart.sort();
    to_restart.dedup();
    let env = if update_env {
        Some(std::env::vars().collect::<BTreeMap<_, _>>())
    } else {
        None
    };
    if !to_restart.is_empty() {
        client
            .request(Command::Restart {
                targets: to_restart,
                env,
            })
            .await?;
    }
    if !to_start.is_empty() {
        client.start(to_start, None, Vec::new(), false).await?;
    }
    if !global.silent {
        let records = client.list_with_modules(true).await?;
        render::changed(
            "Restarted",
            &select_records(&records, &tokens),
            global.color(),
        );
    }
    Ok(())
}

pub async fn reload(
    targets: Vec<String>,
    graceful: bool,
    update_env: bool,
    global: &Global,
) -> Result<()> {
    let mut client = connect(global).await?;
    let (tokens, _apps) = expand_targets(&targets)?;
    let existing = client.list_with_modules(true).await?;
    let keep = filter_existing(&tokens, &existing, global);
    if keep.is_empty() {
        bail!("no matching process to reload (run `fe list` to see managed processes)");
    }
    let env = if update_env {
        Some(std::env::vars().collect::<BTreeMap<_, _>>())
    } else {
        None
    };
    client
        .request(Command::Reload {
            targets: keep.clone(),
            graceful,
            env,
        })
        .await?;
    if !global.silent {
        let records = client.list_with_modules(true).await?;
        render::changed("Reloaded", &select_records(&records, &keep), global.color());
    }
    Ok(())
}

/// PM2 `startOrReload` / `startOrGracefulReload`: start apps that are not
/// managed yet, and reload the ones that are.
pub async fn start_or_reload(
    targets: Vec<String>,
    graceful: bool,
    update_env: bool,
    global: &Global,
) -> Result<()> {
    let mut client = connect(global).await?;
    let (tokens, apps) = expand_targets(&targets)?;
    let existing = client.list_with_modules(true).await?;
    let mut to_reload = Vec::new();
    let mut to_start = Vec::new();
    for app in apps {
        if existing.iter().any(|record| record.name == app.app_name()) {
            to_reload.push(app.app_name());
        } else {
            to_start.push(app);
        }
    }
    for token in &tokens {
        if !to_reload.contains(token)
            && !to_start.iter().any(|app| &app.app_name() == token)
            && existing
                .iter()
                .any(|record| &record.name == token || &record.namespace == token)
        {
            to_reload.push(token.clone());
        }
    }
    if tokens.iter().any(|token| token.eq_ignore_ascii_case("all")) {
        to_reload.push("all".to_string());
    }
    if to_reload.is_empty() && to_start.is_empty() {
        bail!("no matching process to reload (run `fe list` to see managed processes)");
    }
    to_reload.sort();
    to_reload.dedup();
    let env = if update_env {
        Some(std::env::vars().collect::<BTreeMap<_, _>>())
    } else {
        None
    };
    if !to_reload.is_empty() {
        client
            .request(Command::Reload {
                targets: to_reload.clone(),
                graceful,
                env,
            })
            .await?;
    }
    if !to_start.is_empty() {
        client.start(to_start, None, Vec::new(), false).await?;
    }
    if !global.silent {
        let records = client.list_with_modules(true).await?;
        render::changed(
            if graceful {
                "Gracefully reloaded"
            } else {
                "Reloaded"
            },
            &select_records(&records, &tokens),
            global.color(),
        );
    }
    Ok(())
}

pub async fn delete(
    targets: Vec<String>,
    containers: bool,
    volumes: bool,
    global: &Global,
) -> Result<()> {
    let mut client = connect(global).await?;
    let (tokens, _apps) = expand_targets(&targets)?;
    let existing = client.list_with_modules(true).await?;
    let keep = filter_existing(&tokens, &existing, global);
    if keep.is_empty() {
        bail!("no matching process to delete (run `fe list` to see managed processes)");
    }
    // Keep the names: after the delete the records are gone from the daemon.
    let deleted = select_records(&existing, &keep);
    client.delete(keep, containers || volumes, volumes).await?;
    if !global.silent {
        render::deleted(&deleted, global.color());
    }
    Ok(())
}

pub async fn scale(name: String, spec: String, global: &Global) -> Result<()> {
    let mut client = connect(global).await?;
    let target = name.clone();
    match client.request(Command::Scale { name, spec }).await? {
        (Reply::Text { text }, warnings) => {
            if !global.silent {
                render::done(text, global.color());
                let records = client.list_with_modules(true).await?;
                let selected = select_records(&records, &[target]);
                if !selected.is_empty() {
                    println!();
                    render::print_table(&selected, global.color());
                }
            }
            for warning in warnings {
                render::warn(warning, global.color());
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

pub async fn reset(targets: Vec<String>, global: &Global) -> Result<()> {
    let mut client = connect(global).await?;
    let tokens = targets.clone();
    client.request(Command::Reset { targets }).await?;
    if !global.silent {
        let records = client.list_with_modules(true).await?;
        render::changed(
            "Reset restart counters for",
            &select_records(&records, &tokens),
            global.color(),
        );
    }
    Ok(())
}

pub async fn kill(global: &Global) -> Result<()> {
    let mut client = connect(global).await?;
    client.kill_daemon().await?;
    // A following command must not reach the daemon while it is still going
    // down; `fe kill` returns only when the socket is closed.
    // The daemon gives its apps up to 15s to stop in total.
    client
        .wait_for_shutdown(std::time::Duration::from_secs(20))
        .await?;
    if !global.silent {
        render::done(
            "Stopped all processes and shut down the daemon.",
            global.color(),
        );
    }
    Ok(())
}

pub async fn list(modules: bool, json: bool, global: &Global) -> Result<()> {
    let mut client = connect(global).await?;
    let records = client.list_with_modules(modules).await?;
    if json {
        println!("{}", serde_json::to_string(&records)?);
    } else {
        render::list(&records, global.color());
    }
    Ok(())
}

pub async fn jlist(pretty: bool, global: &Global) -> Result<()> {
    let mut client = connect(global).await?;
    let records = client.list_with_modules(true).await?;
    if pretty {
        println!("{}", serde_json::to_string_pretty(&records)?);
    } else {
        println!("{}", serde_json::to_string(&records)?);
    }
    Ok(())
}

pub async fn describe(targets: Vec<String>, global: &Global) -> Result<()> {
    let mut client = connect(global).await?;
    let (tokens, _apps) = expand_targets(&targets)?;
    let records = client.describe(tokens).await?;
    render::describe(&records, global.color());
    Ok(())
}

pub async fn pid(name: Option<String>, global: &Global) -> Result<()> {
    let mut client = connect(global).await?;
    let records = client.list_with_modules(true).await?;
    let mut pids = Vec::new();
    for record in &records {
        if let Some(name) = &name {
            if record.name != *name {
                continue;
            }
        }
        if let Some(pid) = record.pid {
            pids.push(pid.to_string());
        }
    }
    if pids.is_empty() {
        bail!("no running process found");
    }
    println!("{}", pids.join(" "));
    Ok(())
}

pub async fn id(name: String, global: &Global) -> Result<()> {
    let mut client = connect(global).await?;
    let records = client.list_with_modules(true).await?;
    let ids: Vec<String> = records
        .iter()
        .filter(|r| r.name == name)
        .map(|r| r.id.to_string())
        .collect();
    if ids.is_empty() {
        bail!("no process named `{name}`");
    }
    println!("{}", ids.join(" "));
    Ok(())
}

pub async fn ping(global: &Global) -> Result<()> {
    let mut client = connect(global).await?;
    match client.request(Command::Ping).await? {
        (Reply::Pong { .. }, _) => {
            render::done("pong", global.color());
            Ok(())
        }
        _ => bail!("unexpected reply from the daemon"),
    }
}

pub async fn report(global: &Global) -> Result<()> {
    let paths = Paths::new();
    render::note(
        format!(
            "Ferrite {} (protocol {})",
            VERSION,
            ferrite_proto::PROTOCOL_VERSION
        ),
        global.color(),
    );
    println!("Home:     {}", paths.home().display());
    println!(
        "OS:       {} {}",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    println!("Cores:    {}", util::available_cpus());
    let node = std::process::Command::new("node")
        .arg("--version")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
    println!(
        "Node:     {}",
        node.unwrap_or_else(|| "not installed".into())
    );
    match connect(global).await {
        Ok(mut client) => {
            if let (Reply::Json { value }, _) = client.request(Command::Info).await? {
                println!("Daemon:   running (pid {})", value["pid"]);
                println!("Daemon up since: {}", value["started_at"]);
                println!("Managed apps: {}", value["apps"]);
            }
            let records = client.list_with_modules(true).await?;
            for record in records {
                render::hint(
                    &format!(
                        "  [{}] {} — {} (pid {})",
                        record.id,
                        record.name,
                        record.status.as_str(),
                        record
                            .pid
                            .map(|p| p.to_string())
                            .unwrap_or_else(|| "-".into())
                    ),
                    global.color(),
                );
            }
        }
        Err(error) => println!("Daemon:   not reachable ({error})"),
    }
    Ok(())
}

pub fn secret_set(name: String, value: Option<String>, global: &Global) -> Result<()> {
    use ferrite_proto::secrets;

    if !secrets::valid_name(&name) {
        anyhow::bail!("`{name}` is not a valid secret name (letters, digits and `_`)");
    }
    let value = match value {
        Some(value) => value,
        None => {
            use std::io::Write;
            eprint!("Value for {name}: ");
            std::io::stderr().flush().ok();
            let mut line = String::new();
            std::io::stdin().read_line(&mut line)?;
            line.trim_end_matches(['\r', '\n']).to_string()
        }
    };
    if value.trim().is_empty() {
        anyhow::bail!("a secret needs a value");
    }
    let paths = Paths::new();
    let mut values = secrets::load(&paths);
    values.insert(name.clone(), value);
    secrets::save(&paths, &values)?;
    if !global.silent {
        render::done(format!("Stored secret `{name}`."), global.color());
        render::hint(
            &format!("Start an app with `--secret {name}` or `--secret all` to inject it."),
            global.color(),
        );
    }
    Ok(())
}

pub fn secret_list(global: &Global) -> Result<()> {
    use ferrite_proto::secrets;

    let paths = Paths::new();
    let values = secrets::load(&paths);
    if values.is_empty() {
        if !global.silent {
            render::hint(
                "No secrets yet. Add one with `fe secret set NAME`.",
                global.color(),
            );
        }
        return Ok(());
    }
    println!();
    for key in values.keys() {
        println!("  {}", render::paint(key, render::ACCENT, global.color()));
    }
    println!();
    if !global.silent {
        render::hint(
            &format!(
                "{} secrets in {}. Values are never printed.",
                values.len(),
                secrets::file(&paths).display()
            ),
            global.color(),
        );
    }
    Ok(())
}

pub fn secret_unset(name: String, global: &Global) -> Result<()> {
    use ferrite_proto::secrets;

    let paths = Paths::new();
    let mut values = secrets::load(&paths);
    if values.remove(&name).is_none() {
        anyhow::bail!("no secret named `{name}`");
    }
    secrets::save(&paths, &values)?;
    if !global.silent {
        render::done(format!("Removed secret `{name}`."), global.color());
    }
    Ok(())
}

/// Output options for `fe logs`.
#[derive(Clone, Copy, Default)]
pub struct LogOpts {
    pub errors: bool,
    pub out: bool,
    pub raw: bool,
    pub json: bool,
    pub timestamp: bool,
}

pub async fn logs(
    targets: Vec<String>,
    filter: ferrite_proto::logsearch::LogFilter,
    opts: LogOpts,
    global: &Global,
) -> Result<()> {
    if filter.is_active() {
        return search_logs(targets, filter, opts, global).await;
    }
    let client = connect(global).await?;
    let mut ids = Vec::new();
    let mut names = Vec::new();
    for token in &targets {
        if let Ok(id) = token.parse::<i64>() {
            ids.push(id);
        } else if !token.eq_ignore_ascii_case("all") {
            names.push(token.clone());
        }
    }
    let mut bus = client
        .subscribe(Subscription::for_targets(ids, names))
        .await?;
    let color = global.color();
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => return Ok(()),
            event = bus.next_event() => {
                match event {
                    Some(Event::LogOut { id, name, line }) => {
                        if !opts.errors {
                            print_log_line(color, id, &name, &line, false, &opts);
                        }
                    }
                    Some(Event::LogErr { id, name, line }) => {
                        if !opts.out {
                            print_log_line(color, id, &name, &line, true, &opts);
                        }
                    }
                    Some(_) => {}
                    None => return Ok(()),
                }
            }
        }
    }
}

/// Search the log files instead of following the live stream. This reads the
/// files of the selected apps, so it also shows lines written before the
/// command started.
async fn search_logs(
    targets: Vec<String>,
    filter: ferrite_proto::logsearch::LogFilter,
    opts: LogOpts,
    global: &Global,
) -> Result<()> {
    use ferrite_proto::logsearch;

    let mut client = connect(global).await?;
    let records = client.list_with_modules(true).await?;
    let selected: Vec<_> = records
        .iter()
        .filter(|record| {
            targets.is_empty()
                || targets.iter().any(|token| {
                    token.eq_ignore_ascii_case("all")
                        || token
                            .parse::<i64>()
                            .map(|id| id == record.id)
                            .unwrap_or(false)
                        || token.eq_ignore_ascii_case(&record.name)
                })
        })
        .collect();
    if selected.is_empty() {
        anyhow::bail!("no matching app; use `fe list` to see the names");
    }
    let color = global.color();
    let mut printed = 0usize;
    for record in selected {
        let files: Vec<(std::path::PathBuf, bool)> = match (filter.errors, opts.out) {
            (true, false) => vec![(std::path::PathBuf::from(&record.err_log_path), true)],
            (false, true) => vec![(std::path::PathBuf::from(&record.out_log_path), false)],
            _ => vec![
                (std::path::PathBuf::from(&record.out_log_path), false),
                (std::path::PathBuf::from(&record.err_log_path), true),
            ],
        };
        for (path, is_err) in files {
            let lines = logsearch::read_tail(&path);
            for line in logsearch::filter(lines, filter.grep.as_deref(), filter.lines) {
                print_log_line(color, record.id, &record.name, &line, is_err, &opts);
                printed += 1;
            }
        }
    }
    if printed == 0 && !global.silent {
        render::hint(
            "No line matched. Remove `--grep` or raise `--lines`.",
            color,
        );
    }
    Ok(())
}

fn print_log_line(color: bool, id: i64, name: &str, line: &str, is_err: bool, opts: &LogOpts) {
    if opts.json {
        let value = serde_json::json!({
            "timestamp": ferrite_proto::util::now_stamp("YYYY-MM-DD HH:mm:ss.SSS"),
            "type": if is_err { "err" } else { "out" },
            "process_id": id,
            "app_name": name,
            "message": line,
        });
        println!("{value}");
        return;
    }
    if opts.raw {
        if is_err {
            eprintln!("{line}");
        } else {
            println!("{line}");
        }
        return;
    }
    // Faint id and rule, accent name, red errors: the dashboard palette.
    let prefix = format!(
        "{}  {}  {}",
        render::paint(format!("{id:>2}"), render::FAINT, color),
        render::paint(name, render::ACCENT, color),
        render::paint("│", render::LINE, color)
    );
    let body = if opts.timestamp {
        let stamp = ferrite_proto::util::now_stamp("YYYY-MM-DD HH:mm:ss");
        format!("{stamp} {line}")
    } else {
        line.to_string()
    };
    if is_err {
        eprintln!("{prefix} {}", render::paint(&body, render::RED, color));
    } else {
        println!("{prefix} {body}");
    }
}

pub async fn flush(targets: Vec<String>, global: &Global) -> Result<()> {
    let mut client = connect(global).await?;
    let names = if targets.is_empty() {
        "all processes".to_string()
    } else {
        targets.join(", ")
    };
    client.request(Command::Flush { targets }).await?;
    if !global.silent {
        render::done(format!("Flushed logs for {names}."), global.color());
    }
    Ok(())
}

pub async fn reload_logs(global: &Global) -> Result<()> {
    let mut client = connect(global).await?;
    client.request(Command::ReloadLogs).await?;
    if !global.silent {
        render::done("log files reopened", global.color());
    }
    Ok(())
}

pub async fn save(force: bool, global: &Global) -> Result<()> {
    let mut client = connect(global).await?;
    if let (Reply::Text { text }, _) = client.request(Command::Save { force }).await? {
        if !global.silent {
            render::done(text, global.color());
            render::hint(
                "Run `fe resurrect` after a daemon restart to start these apps again.",
                global.color(),
            );
        }
    }
    Ok(())
}

pub fn cleardump(global: &Global) -> Result<()> {
    let paths = Paths::new();
    let path = paths.dump_file();
    let empty = ferrite_daemon::dump::DumpFile {
        version: 1,
        saved_at: ferrite_proto::util::now_ms(),
        apps: Vec::new(),
    };
    std::fs::create_dir_all(paths.home())?;
    std::fs::write(&path, serde_json::to_string_pretty(&empty)?)?;
    if !global.silent {
        render::done(format!("Cleared {}", path.display()), global.color());
    }
    Ok(())
}

pub async fn resurrect(force: bool, global: &Global) -> Result<()> {
    let mut client = connect(global).await?;
    if let (Reply::Text { text }, warnings) = client.request(Command::Resurrect { force }).await? {
        if !global.silent {
            render::done(text, global.color());
            let records = client.list_with_modules(true).await?;
            let records = settle_start(&mut client, records).await;
            if !records.is_empty() {
                println!();
                render::print_table(&records, global.color());
                println!();
                render::hint("Use `fe describe <name>` for details.", global.color());
            }
        }
        for warning in warnings {
            render::warn(warning, global.color());
        }
    }
    Ok(())
}

fn pm2_log_targets(paths: &Paths, app: &StartOptions) -> Vec<(PathBuf, PathBuf)> {
    let instances = app.resolved_instances();
    let per_instance =
        app.exec_mode.is_cluster() && !app.is_wrapper_cluster() && instances > 1 && !app.merge_logs;
    if per_instance {
        (0..instances)
            .map(|instance| paths.log_paths(&app.app_name(), Some(instance)))
            .collect()
    } else {
        vec![paths.log_paths(&app.app_name(), None)]
    }
}

fn describe_log_plan(sources: &[pm2::LogFile], targets: &[(PathBuf, PathBuf)]) -> String {
    if sources.is_empty() {
        return "no PM2 log files found".to_string();
    }
    let out = sources
        .iter()
        .filter(|file| matches!(file.kind, pm2::LogKind::Out))
        .count();
    let err = sources.len() - out;
    let destinations: Vec<String> = targets
        .iter()
        .map(|(out, err)| format!("{} / {}", out.display(), err.display()))
        .collect();
    format!(
        "{out} stdout + {err} stderr file(s) -> {}",
        destinations.join(", ")
    )
}

fn print_import_plan(
    app: &pm2::ImportedApp,
    sources: &[pm2::LogFile],
    targets: &[(PathBuf, PathBuf)],
    no_logs: bool,
    conflict: bool,
    force: bool,
) {
    let options = &app.options;
    println!(
        "  {} - {}, {} instance(s)",
        options.app_name(),
        options.exec_mode,
        options.resolved_instances()
    );
    println!("    script: {}", options.script);
    if options.namespace != ferrite_proto::config::DEFAULT_NAMESPACE {
        println!("    namespace: {}", options.namespace);
    }
    if conflict {
        if force {
            println!("    would replace the managed process");
        } else {
            println!("    would skip: already managed (use --force)");
        }
    } else {
        println!("    would import");
    }
    if no_logs {
        println!("    logs: disabled (--no-logs)");
    } else {
        println!("    logs: {}", describe_log_plan(sources, targets));
        let missing = sources.iter().filter(|file| !file.path.exists()).count();
        if missing > 0 {
            println!("    warning: {missing} PM2 log file(s) do not exist and would be skipped");
        }
    }
}

/// Warn when a port is already bound. During a preview the source app may
/// still hold it, so the message says so instead of calling it a conflict.
pub fn warn_port_in_use(port: u16, color: bool) {
    if std::net::TcpListener::bind(("127.0.0.1", port)).is_err() {
        render::warn(
            format!("port {port} is in use now; the source app may hold it"),
            color,
        );
    }
}

/// Read the host port from a `host:container` or `ip:host:container` spec.
pub fn host_port(spec: &str) -> Option<u16> {
    let parts: Vec<&str> = spec.rsplitn(3, ':').collect();
    if parts.len() < 2 {
        return None;
    }
    parts[1].trim().parse().ok()
}

/// Split repeated `--only` values and comma-separated lists into names.
pub fn split_only(values: &[String]) -> Vec<String> {
    values
        .iter()
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .collect()
}

pub async fn import_pm2(
    source: Option<PathBuf>,
    force: bool,
    no_logs: bool,
    dry_run: bool,
    only: Vec<String>,
    global: &Global,
) -> Result<()> {
    let (path, pm2_home) = match source {
        Some(path) if path.is_dir() => (path.join("dump.pm2"), Some(path)),
        Some(path) => {
            let home = path.parent().map(Path::to_path_buf);
            (path, home)
        }
        None => {
            let dump = pm2::default_dump_path();
            let home = dump.parent().map(Path::to_path_buf);
            (dump, home)
        }
    };
    let mut dump = pm2::load_dump(&path)?;
    let only = split_only(&only);
    if !only.is_empty() {
        dump.apps
            .retain(|app| only.iter().any(|name| name == &app.options.app_name()));
        if dump.apps.is_empty() {
            bail!("no saved apps matched --only");
        }
    }
    if dump.apps.is_empty() && dump.modules.is_empty() {
        bail!("no processes saved in {}", path.display());
    }

    if !global.silent {
        for warning in &dump.warnings {
            render::warn(warning, global.color());
        }
        for module in &dump.modules {
            let version = module
                .version
                .as_deref()
                .map(|version| format!(" {version}"))
                .unwrap_or_default();
            if module.logrotate {
                render::warn(
                    format!(
                        "PM2 module `{}`{version} is not imported; Ferrite has built-in log rotation (`fe install ferrite-logrotate`, then `fe set ferrite-logrotate:max_size 10M`)",
                        module.name
                    ),
                    global.color(),
                );
            } else {
                render::warn(
                    format!(
                        "PM2 module `{}`{version} is not imported; Ferrite does not run PM2 modules",
                        module.name
                    ),
                    global.color(),
                );
            }
        }
    }

    let mut client = if dry_run {
        Client::connect_existing().await.ok()
    } else {
        Some(connect(global).await?)
    };
    let existing = match client.as_mut() {
        Some(client) if !dry_run => client.list_with_modules(true).await?,
        Some(client) => client.list_with_modules(true).await.unwrap_or_default(),
        None => Vec::new(),
    };
    let paths = Paths::new();
    let mut to_start = Vec::new();
    let mut skipped = 0usize;
    let mut would_import = 0usize;

    if dry_run && !global.silent {
        println!("dry run: {}", path.display());
        if client.is_none() {
            println!("  daemon not running: existing processes were not checked");
        }
        for module in &dump.modules {
            println!("  {} - PM2 module, would skip", module.name);
        }
    }

    for mut app in dump.apps {
        if let Some(namespace) = &global.namespace {
            app.options.namespace = namespace.clone();
        }
        let name = app.options.app_name();
        let conflict = existing.iter().any(|record| record.name == name);
        let sources = if no_logs {
            Vec::new()
        } else {
            pm2::collect_logs(pm2_home.as_deref(), &name, &app.logs)
        };
        let targets = pm2_log_targets(&paths, &app.options);

        if dry_run {
            if !global.silent {
                print_import_plan(&app, &sources, &targets, no_logs, conflict, force);
                if let Some(port) = app
                    .options
                    .env
                    .get("PORT")
                    .and_then(|value| value.trim().parse::<u16>().ok())
                {
                    warn_port_in_use(port, global.color());
                }
            }
            if conflict && !force {
                skipped += 1;
            } else {
                would_import += 1;
            }
            continue;
        }

        if conflict {
            if !force {
                skipped += 1;
                if !global.silent {
                    render::warn(
                        format!("`{name}` is already managed, skipped"),
                        global.color(),
                    );
                }
                continue;
            }
            if let Some(client) = client.as_mut() {
                client.delete(vec![name.clone()], false, false).await?;
            }
        }

        if !no_logs {
            let out_targets: Vec<PathBuf> = targets.iter().map(|(out, _)| out.clone()).collect();
            let err_targets: Vec<PathBuf> = targets.iter().map(|(_, err)| err.clone()).collect();
            let missing = sources.iter().filter(|file| !file.path.exists()).count();
            if missing > 0 && !global.silent {
                render::warn(
                    format!("{missing} PM2 log file(s) for `{name}` are missing, skipping them"),
                    global.color(),
                );
            }
            match pm2::append_sources(&sources, &out_targets, &err_targets) {
                Ok(0) => {}
                Ok(bytes) if !global.silent => {
                    render::hint(
                        &format!("imported {bytes} byte(s) of logs for `{name}`"),
                        global.color(),
                    );
                }
                Ok(_) => {}
                Err(error) if !global.silent => {
                    render::warn(
                        format!("cannot import logs for `{name}`: {error}"),
                        global.color(),
                    );
                }
                Err(_) => {}
            }
        }
        to_start.push(app.options);
    }

    if dry_run {
        if !global.silent {
            render::hint(
                &format!(
                    "dry run: {would_import} process(es) would be imported, {skipped} skipped, {} module(s) ignored; nothing was started or copied",
                    dump.modules.len()
                ),
                global.color(),
            );
        }
        return Ok(());
    }

    if to_start.is_empty() {
        if !global.silent {
            render::hint(
                &format!(
                    "imported 0 process(es) from {} ({skipped} already managed, {} module(s) ignored)",
                    path.display(),
                    dump.modules.len()
                ),
                global.color(),
            );
        }
        return Ok(());
    }

    let count = to_start.len();
    let records = client
        .as_mut()
        .expect("non-dry-run import has a daemon client")
        .start(to_start, None, Vec::new(), false)
        .await?;
    if !global.silent {
        render::started(&records, global.color());
        render::done(
            format!("imported {count} process(es) from {}", path.display()),
            global.color(),
        );
    }
    Ok(())
}

/// Run a tool such as `npm` or `pm2`. On Windows these are `.cmd` shims, which
/// CreateProcess cannot start directly, so go through `cmd /c`.
fn tool_command(program: &str, args: &[&str]) -> std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut line = program.to_string();
        for arg in args {
            line.push(' ');
            line.push_str(&ferrite_daemon::proc::shell_quote(arg));
        }
        let mut cmd = std::process::Command::new("cmd");
        cmd.raw_arg(ferrite_daemon::proc::cmd_line(&line));
        cmd
    }
    #[cfg(not(windows))]
    {
        let mut cmd = std::process::Command::new(program);
        cmd.args(args);
        cmd
    }
}

fn run_pm2(args: &[&str]) -> Result<std::process::Output> {
    tool_command("pm2", args)
        .output()
        .context("cannot run `pm2` (is PM2 installed?)")
}

fn pm2_error(output: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let text = stderr.trim();
    if text.is_empty() {
        output.status.to_string()
    } else {
        text.to_string()
    }
}

/// Move a running PM2 install to Ferrite: save the live list, stop PM2, remove
/// its autostart entry, then import and start every app.
pub async fn takeover(only: Vec<String>, global: &Global) -> Result<()> {
    let color = global.color();

    // A live list is required. It also proves PM2 is up before anything stops.
    let live = run_pm2(&["jlist"])?;
    if !live.status.success() {
        bail!(
            "PM2 is not running ({}); use `fe import` to read a saved dump",
            pm2_error(&live)
        );
    }
    let running = serde_json::from_slice::<Value>(&live.stdout)
        .ok()
        .and_then(|value| value.as_array().map(Vec::len))
        .unwrap_or(0);
    if running == 0 {
        bail!("PM2 has no running processes to take over (use `fe import` to read a saved dump)");
    }

    // Persist exactly what is running; a stale dump would import stopped apps.
    let saved = run_pm2(&["save"])?;
    if !saved.status.success() {
        bail!("`pm2 save` failed: {}", pm2_error(&saved));
    }

    // Parse the dump before stopping anything: a bad dump leaves PM2 untouched.
    let dump_path = pm2::default_dump_path();
    let dump = pm2::load_dump(&dump_path)?;
    if dump.apps.is_empty() {
        bail!(
            "no importable processes in {} (PM2 modules are not imported)",
            dump_path.display()
        );
    }
    // Check the selection before `pm2 kill`: a bad name must not stop PM2.
    let only = split_only(&only);
    if !only.is_empty()
        && !dump
            .apps
            .iter()
            .any(|app| only.iter().any(|name| name == &app.options.app_name()))
    {
        bail!("no saved apps matched --only");
    }

    if !global.silent {
        render::note(
            format!(
                "Taking over {running} PM2 {}",
                render::process_word(running)
            ),
            color,
        );
    }

    // PM2's boot entry decides whether Ferrite takes over the boot slot too.
    let init = detect_init();
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_else(|_| "root".to_string());
    let had_autostart = pm2_autostart_configured(init, &user);

    // Free the ports and stop PM2's restarts before Ferrite starts its copies.
    let killed = run_pm2(&["kill"])?;
    if !killed.status.success() {
        bail!("`pm2 kill` failed: {}", pm2_error(&killed));
    }

    import_pm2(Some(dump_path), false, false, false, only.clone(), global)
        .await
        .context("PM2 is stopped; its dump is kept, retry with `fe import`")?;

    // Install Ferrite's boot entry before removing PM2's. A failed or declined
    // install must never leave the machine with no boot entry at all.
    if had_autostart {
        // The unit runs `fe resurrect` at boot, so persist the imported list.
        save(false, global).await?;
        let options = StartupOptions::new(init);
        match install_startup(&options, false) {
            Ok(()) => {
                if !global.silent {
                    render::done(
                        format!(
                            "Ferrite autostart installed ({})",
                            options.unit_path().display()
                        ),
                        color,
                    );
                }
            }
            Err(error) => {
                if !global.silent {
                    render::warn(
                        format!(
                            "could not install Ferrite autostart: {error:#}; run `fe startup` manually (PM2 autostart was kept)"
                        ),
                        color,
                    );
                }
                return Ok(());
            }
        }

        // Detection can miss a custom PM2 service name, so never remove an
        // entry unless a replacement was installed just above.
        let unstartup = run_pm2(&["unstartup"])?;
        if unstartup.status.success() {
            if !global.silent {
                render::done("PM2 removed from autostart", color);
            }
        } else if !global.silent {
            render::warn(
                format!(
                    "PM2 stopped, but its autostart entry is still there ({}); run `pm2 unstartup` manually",
                    pm2_error(&unstartup)
                ),
                color,
            );
        }
    } else if !global.silent {
        render::hint("PM2 had no autostart entry", color);
    }
    Ok(())
}

pub async fn send_signal(signal: String, targets: Vec<String>, global: &Global) -> Result<()> {
    let mut client = connect(global).await?;
    let names = targets.join(", ");
    client.send_signal(&signal, targets).await?;
    if !global.silent {
        render::done(format!("Sent {signal} to {names}."), global.color());
    }
    Ok(())
}

pub async fn send(target: String, message: String, global: &Global) -> Result<()> {
    let mut client = connect(global).await?;
    let name = target.clone();
    client
        .request(Command::Send {
            targets: vec![target],
            message,
        })
        .await?;
    if !global.silent {
        render::done(format!("Message sent to {name}."), global.color());
    }
    Ok(())
}

pub async fn trigger(
    target: String,
    action: String,
    params: Vec<String>,
    global: &Global,
) -> Result<()> {
    let mut client = connect(global).await?;
    let joined = params.join(" ");
    let value: Value = if joined.trim().is_empty() {
        Value::Null
    } else {
        serde_json::from_str(&joined).unwrap_or(Value::String(joined))
    };
    match client
        .request(Command::Trigger {
            targets: vec![target],
            action,
            params: value,
        })
        .await?
    {
        (Reply::Text { text }, _) => {
            if !global.silent {
                println!("{text}");
            }
        }
        (other, _) => println!("{other:?}"),
    }
    Ok(())
}

pub async fn attach(target: String, global: &Global) -> Result<()> {
    let mut client = connect(global).await?;
    let mut ids = Vec::new();
    let mut names = Vec::new();
    if let Ok(id) = target.parse::<i64>() {
        ids.push(id);
    } else {
        names.push(target.clone());
    }
    let mut bus = client
        .subscribe(Subscription::for_targets(ids, names))
        .await?;
    eprintln!("fe: attached to {target} — Ctrl-C detaches");
    let (line_tx, mut line_rx) = tokio::sync::mpsc::channel::<String>(64);
    std::thread::spawn(move || {
        use std::io::BufRead;
        let stdin = std::io::stdin();
        for line in stdin.lock().lines().map_while(std::result::Result::ok) {
            if line_tx.blocking_send(line).is_err() {
                break;
            }
        }
    });
    let mut last_input_error: Option<String> = None;
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                eprintln!("fe: detached");
                return Ok(());
            }
            event = bus.next_event() => match event {
                Some(Event::LogOut { line, .. }) => println!("{line}"),
                Some(Event::LogErr { line, .. }) => eprintln!("{line}"),
                Some(_) => {}
                None => return Ok(()),
            },
            Some(line) = line_rx.recv() => {
                let result = client
                    .request(Command::Broadcast {
                        targets: vec![target.clone()],
                        message: line,
                    })
                    .await;
                match result {
                    Ok(_) => last_input_error = None,
                    Err(e) => {
                        let message = e.to_string();
                        if last_input_error.as_deref() != Some(message.as_str()) {
                            eprintln!("fe: cannot forward input to {target}: {message}");
                            last_input_error = Some(message);
                        }
                    }
                }
            }
        }
    }
}

fn parse_value(input: &str) -> Value {
    match serde_json::from_str::<Value>(input) {
        Ok(value @ (Value::Number(_) | Value::Bool(_) | Value::Array(_) | Value::Object(_))) => {
            value
        }
        _ => Value::String(input.to_string()),
    }
}

async fn mutate_config(global: &Global, mutate: impl FnOnce(&mut GlobalConfig)) -> Result<()> {
    let paths = Paths::new();
    paths.ensure()?;
    let _lock = FileLock::try_acquire(&paths.home().join("config.lock"))?;
    let mut config = GlobalConfig::load(&paths.config_file());
    mutate(&mut config);
    config.save(&paths.config_file())?;
    if let Ok(mut client) = Client::connect_existing().await {
        let _ = client.request(Command::ReloadLogs).await;
    }
    let _ = global;
    Ok(())
}

pub async fn set(key: Option<String>, value: Option<String>, global: &Global) -> Result<()> {
    let Some(key) = key else {
        show_settings(global.color());
        return Ok(());
    };
    let Some(value) = value else {
        bail!("`{key}` needs a value (run `fe set` to see the keys)");
    };
    mutate_config(global, |config| config.set(&key, parse_value(&value))).await?;
    if !global.silent {
        render::done(format!("{key} = {value}"), global.color());
    }
    Ok(())
}

/// List the settings `fe set` accepts, with the value in effect now.
fn show_settings(color: bool) {
    let paths = Paths::new();
    let config = GlobalConfig::load(&paths.config_file());
    let rows: Vec<(&str, String, bool, &str)> = SETTINGS
        .iter()
        .map(|setting| {
            let value = config.lookup(setting.key);
            let is_set = value.is_some();
            (
                setting.key,
                value.unwrap_or_else(|| setting.default.to_string()),
                is_set,
                setting.description,
            )
        })
        .collect();
    render::settings(&rows, color);
}

pub fn get(key: Option<String>) -> Result<()> {
    let Some(key) = key else {
        return conf(None);
    };
    let paths = Paths::new();
    let config = GlobalConfig::load(&paths.config_file());
    match config.get(&key) {
        Some(Value::String(text)) => println!("{text}"),
        Some(value) => println!("{value}"),
        None => bail!("key `{key}` is not set"),
    }
    Ok(())
}

/// PM2 `config <key> [value]`: read a key, or set it when a value is given.
pub async fn config(key: Option<String>, value: Option<String>, global: &Global) -> Result<()> {
    match (key, value) {
        (Some(key), Some(value)) => set(Some(key), Some(value), global).await,
        (Some(key), None) => get(Some(key)),
        (None, _) => conf(None),
    }
}

pub fn conf(key: Option<String>) -> Result<()> {
    let paths = Paths::new();
    let config = GlobalConfig::load(&paths.config_file());
    if let Some(key) = key {
        match config.get(&key) {
            Some(Value::String(text)) => println!("{text}"),
            Some(value) => println!("{value}"),
            None => bail!("key `{key}` is not set"),
        }
        return Ok(());
    }
    println!("{}", serde_json::to_string_pretty(&config.values)?);
    Ok(())
}

pub async fn unset(key: String, global: &Global) -> Result<()> {
    mutate_config(global, |config| {
        config.unset(&key);
    })
    .await?;
    if !global.silent {
        println!("unset {key}");
    }
    Ok(())
}

pub async fn multiset(pairs: Vec<String>, global: &Global) -> Result<()> {
    let mut assignments: Vec<(String, String)> = Vec::new();
    let mut index = 0;
    while index < pairs.len() {
        let item = &pairs[index];
        if let Some((key, value)) = item.split_once('=') {
            assignments.push((key.to_string(), value.to_string()));
            index += 1;
        } else if index + 1 < pairs.len() {
            assignments.push((item.clone(), pairs[index + 1].clone()));
            index += 2;
        } else {
            bail!("`{item}` has no value (expected key value pairs)");
        }
    }
    mutate_config(global, |config| {
        for (key, value) in &assignments {
            config.set(key, parse_value(value));
        }
    })
    .await?;
    if !global.silent {
        for (key, value) in assignments {
            println!("{key} = {value}");
        }
    }
    Ok(())
}

pub async fn env(targets: Vec<String>, global: &Global) -> Result<()> {
    let mut client = connect(global).await?;
    let (tokens, _apps) = expand_targets(&targets)?;
    match client.request(Command::Env { targets: tokens }).await? {
        (Reply::Json { value }, _) => {
            // A single app prints its environment directly; several apps are
            // grouped by name so the output stays unambiguous.
            if let Some(map) = value.as_object() {
                if map.len() == 1 {
                    if let Some(inner) = map.values().next() {
                        println!("{}", serde_json::to_string_pretty(inner)?);
                        return Ok(());
                    }
                }
            }
            println!("{}", serde_json::to_string_pretty(&value)?);
        }
        _ => bail!("unexpected reply from the daemon"),
    }
    Ok(())
}

pub async fn update(global: &Global) -> Result<()> {
    // After `fe upgrade` the daemon still runs the old version. Skip the
    // version check here: this command saves the list and replaces it.
    let mut client = connect_mode(global, false).await?;
    client.save().await?;
    client.kill_daemon().await?;
    client.wait_for_shutdown(Duration::from_secs(20)).await?;
    drop(client);
    let mut client = Client::connect().await?;
    client.resurrect().await?;
    if !global.silent {
        println!("daemon restarted with the saved process list");
    }
    Ok(())
}

pub fn ecosystem(format: Option<String>, force: bool, global: &Global) -> Result<()> {
    let cwd = std::env::current_dir()?;
    let files: Vec<(&str, &str)> = match format.as_deref().unwrap_or("js") {
        "js" | "javascript" => vec![("ecosystem.config.js", ECOSYSTEM_JS)],
        "json" => vec![("ecosystem.config.json", ECOSYSTEM_JSON)],
        other => bail!("unsupported ecosystem format `{other}` (use js or json)"),
    };
    for (name, content) in files {
        let path = cwd.join(name);
        if path.exists() && !force {
            bail!(
                "{} already exists (use --force to overwrite)",
                path.display()
            );
        }
        std::fs::write(&path, content)?;
        if !global.silent {
            render::done(format!("created {}", path.display()), global.color());
        }
    }
    Ok(())
}

pub async fn web(global: &Global) -> Result<()> {
    let paths = Paths::new();
    let config = GlobalConfig::load(&paths.config_file());
    if !config.web_enabled() {
        if !global.silent {
            render::hint(
                "Web UI: disabled (set web:enabled true and run `fe update` to enable it)",
                global.color(),
            );
        }
        return Ok(());
    }
    paths.ensure()?;
    let _client = connect(global).await?;
    if global.silent {
        return Ok(());
    }
    // A daemon that `connect` just started writes the token and the web address
    // after it accepts requests, so wait for both instead of failing on a race.
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut token = None;
    let mut url = None;
    loop {
        if token.is_none() {
            token = ferrite_api::web::read_token(&paths.web_token_file())?;
        }
        if url.is_none() {
            if let Ok(text) = std::fs::read_to_string(paths.web_url_file()) {
                if !text.trim().is_empty() {
                    url = Some(text.trim().to_string());
                }
            }
        }
        if token.is_some() && url.is_some() {
            break;
        }
        if Instant::now() >= deadline {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    match (token, url) {
        (Some(token), Some(url)) => {
            render::note(format!("Web UI: {url}"), global.color());
            render::hint(&format!("Token:  {token}"), global.color());
            render::hint(
                "The daemon serves the dashboard automatically; paste the token into its Token panel.",
                global.color(),
            );
        }
        (token, _) => {
            let reason = match &token {
                Some(_) => "the daemon did not open the web UI".to_string(),
                None => format!(
                    "the daemon wrote no web token at {}",
                    paths.web_token_file().display()
                ),
            };
            render::note(
                format!(
                    "Web UI: not listening ({reason}; check web:port and {})",
                    paths.daemon_log().display()
                ),
                global.color(),
            );
            if let Some(token) = token {
                render::hint(&format!("Token:  {token}"), global.color());
            }
        }
    }
    Ok(())
}

/// `fe web:rotate`: replace the token and print the new one. The daemon ends
/// every open dashboard session when the token changes.
pub async fn web_rotate(global: &Global) -> Result<()> {
    let mut client = connect(global).await?;
    let (reply, _) = client.request(Command::RotateWebToken).await?;
    let token = match reply {
        Reply::Text { text } => text,
        _ => bail!("the daemon did not return a new token"),
    };
    if global.silent {
        return Ok(());
    }
    render::done(
        "rotated the web token; every dashboard session is signed out",
        global.color(),
    );
    if let Ok(url) = std::fs::read_to_string(Paths::new().web_url_file()) {
        if !url.trim().is_empty() {
            render::note(format!("Web UI: {}", url.trim()), global.color());
        }
    }
    render::hint(&format!("Token:  {token}"), global.color());
    render::hint(
        "Open the dashboard again and paste this token; the old tabs stay signed out.",
        global.color(),
    );
    Ok(())
}

pub async fn serve(
    path: Option<String>,
    port: Option<u16>,
    spa: bool,
    name: Option<String>,
    user: Option<String>,
    pass: Option<String>,
    global: &Global,
) -> Result<()> {
    let path = path.unwrap_or_else(|| ".".to_string());
    let root = std::fs::canonicalize(&path).map_err(|e| anyhow!("cannot serve `{path}`: {e}"))?;
    if !root.is_dir() {
        bail!("{} is not a directory", root.display());
    }
    if user.is_some() != pass.is_some() {
        bail!("--basic-auth-username and --basic-auth-password must be used together");
    }
    let port = port.unwrap_or(8080);
    let exe = std::env::current_exe().context("cannot resolve the fe binary")?;
    let name = name.unwrap_or_else(|| {
        format!(
            "serve-{}",
            root.file_name().and_then(|n| n.to_str()).unwrap_or("root")
        )
    });
    let mut opts = StartOptions::new(exe.to_string_lossy().to_string());
    opts.name = Some(name);
    opts.interpreter = Some("none".to_string());
    opts.args = vec![
        "__serve".to_string(),
        root.to_string_lossy().to_string(),
        "--port".to_string(),
        port.to_string(),
    ];
    if spa {
        opts.args.push("--spa".to_string());
    }
    if let (Some(user), Some(pass)) = (user, pass) {
        opts.args.push("--user".to_string());
        opts.args.push(user);
        opts.args.push("--pass".to_string());
        opts.args.push(pass);
    }
    opts.normalize();
    let mut client = connect(global).await?;
    let records = client.start(vec![opts], None, Vec::new(), false).await?;
    if !global.silent {
        render::started(&records, global.color());
        render::hint(
            &format!("serving {} at http://127.0.0.1:{port}", root.display()),
            global.color(),
        );
    }
    Ok(())
}

pub fn deploy(
    file: Option<String>,
    env_name: Option<String>,
    args: Vec<String>,
    force: bool,
) -> Result<()> {
    let file = match file {
        Some(file) => PathBuf::from(file),
        None => {
            let cwd = std::env::current_dir()?;
            Ecosystem::find_in_dir(&cwd)
                .ok_or_else(|| anyhow!("no ecosystem file found in {}", cwd.display()))?
        }
    };
    let env_name = env_name
        .ok_or_else(|| anyhow!("usage: fe deploy <ecosystem file> <environment> [command]"))?;
    ferrite_deploy::run(&file, &env_name, &args, force)
}

pub async fn install(specs: Vec<String>, name: Option<String>, global: &Global) -> Result<()> {
    if specs.is_empty() {
        bail!("usage: fe install <npm-package | git-url | local-path | builtin>");
    }
    let spec = specs.join(" ");
    match spec.as_str() {
        "ferrite-logrotate" | "fe-logrotate" => {
            mutate_config(global, |config| {
                config.set("ferrite-logrotate:enabled", Value::String("true".into()));
                config.set("ferrite-logrotate:max_size", Value::String("10M".into()));
                config.set("ferrite-logrotate:retain", Value::from(30));
                config.set("ferrite-logrotate:workerInterval", Value::from(30));
            })
            .await?;
            if !global.silent {
                render::done(
                    "log rotation enabled (max_size=10M, retain=30)",
                    global.color(),
                );
                render::hint(
                    "configure with: fe set ferrite-logrotate:<max_size|retain|compress|dateFormat> <value>",
                    global.color(),
                );
            }
            return Ok(());
        }
        "ferrite-auto-pull" => {
            bail!("ferrite-auto-pull is not implemented natively; use `fe start ... --watch` or a cron job running `fe reload <app>`")
        }
        _ => {}
    }
    install_module(&spec, name, global).await
}

async fn install_module(spec: &str, name: Option<String>, global: &Global) -> Result<()> {
    let paths = Paths::new();
    paths.ensure()?;
    let work = paths.modules_dir().join(util::sanitize_name(spec));
    std::fs::create_dir_all(&work)?;
    let local = Path::new(spec);

    let (package_name, script, cwd) = if local.exists() {
        let dest = work.join("module");
        if dest.exists() {
            std::fs::remove_dir_all(&dest)?;
        }
        copy_dir(local, &dest)?;
        let (name, script) = read_package(&dest)?;
        (name, script, dest)
    } else {
        let package_json = work.join("package.json");
        if !package_json.exists() {
            std::fs::write(&package_json, MODULE_PACKAGE_JSON)?;
        }
        let status = tool_command("npm", &["install", "--no-audit", "--no-fund", spec])
            .current_dir(&work)
            .status()
            .context("npm is required to install modules")?;
        if !status.success() {
            bail!("npm install failed for `{spec}`");
        }
        let manifest: Value = serde_json::from_str(&std::fs::read_to_string(&package_json)?)?;
        let dependency = manifest
            .get("dependencies")
            .and_then(|d| d.as_object())
            .and_then(|d| d.keys().next_back().cloned())
            .ok_or_else(|| anyhow!("npm did not record a dependency for `{spec}`"))?;
        let dep_dir = work.join("node_modules").join(&dependency);
        let (name, script) = read_package(&dep_dir)?;
        (name, script, dep_dir)
    };

    let app_name = name.unwrap_or(package_name);
    let mut opts = StartOptions::new(script.to_string_lossy().to_string());
    opts.name = Some(app_name.clone());
    opts.cwd = Some(cwd.to_string_lossy().to_string());
    opts.module = true;
    opts.normalize();
    let mut client = connect(global).await?;
    client.start(vec![opts], None, Vec::new(), false).await?;
    if !global.silent {
        render::done(
            format!("installed module `{app_name}` (hidden from `fe list` unless --modules)"),
            global.color(),
        );
    }
    Ok(())
}

fn read_package(dir: &Path) -> Result<(String, PathBuf)> {
    let manifest_path = dir.join("package.json");
    let manifest: Value = serde_json::from_str(
        &std::fs::read_to_string(&manifest_path)
            .with_context(|| format!("cannot read {}", manifest_path.display()))?,
    )?;
    let name = manifest
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .or_else(|| dir.file_name().and_then(|n| n.to_str()).map(str::to_string))
        .unwrap_or_else(|| "module".to_string());
    let main = manifest
        .get("main")
        .and_then(|v| v.as_str())
        .unwrap_or("index.js");
    let mut script = dir.join(main);
    if !script.exists() {
        script = dir.join("index.js");
    }
    if !script.exists() {
        bail!(
            "module `{name}` has no entry point (looked for {})",
            script.display()
        );
    }
    Ok((name, script))
}

fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            let name = entry.file_name();
            if name == "node_modules" || name == ".git" {
                continue;
            }
            copy_dir(&entry.path(), &target)?;
        } else if file_type.is_file() {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

pub async fn uninstall(
    name: Option<String>,
    self_uninstall: bool,
    purge: bool,
    global: &Global,
) -> Result<()> {
    if self_uninstall {
        if name.is_some() {
            bail!("--self cannot be combined with a module name");
        }
        return crate::self_uninstall::run(purge, global).await;
    }
    if purge {
        bail!("--purge requires --self");
    }
    let name = name
        .ok_or_else(|| anyhow!("usage: fe uninstall <module> | fe uninstall --self [--purge]"))?;
    if name == "ferrite-logrotate" || name == "fe-logrotate" {
        mutate_config(global, |config| {
            for key in [
                "max_size",
                "retain",
                "workerInterval",
                "compress",
                "dateFormat",
                "rotateInterval",
            ] {
                config.unset(&format!("ferrite-logrotate:{key}"));
            }
            config.set("ferrite-logrotate:enabled", Value::String("false".into()));
        })
        .await?;
        if !global.silent {
            render::done("log rotation disabled", global.color());
        }
        return Ok(());
    }
    let mut client = connect(global).await?;
    // `fe install` names the work directory after the spec (`./watchdog` gives
    // `modules/.-watchdog`), so read the cwd of the module before it stops.
    let modules = Paths::new().modules_dir();
    let work = client
        .describe(vec![name.clone()])
        .await
        .ok()
        .and_then(|records| records.into_iter().next())
        .and_then(|record| module_work_dir(&modules, Path::new(&record.cwd)));
    client.delete(vec![name.clone()], false, false).await?;
    let mut dirs = vec![modules.join(util::sanitize_name(&name))];
    dirs.extend(work);
    for dir in dirs {
        if dir.exists() {
            std::fs::remove_dir_all(&dir)?;
        }
    }
    if !global.silent {
        render::done(format!("uninstalled `{name}`"), global.color());
    }
    Ok(())
}

/// The work directory of a module, taken from the cwd of its process. It is one
/// level under the modules directory; the daemon is not asked for its name.
fn module_work_dir(modules: &Path, cwd: &Path) -> Option<PathBuf> {
    let modules = modules.canonicalize().ok()?;
    let cwd = cwd.canonicalize().ok()?;
    let rest = cwd.strip_prefix(&modules).ok()?;
    let first = rest.components().next()?;
    Some(modules.join(first))
}

/// `fe module`: list or change the modules that one app owns.
pub async fn module(
    target: String,
    action: Option<crate::ModuleCommand>,
    global: &Global,
) -> Result<()> {
    use crate::ModuleCommand;

    let mut client = connect(global).await?;
    let record = client
        .describe(vec![target.clone()])
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| anyhow!("no process matches `{target}`"))?;
    if record.module {
        bail!("`{}` is a module; a module belongs to an app", record.name);
    }
    let app = record.name.clone();

    let Some(action) = action else {
        if !global.silent {
            render::modules(&record, global.color());
        }
        return Ok(());
    };

    let warnings = match action {
        ModuleCommand::Enable { name } => {
            let (_, warnings) = client
                .request(Command::SetModule {
                    target: app.clone(),
                    module: name,
                    enabled: true,
                })
                .await?;
            warnings
        }
        ModuleCommand::Disable { name } => {
            let (_, warnings) = client
                .request(Command::SetModule {
                    target: app.clone(),
                    module: name,
                    enabled: false,
                })
                .await?;
            warnings
        }
        ModuleCommand::Remove { name } => {
            let next: Vec<ProcessModule> = record
                .modules
                .iter()
                .map(module_entry)
                .filter(|module| module.name != name)
                .collect();
            if next.len() == record.modules.len() {
                bail!("`{app}` has no module `{name}`");
            }
            let (_, warnings) = client
                .request(Command::SetModules {
                    target: app.clone(),
                    modules: next,
                })
                .await?;
            warnings
        }
        ModuleCommand::Add {
            name,
            script,
            env,
            arg,
            disabled,
        } => {
            let name = name.trim().to_string();
            let script = script.trim().to_string();
            if name.is_empty() {
                bail!("a module needs a name");
            }
            if script.is_empty() {
                bail!("a module needs a script");
            }
            let env = module_env(&env)?;
            let mut next: Vec<ProcessModule> = record.modules.iter().map(module_entry).collect();
            match next.iter_mut().find(|module| module.name == name) {
                Some(existing) => {
                    existing.script = script;
                    existing.args = arg;
                    existing.env = env;
                    if disabled {
                        existing.enabled = false;
                    }
                }
                None => next.push(ProcessModule {
                    name,
                    script,
                    args: arg,
                    env,
                    enabled: !disabled,
                }),
            }
            let (_, warnings) = client
                .request(Command::SetModules {
                    target: app.clone(),
                    modules: next,
                })
                .await?;
            warnings
        }
    };

    for warning in warnings {
        render::warn(warning, global.color());
    }
    if !global.silent {
        if let Some(updated) = client.describe(vec![app]).await?.into_iter().next() {
            render::modules(&updated, global.color());
        }
    }
    Ok(())
}

fn module_entry(record: &ferrite_proto::record::ModuleRecord) -> ProcessModule {
    ProcessModule {
        name: record.name.clone(),
        script: record.script.clone(),
        args: record.args.clone(),
        env: record.env.clone(),
        enabled: record.enabled,
    }
}

fn module_env(pairs: &[String]) -> Result<BTreeMap<String, String>> {
    let mut env = BTreeMap::new();
    for pair in pairs {
        let (key, value) = pair
            .split_once('=')
            .ok_or_else(|| anyhow!("`{pair}` is not KEY=VALUE"))?;
        let key = key.trim();
        if key.is_empty() {
            bail!("`{pair}` has an empty key");
        }
        env.insert(key.to_string(), value.to_string());
    }
    Ok(env)
}

/// PM2 `module:update`: npm update the module's package, then restart it.
pub async fn module_update(name: String, global: &Global) -> Result<()> {
    let mut client = connect(global).await?;
    let record = client
        .describe(vec![name.clone()])
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| anyhow!("no module named `{name}`"))?;
    if !record.module {
        bail!("`{name}` is not a module");
    }
    let cwd = PathBuf::from(&record.cwd);
    let work = cwd
        .ancestors()
        .find(|path| path.file_name().and_then(|n| n.to_str()) == Some("node_modules"))
        .and_then(|path| path.parent())
        .map(Path::to_path_buf)
        .ok_or_else(|| anyhow!("cannot find the npm folder of module `{name}`"))?;
    let modules = Paths::new().modules_dir();
    if !work.starts_with(&modules) {
        bail!(
            "module `{name}` was not installed with npm; install it again with `fe install <spec>`"
        );
    }
    let manifest: Value =
        serde_json::from_str(&std::fs::read_to_string(work.join("package.json"))?)?;
    let deps: Vec<String> = manifest
        .get("dependencies")
        .and_then(|deps| deps.as_object())
        .map(|deps| deps.keys().cloned().collect())
        .unwrap_or_default();
    if deps.is_empty() {
        bail!("module `{name}` has no npm dependency to update");
    }
    let mut cmd = tool_command("npm", &["update", "--no-audit", "--no-fund"]);
    cmd.args(&deps).current_dir(&work);
    let status = cmd.status().context("npm is required to update modules")?;
    if !status.success() {
        bail!("npm update failed for `{name}`");
    }
    client.restart(vec![name.clone()]).await?;
    if !global.silent {
        render::done(format!("updated module `{name}`"), global.color());
    }
    Ok(())
}

pub fn module_generate(name: String, color: bool) -> Result<()> {
    let dir = std::env::current_dir()?.join(&name);
    if dir.exists() {
        bail!("{} already exists", dir.display());
    }
    std::fs::create_dir_all(&dir)?;
    let manifest = format!(
        "{{\n  \"name\": \"{}\",\n  \"version\": \"0.1.0\",\n  \"private\": true,\n  \"main\": \"index.js\"\n}}\n",
        name
    );
    std::fs::write(dir.join("package.json"), manifest)?;
    std::fs::write(dir.join("index.js"), MODULE_INDEX_JS)?;
    render::done(format!("created {}", dir.display()), color);
    render::hint(&format!("run it with: fe install ./{name}"), color);
    Ok(())
}

/// Update the installed binaries from the repository with the install script.
pub fn upgrade(args: UpgradeArgs, global: &Global) -> Result<()> {
    let color = global.color();
    let current = render::build_version();
    let git_ref = args.git_ref.as_deref();
    let source = match git_ref {
        Some(git_ref) => format!("https://github.com/{}/tree/{git_ref}", args.repo),
        None => format!("https://github.com/{}/releases/latest", args.repo),
    };
    if args.check {
        println!("fe {current}");
        println!("source: {source}");
        return Ok(());
    }
    if cfg!(windows) {
        bail!(
            "fe upgrade uses the Unix installer. On Windows run:\n  irm https://raw.githubusercontent.com/{}/refs/heads/main/install.ps1 | iex",
            args.repo
        );
    }
    // main is the development branch; every other upgrade installs a tag.
    let dev = git_ref == Some("main");
    let target = if dev {
        "main".to_string()
    } else {
        match git_ref {
            Some(tag) => tag.to_string(),
            None => latest_release_tag(&args.repo)?,
        }
    };
    if dev {
        render::warn(
            "main is the development branch; this installs a development build that may be unstable",
            color,
        );
    } else {
        match compare_versions(&target, env!("CARGO_PKG_VERSION")) {
            Some(std::cmp::Ordering::Greater) => {}
            Some(std::cmp::Ordering::Equal) if git_ref.is_none() => {
                render::note(format!("fe {current} is already the latest version"), color);
                return Ok(());
            }
            Some(std::cmp::Ordering::Equal) => {
                render::note(format!("fe {current} is already at tag {target}"), color);
                return Ok(());
            }
            Some(std::cmp::Ordering::Less) => {
                render::note(
                    format!("fe {current} is newer than tag {target}; nothing to do"),
                    color,
                );
                return Ok(());
            }
            None => {}
        }
    }
    let prefix = match args.prefix.clone() {
        Some(prefix) => prefix,
        None => installed_prefix()?,
    };
    // The script comes from main so that it knows --tag and --main.
    let url = format!(
        "https://raw.githubusercontent.com/{}/refs/heads/main/install.sh",
        args.repo
    );
    let ref_args = if dev {
        " --main".to_string()
    } else {
        format!(" --tag {target}")
    };
    if args.dry_run {
        println!("would download: {url}");
        println!(
            "would run: sh install.sh{ref_args} --yes --prefix {} --no-path",
            prefix.display()
        );
        return Ok(());
    }
    let script = std::env::temp_dir().join(format!("ferrite-upgrade-{}.sh", std::process::id()));
    let result = (|| -> Result<()> {
        download_script(&url, &script)?;
        if !global.silent {
            let from = if dev {
                "main".to_string()
            } else {
                format!("tag {target}")
            };
            render::done(format!("updating {} from {from}", prefix.display()), color);
        }
        let mut command = std::process::Command::new("sh");
        command.arg(&script);
        if dev {
            command.arg("--main");
        } else {
            command.arg("--tag").arg(&target);
        }
        let status = command
            .arg("--yes")
            .arg("--prefix")
            .arg(&prefix)
            .arg("--no-path")
            .status()
            .context("sh is required to run the installer")?;
        if !status.success() {
            bail!("the installer failed");
        }
        Ok(())
    })();
    let _ = std::fs::remove_file(&script);
    result?;

    let installed = prefix.join("bin").join("fe");
    if let Ok(output) = std::process::Command::new(&installed)
        .arg("--version")
        .output()
    {
        if output.status.success() {
            let version = String::from_utf8_lossy(&output.stdout).trim().to_string();
            render::done(version, color);
        }
    }
    if !global.silent {
        render::warn(
            "A running daemon keeps the old build until it restarts.",
            color,
        );
    }
    Ok(())
}

/// The prefix of the running binary, when it sits in a `bin` directory.
fn installed_prefix() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("cannot find the fe binary")?;
    let exe = exe.canonicalize().unwrap_or(exe);
    let bin = exe.parent().context("cannot find the fe directory")?;
    if bin.file_name().and_then(|name| name.to_str()) != Some("bin") {
        bail!("fe is not installed in a bin directory; pass --prefix");
    }
    bin.parent()
        .map(Path::to_path_buf)
        .context("cannot find the install prefix; pass --prefix")
}

/// The tag name of the latest GitHub release of REPO, for example `0.4.0`.
fn latest_release_tag(repo: &str) -> Result<String> {
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let body = fetch_text(&url).with_context(|| {
        format!("cannot read the latest release tag of {repo}; pass --ref TAG or --ref main")
    })?;
    let json: serde_json::Value =
        serde_json::from_str(&body).context("the GitHub API reply is not JSON")?;
    let tag = json
        .get("tag_name")
        .and_then(|tag| tag.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if tag.is_empty() {
        bail!("the latest release of {repo} has no tag name");
    }
    Ok(tag)
}

/// Read a URL with curl or wget and return the body.
fn fetch_text(url: &str) -> Result<String> {
    for tool in ["curl", "wget"] {
        let mut command = std::process::Command::new(tool);
        if tool == "curl" {
            command.args(["--proto", "=https", "--tlsv1.2", "-fsSL", url]);
        } else {
            command.args(["-qO", "-", url]);
        }
        if let Ok(output) = command.output() {
            if output.status.success() {
                return Ok(String::from_utf8_lossy(&output.stdout).to_string());
            }
        }
    }
    bail!("curl or wget is required to reach GitHub")
}

/// Compare dotted versions like `0.4.0` and `v0.4.0`. A suffix after `-` or `+`
/// is ignored. None when either side is not a number list.
fn compare_versions(a: &str, b: &str) -> Option<std::cmp::Ordering> {
    let parse = |version: &str| -> Option<Vec<u64>> {
        let version = version.trim().trim_start_matches('v');
        let core = version.split(['-', '+']).next().unwrap_or(version);
        let parts = core
            .split('.')
            .map(|part| part.parse::<u64>().ok())
            .collect::<Option<Vec<_>>>()?;
        if parts.is_empty() {
            None
        } else {
            Some(parts)
        }
    };
    let a = parse(a)?;
    let b = parse(b)?;
    let len = a.len().max(b.len());
    for index in 0..len {
        let left = a.get(index).copied().unwrap_or(0);
        let right = b.get(index).copied().unwrap_or(0);
        if left != right {
            return Some(left.cmp(&right));
        }
    }
    Some(std::cmp::Ordering::Equal)
}

/// Fetch the installer with curl or wget.
fn download_script(url: &str, path: &Path) -> Result<()> {
    for tool in ["curl", "wget"] {
        let mut command = std::process::Command::new(tool);
        if tool == "curl" {
            command
                .args(["--proto", "=https", "--tlsv1.2", "-fsSL", url, "-o"])
                .arg(path);
        } else {
            command.arg("-qO").arg(path).arg(url);
        }
        if let Ok(status) = command.status() {
            if status.success() && path.is_file() {
                return Ok(());
            }
        }
        let _ = std::fs::remove_file(path);
    }
    bail!("curl or wget is required to download the installer")
}

pub fn npm_command(subcommand: &str) -> Result<()> {
    let status = tool_command("npm", &[subcommand])
        .status()
        .context("npm is required for this command")?;
    if !status.success() {
        bail!("npm {subcommand} failed");
    }
    Ok(())
}

pub fn startup(
    system: Option<String>,
    user: Option<String>,
    home: Option<String>,
    service_name: Option<String>,
    print: bool,
    boot: bool,
) -> Result<()> {
    let system = match system {
        Some(name) => name.parse::<InitSystem>()?,
        None => detect_init(),
    };
    if boot && system != InitSystem::Windows {
        bail!("--boot is for the Windows task only");
    }
    let mut options = StartupOptions::new(system);
    options.boot = boot;
    if let Some(user) = user {
        options.user = user;
    }
    if let Some(home) = home {
        options.home = PathBuf::from(home);
    }
    if let Some(name) = service_name {
        options.service_name = name;
    }
    let unit = options.generate();
    if print {
        println!("{unit}");
        println!("# detected init system: {system}");
        println!("# install with:");
        println!("#   {}", options.install_command());
        let note = options.privilege_note();
        if !note.is_empty() {
            println!("# note: {note}");
        }
        return Ok(());
    }
    // Enable the unit for the next boot and leave a running daemon alone, so
    // the service cannot start a second one now.
    if let Err(error) = install_startup(&options, false) {
        println!("{unit}");
        println!("# could not install the service: {error}");
        println!("# run `fe startup` as root, or install it by hand with:");
        let command = options.install_command();
        println!(
            "#   {}",
            if is_root() {
                without_sudo(&command)
            } else {
                command
            }
        );
        return Err(error);
    }
    println!("installed {}", options.unit_path().display());
    println!("# the daemon starts at the next boot");
    Ok(())
}

/// Write the unit and enable it. With `start` false the unit is only enabled
/// for the next boot, so a running daemon is not duplicated. The commands need
/// root, so `sudo` prompts in the user's terminal; callers must treat a failure
/// as non-fatal when the processes are already running.
fn install_startup(options: &StartupOptions, start: bool) -> Result<()> {
    if options.system == InitSystem::Windows {
        // The task file needs no root write; only schtasks may ask for admin.
        let unit_path = options.unit_path();
        if let Some(parent) = unit_path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("cannot create {}", parent.display()))?;
        }
        std::fs::write(&unit_path, options.unit_bytes())
            .with_context(|| format!("cannot write {}", unit_path.display()))?;
        let command = if start {
            options.install_command()
        } else {
            match options.enable_command() {
                Some(command) => command,
                None => return Ok(()),
            }
        };
        return run_shell(&command);
    }
    let unit = options.generate();
    let unit_path = options.unit_path();
    if is_root() {
        // Root writes the file itself: `sudo` is not always installed, and on a
        // slim server `install` may be missing too.
        if let Some(parent) = unit_path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("cannot create {}", parent.display()))?;
        }
        std::fs::write(&unit_path, &unit)
            .with_context(|| format!("cannot write {}", unit_path.display()))?;
    } else {
        let temp = std::env::temp_dir().join(format!("fe-unit-{}", std::process::id()));
        std::fs::write(&temp, &unit)?;
        let copy = format!("install -m 644 {} {}", temp.display(), unit_path.display());
        let copy_status = std::process::Command::new("sudo")
            .arg("sh")
            .arg("-c")
            .arg(&copy)
            .status()
            .context("cannot run `sudo` (install it, or run `fe startup` as root)")?;
        let _ = std::fs::remove_file(&temp);
        if !copy_status.success() {
            bail!(
                "failed to install {} (root privileges are required)",
                unit_path.display()
            );
        }
    }
    let enable = if start {
        Some(options.install_command())
    } else {
        options.enable_command()
    };
    if let Some(enable) = enable {
        run_shell(&privileged(&enable))?;
    }
    Ok(())
}

/// True when the process already has the rights that `sudo` would give it.
fn is_root() -> bool {
    #[cfg(unix)]
    {
        // SAFETY: `geteuid` has no preconditions and no side effects.
        unsafe { libc::geteuid() == 0 }
    }
    #[cfg(not(unix))]
    {
        false
    }
}

/// A service command without the `sudo` prefix, for a caller that is root.
fn without_sudo(command: &str) -> String {
    command.replace("sudo ", "")
}

/// Service commands need root; a root caller must not look for `sudo`, which a
/// slim server may not have.
fn privileged(command: &str) -> String {
    if is_root() {
        without_sudo(command)
    } else {
        command.to_string()
    }
}

/// Run a service command through the platform shell. Windows needs `raw_arg`:
/// `cmd /C` parses its own quoting, so a quoted argument turns `"` into `\\"`.
fn run_shell(command: &str) -> Result<()> {
    #[cfg(windows)]
    let status = {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("cmd")
            .raw_arg(ferrite_daemon::proc::cmd_line(command))
            .status()
    };
    #[cfg(not(windows))]
    let status = std::process::Command::new("sh")
        .arg("-c")
        .arg(command)
        .status();
    let status = status.with_context(|| format!("cannot run: {command}"))?;
    if !status.success() {
        bail!("command failed: {command}");
    }
    Ok(())
}

pub fn unstartup(
    system: Option<String>,
    service_name: Option<String>,
    install: bool,
) -> Result<()> {
    let system = match system {
        Some(name) => name.parse::<InitSystem>()?,
        None => detect_init(),
    };
    let mut options = StartupOptions::new(system);
    if let Some(name) = service_name {
        options.service_name = name;
    }
    let command = options.uninstall_command();
    println!("# remove with:\n#   {command}");
    if install {
        run_shell(&privileged(&command))?;
        if options.system == InitSystem::Windows {
            let _ = std::fs::remove_file(options.unit_path());
        }
        println!("removed");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_root_installer_drops_sudo() {
        assert_eq!(
            without_sudo("sudo systemctl daemon-reload && sudo systemctl enable ferrite"),
            "systemctl daemon-reload && systemctl enable ferrite"
        );
        assert_eq!(
            without_sudo("schtasks /Create /TN ferrite"),
            "schtasks /Create /TN ferrite"
        );
    }

    #[test]
    fn module_work_dir_comes_from_the_cwd() {
        let home = std::env::temp_dir().join(format!("fe-uninstall-{}", std::process::id()));
        let modules = home.join("modules");
        let work = modules.join(".-watchdog").join("module");
        std::fs::create_dir_all(&work).unwrap();
        let root = modules.canonicalize().unwrap();
        assert_eq!(
            module_work_dir(&modules, &work),
            Some(root.join(".-watchdog"))
        );
        assert_eq!(module_work_dir(&modules, &modules), None);
        assert_eq!(module_work_dir(&modules, &home), None);
        std::fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn host_ports_are_read_from_container_specs() {
        assert_eq!(host_port("8080:80"), Some(8080));
        assert_eq!(host_port("127.0.0.1:8080:80"), Some(8080));
        assert_eq!(host_port("[::1]:8080:80"), Some(8080));
        assert_eq!(host_port("80"), None);
    }
}
