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
use ferrite_proto::ports::Source;
use ferrite_proto::record::{ProcStatus, ProcessRecord};
use tokio::net::TcpStream;

use crate::Global;
use crate::commands::connect;
use crate::render;

/// A connection attempt that takes longer than this counts as closed.
const PROBE_TIMEOUT: Duration = Duration::from_millis(300);
/// Probing every port of a large host would hold the terminal for too long.
const MAX_PROBES: usize = 64;
const GAP: &str = "  ";
const NO_VALUE: &str = "—";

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
    let running = matches!(
        record.status,
        ProcStatus::Online | ProcStatus::Launching | ProcStatus::Building
    );
    let state = if running {
        State::Unchecked
    } else {
        State::Stopped
    };
    ferrite_proto::ports::declared(record)
        .into_iter()
        .map(|port| PortRow {
            app: port.name,
            id: port.id,
            host: port.host,
            target: port.container,
            source: port.source,
            state,
        })
        .collect()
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
            format!("{:<width$}", row.source.as_str(), width = source_width),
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
