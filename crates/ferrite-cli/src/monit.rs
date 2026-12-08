//! `fe monit` interactive dashboard.

use std::time::{Duration, Instant};

use anyhow::Result;
use ferrite_api::{Event, Subscription};
use ferrite_proto::record::{ProcStatus, ProcessRecord};
use ratatui::crossterm::event::{self, Event as CtEvent, KeyCode, KeyEventKind};
use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{
    Block, Borders, Cell as TCell, Paragraph, Row as TRow, Sparkline, Table as TTable, Wrap,
};
use ratatui::Frame;

use crate::Global;

fn status_style(status: ProcStatus) -> Style {
    let color = match status {
        ProcStatus::Online => Color::Green,
        ProcStatus::Errored => Color::Red,
        ProcStatus::Launching | ProcStatus::Stopping => Color::Yellow,
        ProcStatus::Stopped => Color::DarkGray,
        ProcStatus::OneLaunchStatus => Color::Cyan,
    };
    Style::default().fg(color)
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
                                    let _ = client.delete(vec![record.id.to_string()]).await;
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

    let title = Paragraph::new(Line::from(format!(
        " Ferrite monit — {} process(es) • daemon {} ",
        records.len(),
        "connected"
    )))
    .block(Block::default().borders(Borders::ALL));
    frame.render_widget(title, chunks[0]);

    let header = TRow::new(vec![
        "id", "name", "pid", "uptime", "↺", "status", "cpu", "mem",
    ])
    .style(Style::default().add_modifier(Modifier::BOLD));
    let rows: Vec<TRow> = records
        .iter()
        .enumerate()
        .map(|(index, record)| {
            let marker = if index == selected { "▸ " } else { "" };
            TRow::new(vec![
                TCell::from(record.id.to_string()),
                TCell::from(format!("{marker}{}", record.name)),
                TCell::from(
                    record
                        .pid
                        .map(|p| p.to_string())
                        .unwrap_or_else(|| "-".into()),
                ),
                TCell::from(record.uptime_text()),
                TCell::from(record.restart_count.to_string()),
                TCell::from(record.status.as_str()).style(status_style(record.status)),
                TCell::from(format!("{:.0}%", record.cpu)),
                TCell::from(record.memory_text()),
            ])
        })
        .collect();
    let widths = [
        Constraint::Length(4),
        Constraint::Min(12),
        Constraint::Length(8),
        Constraint::Length(8),
        Constraint::Length(4),
        Constraint::Length(12),
        Constraint::Length(6),
        Constraint::Length(9),
    ];
    let table = TTable::new(rows, widths)
        .header(header)
        .block(Block::default().borders(Borders::ALL).title(" processes "));
    frame.render_widget(table, chunks[1]);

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
                .block(Block::default().borders(Borders::ALL).title(format!(
                    " {} cpu (last {}) ",
                    record.name,
                    cpu.len()
                )))
                .data(&cpu)
                .style(Style::default().fg(Color::Cyan)),
            spark_chunks[0],
        );
        frame.render_widget(
            Sparkline::default()
                .block(Block::default().borders(Borders::ALL).title(format!(
                    " memory ({} MB live) ",
                    record.memory / (1024 * 1024)
                )))
                .data(&mem)
                .style(Style::default().fg(Color::Magenta)),
            spark_chunks[1],
        );
    } else {
        frame.render_widget(
            Paragraph::new("no process selected")
                .block(Block::default().borders(Borders::ALL).title(" metrics ")),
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
            .block(Block::default().borders(Borders::ALL).title(" logs "))
            .wrap(Wrap { trim: false }),
        chunks[3],
    );

    frame.render_widget(
        Paragraph::new(" ↑/↓ select   r restart   s stop   d delete   q quit "),
        chunks[4],
    );
}
