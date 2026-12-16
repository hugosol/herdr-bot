#[path = "../common/mod.rs"]
mod common;

use std::{path::Path, sync::{Arc, atomic::{AtomicU64, Ordering}}};
use common::{ChatCredentials, HttpResponse, TempDir, TestServer, get_over_tcp, post_json_over_tcp};
use herdr_bot::{Config, PowerOff, PowerOffFailure};
use serde_json::{Value, json};

struct NeverPowerOff;
impl PowerOff for NeverPowerOff {
    fn power_off(&self) -> Result<(), PowerOffFailure> { panic!("test must never power off") }
}

fn config(root: &TempDir) -> Config {
    let mut config = common::config(Path::new("unused.bat"), root.path());
    config.sessions.history_file = root.path().join("history.json");
    config
}

async fn start(config: &Config) -> TestServer {
    TestServer::start_app(herdr_bot::app_with_power_off(config, Arc::new(NeverPowerOff))).await
}

async fn register(server: &TestServer, id: &str, name: &str, kind: &str) -> HttpResponse {
    post_json_over_tcp(server.addr(), "/api/sessions/events", &json!({
        "sessionId":id, "kind":"register", "data":{"cwd":"C:/literal/project", "sessionName":name, "agentType":"omp",
            "forkSources":[{"kind":kind,"sessionId":id}]}
    }).to_string()).await
}

async fn history(server: &TestServer) -> Value {
    let response = get_over_tcp(server.addr(), "/api/chats/history").await;
    assert_eq!(response.status, 200, "{}", response.body);
    serde_json::from_str(&response.body).unwrap()
}

fn denied(response: &HttpResponse, status: u16, code: &str) {
    assert_eq!(response.status, status, "{}", response.body);
    let body: Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(body["code"], code);
    assert!(body.get("token").is_none());
    assert!(body.get("chatId").is_none());
}

struct ManagedLaunch {
    server: TestServer,
    host: common::HerdrFixture,
    clock: Arc<herdr_bot::clock::ManualClock>,
    id: String,
    cwd: std::path::PathBuf,
    correlation: Value,
    history_file: std::path::PathBuf,
}

impl ManagedLaunch {
    const SESSION: &'static str = "managed-fault-native";

    async fn start(root: &TempDir) -> Self {
        let host = common::HerdrFixture::new("managed HTTP registration fault");
        host.set_behavior(json!({"manual_launch_events":true}));
        let mut config = config(root);
        config.tasks.storage_file = root.path().join("tasks.json");
        config.zones.registry_file = root.path().join("zones.json");
        config.agent_host = crate::common::tui(host.executable());
        let clock = Arc::new(herdr_bot::clock::ManualClock::new());
        let sessions = Arc::new(herdr_bot::sessions::SessionsState::with_policy_and_clock(
            herdr_bot::sessions::SessionPolicy::from_seconds(120, 120), clock.clone()));
        let server = TestServer::start_app(herdr_bot::app_with_sessions(&config, Arc::new(NeverPowerOff), sessions)).await;
        let addr = server.addr();
        let post = |path: &'static str, data: Value, status| async move {
            let response = post_json_over_tcp(addr, path, &data.to_string()).await;
            assert_eq!(response.status, status, "{}", response.body);
            serde_json::from_str::<Value>(&response.body).unwrap()
        };
        let cwd = root.path().join("work");
        std::fs::create_dir(&cwd).unwrap();
        post("/api/zones", json!({"path":cwd,"id":"work"}), 200).await;
        let task = post("/api/tasks", json!({"name":"launch receipt fixture","agent":"omp","model":"default","chatName":"fault {chat.no}","prompt":"no input before confirmation"}), 200).await;
        let task_id = &task["tasks"][0]["id"];
        let preview = post("/api/chats/preview", json!({"zone":"work","taskId":task_id}), 200).await;
        let accepted = post("/api/chats", json!({"zone":"work","taskId":task_id,"chatNo":preview["chatNo"]}), 202).await;
        let id = accepted["id"].as_str().unwrap().to_owned();
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while Self::read(&server, &id).await["stage"] != "initializing" {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        }).await.expect("launch reaches identity boundary");
        let correlation = common::read_json_lines(&host.path().join("tab-launches.jsonl")).pop().unwrap();
        let launch = Self { server, host, clock, id, cwd, correlation, history_file: config.sessions.history_file };
        launch.report("launch_identity").await;
        launch
    }

    async fn read(server: &TestServer, id: &str) -> Value {
        let response = get_over_tcp(server.addr(), &format!("/api/chats/{id}")).await;
        assert_eq!(response.status, 200, "{}", response.body);
        serde_json::from_str(&response.body).unwrap()
    }

    async fn report(&self, kind: &str) {
        let response = common::report_launch(&self.server, &self.host, "omp", self.cwd.to_str().unwrap(), Self::SESSION, None, kind).await;
        assert_eq!(response.status, 200, "{}", response.body);
    }

    fn registration(&self, source: &str) -> String {
        json!({"kind":"register","sessionId":Self::SESSION,"data":{
            "cwd":self.cwd,"agentType":"omp","pid":common::read_json_lines(&self.host.path().join("started.jsonl"))[0]["pid"],"forkSources":[{"kind":source,"sessionId":Self::SESSION}],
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
        assert!(failed.get("chatId").is_none());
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
    assert!(before["sessions"][0].get("chatId").is_none());
    let blocked = common::HistoryWriteBlock::new(&launch.history_file);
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
    let chat_id = &registered["session"]["chatId"];
    let saved = history(&launch.server).await;
    assert_eq!(saved["sessions"][0]["chatId"], *chat_id);
    assert_eq!(saved["sessions"][0]["records"][0]["sessionId"], ManagedLaunch::SESSION);
    launch.clock.advance(std::time::Duration::from_secs(31));
    launch.failed("registration-unconfirmed").await;
    let mut fresh = common::sse::SseConnection::open(addr, "/api/sessions/events", &[]).await;
    let status = fresh.next_event("snapshot").await.json();
    assert_eq!(status["sessions"].as_array().unwrap().len(), 1);
    assert_eq!(status["sessions"][0]["chatId"], *chat_id, "lost receipt must not erase the admission");
    assert_eq!(history(&launch.server).await, saved);
}

struct ServerClock(AtomicU64);
impl herdr_bot::clock::Clock for ServerClock {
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
    let sessions = Arc::new(herdr_bot::sessions::SessionsState::with_policy_and_clock(config.sessions.policy(), clock.clone()));
    let server = TestServer::start_app(herdr_bot::app_with_sessions(&config, Arc::new(NeverPowerOff), sessions)).await;
    let blocked = common::HistoryWriteBlock::new(&config.sessions.history_file);
    denied(&register(&server, "native-id", "Never saved", "root").await, 500, "history-save-failed");
    drop(blocked);
    clock.0.store(1_700_000_002_000, Ordering::SeqCst);
    let chat = ChatCredentials::from_registration(&register(&server, "native-id", "First saved", "root").await);
    let update = |title| json!({"sessionId":"native-id","agentType":"omp","cwd":"C:/literal/project","sessionName":title});
    let blocked = common::HistoryWriteBlock::new(&config.sessions.history_file);
    clock.0.store(1_700_000_003_000, Ordering::SeqCst);
    let failed = chat.event(server.addr(), "session", Some(update("Rejected update"))).await;
    denied(&failed, 500, "history-save-failed");
    let rejected = chat.event(server.addr(), "heartbeat", Some(json!({"sessionName":"Rejected beat"}))).await;
    denied(&rejected, 500, "history-save-failed");
    let before = history(&server).await;
    assert_eq!(before["sessions"][0]["records"][0]["sessionName"], "First saved");
    drop(blocked);
    clock.0.store(1_700_000_004_000, Ordering::SeqCst);
    assert_eq!(chat.event(server.addr(), "session", Some(update("Recovered update"))).await.status, 200);
    drop(server);
    let restarted = start(&config).await;
    let after = history(&restarted).await;
    assert_eq!(after["sessions"], json!([{
        "chatId":chat.chat_id, "firstRecordedAt":1_700_000_002_000u64, "root":{"agentType":"omp","sessionId":"native-id"},
        "title":"Recovered update", "agentType":"omp", "cwd":"C:/literal/project",
        "records":[{"sessionId":"native-id","sessionName":"Recovered update","displayName":"Recovered update","agentType":"omp","cwd":"C:/literal/project","firstRecordedAt":1_700_000_002_000u64}]
    }]));
}

// S1: an unreadable, outdated, mixed, or invalid document is not an empty
// catalog. The attempted writes must leave the exact bytes alone.
#[cfg(windows)]
#[tokio::test]
async fn session_identity_fork_groups_unreadable_and_invalid_storage_are_never_overwritten() {
    use std::os::windows::fs::OpenOptionsExt;
    let root = TempDir::new("connect-history-unreadable");
    let config = config(&root);
    let server = start(&config).await;
    let chat = ChatCredentials::from_registration(&register(&server, "preserved-native-id", "Exact original", "root").await);
    let original = std::fs::read(&config.sessions.history_file).unwrap();
    let expected = history(&server).await;
    let locked = std::fs::OpenOptions::new().read(true).write(true).share_mode(0).open(&config.sessions.history_file).unwrap();
    denied(&get_over_tcp(server.addr(), "/api/chats/history").await, 500, "history-unreadable");
    let update = chat.event(server.addr(), "session", Some(json!({
        "sessionId":"preserved-native-id", "agentType":"omp", "cwd":"C:/literal/project", "sessionName":"Must not replace",
    }))).await;
    denied(&update, 500, "history-save-failed");
    denied(&register(&server, "unexpected-new-id", "Must not save", "root").await, 500, "history-save-failed");
    drop(locked);
    assert_eq!(std::fs::read(&config.sessions.history_file).unwrap(), original);
    let mut mixed: Value = serde_json::from_slice(&original).unwrap();
    mixed["sessions"][0]["records"] = json!([]);
    let mut version: Value = serde_json::from_slice(&original).unwrap();
    version["version"] = json!(77);
    for invalid in [b"invalid history content\n".to_vec(), b"[]".to_vec(), serde_json::to_vec(&mixed).unwrap(), serde_json::to_vec(&version).unwrap()] {
        std::fs::write(&config.sessions.history_file, &invalid).unwrap();
        denied(&get_over_tcp(server.addr(), "/api/chats/history").await, 500, "history-unreadable");
        denied(&register(&server, "unexpected-new-id", "Must not save", "root").await, 500, "history-save-failed");
        assert_eq!(std::fs::read(&config.sessions.history_file).unwrap(), invalid);
    }
    std::fs::write(&config.sessions.history_file, original).unwrap();
    drop(server);
    let restarted = start(&config).await;
    assert_eq!(history(&restarted).await, expected);
}

#[tokio::test]
async fn session_identity_fork_groups_failed_history_has_no_autonomous_write_retry() {
    let root = TempDir::new("connect-history-no-retry");
    let config = config(&root);
    let server = start(&config).await;
    let blocked = common::HistoryWriteBlock::new(&config.sessions.history_file);
    denied(&register(&server, "never-background-retry", "Not yet saved", "root").await, 500, "history-save-failed");
    drop(blocked);
    tokio::time::pause();
    for _ in 0..12 {
        tokio::time::advance(std::time::Duration::from_secs(3600)).await;
        tokio::task::yield_now().await;
        assert!(!config.sessions.history_file.exists(), "no timer may retry the failed write");
    }
    tokio::time::resume();
    let _ = ChatCredentials::from_registration(&register(&server, "never-background-retry", "Explicit retry", "root").await);
    let after = history(&server).await;
    assert_eq!(after["total"], 1);
    assert_eq!(after["sessions"][0]["records"][0]["sessionName"], "Explicit retry");
}

// S1: after saving identity without a group, block replacement on the real
// file. If root membership were published only in memory or success were sent
// early, the receipt, snapshot, or restarted read would disagree.
#[tokio::test]
async fn session_identity_fork_groups_root_write_failure_preserves_prior_unresolved_identity() {
    let root = TempDir::new("connect-history-failure");
    let config = config(&root);
    let server = start(&config).await;
    denied(&register(&server, "last-unsolved", "Saved name", "unknown").await, 409, "session-ungrouped");
    let before = history(&server).await;
    let original = std::fs::read(&config.sessions.history_file).unwrap();
    let blocked = common::HistoryWriteBlock::new(&config.sessions.history_file);
    denied(&register(&server, "last-unsolved", "Not saved", "root").await, 500, "history-save-failed");
    let mut feed = common::sse::SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
    let status = feed.next_event("snapshot").await.json();
    assert_eq!(status["sessions"], json!([]));
    drop(feed);
    drop(server);
    drop(blocked);
    let restarted = start(&config).await;
    assert_eq!(history(&restarted).await, before);
    assert_eq!(std::fs::read(&config.sessions.history_file).unwrap(), original);
    let retry = ChatCredentials::from_registration(&register(&restarted, "last-unsolved", "Saved name", "root").await);
    let after = history(&restarted).await;
    assert_eq!(after["total"], 1);
    let row = &after["sessions"][0];
    assert_eq!(row["chatId"], retry.chat_id);
    assert_eq!(row["root"], json!({"agentType":"omp","sessionId":"last-unsolved"}));
    assert_eq!(row["records"], before["sessions"][0]["records"]);
    assert!(!std::fs::read_to_string(&config.sessions.history_file).unwrap().contains(&retry.token));
}
