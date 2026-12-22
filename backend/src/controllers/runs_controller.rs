//! HTTP adapters for Run history and manager/node tools.
use crate::{AppState, runs, pi_durable::native};
use axum::{Json, extract::{State, Path}};
use super::{extractors::{CommandAction, CommandJson}, responses::{HttpError, runs::RunResponse}};











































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

pub(crate) struct NodeContextAction;
impl CommandAction for NodeContextAction { const ACTION: &'static str = "节点上下文"; }
pub(crate) struct NodeApproveAction;
impl CommandAction for NodeApproveAction { const ACTION: &'static str = "节点成果批准"; }
pub(crate) struct NodeReportAction;
impl CommandAction for NodeReportAction { const ACTION: &'static str = "节点报告"; }

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct NodeContextRequest { agent_id: String }

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct NodeApproveRequest {
    agent_id: String,
    execution_id: String,
    source: runs::ApprovalSource,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct NodeReportRequest {
    agent_id: String,
    body: String,
    can_complete: bool,
    #[serde(default, deserialize_with = "crate::scheduler::object_array")]
    outputs: Vec<crate::scheduler::maps::ResolvedFile>,
}

fn native_node(result: Option<runs::RunResult>) -> Result<RunResponse, HttpError<runs::RunError>> {
    match result {
        Some(result) => result.map(RunResponse).map_err(HttpError),
        None => Err(HttpError(runs::RunError::Forbidden(serde_json::json!({
            "code":"node-unassociated", "message":"当前 Agent 没有活动的原生节点派发。"
        })))),
    }
}

pub(crate) async fn node_context(
    State(state): State<AppState>,
    auth: crate::sessions::AgentAuth,
    input: CommandJson<NodeContextRequest, NodeContextAction>,
) -> Result<RunResponse, HttpError<runs::RunError>> {
    native_node(native::node_context(&state.for_agent(auth), &input.value.agent_id).await)
}

pub(crate) async fn node_approve(
    State(state): State<AppState>,
    auth: crate::sessions::AgentAuth,
    input: CommandJson<NodeApproveRequest, NodeApproveAction>,
) -> Result<RunResponse, HttpError<runs::RunError>> {
    native_node(native::node_approve(&state.for_agent(auth), &input.value.agent_id, &input.value.execution_id, input.value.source).await)
}

pub(crate) async fn node_report(
    State(state): State<AppState>,
    auth: crate::sessions::AgentAuth,
    input: CommandJson<NodeReportRequest, NodeReportAction>,
) -> Result<RunResponse, HttpError<runs::RunError>> {
    native_node(native::node_report(&state.for_agent(auth), &input.value.agent_id, &input.value.body, input.value.can_complete, &input.value.outputs).await)
}
