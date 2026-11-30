use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::Line,
    widgets::{Block, Borders, Clear, Paragraph, Wrap},
};

use crate::ui::components::{centered_popup, field_line, wrapped_rows};
use crate::{backend::ServerProfile, validators::FormState};

pub(super) fn render_service_form(
    frame: &mut Frame,
    area: Rect,
    form: &FormState,
    profiles: &[ServerProfile],
    form_area: &mut Option<Rect>,
    form_fields_area: &mut Option<Rect>,
    form_save_area: &mut Option<Rect>,
) {
    let labels = [
        "Server",
        "Service name",
        "Run as user",
        "Working directory",
        "Start command",
        "Restart delay (sec)",
        "Memory limit (MiB, 0 = none)",
    ];
    let steps = [
        "Service creation steps",
        "1. Validate the selected server and service settings.",
        "2. Remote service creation is unavailable until the client transport and agent API are defined.",
        "3. No remote command is sent by this client.",
    ];
    let width = 60.min(area.width.saturating_sub(4));
    let info_rows = 3 + steps.len();
    let error_rows = wrapped_rows(form.error.as_deref(), width);
    let height = (info_rows + labels.len() + 2 + error_rows + 2)
        .min(area.height.saturating_sub(2) as usize) as u16;
    let popup = centered_popup(area, width, height);
    *form_area = Some(popup);

    let block = Block::default()
        .title("Create systemd service")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Cyan));
    let inner = block.inner(popup);
    let fields_y = inner.y.saturating_add(info_rows as u16);
    *form_fields_area = Some(Rect::new(
        inner.x,
        fields_y,
        inner.width,
        labels.len() as u16,
    ));
    *form_save_area = Some(Rect::new(
        inner.x,
        fields_y.saturating_add(labels.len() as u16 + 1),
        inner.width,
        1,
    ));

    let mut lines = vec![
        Line::styled(
            "Tab/Enter: next field   Backspace: edit   Esc: cancel",
            Style::default().fg(Color::Gray),
        ),
        Line::styled(
            "The request is validated locally; remote creation is currently unavailable.",
            Style::default().fg(Color::Gray),
        ),
        Line::raw(""),
    ];
    lines.extend(
        steps
            .iter()
            .map(|step| Line::styled(*step, Style::default().fg(Color::Gray))),
    );
    for (index, (label, value)) in labels.iter().zip(&form.fields).enumerate() {
        let value = if index == 0 {
            value
                .parse::<usize>()
                .ok()
                .and_then(|server| profiles.get(server))
                .map(|profile| profile.name.as_str())
                .unwrap_or("Select a server")
        } else {
            value.as_str()
        };
        lines.push(field_line(index, label, value, form.active));
    }
    lines.push(Line::raw(""));
    lines.push(Line::styled(
        "[ Save ]",
        Style::default()
            .fg(Color::Green)
            .add_modifier(Modifier::BOLD),
    ));
    if let Some(error) = &form.error {
        lines.push(Line::styled(
            error.as_str(),
            Style::default().fg(Color::Red),
        ));
    }

    frame.render_widget(Clear, popup);
    frame.render_widget(
        Paragraph::new(lines).wrap(Wrap { trim: true }).block(block),
        popup,
    );
}
