use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    symbols::Marker,
    text::{Line, Span},
    widgets::{Axis, Block, Borders, Cell, Chart, Dataset, GraphType, Paragraph, Row, Table},
};

use crate::app::{App, Page, SERVERS};

pub(super) fn render_page(frame: &mut Frame, app: &mut App, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(1)])
        .split(area);
    let (subtitle, title) = match app.page {
        Page::Overview => (
            "Here is what is happening across your infrastructure.",
            "Good evening, Alex",
        ),
        Page::Servers => (
            "Connected hosts. Press a to register an SSH agent.",
            "Servers",
        ),
        Page::Services => (
            "Managed by the remote systemd agent. Press a to add.",
            "Services",
        ),
        Page::Activity => (
            "A timeline of changes across your infrastructure.",
            "Activity",
        ),
        Page::Metrics => (
            "Select a server or service and press Enter to view its metrics.",
            "Metrics",
        ),
    };
    frame.render_widget(
        Paragraph::new(vec![
            Line::styled(
                title,
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
            Line::styled(subtitle, Style::default().fg(Color::Gray)),
        ]),
        chunks[0],
    );

    match app.page {
        Page::Overview => render_overview(frame, chunks[1]),
        Page::Servers => render_servers(frame, app, chunks[1]),
        Page::Services => render_services(frame, app, chunks[1]),
        Page::Activity => render_activity(frame, chunks[1]),
        Page::Metrics => render_metrics(frame, app, chunks[1]),
    }
}

fn panel(title: &'static str) -> Block<'static> {
    Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::DarkGray))
}

fn render_overview(frame: &mut Frame, area: Rect) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(5), Constraint::Min(10)])
        .split(area);
    let cards = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(34),
            Constraint::Percentage(33),
            Constraint::Percentage(33),
        ])
        .split(rows[0]);
    let stats = [
        ("SERVERS ONLINE", "2 / 3", Color::Green),
        ("ACTIVE SERVICES", "4", Color::Cyan),
        ("ALERTS TODAY", "1", Color::Yellow),
    ];
    for (area, (label, value, color)) in cards.iter().zip(stats) {
        frame.render_widget(
            Paragraph::new(vec![
                Line::styled(label, Style::default().fg(Color::Gray)),
                Line::styled(
                    value,
                    Style::default().fg(color).add_modifier(Modifier::BOLD),
                ),
            ])
            .block(panel("")),
            *area,
        );
    }
    let recent = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(57), Constraint::Percentage(43)])
        .split(rows[1]);
    let server_rows = SERVERS
        .iter()
        .take(3)
        .map(|s| Row::new(vec![s.name, s.address, s.status]));
    frame.render_widget(
        Table::new(
            server_rows,
            [
                Constraint::Percentage(48),
                Constraint::Percentage(32),
                Constraint::Percentage(20),
            ],
        )
        .header(Row::new(["SERVER", "ADDRESS", "STATUS"]).style(Style::default().fg(Color::Cyan)))
        .block(panel("SERVERS")),
        recent[0],
    );
    render_activity(frame, recent[1]);
}

fn render_servers(frame: &mut Frame, app: &mut App, area: Rect) {
    let block = panel("SERVERS");
    let inner = block.inner(area);
    app.list_area = Some(inner);
    app.list_start_y = inner.y.saturating_add(1);
    let mut rows = SERVERS
        .iter()
        .enumerate()
        .map(|(index, server)| {
            let style = if index == app.selected {
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };
            Row::new(vec![
                Cell::from(server.name),
                Cell::from(format!("{}%", server.cpu)),
                Cell::from(format!("{}%", server.memory)),
                Cell::from(format!("{}%", server.disk)),
                Cell::from(server.status),
            ])
            .style(style)
        })
        .collect::<Vec<_>>();
    for (index, server) in app.profiles.iter().enumerate() {
        let selected = SERVERS.len() + index == app.selected;
        let style = if selected {
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
        };
        rows.push(
            Row::new(vec![
                Cell::from(server.name.as_str()),
                Cell::from("-"),
                Cell::from("-"),
                Cell::from("-"),
                Cell::from("Connected"),
            ])
            .style(style),
        );
    }
    let table = Table::new(
        rows,
        [
            Constraint::Length(18),
            Constraint::Length(7),
            Constraint::Length(7),
            Constraint::Length(7),
            Constraint::Min(12),
        ],
    )
    .header(
        Row::new(["SERVER", "CPU", "RAM", "DISK", "STATUS"])
            .style(Style::default().fg(Color::Cyan)),
    )
    .block(block);
    frame.render_widget(table, area);
}

fn render_services(frame: &mut Frame, app: &mut App, area: Rect) {
    let block = panel("SERVICES");
    let inner = block.inner(area);
    app.list_area = Some(inner);
    app.list_start_y = inner.y.saturating_add(1);
    let rows = app.services.iter().enumerate().map(|(index, service)| {
        let style = if index == app.selected {
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
        };
        Row::new(vec![
            service.name.as_str(),
            service.server.as_str(),
            service.domain.as_str(),
            service.status.as_str(),
        ])
        .style(style)
    });
    let table = Table::new(
        rows,
        [
            Constraint::Length(12),
            Constraint::Length(16),
            Constraint::Min(10),
            Constraint::Length(12),
        ],
    )
    .header(
        Row::new(["SERVICE", "SERVER", "DOMAIN", "STATUS"]).style(Style::default().fg(Color::Cyan)),
    )
    .block(block);
    frame.render_widget(table, area);
}

fn render_activity(frame: &mut Frame, area: Rect) {
    let lines = vec![
        Line::from(vec![
            Span::styled("* ", Style::default().fg(Color::Green)),
            Span::raw("website is healthy    production-eu | 2m ago"),
        ]),
        Line::from(vec![
            Span::styled("* ", Style::default().fg(Color::Yellow)),
            Span::raw("worker-01 restarted    worker-01 | 18m ago"),
        ]),
        Line::from(vec![
            Span::styled("* ", Style::default().fg(Color::Cyan)),
            Span::raw("SSL certificate renewed | 1h ago"),
        ]),
    ];
    frame.render_widget(Paragraph::new(lines).block(panel("RECENT ACTIVITY")), area);
}

fn render_metrics(frame: &mut Frame, app: &mut App, area: Rect) {
    if app.metric_target.is_none() {
        let block = panel("SELECT A SERVER OR SERVICE");
        let inner = block.inner(area);
        app.list_area = Some(inner);
        app.list_start_y = inner.y.saturating_add(1);
        let mut rows = Vec::new();
        for (index, server) in SERVERS.iter().enumerate() {
            let style = if index == app.selected {
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };
            rows.push(Row::new([server.name, "Server"]).style(style));
        }
        for (index, server) in app.profiles.iter().enumerate() {
            let selected = SERVERS.len() + index == app.selected;
            let style = if selected {
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };
            rows.push(Row::new([server.name.as_str(), "Server"]).style(style));
        }
        let service_offset = SERVERS.len() + app.profiles.len();
        for (index, service) in app.services.iter().enumerate() {
            let style = if service_offset + index == app.selected {
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };
            rows.push(Row::new([service.name.as_str(), "Service"]).style(style));
        }
        frame.render_widget(
            Table::new(
                rows,
                [Constraint::Percentage(70), Constraint::Percentage(30)],
            )
            .header(Row::new(["NAME", "TYPE"]).style(Style::default().fg(Color::Cyan)))
            .block(block),
            area,
        );
        return;
    }
    let baseline = app
        .metric_target
        .as_ref()
        .map(|target| target.metrics)
        .unwrap_or([18.0, 48.0, 34.0]);
    let cpu = [(0.0, baseline[0]), (11.0, baseline[0])];
    let memory = [(0.0, baseline[1]), (11.0, baseline[1])];
    let disk = [(0.0, baseline[2]), (11.0, baseline[2])];
    let target_name = app
        .metric_target
        .as_ref()
        .map(|target| format!("{} METRICS", target.name.to_uppercase()))
        .unwrap_or_else(|| "RESOURCE USAGE".to_string());
    let datasets = vec![
        Dataset::default()
            .name(format!(
                "CPU {:.0}%",
                cpu.last().map(|point| point.1).unwrap_or(0.0)
            ))
            .marker(Marker::Braille)
            .graph_type(GraphType::Line)
            .style(Style::default().fg(Color::Cyan))
            .data(&cpu),
        Dataset::default()
            .name(format!(
                "Memory {:.0}%",
                memory.last().map(|point| point.1).unwrap_or(0.0)
            ))
            .marker(Marker::Braille)
            .graph_type(GraphType::Line)
            .style(Style::default().fg(Color::Green))
            .data(&memory),
        Dataset::default()
            .name(format!(
                "Disk {:.0}%",
                disk.last().map(|point| point.1).unwrap_or(0.0)
            ))
            .marker(Marker::Braille)
            .graph_type(GraphType::Line)
            .style(Style::default().fg(Color::Yellow))
            .data(&disk),
    ];
    let chart = Chart::new(datasets)
        .block(Block::default().title(target_name).borders(Borders::ALL))
        .x_axis(
            Axis::default()
                .title("Time")
                .style(Style::default().fg(Color::Gray))
                .bounds([0.0, 11.0])
                .labels(["-22s", "-12s", "now"]),
        )
        .y_axis(
            Axis::default()
                .title("Usage %")
                .style(Style::default().fg(Color::Gray))
                .bounds([0.0, 100.0])
                .labels(["0", "50", "100"]),
        );
    frame.render_widget(chart, area);
}
