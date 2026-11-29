use crossterm::event::{KeyCode, KeyModifiers, MouseButton, MouseEventKind};
use ratatui::layout::{Position, Rect};

use crate::{
    backend::{self, ServerProfile, ServiceProfile},
    forms::{self, FormKind, FormState},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Page {
    Overview,
    Servers,
    Services,
    Activity,
    Metrics,
}

impl Page {
    pub(crate) const ALL: [Page; 5] = [
        Page::Overview,
        Page::Servers,
        Page::Services,
        Page::Activity,
        Page::Metrics,
    ];

    pub(crate) fn title(self) -> &'static str {
        match self {
            Page::Overview => "Overview",
            Page::Servers => "Servers",
            Page::Services => "Services",
            Page::Activity => "Activity",
            Page::Metrics => "Metrics",
        }
    }

    pub(crate) fn shortcut(self) -> char {
        match self {
            Page::Overview => '1',
            Page::Servers => '2',
            Page::Services => '3',
            Page::Activity => '4',
            Page::Metrics => '5',
        }
    }
}

pub(crate) struct App {
    pub(crate) page: Page,
    pub(crate) selected: usize,
    pub(crate) show_help: bool,
    pub(crate) nav_area: Rect,
    pub(crate) list_area: Option<Rect>,
    pub(crate) list_start_y: u16,
    pub(crate) popup_target: Option<MetricTarget>,
    pub(crate) popup_selected: usize,
    pub(crate) popup_actions_area: Option<Rect>,
    pub(crate) metric_target: Option<MetricTarget>,
    pub(crate) profiles: Vec<ServerProfile>,
    pub(crate) services: Vec<ServiceProfile>,
    pub(crate) stored_services: Vec<ServiceProfile>,
    pub(crate) form: Option<FormState>,
    pub(crate) form_fields_area: Option<Rect>,
    pub(crate) form_save_area: Option<Rect>,
    pub(crate) notice: Option<String>,
    pub(crate) registration_status: Option<String>,
    registration_rx: Option<Receiver<RegistrationEvent>>,
}

enum RegistrationEvent {
    Status(&'static str),
    Finished(Result<(Vec<ServerProfile>, String), String>),
}

impl Default for App {
    fn default() -> Self {
        let stored_services = backend::load_services();
        let mut services = sample_services();
        services.extend(stored_services.clone());
        Self {
            page: Page::Overview,
            selected: 0,
            show_help: false,
            nav_area: Rect::default(),
            list_area: None,
            list_start_y: 0,
            popup_target: None,
            popup_selected: 0,
            popup_actions_area: None,
            metric_target: None,
            profiles: Vec::new(),
            services,
            stored_services,
            form: None,
            form_fields_area: None,
            form_save_area: None,
            notice: None,
            registration_status: None,
            registration_rx: None,
        }
    }
}

pub(crate) const SERVERS: [Server; 3] = [
    Server {
        name: "production-eu",
        address: "192.0.2.14",
        status: "Online",
        cpu: 24,
        memory: 61,
        disk: 38,
    },
    Server {
        name: "staging-us",
        address: "198.51.100.8",
        status: "Online",
        cpu: 12,
        memory: 43,
        disk: 52,
    },
    Server {
        name: "worker-01",
        address: "203.0.113.27",
        status: "Restarting",
        cpu: 87,
        memory: 78,
        disk: 64,
    },
];

pub(crate) struct Server {
    pub(crate) name: &'static str,
    pub(crate) address: &'static str,
    pub(crate) status: &'static str,
    pub(crate) cpu: u16,
    pub(crate) memory: u16,
    pub(crate) disk: u16,
}

fn sample_services() -> Vec<ServiceProfile> {
    vec![
        ServiceProfile {
            name: "website".into(),
            server: "production-eu".into(),
            domain: "aurora.example.com".into(),
            status: "Running".into(),
            cpu: 32,
            memory: 25,
            disk: 16,
        },
        ServiceProfile {
            name: "api".into(),
            server: "production-eu".into(),
            domain: "api.aurora.example.com".into(),
            status: "Running".into(),
            cpu: 22,
            memory: 38,
            disk: 10,
        },
        ServiceProfile {
            name: "preview".into(),
            server: "staging-us".into(),
            domain: "preview.example.com".into(),
            status: "Running".into(),
            cpu: 17,
            memory: 21,
            disk: 8,
        },
        ServiceProfile {
            name: "jobs".into(),
            server: "worker-01".into(),
            domain: "-".into(),
            status: "Starting".into(),
            cpu: 65,
            memory: 34,
            disk: 3,
        },
    ]
}

#[derive(Clone)]
pub(crate) struct MetricTarget {
    pub(crate) kind: &'static str,
    pub(crate) name: String,
    pub(crate) metrics: [f64; 3],
}

impl App {
    pub(crate) fn start_server_registration(&mut self, profile: ServerProfile, form: FormState) {
        let (sender, receiver) = mpsc::channel();
        let mut profiles = self.profiles.clone();
        profiles.push(profile.clone());
        self.registration_rx = Some(receiver);
        self.registration_status = Some("Mock: validating server details...".into());
        self.form = Some(form);

        thread::spawn(move || {
            for status in [
                "Mock: opening SSH connection...",
                "Mock: checking Aurora agent response...",
                "Mock: adding server to this session...",
            ] {
                let _ = sender.send(RegistrationEvent::Status(status));
                thread::sleep(Duration::from_millis(700));
            }
            let _ = sender.send(RegistrationEvent::Finished(Ok((
                profiles,
                format!("{} added for this session (mock)", profile.name),
            ))));
        });
    }

    pub(crate) fn poll_registration(&mut self) {
        let Some(receiver) = self.registration_rx.take() else {
            return;
        };
        loop {
            match receiver.try_recv() {
                Ok(RegistrationEvent::Status(status)) => {
                    self.registration_status = Some(status.into());
                }
                Ok(RegistrationEvent::Finished(Ok((profiles, message)))) => {
                    self.profiles = profiles;
                    self.form = None;
                    self.registration_status = None;
                    self.notice = Some(message);
                    return;
                }
                Ok(RegistrationEvent::Finished(Err(error))) => {
                    if let Some(form) = self.form.as_mut() {
                        form.error = Some(error);
                    }
                    self.registration_status = None;
                    return;
                }
                Err(TryRecvError::Empty) => {
                    self.registration_rx = Some(receiver);
                    return;
                }
                Err(TryRecvError::Disconnected) => {
                    if let Some(form) = self.form.as_mut() {
                        form.error = Some("Server registration stopped unexpectedly".into());
                    }
                    self.registration_status = None;
                    return;
                }
            }
        }
    }

    pub(crate) fn handle_key(&mut self, code: KeyCode, modifiers: KeyModifiers) -> bool {
        if self.registration_rx.is_some() {
            return false;
        }
        if self.form.is_some() {
            self.handle_form_key(code);
            return false;
        }
        if code == KeyCode::Char('q')
            || (code == KeyCode::Char('c') && modifiers.contains(KeyModifiers::CONTROL))
        {
            return true;
        }

        if self.popup_target.is_some() {
            match code {
                KeyCode::Esc => self.popup_target = None,
                KeyCode::Up | KeyCode::Char('k') => self.popup_selected = 0,
                KeyCode::Down | KeyCode::Char('j') => self.popup_selected = 1,
                KeyCode::Enter => self.activate_popup(),
                _ => {}
            }
            return false;
        }

        match code {
            KeyCode::Esc if self.page == Page::Metrics && self.metric_target.is_some() => {
                self.metric_target = None;
                self.selected = 0;
            }
            KeyCode::Esc => return true,
            KeyCode::Char('?') => self.show_help = !self.show_help,
            KeyCode::Char('a') if self.page == Page::Servers => {
                self.notice = None;
                self.form = Some(FormState::server());
            }
            KeyCode::Char('a') if self.page == Page::Services => {
                self.notice = None;
                if self.profiles.is_empty() {
                    self.notice = Some("Add an SSH-connected server first".into());
                } else {
                    self.form = Some(FormState::service());
                }
            }
            KeyCode::Char(c @ '1'..='5') => {
                self.page = Page::ALL[(c as usize) - ('1' as usize)];
                self.selected = 0;
                if c == '5' {
                    self.metric_target = None;
                }
            }
            KeyCode::Up | KeyCode::Char('k') => self.move_selection(-1),
            KeyCode::Down | KeyCode::Char('j') => self.move_selection(1),
            KeyCode::Enter => self.open_selected_popup(),
            _ => {}
        }
        false
    }

    fn handle_form_key(&mut self, code: KeyCode) {
        if code == KeyCode::Esc {
            self.form = None;
            return;
        }
        if matches!(code, KeyCode::Tab | KeyCode::Enter) {
            let done = self
                .form
                .as_ref()
                .is_some_and(|form| form.active + 1 == form.fields.len());
            if done {
                forms::submit_form(self);
            } else if let Some(form) = self.form.as_mut() {
                form.active += 1;
                form.error = None;
            }
            return;
        }
        let profile_count = self.profiles.len();
        let Some(form) = self.form.as_mut() else {
            return;
        };
        match code {
            KeyCode::BackTab => {
                form.active = form.active.saturating_sub(1);
                form.error = None;
            }
            KeyCode::Backspace => {
                if !(form.kind == FormKind::Service && form.active == 0) {
                    form.fields[form.active].pop();
                }
            }
            KeyCode::Left | KeyCode::Right
                if form.kind == FormKind::Service && form.active == 0 =>
            {
                let len = profile_count;
                if len > 0 {
                    let current = form.fields[0].parse::<usize>().unwrap_or(0).min(len - 1);
                    let next = if code == KeyCode::Right {
                        (current + 1) % len
                    } else {
                        (current + len - 1) % len
                    };
                    form.fields[0] = next.to_string();
                }
            }
            KeyCode::Char(c) if !c.is_control() => {
                if !(form.kind == FormKind::Service && form.active == 0) {
                    form.fields[form.active].push(c);
                }
            }
            _ => {}
        }
    }

    fn open_selected_popup(&mut self) {
        self.popup_target = match self.page {
            Page::Servers if self.selected < SERVERS.len() => Some(server_target(self.selected)),
            Page::Servers if self.selected < SERVERS.len() + self.profiles.len() => {
                let profile = &self.profiles[self.selected - SERVERS.len()];
                Some(MetricTarget {
                    kind: "Server",
                    name: profile.name.clone(),
                    metrics: [0.0, 0.0, 0.0],
                })
            }
            Page::Services if self.selected < self.services.len() => {
                Some(service_target(&self.services[self.selected]))
            }
            Page::Metrics => {
                let server_count = SERVERS.len() + self.profiles.len();
                if self.selected < SERVERS.len() {
                    self.metric_target = Some(server_target(self.selected));
                } else if self.selected < server_count {
                    let profile = &self.profiles[self.selected - SERVERS.len()];
                    self.metric_target = Some(MetricTarget {
                        kind: "Server",
                        name: profile.name.clone(),
                        metrics: [0.0, 0.0, 0.0],
                    });
                } else if let Some(service) = self.services.get(self.selected - server_count) {
                    self.metric_target = Some(service_target(service));
                }
                None
            }
            _ => None,
        };
        self.popup_selected = 0;
    }

    fn activate_popup(&mut self) {
        if self.popup_selected == 0 {
            if let Some(target) = self.popup_target.take() {
                self.metric_target = Some(target);
                self.page = Page::Metrics;
                self.selected = 0;
                return;
            }
        }
        self.popup_target = None;
    }

    fn move_selection(&mut self, delta: isize) {
        let count = match self.page {
            Page::Servers => SERVERS.len() + self.profiles.len(),
            Page::Services => self.services.len(),
            Page::Metrics => SERVERS.len() + self.profiles.len() + self.services.len(),
            _ => return,
        };
        self.selected = (self.selected as isize + delta).clamp(0, count as isize - 1) as usize;
    }

    pub(crate) fn handle_mouse(&mut self, event: crossterm::event::MouseEvent) {
        if self.form.is_some() {
            if let MouseEventKind::Down(MouseButton::Left) = event.kind {
                let position = Position::new(event.column, event.row);
                if self
                    .form_save_area
                    .is_some_and(|area| area.contains(position))
                {
                    forms::submit_form(self);
                } else if let Some(area) = self.form_fields_area {
                    if area.contains(position) {
                        if let Some(form) = self.form.as_mut() {
                            form.active = (event.row - area.y) as usize;
                        }
                    }
                }
            }
            return;
        }
        if self.popup_target.is_some() {
            if let MouseEventKind::Down(MouseButton::Left) = event.kind {
                let position = Position::new(event.column, event.row);
                if let Some(actions) = self.popup_actions_area {
                    if actions.contains(position) {
                        self.popup_selected = (event.row - actions.y) as usize;
                        self.activate_popup();
                    } else {
                        self.popup_target = None;
                    }
                }
            }
            return;
        }

        match event.kind {
            MouseEventKind::ScrollUp => self.move_selection(-1),
            MouseEventKind::ScrollDown => self.move_selection(1),
            MouseEventKind::Down(MouseButton::Left) => {
                let position = Position::new(event.column, event.row);
                if self.nav_area.contains(position) && event.row > self.nav_area.y {
                    let row = event.row.saturating_sub(self.nav_area.y + 1) as usize;
                    if row < Page::ALL.len() {
                        self.page = Page::ALL[row];
                        self.selected = 0;
                        if self.page == Page::Metrics {
                            self.metric_target = None;
                        }
                    }
                } else if let Some(area) = self.list_area {
                    if area.contains(position) && event.row >= self.list_start_y {
                        let row = (event.row - self.list_start_y) as usize;
                        let count = if self.page == Page::Servers {
                            SERVERS.len() + self.profiles.len()
                        } else {
                            self.services.len()
                        };
                        if row < count {
                            self.selected = row;
                            self.open_selected_popup();
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

fn server_target(index: usize) -> MetricTarget {
    let server = &SERVERS[index];
    MetricTarget {
        kind: "Server",
        name: server.name.to_string(),
        metrics: [server.cpu as f64, server.memory as f64, server.disk as f64],
    }
}

fn service_target(service: &ServiceProfile) -> MetricTarget {
    MetricTarget {
        kind: "Service",
        name: service.name.clone(),
        metrics: [
            service.cpu as f64,
            service.memory as f64,
            service.disk as f64,
        ],
    }
}
use std::{
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::Duration,
};
