//! Table rendering for `fe list`, `fe describe` and start output.

use std::fmt::Display;

use comfy_table::{
    Attribute, Cell, Color, ContentArrangement, ContentLineStyle, LineStyle, Table, TableStyle,
};
use ferrite_proto::record::{ProcStatus, ProcessRecord};

const ACCENT: &str = "38;5;173";
const MUTED: &str = "38;5;245";

const DETAIL_TABLE: TableStyle = TableStyle::new()
    .header_separator(LineStyle::none().fill('─'))
    .content_lines(ContentLineStyle::none())
    .bottom_border(LineStyle::none().fill('─'));

fn paint(text: impl Display, code: &str, color: bool) -> String {
    if color {
        format!("\u{1b}[{code}m{text}\u{1b}[0m")
    } else {
        text.to_string()
    }
}

fn status_code(status: ProcStatus) -> &'static str {
    match status {
        ProcStatus::Online => "32",
        ProcStatus::Errored => "31",
        ProcStatus::Launching
        | ProcStatus::Building
        | ProcStatus::Pulling
        | ProcStatus::Stopping => "33",
        ProcStatus::Stopped => "90",
        ProcStatus::OneLaunchStatus => "36",
    }
}

fn status_color(status: ProcStatus) -> Color {
    match status {
        ProcStatus::Online => Color::Green,
        ProcStatus::Errored => Color::Red,
        ProcStatus::Launching
        | ProcStatus::Building
        | ProcStatus::Pulling
        | ProcStatus::Stopping => Color::Yellow,
        ProcStatus::Stopped => Color::DarkGrey,
        ProcStatus::OneLaunchStatus => Color::Cyan,
    }
}

fn status_cell(status: ProcStatus, color: bool) -> Cell {
    let cell = Cell::new(format!("● {}", status.as_str()));
    if !color {
        return cell;
    }
    cell.fg(status_color(status))
}

fn header_cell(label: &str, color: bool) -> Cell {
    let cell = Cell::new(label);
    if color {
        cell.fg(Color::DarkGrey).add_attribute(Attribute::Bold)
    } else {
        cell
    }
}

fn table(style: TableStyle) -> Table {
    let mut table = Table::new();
    table
        .load_style(style)
        .set_content_arrangement(ContentArrangement::Dynamic);
    table
}

pub(crate) fn process_word(count: usize) -> &'static str {
    if count == 1 {
        "process"
    } else {
        "processes"
    }
}

fn fit(text: &str, width: usize) -> String {
    let mut chars = text.chars();
    if chars.clone().count() <= width {
        return text.to_string();
    }
    let mut result: String = chars.by_ref().take(width.saturating_sub(1)).collect();
    result.push('…');
    result
}

pub(crate) fn format_uptime(ms: u64) -> String {
    if ms == 0 {
        return "—".to_string();
    }
    let seconds = ms / 1000;
    if seconds < 60 {
        return format!("{seconds}s");
    }
    let minutes = seconds / 60;
    if minutes < 60 {
        return format!("{}m {}s", minutes, seconds % 60);
    }
    let hours = minutes / 60;
    if hours < 24 {
        return format!("{}h {}m", hours, minutes % 60);
    }
    format!("{}d {}h", hours / 24, hours % 24)
}

pub(crate) fn format_memory(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let bytes = bytes as f64;
    if bytes >= KB * KB * KB {
        format!("{:.2} GB", bytes / (KB * KB * KB))
    } else if bytes >= KB * KB {
        format!("{:.1} MB", bytes / (KB * KB))
    } else if bytes >= KB {
        format!("{:.0} KB", bytes / KB)
    } else {
        format!("{bytes:.0} B")
    }
}

fn pid(record: &ProcessRecord) -> String {
    record
        .pid
        .map(|pid| pid.to_string())
        .unwrap_or_else(|| "—".to_string())
}

fn meta(record: &ProcessRecord) -> String {
    let mut parts = vec![
        format!("ID {}", record.id),
        record.namespace.clone(),
        record.exec_mode.to_string(),
    ];
    if let Some(version) = &record.version {
        parts.push(format!("v{version}"));
    }
    if let Some(user) = &record.user {
        parts.push(user.clone());
    }
    if record.watching {
        parts.push("watching".to_string());
    }
    if record.module {
        parts.push("module".to_string());
    }
    if record.containers.len() > 1 {
        parts.push(format!("group of {}", record.containers.len()));
    } else if !record.containers.is_empty() {
        parts.push("container".to_string());
    }
    if record.compose.is_some() {
        parts.push("compose".to_string());
    }
    parts.join(" · ")
}

const COLUMN_GAPS: usize = 7;
const MIN_TERMINAL_WIDTH: usize = 20;
const MIN_TABLE_NAME: usize = 10;
const MAX_TABLE_NAME: usize = 32;
const MIN_TABLE_STATUS: usize = 9;
const MAX_TABLE_STATUS: usize = 19;

#[derive(Clone, Copy, Debug)]
struct ListLayout {
    name: usize,
    id: usize,
    pid: usize,
    uptime: usize,
    restarts: usize,
    status: usize,
    cpu: usize,
    memory: usize,
    compact: bool,
}

impl ListLayout {
    fn new(terminal_width: usize, records: &[ProcessRecord]) -> Self {
        let width = terminal_width.max(MIN_TERMINAL_WIDTH);
        let mut layout = ListLayout {
            name: records
                .iter()
                .map(|record| record.name.chars().count())
                .max()
                .unwrap_or(7)
                .clamp(7, MAX_TABLE_NAME),
            id: records
                .iter()
                .map(|record| record.id.to_string().chars().count())
                .max()
                .unwrap_or(2)
                .max(2),
            pid: records
                .iter()
                .map(|record| pid(record).chars().count())
                .max()
                .unwrap_or(3)
                .max(3),
            uptime: records
                .iter()
                .map(|record| format_uptime(record.uptime).chars().count())
                .max()
                .unwrap_or(6)
                .max(6),
            restarts: records
                .iter()
                .map(|record| record.restart_count.to_string().chars().count())
                .max()
                .unwrap_or(8)
                .max(8),
            status: records
                .iter()
                .map(|record| format!("● {}", record.status.as_str()).chars().count())
                .max()
                .unwrap_or(7)
                .clamp(MIN_TABLE_STATUS, MAX_TABLE_STATUS),
            cpu: records
                .iter()
                .map(|record| format!("{:.1}%", record.cpu).chars().count())
                .max()
                .unwrap_or(4)
                .max(4),
            memory: records
                .iter()
                .map(|record| format_memory(record.memory).chars().count())
                .max()
                .unwrap_or(6)
                .max(6),
            compact: false,
        };

        layout.shrink_to(width);
        if layout.total() > width {
            layout.compact = true;
        } else {
            layout.expand_to(width);
        }
        layout
    }

    fn total(&self) -> usize {
        self.name
            + self.id
            + self.pid
            + self.uptime
            + self.restarts
            + self.status
            + self.cpu
            + self.memory
            + COLUMN_GAPS
    }

    fn shrink_to(&mut self, width: usize) {
        let mut excess = self.total().saturating_sub(width);
        if excess == 0 {
            return;
        }

        let cut = excess.min(self.status.saturating_sub(MIN_TABLE_STATUS));
        self.status -= cut;
        excess -= cut;

        if excess > 0 {
            let cut = excess.min(self.name.saturating_sub(MIN_TABLE_NAME));
            self.name -= cut;
        }
    }

    fn expand_to(&mut self, width: usize) {
        let extra = width.saturating_sub(self.total());
        let add_status = extra.min(MAX_TABLE_STATUS.saturating_sub(self.status));
        self.status += add_status;

        let extra = width.saturating_sub(self.total());
        let add_name = extra.min(MAX_TABLE_NAME.saturating_sub(self.name));
        self.name += add_name;
    }

    fn header(&self) -> String {
        format!(
            "{:<name$} {:>id$} {:>pid$} {:<uptime$} {:>restarts$} {:<status$} {:>cpu$} {:>memory$}",
            "Process",
            "id",
            "PID",
            "Uptime",
            "Restarts",
            "Status",
            "CPU",
            "Memory",
            name = self.name,
            id = self.id,
            pid = self.pid,
            uptime = self.uptime,
            restarts = self.restarts,
            status = self.status,
            cpu = self.cpu,
            memory = self.memory,
        )
    }

    fn row(&self, record: &ProcessRecord, color: bool) -> String {
        let name = paint(
            format!(
                "{:<width$}",
                fit(&record.name, self.name),
                width = self.name
            ),
            "1",
            color,
        );
        let status = paint(
            format!(
                "{:<width$}",
                fit(&format!("● {}", record.status.as_str()), self.status),
                width = self.status
            ),
            status_code(record.status),
            color,
        );
        format!(
            "{} {:>id$} {:>pid$} {:<uptime$} {:>restarts$} {} {:>cpu$} {:>memory$}",
            name,
            record.id,
            pid(record),
            fit(&format_uptime(record.uptime), self.uptime),
            record.restart_count,
            status,
            format!("{:.1}%", record.cpu),
            format_memory(record.memory),
            id = self.id,
            pid = self.pid,
            uptime = self.uptime,
            restarts = self.restarts,
            cpu = self.cpu,
            memory = self.memory,
        )
    }
}

fn terminal_width() -> usize {
    if let Some(width) = std::env::var("COLUMNS")
        .ok()
        .and_then(|value| value.trim().parse::<usize>().ok())
        .filter(|width| *width >= MIN_TERMINAL_WIDTH)
    {
        return width;
    }
    crossterm::terminal::size()
        .map(|(width, _)| width as usize)
        .unwrap_or(80)
        .max(MIN_TERMINAL_WIDTH)
}

fn compact_list_row(record: &ProcessRecord, color: bool, width: usize) -> [String; 4] {
    let status = fit(
        &format!("● {}", record.status.as_str()),
        width.saturating_sub(4).max(1),
    );
    let status_width = status.chars().count();
    let name_width = width.saturating_sub(status_width + 2).max(1);
    let name = paint(
        format!("{:<name_width$}", fit(&record.name, name_width)),
        "1",
        color,
    );
    let status = paint(&status, status_code(record.status), color);
    let runtime = format!(
        "PID {} · {} · {} restarts",
        pid(record),
        format_uptime(record.uptime),
        record.restart_count
    );
    let load = format!("CPU {:.1}% · {}", record.cpu, format_memory(record.memory));
    [
        format!("{name}  {status}"),
        paint(fit(&runtime, width), MUTED, color),
        paint(fit(&load, width), MUTED, color),
        paint(fit(&meta(record), width), MUTED, color),
    ]
}

fn summary(records: &[ProcessRecord], color: bool, width: usize) {
    let online = records
        .iter()
        .filter(|record| record.status == ProcStatus::Online)
        .count();
    let cpu: f64 = records.iter().map(|record| record.cpu).sum();
    // Avoid printing "-0.0%" when the sum is negative zero.
    let cpu = if cpu == 0.0 { 0.0 } else { cpu };
    let memory: u64 = records.iter().map(|record| record.memory).sum();

    println!("{}", paint("Runtime", &format!("1;{ACCENT}"), color));
    println!(
        "{}",
        fit(
            &format!(
                "{} {} · {} online · {:.1}% CPU · {} memory",
                records.len(),
                process_word(records.len()),
                online,
                cpu,
                format_memory(memory)
            ),
            width
        )
    );
    println!();
}

fn rows(records: &[ProcessRecord], color: bool, width: usize) {
    let layout = ListLayout::new(width, records);
    if layout.compact {
        for record in records {
            for line in compact_list_row(record, color, width) {
                println!("{line}");
            }
            println!("{}", paint("─".repeat(width), MUTED, color));
        }
        return;
    }

    println!("{}", paint(layout.header(), MUTED, color));
    println!("{}", paint("─".repeat(layout.total()), MUTED, color));
    for record in records {
        println!("{}", layout.row(record, color));
        println!(
            "  {}",
            paint(
                fit(&meta(record), layout.total().saturating_sub(2)),
                MUTED,
                color
            )
        );
        println!("{}", paint("─".repeat(layout.total()), MUTED, color));
    }
}

pub fn list(records: &[ProcessRecord], color: bool) {
    let width = terminal_width();
    summary(records, color, width);
    if records.is_empty() {
        println!("No processes yet");
        println!("Start one with `fe start app.js` — it will appear here.");
        return;
    }
    rows(records, color, width);
}

/// Print only the process table, without the runtime summary.
pub fn print_table(records: &[ProcessRecord], color: bool) {
    if records.is_empty() {
        return;
    }
    rows(records, color, terminal_width());
}

pub fn hint(text: &str, color: bool) {
    println!("{}", paint(text, MUTED, color));
}

/// Report the apps a command changed, in the same table as `fe list`.
pub fn changed(verb: &str, records: &[ProcessRecord], color: bool) {
    if records.is_empty() {
        println!("{verb} no processes");
        return;
    }
    println!(
        "{}",
        paint(
            format!("{verb} {} {}", records.len(), process_word(records.len())),
            &format!("1;{ACCENT}"),
            color
        )
    );
    println!();
    print_table(records, color);
    println!();
    hint("Use `fe describe <name>` for details.", color);
}

/// Report deleted apps by name. A table would look like they still exist.
pub fn deleted(records: &[ProcessRecord], color: bool) {
    if records.is_empty() {
        return;
    }
    let names: Vec<String> = records
        .iter()
        .map(|record| format!("{} (id {})", record.name, record.id))
        .collect();
    println!(
        "{}",
        paint(
            format!(
                "Deleted {} {}: {}",
                records.len(),
                process_word(records.len()),
                names.join(", ")
            ),
            &format!("1;{ACCENT}"),
            color
        )
    );
}

pub fn started(records: &[ProcessRecord], color: bool) {
    if records.is_empty() {
        return;
    }
    println!(
        "{}",
        paint(
            format!("Started {} {}", records.len(), process_word(records.len())),
            &format!("1;{ACCENT}"),
            color
        )
    );
    println!();
    for record in records {
        let dot = paint("●", status_code(record.status), color);
        let name = paint(&record.name, "1", color);
        let status = paint(record.status.as_str(), status_code(record.status), color);
        println!(
            "{dot} {name}  id {}  {status}  PID {}",
            record.id,
            pid(record)
        );
        if let Some(compose) = &record.compose {
            let file = if compose.file.trim().is_empty() {
                "compose file".to_string()
            } else {
                compose.file.clone()
            };
            println!("  {}", paint(format!("compose {file}"), MUTED, color));
        } else if record.containers.len() == 1 {
            println!(
                "  {}",
                paint(
                    format!("container {}", record.containers[0].image),
                    MUTED,
                    color
                )
            );
        } else if record.containers.len() > 1 {
            let images: Vec<String> = record
                .containers
                .iter()
                .map(|container| {
                    container
                        .name
                        .clone()
                        .unwrap_or_else(|| ferrite_proto::config::image_name(&container.image))
                })
                .collect();
            println!(
                "  {}",
                paint(
                    format!(
                        "group of {} containers: {}",
                        record.containers.len(),
                        images.join(", ")
                    ),
                    MUTED,
                    color
                )
            );
        } else if !record.script.is_empty() {
            println!("  {}", paint(&record.script, MUTED, color));
        }
    }
    println!();
    hint(
        "Use `fe logs <name>` to follow output, `fe describe <name>` for details.",
        color,
    );
}

pub fn describe(records: &[ProcessRecord], color: bool) {
    for (index, record) in records.iter().enumerate() {
        if index > 0 {
            println!();
        }
        println!(
            "{}  {}",
            paint(&record.name, &format!("1;{ACCENT}"), color),
            paint(
                format!("● {}", record.status.as_str()),
                status_code(record.status),
                color
            )
        );
        println!("{}", paint(meta(record), MUTED, color));
        println!();

        let mut table = table(DETAIL_TABLE);
        table.set_header(vec![
            header_cell("Field", color),
            header_cell("Value", color),
        ]);
        macro_rules! push {
            ($key:expr, $value:expr $(,)?) => {
                table.add_row(vec![Cell::new($key), Cell::new($value)]);
            };
        }
        push!("id", record.id.to_string());
        push!("name", record.name.clone());
        push!("namespace", record.namespace.clone());
        table.add_row(vec![Cell::new("status"), status_cell(record.status, color)]);
        push!("pid", pid(record));
        if record.pids.len() > 1 {
            push!(
                "pids",
                record
                    .pids
                    .iter()
                    .map(|p| p.to_string())
                    .collect::<Vec<_>>()
                    .join(", "),
            );
        }
        push!("restarts", record.restart_count.to_string());
        push!("unstable restarts", record.unstable_restarts.to_string());
        push!("uptime", format_uptime(record.uptime));
        push!("cpu", format!("{:.1}%", record.cpu));
        push!("memory", format_memory(record.memory));
        push!("exec mode", record.exec_mode.to_string());
        push!("instances", record.instances.to_string());
        if let Some(compose) = &record.compose {
            push!(
                "compose file",
                if compose.file.trim().is_empty() {
                    "auto (searched in cwd)".to_string()
                } else {
                    compose.file.clone()
                },
            );
            if let Some(project) = &compose.project {
                push!("compose project", project.clone());
            }
            if !compose.profiles.is_empty() {
                push!("profiles", compose.profiles.join(", "));
            }
            push!(
                "engine",
                compose
                    .engine
                    .clone()
                    .unwrap_or_else(|| "auto (docker, podman, nerdctl)".into()),
            );
        }
        if !record.containers.is_empty() {
            let members: Vec<String> = record
                .containers
                .iter()
                .map(|container| {
                    let label = container
                        .name
                        .clone()
                        .unwrap_or_else(|| ferrite_proto::config::image_name(&container.image));
                    let mut line = format!("{label}: {}", container.image);
                    if !container.ports.is_empty() {
                        line.push_str(&format!(" (ports {})", container.ports.join(", ")));
                    }
                    if !container.volumes.is_empty() {
                        line.push_str(&format!(" (volumes {})", container.volumes.join(", ")));
                    }
                    if !container.depends_on.is_empty() {
                        line.push_str(&format!(" (after {})", container.depends_on.join(", ")));
                    }
                    line
                })
                .collect();
            push!("members", members.join("\n"));
            if let Some(engine) = record.containers.first().and_then(|c| c.engine.clone()) {
                push!("engine", engine);
            }
        }
        push!("script", record.script.clone());
        push!("args", record.args.join(" "));
        push!("cwd", record.cwd.clone());
        push!(
            "interpreter",
            record
                .interpreter
                .clone()
                .unwrap_or_else(|| "none (direct execution)".into()),
        );
        push!("interpreter args", record.interpreter_args.join(" "));
        push!("out log", record.out_log_path.clone());
        push!("error log", record.err_log_path.clone());
        push!("pid file", record.pid_path.clone());
        push!(
            "version",
            record.version.clone().unwrap_or_else(|| "N/A".into()),
        );
        if let Some(vcs) = &record.vcs {
            push!(
                "git branch",
                vcs.branch.clone().unwrap_or_else(|| "N/A".into()),
            );
            push!(
                "git revision",
                vcs.revision.clone().unwrap_or_else(|| "N/A".into()),
            );
            push!(
                "git remote",
                vcs.remote.clone().unwrap_or_else(|| "N/A".into()),
            );
            push!("git dirty", vcs.dirty.to_string());
            push!(
                "last commit",
                vcs.last_commit.clone().unwrap_or_else(|| "N/A".into()),
            );
        }
        push!("watching", record.watching.to_string());
        push!("autorestart", record.autorestart.to_string());
        push!("max restarts", record.max_restarts.to_string());
        push!("min uptime", format!("{}ms", record.min_uptime));
        push!("restart delay", format!("{}ms", record.restart_delay));
        push!(
            "exp backoff",
            record
                .exp_backoff_restart_delay
                .map(|d| format!("{d}ms"))
                .unwrap_or_else(|| "off".into()),
        );
        push!(
            "max memory restart",
            record
                .max_memory_restart
                .clone()
                .unwrap_or_else(|| "off".into()),
        );
        push!(
            "cron restart",
            record.cron_restart.clone().unwrap_or_else(|| "off".into()),
        );
        push!("kill timeout", format!("{}ms", record.kill_timeout));
        push!("treekill", record.treekill.to_string());
        push!("wait ready", record.wait_ready.to_string());
        push!("listen timeout", format!("{}ms", record.listen_timeout));
        push!(
            "shutdown with message",
            record.shutdown_with_message.to_string(),
        );
        push!("user", record.user.clone().unwrap_or_else(|| "N/A".into()));
        if let Some(code) = record.exit_code {
            push!("last exit code", code.to_string());
        }
        if let Some(signal) = &record.exit_signal {
            push!("last signal", signal.clone());
        }
        push!("module", record.module.to_string());
        if !record.env.is_empty() {
            let env = record
                .env
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("\n");
            push!("env", env);
        }
        println!("{table}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(name: &str, status: ProcStatus) -> ProcessRecord {
        ProcessRecord {
            name: name.to_string(),
            status,
            ..Default::default()
        }
    }

    #[test]
    fn container_apps_are_labelled_in_the_meta_line() {
        let mut rec = record("redis", ProcStatus::Online);
        rec.containers = vec![ferrite_proto::config::ContainerSpec {
            image: "redis:7-alpine".into(),
            ..Default::default()
        }];
        assert!(meta(&rec).contains("container"));
        rec.containers.push(ferrite_proto::config::ContainerSpec {
            image: "valkey:9".into(),
            ..Default::default()
        });
        assert!(meta(&rec).contains("group of 2"));
    }

    #[test]
    fn list_rows_fit_the_terminal_and_truncate_long_names() {
        let records = [record(
            "a-very-long-process-name",
            ProcStatus::OneLaunchStatus,
        )];
        let layout = ListLayout::new(60, &records);

        assert!(!layout.compact);
        assert!(layout.total() <= 60);
        assert!(layout.name < records[0].name.chars().count());
        assert_eq!(layout.header().chars().count(), layout.total());

        let row = layout.row(&records[0], false);
        assert_eq!(row.chars().count(), layout.total());
        assert!(row.contains('…'));
    }

    #[test]
    fn list_layout_expands_to_use_a_wide_terminal() {
        let records = [record("api", ProcStatus::Online)];
        let layout = ListLayout::new(100, &records);

        assert!(!layout.compact);
        assert!(layout.total() <= 100);
        assert!(layout.name >= MIN_TABLE_NAME);
    }

    #[test]
    fn list_compacts_below_the_table_minimum() {
        let records = [record("api", ProcStatus::Online)];
        let layout = ListLayout::new(40, &records);

        assert!(layout.compact);
        for line in compact_list_row(&records[0], false, 40) {
            assert!(
                line.chars().count() <= 40,
                "line `{line}` exceeded terminal"
            );
        }
    }
}
