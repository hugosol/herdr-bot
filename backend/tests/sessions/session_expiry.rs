//! 会话登记的两阶段生命周期：在线有效期 + 离线保留期（契约 P8–P11、P18、P20）。
//!
//! 走交付运行时同一份装配：会话事件经真实 TCP 写入，登记经真实 SSE 读取（页面收到的就是这些帧），
//! 时刻来自受控时钟（[`ManualClock`]）。因此窗口边界是精确的 t=10 / t=11 / t=40 / t=41，
//! 期望值全部是独立字面值（默认策略：在线 10 秒、离线保留 30 秒），不由实现推算。
//!
//! 覆盖：边界内含在在线一侧、超过在线有效期但仍在保留期内离线且保留最后上报的 Session 状态、
//! 恰好等于两个窗口之和仍保留、超过两者之和由维护清除并发布移除、重复维护不复活、
//! 有效心跳恢复离线登记、`unregister` 立即删除且重启即清空、清除不碰隔离的对话文件、
//! 以及交付运行时那份真实每 5 秒维护循环在默认策略下的离线与清除发布上界。

#[path = "../common/mod.rs"]
mod common;
#[path = "../common/input_receiver.rs"]
mod input_receiver;

use common::AgentCredentials;
use pi_argonauts::sessions::input::{InputError, Recipient};
use input_receiver::Receiver;

// AH06: even an authenticated success beyond the response budget is not
// trustworthy. An authenticated rejection remains distinct from uncertainty.
#[tokio::test]
async fn ah06_only_bounded_authenticated_receipts_decide_the_outcome() {
    let server = LifecycleServer::start().await;
    let mut receiver = Receiver::start().await;
    let agent = AgentCredentials::register(server.server.addr(), "receipt", json!({
        "cwd":"C:/work", "harness":"pi", "inputPort":receiver.port()
    })).await;
    for (result, expected) in [
        (json!({"status":"rejected","reason":"not ready"}), InputError::Rejected),
        (json!({"status":"unknown"}), InputError::Unknown),
        (json!({"status":"submitted","reason":"x".repeat(65536)}), InputError::Unknown),
    ] {
        let (outcome, received) = tokio::join!(
            server.sessions.send_input(Recipient::Agent(&agent.agent_id), "bounded"),
            async { receiver.next().await.respond(&agent, result.to_string().as_bytes()) }
        );
        assert_eq!(received["input"], "bounded");
        assert_eq!(outcome, Err(expected));
        receiver.assert_empty();
    }
}

// AH06 / S3: a different listener occupies the registered port before the
// first send. It cannot read the text, steal credentials or forge success.
#[tokio::test]
async fn ah06_reused_port_gets_no_plaintext_or_credentials_and_cannot_acknowledge() {
    use axum::{Router, body::Bytes, http::{HeaderMap, Uri}};
    let server = LifecycleServer::start().await;
    let reserved = common::reserve_high_loopback();
    let address = reserved.local_addr().unwrap();
    let agent = AgentCredentials::register(server.server.addr(), "retired", json!({
        "cwd":"C:/work", "harness":"omp", "inputPort":address.port()
    })).await;
    let (tx, mut calls) = tokio::sync::mpsc::unbounded_channel();
    drop(reserved);
    let _replacement = TestServer::start_app_on(address, Router::new().fallback(
        move |uri: Uri, headers: HeaderMap, body: Bytes| async move {
            tx.send((uri, headers, body)).unwrap();
            r#"{"status":"submitted"}"#
        }
    )).await;
    let target = Recipient::Agent(&agent.agent_id);
    let secret = "sensitive input for the intended receiver only";
    assert_eq!(server.sessions.send_input(target, secret).await, Err(InputError::Unknown));
    let (uri, headers, body) = calls.try_recv().unwrap();
    assert_eq!(uri, "/input");
    for forbidden in [secret, &agent.token] {
        let contains = |bytes: &[u8]| bytes.windows(forbidden.len()).any(|part| part == forbidden.as_bytes());
        assert!(!headers.values().any(|value| contains(value.as_bytes())));
        assert!(!contains(&body));
    }
    // JSON escaping pushes the complete encrypted request past 8 MiB.
    assert_eq!(server.sessions.send_input(target, &"\0".repeat(1_400_000)).await, Err(InputError::Rejected));
    assert_accepted(&server.event(&agent, "unregister", None).await);
    assert_eq!(server.sessions.send_input(target, secret).await, Err(InputError::Unavailable));
    assert!(calls.is_empty(), "no retry, probe, oversized request or send after unregister");
}

// AH06 / P25: availability never changes the identity selected for a Agent.
// The healthy ordinary peer is a positive control before and after business occupancy.
#[tokio::test]
async fn ah06_business_input_is_exclusive_even_while_offline_or_unavailable() {
    let server = LifecycleServer::start().await;
    let addr = server.server.addr();
    let mut ordinary = Receiver::start().await;
    let mut business = Receiver::start().await;
    let root = AgentCredentials::register(addr, "root", json!({
        "cwd":"C:/work", "harness":"pi", "inputPort":ordinary.port()
    })).await;
    let sessions = &server.sessions;
    let agent = Recipient::Agent(&root.agent_id);
    let role = Recipient::Business(&root.agent_id);
    assert_eq!(sessions.send_input(role, "role only").await, Err(InputError::Unavailable));
    let (sent, received) = tokio::join!(sessions.send_input(agent, "first"), async { ordinary.next().await.accept(&root) });
    assert_eq!(sent, Ok(()));
    assert_eq!(received["input"], "first");
    let mut data = json!({"harness":"pi", "cwd":"C:/work", "business":true,
        "forkSources":[{"kind":"fork", "sessionId":"role", "parentSessionId":"root"}]});
    let missing = AgentCredentials::register(addr, "role", data.clone()).await;
    assert_eq!(missing.agent_id, root.agent_id);
    assert_eq!(sessions.send_input(agent, "missing port").await, Err(InputError::Unavailable));
    assert_accepted(&server.event(&missing, "unregister", None).await);
    data["inputPort"] = json!(business.port());
    let owner = AgentCredentials::register(addr, "role", data).await;
    for target in [agent, role] {
        let (sent, received) = tokio::join!(sessions.send_input(target, "business"), async { business.next().await.accept(&owner) });
        assert_eq!(sent, Ok(()));
        assert_eq!(received["sessionId"], "role");
    }
    server.advance(Duration::from_secs(11));
    assert_accepted(&server.event(&root, "heartbeat", None).await);
    assert_eq!(session_of(&server.read_sessions().await, "role")["deliverable"], false);
    assert_eq!(sessions.send_input(agent, "offline").await, Err(InputError::Unavailable));
    assert_accepted(&server.event(&owner, "heartbeat", None).await);
    let (lost, ()) = tokio::join!(sessions.send_input(agent, "lost"), async { drop(business.next().await) });
    assert_eq!(lost, Err(InputError::Unknown));
    assert_accepted(&server.event(&owner, "unregister", None).await);
    let (sent, received) = tokio::join!(sessions.send_input(agent, "last"), async { ordinary.next().await.accept(&root) });
    assert_eq!(sent, Ok(()));
    assert_eq!(received["input"], "last");
    ordinary.assert_empty();
    business.assert_empty();
}

// AH06 / S2 + S3: two manual siblings are ambiguous, but the exact
// (harness, session) must still work even when another harness shares the ID.
#[tokio::test]
async fn ah06_exact_native_input_never_uses_a_sibling_or_another_harness() {
    let server = LifecycleServer::start().await;
    let addr = server.server.addr();
    let mut selected = Receiver::start().await;
    let other = Receiver::start().await;
    let root = AgentCredentials::register(addr, "root", json!({
        "cwd":"C:/work", "harness":"omp", "inputPort":other.port()
    })).await;
    AgentCredentials::register(addr, "same", json!({
        "cwd":"C:/work", "harness":"pi", "inputPort":other.port()
    })).await;
    let fork = AgentCredentials::register(addr, "same", json!({
        "cwd":"C:/work", "harness":"omp", "inputPort":selected.port(),
        "forkSources":[{"kind":"fork","sessionId":"same","parentSessionId":"root"}]
    })).await;
    assert_eq!(root.agent_id, fork.agent_id);
    let sessions = &server.sessions;
    let agent = Recipient::Agent(&root.agent_id);
    assert_eq!(sessions.send_input(agent, "ambiguous").await, Err(InputError::Unavailable));
    let exact = Recipient::Session { harness: "omp", session_id: "same" };
    let (sent, received) = tokio::join!(sessions.send_input(exact, "only this fork"), async {
        selected.next().await.accept(&fork)
    });
    assert_eq!(sent, Ok(()));
    assert_eq!(received, json!({"harness":"omp","sessionId":"same","agentId":root.agent_id,"input":"only this fork"}));
    assert_accepted(&server.event(&fork, "unregister", None).await);
    assert_eq!(sessions.send_input(exact, "retired").await, Err(InputError::Unavailable));
    selected.assert_empty();
    other.assert_empty();
}

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::sse::SseConnection;
use common::{HttpResponse, TempDir, TestServer, post_json_over_tcp};
use pi_argonauts::PowerOff;
use pi_argonauts::PowerOffFailure;
use pi_argonauts::clock::ManualClock;
use pi_argonauts::shutdown::ShutdownState;
use pi_argonauts::sessions::{EXPIRY_SCAN_INTERVAL, SessionPolicy, SessionsState, spawn_expiry_scan};
use serde_json::{Value, json};

/// 会话维护用例绝不接触关机路径；这个动作只会在路由接错时立刻把用例打失败。
struct NeverPowerOff;

impl PowerOff for NeverPowerOff {
    fn power_off(&self) -> Result<(), PowerOffFailure> {
        panic!("会话生命周期用例不应触发关机");
    }
}

/// 受控时刻下的服务：会话表由用例持有，因此「那一遍维护」由用例自己驱动，观察走真 TCP／SSE。
struct LifecycleServer {
    server: TestServer,
    sessions: Arc<SessionsState>,
    shutdown: Arc<ShutdownState>,
    clock: Arc<ManualClock>,
    _storage: common::TempDir,
}

impl LifecycleServer {
    /// 默认策略（10／30 秒）＋受控时刻的实例。
    async fn start() -> Self {
        let clock = Arc::new(ManualClock::new());
        let storage = common::TempDir::new("expiry history");
        let config = common::config(Path::new("unused.bat"), storage.path());
        let sessions = Arc::new(SessionsState::with_policy_and_clock(
            SessionPolicy::default(),
            clock.clone(),
        ));
        let (app, state) =
            pi_argonauts::app_with_state(&config, Arc::new(NeverPowerOff), Arc::clone(&sessions));
        Self {
            server: TestServer::start_app(app).await,
            sessions,
            shutdown: state.shutdown,
            clock,
            _storage: storage,
        }
    }

    /// 把受控时刻向前推进：窗口边界因此可以精确取到。
    fn advance(&self, by: Duration) {
        self.clock.advance(by);
    }

    async fn register(&self, native_id: &str, file: Option<&str>) -> common::AgentCredentials {
        let response = post_json_over_tcp(self.server.addr(), "/api/sessions/events", &register(native_id, file)).await;
        common::AgentCredentials::from_registration(&response)
    }

    async fn event(&self, agent: &common::AgentCredentials, kind: &str, data: Option<Value>) -> HttpResponse {
        agent.event(self.server.addr(), kind, data).await
    }

    /// 跑一遍维护：过期行翻为离线、超过两个窗口的行清除，随后重判监听集合。
    ///
    /// 与 `spawn_expiry_scan` 每 [`EXPIRY_SCAN_INTERVAL`] 跑的那一遍是同一对调用。
    async fn maintain(&self) {
        self.sessions.scan_expired().await;
        self.shutdown.sessions_changed().await;
    }

    /// 建一条观察连接并读掉首帧。
    async fn observe(&self) -> SseConnection {
        let mut connection =
            SseConnection::open(self.server.addr(), "/api/sessions/events", &[]).await;
        let first = connection.next_frame().await;
        first.named("snapshot");
        connection
    }

    /// 从一条新的观察连接首帧读取当前会话列表（页面同一条读取路径）。
    async fn read_sessions(&self) -> Vec<Value> {
        let mut connection =
            SseConnection::open(self.server.addr(), "/api/sessions/events", &[]).await;
        let first = connection.next_frame().await;
        first.named("snapshot");
        first.json()["sessions"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    }
}

/// 断言一次成功回执（HTTP 200）。
fn assert_accepted(response: &HttpResponse) {
    assert_eq!(response.status, 200, "响应体：{}", response.body);
}

/// 首帧会话列表里的某个会话；缺了就是用例失败。
fn session_of(sessions: &[Value], session_id: &str) -> Value {
    sessions
        .iter()
        .find(|session| session["sessionId"] == json!(session_id))
        .cloned()
        .unwrap_or_else(|| panic!("会话列表里应有 {session_id}：{sessions:?}"))
}

fn register(session_id: &str, session_file: Option<&str>) -> String {
    let mut data = serde_json::Map::new();
    data.insert("cwd".to_string(), json!("C:/work/agent"));
    data.insert("harness".to_string(), json!("omp"));
    data.insert("forkSources".to_string(), json!([{"kind":"root","sessionId":session_id}]));
    if let Some(session_file) = session_file {
        data.insert("sessionFile".to_string(), json!(session_file));
    }
    json!({ "sessionId": session_id, "kind": "register", "data": data }).to_string()
}

#[tokio::test]
async fn same_agent_siblings_keep_independent_heartbeats_expiry_and_monitoring() {
    let server = LifecycleServer::start().await;
    let addr = server.server.addr();
    let old = server.register("older", None).await;
    let working = Some(json!({"value":"working"}));
    assert_accepted(&old.event(addr, "state", working.clone()).await);
    server.advance(Duration::from_secs(5));
    let new = common::AgentCredentials::register(addr, "newer", json!({
        "cwd":"C:/work/agent","harness":"omp",
        "forkSources":[{"kind":"fork","sessionId":"newer","parentSessionId":"older"}]
    })).await;
    assert_eq!(new.agent_id, old.agent_id);
    assert_accepted(&new.event(addr, "state", working.clone()).await);
    let mut observer = server.observe().await;
    let monitor = json!({"agentId":old.agent_id,"selected":true}).to_string();
    assert_accepted(&post_json_over_tcp(addr, "/api/shutdown/monitor", &monitor).await);
    observer.next_event("shutdown").await;
    assert_accepted(&new.event(addr, "heartbeat", Some(json!({"value":"awaiting-input"}))).await);
    assert_eq!(observer.next_event("upsert").await.json()["session"]["sessionId"], "newer");
    let view = server.shutdown.snapshot().await;
    assert_eq!(view.monitored_agent_ids, [old.agent_id.clone()]);
    assert!(view.arrangement_id.is_none(), "an awaiting sibling cannot schedule shutdown while another is working");
    server.advance(Duration::from_secs(6));
    server.maintain().await;
    let offline = observer.next_event("upsert").await.json();
    assert_eq!(offline["session"]["sessionId"], "older");
    assert_eq!(offline["session"]["online"], false);
    assert!(server.shutdown.snapshot().await.arrangement_id.is_none(), "retention still blocks shutdown");
    for step in 0..5 {
        server.advance(Duration::from_secs(6));
        assert_accepted(&new.event(addr, "heartbeat", working.clone()).await);
        if step == 0 {
            let changed = observer.next_event("upsert").await.json();
            assert_eq!(changed["session"]["sessionId"], "newer");
            assert_eq!(changed["session"]["state"], "working");
        }
    }
    server.maintain().await;
    assert_eq!(observer.next_event("remove").await.json(), json!({"agentId":old.agent_id,"harness":"omp","sessionId":"older"}));
    assert_eq!(old.event(addr, "unregister", None).await.status, 401);
    assert_eq!(server.shutdown.snapshot().await.monitored_agent_ids, [new.agent_id.clone()]);
    let active = server.read_sessions().await;
    assert_eq!(active.len(), 1);
    assert_eq!(active[0]["sessionId"], "newer");
    assert_eq!(active[0]["online"], true);
    assert_accepted(&new.event(addr, "unregister", None).await);
    assert_eq!(observer.next_event("remove").await.json(), json!({"agentId":new.agent_id,"harness":"omp","sessionId":"newer"}));
    assert!(server.shutdown.snapshot().await.monitored_agent_ids.is_empty());
}

// S1 / P22-P23: elapsed online time denies business, not occupancy; only a
// valid heartbeat restores online, and expiry finally lets a sibling enter.
#[tokio::test]
async fn session_identity_fork_groups_offline_retention_then_releases_both_identities() {
    let server = LifecycleServer::start().await;
    let addr = server.server.addr();
    let register = |session: &str, fork_sources: Value| json!({"kind":"register","sessionId":session,"data":{
        "harness":"omp","cwd":"C:/work/agent","forkSources":fork_sources,"business":true
    }}).to_string();
    let root = register("retained", json!([{"kind":"root","sessionId":"retained"}]));
    let sibling = register("sibling", json!([{"kind":"fork","sessionId":"sibling","parentSessionId":"retained"}]));
    let event = "/api/sessions/events";
    let first = common::AgentCredentials::from_registration(&post_json_over_tcp(addr, event, &root).await);
    let mut observer = server.observe().await;
    server.advance(Duration::from_secs(11));
    server.maintain().await;
    assert_eq!(observer.next_event("upsert").await.json()["session"]["online"], false);
    for (request, code) in [(&root, "session-occupied"), (&sibling, "agent-occupied")] {
        let response = post_json_over_tcp(addr, event, request).await;
        assert_eq!(response.status, 409, "{}", response.body);
        assert_eq!(serde_json::from_str::<Value>(&response.body).unwrap()["code"], code);
    }
    let claim = json!({"agentId":first.agent_id}).to_string();
    let qualify = || first.request(addr, "POST", "/api/chief/qualify", Some(&claim));
    let response = qualify().await;
    assert_eq!(response.status, 409);
    assert_eq!(serde_json::from_str::<Value>(&response.body).unwrap()["code"], "agent-offline");
    assert_accepted(&first.event(addr, "heartbeat", None).await);
    assert_eq!(observer.next_event("upsert").await.json()["session"]["online"], true);
    assert_eq!(serde_json::from_str::<Value>(&qualify().await.body).unwrap()["code"], "chief-not-current");

    server.advance(Duration::from_secs(41));
    server.maintain().await;
    assert_eq!(observer.next_event("remove").await.json(), json!({"agentId":first.agent_id,"harness":"omp","sessionId":"retained"}));
    assert!(server.read_sessions().await.is_empty());
    assert_eq!(first.event(addr, "heartbeat", None).await.status, 401);
    let next = common::AgentCredentials::from_registration(&post_json_over_tcp(addr, event, &sibling).await);
    assert_eq!(next.agent_id, first.agent_id);
    assert!(next.token != first.token, "new admission must issue a new token");
    assert_eq!(first.event(addr, "heartbeat", None).await.status, 401);
    assert_accepted(&next.event(addr, "state", Some(json!({"value":"awaiting-input"}))).await);
    let observed = server.read_sessions().await;
    assert_eq!(observed.len(), 1);
    assert_eq!(observed[0]["sessionId"], "sibling");
    assert_eq!(observed[0]["state"], "awaiting-input");
    server.advance(Duration::from_secs(9));
    assert_eq!(first.event(addr, "heartbeat", None).await.status, 401);
    server.advance(Duration::from_secs(2));
    assert_eq!(server.read_sessions().await[0]["online"], false, "stale heartbeat must not extend the new deadline");
    assert_accepted(&next.event(addr, "heartbeat", None).await);
    assert_eq!(server.read_sessions().await[0]["online"], true);
}

/// 读到指定的命名事件为止（跳过 keep-alive 注释帧）；超时即用例失败。
///
/// 慢用例里两个窗口串起来约 45 秒，期间必然出现 keep-alive，因此不能只取「下一帧」。
async fn next_named_event_within(
    connection: &mut SseConnection,
    expected: &str,
    timeout: Duration,
) -> Value {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        let Some(frame) = connection.next_frame_within(remaining).await else {
            panic!("等待 {expected} 帧超时（{timeout:?}）");
        };
        if frame.event.is_none() {
            continue;
        }
        frame.named(expected);
        return frame.json();
    }
}

/// 验收 P8、P9：上报年龄恰好等于在线有效期时仍为在线，超过一秒即离线；
/// `working` 与 `awaiting-input` 的最后上报状态各自保持，不由过期改写。
///
/// 期望值取自默认策略的独立字面值（10 秒在线有效期），时刻由受控时钟精确驱动。
#[tokio::test]
async fn a_registration_stays_online_through_the_online_window_and_then_keeps_its_last_state() {
    let server = LifecycleServer::start().await;
    let working_agent = server.register("sess-working", None).await;
    let awaiting_agent = server.register("sess-awaiting", None).await;
    assert_accepted(&server.event(&working_agent, "state", Some(json!({"value":"working"}))).await);
    assert_accepted(&server.event(&awaiting_agent, "state", Some(json!({"value":"awaiting-input"}))).await);

    // t=10：年龄恰好等于在线有效期，仍在在线一侧。
    server.advance(Duration::from_secs(10));
    let sessions = server.read_sessions().await;
    assert_eq!(
        session_of(&sessions, "sess-working")["online"],
        json!(true),
        "恰好等于在线有效期仍必须在线：{sessions:?}"
    );
    assert_eq!(
        session_of(&sessions, "sess-awaiting")["online"],
        json!(true),
        "边界对所有会话同样成立：{sessions:?}"
    );

    // t=11：超过在线有效期一秒，读取为离线；登记仍在，最后上报的 Session 状态原样保留。
    server.advance(Duration::from_secs(1));
    let sessions = server.read_sessions().await;
    assert_eq!(
        sessions.len(),
        2,
        "离线只是上报过期，登记仍保留：{sessions:?}"
    );
    let working = session_of(&sessions, "sess-working");
    assert_eq!(
        working["online"],
        json!(false),
        "超过窗口一秒即离线：{working}"
    );
    assert_eq!(
        working["state"],
        json!("working"),
        "过期不得改写最后上报的 Session 状态：{working}"
    );
    let awaiting = session_of(&sessions, "sess-awaiting");
    assert_eq!(awaiting["online"], json!(false));
    assert_eq!(
        awaiting["state"],
        json!("awaiting-input"),
        "等待用户输入同样按最后上报值保留：{awaiting}"
    );
}

/// 验收 P20：新 register 还没有 Session 状态时，外部读取为在线、Session 状态缺省——
/// 既不填 `awaiting-input`，也不冒充离线。
#[tokio::test]
async fn a_new_registration_without_a_state_reads_online_with_no_agent_state() {
    let server = LifecycleServer::start().await;
    let agent = server.register("sess-fresh", None).await;

    let sessions = server.read_sessions().await;
    let fresh = session_of(&sessions, "sess-fresh");
    assert_eq!(fresh["agentId"], agent.agent_id);
    assert_eq!(fresh["online"], json!(true), "刚注册的登记在线：{fresh}");
    assert!(
        fresh.get("state").is_none(),
        "还没有状态时必须省略 state，而不是填它：{fresh}"
    );
    assert_ne!(
        fresh["state"],
        json!("awaiting-input"),
        "状态同步中不得被当成轮次结束：{fresh}"
    );
}

/// 验收 P10、P11：默认策略下 t=40 维护后登记仍在且离线，t=41 维护后读取无该登记、
/// 观察流发布移除；重复维护不复活记录。
///
/// 计时只取最后有效上报：离线是在 t=40 观察到的，但清除仍在 t=41 发生（而不是从「首次发现离线」再等一个窗口）。
#[tokio::test]
async fn maintenance_retains_through_both_windows_and_clears_one_second_later() {
    let server = LifecycleServer::start().await;
    let agent = server.register("sess-bounded", None).await;
    // 刚写入：维护无话可说（窗口内不发布任何可见变化）。
    server.maintain().await;
    assert_eq!(server.read_sessions().await.len(), 1);

    let mut observer = server.observe().await;

    // t=40：恰好等于两个窗口之和（10 + 30），登记仍保留、可观察为离线。
    server.advance(Duration::from_secs(40));
    server.maintain().await;
    let flipped = observer.next_event("upsert").await;
    assert_eq!(
        flipped.json()["session"]["online"],
        json!(false),
        "超过在线有效期即离线：{flipped:?}"
    );
    let retained = server.read_sessions().await;
    assert_eq!(
        retained.len(),
        1,
        "恰好等于两个窗口之和仍保留登记：{retained:?}"
    );
    assert_eq!(
        session_of(&retained, "sess-bounded")["online"],
        json!(false)
    );

    // t=41：超过两个窗口之和一秒，维护清除登记并发布移除。
    server.advance(Duration::from_secs(1));
    server.maintain().await;
    let removed = observer.next_event("remove").await;
    assert_eq!(
        removed.json()["agentId"],
        json!(agent.agent_id),
        "清除必须向观察者发布移除：{removed:?}"
    );
    assert!(
        server.read_sessions().await.is_empty(),
        "清除之后读取不到该登记"
    );

    // 重复维护不复活记录，也不再发布任何帧。
    server.maintain().await;
    server.advance(Duration::from_secs(3600));
    server.maintain().await;
    observer
        .assert_no_named_frame_within(Duration::from_millis(300))
        .await;
    assert!(server.read_sessions().await.is_empty());
}

#[tokio::test]
async fn only_a_valid_heartbeat_restores_an_offline_registration() {
    let server = LifecycleServer::start().await;
    let agent = common::AgentCredentials::register(server.server.addr(), "sess-write", json!({
        "harness":"omp","cwd":"C:/work/agent","business":true,
    })).await;
    let qualify = || async {
        let body = json!({"agentId":agent.agent_id}).to_string();
        let response = agent.request(server.server.addr(), "POST", "/api/chief/qualify", Some(&body)).await;
        assert_eq!(response.status, 409, "{}", response.body);
        serde_json::from_str::<Value>(&response.body).unwrap()["code"].clone()
    };
    assert_eq!(qualify().await, "chief-not-current");
    assert_accepted(&server.event(&agent, "state", Some(json!({"value":"working"}))).await);
    let mut observer = server.observe().await;
    server.advance(Duration::from_secs(11));
    server.maintain().await;
    assert_eq!(observer.next_event("upsert").await.json()["session"]["online"], false);
    assert_eq!(qualify().await, "agent-offline");

    let state = server.event(&agent, "state", Some(json!({"value":"awaiting-input"}))).await;
    assert_eq!(state.status, 409);
    assert_eq!(serde_json::from_str::<Value>(&state.body).unwrap()["code"], "agent-offline");
    let mut invalid = agent.clone();
    invalid.token.push('x');
    let heartbeat = server.event(&invalid, "heartbeat", None).await;
    assert_eq!(heartbeat.status, 401);
    assert_eq!(serde_json::from_str::<Value>(&heartbeat.body).unwrap()["code"], "invalid-agent-credentials");
    observer.assert_no_named_frame_within(Duration::from_millis(200)).await;
    assert_eq!(session_of(&server.read_sessions().await, "sess-write")["state"], "working");

    assert_accepted(&server.event(&agent, "heartbeat", None).await);
    let recovered = observer.next_event("upsert").await.json();
    assert_eq!(recovered["session"]["agentId"], agent.agent_id);
    assert_eq!(recovered["session"]["online"], true);
    assert_eq!(qualify().await, "chief-not-current");
    server.maintain().await;
    observer.assert_no_named_frame_within(Duration::from_millis(200)).await;
    assert_accepted(&server.event(&agent, "state", Some(json!({"value":"awaiting-input"}))).await);
    assert_eq!(observer.next_event("upsert").await.json()["session"]["state"], "awaiting-input");
}

/// 验收 P18：清除登记不删除、也不改写所关联的 harness 对话文件。
///
/// 隔离目录里的文件由用例自己写，随后经 register 的 `sessionFile` 关联；清除之后逐字节比对。
#[tokio::test]
async fn clearing_a_registration_leaves_the_isolated_conversation_file_untouched() {
    let dir = TempDir::new("isolated conversation");
    let conversation = dir.path().join("conversation.jsonl");
    let original = "{\"turn\":1,\"text\":\"第一轮\"}\r\n{\"turn\":2}\r\n";
    fs::write(&conversation, original).expect("写隔离对话文件");

    let server = LifecycleServer::start().await;
    let agent = server.register("sess-file", Some(&conversation.to_string_lossy())).await;
    server.advance(Duration::from_secs(41));
    server.maintain().await;
    assert!(server.read_sessions().await.is_empty(), "登记已被清除");
    assert_eq!(server.event(&agent, "heartbeat", None).await.status, 401);
    assert_eq!(server.event(&agent, "unregister", None).await.status, 401);

    let after = fs::read_to_string(&conversation).expect("清除之后对话文件仍必须存在");
    assert_eq!(after, original, "清除登记不得改写对话文件内容");
}

/// `unregister` 立即删除登记（不等窗口），pi-argonauts 重启（另一份全新的会话表）即清空。
#[tokio::test]
async fn unregister_removes_immediately_and_a_restart_starts_empty() {
    let server = LifecycleServer::start().await;
    let retired = server.register("sess-gone", None).await;
    let mut observer = server.observe().await;
    assert_accepted(&server.event(&retired, "unregister", None).await);
    assert_eq!(observer.next_event("remove").await.json(), json!({"agentId":retired.agent_id,"harness":"omp","sessionId":"sess-gone"}));
    assert!(server.read_sessions().await.is_empty(), "注销立即删除登记");
    assert_eq!(server.event(&retired, "heartbeat", None).await.status, 401);

    let active = server.register("sess-still-online", None).await;
    assert_accepted(&server.event(&active, "heartbeat", None).await);
    let restarted = LifecycleServer::start().await;
    assert_eq!(restarted.event(&active, "heartbeat", None).await.status, 401);
    assert!(restarted.read_sessions().await.is_empty(), "重启后没有残留会话");
}

/// 慢用例（真实挂钟，默认策略：10 秒在线 / 30 秒保留）：交付运行时那份**每 5 秒**的维护循环
/// 在超过在线有效期后发布离线、在超过两个窗口之和后约一个扫描周期内发布清除。
///
/// 这一遍跑的是后台任务本身（[`spawn_expiry_scan`]），不是把时刻注入某一次扫描；删除也不由前端计时。
#[tokio::test]
async fn the_real_maintenance_loop_publishes_offline_then_removal_after_the_default_windows() {
    let storage = common::TempDir::new("maintenance history");
    let config = common::config(Path::new("unused.bat"), storage.path());
    let sessions = Arc::new(SessionsState::new());
    let (app, state) =
        pi_argonauts::app_with_state(&config, Arc::new(NeverPowerOff), Arc::clone(&sessions));
    let server = TestServer::start_app(app).await;

    let registered_at = Instant::now();
    let response = post_json_over_tcp(
        server.addr(),
        "/api/sessions/events",
        &register("sess-loop", None),
    )
    .await;
    let agent = common::AgentCredentials::from_registration(&response);

    spawn_expiry_scan(Arc::clone(&sessions), Arc::clone(&state.shutdown));

    let mut observer = SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
    let first = observer.next_frame().await;
    first.named("snapshot");
    assert_eq!(
        first.json()["sessions"][0]["online"],
        json!(true),
        "刚注册的会话在线：{first:?}"
    );

    // 离线上界 = 在线有效期 10s + 扫描节奏 5s（另加调度余量）；也不得在窗口内提前翻。
    let offline =
        next_named_event_within(&mut observer, "upsert", Duration::from_secs(10 + 5 + 5)).await;
    assert_eq!(offline["session"]["online"], json!(false), "{offline:?}");
    let staleness = registered_at.elapsed();
    assert!(
        staleness > Duration::from_secs(10),
        "不得在 10 秒在线有效期内提前翻为离线：实际 {staleness:?}"
    );
    assert!(
        staleness <= Duration::from_secs(10) + EXPIRY_SCAN_INTERVAL + Duration::from_secs(2),
        "离线发布的默认上界是 10s + 5s 节奏：实际 {staleness:?}"
    );

    // 清除上界 = 两个窗口之和 40s + 扫描节奏 5s；观察流给出移除帧，读取随之为空。
    let removed =
        next_named_event_within(&mut observer, "remove", Duration::from_secs(30 + 5 + 5)).await;
    assert_eq!(removed, json!({"agentId":agent.agent_id,"harness":"omp","sessionId":"sess-loop"}));
    let lifetime = registered_at.elapsed();
    assert!(
        lifetime > Duration::from_secs(40),
        "不得在两个窗口之和内清除登记：实际 {lifetime:?}"
    );
    assert!(
        lifetime <= Duration::from_secs(40) + EXPIRY_SCAN_INTERVAL + Duration::from_secs(2),
        "清除发布的默认上界是 40s + 5s 节奏：实际 {lifetime:?}"
    );

    let mut reader = SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
    let snapshot = reader.next_frame().await;
    assert_eq!(snapshot.json()["sessions"], json!([]));
}
