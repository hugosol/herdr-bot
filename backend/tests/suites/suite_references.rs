//! S2 Task/Suite reference contracts. All expectations are independent literals.
#[path = "../common/mod.rs"]
mod common;
use common::{TempDir, TestServer, get_over_tcp, request_json_over_tcp};
use serde_json::{Value, json};
use std::fs;

fn config(root: &TempDir) -> herdr_bot::Config {
    let mut config = common::config(std::path::Path::new("unused.bat"), root.path());
    config.tasks.storage_file = root.path().join("tasks.json");
    config.zones.registry_file = root.path().join("zones.json");
    config.sessions.history_file = root.path().join("history.json");
    let shared = common::write_suite(&config.suites.directory, "shared-omp", json!({"name":"Shared tools","harness":"omp"}));
    fs::write(shared.join("mcp.json"), r#"{"mcpServers":{"search":{"command":"controlled-search"}}}"#).unwrap();
    common::write_suite(&config.suites.directory, "pi-only-pi", json!({"name":"Pi tools","harness":"pi","codemode":"on"}));
    config
}
fn task(name: &str, suite: Value) -> Value {
    json!({"name":name,"chatName":"{task.name}","agent":"omp","taskType":"normal","model":"default","thinking":"default","skill":null,"prompt":"Keep my trigger","suite":suite})
}
async fn send(server: &TestServer, method: &str, path: &str, body: &Value) -> common::HttpResponse {
    request_json_over_tcp(server.addr(), method, path, Some(&body.to_string())).await
}
fn body(response: &common::HttpResponse) -> Value { serde_json::from_str(&response.body).unwrap() }

// P1/P2/P17: the approved S2 seam is Task POST/PUT/GET. A plausible violation
// accepts an array or silently substitutes an incompatible/missing selection.
// Distinct IDs must round-trip the same literal package reference unchanged.
#[tokio::test]
async fn task_accepts_one_compatible_suite_or_none_and_shares_stable_references() {
    let root = TempDir::new("suite task selection");
    let config = config(&root);
    let server = TestServer::start(&config).await;
    let first = send(&server, "POST", "/api/tasks", &task("First", json!("shared-omp"))).await;
    assert_eq!(first.status, 200, "{}", first.body);
    let id1 = body(&first)["tasks"][0]["id"].as_str().unwrap().to_owned();
    let second = send(&server, "POST", "/api/tasks", &task("Second", json!("shared-omp"))).await;
    assert_eq!(second.status, 200, "{}", second.body);
    let id2 = body(&second)["tasks"][1]["id"].as_str().unwrap().to_owned();
    assert_ne!(id1, id2);
    for id in [&id1, &id2] {
        let read = get_over_tcp(server.addr(), &format!("/api/tasks/{id}")).await;
        assert_eq!(read.status, 200, "{}", read.body);
        assert_eq!(body(&read)["task"]["suite"], "shared-omp");
        assert_eq!(body(&read)["task"]["prompt"], "Keep my trigger");
    }
    let before = body(&get_over_tcp(server.addr(), "/api/tasks").await)["tasks"].clone();
    for invalid in [json!(["shared-omp", "pi-only-pi"]), json!("pi-only-pi"), json!("missing"), json!("")] {
        for (method, path) in [("POST", "/api/tasks".to_owned()), ("PUT", format!("/api/tasks/{id1}"))] {
            let rejected = send(&server, method, &path, &task("Invalid", invalid.clone())).await;
            assert_eq!(rejected.status, 400, "{}", rejected.body);
            assert_eq!(body(&get_over_tcp(server.addr(), "/api/tasks").await)["tasks"], before);
        }
    }
    let path = format!("/api/tasks/{id1}");
    let mut switched = task("First", json!("shared-omp"));
    switched["agent"] = json!("pi");
    let rejected = send(&server, "PUT", &path, &switched).await;
    assert_eq!(rejected.status, 400, "{}", rejected.body);
    assert_eq!(body(&rejected)["code"], "task-suite-invalid");
    assert_eq!(body(&get_over_tcp(server.addr(), "/api/tasks").await)["tasks"], before);

    switched["suite"] = json!("pi-only-pi");
    let saved = send(&server, "PUT", &path, &switched).await;
    assert_eq!(saved.status, 200, "{}", saved.body);
    let read = body(&get_over_tcp(server.addr(), &path).await);
    assert_eq!(read["task"]["agent"], "pi");
    assert_eq!(read["task"]["suite"], "pi-only-pi");

    switched["suite"] = Value::Null;
    let none = send(&server, "PUT", &path, &switched).await;
    assert_eq!(none.status, 200, "{}", none.body);
    assert_eq!(body(&get_over_tcp(server.addr(), &path).await)["task"]["suite"], Value::Null);
}

// P1/P46: re-reading at save and launch must catch an external Suite deletion
// or Task host change after preview. A save-only validator would accept launch.
#[tokio::test]
async fn deleted_or_incompatible_suite_after_preview_never_starts_an_empty_environment() {
    for external_task_change in [false, true] {
        let root = TempDir::new("changed suite before launch");
        let mut config = config(&root);
        let herdr = common::HerdrFixture::new("changed suite Herdr");
        config.herdr.executable = herdr.executable().to_path_buf();
        let server = TestServer::start(&config).await;
        let mut input = task("Stable source", json!("shared-omp"));
        let saved = send(&server, "POST", "/api/tasks", &input).await;
        assert_eq!(saved.status, 200, "{}", saved.body);
        let mut persisted = body(&saved)["tasks"][0].clone();
        let id = persisted["id"].as_str().unwrap().to_owned();
        let registered = send(&server, "POST", "/api/zones", &json!({"id":"zone", "path":root.path()})).await;
        assert_eq!(registered.status, 200, "{}", registered.body);
        let preview = send(&server, "POST", "/api/chats/preview", &json!({"zone":"zone", "taskId":id})).await;
        assert_eq!(preview.status, 200, "{}", preview.body);
        if external_task_change {
            // Keep the incompatible ID in the valid Task shape; only the
            // Task/Suite relationship is invalid, not either wire schema.
            input["agent"] = json!("pi");
            persisted["agent"] = json!("pi");
            fs::write(&config.tasks.storage_file, json!({"tasks":[persisted]}).to_string()).unwrap();
        } else {
            fs::remove_file(config.suites.directory.join("shared-omp/suite.json")).unwrap();
        }
        let rejected = send(&server, "PUT", &format!("/api/tasks/{id}"), &input).await;
        assert_eq!(rejected.status, 400, "{}", rejected.body);
        let launch = send(&server, "POST", "/api/chats", &json!({"zone":"zone", "taskId":id, "chatNo":body(&preview)["chatNo"], "input":"must not start"})).await;
        assert_eq!(launch.status, 400, "{}", launch.body);
        assert_eq!(body(&launch)["code"], "task-suite-invalid");
        assert!(launch.body.contains("shared-omp"));
        assert_eq!(body(&get_over_tcp(server.addr(), &format!("/api/tasks/{id}")).await)["task"], persisted);
        assert!(herdr.calls().is_empty());
    }
}

// P33: a direct deletion must list every referencing stable Task and leave
// both the Suite and references readable, including an externally edited Task.
#[tokio::test]
async fn referenced_suite_deletion_lists_tasks_and_preserves_references() {
    let root = TempDir::new("referenced suite deletion");
    let config = config(&root);
    let server = TestServer::start(&config).await;
    for name in ["First reference", "Second reference"] {
        let saved = send(&server, "POST", "/api/tasks", &task(name, json!("shared-omp"))).await;
        assert_eq!(saved.status, 200, "{}", saved.body);
    }
    let before = body(&get_over_tcp(server.addr(), "/api/tasks").await)["tasks"].clone();
    let suite_before = body(&get_over_tcp(server.addr(), "/api/suites/shared-omp").await);
    let rejected = request_json_over_tcp(server.addr(), "DELETE", "/api/suites/shared-omp", None).await;
    assert_eq!(rejected.status, 409, "{}", rejected.body);
    assert_eq!(body(&rejected)["code"], "suite-in-use");
    for entry in before.as_array().unwrap() {
        assert!(rejected.body.contains(entry["id"].as_str().unwrap()), "{}", rejected.body);
        assert!(rejected.body.contains(entry["name"].as_str().unwrap()), "{}", rejected.body);
        assert_eq!(body(&get_over_tcp(server.addr(), &format!("/api/tasks/{}", entry["id"].as_str().unwrap())).await)["task"], *entry);
    }
    assert_eq!(body(&get_over_tcp(server.addr(), "/api/suites/shared-omp").await), suite_before);
    for entry in before.as_array().unwrap() {
        let response = request_json_over_tcp(server.addr(), "DELETE", &format!("/api/tasks/{}", entry["id"].as_str().unwrap()), None).await;
        assert_eq!(response.status, 200, "{}", response.body);
    }
    let mut external = before[0].clone();
    external["name"] = json!("External reference");
    fs::write(&config.tasks.storage_file, json!({"tasks":[external]}).to_string()).unwrap();
    let external_rejected = request_json_over_tcp(server.addr(), "DELETE", "/api/suites/shared-omp", None).await;
    assert_eq!(external_rejected.status, 409, "{}", external_rejected.body);
    assert!(external_rejected.body.contains("External reference"));
    assert_eq!(body(&get_over_tcp(server.addr(), "/api/tasks").await)["tasks"], json!([external]));
}

// P45: both requests have connected and sent all but their last byte before
// the barrier releases them. No sleeps, private hooks or test-only API.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_delete_and_new_reference_cannot_leave_a_dangling_task() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    async fn gated_request(addr: std::net::SocketAddr, method: &str, path: &str, payload: &str, gate: &tokio::sync::Barrier) -> u16 {
        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        let request = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{payload}", payload.len());
        let split = request.len() - 1;
        stream.write_all(&request.as_bytes()[..split]).await.unwrap();
        stream.flush().await.unwrap();
        gate.wait().await;
        stream.write_all(&request.as_bytes()[split..]).await.unwrap();
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).await.unwrap();
        String::from_utf8(raw).unwrap().split_whitespace().nth(1).unwrap().parse().unwrap()
    }
    let root = TempDir::new("concurrent suite reference");
    let config = config(&root);
    let server = TestServer::start(&config).await;
    for round in 0..24 {
        let suite = json!({"id":format!("race-{round}-omp"), "files":{"suite.json":{
            "text":r#"{"name":"Race tools","harness":"omp"}"#, "hash":null
        }}});
        let created = send(&server, "POST", "/api/suites", &suite).await;
        assert_eq!(created.status, 200, "{}", created.body);
        let payload = task("Concurrent reference", suite["id"].clone()).to_string();
        let (method, task_path) = if round % 2 == 0 {
            ("POST", "/api/tasks".to_owned())
        } else {
            let unselected = send(&server, "POST", "/api/tasks", &task("No Suite yet", Value::Null)).await;
            assert_eq!(unselected.status, 200, "{}", unselected.body);
            let list = body(&unselected);
            let id = list["tasks"].as_array().unwrap().last().unwrap()["id"].as_str().unwrap();
            ("PUT", format!("/api/tasks/{id}"))
        };
        let path = format!("/api/suites/race-{round}-omp");
        let gate = tokio::sync::Barrier::new(2);
        let (save, delete) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            tokio::join!(gated_request(server.addr(), method, &task_path, &payload, &gate), gated_request(server.addr(), "DELETE", &path, "", &gate))
        }).await.expect("overlapping requests complete without deadlock");
        assert!((save == 200 && delete == 409) || (save == 400 && delete == 200), "save={save}, delete={delete}");
        let read = body(&get_over_tcp(server.addr(), "/api/tasks").await)["tasks"].clone();
        let persisted_tasks: Value = match fs::read(&config.tasks.storage_file) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => json!({"tasks":[]}),
            Err(error) => panic!("{error}"),
        };
        assert_eq!(persisted_tasks["tasks"], read);
        for task in read.as_array().unwrap().iter().filter(|task| !task["suite"].is_null()) {
            let suite = task["suite"].as_str().unwrap();
            assert!(config.suites.directory.join(suite).join("suite.json").is_file(), "dangling reference: {task}");
        }
        let suite_read = get_over_tcp(server.addr(), &path).await;
        assert_eq!(suite_read.status, if save == 200 { 200 } else { 404 });
    }
}

#[tokio::test]
async fn malformed_native_config_preserves_saved_task_but_blocks_save_and_launch() {
    let root = TempDir::new("missing suite MCP");
    let mut config = config(&root);
    let herdr = common::HerdrFixture::new("missing suite MCP Herdr");
    config.herdr.executable = herdr.executable().to_path_buf();
    let server = TestServer::start(&config).await;
    let saved = send(&server, "POST", "/api/tasks", &task("MCP source", json!("shared-omp"))).await;
    assert_eq!(saved.status, 200, "{}", saved.body);
    let id = body(&saved)["tasks"][0]["id"].as_str().unwrap().to_owned();
    let registered = send(&server, "POST", "/api/zones", &json!({"id":"zone", "path":root.path()})).await;
    assert_eq!(registered.status, 200, "{}", registered.body);
    let preview = send(&server, "POST", "/api/chats/preview", &json!({"zone":"zone", "taskId":id})).await;
    assert_eq!(preview.status, 200, "{}", preview.body);
    let bytes = fs::read(&config.tasks.storage_file).unwrap();
    let package = config.suites.directory.join("shared-omp");
    let definition = fs::read(package.join("suite.json")).unwrap();
    fs::write(package.join("mcp.json"), "{broken").unwrap();
    let read = get_over_tcp(server.addr(), &format!("/api/tasks/{id}")).await;
    assert_eq!(read.status, 200, "{}", read.body);
    assert_eq!(body(&read)["task"]["suite"], "shared-omp");
    let rejected = send(&server, "PUT", &format!("/api/tasks/{id}"), &task("MCP source", json!("shared-omp"))).await;
    assert_eq!(rejected.status, 400, "{}", rejected.body);
    assert!(rejected.body.contains("mcp.json"), "{}", rejected.body);
    let launch = send(&server, "POST", "/api/chats", &json!({"zone":"zone", "taskId":id, "chatNo":body(&preview)["chatNo"], "input":"must not start"})).await;
    assert_eq!(launch.status, 400, "{}", launch.body);
    assert_eq!(body(&launch)["code"], "task-suite-invalid");
    assert!(launch.body.contains("mcp.json"), "{}", launch.body);
    assert!(herdr.calls().is_empty(), "invalid reference must not reach Herdr");
    assert_eq!(fs::read(&config.tasks.storage_file).unwrap(), bytes);
    assert_eq!(fs::read(package.join("suite.json")).unwrap(), definition);
    assert_eq!(fs::read_to_string(package.join("mcp.json")).unwrap(), "{broken");
    let delete = request_json_over_tcp(server.addr(), "DELETE", "/api/suites/shared-omp", None).await;
    assert_eq!(delete.status, 409, "{}", delete.body);
    assert_eq!(body(&delete)["code"], "suite-in-use");
}

