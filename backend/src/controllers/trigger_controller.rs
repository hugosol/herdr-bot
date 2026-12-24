use axum::{Json, extract::State, http::StatusCode, response::{IntoResponse, Response}};
use serde::{Deserialize, Serialize};

use crate::{AppState, trigger::document::{self, Error, Update}};

use super::{extractors::{CommandAction, CommandJson}, rejected, rejected_owned};

pub(crate) struct Save;
impl CommandAction for Save { const ACTION: &'static str = "保存 Trigger"; }

pub(crate) struct Delete;
impl CommandAction for Delete { const ACTION: &'static str = "删除 Trigger"; }

pub(crate) struct Reload;
impl CommandAction for Reload { const ACTION: &'static str = "重新加载 Trigger"; }

pub(crate) struct ValidateAction;
impl CommandAction for ValidateAction { const ACTION: &'static str = "验证 Trigger 动作"; }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Empty {}

pub(crate) async fn list(State(state): State<AppState>) -> Response {
    respond(document::list(&state).await, StatusCode::INTERNAL_SERVER_ERROR)
}

pub(crate) async fn save(State(state): State<AppState>, input: CommandJson<document::Save, Save>) -> Response {
    respond(document::update(state, Update::Save(input.value)).await, StatusCode::BAD_REQUEST)
}

pub(crate) async fn delete(State(state): State<AppState>, input: CommandJson<document::Delete, Delete>) -> Response {
    respond(document::update(state, Update::Delete(input.value)).await, StatusCode::BAD_REQUEST)
}

pub(crate) async fn reload(State(state): State<AppState>, _: CommandJson<Empty, Reload>) -> Response {
    respond(document::update(state, Update::Reload).await, StatusCode::BAD_REQUEST)
}

pub(crate) async fn validate_action(State(state): State<AppState>, input: CommandJson<document::ValidateAction, ValidateAction>) -> Response {
    let result = document::validate_action(&state, input.value).await.map(|()| serde_json::json!({"valid":true}));
    respond(result, StatusCode::BAD_REQUEST)
}

fn respond(result: Result<impl Serialize, Error>, invalid_file_status: StatusCode) -> Response {
    match result {
        Ok(value) => Json(value).into_response(),
        Err(Error::File(error)) => rejected_owned(
            invalid_file_status,
            "trigger-definitions-invalid",
            format!("Trigger 定义必须是有效的 JSON 数组（第 {} 行，第 {} 列）。", error.line(), error.column()),
        ),
        Err(Error::Read(error)) => {
            eprintln!("[trigger] definitions-read-failed: {error}");
            rejected(StatusCode::INTERNAL_SERVER_ERROR, "trigger-definitions-read-failed", "读取 Trigger 定义失败。")
        }
        Err(Error::Write(error)) => {
            eprintln!("[trigger] definitions-write-failed: {error}");
            rejected(StatusCode::INTERNAL_SERVER_ERROR, "trigger-definitions-write-failed", "写入 Trigger 定义失败。")
        }
        Err(Error::Invalid(error)) => (StatusCode::BAD_REQUEST, Json(error)).into_response(),
        Err(Error::Conflict) => rejected(StatusCode::CONFLICT, "trigger-definitions-conflict", "Trigger 定义已修改；请重新读取后再编辑。"),
        Err(Error::Unavailable) => rejected(StatusCode::SERVICE_UNAVAILABLE, "trigger-runtime-unavailable", "Trigger 调度器不可用。"),
    }
}
