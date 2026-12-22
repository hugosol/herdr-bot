//! 会话事件写入端点（`POST /api/sessions/events`）与会话内存态。
//!
//! 每个用例都经 [`TestServer`] 的真实监听端口发出请求，因此驱动的是交付运行时同一份路由；会话表由
//! 用例自己持有并经 `app_with_sessions` 注入，于是「浏览器可见的变化」能同时被订阅到——读路径（SSE）
//! 落地之前，这份订阅就是可见变化的观测面。
//!
//! 覆盖登记回执、独立 Agent、凭据拒绝、状态 upsert 与注销。视图不含凭据、`sessionFile` 或 `pid`。
//! 还验证非法事件 `400`、超过 8KB `413`、
//! 带查询串 `400`、未知路径 `unknown-endpoint`。

#[path = "../common/mod.rs"]
mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{AgentCredentials, HttpResponse, TestServer, post_json_over_tcp, post_over_tcp};
use pi_argonauts::sessions::observation::Observation;
use pi_argonauts::sessions::{SessionPolicy, SessionsState};
use pi_argonauts::{PowerOff, PowerOffFailure};
use serde_json::{Value, json};
use tokio::sync::broadcast;

/// 会话事件用例绝不接触关机路径；这个动作只会在路由接错时立刻把用例打失败。
struct NeverPowerOff;

impl PowerOff for NeverPowerOff {
    fn power_off(&self) -> Result<(), PowerOffFailure> {
        panic!("会话事件用例不应触发关机");
    }
}

/// 一个用例独占的服务：真实监听端口的应用，加上可订阅的同一份会话表。
struct SessionServer {
    server: TestServer,
    sessions: Arc<SessionsState>,
    frames: broadcast::Receiver<Observation>,
    _storage: common::TempDir,
}

impl SessionServer {
    async fn start() -> Self {
        let storage = common::TempDir::new("session event history");
        let config = common::config(Path::new("unused.bat"), storage.path());
        let sessions = Arc::new(SessionsState::new());
        let frames = sessions.observation().subscribe();
        let app =
            pi_argonauts::app_with_sessions(&config, Arc::new(NeverPowerOff), Arc::clone(&sessions));
        Self {
            server: TestServer::start_app(app).await,
            sessions,
            frames,
            _storage: storage,
        }
    }

    /// 经真 TCP 提交一条会话事件。
    async fn post(&mut self, body: &str) -> HttpResponse {
        post_json_over_tcp(self.server.addr(), "/api/sessions/events", body).await
    }

    async fn register(&self, id: &str) -> AgentCredentials {
        AgentCredentials::register(self.server.addr(), id, json!({"cwd":"C:/work","harness":"omp"})).await
    }

    async fn event(&self, agent: &AgentCredentials, kind: &str, data: Option<Value>) -> HttpResponse {
        agent.event(self.server.addr(), kind, data).await
    }

    /// 取走当前已发布的全部帧。
    fn drain_frames(&mut self) -> Vec<Observation> {
        let mut frames = Vec::new();
        while let Ok(frame) = self.frames.try_recv() {
            frames.push(frame);
        }
        frames
    }

    /// 取走写入之后必然已经发布的那一帧：写入在返回响应之前发出，所以读到响应就必然能收到。
    fn take_frame(&mut self) -> Observation {
        let mut frames = self.drain_frames();
        assert_eq!(frames.len(), 1, "本次写入应恰好发布一帧：{frames:?}");
        frames.remove(0)
    }

    /// 断言本次写入没有产生任何可见变化（幂等：纯心跳、同值状态）。
    fn assert_no_frame(&mut self) {
        let frames = self.drain_frames();
        assert!(frames.is_empty(), "本次写入不应发布任何帧：{frames:?}");
    }
}

/// 响应体必须是 JSON。
fn body_of(response: &HttpResponse) -> Value {
    serde_json::from_str(&response.body).unwrap_or_else(|e| {
        panic!(
            "响应体必须是 JSON（HTTP {}）：{e}：{}",
            response.status, response.body
        )
    })
}

fn registration(response: &HttpResponse, online_count: usize) -> AgentCredentials {
    let agent = AgentCredentials::from_registration(response);
    assert!(!agent.agent_id.is_empty());
    assert!(!agent.token.is_empty());
    let mut body = body_of(response);
    body.as_object_mut().unwrap().remove("token");
    assert_eq!(body, json!({
        "outcome":"registered", "onlineCount":online_count, "historySaved":true,
        "agentId":agent.agent_id,
    }));
    agent
}

/// 断言一次成功回执：HTTP 200 且恰好是 `{outcome}`。
fn assert_outcome(response: &HttpResponse, outcome: &str) {
    assert_eq!(response.status, 200, "响应体：{}", response.body);
    assert_eq!(body_of(response), json!({ "outcome": outcome }));
}

/// 断言一次拒绝：HTTP 状态码 + 复用既有形状的 `{code, message}`（中文说明不为空）。
fn assert_rejected(response: &HttpResponse, status: u16, code: &str) {
    assert_eq!(response.status, status, "响应体：{}", response.body);
    let body = body_of(response);
    assert_eq!(body["code"], code, "响应体：{}", response.body);
    assert!(
        body["message"].as_str().is_some_and(|m| !m.is_empty()),
        "拒绝必须带中文说明：{}",
        response.body
    );
}

/// 取出一帧 upsert 的会话视图，并断言它恰好是契约里的形状。
fn upsert_view(frame: Observation) -> Value {
    let Observation::SessionUpsert(view) = frame else {
        panic!("应发布一帧会话 upsert：{frame:?}");
    };
    serde_json::to_value(view).expect("会话视图必须可序列化")
}

/// 生命周期阈值只有一处：缺省策略的在线有效期是 10 秒、离线保留期是 30 秒，
/// 两个边界都含在**保留**一侧——恰好等于阈值的登记仍在窗口内，超过 1 毫秒才翻或清除。
#[test]
fn the_default_windows_are_inclusive_at_their_boundaries() {
    let policy = SessionPolicy::default();
    assert_eq!(policy.online(), Duration::from_secs(10), "缺省在线有效期");
    assert_eq!(
        policy.retention(),
        Duration::from_secs(30),
        "缺省离线保留期"
    );
    assert_eq!(
        policy.expiry(),
        Duration::from_secs(40),
        "清除阈值是两个窗口之和"
    );

    let last_seen = Instant::now();
    assert!(policy.is_online(last_seen, last_seen), "刚写入必然在线");
    assert!(
        policy.is_online(last_seen, last_seen + Duration::from_secs(10)),
        "恰 10s 仍在线"
    );
    assert!(
        !policy.is_online(
            last_seen,
            last_seen + Duration::from_secs(10) + Duration::from_millis(1)
        ),
        "超过 10s 即离线"
    );

    assert!(
        !policy.is_expired(last_seen, last_seen + Duration::from_secs(40)),
        "恰 40s 仍保留登记"
    );
    assert!(
        policy.is_expired(
            last_seen,
            last_seen + Duration::from_secs(40) + Duration::from_millis(1)
        ),
        "超过 40s 由维护清除"
    );
}

/// register 建行并按契约回带在线会话数；视图只有契约字段，可空字段缺省即省略。
#[tokio::test]
async fn register_reports_online_count_and_publishes_the_view() {
    let mut server = SessionServer::start().await;

    let response = server
        .post(r#"{"sessionId":"s1","kind":"register","data":{"cwd":"C:/work","harness":"omp","forkSources":[{"kind":"root","sessionId":"s1"}]}}"#)
        .await;
    let agent = registration(&response, 1);
    assert_eq!(upsert_view(server.take_frame()), json!({
        "agentId":agent.agent_id, "sessionId":"s1", "displayName":"s1", "harness":"omp", "cwd":"C:/work", "business":false, "online":true, "deliverable":false, "roundSequence":0,
    }));
}

#[tokio::test]
async fn harness_round_trips_through_upserts_and_snapshots() {
    let mut server = SessionServer::start().await;
    for (index, harness) in ["pi", "omp"].into_iter().enumerate() {
        let response = server.post(&json!({
            "sessionId":"native", "kind":"register", "data":{"cwd":"C:/work","harness":harness,
                "forkSources":[{"kind":"root","sessionId":"native"}]},
        }).to_string()).await;
        let agent = registration(&response, index + 1);
        let view = upsert_view(server.take_frame());
        let snapshot = serde_json::to_value(server.sessions.snapshot().await).unwrap();
        assert!(snapshot.as_array().unwrap().contains(&view));
        assert_eq!(view["agentId"], agent.agent_id);
        assert_eq!(view["harness"], harness);
    }
    let unsupported = server.post(r#"{"sessionId":"unsupported","kind":"register","data":{"cwd":"C:/work","harness":"future-harness"}}"#).await;
    assert_rejected(&unsupported, 400, "invalid-native-session");
    server.assert_no_frame();
}

/// 注册时的展示字段是快照：`sessionName`/`model` 进视图，`sessionFile`/`pid` 只存下不下发；
/// 缺省或显式 `null` 的可空字段一律省略。
#[tokio::test]
async fn register_keeps_optional_fields_out_of_the_view_unless_present() {
    let mut server = SessionServer::start().await;

    let response = server
        .post(
            r#"{"sessionId":"s1","kind":"register","data":{"cwd":"C:/work","harness":"omp","sessionName":"面板调试",
                "sessionFile":"C:/s.jsonl","model":"opus-4.6","pid":4242,"forkSources":[{"kind":"root","sessionId":"s1"}]}}"#,
        )
        .await;
    let first = registration(&response, 1);
    assert_eq!(upsert_view(server.take_frame()), json!({
        "agentId":first.agent_id, "sessionId":"s1", "harness":"omp", "sessionName":"面板调试", "displayName":"面板调试",
        "cwd":"C:/work", "model":"opus-4.6", "business":false, "online":true, "deliverable":false, "roundSequence":0,
    }));

    let response = server.post(
        r#"{"sessionId":"s2","kind":"register","data":{"cwd":"C:/w2","harness":"pi","sessionName":null,"model":null,"forkSources":[{"kind":"root","sessionId":"s2"}]}}"#,
    ).await;
    let second = registration(&response, 2);
    assert_eq!(upsert_view(server.take_frame()), json!({
        "agentId":second.agent_id, "sessionId":"s2", "displayName":"s2", "harness":"pi", "cwd":"C:/w2", "business":false, "online":true, "deliverable":false, "roundSequence":0,
    }));
}

#[tokio::test]
async fn registration_cannot_adopt_a_agent_by_supplying_its_id() {
    let mut server = SessionServer::start().await;
    let existing = server.register("s1").await;
    server.take_frame();
    let attempt = json!({"kind":"register", "sessionId":"s1", "agentId":existing.agent_id,
        "data":{"cwd":"C:/work","harness":"omp"}});
    assert_rejected(&server.post(&attempt.to_string()).await, 400, "invalid-event");
    server.assert_no_frame();
    assert_outcome(&server.event(&existing, "heartbeat", None).await, "accepted");
}

#[tokio::test]
async fn session_identity_fork_groups_duplicate_registration_does_not_publish_or_reset_state() {
    let mut server = SessionServer::start().await;
    let first = server.register("native").await;
    server.take_frame();
    assert_outcome(&server.event(&first, "state", Some(json!({"value":"awaiting-input"}))).await, "accepted");
    let original = upsert_view(server.take_frame());

    let duplicate = server.post(r#"{"sessionId":"native","kind":"register","data":{"cwd":"C:/different","harness":"omp"}}"#).await;
    assert_rejected(&duplicate, 409, "session-occupied");
    server.assert_no_frame();
    assert_eq!(serde_json::to_value(server.sessions.snapshot().await).unwrap(), json!([original]));
    assert_outcome(&server.event(&first, "heartbeat", None).await, "accepted");
}

/// state 与带状态的心跳都写进同一个状态字段；同值（含纯心跳）不产生任何可见变化。
#[tokio::test]
async fn heartbeat_only_publishes_real_name_changes_and_keeps_the_native_identity() {
    let mut server = SessionServer::start().await;
    let agent = server.register("native").await;
    assert_eq!(upsert_view(server.take_frame())["displayName"], "native");
    for (name, expected) in [(json!("Renamed"), "Renamed"), (Value::Null, "native")] {
        let data = Some(json!({"sessionName":name}));
        assert_outcome(&server.event(&agent, "heartbeat", data.clone()).await, "accepted");
        let view = upsert_view(server.take_frame());
        assert_eq!(view["sessionId"], "native");
        assert_eq!(view["displayName"], expected);
        assert_eq!(view["sessionName"], name);
        assert_outcome(&server.event(&agent, "heartbeat", data).await, "accepted");
        assert_outcome(&server.event(&agent, "heartbeat", None).await, "accepted");
        server.assert_no_frame();
    }
}

#[tokio::test]
async fn state_and_heartbeat_upsert_the_state_idempotently() {
    let mut server = SessionServer::start().await;

    let agent = server.register("s1").await;
    server.take_frame();
    for (kind, value) in [("state", "working"), ("heartbeat", "awaiting-input")] {
        let response = server.event(&agent, kind, Some(json!({"value":value}))).await;
        assert_outcome(&response, "accepted");
        assert_eq!(upsert_view(server.take_frame()), json!({
            "agentId":agent.agent_id, "sessionId":"s1", "displayName":"s1", "harness":"omp", "cwd":"C:/work", "business":false, "online":true, "deliverable":false, "roundSequence":0, "state":value,
        }));
    }
    for data in [Some(json!({"value":"awaiting-input"})), None] {
        assert_outcome(&server.event(&agent, "heartbeat", data).await, "accepted");
        server.assert_no_frame();
    }
}

#[tokio::test]
async fn session_identity_fork_groups_unregister_removes_only_admission_and_reconnect_reuses_group() {
    let mut server = SessionServer::start().await;
    let first = server.register("s1").await;
    server.take_frame();
    assert_outcome(&server.event(&first, "unregister", None).await, "accepted");
    assert_eq!(server.take_frame(), Observation::SessionRemove { agent_id: first.agent_id.clone(), harness: "omp".into(), session_id: "s1".into() });
    assert_rejected(&server.event(&first, "heartbeat", None).await, 401, "invalid-agent-credentials");
    server.assert_no_frame();

    let next = server.register("s1").await;
    assert_eq!(first.agent_id, next.agent_id);
    assert!(first.token != next.token, "manual reconnect must issue a new token");
    assert_eq!(upsert_view(server.take_frame())["agentId"], next.agent_id);
    assert_rejected(&server.event(&first, "unregister", None).await, 401, "invalid-agent-credentials");
    server.assert_no_frame();
    assert_outcome(&server.event(&next, "heartbeat", None).await, "accepted");
}

#[tokio::test]
async fn non_register_events_require_credentials_for_the_same_registered_agent() {
    let mut server = SessionServer::start().await;
    let agent = server.register("real").await;
    server.take_frame();
    let unknown = AgentCredentials { agent_id: "unknown-agent".into(), token: agent.token.clone() };
    for (kind, data) in [("heartbeat", None), ("state", Some(json!({"value":"working"}))), ("unregister", None)] {
        assert_rejected(&server.event(&unknown, kind, data.clone()).await, 401, "invalid-agent-credentials");
        let mut body = json!({"agentId":agent.agent_id,"kind":kind});
        if let Some(data) = data { body["data"] = data; }
        let missing = server.post(&body.to_string()).await;
        assert_rejected(&missing, 401, "invalid-agent-credentials");
        let mismatched = unknown.request(server.server.addr(), "POST", "/api/sessions/events", Some(&body.to_string())).await;
        assert_rejected(&mismatched, 401, "invalid-agent-credentials");
    }
    server.assert_no_frame();
    assert_eq!(server.sessions.snapshot().await.len(), 1);
}

/// 解析失败、缺字段、非法 kind、状态值非法都是 `400 invalid-event`，且都不建行。
#[tokio::test]
async fn malformed_or_incomplete_events_are_invalid_event() {
    let mut server = SessionServer::start().await;

    let agent = server.register("validation-owner").await;
    server.take_frame();
    let invalid_events = [
        ("空请求体", ""),
        ("不是 JSON", "not json at all"),
        ("不是对象", "[1,2,3]"),
        ("缺 sessionId", r#"{"kind":"heartbeat"}"#),
        ("非法 kind", r#"{"sessionId":"s","kind":"ping"}"#),
        ("kind 不是字符串", r#"{"sessionId":"s","kind":7}"#),
        ("register 缺 data", r#"{"sessionId":"s","kind":"register"}"#),
        (
            "register 缺 cwd",
            r#"{"sessionId":"s","kind":"register","data":{"model":"m"}}"#,
        ),
        (
            "register cwd 不是字符串",
            r#"{"sessionId":"s","kind":"register","data":{"cwd":7}}"#,
        ),
        ("register 缺 harness", r#"{"sessionId":"s","kind":"register","data":{"cwd":"C:/work"}}"#),
    ];
    for (case, event) in invalid_events {
        let response = agent.request(server.server.addr(), "POST", "/api/sessions/events", Some(event)).await;
        assert_eq!(response.status, 400, "用例「{case}」：{}", response.body);
        assert_eq!(
            body_of(&response)["code"],
            "invalid-event",
            "用例「{case}」"
        );
    }
    for (kind, data) in [
        ("state", None),
        ("state", Some(json!({"reason":"x"}))),
        ("state", Some(json!({"value":"busy"}))),
        ("heartbeat", Some(json!({"value":"在线"}))),
        ("heartbeat", Some(json!({"sessionName":7}))),
    ] {
        assert_rejected(&server.event(&agent, kind, data).await, 400, "invalid-event");
    }
    server.assert_no_frame();
    assert_eq!(server.sessions.snapshot().await.len(), 1);
}

/// 超过 8KB 的请求体是 `413 payload-too-large`；8KB 以内的照常接受。
#[tokio::test]
async fn oversized_event_payload_is_rejected() {
    let mut server = SessionServer::start().await;

    let small_cwd = "a".repeat(8_000);
    let response = server
        .post(&format!(
            r#"{{"sessionId":"s1","kind":"register","data":{{"harness":"omp","cwd":"{small_cwd}","forkSources":[{{"kind":"root","sessionId":"s1"}}]}}}}"#
        ))
        .await;
    assert_eq!(response.status, 200, "8KB 以内必须照常接受");

    let large_cwd = "a".repeat(8_200);
    let oversized =
        format!(r#"{{"sessionId":"s2","kind":"register","data":{{"harness":"omp","cwd":"{large_cwd}"}}}}"#);
    assert!(oversized.len() > 8 * 1024, "用例本身必须超过 8KB");
    let response = server.post(&oversized).await;
    assert_rejected(&response, 413, "payload-too-large");
}

/// 带查询串的调用是越界请求（事件内容只来自请求体），与请求体是否合法无关。
#[tokio::test]
async fn query_strings_are_rejected_as_unexpected_parameters() {
    let mut server = SessionServer::start().await;

    let bare = post_over_tcp(server.server.addr(), "/api/sessions/events?proxy=false").await;
    assert_rejected(&bare, 400, "unexpected-parameters");

    let with_body = post_json_over_tcp(
        server.server.addr(),
        "/api/sessions/events?proxy=false",
        r#"{"sessionId":"s1","kind":"register","data":{"cwd":"C:/work","harness":"omp","forkSources":[{"kind":"root","sessionId":"s1"}]}}"#,
    )
    .await;
    assert_rejected(&with_body, 400, "unexpected-parameters");

    // 被拒绝的请求没有建行。
    let response = server.post(r#"{"sessionId":"s1","kind":"register","data":{"cwd":"C:/work","harness":"omp","forkSources":[{"kind":"root","sessionId":"s1"}]}}"#).await;
    registration(&response, 1);
}

/// 会话端点之外的路径仍然是可理解的 `unknown-endpoint`，不落到静态页面。
#[tokio::test]
async fn unknown_session_paths_are_unknown_endpoint() {
    let server = SessionServer::start().await;

    for path in ["/api/sessions/nope", "/api/sessions", "/api/session/events"] {
        let response = post_json_over_tcp(
            server.server.addr(),
            path,
            r#"{"sessionId":"s1","kind":"register","data":{"cwd":"C:/work","harness":"omp","forkSources":[{"kind":"root","sessionId":"s1"}]}}"#,
        )
        .await;
        assert_eq!(response.status, 404, "路径 {path}：{}", response.body);
        assert_eq!(
            body_of(&response)["code"],
            "unknown-endpoint",
            "路径 {path}"
        );
    }
}
