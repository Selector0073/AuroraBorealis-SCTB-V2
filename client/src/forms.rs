use crate::{
    app::App,
    backend::{self, ServerProfile, ServiceProfile, ServiceRequest},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FormKind {
    Server,
    Service,
}

#[derive(Clone)]
pub(crate) struct FormState {
    pub(crate) kind: FormKind,
    pub(crate) fields: Vec<String>,
    pub(crate) active: usize,
    pub(crate) error: Option<String>,
}

impl FormState {
    pub(crate) fn server() -> Self {
        Self {
            kind: FormKind::Server,
            fields: vec![
                String::new(),
                String::new(),
                "2222".into(),
                "root".into(),
                String::new(),
            ],
            active: 0,
            error: None,
        }
    }

    pub(crate) fn service() -> Self {
        Self {
            kind: FormKind::Service,
            fields: vec![
                "0".into(),
                String::new(),
                "root".into(),
                "/opt/app".into(),
                String::new(),
                "5".into(),
                "512".into(),
            ],
            active: 0,
            error: None,
        }
    }

    pub(crate) fn labels(&self) -> &'static [&'static str] {
        match self.kind {
            FormKind::Server => &[
                "Name",
                "Host / IP",
                "SSH port",
                "SSH user",
                "Private key path",
            ],
            FormKind::Service => &[
                "Server",
                "Service name",
                "Run as user",
                "Working directory",
                "Start command",
                "Restart delay (sec)",
                "Memory limit (MB, 0 = none)",
            ],
        }
    }
}

pub(crate) fn submit_form(app: &mut App) {
    let Some(mut form) = app.form.take() else {
        return;
    };
    let result = match form.kind {
        FormKind::Server => {
            let name = form.fields[0].trim();
            let host = form.fields[1].trim();
            let port = form.fields[2].parse::<u16>().ok().filter(|port| *port > 0);
            let username = form.fields[3].trim();
            let key_path = form.fields[4].trim();
            if name.is_empty() || host.is_empty() || username.is_empty() || key_path.is_empty() {
                Err("Fill in all server fields".to_string())
            } else if !host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || ".:-_[]".contains(c))
                || !host
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '[')
            {
                Err("Host must be a hostname or IP address".into())
            } else if username
                .chars()
                .any(|c| !(c.is_ascii_alphanumeric() || "_-".contains(c)))
            {
                Err("SSH username contains unsupported characters".into())
            } else if let Some(port) = port {
                let profile = ServerProfile {
                    name: name.to_string(),
                    host: host.to_string(),
                    port,
                    username: username.to_string(),
                    key_path: key_path.to_string(),
                };
                if app
                    .profiles
                    .iter()
                    .any(|item| item.host == profile.host && item.port == profile.port)
                {
                    Err("This host and port are already registered".into())
                } else {
                    app.start_server_registration(profile, form.clone());
                    return;
                }
            } else {
                Err("SSH port must be between 1 and 65535".into())
            }
        }
        FormKind::Service => {
            let server_index = form.fields[0].parse::<usize>().unwrap_or(usize::MAX);
            let service_name = form.fields[1].trim();
            let run_as = form.fields[2].trim();
            let working_dir = form.fields[3].trim();
            let command = form.fields[4].trim();
            let restart_sec = form.fields[5].parse::<u32>().ok();
            let memory_max_mb = form.fields[6].parse::<u32>().ok();
            if server_index >= app.profiles.len() {
                Err("Select a registered server".into())
            } else if service_name.is_empty()
                || run_as.is_empty()
                || working_dir.is_empty()
                || command.is_empty()
            {
                Err("Fill in the service name, user, directory, and command".into())
            } else if !working_dir.starts_with('/') {
                Err("Working directory must be an absolute path".into())
            } else if restart_sec.is_none_or(|value| !(1..=300).contains(&value)) {
                Err("Restart delay must be between 1 and 300 seconds".into())
            } else if memory_max_mb.is_none_or(|value| value > 1_048_576) {
                Err("Memory limit must be between 0 and 1048576 MB".into())
            } else if app.services.iter().any(|service| {
                service.name == service_name && service.server == app.profiles[server_index].name
            }) {
                Err("A service with this name is already listed for that server".into())
            } else {
                let profile = app.profiles[server_index].clone();
                let request = ServiceRequest {
                    operation: "create_service",
                    name: service_name,
                    user: run_as,
                    working_dir,
                    exec_start: command,
                    restart_sec: restart_sec.unwrap_or(5),
                    memory_max_mb: memory_max_mb.unwrap_or(0),
                };
                backend::create_service(&profile, &request).and_then(|message| {
                    let created = ServiceProfile {
                        name: service_name.to_string(),
                        server: profile.name,
                        domain: "-".into(),
                        status: "Running".into(),
                        cpu: 0,
                        memory: 0,
                        disk: 0,
                    };
                    let mut stored = app.stored_services.clone();
                    stored.push(created.clone());
                    app.stored_services = stored;
                    app.services.push(created);
                    match backend::save_services(&app.stored_services) {
                        Ok(()) => Ok(message),
                        Err(error) => Ok(format!(
                            "{message}; service is running, but saving it locally failed: {error}"
                        )),
                    }
                })
            }
        }
    };

    match result {
        Ok(message) => app.notice = Some(message),
        Err(message) => {
            form.error = Some(message);
            app.form = Some(form);
        }
    }
}
