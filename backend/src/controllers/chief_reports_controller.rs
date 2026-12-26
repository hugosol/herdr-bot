use axum::{Json, extract::{State, Path, Query}};
use crate::{AppState, chief_reports};
use super::{
    extractors::{CommandJson, chief::{ApproveDelivery, DeliveryContext, SubmitReport, ReceiveReport, ViewReport, ResendReport}},
    responses::HttpError,
};

type ReportHttpResult = Result<Json<serde_json::Value>, HttpError<chief_reports::Error>>;
pub(crate) async fn delivery_context(
    State(state): State<AppState>, auth: crate::sessions::AgentAuth,
    input: CommandJson<chief_reports::Action, DeliveryContext>,
) -> ReportHttpResult {
    chief_reports::delivery::context(state.for_agent(auth), input.value).await.map(Json).map_err(HttpError)
}

pub(crate) async fn approve_delivery(
    State(state): State<AppState>, auth: crate::sessions::AgentAuth,
    input: CommandJson<chief_reports::delivery::Approval, ApproveDelivery>,
) -> ReportHttpResult {
    chief_reports::delivery::approve(state.for_agent(auth), input.value).await.map(Json).map_err(HttpError)
}

pub(crate) async fn deliver(
    State(state): State<AppState>, auth: crate::sessions::AgentAuth,
    input: CommandJson<chief_reports::delivery::Delivery, SubmitReport>,
) -> ReportHttpResult {
    chief_reports::delivery::submit(state.for_agent(auth), input.value).await.map(Json).map_err(HttpError)
}

pub(crate) async fn submit(
    State(state): State<AppState>,
    auth: crate::sessions::AgentAuth,
    input: CommandJson<chief_reports::Submission, SubmitReport>,
) -> ReportHttpResult {
    chief_reports::submit(state.for_agent(auth), input.value).await.map(Json).map_err(HttpError)
}
pub(crate) async fn list(State(state): State<AppState>, Query(filter): Query<chief_reports::Filter>) -> ReportHttpResult {
    chief_reports::list(&state, filter).await.map(Json).map_err(HttpError)
}
pub(crate) async fn get(State(state): State<AppState>, Path(id): Path<String>) -> ReportHttpResult {
    chief_reports::get(&state, id).await.map(Json).map_err(HttpError)
}
pub(crate) async fn agent_get(State(state): State<AppState>, Path(id): Path<String>, auth: crate::sessions::AgentAuth) -> ReportHttpResult {
    chief_reports::agent_get(&state.for_agent(auth), &id).await.map(Json).map_err(HttpError)
}
pub(crate) async fn receipt(State(state): State<AppState>, Path(id): Path<String>) -> ReportHttpResult {
    chief_reports::receipt(&state, id).await.map(Json).map_err(HttpError)
}
pub(crate) async fn receive(
    State(state): State<AppState>, Path(id): Path<String>,
    auth: crate::sessions::AgentAuth,
    input: CommandJson<chief_reports::Action, ReceiveReport>,
) -> ReportHttpResult {
    chief_reports::receive(state.for_agent(auth), id, input.value).await.map(Json).map_err(HttpError)
}
pub(crate) async fn view(
    State(state): State<AppState>, Path(id): Path<String>,
    auth: crate::sessions::AgentAuth,
    input: CommandJson<chief_reports::Action, ViewReport>,
) -> ReportHttpResult {
    chief_reports::view(state.for_agent(auth), id, input.value).await.map(Json).map_err(HttpError)
}
pub(crate) async fn resend(
    State(state): State<AppState>, Path(id): Path<String>,
    auth: crate::sessions::AgentAuth,
    input: CommandJson<chief_reports::Action, ResendReport>,
) -> ReportHttpResult {
    chief_reports::resend(state.for_agent(auth), id, input.value).await.map(Json).map_err(HttpError)
}
