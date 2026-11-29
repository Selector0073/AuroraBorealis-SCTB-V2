use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Serialize, Deserialize)]
pub struct ServerProfile {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub key_path: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ServiceProfile {
    pub name: String,
    pub server: String,
    pub domain: String,
    pub status: String,
    pub cpu: u16,
    pub memory: u16,
    pub disk: u16,
}

#[derive(Serialize)]
pub struct ServiceRequest<'a> {
    pub operation: &'static str,
    pub name: &'a str,
    pub user: &'a str,
    pub working_dir: &'a str,
    pub exec_start: &'a str,
    pub restart_sec: u32,
    pub memory_max_mb: u32,
}

#[derive(Deserialize)]
struct AgentResponse {
    ok: bool,
    message: String,
}

pub fn load_services() -> Vec<ServiceProfile> {
    let Ok(path) = services_path() else {
        return Vec::new();
    };
    let Ok(data) = fs::read(path) else {
        return Vec::new();
    };
    serde_json::from_slice(&data).unwrap_or_default()
}

pub fn save_services(services: &[ServiceProfile]) -> Result<(), String> {
    let path = services_path()?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let data = serde_json::to_vec_pretty(services).map_err(|error| error.to_string())?;
    fs::write(path, data).map_err(|error| error.to_string())
}

pub fn create_service(
    server: &ServerProfile,
    request: &ServiceRequest<'_>,
) -> Result<String, String> {
    let payload = serde_json::to_value(request).map_err(|error| error.to_string())?;
    let response = call_agent(server, &payload)?;
    if response.ok {
        Ok(response.message)
    } else {
        Err(response.message)
    }
}

fn call_agent(server: &ServerProfile, request: &Value) -> Result<AgentResponse, String> {
    let valid_host = !server.host.is_empty()
        && server
            .host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".:-_[]".contains(c))
        && server
            .host
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '[');
    if !valid_host {
        return Err("Host must be a hostname or IP address".into());
    }
    if server.username.is_empty()
        || server
            .username
            .chars()
            .any(|c| !(c.is_ascii_alphanumeric() || "_-".contains(c)))
    {
        return Err("SSH username contains unsupported characters".into());
    }

    let mut child = Command::new("ssh")
        .args([
            "-T",
            "-o",
            "BatchMode=yes",
            "-o",
            "ConnectTimeout=8",
            "-o",
            "StrictHostKeyChecking=accept-new",
            "-o",
            "IdentitiesOnly=yes",
        ])
        .arg("-p")
        .arg(server.port.to_string())
        .arg("-i")
        .arg(&server.key_path)
        .arg(format!("{}@{}", server.username, server.host))
        .arg(if server.username == "root" {
            "/usr/local/bin/connector --stdio"
        } else {
            "sudo -n /usr/local/bin/connector --stdio"
        })
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("Could not start OpenSSH: {error}"))?;

    let mut request_bytes = serde_json::to_vec(request).map_err(|error| error.to_string())?;
    request_bytes.push(b'\n');
    child
        .stdin
        .take()
        .ok_or("Could not open SSH stdin")?
        .write_all(&request_bytes)
        .map_err(|error| error.to_string())?;
    let output = child
        .wait_with_output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "SSH agent command failed".into()
        } else {
            stderr
        });
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("Invalid agent response: {error}"))
}

fn config_path() -> Result<PathBuf, String> {
    if let Some(app_data) = std::env::var_os("APPDATA") {
        return Ok(PathBuf::from(app_data)
            .join("AuroraBorealis")
            .join("servers.json"));
    }
    let home =
        std::env::var_os("HOME").ok_or("Could not locate the user configuration directory")?;
    Ok(PathBuf::from(home)
        .join(".config")
        .join("aurora")
        .join("servers.json"))
}

fn services_path() -> Result<PathBuf, String> {
    Ok(config_path()?.with_file_name("services.json"))
}
