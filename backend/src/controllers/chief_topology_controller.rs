use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::json;

use crate::AppState;

#[derive(Deserialize)]
pub(crate) struct TopologyQuery {
    root: Option<String>,
}


/// Read-only view of the chief-rooted dispatch tree. Missing nodes are
/// backfilled from the independent delegation journal; an empty projection is
/// also rebuilt from Run files so task-spawned agents survive its loss.
pub(crate) async fn topology(
    State(state): State<AppState>,
    Query(query): Query<TopologyQuery>,
) -> Response {
    if state.topology.needs_backfill().unwrap_or(true) {
        let delegations = state.delegations.nodes().unwrap_or_default();
        let nodes = delegations.clone();
        if let Err(error) = state.topology.backfill(nodes) {
            eprintln!("agent topology backfill failed: {error:?}");
        }
    } else if let Ok(nodes) = state.delegations.nodes() {
        if let Err(error) = state.topology.merge(nodes) {
            eprintln!("agent topology rebuild failed: {error:?}");
        }
    }
    match state.topology.view(query.root.as_deref()) {
        Ok(agents) => Json(json!({"version": crate::chief_topology::TOPOLOGY_VERSION, "agents": agents})).into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()).into_response(),
    }
}
