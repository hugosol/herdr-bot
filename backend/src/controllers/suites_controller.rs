use axum::{Json, extract::{Path, State}, response::{IntoResponse, Response}};
use crate::{AppState, suites::{self, CatalogAction, SuiteError}};
use super::{extractors::catalog::{SuiteCheck, SuiteDelete, SuiteInput}, responses::HttpError};

fn response(result: Result<impl serde::Serialize, SuiteError>) -> Response {
    match result {
        Ok(value) => Json(value).into_response(),
        Err(error) => HttpError(error).into_response(),
    }
}

pub(crate) async fn list(State(state): State<AppState>) -> Response {
    response(suites::listing(&state, CatalogAction::List))
}

pub(crate) async fn get(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    response(state.suites.editor(id))
}

pub(crate) async fn setup(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    response(state.suites.setup(&id))
}

pub(crate) async fn create(State(state): State<AppState>, SuiteInput(edit): SuiteInput) -> Response {
    response(suites::listing(&state, CatalogAction::Save(None, edit)))
}

pub(crate) async fn update(State(state): State<AppState>, Path(id): Path<String>, SuiteInput(edit): SuiteInput) -> Response {
    response(suites::listing(&state, CatalogAction::Save(Some(&id), edit)))
}

pub(crate) async fn check(State(state): State<AppState>, Path(id): Path<String>, _: SuiteCheck) -> Response {
    response(state.suites.check(&id, state.tasks.roots()).map(|warnings| serde_json::json!({"warnings":warnings})))
}

pub(crate) async fn removal(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    tokio::task::spawn_blocking(move || {
        let mut result = response(state.suites.removal(&id, &state.tasks));
        result.headers_mut().insert(axum::http::header::CACHE_CONTROL, axum::http::HeaderValue::from_static("no-store"));
        result
    }).await.unwrap_or_else(|_| axum::http::StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

pub(crate) async fn delete(State(state): State<AppState>, Path(id): Path<String>, input: SuiteDelete) -> Response {
    tokio::task::spawn_blocking(move || {
        response(suites::listing(&state, CatalogAction::Delete { id: &id, revision: &input.revision }))
    }).await.unwrap_or_else(|_| axum::http::StatusCode::INTERNAL_SERVER_ERROR.into_response())
}
