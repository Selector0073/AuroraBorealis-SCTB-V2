use super::activity::render_activity;
use crate::app::SERVERS;
use crate::ui::components::panel;
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::Line,
    widgets::{Paragraph, Row, Table},
};

pub(super) fn render_overview(frame: &mut Frame, area: Rect) {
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
