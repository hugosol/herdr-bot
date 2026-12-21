//! S2 Task/Suite reference contracts. All expectations are independent literals.
#[path = "../common/mod.rs"]
mod common;
use common::{TempDir, TestServer, get_over_tcp, request_json_over_tcp};
use serde_json::{Value, json};
use std::fs;

fn config(root: &TempDir) -> herdr_bot::Config {
    let mut config = common::config(std::path::Path::new("unused.bat"), root.path());
    config.tasks.storage_file = root.path().join("tasks.json");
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
        config.agent_host = crate::common::tui(herdr.executable());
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

const SHARED: &str = "/api/suites/shared-omp";

fn stored_task(id: &str, name: &str, suite: &str) -> Value {
    let mut entry = task(name, json!(suite));
    entry["id"] = json!(id);
    entry
}

async fn removal_preview(server: &TestServer, path: &str) -> Value {
    let reply = get_over_tcp(server.addr(), &format!("{path}/removal")).await;
    assert_eq!(reply.status, 200, "{}", reply.body);
    body(&reply)
}

fn confirmation(preview: &Value) -> Value {
    json!({"revision":preview["revision"].as_str().unwrap()})
}

#[tokio::test]
async fn referenced_suite_deletion_lists_tasks_and_preserves_references() {
    let root = TempDir::new("referenced suite deletion");
    let mut config = config(&root);
    let package = config.suites.directory.join("shared-omp");
    let bundled = package.join("tasks.json");
    let other = common::write_suite(&config.suites.directory, "other", json!({"name":"Other","harness":"omp"}));
    let external = other.join("tasks.json");
    let root_file = &config.tasks.storage_file;
    let retained = stored_task("root", "Root reference", "shared-omp");
    fs::write(root_file, json!({"tasks":[stored_task("unrelated", "Unrelated", "other"), retained]}).to_string()).unwrap();
    fs::write(&bundled, json!({"tasks":[
        stored_task("worker", "Uses another Suite", "other"),
        stored_task("same", "Double association", "shared-omp"),
        stored_task("same", "Double association", "shared-omp")
    ]}).to_string()).unwrap();
    fs::write(&external, json!({"tasks":[
        stored_task("same", "Another source", "shared-omp"),
        stored_task("independent", "Own environment", "other")
    ]}).to_string()).unwrap();
    config.scheduler.bot_directory = root.path().join("bots");
    fs::create_dir(&config.scheduler.bot_directory).unwrap();
    let bot = config.scheduler.bot_directory.join("worker.json");
    fs::write(&bot, json!({"id":"worker","name":"Worker","when":"","description":"",
        "input_rule":"","output_rule":"","task_id":"worker"}).to_string()).unwrap();
    let local = root.path().join("config.toml");
    config.local_file = Some(local.clone());
    fs::write(&local, "[features.suite.mcp]\nsearch = 'controlled-search'\n").unwrap();
    fs::write(package.join("setup.toml"), "[features.search.config]\nfeatures.suite.mcp.search = '/*unset*/'\n").unwrap();
    let tool = root.path().join("controlled-search");
    fs::write(&tool, "installed tool").unwrap();
    common::seed_history(&config.data_directory, json!({"version":1,
        "chats":[{"chatId":"past","firstRecordedAt":123}],
        "sessions":[{"chatId":"past","sessionId":"session","agentType":"omp","cwd":root.path(),
            "sourceTaskId":"worker","firstRecordedAt":123}]
    }));
    let server = TestServer::start(&config).await;
    let bots = get_over_tcp(server.addr(), "/api/scheduler/bots").await;
    assert_eq!(body(&bots)["bots"][0]["task_id"], "worker", "{}", bots.body);
    let zone = send(&server, "POST", "/api/zones", &json!({"id":"zone", "path":root.path()})).await;
    assert_eq!(zone.status, 200, "{}", zone.body);
    let history = common::history_snapshot(&config.data_directory);
    let outsiders = || [root_file, &external, &bot, &local, &tool].map(|file| fs::read(file).unwrap());
    let before = outsiders();
    let bundled_before = fs::read(&bundled).unwrap();
    let preview = removal_preview(&server, SHARED).await;
    assert_eq!(preview["removed"], json!([
        {"id":"worker","name":"Uses another Suite","path":bundled,"index":0},
        {"id":"same","name":"Double association","path":bundled,"index":1},
        {"id":"same","name":"Double association","path":bundled,"index":2}
    ]));
    assert_eq!(preview["retained"], json!([
        {"id":"root","name":"Root reference","path":root_file,"index":1},
        {"id":"same","name":"Another source","path":external,"index":0}
    ]));
    assert_eq!(preview["unreadable"], json!([]));
    assert_eq!(outsiders(), before);
    assert_eq!(fs::read(&bundled).unwrap(), bundled_before);
    assert_eq!(common::history_snapshot(&config.data_directory), history);

    let deleted = send(&server, "DELETE", SHARED, &confirmation(&preview)).await;
    assert_eq!(deleted.status, 200, "{}", deleted.body);
    assert_eq!(body(&deleted), body(&get_over_tcp(server.addr(), "/api/suites").await));
    assert!(!bundled.exists());
    assert_eq!(get_over_tcp(server.addr(), "/api/tasks/worker").await.status, 404);
    assert_eq!(body(&get_over_tcp(server.addr(), "/api/tasks/root").await)["task"], retained);
    assert_eq!(body(&get_over_tcp(server.addr(), "/api/tasks/same").await)["task"]["name"], "Another source");
    let rejected = send(&server, "POST", "/api/chats/preview", &json!({"zone":"zone", "taskId":"root"})).await;
    assert_eq!(rejected.status, 400, "{}", rejected.body);
    assert_eq!(body(&rejected)["code"], "task-suite-invalid");
    assert!(rejected.body.contains("shared-omp"));
    assert_eq!(outsiders(), before);
    assert_eq!(common::history_snapshot(&config.data_directory), history);
}

#[tokio::test]
async fn corrupt_bundled_tasks_can_be_removed_without_rewriting_unreadable_outside_sources() {
    let root = TempDir::new("damaged Suite Task sources");
    let config = config(&root);
    let bundled = config.suites.directory.join("shared-omp").join("tasks.json");
    let external = config.suites.directory.join("pi-only-pi").join("tasks.json");
    let healthy = common::write_suite(&config.suites.directory, "healthy", json!({"name":"Healthy","harness":"omp"})).join("tasks.json");
    let reference = json!({"tasks":[stored_task("safe", "Safe", "shared-omp")]}).to_string();
    fs::write(&healthy, &reference).unwrap();
    fs::write(&bundled, "{corrupt").unwrap();
    fs::write(&external, [0xff, 0xfe]).unwrap();
    fs::create_dir(&config.tasks.storage_file).unwrap();
    let server = TestServer::start(&config).await;
    let preview = removal_preview(&server, SHARED).await;
    assert_eq!(preview["removed"], json!([]));
    assert_eq!(preview["retained"], json!([{"id":"safe","name":"Safe","path":healthy,"index":0}]));
    let unreadable = preview["unreadable"].as_array().unwrap();
    assert_eq!(unreadable.len(), 3, "{preview}");
    for file in [&config.tasks.storage_file, &external, &bundled] {
        assert!(unreadable.contains(&json!(file)), "{preview}");
    }
    assert_eq!(fs::read_to_string(&bundled).unwrap(), "{corrupt");
    let deleted = send(&server, "DELETE", SHARED, &confirmation(&preview)).await;
    assert_eq!(deleted.status, 200, "{}", deleted.body);
    assert!(!bundled.exists());
    assert_eq!(get_over_tcp(server.addr(), SHARED).await.status, 404);
    assert!(config.tasks.storage_file.is_dir());
    assert_eq!(fs::read(&external).unwrap(), [0xff, 0xfe]);
    assert_eq!(fs::read_to_string(&healthy).unwrap(), reference);
}

#[tokio::test]
async fn stale_removal_rejects_package_task_and_external_association_changes_before_any_delete() {
    let root = TempDir::new("stale Suite removal");
    let config = config(&root);
    let package = config.suites.directory.join("shared-omp");
    let suite = package.join("suite.json");
    let mcp = package.join("mcp.json");
    let setup = package.join("setup.toml");
    let instructions = package.join("setup.md");
    let bundled = package.join("tasks.json");
    let outside = &config.tasks.storage_file;
    let mut worker = stored_task("worker", "Worker", "shared-omp");
    fs::write(&bundled, json!({"tasks":[worker]}).to_string()).unwrap();
    fs::write(outside, r#"{"tasks":[]}"#).unwrap();
    fs::write(&setup, "[features.search.config]\nfeatures.suite.mcp.search = 'search'\n").unwrap();
    fs::write(&instructions, "Install search").unwrap();
    let server = TestServer::start(&config).await;
    let files = [&suite, &mcp, &setup, &instructions, &bundled, outside];
    let contents = || files.map(|file| fs::read(file).unwrap());
    worker["prompt"] = json!("Changed without changing the preview row");
    for (file, change) in [
        (&suite, r#"{"name":"Renamed","harness":"omp"}"#.to_owned()),
        (&mcp, r#"{"mcpServers":{}}"#.to_owned()),
        (&setup, "[features.search.config]\nfeatures.suite.mcp.search = '/*unset*/'\n".to_owned()),
        (&instructions, "Updated instructions".to_owned()),
        (&bundled, json!({"tasks":[worker]}).to_string()),
        (outside, json!({"tasks":[stored_task("new", "New", "shared-omp")]}).to_string()),
    ] {
        let original = contents();
        let preview = removal_preview(&server, SHARED).await;
        assert_eq!(contents(), original);
        fs::write(file, change).unwrap();
        let edited = contents();
        let rejected = send(&server, "DELETE", SHARED, &confirmation(&preview)).await;
        assert_eq!(rejected.status, 409, "{}: {}", file.display(), rejected.body);
        assert_eq!(body(&rejected)["code"], "suite-conflict");
        assert_eq!(contents(), edited, "{}", file.display());
    }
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
        let deletion = confirmation(&removal_preview(&server, &path).await).to_string();
        let gate = tokio::sync::Barrier::new(2);
        let (save, delete) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            tokio::join!(gated_request(server.addr(), method, &task_path, &payload, &gate), gated_request(server.addr(), "DELETE", &path, &deletion, &gate))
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
    config.agent_host = crate::common::tui(herdr.executable());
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
    let removal = removal_preview(&server, SHARED).await;
    assert_eq!(removal["retained"], json!([{
        "id":id, "name":"MCP source", "path":config.tasks.storage_file, "index":0
    }]));
    let delete = send(&server, "DELETE", SHARED, &confirmation(&removal)).await;
    assert_eq!(delete.status, 200, "{}", delete.body);
    assert!(!package.join("mcp.json").exists());
    assert!(!package.join("suite.json").exists());
    assert_eq!(fs::read(&config.tasks.storage_file).unwrap(), bytes);
}

