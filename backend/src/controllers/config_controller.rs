use axum::{Json, extract::State, http::header, response::{IntoResponse, Response}};
use serde::Serialize;

use crate::{AppState, config::ConfigFile};

#[derive(Serialize)]
struct Readback<'a> {
    files: Vec<&'a ConfigFile>,
}

pub(crate) async fn get(State(state): State<AppState>) -> Response {
    let catalog = ConfigFile::task_options(&state.tasks);
    let files = state.config_view.files.iter().chain(std::iter::once(&catalog)).collect();
    ([(header::CACHE_CONTROL, "no-store")], Json(Readback { files })).into_response()
}
