//! HTTP adapters for Run history and manager/node tools.
use crate::{AppState, runs};
use axum::{Json, extract::{State, Path}, response::{IntoResponse, Response}};
use super::{
    extractors::{CommandJson, runs::{self as input, RunId}},
    responses::{HttpError, runs::RunResponse},
};

type RunHttpResult = Result<RunResponse, HttpError<runs::RunError>>;

pub(crate) async fn manager_prepare_inputs(
    State(state): State<AppState>,
    auth: crate::sessions::AgentAuth,
    input: CommandJson<runs::preparation::PrepareInputsRequest, input::PrepareInputs>,
) -> RunHttpResult {
    runs::preparation::manager_prepare_inputs(state.for_agent(auth), input.value).await.map(RunResponse).map_err(HttpError)
}

pub(crate) async fn manager_collect(
    State(state): State<AppState>,
    auth: crate::sessions::AgentAuth,
    input: CommandJson<runs::StatusRequest, input::Collect>,
) -> Response {
    match runs::collect::manager_collect(state.for_agent(auth), input.value).await {
        Ok(runs::collect::CollectOutcome::Ready(value)) => Json(value).into_response(),
        Ok(runs::collect::CollectOutcome::Waiting(wait)) => {
            // Dropping the HTTP body cancels the business wait and releases its receiver.
            let body = futures_util::stream::once(async move {
                let value = wait.wait().await.map_err(std::io::Error::other)?;
                serde_json::to_vec(&value).map_err(std::io::Error::other)
            });
            ([(axum::http::header::CONTENT_TYPE, "application/json")], axum::body::Body::from_stream(body)).into_response()
        },
        Err(error) => HttpError(error).into_response(),
    }
}

pub(crate) async fn manager_script_output(
    State(state): State<AppState>,
    auth: crate::sessions::AgentAuth,
    input: CommandJson<runs::StatusRequest, input::ScriptOutput>,
) -> Result<Json<runs::script_output::ScriptOutputSnapshot>, HttpError<runs::RunError>> {
    runs::script_output::manager_script_output(state.for_agent(auth), input.value).await.map(Json).map_err(HttpError)
}

pub(crate) async fn node_context(
    State(state): State<AppState>,
    auth: crate::sessions::AgentAuth,
    input: CommandJson<crate::scheduler::JsonObject<runs::reports::ContextRequest>, input::NodeContext>,
) -> RunHttpResult {
    runs::reports::node_context(state.for_agent(auth), input.value.0).await.map(RunResponse).map_err(HttpError)
}

pub(crate) async fn node_approve(
    State(state): State<AppState>,
    auth: crate::sessions::AgentAuth,
    input: CommandJson<crate::scheduler::JsonObject<runs::reports::ApproveRequest>, input::NodeApprove>,
) -> RunHttpResult {
    runs::reports::node_approve(state.for_agent(auth), input.value.0).await.map(RunResponse).map_err(HttpError)
}

pub(crate) async fn node_report(
    State(state): State<AppState>,
    auth: crate::sessions::AgentAuth,
    input: CommandJson<runs::reports::ReportRequest, input::NodeReport>,
) -> RunHttpResult {
    runs::reports::node_report(state.for_agent(auth), input.value).await.map(RunResponse).map_err(HttpError)
}

pub(crate) async fn manager_retry(
    State(state): State<AppState>,
    auth: crate::sessions::AgentAuth,
    input: CommandJson<runs::retry::RetryRequest, input::Retry>,
) -> RunHttpResult {
    runs::retry::manager_retry(state.for_agent(auth), input.value).await.map(RunResponse).map_err(HttpError)
}

pub(crate) async fn manager_reconcile_dispatch(
    State(state): State<AppState>,
    auth: crate::sessions::AgentAuth,
    input: CommandJson<runs::recovery::ReconcileRequest, input::ReconcileDispatch>,
) -> RunHttpResult {
    runs::recovery::manager_reconcile_dispatch(state.for_agent(auth), input.value).await.map(RunResponse).map_err(HttpError)
}

pub(crate) async fn manager_recover(
    State(state): State<AppState>,
    auth: crate::sessions::AgentAuth,
    input: CommandJson<runs::recovery::RecoverRequest, input::Recover>,
) -> RunHttpResult {
    runs::recovery::manager_recover(state.for_agent(auth), input.value).await.map(RunResponse).map_err(HttpError)
}

pub(crate) async fn manager_fail(
    State(state): State<AppState>,
    auth: crate::sessions::AgentAuth,
    input: CommandJson<runs::recovery::FailRequest, input::Fail>,
) -> RunHttpResult {
    runs::recovery::manager_fail(state.for_agent(auth), input.value).await.map(RunResponse).map_err(HttpError)
}

pub(crate) async fn manager_complete(
    State(state): State<AppState>,
    auth: crate::sessions::AgentAuth,
    input: CommandJson<runs::completion::CompleteRequest, input::Complete>,
) -> RunHttpResult {
    runs::completion::manager_complete(state.for_agent(auth), input.value).await.map(RunResponse).map_err(HttpError)
}

pub(crate) async fn manager_finish(
    State(state): State<AppState>,
    auth: crate::sessions::AgentAuth,
    input: CommandJson<runs::completion::FinishRequest, input::Finish>,
) -> RunHttpResult {
    runs::completion::manager_finish(state.for_agent(auth), input.value).await.map(RunResponse).map_err(HttpError)
}

pub(crate) async fn manager_pause(
    State(state): State<AppState>,
    auth: crate::sessions::AgentAuth,
    input: CommandJson<runs::StatusRequest, input::PauseOrResume>,
) -> RunHttpResult {
    runs::completion::manager_pause(state.for_agent(auth), input.value).await.map(RunResponse).map_err(HttpError)
}

pub(crate) async fn manager_resume(
    State(state): State<AppState>,
    auth: crate::sessions::AgentAuth,
    input: CommandJson<runs::StatusRequest, input::PauseOrResume>,
) -> RunHttpResult {
    runs::completion::manager_resume(state.for_agent(auth), input.value).await.map(RunResponse).map_err(HttpError)
}

pub(crate) async fn manager_status(
    State(state): State<AppState>,
    auth: crate::sessions::AgentAuth,
    input: CommandJson<runs::StatusRequest, input::Status>,
) -> RunHttpResult {
    runs::manager_status(state.for_agent(auth), input.value).await.map(RunResponse).map_err(HttpError)
}

pub(crate) async fn manager_dispatch(
    State(state): State<AppState>,
    auth: crate::sessions::AgentAuth,
    input: CommandJson<runs::DispatchRequest, input::Dispatch>,
) -> RunHttpResult {
    runs::manager_dispatch(state.for_agent(auth), input.value).await.map(RunResponse).map_err(HttpError)
}

pub(crate) async fn list_runs(State(state): State<AppState>) -> RunHttpResult {
    runs::list_runs(state).await.map(RunResponse).map_err(HttpError)
}
pub(crate) async fn get_run(State(state): State<AppState>, Path(id): Path<String>) -> RunHttpResult {
    runs::get_run(state, id).await.map(RunResponse).map_err(HttpError)
}
pub(crate) async fn get_run_map(State(state): State<AppState>, RunId(id): RunId) -> RunHttpResult {
    runs::get_run_map(state, id).await.map(RunResponse).map_err(HttpError)
}
pub(crate) async fn locate_chat(
    State(state): State<AppState>,
    RunId(id): RunId,
    input: CommandJson<runs::LocateRequest, input::Locate>,
) -> Result<Json<serde_json::Value>, HttpError<crate::chats::Error>> {
    runs::locate_chat(state, &id, input.value).await.map(Json).map_err(HttpError)
}

pub(crate) async fn rename_run(
    State(state): State<AppState>,
    RunId(id): RunId,
    input: CommandJson<runs::RenameRequest, input::Rename>,
) -> RunHttpResult {
    runs::rename_run(state, id, input.value).await.map(RunResponse).map_err(HttpError)
}
pub(crate) async fn prepare_run(
    State(state): State<AppState>,
    Path(map): Path<String>,
    input: CommandJson<runs::preflight::RunPreflightRequest, input::Prepare>,
) -> Result<(axum::http::StatusCode, Json<serde_json::Value>), HttpError<runs::RunError>> {
    let prepared = runs::prelaunch::prepare(&state, map, input.value, crate::chats::new_creation_id(), runs::prelaunch::Origin::Scheduler).await.map_err(HttpError)?;
    Ok((axum::http::StatusCode::CREATED, Json(prepared.view(&state))))
}
pub(crate) async fn save_launch_options(
    State(state): State<AppState>,
    RunId(id): RunId,
    input: CommandJson<runs::preflight::RunPreflightRequest, input::SaveLaunchOptions>,
) -> RunHttpResult {
    runs::prelaunch::save_options(&state, &id, input.value).await.map(RunResponse).map_err(HttpError)
}
pub(crate) async fn validate_prepared_run(State(state): State<AppState>, RunId(id): RunId) -> RunHttpResult {
    runs::prelaunch::validate(&state, &id).await.map(RunResponse).map_err(HttpError)
}
pub(crate) async fn preview_prepared_launch(State(state): State<AppState>, RunId(id): RunId)
    -> Result<Json<runs::launch::Preview>, HttpError<runs::RunError>> {
    runs::launch::preview_prepared(&state, id).await.map(Json).map_err(HttpError)
}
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
