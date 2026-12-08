use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::json;

use crate::{
    AppState,
    chief_topology::{ChatNode, ChatParent},
};

#[derive(Deserialize)]
pub(crate) struct TopologyQuery {
    root: Option<String>,
}

async fn rebuild_spawns(state: &AppState, delegations: &[ChatNode]) -> Vec<ChatNode> {
    let Ok(crate::runs::RunOutcome::Value(list)) = crate::runs::list_runs(state.clone()).await else {
        return Vec::new();
    };
    let mut nodes = Vec::new();
    for entry in list["runs"].as_array().into_iter().flatten() {
        let Some(run) = entry.get("run") else { continue };
        let Some(run_id) = run["id"].as_str() else { continue };
        let Some(delegation_id) = run["origin"]["delegationId"].as_str() else { continue };
        let delegation = delegations.iter().find(|node| node.delegation_id == delegation_id);
        for (node_id, node) in run["nodes"].as_object().into_iter().flatten() {
            let execution = &node["execution"];
            let (Some(chat_id), Some(execution_id), Some(task_id)) = (
                execution["chat"]["chatId"].as_str(),
                execution["id"].as_str(),
                execution["taskId"].as_str(),
            ) else { continue };
            nodes.push(ChatNode {
                chat_id: chat_id.to_owned(),
                root: delegation.map(|node| node.root.clone()).unwrap_or_default(),
                parent: ChatParent::Task {
                    run_id: run_id.to_owned(),
                    node_id: node_id.clone(),
                    execution_id: execution_id.to_owned(),
                },
                delegation_id: String::new(),
                source_task_id: task_id.to_owned(),
                run_id: Some(run_id.to_owned()),
                claim_id: delegation.map(|node| node.claim_id.clone()).unwrap_or_default(),
                created_at: 0,
            });
        }
    }
    nodes
}

/// Read-only view of the chief-rooted dispatch tree. Missing nodes are
/// backfilled from the independent delegation journal; an empty projection is
/// also rebuilt from Run files so task-spawned chats survive its loss.
pub(crate) async fn topology(
    State(state): State<AppState>,
    Query(query): Query<TopologyQuery>,
) -> Response {
    if state.topology.needs_backfill().unwrap_or(true) {
        let delegations = state.delegations.nodes().unwrap_or_default();
        let mut nodes = delegations.clone();
        nodes.extend(rebuild_spawns(&state, &delegations).await);
        if let Err(error) = state.topology.backfill(nodes) {
            eprintln!("chat topology backfill failed: {error:?}");
        }
    } else if let Ok(nodes) = state.delegations.nodes() {
        if let Err(error) = state.topology.merge(nodes) {
            eprintln!("chat topology rebuild failed: {error:?}");
        }
    }
    match state.topology.view(query.root.as_deref()) {
        Ok(chats) => Json(json!({"version": crate::chief_topology::TOPOLOGY_VERSION, "chats": chats})).into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()).into_response(),
    }
}
