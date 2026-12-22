//! Closed request contracts shared by dock controllers.

use axum::{body::to_bytes, extract::{FromRequest, FromRequestParts, Query, Request}, http::{request::Parts, StatusCode}, response::Response};
use serde::Deserialize;
use super::CommandAction;
use crate::controllers::{rejected_owned, MAX_DOCK_REQUEST_BYTES};

pub(crate) struct UnregisterDock;
impl CommandAction for UnregisterDock {
    const ACTION: &'static str = "取消 Dock 登记";
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DockPathRequest {
    pub id: String,
    pub path: String,
}

impl<S: Send + Sync> FromRequest<S> for DockPathRequest {
    type Rejection = Response;
    async fn from_request(request: Request, _state: &S) -> Result<Self, Self::Rejection> {
    if request.uri().query().is_some_and(|query| !query.is_empty()) {
        return Err(rejected_owned(
            StatusCode::BAD_REQUEST,
            "unexpected-parameters",
            "Dock 命令不接受查询参数：路径只来自请求体。".to_string(),
        ));
    }

    let (_, body) = request.into_parts();
    let bytes = to_bytes(body, MAX_DOCK_REQUEST_BYTES).await.map_err(|_| {
        rejected_owned(
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload-too-large",
            "Dock 请求体超过 64KB 上限。".to_string(),
        )
    })?;
    let body: DockPathRequest = serde_json::from_slice(&bytes).map_err(|_| {
        rejected_owned(
            StatusCode::BAD_REQUEST,
            "invalid-request",
            "无法解析 Dock 命令：请发送 {\"id\":\"稳定 Dock ID\",\"path\":\"服务器目录\"} 形式的 JSON。".to_string(),
        )
    })?;
    Ok(body)

    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DockTargetRequest {
    dock: String,
}

pub(crate) struct DockTarget(pub String);

impl<S: Send + Sync> FromRequest<S> for DockTarget {
    type Rejection = Response;
    async fn from_request(request: Request, _state: &S) -> Result<Self, Self::Rejection> {
    if request.uri().query().is_some_and(|query| !query.is_empty()) {
        return Err(rejected_owned(
            StatusCode::BAD_REQUEST,
            "unexpected-parameters",
            "该命令不接受查询参数：Dock 只来自请求体。".to_string(),
        ));
    }
    let (_, body) = request.into_parts();
    let bytes = to_bytes(body, MAX_DOCK_REQUEST_BYTES).await.map_err(|_| {
        rejected_owned(
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload-too-large",
            "请求体超过 64KB 上限。".to_string(),
        )
    })?;
    let request: DockTargetRequest = serde_json::from_slice(&bytes).map_err(|_| {
        rejected_owned(
            StatusCode::BAD_REQUEST,
            "invalid-request",
            "无法解析请求：请发送 {\"dock\":\"服务器目录\"} 形式的 JSON。".to_string(),
        )
    })?;
    if request.dock.trim().is_empty() {
        return Err(rejected_owned(
            StatusCode::BAD_REQUEST,
            "dock-required",
            "请指定要操作的已登记 dock。".to_string(),
        ));
    }
    Ok(Self(request.dock))

    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BrowseQuery {
    pub dock: String,
    #[serde(default)]
    pub path: String,
}

impl<S: Send + Sync> FromRequestParts<S> for BrowseQuery {
    type Rejection = Response;
    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
    let query = Query::<Self>::from_request_parts(parts, state).await;
    let Query(query) = query.map_err(|_| rejected_owned(
        StatusCode::BAD_REQUEST,
        "invalid-query",
        "读取 Dock 需要 `dock` 参数与可选的 `path` 参数，且不接受其他参数。".to_string(),
    ))?;
    if query.dock.trim().is_empty() {
        return Err(rejected_owned(
            StatusCode::BAD_REQUEST,
            "dock-required",
            "请通过 `dock` 参数指定已登记的 Dock 路径。".to_string(),
        ));
    }
    Ok(query)

    }
}
