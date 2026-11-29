use crate::{app::App, ui::components::panel};
use ratatui::{
    Frame,
    layout::{Constraint, Rect},
    style::{Color, Modifier, Style},
    widgets::{Row, Table},
};

pub(super) fn render_services(frame: &mut Frame, app: &mut App, area: Rect) {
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
