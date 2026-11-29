use super::{App, RegistrationEvent, ServiceEvent};
use crate::{
    backend::{self, ServerProfile, ServiceProfile, ServiceRequest},
    validators::FormState,
};
use std::{
    sync::mpsc::{self, TryRecvError},
    thread,
    time::Duration,
};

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

    pub(crate) fn start_service_creation(
        &mut self,
        server: ServerProfile,
        service: ServiceProfile,
        user: String,
        working_dir: String,
        exec_start: String,
        restart_sec: u32,
        memory_max_mb: u32,
        form: FormState,
    ) {
        let (sender, receiver) = mpsc::channel();
        let mut stored = self.stored_services.clone();
        stored.push(service.clone());
        self.service_rx = Some(receiver);
        self.service_status = Some("Connecting to server over SSH...".into());
        self.form = Some(form);

        thread::spawn(move || {
            let _ = sender.send(ServiceEvent::Status("Connecting to server over SSH..."));
            let request = ServiceRequest {
                operation: "create_service",
                name: &service.name,
                user: &user,
                working_dir: &working_dir,
                exec_start: &exec_start,
                restart_sec,
                memory_max_mb,
            };
            let result = backend::create_service(&server, &request).map(|message| {
                let _ = sender.send(ServiceEvent::Status(
                    "Remote agent created and started the systemd service; saving locally...",
                ));
                let message = match backend::save_services(&stored) {
                    Ok(()) => message,
                    Err(error) => format!(
                        "{message}; service is running, but saving it locally failed: {error}"
                    ),
                };
                (service, stored, message)
            });
            let _ = sender.send(ServiceEvent::Finished(result));
        });
    }

    pub(crate) fn poll_service_creation(&mut self) {
        let Some(receiver) = self.service_rx.take() else {
            return;
        };
        loop {
            match receiver.try_recv() {
                Ok(ServiceEvent::Status(status)) => self.service_status = Some(status.into()),
                Ok(ServiceEvent::Finished(Ok((service, stored, message)))) => {
                    self.services.push(service);
                    self.stored_services = stored;
                    self.form = None;
                    self.service_status = None;
                    self.notice = Some(message);
                    return;
                }
                Ok(ServiceEvent::Finished(Err(error))) => {
                    if let Some(form) = self.form.as_mut() {
                        form.error = Some(error.clone());
                    } else {
                        self.notice = Some(error);
                    }
                    self.service_status = None;
                    return;
                }
                Err(TryRecvError::Empty) => {
                    self.service_rx = Some(receiver);
                    return;
                }
                Err(TryRecvError::Disconnected) => {
                    if let Some(form) = self.form.as_mut() {
                        form.error = Some("Service creation stopped unexpectedly".into());
                    }
                    self.service_status = None;
                    return;
                }
            }
        }
    }
}
