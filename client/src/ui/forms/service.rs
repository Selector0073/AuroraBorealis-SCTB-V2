use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::Line,
    widgets::{Block, Borders, Clear, Paragraph, Wrap},
};

use crate::{app::App, validators::FormState};

pub(super) fn render_service_form(frame: &mut Frame, app: &mut App, area: Rect, form: &FormState) {
    let labels = [
        "Server",
        "Service name",
        "Run as user",
        "Working directory",
        "Start command",
        "Restart delay (sec)",
        "Memory limit (MB, 0 = none)",
    ];
    let steps = [
        "Service creation steps",
        "1. Validate the selected server and service settings.",
        "2. Send the create_service request to the agent over SSH.",
        "3. The agent creates and starts the systemd unit; then the client saves its record locally.",
    ];
    let width = 60.min(area.width.saturating_sub(4));
    let status_rows = usize::from(app.service_status.is_some()) * 2;
    let info_rows = 3 + steps.len() + status_rows;
    let error_rows = wrapped_rows(form.error.as_deref(), width);
    let height = (info_rows + labels.len() + 2 + error_rows + 2)
        .min(area.height.saturating_sub(2) as usize) as u16;
    let popup = centered_popup(area, width, height);
    app.form_area = Some(popup);

    let block = Block::default()
        .title("Create systemd service")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Cyan));
    let inner = block.inner(popup);
    let fields_y = inner.y.saturating_add(info_rows as u16);
    app.form_fields_area = Some(Rect::new(
        inner.x,
        fields_y,
        inner.width,
        labels.len() as u16,
    ));
    app.form_save_area = Some(Rect::new(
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
            "Creates and starts a systemd unit on the selected host.",
            Style::default().fg(Color::Gray),
        ),
        Line::raw(""),
    ];
    lines.extend(
        steps
            .iter()
            .map(|step| Line::styled(*step, Style::default().fg(Color::Gray))),
    );
    if let Some(status) = &app.service_status {
        lines.push(Line::styled(
            format!("[in progress] {status}"),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ));
        lines.push(Line::raw(""));
    }
    for (index, (label, value)) in labels.iter().zip(&form.fields).enumerate() {
        let value = if index == 0 {
            value
                .parse::<usize>()
                .ok()
                .and_then(|server| app.profiles.get(server))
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

fn field_line(index: usize, label: &str, value: &str, active: usize) -> Line<'static> {
    let marker = if index == active { ">" } else { " " };
    let style = if index == active {
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::White)
    };
    Line::styled(format!("{marker} {label}: {value}"), style)
}

fn centered_popup(area: Rect, width: u16, height: u16) -> Rect {
    Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    )
}

fn wrapped_rows(error: Option<&str>, width: u16) -> usize {
    error.map_or(0, |text| {
        text.chars()
            .count()
            .div_ceil(width.saturating_sub(6).max(1) as usize)
    })
}
