//! 有凭据的上报、离线恢复与登记撤销。会话事件经真实 TCP 写入，当前登记与关机状态经真实 SSE 读取。
//! 受控时钟精确跨过 10 秒在线窗口和 30 秒离线保留窗口。拒绝的事件不刷新期限或改动监听集合。
//! 局域网对端地址通过 `MockConnectInfo` 注入，验证有效凭据也不能跨越来源限制。
//! 关机动作由记录型替身接收，不调用系统关机。

#[path = "../common/mod.rs"]
mod common;

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::connect_info::MockConnectInfo;
use axum::http::{Request, StatusCode};
use common::sse::{SseConnection, SseFrame};
use common::{HttpResponse, TestServer, post_json_over_tcp};
use pi_argonauts::clock::ManualClock;
use pi_argonauts::shutdown::ShutdownState;
use pi_argonauts::sessions::{SessionPolicy, SessionsState};
use pi_argonauts::{PowerOff, PowerOffFailure};
use serde_json::{Value, json};
use tower::ServiceExt;

/// 会话事件的唯一写入路径。
const EVENTS: &str = "/api/sessions/events";
/// 监听命令的路径。
const MONITOR: &str = "/api/shutdown/monitor";
/// 代表局域网设备的来源地址：RFC 5737 的 TEST-NET-3 文档地址，本机不可能拥有它。
const LAN_SOURCE: &str = "203.0.113.7:40000";

/// 记录型关机动作：只数调用次数，**绝不**接触系统关机。
struct RecordingPowerOff {
    calls: AtomicUsize,
}

impl RecordingPowerOff {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            calls: AtomicUsize::new(0),
        })
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl PowerOff for RecordingPowerOff {
    fn power_off(&self) -> Result<(), PowerOffFailure> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

/// 受控时刻下的服务：会话表与关机状态由用例持有，因此「那一遍维护」由用例自己驱动；
/// 写入与观察分别走真实 TCP 与真实 SSE。
struct ReportServer {
    server: TestServer,
    /// 未经真 socket 的应用副本：只用于受控对端地址这一条拒绝证据。
    app: Router,
    sessions: Arc<SessionsState>,
    shutdown: Arc<ShutdownState>,
    clock: Arc<ManualClock>,
    double: Arc<RecordingPowerOff>,
    _storage: common::TempDir,
}

impl ReportServer {
    /// 缺省策略（10／30 秒）＋受控时刻的实例。
    async fn start() -> Self {
        let clock = Arc::new(ManualClock::new());
        let storage = common::TempDir::new("session report history");
        let config = common::config(Path::new("unused.bat"), storage.path());
        let sessions = Arc::new(SessionsState::with_policy_and_clock(
            SessionPolicy::default(),
            clock.clone(),
        ));
        let double = RecordingPowerOff::new();
        let (app, state) =
            pi_argonauts::app_with_state(&config, double.clone(), Arc::clone(&sessions));
        Self {
            server: TestServer::start_app(app.clone()).await,
            app,
            sessions,
            shutdown: state.shutdown,
            clock,
            double,
            _storage: storage,
        }
    }

    /// 把受控时刻向前推进：窗口边界因此可以精确取到。
    fn advance(&self, by: Duration) {
        self.clock.advance(by);
    }

    fn addr(&self) -> SocketAddr {
        self.server.addr()
    }

    async fn register(&self, session_id: &str) -> common::AgentCredentials {
        common::AgentCredentials::register(self.addr(), session_id,
            json!({"cwd":"C:/work/agent","sessionName":"agent","harness":"omp","model":"demo"})).await
    }

    async fn heartbeat(&self, agent: &common::AgentCredentials) -> HttpResponse {
        agent.event(self.addr(), "heartbeat", None).await
    }

    async fn state(&self, agent: &common::AgentCredentials, value: &str) -> HttpResponse {
        agent.event(self.addr(), "state", Some(json!({"value":value}))).await
    }

    async fn unregister(&self, agent: &common::AgentCredentials) -> HttpResponse {
        agent.event(self.addr(), "unregister", None).await
    }

    async fn monitor(&self, agent: &common::AgentCredentials, selected: bool) -> HttpResponse {
        post_json_over_tcp(self.addr(), MONITOR, &json!({"agentId":agent.agent_id,"selected":selected}).to_string()).await
    }

    /// 跑一遍维护：过期行翻为离线、超过两个窗口的行清除，随后重判监听集合。
    ///
    /// 与 `spawn_expiry_scan` 每 5 秒跑的那一对调用完全相同。
    async fn maintain(&self) {
        self.sessions.scan_expired().await;
        self.shutdown.sessions_changed().await;
    }

    /// 经**受控对端地址**提交一条会话事件：来源不是本机，代表局域网设备。
    ///
    /// 用 axum 自带的 `MockConnectInfo`（它只往请求里放 `ConnectInfo`），校验读到的来源与真 TCP 情形
    /// 是同一个东西。
    async fn post_from_lan(&self, agent: &common::AgentCredentials, body: &str) -> (StatusCode, Value) {
        let app = self.app.clone().layer(MockConnectInfo(
            LAN_SOURCE.parse::<SocketAddr>().expect("受控来源地址"),
        ));
        let request = Request::builder()
            .method("POST")
            .uri(EVENTS)
            .header("content-type", "application/json")
            .header("x-argo-agent-id", agent.agent_id.as_str())
            .header("authorization", format!("Bearer {}", agent.token))
            .body(Body::from(body.to_string()))
            .expect("构造请求");
        let response = app.oneshot(request).await.expect("请求应用");
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("读取响应体");
        let body: Value = serde_json::from_slice(&bytes).unwrap_or_else(|e| {
            panic!(
                "拒绝响应必须是 JSON（{e}）：{}",
                String::from_utf8_lossy(&bytes)
            )
        });
        (status, body)
    }

    /// 建一条观察连接并读掉首帧。
    async fn observe(&self) -> Observer {
        Observer::connect(self.addr()).await
    }

    /// 从一条新的观察连接首帧读取当前会话列表（页面同一条读取路径）。
    async fn read_sessions(&self) -> Vec<Value> {
        self.observe().await.first_sessions()
    }

    /// 从一条新的观察连接首帧读取权威监听集合（页面同一条读取路径）。
    async fn monitored_set(&self) -> Vec<String> {
        monitored_ids(&self.observe().await.first_shutdown())
    }
}

/// 一条已经读过首帧 `snapshot` 的观察连接。
struct Observer {
    connection: SseConnection,
    first: SseFrame,
}

impl Observer {
    async fn connect(addr: SocketAddr) -> Self {
        let mut connection = SseConnection::open(addr, EVENTS, &[]).await;
        let first = connection.next_frame().await;
        first.named("snapshot");
        Self { connection, first }
    }

    fn first_sessions(&self) -> Vec<Value> {
        self.first.json()["sessions"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    }

    fn first_shutdown(&self) -> Value {
        shutdown_payload(&self.first)
    }

    /// 一直读到某会话被移除的那一帧；超时即用例失败。
    async fn session_removed_within(&mut self, session_id: &str, timeout: Duration) {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            assert!(!remaining.is_zero(), "等待 {session_id} 的移除帧超时");
            let Some(frame) = self.connection.next_frame_within(remaining).await else {
                panic!("等待 {session_id} 的移除帧超时");
            };
            if frame.event.as_deref() == Some("remove")
                && frame.json()["agentId"] == json!(session_id)
            {
                return;
            }
        }
    }

    /// 一直读到某会话的 `upsert` 帧且 `online` 等于 `expected`；超时即用例失败。
    async fn session_upsert_within(
        &mut self,
        session_id: &str,
        expected: bool,
        timeout: Duration,
    ) -> Value {
        let deadline = tokio::time::Instant::now() + timeout;
        let mut seen: Vec<String> = Vec::new();
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            assert!(
                !remaining.is_zero(),
                "等待 {session_id} 的 upsert(online={expected}) 超时；已收到：{seen:#?}"
            );
            let Some(frame) = self.connection.next_frame_within(remaining).await else {
                panic!("等待 {session_id} 的 upsert(online={expected}) 超时；已收到：{seen:#?}");
            };
            if frame.event.as_deref() == Some("upsert") {
                let view = frame.json()["session"].clone();
                if view["sessionId"] == json!(session_id) && view["online"] == json!(expected) {
                    return view;
                }
            }
            seen.push(format!("{frame:?}"));
        }
    }

    /// 在给定时间内断言没有命名事件到达。
    async fn assert_no_named_event_within(&mut self, timeout: Duration) {
        self.connection.assert_no_named_frame_within(timeout).await;
    }
}

/// 一帧里的关机状态：首帧 `snapshot` 与增量 `shutdown` 用的是同一个字段名。
fn shutdown_payload(frame: &SseFrame) -> Value {
    let data = frame.json();
    data.get("shutdown")
        .cloned()
        .unwrap_or_else(|| panic!("帧必须带 shutdown 字段：{data}"))
}

/// 关机状态里的权威监听集合（顺序稳定：升序）。
fn monitored_ids(view: &Value) -> Vec<String> {
    view["monitoredAgentIds"]
        .as_array()
        .unwrap_or_else(|| panic!("监听集合必须可读：{view}"))
        .iter()
        .map(|id| id.as_str().expect("集合成员是会话身份").to_string())
        .collect()
}

/// 首帧会话列表里的某个会话；缺了就是用例失败（并说明「登记本该存在」）。
fn session_of(sessions: &[Value], session_id: &str) -> Value {
    sessions
        .iter()
        .find(|session| session["sessionId"] == json!(session_id))
        .cloned()
        .unwrap_or_else(|| panic!("会话列表里应有 {session_id}：{sessions:?}"))
}

/// 断言一次成功回执（HTTP 200）。
fn assert_accepted(response: &HttpResponse) {
    assert_eq!(response.status, 200, "响应体：{}", response.body);
}

/// 断言一次精确拒绝：HTTP 状态码 + `{code, message}` 形状。
fn assert_rejected(response: &HttpResponse, status: u16, code: &str) {
    assert_eq!(response.status, status, "响应体：{}", response.body);
    let body: Value = serde_json::from_str(&response.body)
        .unwrap_or_else(|e| panic!("拒绝响应必须是 JSON（{e}）：{}", response.body));
    assert_eq!(body["code"], code, "响应体：{}", response.body);
}

async fn assert_kind_refreshes(kind: &str) {
    let session_id = format!("sess-{kind}");
    let server = ReportServer::start().await;
    let agent = server.register(&session_id).await;
    let mut observer = server.observe().await;
    assert_eq!(server.read_sessions().await.len(), 1);

    // Heartbeat can renew a retained row; state and native updates require it online.
    server.advance(Duration::from_secs(if kind == "heartbeat" { 20 } else { 9 }));
    let write = match kind {
        "heartbeat" => server.heartbeat(&agent).await,
        "state" => server.state(&agent, "working").await,
        "session" => agent.event(server.addr(), "session", Some(json!({"sessionId":session_id,"cwd":"C:/changed","harness":"omp"}))).await,
        other => panic!("未知的 kind：{other}"),
    };
    assert_accepted(&write);
    // 刷新的是同一身份登记：仍然只有一行，且就是同一个 sessionId。
    let refreshed = server.read_sessions().await;
    assert_eq!(refreshed.len(), 1, "{kind} 刷新不得新起一行：{refreshed:?}");
    assert_eq!(
        session_of(&refreshed, &session_id)["agentId"],
        json!(agent.agent_id)
    );

    // t=30：年龄恰好等于在线有效期，仍在线。
    server.advance(Duration::from_secs(10));
    assert_eq!(
        session_of(&server.read_sessions().await, &session_id)["online"],
        json!(true),
        "{kind} 之后 t=30 必须在线"
    );

    // t=31：超过在线有效期一秒，读取为离线（登记仍在）。
    server.advance(Duration::from_secs(1));
    let offline = server.read_sessions().await;
    assert_eq!(
        session_of(&offline, &session_id)["online"],
        json!(false),
        "{kind} 之后 t=31 必须离线"
    );

    // t=60：年龄恰好等于两个窗口之和，维护后登记仍保留（离线）。
    server.advance(Duration::from_secs(29));
    server.maintain().await;
    let retained = server.read_sessions().await;
    assert_eq!(
        session_of(&retained, &session_id)["online"],
        json!(false),
        "{kind} 之后 t=60 维护后应仍保留且离线：{retained:?}"
    );

    // t=61：超过两个窗口之和一秒，维护清除并向观察者发布移除。
    server.advance(Duration::from_secs(1));
    server.maintain().await;
    observer
        .session_removed_within(&agent.agent_id, Duration::from_secs(5))
        .await;
    assert!(
        server.read_sessions().await.is_empty(),
        "{kind} 之后 t=61 维护后必须清除"
    );
}

/// 验收 P12：三类事件分别重新开始同一身份登记的有效期（循环体见 [`assert_kind_refreshes`]）。
#[tokio::test]
async fn every_accepted_report_kind_restarts_the_same_registration() {
    for kind in ["heartbeat", "state", "session"] {
        assert_kind_refreshes(kind).await;
    }
}

/// 验收 P13：被拒绝的写入不延长既有登记的有效期，也不改变它的业务状态或监听集合。
///
/// t=20 提交（1）非法输入（真实 TCP）与（2）来源不被接受的写入（受控对端地址）；两者都不产生副作用，
/// 原登记仍按 t=40／41 边界由**维护**清除。后来的正常移除与「拒绝副作用」分开断言：拒绝之后立刻读取，
/// 状态与集合原样；t=41 的移出是维护这一遍的结果。
#[tokio::test]
async fn a_rejected_report_never_extends_a_registration() {
    let server = ReportServer::start().await;
    let agent = server.register("sess-rejected").await;
    assert_accepted(&server.state(&agent, "working").await);
    assert_accepted(&server.monitor(&agent, true).await);
    let mut observer = server.observe().await;
    assert_eq!(
        server.monitored_set().await,
        vec![agent.agent_id.clone()],
        "监听集合在拒绝之前应含该会话"
    );

    // t=20：先记下原登记视图。此刻已超过在线有效期，所以它本来就离线、最后上报状态未变。
    server.advance(Duration::from_secs(20));
    let before = server.read_sessions().await;
    let original = session_of(&before, "sess-rejected");
    assert_eq!(
        original["online"],
        json!(false),
        "t=20 已经超过在线有效期，本来就离线：{original}"
    );
    assert_eq!(original["state"], json!("working"), "{original}");

    // 非法输入（状态值不在三态里）经真实 TCP 被拒。
    let illegal = server
        .state(&agent, "bogus-state")
        .await;
    assert_rejected(&illegal, 400, "invalid-event");
    let offline = server.state(&agent, "idle").await;
    assert_rejected(&offline, 409, "agent-offline");
    let mut wrong = agent.clone();
    wrong.token.push('x');
    assert_rejected(&server.heartbeat(&wrong).await, 401, "invalid-agent-credentials");

    // 同一时刻：来源不被接受的写入（局域网对端地址）被拒。
    let (status, body) = server
        .post_from_lan(&agent, &json!({"agentId":agent.agent_id,"kind":"heartbeat"}).to_string())
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "拒绝响应：{body}");
    assert_eq!(body["code"], json!("forbidden"));

    // 拒绝没有副作用：登记视图与拒绝之前逐字段一致（状态与存活性都没有被推动）、
    // 监听集合不变、没有关机调用，观察流也没有帧。
    let after = server.read_sessions().await;
    assert_eq!(after, before, "被拒的写入不得改动登记视图");
    assert_eq!(
        server.monitored_set().await,
        vec![agent.agent_id.clone()],
        "被拒的写入不得改动监听集合"
    );
    assert_eq!(server.double.calls(), 0, "被拒的写入不得触发关机调用");
    observer
        .assert_no_named_event_within(Duration::from_millis(300))
        .await;

    // 原登记仍按 t=40／41 边界清除：被拒的写入没有把它推到窗口之外。
    server.advance(Duration::from_secs(20)); // t=40
    server.maintain().await;
    let offline = observer
        .session_upsert_within("sess-rejected", false, Duration::from_secs(5))
        .await;
    assert_eq!(offline["online"], json!(false), "t=40 应为离线：{offline}");
    assert_eq!(
        server.read_sessions().await.len(),
        1,
        "恰好等于两个窗口之和仍保留登记"
    );

    server.advance(Duration::from_secs(1)); // t=41
    server.maintain().await;
    observer
        .session_removed_within(&agent.agent_id, Duration::from_secs(5))
        .await;
    assert!(
        server.read_sessions().await.is_empty(),
        "超过两个窗口之和一秒后由维护清除"
    );
    assert_eq!(server.double.calls(), 0, "全程没有形成安排");
}

#[tokio::test]
async fn a_heartbeat_at_the_retention_boundary_refreshes_and_the_scan_keeps_it() {
    let server = ReportServer::start().await;
    let agent = server.register("sess-late").await;
    assert_accepted(&server.state(&agent, "working").await);
    let mut observer = server.observe().await;

    server.advance(Duration::from_secs(40));
    let late = server.heartbeat(&agent).await;
    assert_accepted(&late);

    // 迟到的普通上报刷新了这条登记：读取为在线。
    let refreshed = server.read_sessions().await;
    assert_eq!(
        session_of(&refreshed, "sess-late")["online"],
        json!(true),
        "迟到的被接受上报必须重新开始有效期：{refreshed:?}"
    );
    let upsert = observer
        .session_upsert_within("sess-late", true, Duration::from_secs(5))
        .await;
    assert_eq!(upsert["sessionId"], json!("sess-late"));

    // 刷新之后立刻维护：不能用旧截止时间误删。
    server.maintain().await;
    observer
        .assert_no_named_event_within(Duration::from_millis(300))
        .await;
    let kept = server.read_sessions().await;
    assert_eq!(kept.len(), 1, "刷新之后这一遍维护必须保留登记：{kept:?}");
    assert_eq!(session_of(&kept, "sess-late")["online"], json!(true));

    // 再扫一遍仍然保留：旧的过期判断不能留到下一遍。
    server.maintain().await;
    assert_eq!(server.read_sessions().await.len(), 1);

    // 从刷新时刻重新计时，年龄 40 秒仍保留，超过一秒才清除。
    server.advance(Duration::from_secs(40));
    server.maintain().await;
    let at_expiry = server.read_sessions().await;
    assert_eq!(
        at_expiry.len(),
        1,
        "刷新后年龄恰好等于两个窗口之和仍保留：{at_expiry:?}"
    );
    server.advance(Duration::from_secs(1));
    server.maintain().await;
    observer
        .session_removed_within(&agent.agent_id, Duration::from_secs(5))
        .await;
    assert!(
        server.read_sessions().await.is_empty(),
        "刷新后按新起点清除"
    );
    assert_eq!(server.double.calls(), 0);
}

/// 同时提交有效心跳和维护。保留边界的心跳必须成功，超过边界的凭据必须失效，无论处理次序。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_report_racing_the_scan_never_loses_an_accepted_refresh() {
    for age in [40, 41].into_iter().cycle().take(20) {
        let server = ReportServer::start().await;
        let agent = server.register("sess-race").await;
        server.advance(Duration::from_secs(age));

        // 同一瞬间：生产同一对维护调用，与一条迟到的普通上报。
        let scan = {
            let sessions = Arc::clone(&server.sessions);
            let shutdown = Arc::clone(&server.shutdown);
            tokio::spawn(async move {
                sessions.scan_expired().await;
                shutdown.sessions_changed().await;
            })
        };
        let (scanned, report) = tokio::join!(scan, server.heartbeat(&agent));
        scanned.expect("维护任务不应 panic");

        let sessions = server.read_sessions().await;
        if age == 40 {
            assert_accepted(&report);
            assert_eq!(
                sessions.len(),
                1,
                "上报被接受（200）时维护不得把它删掉：{}",
                report.body
            );
            assert_eq!(
                session_of(&sessions, "sess-race")["online"],
                json!(true),
                "被接受的迟到上报必须重新在线：{sessions:?}"
            );
        } else {
            assert_rejected(&report, 401, "invalid-agent-credentials");
            assert!(
                sessions.is_empty(),
                "维护先删除时不得留下登记：{sessions:?}"
            );
        }
    }
}

/// 过期前后均拒绝失效凭据；未知 Agent 按同一规则拒绝，不建行。
#[tokio::test]
async fn a_report_after_deletion_is_rejected_and_never_rebuilds() {
    let server = ReportServer::start().await;
    let agent = server.register("sess-gone").await;
    assert_accepted(&server.state(&agent, "working").await);
    server.advance(Duration::from_secs(41));
    assert_rejected(&server.heartbeat(&agent).await, 401, "invalid-agent-credentials");
    let mut observer = server.observe().await;

    server.maintain().await;
    observer.session_removed_within(&agent.agent_id, Duration::from_secs(5)).await;
    assert!(server.read_sessions().await.is_empty());

    let unknown = common::AgentCredentials { agent_id: "never-registered".into(), token: agent.token.clone() };
    for credentials in [&agent, &unknown] {
        assert_rejected(&server.heartbeat(credentials).await, 401, "invalid-agent-credentials");
        assert_rejected(&server.state(credentials, "working").await, 401, "invalid-agent-credentials");
    }
    assert!(server.read_sessions().await.is_empty());
}

/// 验收 P16：明确 `unregister` 立即删除登记，在线阶段与离线暂留阶段都不等窗口结束。
///
/// 两个阶段各自：回执为 200 `accepted`，随后读取无该登记，观察流给出该身份的移除帧——期间时刻**没有**
/// 推进，因此删除不是窗口到期的结果。
#[tokio::test]
async fn unregister_removes_immediately_online_and_while_retained() {
    let server = ReportServer::start().await;
    let mut observer = server.observe().await;

    // 在线阶段：注册后立刻注销。
    let online = server.register("sess-online").await;
    let receipt = server.unregister(&online).await;
    assert_accepted(&receipt);
    assert_eq!(
        serde_json::from_str::<Value>(&receipt.body).expect("回执是 JSON")["outcome"],
        json!("accepted")
    );
    observer
        .session_removed_within(&online.agent_id, Duration::from_secs(5))
        .await;
    assert!(
        server.read_sessions().await.is_empty(),
        "在线阶段的注销立即删除登记，不等窗口"
    );

    // 离线暂留阶段：先让它过期（维护发布离线），再注销。
    let offline = server.register("sess-retained").await;
    server.advance(Duration::from_secs(11));
    server.maintain().await;
    observer
        .session_upsert_within("sess-retained", false, Duration::from_secs(5))
        .await;
    let retained = server.read_sessions().await;
    assert_eq!(
        session_of(&retained, "sess-retained")["online"],
        json!(false),
        "此时是离线暂留：{retained:?}"
    );

    assert_accepted(&server.unregister(&offline).await);
    observer
        .session_removed_within(&offline.agent_id, Duration::from_secs(5))
        .await;
    assert!(
        server.read_sessions().await.is_empty(),
        "离线暂留阶段的注销同样立即删除，不等保留期结束"
    );
    assert_eq!(server.double.calls(), 0);
}

/// 使用同一原生会话重新手动接入不会恢复旧 Agent 的监听资格。
#[tokio::test]
async fn session_identity_fork_groups_reconnecting_the_same_native_session_does_not_restore_old_monitoring() {
    let server = ReportServer::start().await;
    let first = server.register("sess-mon").await;
    assert_accepted(&server.state(&first, "working").await);
    assert_accepted(&server.monitor(&first, true).await);
    assert_eq!(
        server.monitored_set().await,
        vec![first.agent_id.clone()],
        "清除之前它是被监听成员"
    );

    // 维护清除该身份：登记消失，成员同步移出，没有形成任何安排。
    server.advance(Duration::from_secs(41));
    server.maintain().await;
    assert!(server.read_sessions().await.is_empty(), "登记已被清除");
    assert!(
        server.monitored_set().await.is_empty(),
        "被清除的成员必须同步移出监听集合"
    );
    assert_eq!(server.double.calls(), 0);

    let second = server.register("sess-mon").await;
    assert_eq!(first.agent_id, second.agent_id);
    assert!(first.token != second.token, "manual reconnect must issue a new token");
    let rebuilt = server.read_sessions().await;
    assert_eq!(rebuilt.len(), 1, "register 重建登记：{rebuilt:?}");
    let row = session_of(&rebuilt, "sess-mon");
    assert_eq!(row["agentId"], second.agent_id);
    assert_eq!(row["online"], json!(true), "重建的登记在线：{row}");
    assert!(
        server.monitored_set().await.is_empty(),
        "重建登记不自动恢复被移出的监听"
    );

    // 之后的状态变化也不把它加回监听集合（没有隐式重建监听意图的路径）。
    assert_rejected(&server.unregister(&first).await, 401, "invalid-agent-credentials");
    assert_accepted(&server.state(&second, "working").await);
    assert!(server.monitored_set().await.is_empty());
    assert_eq!(server.double.calls(), 0);
}

/// 保留期内用原 token 恢复；清除后拒绝旧凭据，下一次接入复用分组并签发新 token。
#[tokio::test]
async fn session_identity_fork_groups_extension_events_refresh_reject_and_readmit() {
    let server = ReportServer::start().await;

    let first = server.register("ext-1").await;

    // 暂留刷新：进入离线后，同一形状的 heartbeat 仍刷新并恢复在线。
    server.advance(Duration::from_secs(11));
    server.maintain().await;
    assert_eq!(
        session_of(&server.read_sessions().await, "ext-1")["online"],
        json!(false),
        "超过在线有效期后是离线暂留"
    );
    assert_accepted(&server.heartbeat(&first).await);
    let refreshed = server.read_sessions().await;
    let row = session_of(&refreshed, "ext-1");
    assert_eq!(row["online"], json!(true), "暂留期内的上报刷新登记：{row}");

    server.advance(Duration::from_secs(41));
    server.maintain().await;
    assert!(server.read_sessions().await.is_empty(), "维护已清除登记");
    assert_rejected(&server.heartbeat(&first).await, 401, "invalid-agent-credentials");
    assert_rejected(&server.state(&first, "idle").await, 401, "invalid-agent-credentials");
    assert!(
        server.read_sessions().await.is_empty(),
        "普通上报不得隐式建行（服务端不代扩展重试）"
    );

    let second = server.register("ext-1").await;
    assert_eq!(first.agent_id, second.agent_id);
    assert!(first.token != second.token, "manual reconnect must issue a new token");
    let reregistered = server.read_sessions().await;
    assert_eq!(reregistered.len(), 1);
    let view = session_of(&reregistered, "ext-1");
    assert_eq!(view["agentId"], second.agent_id);
    assert_eq!(view["online"], true);
}
