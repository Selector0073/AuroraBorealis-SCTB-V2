//! Actions the UI performs against a connected arbiter.
//!
//! Each function turns a validated form into a connector command, sends it over
//! the live session, and puts the server's answer where the UI will show it.
//!
//! The validators have already checked the field syntax by the time anything
//! here runs, so these functions do not re-validate; they map the form onto the
//! arbiter's positional arguments. The wire names are the ones in the dispatcher
//! in `connector.nim`, which is the authoritative list.

use super::App;
use crate::backend::ServerProfile;
use crate::connector::{Backend, Endpoint};
use crate::validators::FormState;

impl App {
    /// Dials the arbiter described by `profile` and keeps the session.
    ///
    /// A failed connection is reported through the form rather than panicking: a
    /// wrong pin or an unwritten allowlist entry is an ordinary
    /// misconfiguration, not a bug in the UI.
    fn connect(&mut self, profile: &ServerProfile) -> Result<(), String> {
        if self.backend.is_some() {
            return Ok(());
        }
        let endpoint = Endpoint::parse(
            &profile.wireguard_address,
            profile.grpc_port,
            &profile.server_pin,
        );
        match Backend::connect(&endpoint) {
            Ok(backend) => {
                self.backend = Some(backend);
                Ok(())
            }
            Err(error) => Err(format!(
                "cannot reach the arbiter at {}:{}: {error}",
                profile.wireguard_address, profile.grpc_port
            )),
        }
    }

    /// Registers a server profile after confirming the handshake succeeds.
    ///
    /// Registration itself is local: the arbiter learns to trust a client by
    /// being given its public key out of band, so there is no "add client"
    /// command to send. What is worth verifying is that the endpoint and pin
    /// genuinely authenticate, which is exactly what connecting does.
    pub(crate) fn start_server_registration(
        &mut self,
        profile: ServerProfile,
        mut form: FormState,
    ) {
        if let Err(error) = self.connect(&profile) {
            form.error = Some(error);
            self.form = Some(form);
            return;
        }

        // Prove the session works end to end before claiming success.
        match self.call("session.whoami", &[]) {
            Ok(key) => {
                form.error = None;
                self.notice = Some(format!("arbiter accepts this client as {key}"));
                self.profiles.push(profile);
            }
            Err(error) => form.error = Some(error),
        }
        self.form = Some(form);
    }

    /// Creates a systemd unit through the arbiter.
    ///
    /// Mirrors `systemd.create(name, user, working_dir, exec_start, restart_sec,
    /// memory_limit)`. The form's memory field is MiB, which is the unit the Nim
    /// side expects.
    pub(crate) fn start_service_creation(&mut self, server: ServerProfile, mut form: FormState) {
        if let Err(error) = self.connect(&server) {
            form.error = Some(error);
            self.form = Some(form);
            return;
        }

        let args = vec![
            form.fields[1].trim().to_string(),
            form.fields[2].trim().to_string(),
            form.fields[3].trim().to_string(),
            form.fields[4].trim().to_string(),
            form.fields[5].trim().to_string(),
            form.fields[6].trim().to_string(),
        ];

        match self.call("systemd.create", &args) {
            Ok(text) => {
                form.error = None;
                self.notice = Some(text);
            }
            Err(error) => form.error = Some(error),
        }
        self.form = Some(form);
    }

    /// Sends one command, reconnecting once if the session has gone away.
    ///
    /// The retry exists because a long-lived UI outlives idle timeouts and
    /// arbiter restarts. It is at most one attempt: if the second connection
    /// also fails, the error is real and belongs on screen.
    pub(crate) fn call(&mut self, command: &str, args: &[String]) -> Result<String, String> {
        let Some(backend) = self.backend.as_mut() else {
            return Err("not connected to an arbiter".into());
        };
        match backend.call(command, args) {
            Ok((true, text)) => Ok(text),
            Ok((false, text)) => Err(text),
            Err(first_error) => {
                backend
                    .reconnect()
                    .map_err(|error| format!("session lost ({first_error}); {error}"))?;
                match backend.call(command, args) {
                    Ok((true, text)) => Ok(text),
                    Ok((false, text)) => Err(text),
                    Err(error) => Err(format!("request failed: {error}")),
                }
            }
        }
    }
}
