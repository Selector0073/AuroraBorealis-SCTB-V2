use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::Line,
    widgets::{Block, Borders, Clear, Paragraph, Wrap},
};

use crate::{app::App, validators::FormState};

pub(super) fn render_server_form(frame: &mut Frame, app: &mut App, area: Rect, form: &FormState) {
    let labels = [
        "Name",
        "Host / IP",
        "SSH port",
        "SSH user",
        "Private key path",
    ];
    let steps = [
        "Registration steps",
        "1. Validate required fields, host/user syntax, port, and duplicate host/port.",
        "2. Simulate opening an SSH connection (no network request).",
        "3. Simulate an Aurora agent check (no command is sent).",
        "4. Add the profile to this session only; it is not saved to disk.",
    ];
    let width = 60.min(area.width.saturating_sub(4));
    let status_rows = usize::from(app.registration_status.is_some()) * 2;
    let info_rows = 3 + steps.len() + status_rows;
    let error_rows = wrapped_rows(form.error.as_deref(), width);
    let height = (info_rows + labels.len() + 2 + error_rows + 2)
        .min(area.height.saturating_sub(2) as usize) as u16;
    let popup = centered_popup(area, width, height);
    app.form_area = Some(popup);

    let block = Block::default()
        .title("Register SSH server")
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
            "Mock demo only: no SSH connection or persistent save is performed.",
            Style::default().fg(Color::Gray),
        ),
        Line::raw(""),
    ];
    lines.extend(
        steps
            .iter()
            .map(|step| Line::styled(*step, Style::default().fg(Color::Gray))),
    );
    if let Some(status) = &app.registration_status {
        lines.push(Line::styled(
            format!("[in progress] {status}"),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ));
        lines.push(Line::raw(""));
    }
    for (index, (label, value)) in labels.iter().zip(&form.fields).enumerate() {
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
