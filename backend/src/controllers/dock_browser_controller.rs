//! HTTP query parsing and response mapping for read-only dock browsing.

use axum::extract::{Query, State, rejection::QueryRejection};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;

use crate::AppState;
use crate::docks::browse;
use super::rejected_owned;
use super::{extractors::docks::BrowseQuery, responses::HttpError};



#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DockTreeQuery {
    dock: String,
}

pub(crate) async fn read_dock_tree(
    State(state): State<AppState>,
    query: Result<Query<DockTreeQuery>, QueryRejection>,
) -> Response {
    let query = match query {
        Ok(Query(query)) => query,
        Err(_) => return rejected_owned(
            StatusCode::BAD_REQUEST,
            "invalid-query",
            "读取 Dock 目录树需要唯一的 `dock` 参数，且不接受其他参数。".to_string(),
        ),
    };
    if query.dock.trim().is_empty() {
        return rejected_owned(
            StatusCode::BAD_REQUEST,
            "dock-required",
            "请通过 `dock` 参数指定已登记的 Dock 路径。".to_string(),
        );
    }
    match browse::tree(&state, &query.dock).await {
        Ok(view) => (StatusCode::OK, Json(view)).into_response(),
        Err(error) => HttpError(error).into_response(),
    }
}

pub(crate) async fn list_dock_entries(
    State(state): State<AppState>,
    query: BrowseQuery,
) -> Response {
    match browse::directory(&state, &query.dock, query.path).await {
        Ok(view) => (StatusCode::OK, Json(view)).into_response(),
        Err(error) => HttpError(error).into_response(),
    }
}

pub(crate) async fn read_dock_file(
    State(state): State<AppState>,
    query: BrowseQuery,
) -> Response {
    match browse::file(&state, &query.dock, query.path).await {
        Ok(view) => (StatusCode::OK, Json(view)).into_response(),
        Err(error) => HttpError(error).into_response(),
    }
}






