#[path = "../common/mod.rs"]
mod common;

use std::{path::Path, sync::{Arc, atomic::{AtomicU64, Ordering}}};
use common::{AgentCredentials, HttpResponse, TempDir, TestServer, get_over_tcp, post_json_over_tcp};
use pi_argonauts::{Config, PowerOff, PowerOffFailure};
use serde_json::{Value, json};

struct NeverPowerOff;
impl PowerOff for NeverPowerOff {
    fn power_off(&self) -> Result<(), PowerOffFailure> { panic!("test must never power off") }
}

fn config(root: &TempDir) -> Config {
    common::config(Path::new("unused.bat"), root.path())
}

async fn start(config: &Config) -> TestServer {
    TestServer::start_app(pi_argonauts::app_with_power_off(config, Arc::new(NeverPowerOff))).await
}

async fn register(server: &TestServer, id: &str, name: &str, kind: &str) -> HttpResponse {
    post_json_over_tcp(server.addr(), "/api/sessions/events", &json!({
        "sessionId":id, "kind":"register", "data":{"cwd":"C:/literal/project", "sessionName":name, "harness":"omp",
            "forkSources":[{"kind":kind,"sessionId":id}]}
    }).to_string()).await
}

async fn history(server: &TestServer) -> Value {
    let response = get_over_tcp(server.addr(), "/api/agents/history").await;
    assert_eq!(response.status, 200, "{}", response.body);
    serde_json::from_str(&response.body).unwrap()
}

fn denied(response: &HttpResponse, status: u16, code: &str) {
    assert_eq!(response.status, status, "{}", response.body);
    let body: Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(body["code"], code);
    assert!(body.get("token").is_none());
    assert!(body.get("agentId").is_none());
}

struct ManagedLaunch {
    server: TestServer,
    host: common::HerdrFixture,
    clock: Arc<pi_argonauts::clock::ManualClock>,
    id: String,
    cwd: std::path::PathBuf,
    correlation: Value,
    data_directory: std::path::PathBuf,
}

impl ManagedLaunch {
    const SESSION: &'static str = "managed-fault-native";

    async fn start(root: &TempDir) -> Self {
        let host = common::HerdrFixture::new("managed HTTP registration fault");
        host.set_behavior(json!({"manual_launch_events":true}));
        let mut config = config(root);
        config.tasks.storage_file = root.path().join("tasks.json");
        config.docks.registry_file = root.path().join("docks.json");
        config.agent_host = crate::common::tui(host.executable());
        let clock = Arc::new(pi_argonauts::clock::ManualClock::new());
        let sessions = Arc::new(pi_argonauts::sessions::SessionsState::with_policy_and_clock(
            pi_argonauts::sessions::SessionPolicy::from_seconds(120, 120), clock.clone()));
        let server = TestServer::start_app(pi_argonauts::app_with_sessions(&config, Arc::new(NeverPowerOff), sessions)).await;
        let addr = server.addr();
        let post = |path: &'static str, data: Value, status| async move {
            let response = post_json_over_tcp(addr, path, &data.to_string()).await;
            assert_eq!(response.status, status, "{}", response.body);
            serde_json::from_str::<Value>(&response.body).unwrap()
        };
        let cwd = root.path().join("work");
        std::fs::create_dir(&cwd).unwrap();
        post("/api/docks", json!({"path":cwd,"id":"work"}), 200).await;
        let task = post("/api/tasks", json!({"name":"launch receipt fixture","harness":"omp","model":"default","prompt":"no input before confirmation"}), 200).await;
        let task_id = &task["tasks"][0]["id"];
        let preview = post("/api/agents/preview", json!({"dock":"work","taskId":task_id}), 200).await;
        let accepted = post("/api/agents", json!({"dock":"work","taskId":task_id,"agentNo":preview["agentNo"]}), 202).await;
        let id = accepted["launchId"].as_str().unwrap().to_owned();
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while Self::read(&server, &id).await["stage"] != "initializing" {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        }).await.expect("launch reaches identity boundary");
        let correlation = common::read_json_lines(&host.path().join("tab-launches.jsonl")).pop().unwrap();
        let launch = Self { server, host, clock, id, cwd, correlation, data_directory: config.data_directory };
        launch.report("launch_identity").await;
        launch
    }

    async fn read(server: &TestServer, id: &str) -> Value {
        let response = get_over_tcp(server.addr(), &format!("/api/agents/{id}")).await;
        assert_eq!(response.status, 200, "{}", response.body);
        serde_json::from_str(&response.body).unwrap()
    }

    async fn report(&self, kind: &str) {
        let response = common::report_launch(&self.server, &self.host, "omp", self.cwd.to_str().unwrap(), Self::SESSION, None, kind).await;
        assert_eq!(response.status, 200, "{}", response.body);
    }

    fn registration(&self, source: &str) -> String {
        json!({"kind":"register","sessionId":Self::SESSION,"data":{
            "cwd":self.cwd,"harness":"omp","pid":common::read_json_lines(&self.host.path().join("started.jsonl"))[0]["pid"],"forkSources":[{"kind":source,"sessionId":Self::SESSION}],
            "launch":{"launchId":self.correlation["launch"]}
        }}).to_string()
    }

    async fn failed(&self, code: &str) {
        let failed = tokio::time::timeout(std::time::Duration::from_secs(3), async {
            loop {
                let view = Self::read(&self.server, &self.id).await;
                if view["stage"] == "failed" { break view; }
                assert_ne!(view["stage"], "succeeded");
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        }).await.expect("startup explicitly reports failed admission");
        assert_eq!(failed["failure"]["code"], code);
        assert_eq!(failed["inputSubmitted"], false);
        assert_eq!(failed["inputOutcome"], "not-submitted");
        assert!(failed.get("agentId").is_none());
        assert!(self.host.calls().iter().all(|call| call["kind"] != "agent_prompt"));
    }
}

// P46: exercise real history publication after saving an unresolved native
// identity. Failure cannot turn the job ready or write the group later.
#[tokio::test]
async fn session_identity_fork_groups_managed_group_write_failure_does_not_admit_or_retry() {
    let root = TempDir::new("managed group publication failure");
    let launch = ManagedLaunch::start(&root).await;
    let addr = launch.server.addr();
    denied(&post_json_over_tcp(addr, "/api/sessions/events", &launch.registration("unknown")).await, 409, "session-ungrouped");
    let before = history(&launch.server).await;
    assert!(before["sessions"][0].get("agentId").is_none());
    let blocked = common::HistoryWriteBlock::new(&launch.data_directory);
    denied(&post_json_over_tcp(addr, "/api/sessions/events", &launch.registration("root")).await, 500, "history-save-failed");
    launch.failed("history-save-failed").await;
    drop(blocked);
    launch.clock.advance(std::time::Duration::from_secs(60));
    let mut feed = common::sse::SseConnection::open(addr, "/api/sessions/events", &[]).await;
    assert_eq!(feed.next_event("snapshot").await.json()["sessions"], json!([]));
    assert_eq!(history(&launch.server).await, before);
}

// P46: the client never reads the registration response. Independent SSE and
// history prove the actual write went through, but native ready alone cannot
// prove receipt, establish a business association, or release input.
#[tokio::test]
async fn session_identity_fork_groups_committed_registration_without_receipt_stays_unready() {
    let root = TempDir::new("managed registration lost receipt");
    let launch = ManagedLaunch::start(&root).await;
    let addr = launch.server.addr();
    launch.report("launch_ready").await;
    let mut feed = common::sse::SseConnection::open(addr, "/api/sessions/events", &[]).await;
    assert_eq!(feed.next_event("snapshot").await.json()["sessions"], json!([]));
    let request = common::OpenJsonRequest::submit(addr, "/api/sessions/events", &launch.registration("root")).await;
    let registered = feed.next_event("upsert").await.json();
    request.abort();
    assert_eq!(registered["session"]["sessionId"], ManagedLaunch::SESSION);
    let agent_id = &registered["session"]["agentId"];
    let saved = history(&launch.server).await;
    assert_eq!(saved["sessions"][0]["agentId"], *agent_id);
    assert_eq!(saved["sessions"][0]["records"][0]["sessionId"], ManagedLaunch::SESSION);
    launch.clock.advance(std::time::Duration::from_secs(31));
    launch.failed("registration-unconfirmed").await;
    let mut fresh = common::sse::SseConnection::open(addr, "/api/sessions/events", &[]).await;
    let status = fresh.next_event("snapshot").await.json();
    assert_eq!(status["sessions"].as_array().unwrap().len(), 1);
    assert_eq!(status["sessions"][0]["agentId"], *agent_id, "lost receipt must not erase the admission");
    assert_eq!(history(&launch.server).await, saved);
}

struct ServerClock(AtomicU64);
impl pi_argonauts::clock::Clock for ServerClock {
    fn now(&self) -> std::time::Instant { std::time::Instant::now() }
    fn unix_millis(&self) -> u64 { self.0.load(Ordering::SeqCst) }
}

// S1: a failed publication must not allocate a first time or grant credentials.
// Literal times distinguish a successful retry from reusing failed state.
#[tokio::test]
async fn session_identity_fork_groups_explicit_retry_allocates_only_the_first_saved_time() {
    let root = TempDir::new("connect-history-time");
    let config = config(&root);
    let clock = Arc::new(ServerClock(AtomicU64::new(1_700_000_001_000)));
    let sessions = Arc::new(pi_argonauts::sessions::SessionsState::with_policy_and_clock(config.sessions.policy(), clock.clone()));
    let server = TestServer::start_app(pi_argonauts::app_with_sessions(&config, Arc::new(NeverPowerOff), sessions)).await;
    let blocked = common::HistoryWriteBlock::new(&config.data_directory);
    denied(&register(&server, "native-id", "Never saved", "root").await, 500, "history-save-failed");
    drop(blocked);
    clock.0.store(1_700_000_002_000, Ordering::SeqCst);
    let agent = AgentCredentials::from_registration(&register(&server, "native-id", "First saved", "root").await);
    let update = |title| json!({"sessionId":"native-id","harness":"omp","cwd":"C:/literal/project","sessionName":title});
    let blocked = common::HistoryWriteBlock::new(&config.data_directory);
    clock.0.store(1_700_000_003_000, Ordering::SeqCst);
    let failed = agent.event(server.addr(), "session", Some(update("Rejected update"))).await;
    denied(&failed, 500, "history-save-failed");
    let rejected = agent.event(server.addr(), "heartbeat", Some(json!({"sessionName":"Rejected beat"}))).await;
    denied(&rejected, 500, "history-save-failed");
    let before = history(&server).await;
    assert_eq!(before["sessions"][0]["records"][0]["sessionName"], "First saved");
    drop(blocked);
    clock.0.store(1_700_000_004_000, Ordering::SeqCst);
    assert_eq!(agent.event(server.addr(), "session", Some(update("Recovered update"))).await.status, 200);
    drop(server);
    let restarted = start(&config).await;
    let after = history(&restarted).await;
    assert_eq!(after["sessions"], json!([{
        "agentId":agent.agent_id, "firstRecordedAt":1_700_000_002_000u64, "root":{"harness":"omp","sessionId":"native-id"},
        "title":"Recovered update", "harness":"omp",
        "records":[{"sessionId":"native-id","sessionName":"Recovered update","displayName":"Recovered update","harness":"omp","cwd":"C:/literal/project","firstRecordedAt":1_700_000_002_000u64}]
    }]));
}

// A damaged schema must not be mistaken for empty history or repaired by a write.
#[tokio::test]
async fn session_identity_fork_groups_unreadable_and_invalid_storage_are_never_overwritten() {
    let root = TempDir::new("connect-history-unreadable");
    let config = config(&root);
    let server = start(&config).await;
    let agent = AgentCredentials::from_registration(&register(&server, "preserved-native-id", "Exact original", "root").await);
    let original = common::history_snapshot(&config.data_directory);
    let expected = history(&server).await;
    let db = rusqlite::Connection::open(config.data_directory.join("pi-argonauts.db")).unwrap();
    db.execute_batch("ALTER TABLE sessions RENAME TO unavailable_sessions").unwrap();
    denied(&get_over_tcp(server.addr(), "/api/agents/history").await, 500, "history-unreadable");
    let update = agent.event(server.addr(), "session", Some(json!({
        "sessionId":"preserved-native-id", "harness":"omp", "cwd":"C:/literal/project", "sessionName":"Must not replace",
    }))).await;
    denied(&update, 500, "history-save-failed");
    denied(&register(&server, "unexpected-new-id", "Must not save", "root").await, 500, "history-save-failed");
    db.execute_batch("ALTER TABLE unavailable_sessions RENAME TO sessions").unwrap();
    assert_eq!(common::history_snapshot(&config.data_directory), original);
    drop(server);
    let restarted = start(&config).await;
    assert_eq!(history(&restarted).await, expected);
}

#[tokio::test]
async fn session_identity_fork_groups_failed_history_has_no_autonomous_write_retry() {
    let root = TempDir::new("connect-history-no-retry");
    let config = config(&root);
    let server = start(&config).await;
    let empty = common::history_snapshot(&config.data_directory);
    let blocked = common::HistoryWriteBlock::new(&config.data_directory);
    denied(&register(&server, "never-background-retry", "Not yet saved", "root").await, 500, "history-save-failed");
    drop(blocked);
    tokio::time::pause();
    for _ in 0..12 {
        tokio::time::advance(std::time::Duration::from_secs(3600)).await;
        tokio::task::yield_now().await;
        assert_eq!(common::history_snapshot(&config.data_directory), empty, "no timer may retry the failed write");
    }
    tokio::time::resume();
    let _ = AgentCredentials::from_registration(&register(&server, "never-background-retry", "Explicit retry", "root").await);
    let after = history(&server).await;
    assert_eq!(after["total"], 1);
    assert_eq!(after["sessions"][0]["records"][0]["sessionName"], "Explicit retry");
}

// Reject the session link after creating its Agent. The new Agent, name change
// and membership must all roll back; no registration can be published.
#[tokio::test]
async fn session_identity_fork_groups_root_write_failure_preserves_prior_unresolved_identity() {
    let root = TempDir::new("connect-history-failure");
    let config = config(&root);
    let server = start(&config).await;
    denied(&register(&server, "last-unsolved", "Saved name", "unknown").await, 409, "session-ungrouped");
    let before = history(&server).await;
    let original = common::history_snapshot(&config.data_directory);
    let db = rusqlite::Connection::open(config.data_directory.join("pi-argonauts.db")).unwrap();
    db.execute_batch("
        CREATE TRIGGER deny_link BEFORE UPDATE ON sessions WHEN NEW.agent_id IS NOT NULL
        BEGIN SELECT RAISE(ABORT, 'membership unavailable'); END;
        CREATE TRIGGER deny_insert BEFORE INSERT ON sessions WHEN NEW.agent_id IS NOT NULL
        BEGIN SELECT RAISE(ABORT, 'membership unavailable'); END;
    ").unwrap();
    denied(&register(&server, "last-unsolved", "Not saved", "root").await, 500, "history-save-failed");
    let mut feed = common::sse::SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
    let status = feed.next_event("snapshot").await.json();
    assert_eq!(status["sessions"], json!([]));
    drop(feed);
    drop(server);
    db.execute_batch("DROP TRIGGER deny_link; DROP TRIGGER deny_insert;").unwrap();
    let restarted = start(&config).await;
    assert_eq!(history(&restarted).await, before);
    assert_eq!(common::history_snapshot(&config.data_directory), original);
    let retry = AgentCredentials::from_registration(&register(&restarted, "last-unsolved", "Saved name", "root").await);
    let after = history(&restarted).await;
    assert_eq!(after["total"], 1);
    let row = &after["sessions"][0];
    assert_eq!(row["agentId"], retry.agent_id);
    assert_eq!(row["root"], json!({"harness":"omp","sessionId":"last-unsolved"}));
    assert_eq!(row["records"], before["sessions"][0]["records"]);
    assert!(!common::history_snapshot(&config.data_directory).to_string().contains(&retry.token));
}
