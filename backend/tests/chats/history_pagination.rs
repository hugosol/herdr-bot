//! Approved seams: S2 public HTTP; disk fixtures supply independent server times,
//! never serve as an assertion side channel. S1 is covered by historyPagination.spec.ts.
#[path = "../common/mod.rs"]
mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use common::{TempDir, TestServer, get_over_tcp};
use herdr_bot::clock::{Clock, ManualClock};
use herdr_bot::{PowerOff, PowerOffFailure};
use serde_json::{Value, json};

struct NeverPowerOff;
impl PowerOff for NeverPowerOff {
    fn power_off(&self) -> Result<(), PowerOffFailure> { panic!("history never powers off") }
}

struct HistoryClock {
    timeline: ManualClock,
    started: Instant,
}

impl HistoryClock {
    fn new() -> Self {
        let timeline = ManualClock::new();
        let started = timeline.now();
        Self { timeline, started }
    }

    fn advance(&self, by: Duration) { self.timeline.advance(by); }
}

impl Clock for HistoryClock {
    fn now(&self) -> Instant { self.timeline.now() }
    fn unix_millis(&self) -> u64 { 946684800000 + self.now().duration_since(self.started).as_millis() as u64 }
}

fn seed(root: &TempDir, count: usize, tied: bool) -> herdr_bot::Config {
    let mut config = common::config(Path::new("unused.bat"), root.path());
    config.sessions.history_file = root.path().join("history.json");
    let (chats, sessions): (Vec<_>, Vec<_>) = (1..=count).map(|number| {
        let time = if tied { 946684800000_u64 } else { 946684800000 + number as u64 * 1000 };
        let chat_id = format!("chat-{number:03}");
        (json!({"chatId":chat_id,"firstRecordedAt":time}), json!({"chatId":chat_id,
            "sessionId":format!("native-{number:03}"),"sessionName":format!("Conversation {number}"),
            "agentType":"omp","cwd":root.path(),"firstRecordedAt":time}))
    }).unzip();
    std::fs::write(&config.sessions.history_file, json!({"version":1,"chats":chats,"sessions":sessions}).to_string()).unwrap();
    config
}

async fn page(server: &TestServer, number: usize) -> Value {
    let response = get_over_tcp(server.addr(), &format!("/api/chats/history?page={number}")).await;
    assert_eq!(response.status, 200, "{}", response.body);
    serde_json::from_str(&response.body).unwrap()
}

fn ids(body: &Value) -> Vec<String> {
    body["sessions"].as_array().unwrap().iter().map(|row| row["chatId"].as_str().unwrap().to_owned()).collect()
}

// P13: literal boundary 51 requires 50 newest rows then the oldest. An unbounded
// list, off-by-one offset or ignored page query cannot satisfy these observations.
#[tokio::test]
async fn fifty_one_records_have_exact_first_and_last_pages() {
    let root = TempDir::new("history-pages-51");
    let config = seed(&root, 51, false);
    let server = TestServer::start_app(herdr_bot::app_with_power_off(&config, Arc::new(NeverPowerOff))).await;
    let first = page(&server, 1).await;
    assert_eq!(first["pageSize"], 50);
    assert_eq!(first["page"], 1);
    assert_eq!(first["total"], 51);
    assert_eq!(first["totalPages"], 2);
    assert_eq!(ids(&first), (2..=51).rev().map(|n| format!("chat-{n:03}")).collect::<Vec<_>>());
    let last = page(&server, 2).await;
    assert_eq!(last["page"], 2);
    assert_eq!(ids(&last), ["chat-001"]);
    assert_eq!(page(&server, 1).await, first);
    assert_eq!(page(&server, 999).await, last);
}

// P13: empty, exactly full and multiple pages have exact independent ID ranges.
// Page metadata also defines first/last navigation without an inaccessible tail.
#[tokio::test]
async fn empty_full_and_multiple_pages_expose_every_record() {
    for count in [0, 50, 123] {
        let root = TempDir::new("history-page-boundaries");
        let config = seed(&root, count, false);
        let server = TestServer::start_app(herdr_bot::app_with_power_off(&config, Arc::new(NeverPowerOff))).await;
        let expected_ranges = match count { 0 => vec![(0, 0)], 50 => vec![(1, 50)], _ => vec![(74, 123), (24, 73), (1, 23)] };
        for (offset, (low, high)) in expected_ranges.iter().enumerate() {
            let result = page(&server, offset + 1).await;
            let expected: Vec<String> = if *high == 0 { vec![] } else { (*low..=*high).rev().map(|n| format!("chat-{n:03}")).collect() };
            assert_eq!(ids(&result), expected);
            assert_eq!(result["total"], count);
            assert_eq!(result["page"], offset + 1);
            assert_eq!(result["totalPages"], expected_ranges.len());
            assert!(ids(&result).len() <= 50);
        }
        assert_eq!(page(&server, 0).await, page(&server, 1).await);
        assert_eq!(page(&server, 999).await, page(&server, expected_ranges.len()).await);
    }
}

// P12: all rows have the same independently supplied timestamp. Do not freeze
// the tie-break choice: freeze each observed page, then require the exact union.
#[tokio::test]
async fn equal_first_times_have_stable_pages_and_an_exact_complete_set() {
    let root = TempDir::new("history-tied-pages");
    let config = seed(&root, 123, true);
    let server = TestServer::start_app(herdr_bot::app_with_power_off(&config, Arc::new(NeverPowerOff))).await;
    let pages = [page(&server, 1).await, page(&server, 2).await, page(&server, 3).await];
    assert_eq!(ids(&pages[0]).len(), 50);
    assert_eq!(ids(&pages[1]).len(), 50);
    assert_eq!(ids(&pages[2]).len(), 23);
    let mut all: Vec<String> = pages.iter().flat_map(ids).collect();
    all.sort();
    assert_eq!(all, (1..=123).map(|n| format!("chat-{n:03}")).collect::<Vec<_>>());
    for _ in 0..3 {
        for number in [3, 1, 2] { assert_eq!(page(&server, number).await, pages[number - 1]); }
    }
}

#[tokio::test]
async fn heartbeat_and_fork_registration_do_not_promote_old_history() {
    use herdr_bot::sessions::SessionsState;
    let root = TempDir::new("history-fixed-order");
    let config = seed(&root, 0, false);
    let clock = Arc::new(HistoryClock::new());
    let sessions = Arc::new(SessionsState::with_policy_and_clock(config.sessions.policy(), clock.clone()));
    let server = TestServer::start_app(herdr_bot::app_with_sessions(&config, Arc::new(NeverPowerOff), sessions)).await;
    let first = common::ChatCredentials::register(server.addr(), "native-001", json!({"cwd":"C:/old","agentType":"omp","sessionName":"Initial"})).await;
    let first_time = page(&server, 1).await["sessions"][0]["firstRecordedAt"].clone();
    clock.advance(Duration::from_secs(1));
    let second = common::ChatCredentials::register(server.addr(), "native-002", json!({"cwd":"C:/other","agentType":"omp"})).await;
    clock.advance(Duration::from_secs(1));
    assert_eq!(first.event(server.addr(), "heartbeat", None).await.status, 200);
    assert_eq!(ids(&page(&server, 1).await), [second.chat_id.as_str(), first.chat_id.as_str()]);
    assert_eq!(first.event(server.addr(), "unregister", None).await.status, 200);
    let fork = common::ChatCredentials::register(server.addr(), "native-next", json!({
        "cwd":"C:/updated", "agentType":"omp", "sessionName":"Updated metadata",
        "forkSources":[{"kind":"fork","sessionId":"native-next","parentSessionId":"native-001"}]
    })).await;
    assert_eq!(fork.chat_id, first.chat_id);
    let result = page(&server, 1).await;
    assert_eq!(ids(&result), [second.chat_id.as_str(), first.chat_id.as_str()]);
    assert_eq!(result["sessions"][1]["firstRecordedAt"], first_time);
    assert_eq!(result["sessions"][1]["records"][0]["cwd"], "C:/old");
    assert_eq!(result["sessions"][1]["records"][1]["cwd"], "C:/updated");
    assert_eq!(result["sessions"][1]["records"][1]["sessionName"], "Updated metadata");
}

async fn all_history(server: &TestServer) -> Vec<Value> {
    let first = page(server, 1).await;
    let total_pages = first["totalPages"].as_u64().unwrap() as usize;
    let mut records = first["sessions"].as_array().unwrap().clone();
    for number in 2..=total_pages { records.extend(page(server, number).await["sessions"].as_array().unwrap().clone()); }
    records
}

// P07: all 123 old rows are registered through HTTP, then unregister, zone
// removal and controlled expiry run through real handlers/maintenance. Observing
// SSE proves expiry actually happened; public paginated reads prove no deletion.
#[tokio::test]
async fn unregister_zone_removal_expiry_age_and_growth_never_evict_history() {
    use common::sse::SseConnection;
    use herdr_bot::sessions::{SessionPolicy, SessionsState};
    let root = TempDir::new("history-independent-retention");
    let mut config = seed(&root, 0, false);
    config.zones.registry_file = root.path().join("zones.json");
    let clock = Arc::new(HistoryClock::new());
    let sessions = Arc::new(SessionsState::with_policy_and_clock(SessionPolicy::default(), clock.clone()));
    let (app, state) = herdr_bot::app_with_state(&config, Arc::new(NeverPowerOff), sessions.clone());
    let server = TestServer::start_app(app).await;
    let mut chats = Vec::new();
    for number in 1..=123 {
        chats.push(common::ChatCredentials::register(server.addr(), &format!("native-{number:03}"), json!({"cwd":root.path(),"agentType":"omp"})).await);
        clock.advance(Duration::from_millis(1));
    }
    let before = all_history(&server).await;
    assert_eq!(before.len(), 123);
    assert_eq!(before[0]["chatId"], chats[122].chat_id);
    assert_eq!(before[122]["chatId"], chats[0].chat_id);
    assert_eq!(chats[122].event(server.addr(), "unregister", None).await.status, 200);
    assert_eq!(all_history(&server).await, before);
    for (method, payload) in [("POST", json!({"id":"history-zone","path":root.path()})), ("DELETE", json!({"id":"history-zone"}))] {
        let result = common::request_json_over_tcp(server.addr(), method, "/api/zones", Some(&payload.to_string())).await;
        assert_eq!(result.status, 200, "{}", result.body);
        assert_eq!(all_history(&server).await, before);
    }
    let mut observation = SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
    assert_eq!(observation.next_frame().await.json()["sessions"].as_array().unwrap().len(), 122);
    drop(observation);
    clock.advance(Duration::from_secs(41));
    sessions.scan_expired().await;
    state.shutdown.sessions_changed().await;
    let mut observation = SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
    assert_eq!(observation.next_frame().await.json()["sessions"], json!([]));
    assert_eq!(all_history(&server).await, before);
    clock.advance(Duration::from_secs(86400 * 365 * 20));
    sessions.scan_expired().await;
    let new_chat = common::ChatCredentials::register(server.addr(), "new-after-growth", json!({"cwd":"C:/new","agentType":"omp"})).await;
    let after = all_history(&server).await;
    assert_eq!(after.len(), 124);
    assert_eq!(after[0]["chatId"], new_chat.chat_id);
    assert_eq!(after[0]["records"][0]["sessionId"], "new-after-growth");
    assert_eq!(&after[1..], before.as_slice());
}


