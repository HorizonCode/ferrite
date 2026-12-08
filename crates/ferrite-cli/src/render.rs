//! Table rendering for `fe list`, `fe describe` and start output.

use comfy_table::{presets::UTF8_FULL, Cell, Color, ContentArrangement, Table};
use ferrite_proto::record::{ProcStatus, ProcessRecord};

fn status_cell(status: ProcStatus, color: bool) -> Cell {
    let cell = Cell::new(status.as_str());
    if !color {
        return cell;
    }
    match status {
        ProcStatus::Online => cell.fg(Color::Green),
        ProcStatus::Errored => cell.fg(Color::Red),
        ProcStatus::Launching | ProcStatus::Stopping => cell.fg(Color::Yellow),
        ProcStatus::Stopped => cell.fg(Color::DarkGrey),
        ProcStatus::OneLaunchStatus => cell.fg(Color::Cyan),
    }
}

fn base_table() -> Table {
    let mut table = Table::new();
    table
        .load_style(UTF8_FULL)
        .set_content_arrangement(ContentArrangement::Dynamic);
    table
}

pub fn list(records: &[ProcessRecord], color: bool) {
    if records.is_empty() {
        println!("No processes managed by Ferrite.");
        return;
    }
    let mut table = base_table();
    table.set_header(vec![
        Cell::new("id"),
        Cell::new("name"),
        Cell::new("namespace"),
        Cell::new("version"),
        Cell::new("mode"),
        Cell::new("pid"),
        Cell::new("uptime"),
        Cell::new("↺"),
        Cell::new("status"),
        Cell::new("cpu"),
        Cell::new("mem"),
        Cell::new("user"),
        Cell::new("watching"),
    ]);
    for record in records {
        table.add_row(vec![
            Cell::new(record.id),
            Cell::new(&record.name),
            Cell::new(&record.namespace),
            Cell::new(record.version.clone().unwrap_or_else(|| "N/A".into())),
            Cell::new(record.exec_mode.as_str()),
            Cell::new(
                record
                    .pid
                    .map(|p| p.to_string())
                    .unwrap_or_else(|| "0".into()),
            ),
            Cell::new(record.uptime_text()),
            Cell::new(record.restart_count),
            status_cell(record.status, color),
            Cell::new(format!("{:.0}%", record.cpu)),
            Cell::new(record.memory_text()),
            Cell::new(record.user.clone().unwrap_or_else(|| "N/A".into())),
            Cell::new(if record.watching { "yes" } else { "no" }),
        ]);
    }
    println!("{table}");
}

pub fn started(records: &[ProcessRecord], color: bool) {
    for record in records {
        let status = record.status.as_str();
        if color {
            let painted = match record.status {
                ProcStatus::Online => format!("\u{1b}[32m{status}\u{1b}[0m"),
                ProcStatus::Errored => format!("\u{1b}[31m{status}\u{1b}[0m"),
                ProcStatus::Launching | ProcStatus::Stopping => {
                    format!("\u{1b}[33m{status}\u{1b}[0m")
                }
                ProcStatus::Stopped => format!("\u{1b}[90m{status}\u{1b}[0m"),
                ProcStatus::OneLaunchStatus => format!("\u{1b}[36m{status}\u{1b}[0m"),
            };
            println!(
                "[{}] {} {} (pid {})",
                record.id,
                record.name,
                painted,
                record
                    .pid
                    .map(|p| p.to_string())
                    .unwrap_or_else(|| "-".into())
            );
        } else {
            println!(
                "[{}] {} {} (pid {})",
                record.id,
                record.name,
                status,
                record
                    .pid
                    .map(|p| p.to_string())
                    .unwrap_or_else(|| "-".into())
            );
        }
    }
}

pub fn describe(records: &[ProcessRecord], color: bool) {
    for (index, record) in records.iter().enumerate() {
        if index > 0 {
            println!();
        }
        let mut table = base_table();
        table.set_header(vec![Cell::new("key"), Cell::new("value")]);
        let mut push = |key: &str, value: String| {
            table.add_row(vec![Cell::new(key), Cell::new(value)]);
        };
        push("id", record.id.to_string());
        push("name", record.name.clone());
        push("namespace", record.namespace.clone());
        push("status", record.status.as_str().to_string());
        push(
            "pid",
            record
                .pid
                .map(|p| p.to_string())
                .unwrap_or_else(|| "-".into()),
        );
        if record.pids.len() > 1 {
            push(
                "pids",
                record
                    .pids
                    .iter()
                    .map(|p| p.to_string())
                    .collect::<Vec<_>>()
                    .join(", "),
            );
        }
        push("restarts", record.restart_count.to_string());
        push("unstable restarts", record.unstable_restarts.to_string());
        push("uptime", record.uptime_text());
        push("cpu", format!("{:.1}%", record.cpu));
        push("memory", record.memory_text());
        push("exec mode", record.exec_mode.to_string());
        push("instances", record.instances.to_string());
        push("script", record.script.clone());
        push("args", record.args.join(" "));
        push("cwd", record.cwd.clone());
        push(
            "interpreter",
            record
                .interpreter
                .clone()
                .unwrap_or_else(|| "none (direct execution)".into()),
        );
        push("interpreter args", record.interpreter_args.join(" "));
        push("out log", record.out_log_path.clone());
        push("error log", record.err_log_path.clone());
        push("pid file", record.pid_path.clone());
        push(
            "version",
            record.version.clone().unwrap_or_else(|| "N/A".into()),
        );
        if let Some(vcs) = &record.vcs {
            push(
                "git branch",
                vcs.branch.clone().unwrap_or_else(|| "N/A".into()),
            );
            push(
                "git revision",
                vcs.revision.clone().unwrap_or_else(|| "N/A".into()),
            );
            push(
                "git remote",
                vcs.remote.clone().unwrap_or_else(|| "N/A".into()),
            );
            push("git dirty", vcs.dirty.to_string());
            push(
                "last commit",
                vcs.last_commit.clone().unwrap_or_else(|| "N/A".into()),
            );
        }
        push("watching", record.watching.to_string());
        push("autorestart", record.autorestart.to_string());
        push("max restarts", record.max_restarts.to_string());
        push("min uptime", format!("{}ms", record.min_uptime));
        push("restart delay", format!("{}ms", record.restart_delay));
        push(
            "exp backoff",
            record
                .exp_backoff_restart_delay
                .map(|d| format!("{d}ms"))
                .unwrap_or_else(|| "off".into()),
        );
        push(
            "max memory restart",
            record
                .max_memory_restart
                .clone()
                .unwrap_or_else(|| "off".into()),
        );
        push(
            "cron restart",
            record.cron_restart.clone().unwrap_or_else(|| "off".into()),
        );
        push("kill timeout", format!("{}ms", record.kill_timeout));
        push("treekill", record.treekill.to_string());
        push("wait ready", record.wait_ready.to_string());
        push("listen timeout", format!("{}ms", record.listen_timeout));
        push(
            "shutdown with message",
            record.shutdown_with_message.to_string(),
        );
        push("user", record.user.clone().unwrap_or_else(|| "N/A".into()));
        if let Some(code) = record.exit_code {
            push("last exit code", code.to_string());
        }
        if let Some(signal) = &record.exit_signal {
            push("last signal", signal.clone());
        }
        push("module", record.module.to_string());
        if !record.env.is_empty() {
            let env = record
                .env
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("\n");
            push("env", env);
        }
        println!("{table}");
    }
    let _ = color;
}
