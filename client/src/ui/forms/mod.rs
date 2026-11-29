use crate::{
    app::App,
    validators::{FormKind, FormState},
};
use ratatui::{Frame, layout::Rect};

mod server;
mod service;

pub(super) fn render(frame: &mut Frame, app: &mut App, area: Rect, form: &FormState) {
    match form.kind {
        FormKind::Server => server::render_server_form(frame, app, area, form),
        FormKind::Service => service::render_service_form(frame, app, area, form),
    }
}
