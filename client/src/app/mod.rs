use ratatui::layout::Rect;
use std::sync::mpsc::Receiver;

mod input;
mod operations;

use crate::{
    backend::{self, ServerProfile, ServiceProfile},
    validators::FormState,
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
    pub(crate) form_area: Option<Rect>,
    pub(crate) notice: Option<String>,
    pub(crate) registration_status: Option<String>,
    registration_rx: Option<Receiver<RegistrationEvent>>,
    pub(crate) service_status: Option<String>,
    service_rx: Option<Receiver<ServiceEvent>>,
}

enum RegistrationEvent {
    Status(&'static str),
    Finished(Result<(Vec<ServerProfile>, String), String>),
}

enum ServiceEvent {
    Status(&'static str),
    Finished(Result<(ServiceProfile, Vec<ServiceProfile>, String), String>),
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
            form_area: None,
            notice: None,
            registration_status: None,
            registration_rx: None,
            service_status: None,
            service_rx: None,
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
