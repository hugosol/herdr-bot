use axum::{Json, extract::State, http::StatusCode, response::{IntoResponse, Response}};

use crate::{AppState, trigger::{self, DefinitionFileError}};

use super::{rejected, rejected_owned};

pub(crate) async fn list(State(state): State<AppState>) -> Response {
    let path = state.trigger_definitions;
    match tokio::task::spawn_blocking(move || trigger::list_definitions(&path)).await {
        Ok(Ok(definitions)) => Json(definitions).into_response(),
        Ok(Err(DefinitionFileError::Invalid(error))) => rejected_owned(
            StatusCode::INTERNAL_SERVER_ERROR,
            "trigger-definitions-invalid",
            format!("Trigger 定义必须是有效的 JSON 数组（第 {} 行，第 {} 列）。", error.line(), error.column()),
        ),
        Ok(Err(DefinitionFileError::Read(_))) | Err(_) => rejected(
            StatusCode::INTERNAL_SERVER_ERROR,
            "trigger-definitions-read-failed",
            "读取 Trigger 定义失败。",
        ),
    }
}
