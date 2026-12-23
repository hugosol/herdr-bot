//! Approved S2/S3 seams: HTTP, isolated SQLite storage and the production CLI adapter.
#[path = "../common/mod.rs"]
mod common;
use common::{AgentCredentials, HerdrFixture, TempDir, TestServer, agent_selection, get_over_tcp, post_json_over_tcp};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};
struct NeverPowerOff;
impl pi_argonauts::PowerOff for NeverPowerOff {
    fn power_off(&self) -> Result<(), pi_argonauts::PowerOffFailure> { panic!("history must not power off") }
}
fn config(root: &TempDir, herdr: &HerdrFixture) -> pi_argonauts::Config {
    let mut config = common::config(Path::new("unused.bat"), root.path());
    config.agent_host = crate::common::tui(herdr.executable());
    config.tasks.storage_file = root.path().join("tasks.json");
    config.docks.registry_file = root.path().join("docks.json");
    config.tasks.metadata_file = root.path().join("catalog.toml");
    let integration = root.path().join("required-pi.ts");
    std::fs::write(&integration, "// Controlled mandatory integration entrypoint").unwrap();
    std::fs::write(&config.tasks.metadata_file, format!("skills = []\n[[harnesses]]\nid = 'pi'\nlabel = 'Pi'\n[[models]]\nid = 'default'\nlabel = 'Default'\n[[extensions]]\nid = 'pi-connect-argo'\nlabel = 'Required connection'\nharness = 'pi'\nkind = 'fixed'\nentrypoint = '{}'\n", integration.display())).unwrap();
    config
}
async fn start(config: &pi_argonauts::Config) -> TestServer {
    let server = TestServer::start_app(pi_argonauts::app_with_power_off(config, Arc::new(NeverPowerOff))).await;
    std::fs::write(crate::common::host_executable(config).with_file_name("launch_endpoint.txt"), server.addr().to_string()).unwrap();
    server
}
async fn get(server: &TestServer, path: &str) -> Value {
    let response = get_over_tcp(server.addr(), path).await;
    assert_eq!(response.status, 200, "{}", response.body);
    serde_json::from_str(&response.body).unwrap()
}
async fn post(server: &TestServer, path: &str, body: Value) -> Value {
    let response = post_json_over_tcp(server.addr(), path, &body.to_string()).await;
    assert!((200..300).contains(&response.status), "{}", response.body);
    serde_json::from_str(&response.body).unwrap()
}
const SHARED_TITLE: &str = "[Demo] shared · Same name";

async fn register(server: &TestServer, root: &TempDir, id: &str) -> AgentCredentials {
    AgentCredentials::register(server.addr(), id, json!({
        "cwd":root.path(),"sessionName":SHARED_TITLE,"harness":"pi"
    })).await
}
async fn clear(server: &TestServer, credentials: &AgentCredentials) {
    let response = credentials.event(server.addr(), "unregister", None).await;
    assert_eq!(response.status, 200, "{}", response.body);
}
fn native(herdr: &HerdrFixture, root: &TempDir, id: &str) {
    herdr.set_behavior(json!({"native_session":{"agent":"pi","source":"herdr:pi","kind":"id","value":id},"native_cwd":root.path()}));
}
async fn launch_agent(server: &TestServer, dock: &str, task: &str) {
    let preview = post(server, "/api/agents/preview", json!({"dock":dock,"taskId":task})).await;
    let accepted = post(server, "/api/agents", json!({"dock":dock,"taskId":task,"agentNo":preview["agentNo"],"expectedName":SHARED_TITLE,"quickTitle":"  Same name  ","input":"test"})).await;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let view = get(server, &format!("/api/agents/{}", accepted["launchId"].as_str().unwrap())).await;
        assert_ne!(view["stage"], "failed", "{view}");
        if view["stage"] == "succeeded" { return; }
        assert!(tokio::time::Instant::now() < deadline);
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}
async fn wait_identities(server: &TestServer, expected: &[&str]) -> Value {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let history = get(server, "/api/agents/history").await;
        let mut ids = history["sessions"].as_array().unwrap().iter().map(|r| r["agentId"].as_str().unwrap()).collect::<Vec<_>>();
        ids.sort_unstable();
        if ids == expected { return history; }
        assert!(tokio::time::Instant::now() < deadline, "expected literal identities {expected:?}, got {history}");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}
#[tokio::test]
async fn tab_uses_the_selected_name_at_open_and_resume_refreshes_the_same_session() {
    let root = TempDir::new("name-sync");
    let herdr = HerdrFixture::new("name-sync");
    let config = config(&root, &herdr);
    let server = start(&config).await;
    let docks = post(&server, "/api/docks", json!({"id":"team/shared","path":root.path()})).await;
    let tasks = post(&server, "/api/tasks", json!({"name":"Demo","harness":"pi","model":"default","thinking":"default","prompt":""})).await;
    let id = "native-named";
    native(&herdr, &root, id);
    launch_agent(&server, docks["docks"][0]["id"].as_str().unwrap(), tasks["tasks"][0]["id"].as_str().unwrap()).await;
    let agent = herdr.agent_registration(id);
    let mut feed = common::sse::SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
    assert_eq!(feed.next_event("snapshot").await.json()["sessions"][0]["displayName"], SHARED_TITLE);
    for (name, expected) in [(json!("Temporary"), "Temporary"), (Value::Null, SHARED_TITLE), (json!("Last known"), "Last known")] {
        assert_eq!(agent.event(server.addr(), "heartbeat", Some(json!({"sessionName":name}))).await.status, 200);
        let history = get(&server, "/api/agents/history").await;
        assert_eq!(history["sessions"][0]["title"], SHARED_TITLE);
        assert_eq!(history["sessions"][0]["records"][0]["displayName"], expected);
        assert_eq!(history["sessions"][0]["records"][0]["launchTitle"], SHARED_TITLE);
    }
    clear(&server, &agent).await;
    herdr.set_behavior(json!({"native_session":{"agent":"pi","source":"herdr:pi","kind":"id","value":id},
        "native_cwd":root.path(),"session_name":"Reported at Resume"}));
    let result = post(&server, "/api/agents/resume", agent.selection(id, "pi")).await;
    assert_eq!(result["outcome"], "restored");
    let history = get(&server, "/api/agents/history").await;
    assert_eq!(history["sessions"][0]["title"], SHARED_TITLE);
    assert_eq!(history["sessions"][0]["records"][0]["displayName"], "Reported at Resume");
    let mut current = common::sse::SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
    assert_eq!(current.next_event("snapshot").await.json()["sessions"][0]["displayName"], "Reported at Resume");
    let calls = herdr.calls();
    let labels: Vec<_> = calls.iter().filter(|call| call["kind"] == "tab_create").map(|call| call["label"].as_str().unwrap()).collect();
    assert_eq!(labels, [SHARED_TITLE, "Last known"]);
}

#[tokio::test]
async fn ah19_normal_launch_and_connect_keep_identity_without_location() {
    let root = TempDir::new("normal collection identities");
    let herdr = HerdrFixture::new("normal-collection-identities");
    let mut config = config(&root, &herdr);
    config.agent_host.implementations.get_mut("tui").unwrap().config.insert("workspace_name".into(), "other".into());
    let server = start(&config).await;
    std::fs::write(herdr.path().join("launch_endpoint.txt"), server.addr().to_string()).unwrap();
    let docks = post(&server, "/api/docks", json!({"id":"team/shared", "path":root.path()})).await;
    let dock = docks["docks"][0]["id"].as_str().unwrap();
    let tasks = post(&server, "/api/tasks", json!({"name":"Demo","harness":"pi","model":"default","thinking":"default","prompt":""})).await;
    let task = tasks["tasks"][0]["id"].as_str().unwrap();
    native(&herdr, &root, "native-full-001");
    launch_agent(&server, dock, task).await;
    let first = herdr.agent_registration("native-full-001");
    let history = wait_identities(&server, &[&first.agent_id]).await;
    let group = &history["sessions"][0];
    assert_eq!(group["title"], SHARED_TITLE);
    for key in ["cwd", "sourceTaskId", "launchOptions", "nameFromDock", "originalWorkspaceId"] {
        assert!(group.get(key).is_none(), "unexpected group field {key}");
    }
    assert_eq!(group["records"].as_array().unwrap().len(), 1);
    let record = &group["records"][0];
    assert_eq!(record["sourceTaskId"], task);
    assert_eq!(record["launchOptions"]["quickTitle"], "Same name");
    assert_eq!(record["launchOptions"]["dockId"], dock);
    assert_eq!(record["launchOptions"]["input"], "test");
    let memo = common::request_json_over_tcp(server.addr(), "PUT", "/api/agents/history/memo",
        Some(&json!({"agentId":first.agent_id,"memo":"  shared note\n第二行  "}).to_string())).await;
    assert_eq!(memo.status, 200, "{}", memo.body);
    let external = register(&server, &root, "other-native-same-title").await;
    native(&herdr, &root, "native-full-002");
    launch_agent(&server, dock, task).await;
    let second = herdr.agent_registration("native-full-002");
    let mut ids = [&*first.agent_id, &*second.agent_id, &*external.agent_id];
    ids.sort_unstable();
    for credentials in [&first, &second, &external] { clear(&server, credentials).await; }
    let fork = AgentCredentials::register(server.addr(), "managed-fork", json!({
        "harness":"pi","sessionName":"Fork title","cwd":root.path(),
        "forkSources":[{"kind":"fork","sessionId":"managed-fork","parentSessionId":"native-full-001"}]
    })).await;
    assert_eq!(fork.agent_id, first.agent_id);
    clear(&server, &fork).await;
    let before = wait_identities(&server, &ids).await;
    let disk = common::history_snapshot(&config.data_directory);
    let managed = disk["agents"].as_array().unwrap().iter().find(|agent| agent["agentId"] == first.agent_id).unwrap();
    let manual = disk["agents"].as_array().unwrap().iter().find(|agent| agent["agentId"] == external.agent_id).unwrap();
    assert_eq!(managed["title"], SHARED_TITLE);
    let saved = disk["sessions"].as_array().unwrap().iter().find(|session| session["sessionId"] == "native-full-001").unwrap();
    assert_eq!(saved["launchOptions"], record["launchOptions"]);
    assert_eq!(saved["sourceTaskId"], task);
    assert!(manual.get("title").is_none());
    assert!(manual.get("originalWorkspaceId").is_none());
    assert!(manual.get("launchOptions").is_none());
    assert_eq!(herdr.tabs().last().unwrap()["workspace"], "w-other");
    drop(server);
    config.agent_host = common::tui(herdr.executable());
    let server = start(&config).await;
    let after = wait_identities(&server, &ids).await;
    assert_eq!(before, after);
    for row in after["sessions"].as_array().unwrap() {
        if row["agentId"] == first.agent_id { assert_eq!(row["memo"], "  shared note\n第二行  "); }
        else { assert!(row.get("memo").is_none()); }
        assert!(row["records"][0].get("originalWorkspaceId").is_none());
        assert_eq!(row["records"][0]["sessionId"], if row["agentId"] == second.agent_id { "native-full-002" } else if row["agentId"] == external.agent_id { "other-native-same-title" } else { "native-full-001" });
        assert_eq!(row["title"], SHARED_TITLE);
        assert_eq!(row["records"][0]["cwd"], json!(root.path()));
        assert_eq!(row["harness"], "pi");
        if row["agentId"] == first.agent_id {
            assert_eq!(row["records"].as_array().unwrap().len(), 2);
            let fork = &row["records"][1];
            assert_eq!(fork["sessionId"], "managed-fork");
            assert_eq!(fork["sessionName"], "Fork title");
            for field in ["launchTitle", "sourceTaskId", "launchOptions", "originalWorkspaceId"] {
                assert!(fork.get(field).is_none(), "fork must not inherit {field}");
            }
        } else {
            assert_eq!(row["records"].as_array().unwrap().len(), 1);
        }
        let title = if row["agentId"] == external.agent_id { "sessionName" } else { "launchTitle" };
        assert_eq!(row["records"][0][title], SHARED_TITLE);
    }
    let restored = post(&server, "/api/agents/resume", second.selection("native-full-002", "pi")).await;
    assert_eq!(restored["outcome"], "restored");
    assert_eq!(restored["fallback"], false);
    assert_eq!(herdr.tabs().last().unwrap()["workspace"], "w-target");
    assert_eq!(get(&server, "/api/agents/history").await, after);
}

#[tokio::test]
async fn ah19_restart_preserves_native_launch_facts_and_suite_selection() {
    let root = TempDir::new("AH19 history restart");
    let herdr = HerdrFixture::new("AH19 deployment default");
    let mut config = config(&root, &herdr);
    config.agent_host.implementations.get_mut("tui").unwrap().config.insert("workspace_name".into(), "other".into());
    config.suites.directory = root.path().join("suites");
    config.suites.generated_directory = root.path().join("generated");
    let package = common::write_suite(&config.suites.directory, "chosen", json!({
        "name":"Chosen","harness":"pi","extensions":[],"skills":[],"prompts":[],"codemode":"only"
    }));
    std::fs::write(package.join("mcp.json"), r#"{"mcpServers":{}}"#).unwrap();
    let clean = json!({"version":1,"agents":[{"agentId":"group","firstRecordedAt":1,"memo":"keep memo",
        "root":{"harness":"pi","sessionId":"root"}}],"sessions":[{
        "harness":"pi","sessionId":"child","agentId":"group","firstRecordedAt":2,"cwd":root.path(),
        "sessionName":"child title","sourceTaskId":"task-id","launchOptions":{
            "harness":"pi","taskType":"normal","role":"standalone","dockId":"test/dock","suite":"chosen",
            "sendInitialMessage":false,"input":"  original\ninput  ","origin":{"kind":"delegation","id":"link"},
            "trigger":{"model":"default","thinking":"default","prompt":"fixed prompt"}}}]});
    common::seed_history(&config.data_directory, clean.clone());
    let server = start(&config).await;
    let after = get(&server, "/api/agents/history").await;
    assert_eq!(common::history_snapshot(&config.data_directory), clean);
    assert_eq!(after["sessions"][0]["records"][0]["launchOptions"]["suite"], "chosen");
    drop(server);
    let server = start(&config).await;
    assert_eq!(get(&server, "/api/agents/history").await, after);
    assert_eq!(common::history_snapshot(&config.data_directory), clean);
    native(&herdr, &root, "child");
    let result = post(&server, "/api/agents/resume", agent_selection("group", "child", "pi")).await;
    assert_eq!(result["outcome"], "restored");
    assert_eq!(herdr.tabs()[0]["workspace"], "w-other");
    assert_eq!(herdr.agent_registration("child").agent_id, "group");
}

// A temporary read failure must not launch anything. Once restored, the root's
// display harness must not override the selected native session's identity.
#[tokio::test]
async fn migrated_history_remains_readable_and_resumable_without_rewriting() {
    let root = TempDir::new("migrated history format");
    let herdr = HerdrFixture::new("migrated-history-format");
    let config = config(&root, &herdr);
    common::seed_history(&config.data_directory, json!({"version":1,
        "agents":[{"agentId":"migrated-agent","firstRecordedAt":123,"memo":"Before save",
            "root":{"harness":"omp","sessionId":"unregistered-root"},"title":"Independent group name"
        }],
        "sessions":[
            {"agentId":"migrated-agent","sessionId":"legacy-native-001","sessionName":"Legacy","harness":"pi","cwd":root.path(),"firstRecordedAt":123},
            {"agentId":"migrated-agent","sessionId":"legacy-native-002","sessionName":"Different title","harness":"omp",
                "cwd":"C:/fork","firstRecordedAt":124}
        ]
    }));
    let migrated = common::history_snapshot(&config.data_directory);
    let server = start(&config).await;
    let selection = agent_selection("migrated-agent", "legacy-native-001", "pi");
    let db = rusqlite::Connection::open(config.data_directory.join("pi-argonauts.db")).unwrap();
    db.execute_batch("ALTER TABLE sessions RENAME TO unavailable_sessions").unwrap();
    let rejected = post_json_over_tcp(server.addr(), "/api/agents/resume", &selection.to_string()).await;
    assert_eq!(rejected.status, 500, "{}", rejected.body);
    assert_eq!(serde_json::from_str::<Value>(&rejected.body).unwrap()["code"], "history-unreadable");
    assert!(herdr.calls().is_empty());
    db.execute_batch("ALTER TABLE unavailable_sessions RENAME TO sessions").unwrap();
    assert_eq!(common::history_snapshot(&config.data_directory), migrated);
    let before = wait_identities(&server, &["migrated-agent"]).await;
    let group = &before["sessions"][0];
    assert_eq!(group["title"], "Independent group name");
    assert_eq!(group["harness"], "omp");
    assert_eq!(group["root"]["sessionId"], "unregistered-root");
    for key in ["cwd", "sourceTaskId", "launchOptions", "nameFromDock"] {
        assert!(group.get(key).is_none(), "unexpected group field {key}");
    }
    assert_eq!(group["records"].as_array().unwrap().len(), 2);
    assert_eq!(group["records"][0]["sessionName"], "Legacy");
    assert_eq!(group["records"][0]["harness"], "pi");
    assert_eq!(group["records"][0]["cwd"], json!(root.path()));
    assert_eq!(group["records"][1]["sessionName"], "Different title");
    for record in group["records"].as_array().unwrap() {
        for field in ["originalWorkspaceId", "originalWorkspaceName", "sourceTaskId", "launchOptions"] {
            assert!(record.get(field).is_none(), "record must not inherit {field}");
        }
    }
    native(&herdr, &root, "legacy-native-001");
    let result = post(&server, "/api/agents/resume", selection).await;
    assert_eq!(result["outcome"], "restored");
    assert_eq!(result["fallback"], false);
    assert_eq!(herdr.agent_registration("legacy-native-001").agent_id, "migrated-agent");
    assert_eq!(herdr.tabs()[0]["workspace"], "w-target");
    let calls = herdr.calls();
    let tab = calls.iter().find(|call| call["kind"] == "tab_create").unwrap();
    assert_eq!(tab["label"], "Legacy");
    assert_eq!(common::history_snapshot(&config.data_directory), migrated);
    let memo = json!({"agentId":"migrated-agent","memo":"After save"});
    let response = common::request_json_over_tcp(server.addr(), "PUT", "/api/agents/history/memo", Some(&memo.to_string())).await;
    assert_eq!(response.status, 200, "{}", response.body);
    drop(server);
    let server = start(&config).await;
    let mut expected = before;
    expected["sessions"][0]["memo"] = json!("After save");
    assert_eq!(wait_identities(&server, &["migrated-agent"]).await, expected);
}

#[tokio::test]
async fn restoring_with_an_unmanaged_target_elsewhere_uses_current_host_and_native_content() {
    let root = TempDir::new("history unmanaged elsewhere");
    let herdr = HerdrFixture::new("history-unmanaged-elsewhere");
    let config = config(&root, &herdr);
    let server = start(&config).await;
    let file = root.path().join("native.jsonl");
    let header = json!({"type":"session","id":"native-full-001","cwd":root.path()});
    let native = format!("{header}\n{{\"type\":\"message\",\"content\":\"Historical content\"}}\n");
    let bytes = native.as_bytes();
    std::fs::write(&file, bytes).unwrap();
    let agent = AgentCredentials::register(server.addr(), "native-full-001", json!({
        "cwd":root.path(),"harness":"pi","sessionFile":file
    })).await;
    herdr.set_workspaces(json!([{"workspace_id":"w-original","label":"Saved original"},{"workspace_id":"w-target","label":"bot-playground"}]));
    let reference = json!({"agent":"pi","source":"herdr:pi","kind":"path","value":file});
    herdr.set_behavior(json!({"native_session":reference,"agents":[{"agent":"pi","name":"live","workspace_id":"w-elsewhere","tab_id":"t-live","pane_id":"p-live","agent_session":reference}]}));
    clear(&server, &agent).await;
    let saved = common::history_snapshot(&config.data_directory);
    let result = post(&server, "/api/agents/resume", agent.selection("native-full-001", "pi")).await;
    assert_eq!(result["outcome"], "restored");
    assert_eq!(herdr.tabs()[0]["workspace"], "w-target");
    assert_ne!(herdr.tabs()[0]["pane_id"], "p-live");
    assert_eq!(herdr.tabs().len(), 1);
    assert!(!herdr.calls().iter().any(|c| c["kind"] == "agent_list"));
    drop(server);
    let server = start(&config).await;
    assert_eq!(get(&server, "/api/agents/history").await["total"], 1);
    assert_eq!(common::history_snapshot(&config.data_directory), saved);
    assert_eq!(std::fs::read(&file).unwrap(), bytes);
}

// P9: an unavailable or malformed inventory is not evidence of deletion.
// Observe the actual external command boundary: no fallback query, Tab or start.
#[tokio::test]
async fn automatic_workspace_query_failure_never_falls_back_or_starts() {
    for fault in ["command", "missing-id", "missing-name"] {
        let root = TempDir::new("original workspace query failure");
        let herdr = HerdrFixture::new("original-query-failure");
        let config = config(&root, &herdr);
        let server = start(&config).await;
        let agent = register(&server, &root, "native-full-001").await;
        clear(&server, &agent).await;
        native(&herdr, &root, "native-full-001");
        let mut rows = vec![json!({"workspace_id":"w-target","label":"bot-playground"})];
        match fault {
            "command" => herdr.set_behavior(json!({"fail_workspace_list":true})),
            "missing-id" => rows.push(json!({"label":"unknown ID"})),
            "missing-name" => rows.push(json!({"workspace_id":"unrelated"})),
            _ => unreachable!(),
        }
        herdr.set_workspaces(json!(rows));
        let before = get(&server, "/api/agents/history").await;
        let saved = common::history_snapshot(&config.data_directory);
        let before_resume = herdr.calls().len();
        let reply = post_json_over_tcp(server.addr(), "/api/agents/resume", &agent.selection("native-full-001", "pi").to_string()).await;
        assert_eq!(reply.status, 502, "{fault}: {}", reply.body);
        let result: Value = serde_json::from_str(&reply.body).unwrap();
        assert_eq!(result["outcome"], "failed");
        assert_eq!(result["stage"], "workspace");
        assert_eq!(result["code"], "workspace-query-failed");
        assert_eq!(herdr.calls()[before_resume..].iter().map(|c| c["kind"].as_str().unwrap()).collect::<Vec<_>>(), ["workspace_list"]);
        assert!(herdr.tabs().is_empty());
        assert!(before["sessions"][0]["records"][0].get("originalWorkspaceId").is_none());
        assert_eq!(get(&server, "/api/agents/history").await, before);
        assert_eq!(common::history_snapshot(&config.data_directory), saved);
    }
}

// P8/P7: a deleted ID must not match its former label or a focused decoy.
// The independent inventory leaves only w-target as the configured default.
#[tokio::test]
async fn deleted_original_falls_back_without_overwriting_history_even_after_restart() {
    let root = TempDir::new("deleted original workspace");
    let herdr = HerdrFixture::new("deleted-original-workspace");
    let config = config(&root, &herdr);
    let server = start(&config).await;
    let agent = register(&server, &root, "native-full-001").await;
    clear(&server, &agent).await;
    herdr.set_workspaces(json!([
        {"workspace_id":"w-target","label":"bot-playground"},
        {"workspace_id":"w-replacement","label":"Former original","focused":true}
    ]));
    native(&herdr, &root, "native-full-001");
    let before = get(&server, "/api/agents/history").await;
    let saved = common::history_snapshot(&config.data_directory);
    let result = post(&server, "/api/agents/resume", agent.selection("native-full-001", "pi")).await;
    assert_eq!(result["outcome"], "restored");
    assert_eq!(result["fallback"], false);
    assert_eq!(result["message"], "未记录会话环境配置，已使用默认环境恢复。");
    assert_eq!(herdr.tabs()[0]["workspace"], "w-target");
    assert_eq!(get(&server, "/api/agents/history").await, before);
    assert_eq!(common::history_snapshot(&config.data_directory), saved);
    drop(server);
    let server = start(&config).await;
    assert_eq!(get(&server, "/api/agents/history").await["total"], 1);
}

#[tokio::test]
async fn ah19_connect_history_uses_cwd_for_placement_after_restart() {
    let root = TempDir::new("history original workspace");
    let herdr = HerdrFixture::new("history-original-workspace");
    let config = config(&root, &herdr);
    let server = start(&config).await;
    let agent = register(&server, &root, "native-full-001").await;
    let other = register(&server, &root, "other-native-same-title").await;
    clear(&server, &agent).await;
    clear(&server, &other).await;
    drop(server);
    let server = start(&config).await;
    let all = get(&server, "/api/agents/history").await;
    assert_eq!(all["total"], 2);
    for credentials in [&agent, &other] {
        let row = all["sessions"].as_array().unwrap().iter().find(|row| row["agentId"] == credentials.agent_id).unwrap();
        assert!(row["records"][0].get("originalWorkspaceId").is_none());
        assert_eq!(row["records"][0]["sessionId"], if credentials.agent_id == agent.agent_id { "native-full-001" } else { "other-native-same-title" });
    }
    herdr.set_workspaces(json!([
        {"workspace_id":"w-other","label":"Renamed original"},
        {"workspace_id":"w-same-label","label":root.path().file_name().unwrap().to_str().unwrap()}
    ]));
    native(&herdr, &root, "native-full-001");
    let before = get(&server, "/api/agents/history").await;
    let saved = common::history_snapshot(&config.data_directory);
    let result = post(&server, "/api/agents/resume", agent.selection("native-full-001", "pi")).await;
    assert_eq!(result["outcome"], "restored");
    assert_eq!(result["fallback"], false);
    assert_eq!(herdr.tabs()[0]["workspace"], "w-same-label");
    assert_eq!(get(&server, "/api/agents/history").await, before);
    assert_eq!(common::history_snapshot(&config.data_directory), saved);
}
