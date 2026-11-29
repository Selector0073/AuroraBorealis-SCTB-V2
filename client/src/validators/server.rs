use crate::{app::App, backend::ServerProfile};

use super::{FormState, restore_error};

pub(super) fn submit(app: &mut App, form: FormState) {
    let result = validate(app, &form);
    match result {
        Ok(profile) => app.start_server_registration(profile, form),
        Err(error) => restore_error(app, form, error),
    }
}

fn validate(app: &App, form: &FormState) -> Result<ServerProfile, String> {
    let name = form.fields[0].trim();
    let host = form.fields[1].trim();
    let port = form.fields[2].parse::<u16>().ok().filter(|port| *port > 0);
    let username = form.fields[3].trim();
    let key_path = form.fields[4].trim();

    if name.is_empty() || host.is_empty() || username.is_empty() || key_path.is_empty() {
        return Err("Fill in all server fields".into());
    }
    if !host
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || ".:-_[]".contains(c))
        || !host
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '[')
    {
        return Err("Host must be a hostname or IP address".into());
    }
    if username
        .chars()
        .any(|c| !(c.is_ascii_alphanumeric() || "_-".contains(c)))
    {
        return Err("SSH username contains unsupported characters".into());
    }
    let port = port.ok_or_else(|| "SSH port must be between 1 and 65535".to_string())?;
    let profile = ServerProfile {
        name: name.into(),
        host: host.into(),
        port,
        username: username.into(),
        key_path: key_path.into(),
    };
    if app
        .profiles
        .iter()
        .any(|item| item.host == profile.host && item.port == profile.port)
    {
        return Err("This host and port are already registered".into());
    }
    Ok(profile)
}
