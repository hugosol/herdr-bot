use axum::{Json, extract::State, http::header, response::{IntoResponse, Response}};
use serde::Serialize;

use crate::{AppState, config::ConfigFile};

#[derive(Serialize)]
struct Readback<'a> {
    files: Vec<&'a ConfigFile>,
}

pub(crate) async fn get(State(state): State<AppState>) -> Response {
    readback(&state.config_view.effective, ConfigFile::task_options(&state.tasks))
}

pub(crate) async fn get_source(State(state): State<AppState>) -> Response {
    readback(&state.config_view.source, ConfigFile::task_options_source(&state.tasks))
}

fn readback(startup: &[ConfigFile], catalog: ConfigFile) -> Response {
    let files = startup.iter().chain(std::iter::once(&catalog)).collect();
    ([(header::CACHE_CONTROL, "no-store")], Json(Readback { files })).into_response()
}
