use crate::{app::App, backend::ServiceProfile};

use super::{FormState, restore_error};

pub(super) fn submit(app: &mut App, form: FormState) {
    let result = validate(app, &form);
    match result {
        Ok((server_index, service, user, working_dir, command, restart_sec, memory_max_mb)) => {
            let server = app.profiles[server_index].clone();
            app.start_service_creation(
                server,
                service,
                user,
                working_dir,
                command,
                restart_sec,
                memory_max_mb,
                form,
            );
        }
        Err(error) => restore_error(app, form, error),
    }
}

fn validate(
    app: &App,
    form: &FormState,
) -> Result<(usize, ServiceProfile, String, String, String, u32, u32), String> {
    let server_index = form.fields[0].parse::<usize>().unwrap_or(usize::MAX);
    let service_name = form.fields[1].trim();
    let user = form.fields[2].trim();
    let working_dir = form.fields[3].trim();
    let command = form.fields[4].trim();
    let restart_sec = form.fields[5].parse::<u32>().ok();
    let memory_max_mb = form.fields[6].parse::<u32>().ok();

    if server_index >= app.profiles.len() {
        return Err("Select a registered server".into());
    }
    if service_name.is_empty() || user.is_empty() || working_dir.is_empty() || command.is_empty() {
        return Err("Fill in the service name, user, directory, and command".into());
    }
    if !working_dir.starts_with('/') {
        return Err("Working directory must be an absolute path".into());
    }
    let restart_sec = restart_sec
        .filter(|value| (1..=300).contains(value))
        .ok_or_else(|| "Restart delay must be between 1 and 300 seconds".to_string())?;
    let memory_max_mb = memory_max_mb
        .filter(|value| *value <= 1_048_576)
        .ok_or_else(|| "Memory limit must be between 0 and 1048576 MB".to_string())?;
    let server = &app.profiles[server_index];
    if app
        .services
        .iter()
        .any(|service| service.name == service_name && service.server == server.name)
    {
        return Err("A service with this name is already listed for that server".into());
    }

    Ok((
        server_index,
        ServiceProfile {
            name: service_name.into(),
            server: server.name.clone(),
            domain: "-".into(),
            status: "Running".into(),
            cpu: 0,
            memory: 0,
            disk: 0,
        },
        user.into(),
        working_dir.into(),
        command.into(),
        restart_sec,
        memory_max_mb,
    ))
}
