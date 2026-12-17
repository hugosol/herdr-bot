//! Approved S2/S3 seams: HTTP, isolated SQLite storage and the production CLI adapter.
#[path = "../common/mod.rs"]
mod common;
use common::{ChatCredentials, HerdrFixture, TempDir, TestServer, chat_selection, get_over_tcp, post_json_over_tcp};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};
struct NeverPowerOff;
impl herdr_bot::PowerOff for NeverPowerOff {
    fn power_off(&self) -> Result<(), herdr_bot::PowerOffFailure> { panic!("history must not power off") }
}
fn config(root: &TempDir, herdr: &HerdrFixture) -> herdr_bot::Config {
    let mut config = common::config(Path::new("unused.bat"), root.path());
    config.agent_host = crate::common::tui(herdr.executable());
    config.tasks.storage_file = root.path().join("tasks.json");
    config.zones.registry_file = root.path().join("zones.json");
    config.tasks.metadata_file = root.path().join("catalog.toml");
    let integration = root.path().join("required-pi.ts");
    std::fs::write(&integration, "// Controlled mandatory integration entrypoint").unwrap();
    std::fs::write(&config.tasks.metadata_file, format!("skills = []\n[[agents]]\nid = 'pi'\nlabel = 'Pi'\n[[models]]\nid = 'default'\nlabel = 'Default'\n[[extensions]]\nid = 'pi-connect-bot'\nlabel = 'Required connection'\nagent = 'pi'\nkind = 'fixed'\nentrypoint = '{}'\n", integration.display())).unwrap();
    config
}
async fn start(config: &herdr_bot::Config) -> TestServer {
    let server = TestServer::start_app(herdr_bot::app_with_power_off(config, Arc::new(NeverPowerOff))).await;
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
async fn register(server: &TestServer, root: &TempDir, id: &str) -> ChatCredentials {
    ChatCredentials::register(server.addr(), id, json!({
        "cwd":root.path(),"sessionName":"Same name","agentType":"pi"
    })).await
}
async fn clear(server: &TestServer, credentials: &ChatCredentials) {
    let response = credentials.event(server.addr(), "unregister", None).await;
    assert_eq!(response.status, 200, "{}", response.body);
}
fn native(herdr: &HerdrFixture, root: &TempDir, id: &str) {
    herdr.set_behavior(json!({"native_session":{"agent":"pi","source":"herdr:pi","kind":"id","value":id},"native_cwd":root.path()}));
}
async fn create_chat(server: &TestServer, zone: &str, task: &str) {
    let preview = post(server, "/api/chats/preview", json!({"zone":zone,"taskId":task})).await;
    let accepted = post(server, "/api/chats", json!({"zone":zone,"taskId":task,"chatNo":preview["chatNo"],"expectedName":preview["name"],"input":"test"})).await;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let view = get(server, &format!("/api/chats/{}", accepted["id"].as_str().unwrap())).await;
        assert_ne!(view["stage"], "failed", "{view}");
        if view["stage"] == "succeeded" { return; }
        assert!(tokio::time::Instant::now() < deadline);
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}
async fn wait_identities(server: &TestServer, expected: &[&str]) -> Value {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let history = get(server, "/api/chats/history").await;
        let mut ids = history["sessions"].as_array().unwrap().iter().map(|r| r["chatId"].as_str().unwrap()).collect::<Vec<_>>();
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
    let zones = post(&server, "/api/zones", json!({"id":root.path(),"path":root.path()})).await;
    let tasks = post(&server, "/api/tasks", json!({"name":"Demo","chatName":"Launch name","agent":"pi","model":"default","thinking":"default","prompt":""})).await;
    let id = "native-named";
    native(&herdr, &root, id);
    create_chat(&server, zones["zones"][0]["id"].as_str().unwrap(), tasks["tasks"][0]["id"].as_str().unwrap()).await;
    let chat = herdr.chat_registration(id);
    let mut feed = common::sse::SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
    assert_eq!(feed.next_event("snapshot").await.json()["sessions"][0]["displayName"], "Launch name");
    for (name, expected) in [(json!("Temporary"), "Temporary"), (Value::Null, "Launch name"), (json!("Last known"), "Last known")] {
        assert_eq!(chat.event(server.addr(), "heartbeat", Some(json!({"sessionName":name}))).await.status, 200);
        let history = get(&server, "/api/chats/history").await;
        assert_eq!(history["sessions"][0]["title"], "Launch name");
        assert_eq!(history["sessions"][0]["records"][0]["displayName"], expected);
        assert_eq!(history["sessions"][0]["records"][0]["launchTitle"], "Launch name");
    }
    clear(&server, &chat).await;
    herdr.set_behavior(json!({"native_session":{"agent":"pi","source":"herdr:pi","kind":"id","value":id},
        "native_cwd":root.path(),"session_name":"Reported at Resume"}));
    let result = post(&server, "/api/chats/resume", chat.selection(id, "pi")).await;
    assert_eq!(result["outcome"], "restored");
    let history = get(&server, "/api/chats/history").await;
    assert_eq!(history["sessions"][0]["title"], "Launch name");
    assert_eq!(history["sessions"][0]["records"][0]["displayName"], "Reported at Resume");
    let mut current = common::sse::SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
    assert_eq!(current.next_event("snapshot").await.json()["sessions"][0]["displayName"], "Reported at Resume");
    let calls = herdr.calls();
    let labels: Vec<_> = calls.iter().filter(|call| call["kind"] == "tab_create").map(|call| call["label"].as_str().unwrap()).collect();
    assert_eq!(labels, ["Launch name", "Last known"]);
}

#[tokio::test]
async fn ah19_normal_launch_and_connect_keep_identity_without_location() {
    let root = TempDir::new("normal collection identities");
    let herdr = HerdrFixture::new("normal-collection-identities");
    let mut config = config(&root, &herdr);
    config.agent_host.implementations.get_mut("tui").unwrap().config.insert("workspace_name".into(), "other".into());
    let server = start(&config).await;
    std::fs::write(herdr.path().join("launch_endpoint.txt"), server.addr().to_string()).unwrap();
    let zones = post(&server, "/api/zones", json!({"id": root.path(), "path":root.path()})).await;
    let zone = zones["zones"][0]["id"].as_str().unwrap();
    let tasks = post(&server, "/api/tasks", json!({"name":"Same name","chatName":"Same name","agent":"pi","model":"default","thinking":"default","prompt":""})).await;
    let task = tasks["tasks"][0]["id"].as_str().unwrap();
    native(&herdr, &root, "native-full-001");
    create_chat(&server, zone, task).await;
    let first = herdr.chat_registration("native-full-001");
    let history = wait_identities(&server, &[&first.chat_id]).await;
    let group = &history["sessions"][0];
    assert_eq!(group["title"], "Same name");
    for key in ["cwd", "sourceTaskId", "launchOptions", "nameFromZone", "originalWorkspaceId"] {
        assert!(group.get(key).is_none(), "unexpected group field {key}");
    }
    assert_eq!(group["records"].as_array().unwrap().len(), 1);
    let record = &group["records"][0];
    assert_eq!(record["sourceTaskId"], task);
    assert_eq!(record["launchOptions"]["chatNameRule"], "Same name");
    assert_eq!(record["launchOptions"]["zoneId"], zone);
    assert_eq!(record["launchOptions"]["input"], "test");
    let memo = common::request_json_over_tcp(server.addr(), "PUT", "/api/chats/history/memo",
        Some(&json!({"chatId":first.chat_id,"memo":"  shared note\n第二行  "}).to_string())).await;
    assert_eq!(memo.status, 200, "{}", memo.body);
    let external = register(&server, &root, "other-native-same-title").await;
    native(&herdr, &root, "native-full-002");
    create_chat(&server, zone, task).await;
    let second = herdr.chat_registration("native-full-002");
    let mut ids = [&*first.chat_id, &*second.chat_id, &*external.chat_id];
    ids.sort_unstable();
    for credentials in [&first, &second, &external] { clear(&server, credentials).await; }
    let fork = ChatCredentials::register(server.addr(), "managed-fork", json!({
        "agentType":"pi","sessionName":"Fork title","cwd":root.path(),
        "forkSources":[{"kind":"fork","sessionId":"managed-fork","parentSessionId":"native-full-001"}]
    })).await;
    assert_eq!(fork.chat_id, first.chat_id);
    clear(&server, &fork).await;
    let before = wait_identities(&server, &ids).await;
    let disk = common::history_snapshot(&config.data_directory);
    let managed = disk["chats"].as_array().unwrap().iter().find(|chat| chat["chatId"] == first.chat_id).unwrap();
    let manual = disk["chats"].as_array().unwrap().iter().find(|chat| chat["chatId"] == external.chat_id).unwrap();
    assert_eq!(managed["title"], "Same name");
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
        if row["chatId"] == first.chat_id { assert_eq!(row["memo"], "  shared note\n第二行  "); }
        else { assert!(row.get("memo").is_none()); }
        assert!(row["records"][0].get("originalWorkspaceId").is_none());
        assert_eq!(row["records"][0]["sessionId"], if row["chatId"] == second.chat_id { "native-full-002" } else if row["chatId"] == external.chat_id { "other-native-same-title" } else { "native-full-001" });
        assert_eq!(row["title"], "Same name");
        assert_eq!(row["records"][0]["cwd"], json!(root.path()));
        assert_eq!(row["agentType"], "pi");
        if row["chatId"] == first.chat_id {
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
        let title = if row["chatId"] == external.chat_id { "sessionName" } else { "launchTitle" };
        assert_eq!(row["records"][0][title], "Same name");
    }
    let restored = post(&server, "/api/chats/resume", second.selection("native-full-002", "pi")).await;
    assert_eq!(restored["outcome"], "restored");
    assert_eq!(restored["fallback"], false);
    assert_eq!(herdr.tabs().last().unwrap()["workspace"], "w-target");
    assert_eq!(get(&server, "/api/chats/history").await, after);
}

// AH19: a failed offline import must preserve the source and allow an explicit
// retry. Resume uses the selected session's own launch facts after restart.
#[tokio::test]
async fn ah19_restarts_after_blocked_migration_without_losing_native_facts() {
    let root = TempDir::new("AH19 history migration");
    let herdr = HerdrFixture::new("AH19 deployment default");
    let mut config = config(&root, &herdr);
    config.agent_host.implementations.get_mut("tui").unwrap().config.insert("workspace_name".into(), "other".into());
    common::seed_history(&config.data_directory, json!({"version":1,"chats":[],"sessions":[]}));
    let path = config.data_directory.join("session-history.json");
    config.suites.directory = root.path().join("suites");
    config.suites.generated_directory = root.path().join("generated");
    let package = common::write_suite(&config.suites.directory, "chosen", json!({
        "name":"Chosen","harness":"pi","extensions":[],"skills":[],"prompts":[],"codemode":"only"
    }));
    std::fs::write(package.join("mcp.json"), r#"{"mcpServers":{}}"#).unwrap();
    let clean = json!({"version":1,"chats":[{"chatId":"group","firstRecordedAt":1,"memo":"keep memo",
        "root":{"agentType":"pi","sessionId":"root"}}],"sessions":[{
        "agentType":"pi","sessionId":"child","chatId":"group","firstRecordedAt":2,"cwd":root.path(),
        "sessionName":"child title","sourceTaskId":"task-id","launchOptions":{
            "agent":"pi","taskType":"normal","role":"standalone","zoneId":"test/zone","suite":"chosen",
            "sendInitialMessage":false,"input":"  original\ninput  ","origin":{"kind":"delegation","id":"link"},
            "trigger":{"model":"default","thinking":"default","prompt":"fixed prompt"}}}]});
    let bytes = serde_json::to_vec(&clean).unwrap();
    std::fs::write(&path, &bytes).unwrap();
    let import = || std::process::Command::new(env!("CARGO_BIN_EXE_import-chat-history"))
        .arg("--data-directory").arg(&config.data_directory)
        .current_dir(root.path()).output().expect("run offline history import");
    let empty = common::history_snapshot(&config.data_directory);
    let blocked = common::HistoryWriteBlock::new(&config.data_directory);
    assert!(!import().status.success());
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    drop(blocked);
    assert_eq!(common::history_snapshot(&config.data_directory), empty);
    let imported = import();
    assert!(imported.status.success(), "{}", String::from_utf8_lossy(&imported.stderr));
    assert!(!path.exists());
    let server = start(&config).await;
    let after = get(&server, "/api/chats/history").await;
    assert_eq!(common::history_snapshot(&config.data_directory), clean);
    assert_eq!(after["sessions"][0]["records"][0]["launchOptions"]["suite"], "chosen");
    drop(server);
    let server = start(&config).await;
    assert_eq!(get(&server, "/api/chats/history").await, after);
    assert_eq!(common::history_snapshot(&config.data_directory), clean);
    native(&herdr, &root, "child");
    let result = post(&server, "/api/chats/resume", chat_selection("group", "child", "pi")).await;
    assert_eq!(result["outcome"], "restored");
    assert_eq!(herdr.tabs()[0]["workspace"], "w-other");
    assert_eq!(herdr.chat_registration("child").chat_id, "group");
}

// A temporary read failure must not launch anything. Once restored, the root's
// display agent must not override the selected native session's identity.
#[tokio::test]
async fn migrated_history_remains_readable_and_resumable_without_rewriting() {
    let root = TempDir::new("migrated history format");
    let herdr = HerdrFixture::new("migrated-history-format");
    let config = config(&root, &herdr);
    common::seed_history(&config.data_directory, json!({"version":1,
        "chats":[{"chatId":"migrated-chat","firstRecordedAt":123,"memo":"Before save",
            "root":{"agentType":"omp","sessionId":"unregistered-root"},"title":"Independent group name"
        }],
        "sessions":[
            {"chatId":"migrated-chat","sessionId":"legacy-native-001","sessionName":"Legacy","agentType":"pi","cwd":root.path(),"firstRecordedAt":123},
            {"chatId":"migrated-chat","sessionId":"legacy-native-002","sessionName":"Different title","agentType":"omp",
                "cwd":"C:/fork","firstRecordedAt":124}
        ]
    }));
    let migrated = common::history_snapshot(&config.data_directory);
    let server = start(&config).await;
    let selection = chat_selection("migrated-chat", "legacy-native-001", "pi");
    let db = rusqlite::Connection::open(config.data_directory.join("herdr-bot.db")).unwrap();
    db.execute_batch("ALTER TABLE sessions RENAME TO unavailable_sessions").unwrap();
    let rejected = post_json_over_tcp(server.addr(), "/api/chats/resume", &selection.to_string()).await;
    assert_eq!(rejected.status, 500, "{}", rejected.body);
    assert_eq!(serde_json::from_str::<Value>(&rejected.body).unwrap()["code"], "history-unreadable");
    assert!(herdr.calls().is_empty());
    db.execute_batch("ALTER TABLE unavailable_sessions RENAME TO sessions").unwrap();
    assert_eq!(common::history_snapshot(&config.data_directory), migrated);
    let before = wait_identities(&server, &["migrated-chat"]).await;
    let group = &before["sessions"][0];
    assert_eq!(group["title"], "Independent group name");
    assert_eq!(group["agentType"], "omp");
    assert_eq!(group["root"]["sessionId"], "unregistered-root");
    for key in ["cwd", "sourceTaskId", "launchOptions", "nameFromZone"] {
        assert!(group.get(key).is_none(), "unexpected group field {key}");
    }
    assert_eq!(group["records"].as_array().unwrap().len(), 2);
    assert_eq!(group["records"][0]["sessionName"], "Legacy");
    assert_eq!(group["records"][0]["agentType"], "pi");
    assert_eq!(group["records"][0]["cwd"], json!(root.path()));
    assert_eq!(group["records"][1]["sessionName"], "Different title");
    for record in group["records"].as_array().unwrap() {
        for field in ["originalWorkspaceId", "originalWorkspaceName", "sourceTaskId", "launchOptions"] {
            assert!(record.get(field).is_none(), "record must not inherit {field}");
        }
    }
    native(&herdr, &root, "legacy-native-001");
    let result = post(&server, "/api/chats/resume", selection).await;
    assert_eq!(result["outcome"], "restored");
    assert_eq!(result["fallback"], false);
    assert_eq!(herdr.chat_registration("legacy-native-001").chat_id, "migrated-chat");
    assert_eq!(herdr.tabs()[0]["workspace"], "w-target");
    let calls = herdr.calls();
    let tab = calls.iter().find(|call| call["kind"] == "tab_create").unwrap();
    assert_eq!(tab["label"], "Legacy");
    assert_eq!(common::history_snapshot(&config.data_directory), migrated);
    let memo = json!({"chatId":"migrated-chat","memo":"After save"});
    let response = common::request_json_over_tcp(server.addr(), "PUT", "/api/chats/history/memo", Some(&memo.to_string())).await;
    assert_eq!(response.status, 200, "{}", response.body);
    drop(server);
    let server = start(&config).await;
    let mut expected = before;
    expected["sessions"][0]["memo"] = json!("After save");
    assert_eq!(wait_identities(&server, &["migrated-chat"]).await, expected);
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
    let chat = ChatCredentials::register(server.addr(), "native-full-001", json!({
        "cwd":root.path(),"agentType":"pi","sessionFile":file
    })).await;
    herdr.set_workspaces(json!([{"workspace_id":"w-original","label":"Saved original"},{"workspace_id":"w-target","label":"bot-playground"}]));
    let reference = json!({"agent":"pi","source":"herdr:pi","kind":"path","value":file});
    herdr.set_behavior(json!({"native_session":reference,"agents":[{"agent":"pi","name":"live","workspace_id":"w-elsewhere","tab_id":"t-live","pane_id":"p-live","agent_session":reference}]}));
    clear(&server, &chat).await;
    let saved = common::history_snapshot(&config.data_directory);
    let result = post(&server, "/api/chats/resume", chat.selection("native-full-001", "pi")).await;
    assert_eq!(result["outcome"], "restored");
    assert_eq!(herdr.tabs()[0]["workspace"], "w-target");
    assert_ne!(herdr.tabs()[0]["pane_id"], "p-live");
    assert_eq!(herdr.tabs().len(), 1);
    assert!(!herdr.calls().iter().any(|c| c["kind"] == "agent_list"));
    drop(server);
    let server = start(&config).await;
    assert_eq!(get(&server, "/api/chats/history").await["total"], 1);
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
        let chat = register(&server, &root, "native-full-001").await;
        clear(&server, &chat).await;
        native(&herdr, &root, "native-full-001");
        let mut rows = vec![json!({"workspace_id":"w-target","label":"bot-playground"})];
        match fault {
            "command" => herdr.set_behavior(json!({"fail_workspace_list":true})),
            "missing-id" => rows.push(json!({"label":"unknown ID"})),
            "missing-name" => rows.push(json!({"workspace_id":"unrelated"})),
            _ => unreachable!(),
        }
        herdr.set_workspaces(json!(rows));
        let before = get(&server, "/api/chats/history").await;
        let saved = common::history_snapshot(&config.data_directory);
        let before_resume = herdr.calls().len();
        let reply = post_json_over_tcp(server.addr(), "/api/chats/resume", &chat.selection("native-full-001", "pi").to_string()).await;
        assert_eq!(reply.status, 502, "{fault}: {}", reply.body);
        let result: Value = serde_json::from_str(&reply.body).unwrap();
        assert_eq!(result["outcome"], "failed");
        assert_eq!(result["stage"], "workspace");
        assert_eq!(result["code"], "workspace-query-failed");
        assert_eq!(herdr.calls()[before_resume..].iter().map(|c| c["kind"].as_str().unwrap()).collect::<Vec<_>>(), ["workspace_list"]);
        assert!(herdr.tabs().is_empty());
        assert!(before["sessions"][0]["records"][0].get("originalWorkspaceId").is_none());
        assert_eq!(get(&server, "/api/chats/history").await, before);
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
    let chat = register(&server, &root, "native-full-001").await;
    clear(&server, &chat).await;
    herdr.set_workspaces(json!([
        {"workspace_id":"w-target","label":"bot-playground"},
        {"workspace_id":"w-replacement","label":"Former original","focused":true}
    ]));
    native(&herdr, &root, "native-full-001");
    let before = get(&server, "/api/chats/history").await;
    let saved = common::history_snapshot(&config.data_directory);
    let result = post(&server, "/api/chats/resume", chat.selection("native-full-001", "pi")).await;
    assert_eq!(result["outcome"], "restored");
    assert_eq!(result["fallback"], false);
    assert_eq!(result["message"], "未记录会话环境配置，已使用默认环境恢复。");
    assert_eq!(herdr.tabs()[0]["workspace"], "w-target");
    assert_eq!(get(&server, "/api/chats/history").await, before);
    assert_eq!(common::history_snapshot(&config.data_directory), saved);
    drop(server);
    let server = start(&config).await;
    assert_eq!(get(&server, "/api/chats/history").await["total"], 1);
}

#[tokio::test]
async fn ah19_connect_history_uses_cwd_for_placement_after_restart() {
    let root = TempDir::new("history original workspace");
    let herdr = HerdrFixture::new("history-original-workspace");
    let config = config(&root, &herdr);
    let server = start(&config).await;
    let chat = register(&server, &root, "native-full-001").await;
    let other = register(&server, &root, "other-native-same-title").await;
    clear(&server, &chat).await;
    clear(&server, &other).await;
    drop(server);
    let server = start(&config).await;
    let all = get(&server, "/api/chats/history").await;
    assert_eq!(all["total"], 2);
    for credentials in [&chat, &other] {
        let row = all["sessions"].as_array().unwrap().iter().find(|row| row["chatId"] == credentials.chat_id).unwrap();
        assert!(row["records"][0].get("originalWorkspaceId").is_none());
        assert_eq!(row["records"][0]["sessionId"], if credentials.chat_id == chat.chat_id { "native-full-001" } else { "other-native-same-title" });
    }
    herdr.set_workspaces(json!([
        {"workspace_id":"w-other","label":"Renamed original"},
        {"workspace_id":"w-same-label","label":root.path().file_name().unwrap().to_str().unwrap()}
    ]));
    native(&herdr, &root, "native-full-001");
    let before = get(&server, "/api/chats/history").await;
    let saved = common::history_snapshot(&config.data_directory);
    let result = post(&server, "/api/chats/resume", chat.selection("native-full-001", "pi")).await;
    assert_eq!(result["outcome"], "restored");
    assert_eq!(result["fallback"], false);
    assert_eq!(herdr.tabs()[0]["workspace"], "w-same-label");
    assert_eq!(get(&server, "/api/chats/history").await, before);
    assert_eq!(common::history_snapshot(&config.data_directory), saved);
}
