use crate::common::{self, HerdrFixture, TempDir, TestServer};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};

pub fn config(root: &TempDir, herdr: &HerdrFixture) -> herdr_bot::Config {
    let mut config = common::config(Path::new("unused.bat"), root.path());
    config.agent_host = crate::common::tui(herdr.executable());
    config.tasks.storage_file = root.path().join("tasks.json");
    config.zones.registry_file = root.path().join("zones.json");
    config.sessions.history_file = root.path().join("history.json");
    config
}

pub async fn post(server: &TestServer, path: &str, value: Value) -> common::HttpResponse {
    common::request_json_over_tcp(server.addr(), "POST", path, Some(&value.to_string())).await
}

pub async fn start(config: &herdr_bot::Config, root: &TempDir) -> TestServer {
    let server = TestServer::start(config).await;
    let zone = post(&server, "/api/zones", json!({"id":"owned", "path":root.path()})).await;
    assert_eq!(zone.status, 200, "{}", zone.body);
    server
}

pub async fn save_task(server: &TestServer, suite: &str, name: &str) -> Value {
    let reply = post(server, "/api/tasks", json!({"name":name, "chatName":"{task.name}",
        "agent":"omp", "taskType":"normal", "model":"default", "thinking":"default", "skill":null,
        "prompt":"unchanged", "suite":suite})).await;
    assert_eq!(reply.status, 200, "{}", reply.body);
    let reply: Value = serde_json::from_str(&reply.body).unwrap();
    reply["tasks"].as_array().unwrap().iter().find(|task| task["name"] == name).unwrap()["id"].clone()
}

pub async fn launch_body(server: &TestServer, id: &Value) -> Value {
    let preview = post(server, "/api/chats/preview", json!({"zone":"owned", "taskId":id})).await;
    assert_eq!(preview.status, 200, "{}", preview.body);
    let preview: Value = serde_json::from_str(&preview.body).unwrap();
    json!({"zone":"owned", "taskId":id, "chatNo":preview["chatNo"], "input":"observe publication"})
}

pub async fn accept(server: &TestServer, body: Value) -> String {
    let reply = post(server, "/api/chats", body).await;
    assert_eq!(reply.status, 202, "{}", reply.body);
    let accepted: Value = serde_json::from_str(&reply.body).unwrap();
    accepted["id"].as_str().unwrap().to_owned()
}

pub async fn wait_finished(server: &TestServer, id: &str) {
    let path = format!("/api/chats/{id}");
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let reply = common::get_over_tcp(server.addr(), &path).await;
            assert_eq!(reply.status, 200, "{}", reply.body);
            let state: Value = serde_json::from_str(&reply.body).unwrap();
            if state["stage"] == "succeeded" { return; }
            assert_ne!(state["stage"], "failed", "{state}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.expect("owned Herdr commands must exit and public launch must finish");
}

pub async fn launch(server: &TestServer, herdr: &HerdrFixture, body: Value) -> Value {
    let id = accept(server, body).await;
    wait_finished(server, &id).await;
    herdr.calls().into_iter().rev().find(|call| call["kind"] == "agent_start").unwrap()
}
