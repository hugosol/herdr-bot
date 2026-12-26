//! HTTP parsing and response mappings for dock Git commands.
use axum::{Json, body::to_bytes, extract::{Query, Request, State}, extract::rejection::QueryRejection, http::StatusCode, response::{IntoResponse, Response}};
use serde::{Deserialize, Serialize};
use crate::AppState;
use super::MAX_DOCK_REQUEST_BYTES;
use crate::docks::git::{self, operations};
use super::{rejected_owned, extractors::docks::DockTarget, responses::{HttpError, dock_git::{CommitResponse, CheckResponse, SyncResponse}}};

/// 一次 Git 状态请求的查询参数：只需要登记路径。
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct GitStatusQuery {
    dock: String,
    #[serde(default)]
    refresh: bool,
}

/// Dock 列表上的角标概览：每个登记项的待提交项数或明确错误。
#[derive(Debug, Serialize)]
struct DockOverviewResponse {
    docks: Vec<git::DockSummary>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DockOverviewQuery {
    offset: Option<usize>,
}

pub(crate) async fn docks_overview(
    State(state): State<AppState>,
    query: Result<Query<DockOverviewQuery>, QueryRejection>,
) -> Response {
    let Ok(Query(q)) = query else {
        return rejected_owned(StatusCode::BAD_REQUEST, "invalid-query", "Dock 概览查询参数无效。".into());
    };
    match operations::overview(&state, q.offset).await {
        Ok(docks) => (StatusCode::OK, Json(DockOverviewResponse { docks })).into_response(),
        Err(error) => HttpError(error).into_response(),
    }
}

/// “读取 Git 状态”：当前分支与待提交变更；普通目录返回 `repository: false`。
pub(crate) async fn dock_git_status(
    State(state): State<AppState>,
    query: Result<Query<GitStatusQuery>, QueryRejection>,
) -> Response {
    let Query(query) = match query {
        Ok(query) => query,
        Err(_) => {
            return rejected_owned(
                StatusCode::BAD_REQUEST,
                "invalid-query",
                "读取 Git 状态需要 `dock` 参数，可选布尔参数 `refresh`，且不接受其他参数。"
                    .to_string(),
            );
        }
    };
    if query.dock.trim().is_empty() {
        return rejected_owned(
            StatusCode::BAD_REQUEST,
            "dock-required",
            "请通过 `dock` 参数指定已登记的 Dock 路径。".to_string(),
        );
    }
    match operations::status(&state, &query.dock, query.refresh).await {
        Ok(status) => (StatusCode::OK, Json(status)).into_response(),
        Err(error) => HttpError(error).into_response(),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct HistoryQuery {
    dock: String,
    branch: Option<String>,
    #[serde(default)]
    query: String,
    #[serde(default)]
    offset: usize,
}

pub(crate) async fn dock_git_history(
    State(state): State<AppState>,
    query: Result<Query<HistoryQuery>, QueryRejection>,
) -> Response {
    let Ok(Query(q)) = query else {
        return rejected_owned(StatusCode::BAD_REQUEST, "invalid-query", "提交历史查询参数无效。".into());
    };
    match operations::history(&state, &q.dock, q.branch, q.query, q.offset).await {
        Ok(history) => Json(history).into_response(),
        Err(error) => HttpError(error).into_response(),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RevisionQuery {
    dock: String,
    id: String,
}

pub(crate) async fn dock_git_revision(
    State(state): State<AppState>,
    query: Result<Query<RevisionQuery>, QueryRejection>,
) -> Response {
    let Ok(Query(q)) = query else {
        return rejected_owned(StatusCode::BAD_REQUEST, "invalid-query", "选择提交需要 Dock 和提交 ID。".into());
    };
    match operations::revision(&state, &q.dock, q.id).await {
        Ok(revision) => Json(revision).into_response(),
        Err(error) => HttpError(error).into_response(),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RecordsQuery {
    dock: String,
    source: Option<String>,
    target: Option<String>,
    merge: Option<String>,
    #[serde(default)]
    offset: usize,
}

pub(crate) async fn dock_git_records(
    State(state): State<AppState>,
    query: Result<Query<RecordsQuery>, QueryRejection>,
) -> Response {
    use git::history::RecordRange;
    let invalid = || rejected_owned(StatusCode::BAD_REQUEST, "invalid-query", "提交记录需要一对源和目标，或单个合并提交 ID。".into());
    let Ok(Query(q)) = query else { return invalid() };
    let range = match (q.source, q.target, q.merge) {
        (Some(source), Some(target), None) => RecordRange::Mainline { source, target },
        (None, None, Some(id)) => RecordRange::Merge(id),
        _ => return invalid(),
    };
    match operations::records(&state, &q.dock, range, q.offset).await {
        Ok(records) => Json(records).into_response(),
        Err(error) => HttpError(error).into_response(),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CompareQuery {
    dock: String,
    source: String,
    target: String,
}

pub(crate) async fn dock_git_compare(
    State(state): State<AppState>,
    query: Result<Query<CompareQuery>, QueryRejection>,
) -> Response {
    let Ok(Query(q)) = query else {
        return rejected_owned(StatusCode::BAD_REQUEST, "invalid-query", "比较需要 dock、源和目标。".into());
    };
    let range = git::Revisions { source: q.source, target: q.target, expected_head: None };
    match operations::compare(&state, &q.dock, range).await {
        Ok(result) => Json(result).into_response(),
        Err(error) => HttpError(error).into_response(),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct DiffQuery {
    dock: String,
    path: String,
    #[serde(default)]
    old_path: Option<String>,
    source: Option<String>,
    target: Option<String>,
    expected_head: Option<String>,
}

/// 未指定比较双方时，按默认比较读取 HEAD 与工作树内容。
///
/// 新增、删除、已识别重命名与部分暂存都使用同一入口；旧路径只用于定位 Git 历史内容，仍先经过
/// Dock 根边界检查。任一侧超限或二进制时返回明确限制，不返回完整内容。
pub(crate) async fn dock_change_diff(
    State(state): State<AppState>,
    query: Result<Query<DiffQuery>, QueryRejection>,
) -> Response {
    let Query(query) = match query {
        Ok(query) => query,
        Err(_) => {
            return rejected_owned(
                StatusCode::BAD_REQUEST,
                "invalid-query",
                "审查 diff 需要 `dock` 与 `path` 参数，可选 `oldPath` 及一对 `source`、`target`。"
                    .to_string(),
            );
        }
    };
    if query.dock.trim().is_empty() {
        return rejected_owned(
            StatusCode::BAD_REQUEST,
            "dock-required",
            "请通过 `dock` 参数指定已登记的 Dock 路径。".to_string(),
        );
    }
    if query.path.trim().is_empty() {
        return rejected_owned(
            StatusCode::BAD_REQUEST,
            "invalid-query",
            "审查 diff 需要非空的 `path` 参数。".to_string(),
        );
    }

    let range = match (query.source, query.target) {
        (None, None) if query.expected_head.is_none() => None,
        (Some(source), Some(target)) => Some(git::Revisions { source, target, expected_head: query.expected_head }),
        _ => return rejected_owned(StatusCode::BAD_REQUEST, "invalid-query", "必须同时指定源和目标。".into()),
    };
    match operations::diff(&state, &query.dock, query.path, query.old_path, range).await {
        Ok(diff) => (StatusCode::OK, Json(diff)).into_response(),
        Err(error) => HttpError(error).into_response(),
    }
}

/// 一次提交请求：服务器目录、非空提交信息，以及页面展示的审查版本标识。
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DockCommitRequest {
    dock: String,
    message: String,
    review_token: String,
}



/// “经审查复核的整仓提交”。
///
/// 页面与直接请求都拒绝空信息、普通目录、阻塞状态和失效审查；被拒绝的请求不会产生 Git 写入。
/// 请求被接受后，执行放在独立任务里：客户端断线不会取消已经开始的提交，也不会在别处重放。
pub(crate) async fn commit_dock(State(state): State<AppState>, request: Request) -> Response {
    if request.uri().query().is_some_and(|query| !query.is_empty()) {
        return rejected_owned(
            StatusCode::BAD_REQUEST,
            "unexpected-parameters",
            "提交请求不接受查询参数：dock、提交信息与审查版本只来自请求体。".to_string(),
        );
    }

    let (_, body) = request.into_parts();
    let bytes = match to_bytes(body, MAX_DOCK_REQUEST_BYTES).await {
        Ok(bytes) => bytes,
        Err(_) => {
            return rejected_owned(
                StatusCode::BAD_REQUEST,
                "payload-too-large",
                "提交请求体超过 64KB 上限。".to_string(),
            );
        }
    };
    let request: DockCommitRequest = match serde_json::from_slice(&bytes) {
        Ok(request) => request,
        Err(_) => {
            return rejected_owned(
                StatusCode::BAD_REQUEST,
                "invalid-request",
                "无法解析提交请求：请发送 {\"dock\":\"服务器目录\",\"message\":\"提交信息\",\"reviewToken\":\"审查版本\"} 形式的 JSON。"
                    .to_string(),
            );
        }
    };
    if request.dock.trim().is_empty() {
        return rejected_owned(
            StatusCode::BAD_REQUEST,
            "dock-required",
            "请指定要提交的已登记 dock。".to_string(),
        );
    }
    match operations::commit(state, &request.dock, request.message, request.review_token).await {
        Ok((dock, outcome)) => CommitResponse(dock, outcome).into_response(),
        Err(error) => HttpError(error).into_response(),
    }
}







/// “检查远端”：真实 fetch 当前分支已有 upstream 的远端，成功后返回刷新后的完整 Git 状态。
///
/// 检查不要求工作树干净，也不修改工作树、索引或本地分支；普通目录、detached HEAD 与没有远端
/// upstream 的状态分别明确拒绝。检查与 Commit/Sync 共用同一份仓库写操作资格。
pub(crate) async fn check_dock_remote(State(state): State<AppState>, DockTarget(dock): DockTarget) -> Response {
    match operations::check(&state, &dock).await {
        Ok(outcome) => CheckResponse(outcome).into_response(),
        Err(error) => HttpError(error).into_response(),
    }
}

/// “按既有 upstream 同步”：检查远端 → pull → 按需 push。
///
/// 页面与直接请求都拒绝普通目录、脏工作树、detached HEAD、冲突或未完成流程，以及没有远端
/// upstream 的状态。执行放在独立任务里：客户端断线不会取消已接受的同步，也不会重放。
pub(crate) async fn sync_dock(State(state): State<AppState>, DockTarget(dock): DockTarget) -> Response {
    match operations::sync(state, &dock).await {
        Ok((dock, outcome)) => SyncResponse(dock, outcome).into_response(),
        Err(error) => HttpError(error).into_response(),
    }
}




