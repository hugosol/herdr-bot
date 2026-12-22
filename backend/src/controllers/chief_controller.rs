use axum::{Json, extract::State, response::{IntoResponse, Response}};
use serde::Deserialize;
use serde_json::json;
use crate::{AppState, chief};
use super::responses::HttpError;

pub(crate) fn definition_routes(state: AppState) -> axum::Router<AppState> {
    use axum::{Router, routing::get};
    Router::new()
        .route("/api/tools/scheduler/bots", get(super::bots_controller::list_chief_bots))
        .route("/api/tools/tasks", get(super::tasks_controller::list_tasks))
        .route("/api/tools/tasks/{id}", get(super::tasks_controller::get_task))
        .route("/api/tools/scheduler/maps", get(super::scheduler_controller::list_maps))
        .route("/api/tools/scheduler/maps/{name}", get(super::scheduler_controller::get_map))
        .route("/api/tools/docks", get(super::docks_controller::list_docks))
        .route_layer(axum::middleware::from_fn_with_state(state, require_chief))
}

async fn require_chief(
    State(state): State<AppState>, auth: crate::sessions::AgentAuth,
    request: axum::extract::Request, next: axum::middleware::Next,
) -> Response {
    let state = state.for_agent(auth);
    if let Err(error) = chief::qualify(&state, state.caller_agent()).await {
        return HttpError(error).into_response();
    }
    let response = next.run(request).await;
    match chief::qualify(&state, state.caller_agent()).await {
        Ok(_) => response,
        Err(error) => HttpError(error).into_response(),
    }
}
pub(crate) async fn get_current(State(state): State<AppState>) -> Response {
    match chief::get_current(&state).await {
        Ok(current) => {
            let mut value = json!({"current":current});
            #[cfg(windows)]
            if let Some(agent_id) = current.as_ref().and_then(|claim| claim.agent_id.as_deref())
                && state.pi_durable.is_chief(agent_id)
            {
                value["current"]["target"] = json!({"kind":"pi-durable","agentId":agent_id});
            }
            Json(value).into_response()
        }
        Err(error) => HttpError(error).into_response(),
    }
}
#[derive(Deserialize)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
pub(crate) struct ReleaseRequest { claim_id: String }
pub(crate) async fn release(State(state): State<AppState>, Json(input): Json<ReleaseRequest>) -> Response {
    match chief::release(&state, &input.claim_id).await { Ok(released) => Json(json!({"current":null,"released":released})).into_response(), Err(error) => HttpError(error).into_response() }
}
#[derive(Deserialize)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
pub(crate) struct QualifyRequest { agent_id: String }
pub(crate) async fn qualify(State(state): State<AppState>, auth: crate::sessions::AgentAuth, Json(input): Json<QualifyRequest>) -> Response {
    match chief::qualify(&state.for_agent(auth), &input.agent_id).await { Ok(current) => Json(json!({"current":current})).into_response(), Err(error) => HttpError(error).into_response() }
}
pub(crate) async fn locate(State(state): State<AppState>, _: super::extractors::system::ClosedOperation) -> Response {
    match chief::locate(&state).await { Ok(value) => Json(value).into_response(), Err(error) => HttpError(error).into_response() }
}
