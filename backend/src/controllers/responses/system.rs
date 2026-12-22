use axum::{http::StatusCode, response::{IntoResponse, Response}};

use crate::{MonitorRefusal, operations::ExecutionError, sessions::SessionEventError};
use crate::controllers::rejected;
use super::HttpError;

impl IntoResponse for HttpError<SessionEventError> {
    fn into_response(self) -> Response {
        match self.0 {
            SessionEventError::Forbidden => rejected(StatusCode::FORBIDDEN, "forbidden", "会话事件写入只接受本机来源：局域网设备不能伪造或刷面板。"),
            SessionEventError::InvalidCredentials => rejected(StatusCode::UNAUTHORIZED, "invalid-agent-credentials", "缺少有效的 Agent 接入凭据。"),
            SessionEventError::Offline => rejected(StatusCode::CONFLICT, "agent-offline", "Agent 当前离线；仅有效心跳可以恢复在线。"),
            SessionEventError::InvalidNativeSession => rejected(StatusCode::BAD_REQUEST, "invalid-native-session", "需要受支持的 harness 类型、原生会话标识与工作目录。"),
            error @ (SessionEventError::SessionOccupied | SessionEventError::AgentOccupied) => {
                let (code, message) = error.launch_denial().expect("occupancy denial");
                rejected(StatusCode::CONFLICT, code, message)
            }
            SessionEventError::Ungrouped => rejected(StatusCode::CONFLICT, "session-ungrouped", "已保存原生会话，但尚未确定 Agent 分组，未授予接入资格。"),
            SessionEventError::HistorySaveFailed | SessionEventError::RoleConflict | SessionEventError::RoleUnverified => {
                let (code, message) = self.0.launch_denial().expect("launch denial");
                let status = if matches!(self.0, SessionEventError::RoleConflict) { StatusCode::CONFLICT }
                    else { StatusCode::INTERNAL_SERVER_ERROR };
                rejected(status, code, message)
            }
            SessionEventError::EntropyUnavailable => rejected(StatusCode::INTERNAL_SERVER_ERROR, "entropy-unavailable", "无法为 Agent 签发登记凭据。"),
            SessionEventError::LaunchMismatch => rejected(StatusCode::CONFLICT, "launch-mismatch", "上报不属于当前启动的目标和原生会话。"),
            SessionEventError::Chief(error) => HttpError(*error).into_response(),
        }
    }
}

impl IntoResponse for HttpError<MonitorRefusal> {
    fn into_response(self) -> Response {
        match self.0 {
            MonitorRefusal::UnknownSession => rejected(
                StatusCode::NOT_FOUND,
                "unknown-session",
                "该会话尚未注册：监听只针对当前存在的会话。",
            ),
            MonitorRefusal::NotEligible => rejected(
                StatusCode::CONFLICT,
                "session-not-eligible",
                "该会话当前不满足新增监听的条件：只有在线且工作中的会话可以开始监听。",
            ),
            MonitorRefusal::CountdownActive => rejected(
                StatusCode::CONFLICT,
                "shutdown-in-progress",
                "已有活动倒计时：期间不接受新增监听，需要先取消当前安排。",
            ),
        }
    }
}

impl IntoResponse for HttpError<ExecutionError> {
    fn into_response(self) -> Response {
        match self.0 {
            ExecutionError::Busy => rejected(StatusCode::CONFLICT, "operation-in-progress", "已有脚本操作正在执行：本次请求没有被执行，也不会在当前操作结束后被补做。"),
            ExecutionError::ResultUnavailable => rejected(StatusCode::INTERNAL_SERVER_ERROR, "operation-result-unavailable", "本次操作没有送回结果：脚本的执行结果无法确认。"),
        }
    }
}
