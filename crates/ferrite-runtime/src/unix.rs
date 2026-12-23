//! `fe-runtime`: PM2-runtime equivalent for containers.
//!
//! Starts apps, streams their logs to stdout/stderr, forwards SIGTERM/SIGINT,
//! reaps orphans when running as PID 1, and exits 0 once every app is gone.

use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use anyhow::{Result, anyhow};
use clap::Parser;
use ferrite_api::{Client, Event, Subscription};
use ferrite_proto::config::StartOptions;
use ferrite_proto::ecosystem::Ecosystem;

#[derive(Parser, Debug)]
#[command(
    name = "fe-runtime",
    version,
    about = "Ferrite runtime — foreground process manager for containers"
)]
struct Args {
    /// Ecosystem file(s) or script(s) to run.
    #[arg(value_name = "TARGET")]
    targets: Vec<String>,
    /// Emit JSON log lines.
    #[arg(long)]
    json: bool,
    /// Log format: text (default) or json.
    #[arg(long)]
    format: Option<String>,
    /// Print only the raw log line.
    #[arg(long)]
    raw: bool,
    /// Select an `env_<name>` block.
    #[arg(long)]
    env: Option<String>,
    /// Deprecated: the daemon always serves the web UI.
    #[arg(long)]
    web: bool,
    /// Exit as soon as every managed app has stopped.
    #[arg(long)]
    auto_exit: bool,
    /// Only start the named apps from an ecosystem file.
    #[arg(long)]
    only: Option<String>,
    /// Deprecated: configure `web:port` instead.
    #[arg(long, default_value_t = 9615)]
    port: u16,
}

fn load_apps(targets: &[String], only: &[String], env: Option<&str>) -> Result<Vec<StartOptions>> {
    if targets.is_empty() {
        let cwd = std::env::current_dir()?;
        let Some(path) = Ecosystem::find_in_dir(&cwd) else {
            return Err(anyhow!(
                "no script or ecosystem file given and none found in {}",
                cwd.display()
            ));
        };
        let eco = Ecosystem::load(&path)?;
        return Ok(select(eco.apps, only));
    }
    let mut apps = Vec::new();
    for target in targets {
        let path = Path::new(target);
        if path.is_file() && (Ecosystem::is_ecosystem_path(path) || is_data_config(path)) {
            let eco = Ecosystem::load(path)?;
            apps.extend(select(eco.apps, only));
        } else {
            let mut opts = StartOptions::new(target.clone());
            opts.normalize();
            if let Some(env) = env {
                for (k, v) in opts.env_block(env) {
                    opts.env.insert(k, v);
                }
            }
            apps.push(opts);
        }
    }
    if apps.is_empty() {
        return Err(anyhow!("nothing to start"));
    }
    Ok(apps)
}

fn select(apps: Vec<StartOptions>, only: &[String]) -> Vec<StartOptions> {
    if only.is_empty() {
        apps
    } else {
        apps.into_iter()
            .filter(|a| only.iter().any(|o| *o == a.app_name()))
            .collect()
    }
}

fn is_data_config(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()).unwrap_or(""),
        "json" | "yaml" | "yml" | "toml" | "js" | "cjs" | "mjs"
    )
}

fn print_line(args: &Args, name: &str, line: &str, is_err: bool) {
    if args.json || args.format.as_deref() == Some("json") {
        let payload = serde_json::json!({
            "name": name,
            "type": if is_err { "err" } else { "out" },
            "line": line,
        });
        println!("{payload}");
    } else if args.raw {
        if is_err {
            eprintln!("{line}");
        } else {
            println!("{line}");
        }
    } else if is_err {
        eprintln!("{name} | {line}");
    } else {
        println!("{name} | {line}");
    }
}

async fn shutdown(client: &mut Client) {
    if let Err(error) = client.send_signal("SIGTERM", vec!["all".into()]).await {
        eprintln!("fe-runtime: {error}");
    }
    let _ = client.kill_daemon().await;
}

pub(crate) async fn main() -> ExitCode {
    let args = Args::parse();
    match run(args).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("fe-runtime: {error:#}");
            ExitCode::FAILURE
        }
    }
}

async fn run(args: Args) -> Result<()> {
    // As PID 1, reap reparented orphans so the container does not accumulate
    // zombies. Only done for real PID 1 to avoid stealing exits elsewhere.
    if unsafe { libc::getpid() } == 1 {
        std::thread::spawn(|| {
            loop {
                let mut status = 0;
                let pid = unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) };
                if pid <= 0 {
                    std::thread::sleep(Duration::from_millis(500));
                }
            }
        });
    }

    let only: Vec<String> = args
        .only
        .as_deref()
        .map(|s| s.split(',').map(|x| x.trim().to_string()).collect())
        .unwrap_or_default();
    let apps = load_apps(&args.targets, &only, args.env.as_deref())?;
    let names: Vec<String> = apps.iter().map(|a| a.app_name()).collect();

    let mut client = Client::connect().await?;
    let started = client
        .start(apps, args.env.clone(), Vec::new(), false)
        .await?;
    println!(
        "fe-runtime: managing {} app(s): {}",
        started.len(),
        names.join(", ")
    );

    if args.web {
        eprintln!(
            "fe-runtime: the daemon always serves the web UI; --web/--port {} is no longer needed (set `web:port` before starting the daemon)",
            args.port
        );
    }

    let mut bus = client.subscribe(Subscription::default()).await?;
    let mut sigterm = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    let mut sigint = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())?;

    let mut ever_started = true;
    loop {
        tokio::select! {
            _ = sigterm.recv() => {
                println!("fe-runtime: SIGTERM received, stopping apps");
                shutdown(&mut client).await;
                return Ok(());
            }
            _ = sigint.recv() => {
                println!("fe-runtime: SIGINT received, stopping apps");
                shutdown(&mut client).await;
                return Ok(());
            }
            event = bus.next_event() => {
                match event {
                    Some(Event::LogOut { name, line, .. }) => print_line(&args, &name, &line, false),
                    Some(Event::LogErr { name, line, .. }) => print_line(&args, &name, &line, true),
                    Some(Event::Process { name, event, .. }) => {
                        if args.json || args.format.as_deref() == Some("json") {
                            println!("{}", serde_json::json!({"name": name, "type": "event", "event": event}));
                        } else {
                            println!("{name} | [ferrite] {event}");
                        }
                    }
                    Some(_) => {}
                    None => {
                        if args.auto_exit {
                            return Ok(());
                        }
                        bus = client.subscribe(Subscription::default()).await?;
                    }
                }
            }
            _ = tokio::time::sleep(Duration::from_secs(1)) => {
                let records = client.list().await?;
                let running = records.iter().any(|r| r.status.is_running());
                if !running && ever_started {
                    if args.auto_exit {
                        println!("fe-runtime: all apps stopped, exiting");
                        let _ = client.kill_daemon().await;
                        return Ok(());
                    }
                    // Without --auto-exit a container runtime normally stays
                    // up; report and keep watching for restarts.
                    ever_started = records.iter().any(|r| r.status != ferrite_proto::ProcStatus::Stopped);
                }
            }
        }
    }
}
