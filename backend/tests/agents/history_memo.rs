//! Public browser HTTP boundary; persisted Agent records and controlled Herdr inventory.
#[path = "../common/mod.rs"]
mod common;
use axum::{body::{Body, to_bytes}, extract::connect_info::MockConnectInfo, http::Request};
use common::{HerdrFixture, TempDir, TestServer, get_over_tcp, request_json_over_tcp};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};
use tower::ServiceExt;
struct NeverPowerOff;
impl pi_argonauts::PowerOff for NeverPowerOff {
    fn power_off(&self) -> Result<(), pi_argonauts::PowerOffFailure> { panic!("memo never powers off") }
}
fn config(root: &TempDir, herdr: &HerdrFixture) -> pi_argonauts::Config {
    let mut config = common::config(Path::new("unused.bat"), root.path());
    config.agent_host = crate::common::tui(herdr.executable());
    common::seed_history(&config.data_directory, json!({"version":1,
        "agents":[{"agentId":"agent-one","firstRecordedAt":1}, {"agentId":"agent-two","firstRecordedAt":2}],
        "sessions":[
            {"agentId":"agent-one","sessionId":"native-one","harness":"pi","cwd":root.path(),"firstRecordedAt":1},
            {"agentId":"agent-two","sessionId":"native-two","harness":"pi","cwd":root.path(),"firstRecordedAt":2}
        ]
    }));
    config
}
async fn read(server: &TestServer) -> Value {
    let response = get_over_tcp(server.addr(), "/api/agents/history").await;
    assert_eq!(response.status, 200, "{}", response.body);
    serde_json::from_str(&response.body).unwrap()
}
async fn save(server: &TestServer, id: &str, memo: &str) -> common::HttpResponse {
    request_json_over_tcp(server.addr(), "PUT", "/api/agents/history/memo",
        Some(&json!({"agentId":id,"memo":memo}).to_string())).await
}
#[tokio::test]
async fn session_identity_fork_groups_memo_is_shared_without_changing_native_membership() {
    let root = TempDir::new("memo grouped native sessions LAN");
    let herdr = HerdrFixture::new("memo grouped native sessions LAN");
    let config = config(&root, &herdr);
    let mut persisted = common::history_snapshot(&config.data_directory);
    persisted["sessions"].as_array_mut().unwrap().push(json!({
        "agentId":"agent-one", "sessionId":"native-fork", "harness":"pi", "firstRecordedAt":3,
        "sessionName":"Fork with its own title",
    }));
    common::seed_history(&config.data_directory, persisted);
    let app = pi_argonauts::app_with_power_off(&config, Arc::new(NeverPowerOff));
    let server = TestServer::start_app(app.clone()).await;
    let before = read(&server).await;
    assert!(before["sessions"].as_array().unwrap().iter().all(|row| row.get("memo").is_none()));
    let lan = app.layer(MockConnectInfo("192.0.2.123:45678".parse::<std::net::SocketAddr>().unwrap()));
    let text = "  第一行\nsecond line\r\n  ";
    let response = lan.oneshot(Request::builder().method("PUT").uri("/api/agents/history/memo")
        .header("content-type", "application/json")
        .body(Body::from(json!({"agentId":"agent-one","memo":text}).to_string())).unwrap()).await.unwrap();
    assert_eq!(response.status(), 200);
    let result: Value = serde_json::from_slice(&to_bytes(response.into_body(), 8192).await.unwrap()).unwrap();
    assert_eq!(result, json!({"agentId":"agent-one","memo":text}));
    drop(server);
    let restarted = TestServer::start_app(pi_argonauts::app_with_power_off(&config, Arc::new(NeverPowerOff))).await;
    fn group_mut<'a>(history: &'a mut Value, id: &str) -> &'a mut Value {
        history["sessions"].as_array_mut().unwrap().iter_mut().find(|group| group["agentId"] == id).unwrap()
    }
    let mut expected = before;
    let selected = group_mut(&mut expected, "agent-one");
    assert_eq!(selected["records"].as_array().unwrap().len(), 2);
    selected["memo"] = json!(text);
    assert_eq!(read(&restarted).await, expected);
    assert_eq!(save(&restarted, "agent-one", "").await.status, 200);
    group_mut(&mut expected, "agent-one")["memo"] = json!("");
    assert_eq!(read(&restarted).await, expected);
}
#[tokio::test]
async fn missing_identity_and_failed_writes_preserve_existing_history() {
    let root = TempDir::new("memo persistence failure");
    let herdr = HerdrFixture::new("memo persistence failure");
    let config = config(&root, &herdr);
    let server = TestServer::start_app(pi_argonauts::app_with_power_off(&config, Arc::new(NeverPowerOff))).await;
    assert_eq!(save(&server, "agent-one", "saved").await.status, 200);
    let before = read(&server).await;
    let missing = save(&server, "native-one", "must not create").await;
    assert_eq!(missing.status, 404);
    assert_eq!(serde_json::from_str::<Value>(&missing.body).unwrap()["code"], "unknown-agent");
    assert_eq!(read(&server).await, before);
    let blocked = common::HistoryWriteBlock::new(&config.data_directory);
    let failed = save(&server, "agent-one", "unsaved draft\nretained by client").await;
    assert_eq!(failed.status, 500);
    assert_eq!(serde_json::from_str::<Value>(&failed.body).unwrap()["code"], "history-save-failed");
    assert_eq!(read(&server).await, before);
    drop(blocked);
    assert_eq!(save(&server, "agent-one", "retry").await.status, 200);
    let saved = common::history_snapshot(&config.data_directory);
    let db = rusqlite::Connection::open(config.data_directory.join("pi-argonauts.db")).unwrap();
    db.execute_batch("ALTER TABLE agents RENAME TO unavailable_agents").unwrap();
    assert_eq!(save(&server, "agent-one", "must not replace").await.status, 500);
    db.execute_batch("ALTER TABLE unavailable_agents RENAME TO agents").unwrap();
    assert_eq!(common::history_snapshot(&config.data_directory), saved);
}
#[tokio::test]
async fn history_never_queries_display_labels() {
    let root = TempDir::new("history inventory labels");
    let herdr = HerdrFixture::new("history inventory labels");
    let config = config(&root, &herdr);
    let server = TestServer::start_app(pi_argonauts::app_with_power_off(&config, Arc::new(NeverPowerOff))).await;
    assert_eq!(save(&server, "agent-one", "note").await.status, 200);
    herdr.set_workspaces(json!([{"workspace_id":"w-target","label":"Renamed workspace"}]));
    let first = read(&server).await;
    assert!(first["sessions"][0]["records"][0].get("originalWorkspaceName").is_none());
    assert_eq!(herdr.calls().iter().filter(|call| call["kind"] == "workspace_list").count(), 0);
    herdr.set_behavior(json!({"fail_workspace_list":true}));
    let degraded = read(&server).await;
    assert!(degraded["sessions"][1]["records"][0].get("originalWorkspaceName").is_none());
    assert_eq!(degraded["sessions"][1]["memo"], "note");
    herdr.set_behavior(json!({}));
    herdr.set_workspaces(json!([]));
    assert_eq!(read(&server).await, degraded);
    common::seed_history(&config.data_directory, json!({"version":1,"agents":[],"sessions":[]}));
    let count = herdr.calls().len();
    assert_eq!(read(&server).await["total"], 0);
    assert_eq!(herdr.calls().len(), count, "empty pages never query Herdr");
}
