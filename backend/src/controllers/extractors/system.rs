use std::net::SocketAddr;

use axum::{
    body::to_bytes,
    extract::{ConnectInfo, FromRequest, FromRequestParts, Request},
    http::{HeaderMap, StatusCode, header::{self, AUTHORIZATION}, request::Parts},
    response::{IntoResponse, Response},
};
use serde::Deserialize;

use crate::{controllers::{MAX_REQUEST_BODY_BYTES, rejected, responses::HttpError}, sessions::{self, SessionEvent}};

/// Fixed operations accept neither parameters nor a body, including unreadable bodies.
pub(crate) struct ClosedOperation;

impl<S: Send + Sync> FromRequest<S> for ClosedOperation {
    type Rejection = Response;

    async fn from_request(request: Request, _: &S) -> Result<Self, Self::Rejection> {
        if request.uri().query().is_some_and(|query| !query.is_empty()) {
            return Err(rejected(
                StatusCode::BAD_REQUEST,
                "unexpected-parameters",
                "操作请求不接受查询参数：执行哪个脚本、用什么命令和参数只由服务端配置决定。",
            ));
        }
        match to_bytes(request.into_body(), MAX_REQUEST_BODY_BYTES).await {
            Ok(bytes) if bytes.is_empty() => Ok(Self),
            _ => Err(rejected(
                StatusCode::BAD_REQUEST,
                "unexpected-parameters",
                "操作请求不接受请求体：执行哪个脚本、用什么命令和参数只由服务端配置决定。",
            )),
        }
    }
}

/// Local browser actions require the real TCP peer, never a forwarded address.
pub(crate) struct LocalBrowser(pub bool);

impl<S: Send + Sync> FromRequestParts<S> for LocalBrowser {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let allowed = ConnectInfo::<SocketAddr>::from_request_parts(parts, state)
            .await
            .is_ok_and(|ConnectInfo(peer)| local(peer, &parts.headers));
        Ok(Self(allowed))
    }
}

fn local(peer: SocketAddr, headers: &HeaderMap) -> bool {
    if !crate::sessions::is_local_source(peer.ip()) {
        return false;
    }
    if let Some(site) = headers.get("sec-fetch-site")
        && site != "same-origin"
        && site != "none"
    {
        return false;
    }
    if let Some(host) = headers.get(header::HOST) {
        let Ok(host) = host.to_str() else { return false };
        let Ok(authority) = host.parse::<axum::http::uri::Authority>() else { return false };
        let name = authority.host().trim_matches(['[', ']']);
        if !matches!(name, "localhost" | "pi-argonauts.local")
            && !name.parse().is_ok_and(crate::sessions::is_local_source)
        {
            return false;
        }
        if let Some(origin) = headers.get(header::ORIGIN)
            && origin != format!("http://{host}").as_str()
        {
            return false;
        }
    }
    true
}

/// Source authorization runs before the event's query and body are inspected.
pub(crate) struct LocalSessionSource;

impl<S: Send + Sync> FromRequestParts<S> for LocalSessionSource {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let ConnectInfo(peer) = ConnectInfo::<SocketAddr>::from_request_parts(parts, state)
            .await
            .map_err(IntoResponse::into_response)?;
        sessions::authorize_source(peer.ip()).map_err(|error| HttpError(error).into_response())?;
        Ok(Self)
    }
}

pub(crate) fn credentials(headers: &HeaderMap) -> Result<Option<sessions::Credentials<'_>>, sessions::SessionEventError> {
    let mut ids = headers.get_all("x-argo-agent-id").iter();
    let mut tokens = headers.get_all(AUTHORIZATION).iter();
    let (id, token) = (ids.next(), tokens.next());
    if id.is_none() && token.is_none() { return Ok(None); }
    let agent_id = id.and_then(|value| value.to_str().ok()).filter(|id| !id.is_empty());
    let token = token.and_then(|value| value.to_str().ok()).and_then(|value| value.strip_prefix("Bearer "))
        .filter(|token| !token.is_empty());
    match (agent_id, token) {
        (Some(agent_id), Some(token)) if ids.next().is_none() && tokens.next().is_none() => {
            Ok(Some(sessions::Credentials { agent_id, token }))
        }
        _ => Err(sessions::SessionEventError::InvalidCredentials),
    }
}

impl FromRequestParts<crate::AppState> for sessions::AgentAuth {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &crate::AppState) -> Result<Self, Self::Rejection> {
        LocalSessionSource::from_request_parts(parts, state).await?;
        let credentials = credentials(&parts.headers).and_then(|auth| auth.ok_or(sessions::SessionEventError::InvalidCredentials))
            .map_err(|error| HttpError(error).into_response())?;
        state.sessions.authenticate(credentials).await.map_err(|error| HttpError(error).into_response())
    }
}

pub(crate) struct SessionEventBody(pub SessionEvent);

impl<S: Send + Sync> FromRequest<S> for SessionEventBody {
    type Rejection = Response;

    async fn from_request(request: Request, _: &S) -> Result<Self, Self::Rejection> {
        if request.uri().query().is_some_and(|query| !query.is_empty()) {
            return Err(rejected(StatusCode::BAD_REQUEST, "unexpected-parameters", "会话事件请求不接受查询参数：事件内容只来自请求体。"));
        }
        let bytes = to_bytes(request.into_body(), MAX_REQUEST_BODY_BYTES).await
            .map_err(|_| rejected(StatusCode::PAYLOAD_TOO_LARGE, "payload-too-large", "会话事件请求体超过 8KB 上限。"))?;
        serde_json::from_slice(&bytes).map(Self)
            .map_err(|_| rejected(StatusCode::BAD_REQUEST, "invalid-event", "会话事件无法解析：请发送与事件种类匹配的 sessionId 或 agentId。"))
    }
}

/// A monitoring command states the target selection rather than toggling it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct MonitoringCommand {
    pub agent_id: String,
    pub selected: bool,
}

impl<S: Send + Sync> FromRequest<S> for MonitoringCommand {
    type Rejection = Response;

    async fn from_request(request: Request, _: &S) -> Result<Self, Self::Rejection> {
        if request.uri().query().is_some_and(|query| !query.is_empty()) {
            return Err(rejected(
                StatusCode::BAD_REQUEST,
                "unexpected-parameters",
                "监听命令不接受查询参数：目标会话与目标选中值只来自请求体。",
            ));
        }
        let bytes = to_bytes(request.into_body(), MAX_REQUEST_BODY_BYTES).await
            .map_err(|_| rejected(StatusCode::PAYLOAD_TOO_LARGE, "payload-too-large", "监听命令请求体超过 8KB 上限。"))?;
        serde_json::from_slice(&bytes)
            .map_err(|_| rejected(StatusCode::BAD_REQUEST, "invalid-monitoring", "监听命令无法解析：请发送 {agentId, selected} 形式的合法命令。"))
    }
}
