//! HTTP adapters for Run history and manager/node tools.
use crate::{AppState, runs, pi_durable::native};
use axum::{Json, extract::{State, Path}, response::{IntoResponse, Response}};
use super::{extractors::{CommandAction, CommandJson}, responses::{HttpError, runs::RunResponse}};











































#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct MapPreview {
    expected_map_source: Option<String>,
    expected_manager_task: Option<crate::tasks::Task>,
    quick_title: Option<String>,
    #[serde(flatten)]
    options: runs::preflight::RunPreflightRequest,
}

pub(crate) async fn preview_map_launch(
    State(state): State<AppState>, Path(map): Path<String>,
    input: CommandJson<MapPreview, super::extractors::catalog::PreflightRun>,
) -> Response {
    let MapPreview { options, expected_map_source, expected_manager_task, quick_title } = input.value;
    let quick_title = match crate::agents::normalize_quick_title(quick_title) {
        Ok(title) => title,
        Err(error) => return HttpError(error).into_response(),
    };
    runs::launch::preview_shared(&state, map, options, expected_map_source, expected_manager_task.as_ref(), quick_title)
        .await.map(Json).map_err(HttpError).into_response()
}

#[derive(serde::Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub(crate) enum Approval {
    Direct { approved: bool },
    Delegation {
        #[serde(flatten)]
        target: native::DelegationTarget,
        #[serde(flatten)]
        decision: native::DelegationDecision,
    },
}

fn invalid_launch() -> HttpError<runs::RunError> {
    HttpError(runs::RunError::Invalid(serde_json::json!({"code":"console-parameter-invalid","message":"发起请求格式无效。"})))
}

pub(crate) async fn commit_launch(
    State(state): State<AppState>, Path(id): Path<String>, input: Result<Json<Approval>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<serde_json::Value>, HttpError<runs::RunError>> {
    match input.map_err(|_| invalid_launch())?.0 {
        Approval::Direct { approved } => runs::launch::commit(state, id, approved).await,
        Approval::Delegation { target, decision } => native::delegation(&state, id, target, Some(decision)).await,
    }.map(Json).map_err(HttpError)
}

pub(crate) async fn launch_receipt(State(state): State<AppState>, Path(id): Path<String>, uri: axum::http::Uri)
    -> Result<Json<serde_json::Value>, HttpError<runs::RunError>> {
    if uri.query().is_some_and(|query| !query.is_empty()) {
        let target = axum::extract::Query::try_from_uri(&uri).map_err(|_| invalid_launch())?.0;
        native::delegation(&state, id, target, None).await
    } else {
        runs::launch::receipt(&state, &id).await
    }.map(Json).map_err(HttpError)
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
