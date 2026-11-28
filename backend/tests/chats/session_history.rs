//! Approved S2 seam: delivered router over HTTP; expected records are independent literals.
#[path = "../common/mod.rs"]
mod common;
use std::{path::Path, sync::Arc};
use common::{TestServer, TempDir, get_over_tcp, post_json_over_tcp};
use herdr_bot::{PowerOff, PowerOffFailure};
use serde_json::{Value, json};
use axum::{body::{Body, to_bytes}, extract::connect_info::MockConnectInfo, http::Request};
use tower::ServiceExt;
struct NeverPowerOff;
impl PowerOff for NeverPowerOff {
    fn power_off(&self) -> Result<(), PowerOffFailure> { panic!("history never powers off") }
}

// P03: an accepted register must be independently readable as history. A plausible
// violation is updating only the transient registration; GET distinguishes that.
#[tokio::test]
async fn accepted_register_is_readable_as_history_without_optional_metadata() {
    let root = TempDir::new("history-register");
    let mut config = common::config(Path::new("unused.bat"), root.path());
    config.sessions.history_file = root.path().join("history.json");
    let server = TestServer::start_app(herdr_bot::app_with_power_off(&config, Arc::new(NeverPowerOff))).await;
    let chat = common::ChatCredentials::register(server.addr(), "native-full-id-001", json!({"cwd":"C:/known/project","agentType":"omp"})).await;
    let response = get_over_tcp(server.addr(), "/api/chats/history").await;
    assert_eq!(response.status, 200, "{}", response.body);
    assert!(!response.body.contains(&chat.token));
    let body: Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(body["sessions"].as_array().unwrap().len(), 1);
    let entry = &body["sessions"][0];
    let time = entry["firstRecordedAt"].as_u64().unwrap();
    assert!(time > 0);
    assert_eq!(*entry, json!({"chatId":chat.chat_id,"cwd":"C:/known/project","agentType":"omp",
        "sessionName":null,"firstRecordedAt":time,"records":[{"sessionId":"native-full-id-001",
            "cwd":"C:/known/project","agentType":"omp","sessionName":null,"firstRecordedAt":time}]}));
}

#[tokio::test]
async fn native_transitions_keep_the_token_and_collect_distinct_agent_and_native_pairs() {
    use common::sse::SseConnection;
    let root = TempDir::new("history-merge");
    let mut config = common::config(Path::new("unused.bat"), root.path());
    config.sessions.history_file = root.path().join("history.json");
    let server = TestServer::start_app(herdr_bot::app_with_power_off(&config, Arc::new(NeverPowerOff))).await;
    let one = common::ChatCredentials::register(server.addr(), "native-shared-prefix-001", json!({"cwd":"C:/initial","agentType":"omp","sessionName":"Original"})).await;
    let two = common::ChatCredentials::register(server.addr(), "native-shared-prefix-001", json!({"cwd":"C:/independent","agentType":"omp"})).await;
    assert_ne!(one.chat_id, two.chat_id);
    let url = format!("/api/chats/history?chatId={}", one.chat_id);
    let found = get_over_tcp(server.addr(), &url).await;
    assert_eq!(found.status, 200, "{}", found.body);
    let before: Value = serde_json::from_str(&found.body).unwrap();
    assert_eq!(before["total"], 1);
    assert_eq!(before["sessions"][0]["chatId"], one.chat_id);
    for (id, agent, cwd, name) in [
        ("native-shared-prefix-002", "omp", "C:/fork", "Fork"),
        ("native-shared-prefix-002", "omp", "C:/updated", "Fork updated"),
        ("native-shared-prefix-001", "pi", "C:/same-id-on-pi", "Pi session"),
        ("native-shared-prefix-001", "omp", "C:/initial", "Original"),
    ] {
        let changed = one.event(server.addr(), "session", Some(json!({"sessionId":id,"agentType":agent,"cwd":cwd,"sessionName":name}))).await;
        assert_eq!(changed.status, 200, "{}", changed.body);
    }
    assert_eq!(one.event(server.addr(), "heartbeat", None).await.status, 200);
    let invalid = one.event(server.addr(), "session", Some(json!({"sessionId":"invalid","agentType":"omp","cwd":" "}))).await;
    assert_eq!(invalid.status, 400);
    let mut observe = SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
    let snapshot = observe.next_event("snapshot").await.json();
    let current = snapshot["sessions"].as_array().unwrap().iter().find(|r| r["chatId"] == one.chat_id).unwrap();
    assert_eq!(current["sessionId"], "native-shared-prefix-001");
    assert_eq!(current["agentType"], "omp");
    assert_eq!(current["online"], true);
    let body: Value = serde_json::from_str(&get_over_tcp(server.addr(), "/api/chats/history").await.body).unwrap();
    let chats = body["sessions"].as_array().unwrap();
    assert_eq!(chats.len(), 2);
    let one = chats.iter().find(|r| r["chatId"] == one.chat_id).unwrap();
    let two = chats.iter().find(|r| r["chatId"] == two.chat_id).unwrap();
    assert_eq!(one["cwd"], "C:/initial");
    assert_eq!(one["firstRecordedAt"], before["sessions"][0]["firstRecordedAt"]);
    let records = one["records"].as_array().unwrap();
    assert_eq!(records.len(), 3);
    for (session, agent, cwd) in [("native-shared-prefix-001","omp","C:/initial"), ("native-shared-prefix-002","omp","C:/updated"), ("native-shared-prefix-001","pi","C:/same-id-on-pi")] {
        let record = records.iter().find(|r| r["sessionId"] == session && r["agentType"] == agent).unwrap();
        assert_eq!(record["cwd"], cwd);
    }
    assert_eq!(records[0]["firstRecordedAt"], before["sessions"][0]["records"][0]["firstRecordedAt"]);
    assert_eq!(two["records"].as_array().unwrap().len(), 1);
    assert_eq!(two["records"][0]["sessionId"], "native-shared-prefix-001");
    assert_eq!(two["records"][0]["cwd"], "C:/independent");
}

// P03/P27: protocol and source refusal must leave the exact history set unchanged.
// Only the socket address is substituted; request parsing and source policy stay real.
#[tokio::test]
async fn rejected_sources_missing_required_fields_and_non_register_events_never_collect() {
    let root = TempDir::new("history-boundary");
    let mut config = common::config(Path::new("unused.bat"), root.path());
    config.sessions.history_file = root.path().join("history.json");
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
    let before = get_over_tcp(server.addr(), "/api/chats/history").await;
    assert_eq!(serde_json::from_str::<Value>(&before.body).unwrap(), json!({"sessions":[],"page":1,"pageSize":50,"total":0,"totalPages":1}));
    let accepted = common::ChatCredentials::register(server.addr(), "accepted-local", json!({"cwd":"C:/known","agentType":"pi"})).await;
    let read = lan.oneshot(Request::builder().uri("/api/chats/history").body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(read.status(), 200);
    let read: Value = serde_json::from_slice(&to_bytes(read.into_body(), 8192).await.unwrap()).unwrap();
    assert_eq!(read["sessions"].as_array().unwrap().len(), 1);
    assert_eq!(read["sessions"][0]["chatId"], accepted.chat_id);
    assert_eq!(read["sessions"][0]["records"][0]["sessionId"], "accepted-local");
    assert!(!read.to_string().contains(&accepted.token));
}

// P25/P26: native files on disk are not an import trigger. Accepted explicit
// registration collects the old ID; restart preserves history, never transient intent.
#[tokio::test]
async fn explicit_register_survives_restart_without_restoring_current_or_shutdown_intent() {
    use common::sse::SseConnection;
    let root = TempDir::new("history-restart");
    let native = root.path().join("old-native.jsonl");
    let sidecar = root.path().join("old-native.notes");
    std::fs::write(&native, b"old native body must remain exact\n").unwrap();
    std::fs::write(&sidecar, b"old notes").unwrap();
    let mut config = common::config(Path::new("unused.bat"), root.path());
    config.sessions.history_file = root.path().join("history.json");
    let server = TestServer::start_app(herdr_bot::app_with_power_off(&config, Arc::new(NeverPowerOff))).await;
    let empty = get_over_tcp(server.addr(), "/api/chats/history").await;
    assert_eq!(serde_json::from_str::<Value>(&empty.body).unwrap(), json!({"sessions":[],"page":1,"pageSize":50,"total":0,"totalPages":1}));
    let chat = common::ChatCredentials::register(server.addr(), "old-native-exact-id", json!({"cwd":"C:/old","agentType":"omp","sessionName":"Original","sessionFile":native})).await;
    assert_eq!(chat.event(server.addr(), "state", Some(json!({"value":"working"}))).await.status, 200);
    let monitor = post_json_over_tcp(server.addr(), "/api/shutdown/monitor", &json!({"chatId":chat.chat_id,"selected":true}).to_string()).await;
    assert_eq!(monitor.status, 200, "{}", monitor.body);
    let mut before = SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
    let snapshot: Value = before.next_event("snapshot").await.json();
    assert_eq!(snapshot["sessions"].as_array().unwrap().len(), 1);
    assert_eq!(snapshot["shutdown"]["monitoredChatIds"], json!([chat.chat_id]));
    assert_eq!(chat.event(server.addr(), "session", Some(json!({"sessionId":"next-native-id","cwd":"C:/updated","agentType":"omp","sessionName":"Updated"}))).await.status, 200);
    let mut updated = SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
    let snapshot: Value = updated.next_event("snapshot").await.json();
    assert!(snapshot["sessions"][0]["state"].is_null(), "a new native session needs its own state report");
    assert_eq!(snapshot["sessions"][0]["sessionId"], "next-native-id");
    assert_eq!(snapshot["shutdown"]["monitoredChatIds"], json!([chat.chat_id]));
    let expected: Value = serde_json::from_str(&get_over_tcp(server.addr(), "/api/chats/history").await.body).unwrap();
    assert_eq!(expected["sessions"][0]["sessionName"], "Updated");
    assert_eq!(common::post_over_tcp(server.addr(), "/api/shutdown/start").await.status, 200);
    drop(before); drop(updated); drop(server);
    let restarted = TestServer::start_app(herdr_bot::app_with_power_off(&config, Arc::new(NeverPowerOff))).await;
    let actual: Value = serde_json::from_str(&get_over_tcp(restarted.addr(), "/api/chats/history").await.body).unwrap();
    assert_eq!(actual, expected);
    let mut feed = SseConnection::open(restarted.addr(), "/api/sessions/events", &[]).await;
    let snapshot: Value = feed.next_event("snapshot").await.json();
    assert_eq!(snapshot["sessions"], json!([]));
    assert_eq!(snapshot["shutdown"]["monitoredChatIds"], json!([]));
    assert_eq!(chat.event(restarted.addr(), "heartbeat", None).await.status, 401);
    assert_eq!(snapshot["shutdown"]["phase"], "none");
    assert_eq!(std::fs::read(&native).unwrap(), b"old native body must remain exact\n");
    assert_eq!(std::fs::read(&sidecar).unwrap(), b"old notes");
}
