use crate::{
    app::{App, SERVERS},
    ui::components::panel,
};
use ratatui::{
    Frame,
    layout::{Constraint, Rect},
    style::{Color, Modifier, Style},
    widgets::{Cell, Row, Table},
};

pub(super) fn render_servers(frame: &mut Frame, app: &mut App, area: Rect) {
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
