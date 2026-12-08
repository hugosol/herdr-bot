//! HTTP adapters for Run history and manager/node tools.
use crate::{AppState, runs};
use axum::{Json, extract::{State, Path}};
use super::{
    extractors::CommandJson,
    responses::HttpError,
};











































pub(crate) async fn preview_map_launch(
    State(state): State<AppState>, Path(map): Path<String>,
    input: CommandJson<runs::preflight::RunPreflightRequest, super::extractors::catalog::PreflightRun>,
) -> Result<Json<runs::launch::Preview>, HttpError<runs::RunError>> {
    runs::launch::preview_shared(&state, map, input.value).await.map(Json).map_err(HttpError)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Approval { approved: bool }

pub(crate) async fn commit_map_launch(State(state): State<AppState>, Path(id): Path<String>, Json(input): Json<Approval>)
    -> Result<Json<serde_json::Value>, HttpError<runs::RunError>> {
    runs::launch::commit(state, id, input.approved).await.map(Json).map_err(HttpError)
}
pub(crate) async fn map_launch_receipt(State(state): State<AppState>, Path(id): Path<String>)
    -> Result<Json<serde_json::Value>, HttpError<runs::RunError>> {
    runs::launch::receipt(&state, &id).await.map(Json).map_err(HttpError)
}
