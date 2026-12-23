//! Table rendering for `fe list`, `fe describe` and start output.

use std::fmt::Display;

use ferrite_proto::config::{DEFAULT_NAMESPACE, Task};
use ferrite_proto::record::{ProcStatus, ProcessRecord};

use crate::color;

// The palette lives in `color.rs`; these are the styles built from it.
pub(crate) const ACCENT: &str = color::ACCENT_FG;
const TITLE: &str = color::ACCENT_BOLD;
const HEADER: &str = color::MUTED_BOLD;
const MUTED: &str = color::MUTED_FG;
pub(crate) const FAINT: &str = color::FAINT_FG;
pub(crate) const LINE: &str = color::LINE_FG;
const GREEN: &str = color::GREEN_FG;
const AMBER: &str = color::AMBER_FG;
pub(crate) const RED: &str = color::RED_FG;
const BLUE: &str = color::BLUE_FG;

/// The same palette for clap's help and usage errors: accent literals, muted
/// headings, faint placeholders, red errors.
pub fn clap_styles() -> clap::builder::styling::Styles {
    use clap::builder::styling::{Effects, Styles};
    Styles::styled()
        .header(color::MUTED.clap().effects(Effects::BOLD))
        .literal(color::ACCENT.clap())
        .placeholder(color::FAINT.clap())
        .error(color::RED.clap())
        .valid(color::GREEN.clap())
        .invalid(color::AMBER.clap())
}

pub(crate) fn paint(text: impl Display, code: &str, color: bool) -> String {
    if color {
        format!("\u{1b}[{code}m{text}\u{1b}[0m")
    } else {
        text.to_string()
    }
}

/// The crate version. A build that is not a release tag adds the short commit
/// hash: `0.3.0 (dev 7712085)`.
pub fn build_version() -> String {
    let version = env!("CARGO_PKG_VERSION");
    match env!("FERRITE_COMMIT") {
        "" => version.to_string(),
        commit => format!("{version} (dev {commit})"),
    }
}

/// The header on the top-level help page: spaced wordmark, double rule, tagline,
/// then the build version.
pub fn about(color: bool) -> String {
    format!(
        "{}\n{}\n{}\n{}",
        paint("F E R R I T E", TITLE, color),
        paint("═".repeat(34), LINE, color),
        paint("a PM2-compatible process manager", MUTED, color),
        paint(format!("fe {}", build_version()), MUTED, color)
    )
}

/// The `fe --version` line: the name in the accent color, the rest muted.
pub fn version(color: bool) {
    println!(
        "{} {}",
        paint("fe", TITLE, color),
        paint(build_version(), MUTED, color)
    );
}

/// A green check in front of a line that reports a finished action.
pub fn done(text: impl Display, color: bool) {
    println!("{} {}", paint("✓", GREEN, color), paint(text, TITLE, color));
}

/// A title in the accent color, for headings without a check mark.
pub fn note(text: impl Display, color: bool) {
    println!("{}", paint(text, TITLE, color));
}

/// A warning on stderr, in the dashboard's amber.
pub fn warn(text: impl Display, color: bool) {
    eprintln!("{} {}", paint("!", AMBER, color), paint(text, MUTED, color));
}

/// A fatal error on stderr, in the dashboard's red.
pub fn fail(text: impl Display, color: bool) {
    eprintln!("{} {}", paint("✗", RED, color), paint(text, RED, color));
}

/// Hot apps stand out without a legend: amber from half load, red near full.
fn cpu_code(cpu: f64) -> &'static str {
    if cpu >= 90.0 {
        RED
    } else if cpu >= 50.0 {
        AMBER
    } else {
        MUTED
    }
}

fn status_code(status: ProcStatus) -> &'static str {
    match status {
        ProcStatus::Online => GREEN,
        ProcStatus::Errored => RED,
        ProcStatus::Launching
        | ProcStatus::Building
        | ProcStatus::Pulling
        | ProcStatus::Stopping => AMBER,
        ProcStatus::Stopped => MUTED,
        ProcStatus::OneLaunchStatus => BLUE,
    }
}

pub(crate) fn process_word(count: usize) -> &'static str {
    if count == 1 { "process" } else { "processes" }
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

fn styled(text: &str, code: Option<&'static str>, color: bool) -> String {
    match code {
        Some(code) => paint(text, code, color),
        None => text.to_string(),
    }
}

/// Break a value at spaces so that every line fits `width`. A word that is
/// longer than the width is cut at the width, so a long path cannot overflow.
fn wrap_value(value: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    if value.is_empty() {
        return vec![String::new()];
    }
    let mut lines = Vec::new();
    for raw in value.split('\n') {
        let mut rest = raw;
        while rest.chars().count() > width {
            let head: String = rest.chars().take(width).collect();
            let cut = head.rfind(' ').map_or(head.len(), |at| at + 1);
            let (line, tail) = rest.split_at(cut);
            lines.push(line.trim_end().to_string());
            rest = tail.trim_start_matches(' ');
            if rest.is_empty() {
                break;
            }
        }
        lines.push(rest.to_string());
    }
    lines
}

/// Short wait until the next automatic restart, e.g. `800ms` or `2s`.
fn format_countdown(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms}ms")
    } else {
        format!("{}s", (ms + 500) / 1000)
    }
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

/// The parts of an app that are not on the main row. The id and the default
/// namespace and exec mode are left out: the columns already show the id, and
/// the defaults are not worth a line.
fn meta(record: &ProcessRecord) -> String {
    let mut parts = Vec::new();
    if record.namespace != DEFAULT_NAMESPACE {
        parts.push(record.namespace.clone());
    }
    if record.exec_mode.is_cluster() {
        parts.push("cluster".to_string());
    }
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
    } else if let Some(container) = record.containers.first() {
        parts.push(format!("container {}", container.image));
    }
    if let Some(compose) = &record.compose {
        let file = std::path::Path::new(&compose.file)
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.trim().is_empty())
            .unwrap_or("compose");
        parts.push(format!("compose {file}"));
    }
    parts.join(" · ")
}

/// Two spaces between columns keep the numbers apart without spending width.
const GAP: &str = "  ";
const COLUMN_GAPS: usize = GAP.len() * 7;
const MIN_TERMINAL_WIDTH: usize = 20;
const MIN_TABLE_NAME: usize = 10;
const MAX_TABLE_NAME: usize = 32;
const MIN_TABLE_STATUS: usize = 9;

/// One line per task: the schedule, then the name, then the commands.
fn task_lines(tasks: &[Task]) -> String {
    tasks
        .iter()
        .map(|task| {
            let mut line = String::new();
            if let Some(schedule) = task
                .schedule
                .as_deref()
                .map(str::trim)
                .filter(|schedule| !schedule.is_empty())
            {
                line.push_str(schedule);
                line.push_str(" · ");
            }
            if let Some(name) = task
                .name
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty())
            {
                line.push_str(name);
                line.push_str(": ");
            }
            line.push_str(&task.commands.join(" && "));
            line
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Status text plus the running task, so a build is visible in `fe list`.
fn status_text(record: &ProcessRecord) -> String {
    match record
        .current_task
        .as_deref()
        .map(str::trim)
        .filter(|task| !task.is_empty())
    {
        Some(task) => format!("{} {task}", record.status.as_str()),
        None => record.status.as_str().to_string(),
    }
}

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
                .map(|record| format!("● {}", status_text(record)).chars().count())
                .max()
                .unwrap_or(7)
                .max(MIN_TABLE_STATUS),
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
        // Keep the table as narrow as its content: wide terminals get a short,
        // tight table, not one stretched to the full width.
        layout.compact = layout.total() > width;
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

    fn header(&self) -> String {
        format!(
            "{:>id$}{GAP}{:<name$}{GAP}{:>pid$}{GAP}{:<uptime$}{GAP}{:>restarts$}{GAP}{:<status$}{GAP}{:>cpu$}{GAP}{:>memory$}",
            "id",
            "Process",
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
                fit(&format!("● {}", status_text(record)), self.status),
                width = self.status
            ),
            status_code(record.status),
            color,
        );
        let restarts_code = if record.restart_count > 0 {
            AMBER
        } else {
            FAINT
        };
        format!(
            "{id}{GAP}{name}{GAP}{pid}{GAP}{uptime}{GAP}{restarts}{GAP}{status}{GAP}{cpu}{GAP}{memory}",
            id = paint(
                format!("{:>width$}", record.id, width = self.id),
                FAINT,
                color
            ),
            pid = paint(
                format!("{:>width$}", pid(record), width = self.pid),
                MUTED,
                color
            ),
            uptime = paint(
                format!(
                    "{:<width$}",
                    fit(&format_uptime(record.uptime), self.uptime),
                    width = self.uptime
                ),
                MUTED,
                color
            ),
            restarts = paint(
                format!("{:>width$}", record.restart_count, width = self.restarts),
                restarts_code,
                color
            ),
            cpu = paint(
                format!(
                    "{:>width$}",
                    format!("{:.1}%", record.cpu),
                    width = self.cpu
                ),
                cpu_code(record.cpu),
                color
            ),
            memory = paint(
                format!(
                    "{:>width$}",
                    format_memory(record.memory),
                    width = self.memory
                ),
                MUTED,
                color
            ),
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

/// Narrow terminals get one block per app instead of a table: a name and status
/// line, then one muted line with the numbers.
fn compact_list_row(record: &ProcessRecord, color: bool, width: usize) -> Vec<String> {
    let status = format!("● {}", status_text(record));
    let status_width = status.chars().count();
    let name_width = width.saturating_sub(status_width + GAP.len()).max(1);
    let name = paint(
        format!("{:<name_width$}", fit(&record.name, name_width)),
        "1",
        color,
    );
    let status = paint(&status, status_code(record.status), color);

    let mut details = vec![
        format!("pid {}", pid(record)),
        format_uptime(record.uptime),
        format!("{:.1}% cpu", record.cpu),
        format_memory(record.memory),
    ];
    if record.restart_count > 0 {
        details.push(format!("{} restarts", record.restart_count));
    }
    let inner = width.saturating_sub(4);
    let gutter = paint("  └", FAINT, color);
    let mut lines = vec![
        format!("{name}{GAP}{status}"),
        format!(
            "{gutter} {}",
            paint(fit(&details.join(" · "), inner), MUTED, color)
        ),
    ];
    let extras = meta(record);
    if !extras.is_empty() {
        lines.push(format!(
            "{gutter} {}",
            paint(fit(&extras, inner), MUTED, color)
        ));
    }
    lines
}

/// One muted line: how many apps are up, then load and memory.
fn summary(records: &[ProcessRecord], color: bool, width: usize) {
    let count = |status: ProcStatus| {
        records
            .iter()
            .filter(|record| record.status == status)
            .count()
    };
    let online = count(ProcStatus::Online);
    let cpu: f64 = records.iter().map(|record| record.cpu).sum();
    // Avoid printing "-0.0%" when the sum is negative zero.
    let cpu = if cpu == 0.0 { 0.0 } else { cpu };
    let memory: u64 = records.iter().map(|record| record.memory).sum();

    let dot = paint("●", if online > 0 { GREEN } else { FAINT }, color);
    let mut parts = vec![(
        format!("{online} online"),
        if online > 0 { color::GREEN_BOLD } else { FAINT },
    )];
    for status in [
        ProcStatus::Errored,
        ProcStatus::Stopped,
        ProcStatus::Launching,
        ProcStatus::Building,
        ProcStatus::Pulling,
        ProcStatus::Stopping,
    ] {
        let n = count(status);
        if n > 0 {
            parts.push((format!("{n} {}", status.as_str()), status_code(status)));
        }
    }
    parts.push((format!("{cpu:.1}% CPU"), MUTED));
    parts.push((format_memory(memory), MUTED));

    let plain = parts
        .iter()
        .map(|(text, _)| text.as_str())
        .collect::<Vec<_>>()
        .join(" · ");
    if plain.chars().count() + 2 > width {
        println!(
            "{dot} {}",
            paint(fit(&plain, width.saturating_sub(2)), MUTED, color)
        );
        return;
    }
    let sep = format!(" {} ", paint("·", LINE, color));
    let painted: Vec<String> = parts
        .iter()
        .map(|(text, code)| paint(text, code, color))
        .collect();
    println!("{dot} {}", painted.join(&sep));
}

fn rows(records: &[ProcessRecord], color: bool, width: usize) {
    let layout = ListLayout::new(width, records);
    if layout.compact {
        for record in records {
            for line in compact_list_row(record, color, width) {
                println!("{line}");
            }
        }
        return;
    }

    println!("{}", paint(layout.header(), HEADER, color));
    println!("{}", paint("─".repeat(layout.total()), LINE, color));
    for record in records {
        println!("{}", layout.row(record, color));
        let extras = meta(record);
        if !extras.is_empty() {
            println!(
                "{} {}",
                paint("  └", FAINT, color),
                paint(fit(&extras, layout.total().saturating_sub(4)), MUTED, color)
            );
        }
    }
}

pub fn list(records: &[ProcessRecord], color: bool) {
    if records.is_empty() {
        println!(
            "{} {}",
            paint("○", FAINT, color),
            paint("No processes yet", TITLE, color)
        );
        println!(
            "  {}",
            paint(
                fit(
                    "start one with `fe start app.js`",
                    terminal_width().saturating_sub(2)
                ),
                MUTED,
                color
            )
        );
        return;
    }
    summary(records, color, terminal_width());
    println!();
    rows(records, color, terminal_width());
}

/// Print only the process table, without the runtime summary.
pub fn print_table(records: &[ProcessRecord], color: bool) {
    if records.is_empty() {
        return;
    }
    rows(records, color, terminal_width());
}

/// The modules of one app, for `fe module`.
pub fn modules(record: &ProcessRecord, color: bool) {
    println!(
        "{} {}",
        paint(&record.name, TITLE, color),
        paint("modules", MUTED, color)
    );
    if record.modules.is_empty() {
        println!();
        println!("  {}", paint("no modules", MUTED, color));
        return;
    }
    println!();
    let width = |values: Vec<String>, header: &str| {
        values
            .iter()
            .map(|value| value.chars().count())
            .max()
            .unwrap_or(0)
            .max(header.chars().count())
    };
    let name_width = width(
        record
            .modules
            .iter()
            .map(|module| module.name.clone())
            .collect(),
        "MODULE",
    );
    let script_width = width(
        record
            .modules
            .iter()
            .map(|module| module.script.clone())
            .collect(),
        "SCRIPT",
    );
    let args_width = width(
        record
            .modules
            .iter()
            .map(|module| module.args.join(" "))
            .collect(),
        "ARGS",
    );
    println!(
        "  {}  {}  {}  {}  {}  {}",
        paint(format!("{:<name_width$}", "MODULE"), FAINT, color),
        paint(format!("{:<5}", "STATE"), FAINT, color),
        paint(format!("{:<10}", "STATUS"), FAINT, color),
        paint(format!("{:<script_width$}", "SCRIPT"), FAINT, color),
        paint(format!("{:<args_width$}", "ARGS"), FAINT, color),
        paint("ENV", FAINT, color),
    );
    for module in &record.modules {
        let env = if module.env.is_empty() {
            "—".to_string()
        } else {
            module
                .env
                .iter()
                .map(|(key, value)| format!("{key}={value}"))
                .collect::<Vec<_>>()
                .join(" ")
        };
        let args = if module.args.is_empty() {
            "—".to_string()
        } else {
            module.args.join(" ")
        };
        println!(
            "  {:<name_width$}  {:<5}  {:<10}  {:<script_width$}  {:<args_width$}  {}",
            module.name,
            if module.enabled { "on" } else { "off" },
            module.status,
            module.script,
            args,
            paint(&env, MUTED, color),
            name_width = name_width,
            script_width = script_width,
            args_width = args_width,
        );
    }
}

pub fn hint(text: &str, color: bool) {
    // Wrap instead of overrunning a narrow terminal; continuation lines keep
    // the same indentation as the text.
    for (index, line) in wrap_value(text, terminal_width().saturating_sub(4))
        .iter()
        .enumerate()
    {
        if index == 0 {
            println!(
                "{} {}",
                paint("  ›", FAINT, color),
                paint(line, MUTED, color)
            );
        } else {
            println!("    {}", paint(line, MUTED, color));
        }
    }
}

/// The keys `fe set` accepts: the current value, and the default when unset.
/// A changed value is highlighted; the description is dropped on narrow
/// terminals so the keys and values always fit.
pub fn settings(rows: &[(&str, String, bool, &str)], color: bool) {
    println!(
        "{} {}",
        paint("fe set", TITLE, color),
        paint("<key> <value>", MUTED, color)
    );
    println!();
    let key_width = rows
        .iter()
        .map(|(key, ..)| key.chars().count())
        .max()
        .unwrap_or(0);
    let value_width = rows
        .iter()
        .map(|(_, value, ..)| value.chars().count())
        .max()
        .unwrap_or(0);
    let desc_width = rows
        .iter()
        .map(|(.., description)| description.chars().count())
        .max()
        .unwrap_or(0);
    let width = terminal_width();
    let show_desc = width >= key_width + value_width + desc_width + 6;
    // Too narrow for a key and a value on one line: put the value below.
    let stacked = width < key_width + value_width + GAP.len() + 2;
    for (key, value, is_set, description) in rows {
        let key = paint(format!("{key:<key_width$}"), FAINT, color);
        let code = if *is_set { ACCENT } else { MUTED };
        if show_desc {
            println!(
                "  {key}{GAP}{}{GAP}{}",
                paint(format!("{value:<value_width$}"), code, color),
                paint(description, MUTED, color)
            );
        } else if stacked {
            println!("  {key}");
            println!("    {}", paint(value, code, color));
        } else {
            println!("  {key}{GAP}{}", paint(value, code, color));
        }
    }
    println!();
    let width = terminal_width();
    let text = if width >= 90 {
        "changed values are highlighted · `fe get <key>` reads one · `fe unset <key>` restores the default"
    } else {
        "`fe unset <key>` restores the default"
    };
    hint(&fit(text, width.saturating_sub(4)), color);
}

/// Report the apps a command changed, in the same table as `fe list`.
pub fn changed(verb: &str, records: &[ProcessRecord], color: bool) {
    if records.is_empty() {
        println!("{} {verb} no processes", paint("○", FAINT, color));
        return;
    }
    println!(
        "{} {}",
        paint("✓", GREEN, color),
        paint(
            format!("{verb} {} {}", records.len(), process_word(records.len())),
            TITLE,
            color
        )
    );
    println!();
    print_table(records, color);
    println!();
    hint("`fe describe <name>` shows every field.", color);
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
        "{} {}",
        paint("✓", GREEN, color),
        paint(
            format!(
                "Deleted {} {}: {}",
                records.len(),
                process_word(records.len()),
                names.join(", ")
            ),
            TITLE,
            color
        )
    );
}

pub fn started(records: &[ProcessRecord], color: bool) {
    if records.is_empty() {
        return;
    }
    done(
        format!("Started {} {}", records.len(), process_word(records.len())),
        color,
    );
    println!();
    let gutter = paint("  └", FAINT, color);
    let detail = |text: String| {
        println!("{gutter} {}", paint(text, MUTED, color));
    };
    let name_width = records
        .iter()
        .map(|record| record.name.chars().count())
        .max()
        .unwrap_or(0);
    for record in records {
        let dot = paint("●", status_code(record.status), color);
        let name = paint(format!("{:<name_width$}", record.name), "1", color);
        let status = paint(record.status.as_str(), status_code(record.status), color);
        println!(
            "{dot} {name}{GAP}{status}{GAP}{} {}{GAP}{} {}",
            paint("id", FAINT, color),
            paint(record.id, ACCENT, color),
            paint("pid", FAINT, color),
            paint(pid(record), MUTED, color),
        );
        if let Some(compose) = &record.compose {
            let file = if compose.file.trim().is_empty() {
                "compose file".to_string()
            } else {
                compose.file.clone()
            };
            detail(format!("compose {file}"));
        } else if record.containers.len() == 1 {
            detail(format!("container {}", record.containers[0].image));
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
            detail(format!(
                "group of {} containers: {}",
                record.containers.len(),
                images.join(", ")
            ));
        } else if !record.script.is_empty() {
            detail(record.script.clone());
        }
        // The container or compose line above already says what runs.
        let extras = meta(record);
        if !extras.is_empty() && record.containers.is_empty() && record.compose.is_none() {
            detail(extras);
        }
    }
    println!();
    hint(
        "`fe logs <name>` follows output · `fe describe <name>` shows every field.",
        color,
    );
}

/// One line for the health of an app in `fe describe`.
fn health_line(health: &ferrite_proto::record::HealthReport) -> String {
    let mut text = format!("{} · {}", health.status.as_str(), health.target);
    text.push_str(&format!(" · {} checks", health.checks));
    if health.restarts > 0 {
        text.push_str(&format!(" · {} restarts", health.restarts));
    }
    if health.status == ferrite_proto::record::HealthStatus::Unhealthy {
        if let Some(detail) = &health.detail {
            text.push_str(&format!(" · {detail}"));
        }
    }
    text
}

pub fn describe(records: &[ProcessRecord], color: bool) {
    for (index, record) in records.iter().enumerate() {
        if index > 0 {
            println!();
        }
        let status = format!("● {}", status_text(record));
        println!(
            "{}  {}",
            paint(&record.name, TITLE, color),
            paint(&status, status_code(record.status), color)
        );
        println!(
            "{}",
            paint(
                "─".repeat((record.name.chars().count() + 2 + status.chars().count()).min(60)),
                LINE,
                color
            )
        );
        let extras = meta(record);
        if !extras.is_empty() {
            println!(
                "{} {}",
                paint("  └", FAINT, color),
                paint(&extras, MUTED, color)
            );
        }
        println!();

        // A plain two-column list sizes itself to the content: no border that
        // can outrun the columns, no stretch across a wide terminal.
        let mut rows: Vec<(String, String, Option<&'static str>)> = Vec::new();
        macro_rules! push {
            ($key:expr, $value:expr $(,)?) => {
                rows.push(($key.to_string(), $value.to_string(), None));
            };
            ($key:expr, $value:expr, $code:expr $(,)?) => {
                rows.push(($key.to_string(), $value.to_string(), Some($code)));
            };
        }
        push!("id", record.id.to_string(), TITLE);
        push!("name", record.name.clone());
        push!("namespace", record.namespace.clone());
        push!("status", status, status_code(record.status));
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
        if let Some(at) = record.next_restart_at {
            let left = (at - ferrite_proto::util::now_ms()).max(0) as u64;
            push!(
                "next restart",
                format!(
                    "in {} ({})",
                    format_countdown(left),
                    ferrite_proto::util::format_clock(at)
                ),
            );
        }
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
        if let Some(health) = &record.health {
            push!("health check", health_line(health));
        }
        if !record.pre_start_tasks.is_empty() {
            push!("pre-start tasks", task_lines(&record.pre_start_tasks));
        }
        if !record.post_tasks.is_empty() {
            push!("post-start tasks", task_lines(&record.post_tasks));
        }
        if !record.cron_tasks.is_empty() {
            push!("cron tasks", task_lines(&record.cron_tasks));
        }
        push!("user", record.user.clone().unwrap_or_else(|| "N/A".into()));
        if let Some(code) = record.exit_code {
            push!("last exit code", code.to_string());
        }
        if let Some(signal) = &record.exit_signal {
            push!("last signal", signal.clone());
        }
        push!("module", record.module.to_string());
        if !record.modules.is_empty() {
            let text = record
                .modules
                .iter()
                .map(|m| {
                    format!(
                        "{} ({}, {})",
                        m.name,
                        if m.enabled { "on" } else { "off" },
                        m.status
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            push!("modules", text);
        }
        if !record.env.is_empty() {
            let env = record
                .env
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("\n");
            push!("env", env);
        }
        let width = terminal_width();
        // Leave at least 8 columns for the value; cut long labels on very
        // narrow terminals so every line still fits.
        let field_width = rows
            .iter()
            .map(|(key, _, _)| key.chars().count())
            .max()
            .unwrap_or(0)
            .min(width.saturating_sub(12).max(8));
        let value_width = width.saturating_sub(field_width + 4).max(8);
        for (key, value, code) in &rows {
            let mut wrapped = wrap_value(value, value_width);
            let first = wrapped.remove(0);
            println!(
                "  {}  {}",
                paint(
                    format!("{:<field_width$}", fit(key, field_width)),
                    FAINT,
                    color
                ),
                styled(&first, *code, color)
            );
            for line in wrapped {
                println!("  {:<field_width$}  {}", "", styled(&line, *code, color));
            }
        }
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
        let layout = ListLayout::new(70, &records);

        assert!(!layout.compact);
        assert!(layout.total() <= 70);
        assert!(layout.name < records[0].name.chars().count());
        assert_eq!(layout.header().chars().count(), layout.total());

        let row = layout.row(&records[0], false);
        assert_eq!(row.chars().count(), layout.total());
        assert!(row.contains('…'));
    }

    #[test]
    fn list_layout_stays_tight_on_a_wide_terminal() {
        let records = [record("api", ProcStatus::Online)];
        let layout = ListLayout::new(140, &records);

        assert!(!layout.compact);
        assert!(layout.total() < 70);
        assert_eq!(layout.header().chars().count(), layout.total());
        assert!(!layout.header().ends_with(' '));
        assert!(!layout.row(&records[0], false).ends_with(' '));
    }

    #[test]
    fn list_compacts_below_the_table_minimum() {
        let records = [record("api", ProcStatus::Online)];
        let layout = ListLayout::new(40, &records);

        assert!(layout.compact);
        let lines = compact_list_row(&records[0], false, 40);
        assert_eq!(
            lines.len(),
            2,
            "a plain app takes one name line and one detail line"
        );
        for line in lines {
            assert!(
                line.chars().count() <= 40,
                "line `{line}` exceeded terminal"
            );
        }
    }
}
