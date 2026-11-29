use ratatui::{
    style::{Color, Style},
    widgets::{Block, Borders},
};

pub(super) fn panel(title: &'static str) -> Block<'static> {
    Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::DarkGray))
}
