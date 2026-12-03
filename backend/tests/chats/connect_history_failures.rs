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
        "records":[{"sessionId":"native-id","sessionName":"Recovered update","agentType":"omp","cwd":"C:/literal/project","firstRecordedAt":1_700_000_002_000u64}]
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
