//! `fe monit` interactive dashboard.

use std::time::{Duration, Instant};

use anyhow::Result;
use ferrite_api::{Event, Subscription};
use ferrite_proto::record::{ProcStatus, ProcessRecord};
use ratatui::crossterm::event::{self, Event as CtEvent, KeyCode, KeyEventKind};
use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Borders, Cell as TCell, Paragraph, Row as TRow, Sparkline, Table as TTable, Wrap,
};
use ratatui::Frame;

use crate::render::{format_memory, format_uptime, process_word};
use crate::Global;

// Same tokens as the rest of the CLI (`color.rs`).
const ACCENT: Color = crate::color::ACCENT.ratatui();
const MUTED: Color = crate::color::MUTED.ratatui();
const LINE: Color = crate::color::LINE.ratatui();
const GREEN: Color = crate::color::GREEN.ratatui();
const AMBER: Color = crate::color::AMBER.ratatui();
const RED: Color = crate::color::RED.ratatui();
const BLUE: Color = crate::color::BLUE.ratatui();

fn status_style(status: ProcStatus) -> Style {
    let color = match status {
        ProcStatus::Online => GREEN,
        ProcStatus::Errored => RED,
        ProcStatus::Launching
        | ProcStatus::Building
        | ProcStatus::Pulling
        | ProcStatus::Stopping => AMBER,
        ProcStatus::Stopped => MUTED,
        ProcStatus::OneLaunchStatus => BLUE,
    };
    Style::default().fg(color)
}

fn panel(title: impl Into<String>) -> Block<'static> {
    let title = title.into();
    Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(LINE))
        .title(Line::from(Span::styled(
            format!(" {title} "),
            Style::default().fg(MUTED),
        )))
}

pub async fn run(global: &Global) -> Result<()> {
    let mut client = crate::commands::connect(global).await?;
    let mut records: Vec<ProcessRecord> = client.list_with_modules(true).await?;
    let mut bus = client.subscribe(Subscription::default()).await?;
    let mut selected = 0usize;
    let mut logs: Vec<String> = Vec::new();
    let mut last_refresh = Instant::now();

    let mut terminal = ratatui::init();
    let result: Result<()> = async {
        loop {
            if last_refresh.elapsed() >= Duration::from_secs(1) {
                if let Ok(fresh) = client.list_with_modules(true).await {
                    records = fresh;
                }
                if selected >= records.len() && !records.is_empty() {
                    selected = records.len() - 1;
                }
                last_refresh = Instant::now();
            }
            while let Ok(Some(event)) =
                tokio::time::timeout(Duration::from_millis(1), bus.next_event()).await
            {
                match event {
                    Event::LogOut { id, line, .. } | Event::LogErr { id, line, .. } => {
                        logs.push(format!("{id}| {line}"));
                    }
                    Event::Process { name, event, .. } => {
                        logs.push(format!("-- {name}: {event}"));
                    }
                    _ => {}
                }
            }
            if logs.len() > 1000 {
                let excess = logs.len() - 1000;
                logs.drain(0..excess);
            }

            terminal.draw(|frame| draw(frame, &records, selected, &logs))?;

            if event::poll(Duration::from_millis(150))? {
                if let CtEvent::Key(key) = event::read()? {
                    if key.kind == KeyEventKind::Press {
                        match key.code {
                            KeyCode::Char('q') | KeyCode::Esc => break,
                            KeyCode::Up => selected = selected.saturating_sub(1),
                            KeyCode::Down => {
                                if selected + 1 < records.len() {
                                    selected += 1;
                                }
                            }
                            KeyCode::Char('r') => {
                                if let Some(record) = records.get(selected) {
                                    let _ = client.restart(vec![record.id.to_string()]).await;
                                }
                            }
                            KeyCode::Char('s') => {
                                if let Some(record) = records.get(selected) {
                                    let _ = client.stop(vec![record.id.to_string()]).await;
                                }
                            }
                            KeyCode::Char('d') => {
                                if let Some(record) = records.get(selected) {
                                    let _ = client
                                        .delete(vec![record.id.to_string()], false, false)
                                        .await;
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        Ok(())
    }
    .await;
    ratatui::restore();
    result
}

fn draw(frame: &mut Frame, records: &[ProcessRecord], selected: usize, logs: &[String]) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(6),
            Constraint::Length(6),
            Constraint::Min(5),
            Constraint::Length(1),
        ])
        .split(frame.area());

    let online = records
        .iter()
        .filter(|record| record.status == ProcStatus::Online)
        .count();
    let cpu: f64 = records.iter().map(|record| record.cpu).sum();
    let memory: u64 = records.iter().map(|record| record.memory).sum();
    let header = Paragraph::new(vec![
        Line::from(vec![
            Span::styled(
                "Ferrite",
                Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
            ),
            Span::styled(" / runtime", Style::default().fg(MUTED)),
        ]),
        Line::from(vec![
            Span::raw(format!("{} {}", records.len(), process_word(records.len()))),
            Span::styled(" · ", Style::default().fg(MUTED)),
            Span::raw(format!("{online} online")),
            Span::styled(" · ", Style::default().fg(MUTED)),
            Span::raw(format!("{cpu:.1}% CPU")),
            Span::styled(" · ", Style::default().fg(MUTED)),
            Span::raw(format!("{} memory", format_memory(memory))),
            Span::styled(" · ", Style::default().fg(MUTED)),
            Span::styled("live", Style::default().fg(GREEN)),
        ]),
    ])
    .block(
        Block::default()
            .borders(Borders::BOTTOM)
            .border_style(Style::default().fg(LINE)),
    );
    frame.render_widget(header, chunks[0]);

    if records.is_empty() {
        frame.render_widget(
            Paragraph::new("No processes yet. Start one with `fe start app.js`.")
                .style(Style::default().fg(MUTED))
                .block(panel("Processes")),
            chunks[1],
        );
    } else {
        let header = TRow::new(vec![
            "Process", "PID", "Uptime", "Restarts", "Status", "CPU", "Memory",
        ])
        .style(Style::default().fg(MUTED).add_modifier(Modifier::BOLD));
        let rows: Vec<TRow> = records
            .iter()
            .enumerate()
            .map(|(index, record)| {
                let marker = if index == selected { "▸ " } else { "  " };
                let name_style = if index == selected {
                    Style::default().fg(ACCENT).add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                };
                TRow::new(vec![
                    TCell::from(format!("{marker}{}", record.name)).style(name_style),
                    TCell::from(
                        record
                            .pid
                            .map(|pid| pid.to_string())
                            .unwrap_or_else(|| "—".into()),
                    ),
                    TCell::from(format_uptime(record.uptime)),
                    TCell::from(record.restart_count.to_string()),
                    TCell::from(format!("● {}", record.status.as_str()))
                        .style(status_style(record.status)),
                    TCell::from(format!("{:.1}%", record.cpu)),
                    TCell::from(format_memory(record.memory)),
                ])
            })
            .collect();
        let widths = [
            Constraint::Min(18),
            Constraint::Length(8),
            Constraint::Length(10),
            Constraint::Length(9),
            Constraint::Length(10),
            Constraint::Length(7),
            Constraint::Length(10),
        ];
        let table = TTable::new(rows, widths)
            .header(header)
            .block(panel("Processes"));
        frame.render_widget(table, chunks[1]);
    }

    if let Some(record) = records.get(selected) {
        let spark_chunks = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
            .split(chunks[2]);
        let cpu: Vec<u64> = record
            .history
            .iter()
            .map(|sample| (sample.cpu * 10.0).clamp(0.0, 1000.0) as u64)
            .collect();
        let mem: Vec<u64> = record
            .history
            .iter()
            .map(|sample| sample.memory / (1024 * 1024))
            .collect();
        frame.render_widget(
            Sparkline::default()
                .block(panel(format!("{} · CPU", record.name)))
                .data(&cpu)
                .style(Style::default().fg(ACCENT)),
            spark_chunks[0],
        );
        frame.render_widget(
            Sparkline::default()
                .block(panel(format!(
                    "Memory · {} live",
                    format_memory(record.memory)
                )))
                .data(&mem)
                .style(Style::default().fg(GREEN)),
            spark_chunks[1],
        );
    } else {
        frame.render_widget(
            Paragraph::new("No process selected")
                .style(Style::default().fg(MUTED))
                .block(panel("Metrics")),
            chunks[2],
        );
    }

    let tail: Vec<Line> = logs
        .iter()
        .rev()
        .take(usize::from(chunks[3].height).saturating_sub(2))
        .rev()
        .map(|line| Line::from(line.clone()))
        .collect();
    frame.render_widget(
        Paragraph::new(tail)
            .block(panel("Output"))
            .wrap(Wrap { trim: false }),
        chunks[3],
    );

    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("↑/↓", Style::default().fg(MUTED)),
            Span::raw(" select   "),
            Span::styled("r", Style::default().fg(MUTED)),
            Span::raw(" restart   "),
            Span::styled("s", Style::default().fg(MUTED)),
            Span::raw(" stop   "),
            Span::styled("d", Style::default().fg(MUTED)),
            Span::raw(" delete   "),
            Span::styled("q", Style::default().fg(MUTED)),
            Span::raw(" quit"),
        ])),
        chunks[4],
    );
}
