//! HTTP contracts for Dock browsing and opening the registered root on this machine.

use axum::extract::{Extension, FromRequest, Query, Request, State, rejection::QueryRejection};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};

use crate::AppState;
use crate::docks::{self, browse, ExplorerLauncher};
use super::{
    extractors::{docks::BrowseQuery, system::LocalBrowser},
    rejected, rejected_owned, responses::HttpError,
};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DockTreeQuery {
    dock: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TreeResponse {
    #[serde(flatten)]
    tree: browse::DockTreeView,
    can_open_root: bool,
}

pub(crate) async fn read_dock_tree(
    State(state): State<AppState>,
    LocalBrowser(local): LocalBrowser,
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
        Ok(tree) => (
            [(header::CACHE_CONTROL, "no-store")],
            Json(TreeResponse { tree, can_open_root: cfg!(windows) && local }),
        ).into_response(),
        Err(error) => HttpError(error).into_response(),
    }
}

// An externally tagged variant requires exactly one field, never a positional array.
#[derive(Deserialize)]
enum OpenRootRequest {
    #[serde(rename = "dockId")]
    DockId(String),
}

pub(crate) async fn open_dock_root(
    State(state): State<AppState>,
    LocalBrowser(local): LocalBrowser,
    launcher: Option<Extension<ExplorerLauncher>>,
    request: Request,
) -> Response {
    if !cfg!(windows) || !local {
        return rejected(StatusCode::FORBIDDEN, "forbidden", "仅 Windows 本机可以打开 Dock 根目录。");
    }
    if request.uri().query().is_some_and(|query| !query.is_empty()) {
        return rejected(StatusCode::BAD_REQUEST, "unexpected-parameters", "打开 Dock 根目录不接受查询参数。");
    }
    let id = match Json::<OpenRootRequest>::from_request(request, &state).await {
        Ok(Json(OpenRootRequest::DockId(id))) => id,
        Err(error) => return match error.status() {
            StatusCode::UNSUPPORTED_MEDIA_TYPE => rejected(
                StatusCode::UNSUPPORTED_MEDIA_TYPE, "invalid-content-type", "请使用 application/json 提交 Dock ID。",
            ),
            StatusCode::PAYLOAD_TOO_LARGE => rejected(
                StatusCode::PAYLOAD_TOO_LARGE, "payload-too-large", "Dock 请求体超过 64KB 上限。",
            ),
            _ => rejected(StatusCode::BAD_REQUEST, "invalid-request", "请仅提交包含字符串 dockId 的 JSON 对象。"),
        },
    };
    match docks::open_root(&state.docks, &id, launcher.map(|Extension(launcher)| launcher)).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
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
