use crate::{
    app::{App, SERVERS},
    ui::components::panel,
};
use ratatui::{
    Frame,
    layout::{Constraint, Rect},
    style::{Color, Modifier, Style},
    symbols::Marker,
    widgets::{Axis, Block, Borders, Chart, Dataset, GraphType, Row, Table},
};

pub(super) fn render_metrics(frame: &mut Frame, app: &mut App, area: Rect) {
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
