//! S1: real TCP registration, history, and observation; file evidence uses owned temp storage.
#[path = "../common/mod.rs"]
mod common;

use std::{path::Path, sync::Arc, time::Duration};
use axum::{body::{Body, to_bytes}, extract::connect_info::MockConnectInfo, http::Request};
use common::{ChatCredentials, HttpResponse, TempDir, TestServer, get_over_tcp, post_json_over_tcp, request_json_over_tcp};
use herdr_bot::{Config, PowerOff, PowerOffFailure};
use serde_json::{Value, json};
use tower::ServiceExt;

struct NeverPowerOff;
impl PowerOff for NeverPowerOff {
    fn power_off(&self) -> Result<(), PowerOffFailure> { panic!("history never powers off") }
}

fn config(root: &TempDir) -> Config {
    common::config(Path::new("unused.bat"), root.path())
}

async fn start(config: &Config) -> TestServer {
    TestServer::start_app(herdr_bot::app_with_power_off(config, Arc::new(NeverPowerOff))).await
}

async fn history(server: &TestServer) -> Value {
    let response = get_over_tcp(server.addr(), "/api/chats/history").await;
    assert_eq!(response.status, 200, "{}", response.body);
    serde_json::from_str(&response.body).unwrap()
}

async fn register(server: &TestServer, id: &str, agent: &str, sources: Value) -> HttpResponse {
    post_json_over_tcp(server.addr(), "/api/sessions/events", &json!({
        "kind":"register", "sessionId":id, "data":{
            "cwd":"C:/known/project", "agentType":agent, "sessionName":"Same title", "forkSources":sources
        }
    }).to_string()).await
}

fn owns_root(id: &str) -> Value { json!([{"kind":"root","sessionId":id}]) }

fn rejected(response: &HttpResponse, expected: &str) {
    assert_eq!(response.status, 409, "{}", response.body);
    let denial: Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(denial["code"], expected);
    assert!(denial.get("token").is_none());
}

fn row_for<'a>(catalog: &'a Value, id: &str, agent: &str) -> &'a Value {
    catalog["sessions"].as_array().unwrap().iter().find(|row| row["records"].as_array().unwrap().iter()
        .any(|record| record["sessionId"] == id && record["agentType"] == agent)).unwrap()
}

// P03: no source is not a root. A random Chat or a session kept only in memory
// would fail the independent history and observation readbacks.
#[tokio::test]
async fn session_identity_fork_groups_saves_unresolved_identity_without_qualification() {
    let root = TempDir::new("history-register");
    let config = config(&root);
    let server = start(&config).await;
    let denied = post_json_over_tcp(server.addr(), "/api/sessions/events", &json!({
        "kind":"register", "sessionId":"native-full-id-001", "data":{"cwd":"C:/known/project","agentType":"omp"}
    }).to_string()).await;
    rejected(&denied, "session-ungrouped");
    let body = history(&server).await;
    assert_eq!(body["total"], 1);
    let entry = &body["sessions"][0];
    let time = entry["firstRecordedAt"].as_u64().unwrap();
    assert!(time > 0);
    assert_eq!(*entry, json!({"firstRecordedAt":time,"agentType":"omp","title":"native-full-id-001",
        "records":[{"sessionId":"native-full-id-001","displayName":"native-full-id-001",
        "cwd":"C:/known/project","agentType":"omp","sessionName":null,"firstRecordedAt":time}]}));
    let mut feed = common::sse::SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
    let snapshot = feed.next_event("snapshot").await.json();
    assert_eq!(snapshot["sessions"], json!([]));
}

#[tokio::test]
async fn missing_chat_title_uses_the_first_launch_not_the_latest_fork_or_native_name() {
    let root = TempDir::new("prior-launch-titles");
    let config = config(&root);
    common::seed_history(&config.data_directory, json!({
        "version":1, "chats":[{"chatId":"group","firstRecordedAt":1}],
        "sessions":[
            {"chatId":"group","sessionId":"fork","agentType":"omp","firstRecordedAt":3,"launchTitle":"Branch launch"},
            {"chatId":"group","sessionId":"origin","agentType":"omp","firstRecordedAt":1,"launchTitle":"Original launch","sessionName":"Auto title"}
        ]
    }));
    let before = common::history_snapshot(&config.data_directory);
    let server = start(&config).await;
    let catalog = history(&server).await;
    let row = row_for(&catalog, "origin", "omp");
    assert_eq!(row["title"], "Original launch");
    assert_eq!(row["records"][1]["displayName"], "Auto title");
    assert_eq!(common::history_snapshot(&config.data_directory), before);
    let fork = ChatCredentials::register(server.addr(), "fork", json!({"agentType":"omp","cwd":"C:/fork","sessionName":"Fork renamed"})).await;
    let saved = common::history_snapshot(&config.data_directory);
    assert_eq!(saved["chats"][0]["title"], "Original launch");
    assert_eq!(fork.event(server.addr(), "heartbeat", Some(json!({"sessionName":"New auto title"}))).await.status, 200);
    let catalog = history(&server).await;
    let row = row_for(&catalog, "fork", "omp");
    assert_eq!(row["title"], "Original launch");
    assert_eq!(row["records"][0]["displayName"], "New auto title");
}

#[tokio::test]
async fn latest_recorded_name_follows_its_own_updates_even_when_initially_unnamed() {
    let root = TempDir::new("session-display-names");
    let config = config(&root);
    common::seed_history(&config.data_directory, json!({
        "version":1,
        "chats":[{"chatId":"group","firstRecordedAt":1},
                 {"chatId":"empty","firstRecordedAt":2,"title":"Kept"}],
        "sessions":[
            {"chatId":"group","sessionId":"earlier-tie","agentType":"pi","firstRecordedAt":5,"sessionName":"Earlier tie"},
            {"chatId":"group","sessionId":"latest","agentType":"pi","firstRecordedAt":5},
            {"chatId":"group","sessionId":"older","agentType":"pi","firstRecordedAt":3,"sessionName":"Older"}
        ]
    }));
    let server = start(&config).await;
    let addr = server.addr();
    let initial = history(&server).await;
    assert_eq!(initial["sessions"][0]["title"], "Kept");
    assert_eq!(row_for(&initial, "latest", "pi")["title"], "latest");
    let chat = ChatCredentials::register(addr, "latest", json!({"agentType":"pi","cwd":"C:/work"})).await;
    let older = ChatCredentials::register(addr, "older", json!({"agentType":"pi","cwd":"C:/work","sessionName":"Reopened"})).await;
    assert_eq!(older.chat_id, chat.chat_id);
    for (data, expected) in [
        (json!({"sessionName":"Named later"}), "Named later"),
        (json!({"value":"working"}), "Named later"),
        (json!({"sessionName":null}), "latest"),
        (json!({"sessionName":"Named again"}), "Named again"),
    ] {
        assert_eq!(chat.event(addr, "heartbeat", Some(data)).await.status, 200);
        let catalog = history(&server).await;
        let group = row_for(&catalog, "latest", "pi");
        assert_eq!(group["title"], expected);
        assert_eq!(group["records"][1]["displayName"], expected);
        assert_eq!(group["records"][2]["displayName"], "Reopened");
    }
    assert_eq!(chat.event(addr, "unregister", None).await.status, 200);
    let data = json!({"agentType":"pi","cwd":"C:/work"});
    let reconnected = ChatCredentials::register(addr, "latest", data).await;
    let mut feed = common::sse::SseConnection::open(addr, "/api/sessions/events", &[]).await;
    let snapshot = feed.next_event("snapshot").await.json();
    assert_eq!(snapshot["sessions"][1]["displayName"], "Named again");
    assert_eq!(reconnected.event(addr, "session", Some(json!({"sessionId":"latest","agentType":"pi","cwd":"C:/work","sessionName":null}))).await.status, 200);
    assert_eq!(row_for(&history(&server).await, "latest", "pi")["title"], "latest");
}

// P01/P02/P47: duplicate-ID/reconnect and latest-source-wins bugs would leave
// extra rows or move A. Same title/cwd and another agent are independent controls.
#[tokio::test]
async fn session_identity_fork_groups_keeps_composite_identity_and_known_membership_after_restart() {
    let root = TempDir::new("history-durable-groups");
    let config = config(&root);
    let server = start(&config).await;
    let one = ChatCredentials::from_registration(&register(&server, "native-a", "omp", owns_root("native-a")).await);
    let two = ChatCredentials::from_registration(&register(&server, "native-b", "omp", owns_root("native-b")).await);
    let pi = ChatCredentials::from_registration(&register(&server, "native-a", "pi", owns_root("native-a")).await);
    assert_ne!(one.chat_id, two.chat_id);
    assert_ne!(one.chat_id, pi.chat_id);
    assert_ne!(two.chat_id, pi.chat_id);
    let conflict = json!([{"kind":"fork","sessionId":"native-a","parentSessionId":"native-b"}]);
    let before = history(&server).await;
    assert_eq!(one.event(server.addr(), "unregister", None).await.status, 200);
    let returned = ChatCredentials::from_registration(&register(&server, "native-a", "omp", conflict.clone()).await);
    assert_eq!(returned.chat_id, one.chat_id);
    drop(server);
    let server = start(&config).await;
    assert_eq!(history(&server).await, before);
    let after_restart = ChatCredentials::from_registration(&register(&server, "native-a", "omp", conflict).await);
    assert_eq!(after_restart.chat_id, one.chat_id);
    let catalog = history(&server).await;
    assert_eq!(catalog, before);
    assert_eq!(catalog["total"], 3);
    for (id, agent, chat) in [("native-a", "omp", &one), ("native-b", "omp", &two), ("native-a", "pi", &pi)] {
        let row = row_for(&catalog, id, agent);
        assert_eq!(row["chatId"], chat.chat_id);
        assert_eq!(row["root"], json!({"sessionId":id,"agentType":agent}));
        assert_eq!(row["records"].as_array().unwrap().len(), 1);
        assert_eq!(row["records"][0]["sessionName"], "Same title");
        assert_eq!(row["records"][0]["cwd"], "C:/known/project");
    }
    let saved = common::history_snapshot(&config.data_directory);
    let bytes = saved.to_string();
    assert_eq!(saved["chats"].as_array().unwrap().len(), 3);
    assert_eq!(saved["sessions"].as_array().unwrap().len(), 3);
    for chat in [one, two, pi, returned, after_restart] { assert!(!bytes.contains(&chat.token)); }
}

// P18/P19 (S3 → S2): switching A → B in one process is not fork evidence.
// Reopening A in a different process must reuse only the group, not A's token.
#[tokio::test]
async fn session_identity_fork_groups_process_switch_neither_infers_a_parent_nor_moves_credentials() {
    let root = TempDir::new("unrelated native switch");
    let server = start(&config(&root)).await;
    let addr = server.addr();
    let data = |pid: u32, sources: Value| json!({"cwd":root.path(),"agentType":"pi","pid":pid,
        "business":true,"forkSources":sources});
    let first = ChatCredentials::register(addr, "a", data(41001, owns_root("a"))).await;
    let switch = json!({"sessionId":"b","cwd":root.path(),"agentType":"pi","pid":41001});
    let denied = first.event(addr, "session", Some(switch)).await;
    assert_eq!(denied.status, 400);
    assert_eq!(serde_json::from_str::<Value>(&denied.body).unwrap()["code"], "invalid-native-session");
    assert_eq!(first.event(addr, "unregister", None).await.status, 200);
    let unknown = json!({"kind":"register","sessionId":"b","data":data(41001, json!([{"kind":"unknown","sessionId":"b"}]))});
    rejected(&post_json_over_tcp(addr, "/api/sessions/events", &unknown.to_string()).await, "session-ungrouped");
    assert!(row_for(&history(&server).await, "b", "pi").get("chatId").is_none());
    let other = ChatCredentials::register(addr, "b", data(41001, owns_root("b"))).await;
    assert_ne!(other.chat_id, first.chat_id);
    assert_eq!(other.event(addr, "unregister", None).await.status, 200);
    let current = ChatCredentials::register(addr, "a", data(41002, json!([]))).await;
    assert_eq!(current.chat_id, first.chat_id);
    assert!(current.token != first.token);
    assert_eq!(current.event(addr, "state", Some(json!({"value":"working"}))).await.status, 200);
    assert_eq!(first.event(addr, "state", Some(json!({"value":"awaiting-input"}))).await.status, 401);
    let claim = json!({"chatId":first.chat_id}).to_string();
    assert_eq!(first.request(addr, "POST", "/api/chief/qualify", Some(&claim)).await.status, 401);
    assert_eq!(first.event(addr, "unregister", None).await.status, 401);
    let mut feed = common::sse::SseConnection::open(addr, "/api/sessions/events", &[]).await;
    let snapshot = feed.next_event("snapshot").await.json();
    assert_eq!(snapshot["sessions"].as_array().unwrap().len(), 1);
    assert_eq!(snapshot["sessions"][0]["sessionId"], "a");
    assert_eq!(snapshot["sessions"][0]["state"], "working");
    let catalog = history(&server).await;
    assert_eq!(catalog["total"], 2);
    for (id, chat) in [("a", first), ("b", other)] {
        let group = row_for(&catalog, id, "pi");
        assert_eq!(group["chatId"], chat.chat_id);
        assert_eq!(group["root"]["sessionId"], id);
        assert_eq!(group["records"].as_array().unwrap().len(), 1);
    }
}

// P04/P05: a fork passes a never-registered middle session and must prefer a
// previously assigned ancestor over conflicting evidence at that ancestor.
#[tokio::test]
async fn session_identity_fork_groups_follows_unregistered_middle_but_stops_at_known_ancestor() {
    let root = TempDir::new("history-known-ancestor");
    let config = config(&root);
    let server = start(&config).await;
    let owner = ChatCredentials::from_registration(&register(&server, "root", "omp", owns_root("root")).await);
    assert_eq!(owner.event(server.addr(), "unregister", None).await.status, 200);
    let known = ChatCredentials::from_registration(&register(&server, "known", "omp", json!([
        {"kind":"fork","sessionId":"known","parentSessionId":"root"}
    ])).await);
    assert_eq!(known.chat_id, owner.chat_id);
    assert_eq!(known.event(server.addr(), "unregister", None).await.status, 200);
    let fork = ChatCredentials::from_registration(&register(&server, "leaf", "omp", json!([
        {"kind":"fork","sessionId":"leaf","parentSessionId":"middle"},
        {"kind":"fork","sessionId":"middle","parentSessionId":"known"},
        {"kind":"fork","sessionId":"known","parentSessionId":"different-root"},
        {"kind":"root","sessionId":"different-root"}
    ])).await);
    assert_eq!(fork.chat_id, owner.chat_id);
    let catalog = history(&server).await;
    assert_eq!(catalog["total"], 1);
    let group = &catalog["sessions"][0];
    assert_eq!(group["chatId"], owner.chat_id);
    assert_eq!(group["root"], json!({"agentType":"omp","sessionId":"root"}));
    assert_eq!(group["records"].as_array().unwrap().iter().map(|r| r["sessionId"].as_str().unwrap()).collect::<Vec<_>>(), ["root", "known", "leaf"]);
}

// P05/P06: concurrent independent HTTP requests with one known root must all
// persist membership without requiring each to acquire the occupied Chat.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn session_identity_fork_groups_concurrent_forks_converge_on_one_unregistered_root() {
    let root = TempDir::new("history-root-race");
    let config = config(&root);
    let server = Arc::new(start(&config).await);
    let release = Arc::new(tokio::sync::Barrier::new(4));
    let mut tasks = Vec::new();
    for id in ["left", "right", "third"] {
        let (server, release) = (server.clone(), release.clone());
        tasks.push(tokio::spawn(async move {
            release.wait().await;
            register(&server, id, "pi", json!([
                {"kind":"fork","sessionId":id,"parentSessionId":"unregistered-root"},
                {"kind":"root","sessionId":"unregistered-root"}
            ])).await
        }));
    }
    release.wait().await;
    let mut granted = Vec::new();
    for task in tasks {
        let result = tokio::time::timeout(Duration::from_secs(2), task).await.unwrap().unwrap();
        assert_eq!(result.status, 200, "{}", result.body);
        granted.push(ChatCredentials::from_registration(&result));
    }
    assert!(granted.iter().all(|credentials| credentials.chat_id == granted[0].chat_id));
    assert_eq!(granted.iter().map(|credentials| &credentials.token).collect::<std::collections::HashSet<_>>().len(), 3);
    let mut observer = common::sse::SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
    let snapshot = observer.next_event("snapshot").await.json();
    assert_eq!(snapshot["sessions"].as_array().unwrap().len(), 3);
    drop(server);
    let restarted = start(&config).await;
    let catalog = history(&restarted).await;
    assert_eq!(catalog["total"], 1);
    let group = &catalog["sessions"][0];
    assert_eq!(group["chatId"], granted[0].chat_id);
    assert_eq!(group["root"], json!({"agentType":"pi","sessionId":"unregistered-root"}));
    let mut ids: Vec<_> = group["records"].as_array().unwrap().iter().map(|r| r["sessionId"].as_str().unwrap()).collect();
    ids.sort_unstable();
    assert_eq!(ids, ["left", "right", "third"]);
    let entered = ChatCredentials::from_registration(&register(&restarted, "unregistered-root", "pi", json!([])).await);
    assert_eq!(entered.chat_id, granted[0].chat_id, "the durable root association works without re-querying source");
}

// P18 (S3 → S2): a fork can prove the root after its own source lookup failed.
// Keeping only a Chat root pointer would leave the real root record ungrouped.
#[tokio::test]
async fn session_identity_fork_groups_a_confirmed_root_joins_its_previously_unresolved_record() {
    let root = TempDir::new("late root evidence");
    let config = config(&root);
    let server = start(&config).await;
    rejected(&register(&server, "parent", "pi", json!([])).await, "session-ungrouped");
    let before = history(&server).await;
    let original = &row_for(&before, "parent", "pi")["records"][0];
    let leaf = ChatCredentials::from_registration(&register(&server, "leaf", "pi", json!([
        {"kind":"fork","sessionId":"leaf","parentSessionId":"parent"},
        {"kind":"root","sessionId":"parent"}
    ])).await);
    drop(server);
    let server = start(&config).await;
    let after = history(&server).await;
    let group = row_for(&after, "parent", "pi");
    assert_eq!(group["chatId"], leaf.chat_id);
    assert_eq!(group["root"], json!({"agentType":"pi","sessionId":"parent"}));
    assert_eq!(group["records"][0], *original);
    assert_eq!(group["records"][1]["sessionId"], "leaf");
    assert_eq!(after["total"], 1);
}

// P07/P08: stopping alone is insufficient; every unresolved sample survives
// restart without a group and an explicit retry must upgrade the same record.
#[tokio::test]
async fn session_identity_fork_groups_bounds_unavailable_sources_then_allows_explicit_retry() {
    let root = TempDir::new("history-bounded-source");
    let config = config(&root);
    let server = start(&config).await;
    for (id, sources) in [
        ("unknown", json!([{"kind":"unknown","sessionId":"unknown"}])),
        ("unreadable", json!([
            {"kind":"fork","sessionId":"unreadable","parentSessionId":"unreadable-parent"},
            {"kind":"unknown","sessionId":"unreadable-parent","reason":"unreadable"}
        ])),
        ("query-failed", json!([{"kind":"unknown","sessionId":"query-failed","reason":"queryFailed"}])),
        ("cycle", json!([
            {"kind":"fork","sessionId":"cycle","parentSessionId":"cycle-parent"},
            {"kind":"fork","sessionId":"cycle-parent","parentSessionId":"cycle"}
        ])),
    ] {
        let reply = tokio::time::timeout(Duration::from_secs(2), register(&server, id, "omp", sources)).await.unwrap();
        rejected(&reply, "session-ungrouped");
    }
    let mut over_limit: Vec<_> = (0..64).map(|index| json!({
        "kind":"fork", "sessionId":format!("depth-{index}"), "parentSessionId":format!("depth-{}", index + 1)
    })).collect();
    over_limit.push(json!({"kind":"root","sessionId":"depth-64"}));
    let reply = tokio::time::timeout(Duration::from_secs(2), register(&server, "depth-0", "omp", json!(over_limit))).await.unwrap();
    rejected(&reply, "session-ungrouped");
    drop(server);
    let server = start(&config).await;
    let old = history(&server).await;
    assert_eq!(old["total"], 5);
    for id in ["unknown", "unreadable", "query-failed", "cycle", "depth-0"] {
        assert!(row_for(&old, id, "omp").get("chatId").is_none());
    }
    let original_time = row_for(&old, "unknown", "omp")["records"][0]["firstRecordedAt"].clone();
    let recovered = ChatCredentials::from_registration(&register(&server, "unknown", "omp", owns_root("unknown")).await);
    let new = history(&server).await;
    assert_eq!(new["total"], 5);
    let row = row_for(&new, "unknown", "omp");
    assert_eq!(row["chatId"], recovered.chat_id);
    assert_eq!(row["records"].as_array().unwrap().len(), 1);
    assert_eq!(row["records"][0]["firstRecordedAt"], original_time);
    assert_eq!(row["root"], json!({"agentType":"omp","sessionId":"unknown"}));
    let saved = common::history_snapshot(&config.data_directory);
    assert_eq!(saved["chats"].as_array().unwrap().len(), 1);
    assert_eq!(saved["sessions"].as_array().unwrap().len(), 5);
}

// Rejected write sources and status-only reports must still leave history empty.
#[tokio::test]
async fn session_identity_fork_groups_rejects_invalid_write_sources_without_collecting_history() {
    let root = TempDir::new("history-boundary");
    let config = config(&root);
    let app = herdr_bot::app_with_power_off(&config, Arc::new(NeverPowerOff));
    let server = TestServer::start_app(app.clone()).await;
    for (event, status) in [
        (json!({"sessionId":"missing-cwd", "kind":"register", "data":{}}), 400),
        (json!({"chatId":"unknown-heartbeat", "kind":"heartbeat"}), 401),
        (json!({"chatId":"unknown-state", "kind":"state", "data":{"value":"working"}}), 401),
        (json!({"chatId":"unknown-unregister", "kind":"unregister"}), 401),
    ] {
        assert_eq!(post_json_over_tcp(server.addr(), "/api/sessions/events", &event.to_string()).await.status, status);
    }
    let lan = app.layer(MockConnectInfo("192.0.2.123:45678".parse::<std::net::SocketAddr>().unwrap()));
    let rejected = lan.clone().oneshot(Request::builder().method("POST").uri("/api/sessions/events").header("content-type", "application/json").body(Body::from(r#"{"sessionId":"rejected-lan","kind":"register","data":{"cwd":"C:/fake","agentType":"omp"}}"#)).unwrap()).await.unwrap();
    assert_eq!(rejected.status(), 403);
    let rejected: Value = serde_json::from_slice(&to_bytes(rejected.into_body(), 8192).await.unwrap()).unwrap();
    assert_eq!(rejected["code"], "forbidden");
    assert_eq!(history(&server).await, json!({"sessions":[],"page":1,"pageSize":50,"total":0,"totalPages":1}));
    let accepted = ChatCredentials::from_registration(&register(&server, "accepted-local", "pi", owns_root("accepted-local")).await);
    let read = lan.oneshot(Request::builder().uri("/api/chats/history").body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(read.status(), 200);
    let read: Value = serde_json::from_slice(&to_bytes(read.into_body(), 8192).await.unwrap()).unwrap();
    assert_eq!(read["total"], 1);
    assert_eq!(read["sessions"][0]["chatId"], accepted.chat_id);
    assert_eq!(read["sessions"][0]["records"][0]["sessionId"], "accepted-local");
    assert!(!read.to_string().contains(&accepted.token));
}

// Native files are not an import trigger. Restart preserves exact history but
// neither the active registration nor shutdown intent.
#[tokio::test]
async fn session_identity_fork_groups_restores_history_but_not_registration_or_shutdown_intent() {
    use common::sse::SseConnection;
    let root = TempDir::new("history-restart");
    let native = root.path().join("old-native.jsonl");
    let sidecar = root.path().join("old-native.notes");
    std::fs::write(&native, b"old native body must remain exact\n").unwrap();
    std::fs::write(&sidecar, b"old notes").unwrap();
    let config = config(&root);
    let server = start(&config).await;
    assert_eq!(history(&server).await["total"], 0);
    let chat = ChatCredentials::register(server.addr(), "old-native-exact-id", json!({"cwd":"C:/old","agentType":"omp","sessionName":"Original","sessionFile":native})).await;
    assert_eq!(chat.event(server.addr(), "state", Some(json!({"value":"working"}))).await.status, 200);
    let monitor = post_json_over_tcp(server.addr(), "/api/shutdown/monitor", &json!({"chatId":chat.chat_id,"selected":true}).to_string()).await;
    assert_eq!(monitor.status, 200, "{}", monitor.body);
    let mut before = SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
    let snapshot: Value = before.next_event("snapshot").await.json();
    assert_eq!(snapshot["sessions"].as_array().unwrap().len(), 1);
    assert_eq!(snapshot["shutdown"]["monitoredChatIds"], json!([chat.chat_id]));
    let switched = chat.event(server.addr(), "session", Some(json!({"sessionId":"next-native-id","cwd":"C:/updated","agentType":"omp","sessionName":"Updated"}))).await;
    assert_eq!(switched.status, 400, "one token cannot move to another native session");
    let expected = history(&server).await;
    assert_eq!(expected["sessions"][0]["records"][0]["sessionName"], "Original");
    drop(before); drop(server);
    let restarted = start(&config).await;
    assert_eq!(history(&restarted).await, expected);
    let mut feed = SseConnection::open(restarted.addr(), "/api/sessions/events", &[]).await;
    let snapshot: Value = feed.next_event("snapshot").await.json();
    assert_eq!(snapshot["sessions"], json!([]));
    assert_eq!(snapshot["shutdown"]["monitoredChatIds"], json!([]));
    assert_eq!(chat.event(restarted.addr(), "heartbeat", None).await.status, 401);
    assert_eq!(snapshot["shutdown"]["phase"], "none");
    assert_eq!(std::fs::read(&native).unwrap(), b"old native body must remain exact\n");
    assert_eq!(std::fs::read(&sidecar).unwrap(), b"old notes");
}

// S5 to public history: exercise actual command output, not a hand-written
// versioned catalog. Wrong ownership or fabricated source fields fail readback.
#[tokio::test]
async fn session_identity_fork_groups_reads_offline_migration_through_history_http() {
    let root = TempDir::new("history-offline-migration");
    let config = config(&root);
    std::fs::create_dir_all(&config.data_directory).unwrap();
    let source = config.data_directory.join("session-history.json");
    std::fs::write(&source, br#"[
        {"chatId":"older-chat","firstRecordedAt":10,"memo":"keep older Chat",
         "records":[{"sessionId":"same-id","agentType":"omp","firstRecordedAt":10,"cwd":"C:/discard"},
                    {"sessionId":"same-id","agentType":"pi","firstRecordedAt":12,"cwd":"C:/pi"}]},
        {"chatId":"newer-chat","firstRecordedAt":20,"memo":"keep newer Chat","sourceTaskId":"group-only",
         "agentType":"pi","cwd":null,"sessionName":"old group title","originalWorkspaceId":"old-workspace","nameFromZone":false,
         "launchOptions":{"agent":"pi","taskType":"normal","role":"standalone","workspaceName":"old-space",
                          "trigger":{"model":"old-model","thinking":"off","prompt":"old prompt"},"input":null},
         "records":[{"sessionId":"same-id","agentType":"omp","firstRecordedAt":20,"sessionName":"winning native"}]}
    ]"#).unwrap();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/migrate-chat-identity.mjs");
    let result = std::process::Command::new("node").arg(script)
        .arg("--history").arg(&source)
        .args(["--apply", "--confirm-stopped", "--backup-directory"]).arg(root.path().join("backup"))
        .output().expect("run offline migration with Node");
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_import-chat-history"))
        .arg("--data-directory").arg(&config.data_directory)
        .current_dir(root.path()).output().expect("run offline history import");
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let server = start(&config).await;
    let catalog = history(&server).await;
    assert_eq!(catalog["total"], 2);
    let omp = row_for(&catalog, "same-id", "omp");
    assert_eq!(omp["chatId"], "newer-chat");
    assert_eq!(omp["memo"], "keep newer Chat");
    assert_eq!(omp["records"].as_array().unwrap().len(), 1);
    assert_eq!(omp["records"][0]["sessionName"], "winning native");
    let native = &omp["records"][0];
    assert_eq!(native["agentType"], "omp");
    assert!(native["cwd"].is_null());
    for group_only in ["sourceTaskId", "launchOptions", "originalWorkspaceId", "legacyMetadata"] {
        assert!(native.get(group_only).is_none(), "unexpected {group_only} in {native}");
    }
    assert!(omp.get("root").is_none());
    assert_eq!(omp["title"], "old group title");
    assert_eq!(native["displayName"], "winning native");
    assert_eq!(omp["agentType"], "omp");
    for obsolete in ["cwd", "sourceTaskId", "launchOptions", "nameFromZone", "originalWorkspaceId", "legacyMetadata"] {
        assert!(omp.get(obsolete).is_none(), "unexpected {obsolete} in {omp}");
    }
    let pi = row_for(&catalog, "same-id", "pi");
    assert_eq!(pi["chatId"], "older-chat");
    assert_eq!(pi["memo"], "keep older Chat");
    assert_eq!(pi["records"].as_array().unwrap().len(), 1);
    assert_eq!(pi["records"][0]["cwd"], "C:/pi");
    assert_eq!(pi["title"], "same-id");

    let memo = json!({"chatId":"newer-chat","memo":"new memo after migration"});
    let response = request_json_over_tcp(server.addr(), "PUT", "/api/chats/history/memo", Some(&memo.to_string())).await;
    assert_eq!(response.status, 200, "{}", response.body);
    drop(server);
    let restarted = start(&config).await;
    let catalog = history(&restarted).await;
    let saved = row_for(&catalog, "same-id", "omp");
    let mut expected = omp.clone();
    expected["memo"] = json!("new memo after migration");
    assert_eq!(saved, &expected);
    assert!(!source.exists(), "neither startup nor memo writes recreate the imported JSON");
}

#[tokio::test]
async fn session_identity_fork_groups_runtime_never_imports_or_updates_pending_json() {
    let root = TempDir::new("history-pending-import");
    let config = config(&root);
    std::fs::create_dir_all(&config.data_directory).unwrap();
    let source = config.data_directory.join("session-history.json");
    let bytes = br#"{"version":1,"chats":[{"chatId":"old","firstRecordedAt":1,"title":"Old title"}],"sessions":[]}"#;
    std::fs::write(&source, bytes).unwrap();
    let server = start(&config).await;
    assert_eq!(history(&server).await["total"], 0);
    let memo = json!({"chatId":"old","memo":"must not be written"});
    let response = request_json_over_tcp(server.addr(), "PUT", "/api/chats/history/memo", Some(&memo.to_string())).await;
    assert_eq!(response.status, 404, "{}", response.body);
    let chat = ChatCredentials::from_registration(&register(&server, "new", "pi", owns_root("new")).await);
    drop(server);
    let restarted = start(&config).await;
    let catalog = history(&restarted).await;
    assert_eq!(catalog["total"], 1);
    assert_eq!(catalog["sessions"][0]["chatId"], chat.chat_id);
    assert_eq!(std::fs::read(&source).unwrap().as_slice(), bytes);
}

#[tokio::test]
async fn session_identity_fork_groups_refreshes_only_the_selected_session_metadata() {
    let root = TempDir::new("history-root-metadata");
    let config = config(&root);
    let server = start(&config).await;
    let fork_sources = |id| json!([
        {"kind":"fork","sessionId":id,"parentSessionId":"root"},
        {"kind":"root","sessionId":"root"}
    ]);
    let facts = |title, cwd, sources| json!({
        "agentType":"omp","sessionName":title,"cwd":cwd,"forkSources":sources
    });
    let first = ChatCredentials::register(server.addr(), "first-fork",
        facts("First fork", "C:/first", fork_sources("first-fork"))).await;
    let initial = history(&server).await;
    let row = row_for(&initial, "first-fork", "omp");
    assert_eq!(row["title"], "First fork");
    assert!(row.get("cwd").is_none());
    assert_eq!(row["records"][0]["cwd"], "C:/first");
    assert_eq!(row["records"].as_array().unwrap().len(), 1);
    assert_eq!(row["records"][0]["sessionId"], "first-fork");
    assert_eq!(first.event(server.addr(), "unregister", None).await.status, 200);
    let owner = ChatCredentials::register(server.addr(), "root",
        facts("Root title", "C:/root", owns_root("root"))).await;
    assert_eq!(owner.chat_id, first.chat_id);
    assert_eq!(owner.event(server.addr(), "unregister", None).await.status, 200);
    let second = ChatCredentials::register(server.addr(), "second-fork",
        facts("Second fork", "C:/second", fork_sources("second-fork"))).await;
    assert_eq!(second.chat_id, owner.chat_id);
    let current = history(&server).await;
    let row = row_for(&current, "second-fork", "omp");
    assert_eq!(row["title"], "Second fork");
    assert!(row.get("cwd").is_none());
    assert_eq!(row["records"][1]["cwd"], "C:/root");
    assert_eq!(row["records"][2]["cwd"], "C:/second");
    let fork = &row["records"][2];
    assert_eq!(fork["sessionName"], "Second fork");
    assert_eq!(second.event(server.addr(), "unregister", None).await.status, 200);
    let refreshed = ChatCredentials::register(server.addr(), "root",
        facts("Root renamed", "C:/renamed", owns_root("root"))).await;
    assert_eq!(refreshed.chat_id, owner.chat_id);
    drop(server);
    let restarted = start(&config).await;
    let durable = history(&restarted).await;
    let row = row_for(&durable, "root", "omp");
    assert_eq!(row["title"], "Second fork");
    assert_eq!(row["records"][1]["displayName"], "Root renamed");
    assert!(row.get("cwd").is_none());
    assert_eq!(row["records"][0]["cwd"], "C:/first");
    assert_eq!(row["records"][1]["cwd"], "C:/renamed");
    assert!(row.get("originalWorkspaceId").is_none());
    assert_eq!(row["records"][2], *fork);
}
