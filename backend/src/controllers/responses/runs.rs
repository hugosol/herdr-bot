use axum::{Json, http::StatusCode, response::{IntoResponse, Response}};
use crate::runs::RunError;
use super::HttpError;

impl IntoResponse for HttpError<RunError> {
    fn into_response(self) -> Response {
        match self.0 {
            RunError::Invalid(value) => (StatusCode::BAD_REQUEST, Json(value)).into_response(),
            RunError::Conflict(value) => (StatusCode::CONFLICT, Json(value)).into_response(),
            RunError::Failed(value) => (StatusCode::INTERNAL_SERVER_ERROR, Json(value)).into_response(),
            RunError::Preflight(error) => HttpError(error).into_response(),
            RunError::PreparedRejected { id, failure } => {
                let mut value = failure.into_payload();
                value["runId"] = id.into();
                (StatusCode::BAD_REQUEST, Json(value)).into_response()
            }
        }
    }
}
