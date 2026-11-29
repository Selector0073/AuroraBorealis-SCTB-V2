use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph, Wrap},
};

use crate::{
    app::{App, MetricTarget, Page},
    forms::{FormKind, FormState},
};

mod pages;

pub(crate) fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    app.list_area = None;
    app.popup_actions_area = None;
    app.form_fields_area = None;
    app.form_save_area = None;
    if area.width < 76 || area.height < 22 {
        frame.render_widget(
            Paragraph::new("Terminal too small. Resize to at least 76 x 22.")
                .style(Style::default().fg(Color::Gray))
                .alignment(ratatui::layout::Alignment::Center),
            area,
        );
        return;
    }

    let root = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(1), Constraint::Length(1)])
        .split(area);
    let body = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(22), Constraint::Min(40)])
        .split(root[0]);
    render_sidebar(frame, app, body[0]);
    render_page(frame, app, body[1]);
    render_footer(frame, root[1], app);
    if let Some(form) = app.form.clone() {
        render_form(frame, app, area, &form);
    } else if let Some(target) = app.popup_target.clone() {
        render_action_popup(frame, app, area, &target);
    }
}

fn render_form(frame: &mut Frame, app: &mut App, area: Rect, form: &FormState) {
    let labels = form.labels();
    let extra_height = if form.kind == FormKind::Server { 14 } else { 8 };
    let width = 60.min(area.width.saturating_sub(4));
    let error_lines = form
        .error
        .as_ref()
        .map(|error| {
            error
                .chars()
                .count()
                .div_ceil(width.saturating_sub(6).max(1) as usize)
        })
        .unwrap_or(0);
    let height = (labels.len() as u16 + extra_height + error_lines.saturating_sub(1) as u16)
        .min(area.height.saturating_sub(2));
    let popup = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    );
    let title = match form.kind {
        FormKind::Server => "Register SSH server",
        FormKind::Service => "Create systemd service",
    };
    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Cyan));
    let inner = block.inner(popup);
    let fields_y = inner.y.saturating_add(3);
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
            match form.kind {
                FormKind::Server => {
                    "Mock demo only: no SSH connection or persistent save is performed."
                }
                FormKind::Service => "Creates and starts a systemd unit on the selected host.",
            },
            Style::default().fg(Color::Gray),
        ),
        Line::raw(""),
    ];
    if form.kind == FormKind::Server {
        lines.push(Line::styled(
            "Mock registration steps",
            Style::default().fg(Color::Gray),
        ));
        lines.push(Line::styled(
            "1. Validate the fields and check for duplicate host/port.",
            Style::default().fg(Color::Gray),
        ));
        lines.push(Line::styled(
            "2. Simulate opening an SSH connection (no network request).",
            Style::default().fg(Color::Gray),
        ));
        lines.push(Line::styled(
            "3. Simulate an Aurora agent check (no command is sent).",
            Style::default().fg(Color::Gray),
        ));
        lines.push(Line::styled(
            "4. Add the profile to this session only; it is not saved to disk.",
            Style::default().fg(Color::Gray),
        ));
        if let Some(status) = &app.registration_status {
            lines.push(Line::styled(
                format!("● {status}"),
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ));
            lines.push(Line::raw(""));
        }
    }
    for (index, (label, value)) in labels.iter().zip(&form.fields).enumerate() {
        let displayed = if form.kind == FormKind::Service && index == 0 {
            value
                .parse::<usize>()
                .ok()
                .and_then(|server| app.profiles.get(server))
                .map(|profile| profile.name.as_str())
                .unwrap_or("Select a server")
        } else {
            value.as_str()
        };
        let marker = if index == form.active { ">" } else { " " };
        let style = if index == form.active {
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::White)
        };
        lines.push(Line::styled(
            format!("{marker} {label}: {displayed}"),
            style,
        ));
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

fn render_action_popup(frame: &mut Frame, app: &mut App, area: Rect, target: &MetricTarget) {
    let width = 46.min(area.width.saturating_sub(4));
    let height = 8.min(area.height.saturating_sub(4));
    let popup = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    );
    let block = Block::default()
        .title(format!("{}: {}", target.kind, target.name))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Cyan));
    let inner = block.inner(popup);
    app.popup_actions_area = Some(Rect::new(
        inner.x,
        inner.y.saturating_add(2),
        inner.width,
        2,
    ));

    let action = |index: usize, label: &'static str| {
        let marker = if app.popup_selected == index {
            "> "
        } else {
            "  "
        };
        let style = if app.popup_selected == index {
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::White)
        };
        Line::styled(format!("{marker}{label}"), style)
    };
    let content = Paragraph::new(vec![
        Line::raw("Choose an action"),
        Line::raw(""),
        action(0, "View metrics"),
        action(1, "Close"),
    ])
    .block(block);

    frame.render_widget(Clear, popup);
    frame.render_widget(content, popup);
}

fn render_sidebar(frame: &mut Frame, app: &mut App, area: Rect) {
    app.nav_area = area;
    let mut lines = vec![Line::styled("WORKSPACE", Style::default().fg(Color::Gray))];
    for page in Page::ALL {
        let active = page == app.page;
        let marker = if active { "> " } else { "  " };
        let style = if active {
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::White)
        };
        lines.push(Line::from(vec![
            Span::styled(format!("{marker}{}", page.title()), style),
            Span::styled(
                format!("  {}", page.shortcut()),
                Style::default().fg(Color::Gray),
            ),
        ]));
    }
    lines.push(Line::raw(""));
    lines.push(Line::styled("CONNECTED", Style::default().fg(Color::Gray)));
    lines.push(Line::raw("* 3 servers"));
    lines.push(Line::styled(
        "Last sync: just now",
        Style::default().fg(Color::Gray),
    ));
    frame.render_widget(Paragraph::new(lines), area);
}

fn render_page(frame: &mut Frame, app: &mut App, area: Rect) {
    pages::render_page(frame, app, area);
}

fn render_footer(frame: &mut Frame, area: Rect, app: &App) {
    let mut text = if app.show_help {
        "1-5 navigate | Up/Down select | Enter actions | ? close help | q quit".to_string()
    } else {
        let add = if matches!(app.page, Page::Servers | Page::Services) {
            "   a add"
        } else {
            ""
        };
        format!("1-5 navigate   Up/Down select   Enter actions{add}   ? help   q quit")
    };
    if let Some(notice) = &app.notice {
        text.push_str("   |   ");
        text.push_str(notice);
    }
    frame.render_widget(
        Paragraph::new(text).style(Style::default().fg(Color::Gray)),
        area,
    );
}
