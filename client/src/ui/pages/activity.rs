use crate::ui::components::panel;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Style},
    text::{Line, Span},
    widgets::Paragraph,
};

pub(super) fn render_activity(frame: &mut Frame, area: Rect) {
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
