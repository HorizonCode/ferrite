//! `fe ports` — show the ports each app publishes or binds.
//!
//! The list comes from the app definition: published ports of a container app,
//! and environment variables that look like a port (`PORT`, `*_PORT`) for a
//! script app. Compose apps keep their ports in the Compose file, so they are
//! listed apart instead of guessed.

use std::collections::HashSet;
use std::net::Ipv4Addr;
use std::time::Duration;

use anyhow::Result;
use ferrite_proto::record::{ProcStatus, ProcessRecord};
use tokio::net::TcpStream;

use crate::commands::connect;
use crate::render;
use crate::Global;

/// A connection attempt that takes longer than this counts as closed.
const PROBE_TIMEOUT: Duration = Duration::from_millis(300);
/// Probing every port of a large host would hold the terminal for too long.
const MAX_PROBES: usize = 64;
const GAP: &str = "  ";
const NO_VALUE: &str = "—";

/// Where a port comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Source {
    Container,
    Env,
}

impl Source {
    fn label(self) -> &'static str {
        match self {
            Source::Container => "container",
            Source::Env => "env",
        }
    }
}

/// What a probe found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Listening,
    Closed,
    Stopped,
    /// A running app beyond the probe budget.
    Unchecked,
}

impl State {
    fn label(self) -> &'static str {
        match self {
            State::Listening => "listening",
            State::Closed => "closed",
            State::Stopped => "stopped",
            State::Unchecked => "not checked",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PortRow {
    app: String,
    id: i64,
    host: u16,
    /// The port inside the container, when it is known.
    target: Option<u16>,
    source: Source,
    state: State,
}

pub async fn run(global: &Global) -> Result<()> {
    let mut client = connect(global).await?;
    let records = client.list_with_modules(true).await?;
    let color = global.color();

    let mut rows = Vec::new();
    let mut compose = Vec::new();
    for record in &records {
        if let Some(spec) = &record.compose {
            compose.push((record.name.clone(), record.id, spec.file.clone()));
            continue;
        }
        rows.extend(app_ports(record));
    }

    probe_rows(&mut rows).await;
    sort_rows(&mut rows);

    if rows.is_empty() && compose.is_empty() {
        if !global.silent {
            render::note("No published ports", color);
            render::hint(
                "Container apps show their ports after `--port`; script apps show a `PORT` variable.",
                color,
            );
        }
        return Ok(());
    }

    if !rows.is_empty() {
        print_rows(&rows, color);
    } else if !global.silent {
        render::note("No published ports", color);
    }

    if !compose.is_empty() {
        if !rows.is_empty() {
            println!();
        }
        for (name, id, file) in &compose {
            let file = std::path::Path::new(file)
                .file_name()
                .and_then(|name| name.to_str())
                .filter(|name| !name.trim().is_empty())
                .unwrap_or("compose file");
            render::hint(&format!("{name} (id {id}): ports come from {file}"), color);
        }
    }

    if !global.silent {
        println!();
        let command = if cfg!(windows) {
            "netstat -ano | findstr :8080".to_string()
        } else {
            "lsof -nP -iTCP:8080 -sTCP:LISTEN".to_string()
        };
        render::hint(
            &format!("Find the owner of a port with `{command}`."),
            color,
        );
    }
    Ok(())
}

/// Every port of one app, with the state of a stopped app already known.
fn app_ports(record: &ProcessRecord) -> Vec<PortRow> {
    let running = matches!(record.status, ProcStatus::Online | ProcStatus::Launching);
    let state = if running {
        State::Unchecked
    } else {
        State::Stopped
    };
    let mut rows = Vec::new();
    for container in &record.containers {
        for spec in &container.ports {
            let Some((host, target)) = container_port(spec) else {
                continue;
            };
            rows.push(PortRow {
                app: record.name.clone(),
                id: record.id,
                host,
                target,
                source: Source::Container,
                state,
            });
        }
    }
    if record.containers.is_empty() {
        for (key, value) in &record.env {
            let Some(port) = env_port(key, value) else {
                continue;
            };
            rows.push(PortRow {
                app: record.name.clone(),
                id: record.id,
                host: port,
                target: None,
                source: Source::Env,
                state,
            });
        }
    }
    // One row per host port; a spec with a container port wins over a bare one.
    rows.sort_by(|a, b| {
        a.host
            .cmp(&b.host)
            .then(a.target.is_none().cmp(&b.target.is_none()))
    });
    rows.dedup_by(|a, b| a.host == b.host);
    rows
}

/// Read a published port spec: `80`, `8080:80`, `127.0.0.1:5432:5432`,
/// `8080:80/udp`. Ranges and IPv6 forms are not shown.
fn container_port(spec: &str) -> Option<(u16, Option<u16>)> {
    let spec = spec.trim();
    let spec = spec
        .split_once('/')
        .map(|(ports, _)| ports)
        .unwrap_or(spec)
        .trim();
    if spec.is_empty() || spec.contains('[') || spec.contains('-') {
        return None;
    }
    let parts: Vec<&str> = spec.split(':').collect();
    let (host, target) = match parts.as_slice() {
        [port] => (*port, None),
        [host, target] => (*host, Some(*target)),
        // An IPv4 bind address in front of the pair is not a port.
        [_, host, target] => (*host, Some(*target)),
        _ => return None,
    };
    let host = host.trim().parse::<u16>().ok().filter(|port| *port != 0)?;
    let target = match target {
        Some(target) => Some(
            target
                .trim()
                .parse::<u16>()
                .ok()
                .filter(|port| *port != 0)?,
        ),
        None => None,
    };
    Some((host, target))
}

/// `PORT`, `port` and `HTTP_PORT` hold the port of a script app.
fn env_port(key: &str, value: &str) -> Option<u16> {
    let key = key.trim().to_ascii_uppercase();
    if key != "PORT" && !key.ends_with("_PORT") {
        return None;
    }
    value.trim().parse::<u16>().ok().filter(|port| *port != 0)
}

/// Probe the running apps, at most [`MAX_PROBES`] ports in total.
async fn probe_rows(rows: &mut [PortRow]) {
    let mut ports: Vec<u16> = rows
        .iter()
        .filter(|row| row.state == State::Unchecked)
        .map(|row| row.host)
        .collect();
    ports.sort_unstable();
    ports.dedup();
    ports.truncate(MAX_PROBES);

    let mut tasks = Vec::with_capacity(ports.len());
    for port in ports {
        tasks.push(tokio::spawn(async move { (port, probe(port).await) }));
    }
    let mut listening = HashSet::new();
    for task in tasks {
        if let Ok((port, true)) = task.await {
            listening.insert(port);
        }
    }
    for row in rows.iter_mut() {
        if row.state != State::Unchecked {
            continue;
        }
        row.state = if listening.contains(&row.host) {
            State::Listening
        } else {
            State::Closed
        };
    }
}

async fn probe(port: u16) -> bool {
    matches!(
        tokio::time::timeout(
            PROBE_TIMEOUT,
            TcpStream::connect((Ipv4Addr::LOCALHOST, port))
        )
        .await,
        Ok(Ok(_))
    )
}

/// Apps by name, then their ports in order.
fn sort_rows(rows: &mut [PortRow]) {
    rows.sort_by(|a, b| {
        a.app
            .to_ascii_lowercase()
            .cmp(&b.app.to_ascii_lowercase())
            .then(a.id.cmp(&b.id))
            .then(a.host.cmp(&b.host))
    });
}

fn print_rows(rows: &[PortRow], color: bool) {
    let app_width = rows
        .iter()
        .map(|row| row.app.chars().count())
        .max()
        .unwrap_or(3)
        .max("App".len());
    let id_width = rows
        .iter()
        .map(|row| row.id.to_string().len())
        .max()
        .unwrap_or(2)
        .max("id".len());
    let host_width = 5;
    let target_width = "Container".len();
    let source_width = "Source".len();
    let state_width = "State".len();

    let header = format!(
        "{:<app$}{GAP}{:>id$}{GAP}{:>host$}{GAP}{:>target$}{GAP}{:<source$}{GAP}{:<state$}",
        "App",
        "id",
        "Host",
        "Container",
        "Source",
        "State",
        app = app_width,
        id = id_width,
        host = host_width,
        target = target_width,
        source = source_width,
        state = state_width,
    );
    let total = header.chars().count();
    println!("{}", render::paint(header, render::FAINT, color));
    println!("{}", render::paint("─".repeat(total), render::LINE, color));
    for row in rows {
        let state_code = match row.state {
            State::Listening => render::ACCENT,
            State::Closed => render::RED,
            State::Stopped | State::Unchecked => render::FAINT,
        };
        let app = render::paint(
            format!("{:<width$}", row.app, width = app_width),
            render::ACCENT,
            color,
        );
        let id = render::paint(
            format!("{:>width$}", row.id, width = id_width),
            render::FAINT,
            color,
        );
        let host = format!("{:>width$}", row.host, width = host_width);
        let target = render::paint(
            format!(
                "{:>width$}",
                row.target
                    .map(|port| port.to_string())
                    .unwrap_or_else(|| NO_VALUE.to_string()),
                width = target_width
            ),
            render::FAINT,
            color,
        );
        let source = render::paint(
            format!("{:<width$}", row.source.label(), width = source_width),
            render::FAINT,
            color,
        );
        let state = render::paint(
            format!("{:<width$}", row.state.label(), width = state_width),
            state_code,
            color,
        );
        println!("{app}{GAP}{id}{GAP}{host}{GAP}{target}{GAP}{source}{GAP}{state}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(name: &str, status: ProcStatus) -> ProcessRecord {
        ProcessRecord {
            name: name.into(),
            status,
            ..Default::default()
        }
    }

    #[test]
    fn reads_published_port_specs() {
        assert_eq!(container_port("8080:80"), Some((8080, Some(80))));
        assert_eq!(container_port("80"), Some((80, None)));
        assert_eq!(
            container_port("127.0.0.1:5432:5432"),
            Some((5432, Some(5432)))
        );
        assert_eq!(container_port("8080:80/udp"), Some((8080, Some(80))));
        assert_eq!(container_port(" 9000:9000 "), Some((9000, Some(9000))));
    }

    #[test]
    fn skips_port_specs_it_cannot_read() {
        assert_eq!(container_port("8000-8005:8000-8005"), None);
        assert_eq!(container_port("[::1]:8080:80"), None);
        assert_eq!(container_port("0:80"), None);
        assert_eq!(container_port(""), None);
        assert_eq!(container_port("http:80"), None);
    }

    #[test]
    fn finds_env_ports() {
        assert_eq!(env_port("PORT", "3000"), Some(3000));
        assert_eq!(env_port("HTTP_PORT", "8080"), Some(8080));
        assert_eq!(env_port("port", " 5000 "), Some(5000));
        assert_eq!(env_port("PORT", "not-a-port"), None);
        assert_eq!(env_port("PORT", "0"), None);
        assert_eq!(env_port("DATABASE_URL", "5432"), None);
        assert_eq!(env_port("IMPORT", "5432"), None);
    }

    #[test]
    fn stopped_apps_are_not_probed() {
        let mut rec = record("api", ProcStatus::Stopped);
        rec.env.insert("PORT".into(), "3000".into());
        let rows = app_ports(&rec);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].state, State::Stopped);
    }

    #[test]
    fn online_apps_wait_for_the_probe() {
        let mut rec = record("api", ProcStatus::Online);
        rec.env.insert("PORT".into(), "3000".into());
        assert_eq!(app_ports(&rec)[0].state, State::Unchecked);
    }

    #[test]
    fn container_apps_use_published_ports() {
        let mut rec = record("cache", ProcStatus::Online);
        rec.env.insert("PORT".into(), "9999".into());
        rec.containers = vec![ferrite_proto::config::ContainerSpec {
            image: "redis:7".into(),
            ports: vec!["6379:6379".into(), "6379".into()],
            ..Default::default()
        }];
        // `6379:6379` and `6379` name the same host port: one row remains,
        // and it keeps the container port.
        let rows = app_ports(&rec);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].host, 6379);
        assert_eq!(rows[0].target, Some(6379));
        assert_eq!(rows[0].source, Source::Container);
    }

    #[test]
    fn sorts_by_app_then_port() {
        let row = |app: &str, id: i64, host: u16| PortRow {
            app: app.into(),
            id,
            host,
            target: None,
            source: Source::Env,
            state: State::Stopped,
        };
        let mut rows = vec![
            row("worker", 2, 5000),
            row("api", 0, 8080),
            row("api", 0, 3000),
        ];
        sort_rows(&mut rows);
        let order: Vec<(&str, u16)> = rows.iter().map(|r| (r.app.as_str(), r.host)).collect();
        assert_eq!(order, vec![("api", 3000), ("api", 8080), ("worker", 5000)]);
    }
}
