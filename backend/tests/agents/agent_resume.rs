//! Approved seams S2 HTTP and S3 real CLI boundary; no internal matching mocks.
#[path = "../common/mod.rs"]
mod common;
use std::{path::Path, sync::Arc};
use common::{AgentCredentials, HerdrFixture, TempDir, TestServer, agent_selection, get_over_tcp, post_json_over_tcp};
use pi_argonauts::{PowerOff, PowerOffFailure};
use serde_json::{Value, json};
struct NeverPowerOff;
impl PowerOff for NeverPowerOff {
    fn power_off(&self) -> Result<(), PowerOffFailure> { panic!("resume must not power off") }
}
fn config(root: &TempDir, herdr: &HerdrFixture) -> pi_argonauts::Config {
    let mut config = common::config(Path::new("unused.bat"), root.path());
    config.agent_host = crate::common::tui(herdr.executable());
    config
}
fn history(config: &pi_argonauts::Config, cwd: &Path, kind: &str, id: &str, file: Option<&Path>) {
    common::seed_history(&config.data_directory, json!({"version":1,
        "agents":[{"agentId":"history-agent","firstRecordedAt":123}],
        "sessions":[{"agentId":"history-agent","sessionId":id,"sessionName":"Same name","harness":kind,"cwd":cwd,"firstRecordedAt":123,"sessionFile":file}]
    }));
}
fn herdr_agent(kind: &str, reference_kind: &str, value: &str, workspace: &str, tab: &str, pane: &str) -> Value {
    json!({"agent":kind,"name":"same-name","cwd":"C:/same cwd","agent_status":"working",
        "workspace_id":workspace,"tab_id":tab,"pane_id":pane,"focused":false,
        "agent_session":{"agent":kind,"source":format!("herdr:{kind}"),"kind":reference_kind,"value":value}})
}
// An OMP title precedes the exact session header. A matching ID can be
// observed as an ID or a path, but a different loaded ID cannot be admitted.
#[tokio::test]
async fn identity_expressions_match_only_the_same_native_conversation() {
    for (observed_as_path, candidate) in [(false,"native-one"), (false,"different-native"), (true,"native-one"), (true,"different-native")] {
        let root = TempDir::new("resume-expressions");
        let herdr = HerdrFixture::new("resume-expressions");
        let config = config(&root, &herdr);
        let native = root.path().join("omp.jsonl");
        let write_native = |file: &Path, id| std::fs::write(file, format!("{{\"type\":\"title\",\"title\":\"Same name\"}}\n{}\n", json!({"type":"session","id":id,"cwd":root.path()}))).unwrap();
        write_native(&native, "native-one");
        let selected = "native-one";
        history(&config, root.path(), "omp", selected, observed_as_path.then_some(native.as_path()));
        let reference = if observed_as_path {
            let observed_file = if candidate == selected { native } else {
                let other = root.path().join("other.jsonl");
                write_native(&other, candidate);
                other
            };
            json!({"agent":"omp","source":"herdr:omp","kind":"path","value":observed_file})
        } else { json!({"agent":"omp","source":"herdr:omp","kind":"id","value":candidate}) };
        herdr.set_behavior(json!({"native_session":reference}));
        let server = start_tui(&config).await;
        let reply = resume(&server, selected, "omp").await;
        let body: Value = serde_json::from_str(&reply.body).unwrap();
        let calls = herdr.calls();
        assert_eq!(calls.iter().filter(|c| c["kind"] == "agent_start").count(), 1);
        if candidate == "native-one" {
            assert_eq!(reply.status, 200, "{body}");
            assert_eq!(body["outcome"], "restored");
            assert_eq!(herdr.agent_registration(candidate).agent_id, "history-agent");
        } else {
            assert_eq!(reply.status, 502, "{body}");
            assert_eq!(body["outcome"], "failed");
            assert_eq!(body["stage"], "confirm");
            assert_eq!(body["code"], "native-session-mismatch");
            assert!(!calls.iter().any(|c| c["kind"] == "agent_focus"));
        }
        assert!(!calls.iter().any(|c| c["kind"] == "agent_list"));
    }
}

async fn request_resume(addr: std::net::SocketAddr, selection: Value) -> common::HttpResponse {
    post_json_over_tcp(addr, "/api/agents/resume", &selection.to_string()).await
}
async fn resume(server: &TestServer, id: &str, kind: &str) -> common::HttpResponse {
    request_resume(server.addr(), agent_selection("history-agent", id, kind)).await
}
async fn start_tui(config: &pi_argonauts::Config) -> TestServer {
    let server = TestServer::start_app(pi_argonauts::app_with_power_off(config, Arc::new(NeverPowerOff))).await;
    std::fs::write(crate::common::host_executable(config).with_file_name("launch_endpoint.txt"), server.addr().to_string()).unwrap();
    server
}
fn assert_connect_only(start: &Value, kind: &str, reference: Value) {
    let catalog: toml::Value = toml::from_str(&std::fs::read_to_string(common::test_metadata_file()).unwrap()).unwrap();
    let id = format!("{kind}-connect-argo");
    let connect = catalog["extensions"].as_array().unwrap().iter().find(|entry| entry["id"].as_str() == Some(id.as_str())).unwrap();
    assert_eq!(start["args"], json!(["--extension", connect["entrypoint"].as_str().unwrap(),
        if kind == "pi" { "--session" } else { "--resume" }, reference]));
}
// Placement failures must stop before creation. A failed focus may leave one
// registered start, but must not return success or launch a replacement.
#[tokio::test]
async fn query_and_focus_failures_never_report_success_or_start_copies() {
    for (fault,stage,code) in [
        ("unavailable","workspace","workspace-query-failed"),
        ("fail_workspace_list","workspace","workspace-query-failed"),
        ("malformed","workspace","workspace-query-failed"),
        ("fail_agent_focus","focus","herdr-command-failed"),
        ("unconfirmed_focus","focus","herdr-command-failed"),
    ] {
        let root = TempDir::new("resume-failures");
        let herdr = HerdrFixture::new("resume-failures");
        let mut config = config(&root,&herdr);
        common::seed_history(&config.data_directory, json!({"version":1,
            "agents":[{"agentId":"history-agent","firstRecordedAt":123}],
            "sessions":[{"agentId":"history-agent","sessionId":"native-one","harness":"pi","cwd":root.path(),"firstRecordedAt":123}]
        }));
        let mut behavior = json!({"native_session":{"agent":"pi","source":"herdr:pi","kind":"id","value":"native-one"}});
        match fault {
            "malformed" => herdr.set_workspaces(json!({"label":"not an inventory array"})),
            "unavailable" => config.agent_host = crate::common::tui(&root.path().join("does-not-exist.exe")),
            _ => behavior[fault] = json!(true),
        }
        herdr.set_behavior(behavior);
        let server = start_tui(&config).await;
        let reply = resume(&server,"native-one", "pi").await;
        assert_eq!(reply.status,502,"{fault}: {}",reply.body);
        let body: Value = serde_json::from_str(&reply.body).unwrap();
        assert_eq!(body["outcome"],"failed");
        assert_eq!(body["stage"],stage);
        assert_eq!(body["code"],code);
        let calls = herdr.calls();
        assert!(!calls.iter().any(|c| matches!(c["kind"].as_str(), Some("agent_list" | "agent_input" | "agent_prompt"))));
        if stage == "workspace" {
            let detail = body["detail"].as_str().unwrap();
            assert!(detail.contains("无法查询") && detail.contains("Herdr TUI Workspace"), "{body}");
            assert_eq!(body["message"], format!("恢复失败，{detail}"));
            assert_eq!(calls.len(), usize::from(fault != "unavailable"));
            assert!(calls.iter().all(|c| c["kind"] == "workspace_list"));
        }
        assert_eq!(herdr.tabs().len(), usize::from(stage == "focus"));
        assert_eq!(calls.iter().filter(|c| c["kind"] == "agent_start").count(), usize::from(stage == "focus"));
    }
}

// P23: an independent HTTP caller cannot override any execution authority.
// A genuine target exists so silently accepting an override would be observable.
#[tokio::test]
async fn client_can_only_select_history_not_supply_execution_content() {
    let root = TempDir::new("resume-client-authority");
    let herdr = HerdrFixture::new("resume-client-authority");
    let config = config(&root,&herdr);
    history(&config, root.path(), "pi","native-one",None);
    herdr.set_behavior(json!({"native_session":{"agent":"pi","source":"herdr:pi","kind":"id","value":"native-one"}}));
    let server = start_tui(&config).await;
    for (field,value) in [
        ("sourceTaskId",json!("attacker-source")), ("taskId",json!("attacker-current-task")),
        ("extensions",json!(["C:/evil-extension.ts"])), ("entrypoint",json!("C:/evil-extension.ts")),
        ("envConfig",json!({"extensions":["attacker-extension"]})),
        ("executable",json!("evil.exe")), ("command",json!("Write-Output injected")),
        ("args",json!(["--eval","evil"])), ("sessionFile",json!("C:/evil.jsonl")),
        ("nativeId",json!("different")), ("input",json!("injected prompt")), ("cwd",json!("C:/evil")),
    ] {
        let mut body = agent_selection("history-agent", "native-one", "pi");
        body[field] = value;
        let reply = request_resume(server.addr(), body).await;
        assert_eq!(reply.status,422,"field {field}: {}",reply.body);
    }
    for body in [json!({"sessionId":"native-one"}), json!({"agentId":"history-agent","sessionId":"native-one"}),
        json!({"agentId":"history-agent","harness":"pi"})] {
        let reply = request_resume(server.addr(), body).await;
        assert_eq!(reply.status, 422, "{}", reply.body);
    }
    assert!(herdr.calls().is_empty());
    assert!(herdr.tabs().is_empty());
    let reply = resume(&server,"native-one", "pi").await;
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(herdr.agent_registration("native-one").agent_id, "history-agent");
}

#[tokio::test]
async fn session_identity_fork_groups_resume_loads_each_selected_record_and_rejects_cross_agent_or_harness_selection() {
    let root = TempDir::new("resume-record-selection");
    let herdr = HerdrFixture::new("resume-record-selection");
    let config = config(&root, &herdr);
    let selections = [("omp", "native-shared", "older-omp.jsonl"), ("pi", "native-shared", "pi.jsonl"), ("omp", "native-other", "newer-omp.jsonl")];
    let mut records: Vec<_> = selections.iter().enumerate().map(|(index, (harness, session, name))| {
        let file = root.path().join(name);
        std::fs::write(&file, format!("{}\n", json!({"type":"session","id":session,"cwd":root.path()}))).unwrap();
        json!({"agentId":"history-agent","sessionId":session,"harness":harness,"cwd":root.path(),"sessionFile":file,"firstRecordedAt":index+1})
    }).collect();
    records.push(json!({"agentId":"different-agent","sessionId":"foreign","harness":"pi","firstRecordedAt":2}));
    common::seed_history(&config.data_directory, json!({"version":1,"sessions":records,
        "agents":[{"agentId":"history-agent","firstRecordedAt":1},{"agentId":"different-agent","firstRecordedAt":2}]
    }));
    let original = common::history_snapshot(&config.data_directory);
    let server = start_tui(&config).await;
    let history = get_over_tcp(server.addr(), "/api/agents/history").await;
    assert_eq!(history.status, 200, "{}", history.body);
    let view: Value = serde_json::from_str(&history.body).unwrap();
    let agent = view["sessions"].as_array().unwrap().iter().find(|agent| agent["agentId"] == "history-agent").unwrap();
    assert_eq!(agent["records"].as_array().unwrap().len(), selections.len());
    for (agent, id, kind) in [("history-agent", "foreign", "pi"), ("different-agent", "native-shared", "pi"),
        ("history-agent", "native-other", "pi"), ("unknown", "native-shared", "omp")] {
        let reply = request_resume(server.addr(), agent_selection(agent, id, kind)).await;
        assert_eq!(reply.status, 404, "{}", reply.body);
        assert_eq!(serde_json::from_str::<Value>(&reply.body).unwrap()["code"], "unknown-agent");
    }
    let invalid_harness = request_resume(server.addr(), agent_selection("history-agent", "native-shared", "unsupported")).await;
    assert_eq!(invalid_harness.status, 400);
    assert_eq!(serde_json::from_str::<Value>(&invalid_harness.body).unwrap()["code"], "unsupported-harness");
    assert!(herdr.calls().is_empty());
    for (index, (kind, id, name)) in selections.into_iter().enumerate() {
        let file = root.path().join(name);
        herdr.set_behavior(json!({"native_session":{"agent":kind,"source":format!("herdr:{kind}"),"kind":"path","value":file}}));
        let reply = resume(&server, id, kind).await;
        assert_eq!(reply.status, 200, "{}", reply.body);
        assert_eq!(serde_json::from_str::<Value>(&reply.body).unwrap()["outcome"], "restored");
        let calls = herdr.calls();
        let starts: Vec<_> = calls.iter().filter(|c| c["kind"] == "agent_start").collect();
        assert_eq!(starts.len(), index+1);
        assert_connect_only(starts[index], kind, json!(file));
        let credentials = herdr.agent_registration(id);
        assert_eq!(credentials.agent_id, "history-agent");
        assert_eq!(credentials.event(server.addr(), "unregister", None).await.status, 200);
    }
    let corrupt = format!("{}\n", json!({"type":"session","id":"foreign","cwd":root.path()}));
    let corrupt_path = root.path().join("older-omp.jsonl");
    std::fs::write(&corrupt_path, &corrupt).unwrap();
    let before = herdr.calls().len();
    let reply = resume(&server, "native-shared", "omp").await;
    assert_eq!(reply.status, 502, "{}", reply.body);
    assert_eq!(serde_json::from_str::<Value>(&reply.body).unwrap()["code"], "native-session-mismatch");
    assert_eq!(herdr.calls().len(), before, "cannot select another record after a header conflict");
    assert_eq!(std::fs::read_to_string(corrupt_path).unwrap(), corrupt);
    assert_eq!(common::history_snapshot(&config.data_directory), original);
}

// The newly launched pane's authoritative reference cannot be replaced by an
// unmanaged matching candidate. Malformed native evidence must fail closed.
#[tokio::test]
async fn invalid_launched_identity_is_not_replaced_by_an_unmanaged_match() {
    for kind in ["pi", "omp"] {
        for fault in ["invalid-header", "wrong-id", "wrong-type", "file-conflict"] {
            let root = TempDir::new("resume-invalid-identity");
            let herdr = HerdrFixture::new("resume-invalid-identity");
            let config = config(&root, &herdr);
            history(&config, root.path(), kind, "native-one", None);
            let path = root.path().join("broken.jsonl");
            if fault == "invalid-header" { std::fs::write(&path, "not JSON\n").unwrap(); }
            if fault == "file-conflict" {
                std::fs::write(&path, format!("{}\n", json!({"type":"session","id":"other-id","cwd":root.path()}))).unwrap();
            }
            let matching = herdr_agent(kind, "id", "native-one", "w1", "w1:t1", "w1:p1");
            herdr.set_behavior(json!({"agents":[matching],"manual_launch_events":true}));
            let server = start_tui(&config).await;
            let address = server.addr();
            let first = tokio::spawn(request_resume(address, agent_selection("history-agent", "native-one", kind)));
            let started = herdr.path().join("started.jsonl");
            assert!(common::wait_until(std::time::Duration::from_secs(5), || !common::read_json_lines(&started).is_empty()).await);
            let records = common::read_json_lines(&started);
            let reported_kind = if fault != "wrong-type" { kind } else if kind == "pi" { "omp" } else { "pi" };
            let id = if fault == "wrong-id" { "other-id" } else { "native-one" };
            let file = matches!(fault, "file-conflict" | "invalid-header").then_some(path.as_path());
            let report = common::report_launch(&server, &herdr, reported_kind, records[0]["cwd"].as_str().unwrap(), id, file, "launch_identity").await;
            assert!(report.status >= 400, "{kind}/{fault}: {}", report.body);
            let reply = first.await.unwrap();
            assert_eq!(reply.status, 502, "{kind}/{fault}: {}", reply.body);
            let body: Value = serde_json::from_str(&reply.body).unwrap();
            assert_eq!(body["outcome"], "failed");
            assert_eq!(body["stage"], "confirm");
            assert!(!herdr.calls().iter().any(|c| matches!(c["kind"].as_str(), Some("agent_list" | "agent_focus"))));
            assert_eq!(herdr.tabs().len(), 1);
        }
    }
}

#[tokio::test]
async fn missing_selected_path_with_no_exact_id_fails_before_launch() {
    let root = TempDir::new("resume-missing-selected-path");
    let herdr = HerdrFixture::new("resume-missing-selected-path");
    let config = config(&root, &herdr);
    let missing = root.path().join("selected-missing.jsonl");
    let selected = missing.to_str().unwrap();
    history(&config, root.path(), "omp", selected, None);
    let server = start_tui(&config).await;
    let reply = resume(&server, selected, "omp").await;
    assert_eq!(reply.status, 502, "{}", reply.body);
    let body: Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(body["stage"], "session");
    assert_eq!(body["outcome"], "failed");
    assert!(herdr.calls().is_empty());
    assert!(herdr.tabs().is_empty());
}

#[tokio::test]
async fn session_identity_fork_groups_online_and_retained_offline_registration_block_until_authenticated_clear() {
    use common::sse::SseConnection;
    use pi_argonauts::{clock::ManualClock, sessions::SessionsState};
    use std::time::Duration;

    let root = TempDir::new("resume-registration-occupancy");
    let herdr = HerdrFixture::new("resume-registration-occupancy");
    let config = config(&root, &herdr);
    let clock = Arc::new(ManualClock::new());
    let sessions = Arc::new(SessionsState::with_policy_and_clock(config.sessions.policy(), clock.clone()));
    let (app, _) = pi_argonauts::app_with_state(&config, Arc::new(NeverPowerOff), sessions.clone());
    let server = TestServer::start_app(app).await;
    let addr = server.addr();
    std::fs::write(herdr.path().join("launch_endpoint.txt"), addr.to_string()).unwrap();
    let old = AgentCredentials::register(addr, "native-occupied", json!({"harness":"omp","cwd":root.path()})).await;
    let selection = old.selection("native-occupied", "omp");
    let reference = json!({"agent":"omp","source":"herdr:omp","kind":"id","value":"native-occupied"});
    herdr.set_behavior(json!({"native_session":reference,"error_agent_list":true,"agents":[herdr_agent("omp","id","native-occupied","old","old:t1","old:p1")]}));
    for online in [true, false] {
        if !online {
            clock.advance(Duration::from_secs(11));
            sessions.scan_expired().await;
        }
        let mut feed = SseConnection::open(addr, "/api/sessions/events", &[]).await;
        let snapshot: Value = feed.next_event("snapshot").await.json();
        assert_eq!(snapshot["sessions"][0]["agentId"], old.agent_id);
        assert_eq!(snapshot["sessions"][0]["online"], online);
        let reply = request_resume(addr, selection.clone()).await;
        assert_eq!(reply.status, 409, "{}", reply.body);
        let body: Value = serde_json::from_str(&reply.body).unwrap();
        assert_eq!(body["code"], "session-occupied");
        assert_eq!(body["message"], "此会话仍被占用，请结束接入或等待登记释放后再恢复。");
        assert!(herdr.calls().is_empty());
    }
    assert_eq!(old.event(addr, "unregister", None).await.status, 200);
    let reply = request_resume(addr, selection).await;
    assert_eq!(reply.status, 200, "{}", reply.body);
    let restored: Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(restored["outcome"], "restored");
    assert!(restored.get("target").is_none());
    let current = herdr.agent_registration("native-occupied");
    assert_eq!(current.agent_id, old.agent_id);
    assert!(current.token != old.token);
    assert_eq!(old.event(addr, "unregister", None).await.status, 401);
    assert_eq!(current.event(addr, "heartbeat", None).await.status, 200);
    assert_eq!(herdr.tabs().len(), 1);
    assert!(!herdr.calls().iter().any(|c| c["kind"] == "agent_list"));
}

// SQLite must reject competing owners and missing identity or group references.
// A rejected write must not authorize Resume under the attempted Agent.
#[tokio::test]
async fn session_identity_fork_groups_refuses_ambiguous_or_orphaned_history() {
    let root = TempDir::new("damaged resume ownership");
    let herdr = HerdrFixture::new("damaged resume ownership");
    let config = config(&root, &herdr);
    let file = root.path().join("selected.jsonl");
    std::fs::write(&file, format!("{}\n", json!({"type":"session","id":"reused-id","cwd":root.path()}))).unwrap();
    common::seed_history(&config.data_directory, json!({"version":1,
        "agents":[{"agentId":"history-agent","firstRecordedAt":1},{"agentId":"foreign-agent","firstRecordedAt":1}],
        "sessions":[{"agentId":"history-agent","sessionId":"reused-id","harness":"omp","cwd":root.path(),"sessionFile":file,"firstRecordedAt":1}]
    }));
    let before = common::history_snapshot(&config.data_directory);
    let db = rusqlite::Connection::open(config.data_directory.join("pi-argonauts.db")).unwrap();
    db.pragma_update(None, "foreign_keys", true).unwrap();
    for (statement, code) in [
        ("INSERT INTO sessions (harness, session_id, agent_id, first_recorded_at) VALUES ('omp','reused-id','foreign-agent',2)", rusqlite::ffi::SQLITE_CONSTRAINT_PRIMARYKEY),
        ("UPDATE sessions SET agent_id = 'missing-agent'", rusqlite::ffi::SQLITE_CONSTRAINT_FOREIGNKEY),
        ("UPDATE sessions SET harness = NULL", rusqlite::ffi::SQLITE_CONSTRAINT_NOTNULL),
    ] {
        let error = db.execute(statement, []).unwrap_err();
        assert_eq!(error.sqlite_error().unwrap().extended_code, code, "{statement}: {error}");
    }
    let server = start_tui(&config).await;
    for agent in ["foreign-agent", "missing-agent"] {
        let reply = request_resume(server.addr(), agent_selection(agent, "reused-id", "omp")).await;
        assert_eq!(reply.status, 404, "{}", reply.body);
        assert_eq!(serde_json::from_str::<Value>(&reply.body).unwrap()["code"], "unknown-agent");
    }
    assert!(herdr.calls().is_empty());
    assert_eq!(common::history_snapshot(&config.data_directory), before);
}

// A host-reported path can corroborate an exact ID, but the focus must go to
// the newly admitted pane even if two unmanaged panes report the same history.
#[tokio::test]
async fn native_path_matches_saved_id_and_focuses_only_the_admitted_pane() {
    let root = TempDir::new("resume-native-path");
    let herdr = HerdrFixture::new("resume-native-path");
    let config = config(&root, &herdr);
    history(&config, root.path(), "pi", "native-one", None);
    let native = root.path().join("native.jsonl");
    std::fs::write(&native, format!("{}\n", json!({"type":"session","id":"native-one","cwd":root.path()}))).unwrap();
    herdr.set_behavior(json!({"default_cwd":root.path(),"native_session":{"agent":"pi","source":"herdr:pi","kind":"path","value":native},"agents":[
        herdr_agent("pi", "id", "native-one", "w1", "w1:t1", "w1:p1"),
        herdr_agent("pi", "path", native.to_str().unwrap(), "w9", "w9:t4", "w9:p7")
    ]}));
    let server = start_tui(&config).await;
    let response = resume(&server, "native-one", "pi").await;
    assert_eq!(response.status, 200, "{}", response.body);
    let body: Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(body["outcome"], "restored");
    let tab = &herdr.tabs()[0];
    assert_eq!(body["stage"], "focused");
    let calls = herdr.calls();
    assert!(!calls.iter().any(|c| matches!(c["kind"].as_str(), Some("agent_list" | "agent_prompt" | "agent_input"))));
    let focuses: Vec<_> = calls.iter().filter(|c| c["kind"] == "agent_focus").collect();
    assert_eq!(focuses.len(), 1);
    assert_eq!(focuses[0]["argv"], json!(["tab","focus",tab["tab_id"]]));
    assert_eq!(serde_json::from_slice::<Value>(&std::fs::read(herdr.path().join("focused.json")).unwrap()).unwrap()["pane_id"], tab["pane_id"]);
    assert_eq!(herdr.agent_registration("native-one").agent_id, "history-agent");
    assert_eq!(herdr.tabs().len(), 1);
}

// Public HTTP + literal CLI evidence: cwd fallback must never manufacture a
// native identity, write historical metadata, or submit a continuation prompt.
#[tokio::test]
async fn ah20_unavailable_cwd_restores_exact_native_identity_in_configured_default_directory() {
    for kind in ["omp", "pi"] {
        for scenario in ["missing", "deleted", "file", "unproven-worktree", "wrong-identity", "invalid-actual-cwd", "dock"] {
            let root = TempDir::new("resume cwd fallback");
            let herdr = HerdrFixture::new("resume cwd fallback herdr");
            let mut config = config(&root, &herdr);
            config.agent_host.implementations.get_mut("tui").unwrap().config.insert("workspace_name".into(), "Configured default".into());
            config.tasks.storage_file = root.path().join("tasks.json");
            let old = root.path().join("deleted checkout");
            std::fs::create_dir(&old).unwrap();
            std::fs::remove_dir(&old).unwrap();
            if scenario == "file" { std::fs::write(&old, "not a directory").unwrap(); }
            let actual = root.path().join("global resume directory");
            std::fs::create_dir(&actual).unwrap();
            if scenario == "dock" {
                config.docks.registry_file = root.path().join("docks.json");
                std::fs::write(&config.docks.registry_file, json!({"docks":[
                    {"id":"default/Configured default","path":actual},
                    {"id":"default/bot-playground","path":root.path()}
                ]}).to_string()).unwrap();
            } else {
                config.sessions.default_resume_directory = Some(actual.clone());
            }
            let native = root.path().join("original native.jsonl");
            let native_bytes = format!("{}\n", json!({"type":"session","version":3,"id":"native-fallback-exact","cwd":old}));
            std::fs::write(&native, &native_bytes).unwrap();
            common::seed_history(&config.data_directory, json!({"version":1,
                "agents":[{"agentId":"history-agent","memo":"preserve unchanged","firstRecordedAt":123}],
                "sessions":[{"agentId":"history-agent","sessionId":"native-fallback-exact","sessionName":"Fallback Agent","harness":kind,
                    "cwd":if scenario == "missing" { Value::Null } else { json!(old) },"sessionFile":native,"firstRecordedAt":123}]
            }));
            let before = common::history_snapshot(&config.data_directory);
            herdr.set_workspaces(json!([
                {"workspace_id":"w-original","label":"Original workspace","cwd":root.path(),"worktree":{"checkout_path":root.path().join("different checkout"),"repo_root":root.path()}},
                {"workspace_id":"w-default","label":"Configured default"},
                {"workspace_id":"w-decoy","label":"bot-playground","focused":true}
            ]));
            let mut behavior = json!({"default_cwd":root.path(),"native_session":{"agent":kind,"source":format!("herdr:{kind}"),"kind":"path","value":native}});
            if scenario == "wrong-identity" { behavior["native_session"] = json!({"agent":kind,"source":format!("herdr:{kind}"),"kind":"id","value":"different-native"}); }
            if scenario == "invalid-actual-cwd" { behavior["foreground_cwd"] = json!(root.path().join("missing actual cwd")); }
            herdr.set_behavior(behavior);
            let server = start_tui(&config).await;
            let response = resume(&server, "native-fallback-exact", kind).await;
            let body: Value = serde_json::from_str(&response.body).unwrap();
            let calls = herdr.calls();
            let tab = calls.iter().find(|c| c["kind"] == "tab_create").unwrap();
            assert_eq!(tab["workspace"], "w-default", "{kind}/{scenario}: {body}");
            assert!(tab["argv"].as_array().unwrap().windows(2).any(|pair| pair == [json!("--cwd"), json!(actual)]));
            let start = calls.iter().find(|c| c["kind"] == "agent_start").unwrap();
            assert_connect_only(start, kind, json!(native));
            assert!(!calls.iter().any(|c| c["kind"] == "agent_prompt"));
            assert_eq!(common::history_snapshot(&config.data_directory), before);
            assert_eq!(std::fs::read(&native).unwrap(), native_bytes.as_bytes());
            if scenario == "invalid-actual-cwd" {
                assert_eq!(response.status, 502, "{body}");
                assert_eq!(body["outcome"], "unconfirmed");
                assert_eq!(body["admissionTimedOut"], true);
                assert!(!calls.iter().any(|c| c["kind"] == "agent_focus"));
            } else if scenario == "wrong-identity" {
                assert_eq!(response.status, 502, "{kind}/{scenario}: {body}");
                assert_eq!(body["outcome"], "failed");
                let message = body["message"].as_str().unwrap();
                assert!(message.starts_with("恢复失败，") && !message.contains("已恢复") && !message.contains("已在"), "{body}");
                assert!(!calls.iter().any(|c| c["kind"] == "agent_focus"));
            } else {
                assert_eq!(response.status, 200, "{kind}/{scenario}: {body}");
                assert_eq!(body["outcome"], "restored");
                assert_eq!(body["sessionId"], "native-fallback-exact");
                assert_eq!(herdr.agent_registration("native-fallback-exact").agent_id, "history-agent");
                let actual_cwd = body["actualCwd"].as_str().unwrap();
                assert!(common::same_path(Path::new(actual_cwd), &actual));
                let source = if scenario == "dock" { "默认 Dock 绑定目录" } else { "全局缺省恢复目录" };
                assert_eq!(body["message"], format!("原工作目录不可用，已在{source} `{actual_cwd}` 恢复。未记录会话环境配置，使用了默认环境。"));
                let started = common::read_json_lines(&herdr.path().join("started.jsonl"));
                assert!(common::same_path(Path::new(started[0]["actual_cwd"].as_str().unwrap()), &actual));
            }
        }
    }
}

// S1/P15: a live registration after fallback must report the new process cwd
// without replacing the independently saved Task launch directory.
#[tokio::test]
async fn fallback_registration_keeps_the_original_task_history_directory() {
    let root = TempDir::new("resume fallback registration");
    let herdr = HerdrFixture::new("resume fallback registration");
    let mut config = config(&root, &herdr);
    let old = root.path().join("missing historical checkout");
    let actual = root.path().join("native default directory");
    config.sessions.default_resume_directory = Some(actual.clone());
    std::fs::create_dir(&actual).unwrap();
    let file = root.path().join("native.jsonl");
    let native = format!("{}\n", json!({"type":"session","id":"resume-existing","cwd":old}));
    std::fs::write(&file, &native).unwrap();
    let record = json!({"version":1,"agents":[{"agentId":"history-agent","firstRecordedAt":123}],
        "sessions":[{"agentId":"history-agent","sessionId":"resume-existing","sessionName":"Original Task Agent",
            "harness":"omp","cwd":old,"sourceTaskId":"missing-task","sessionFile":file,"firstRecordedAt":123}]});
    common::seed_history(&config.data_directory, record.clone());
    herdr.set_workspaces(json!([{"workspace_id":"w-default","label":"bot-playground"}]));
    herdr.set_behavior(json!({"default_cwd":actual,
        "native_session":{"agent":"omp","source":"herdr:omp","kind":"path","value":file}}));
    let server = start_tui(&config).await;
    let before = get_over_tcp(server.addr(), "/api/agents/history").await;
    assert_eq!(before.status, 200);
    let response = resume(&server, "resume-existing", "omp").await;
    assert_eq!(response.status, 200, "{}", response.body);
    let restored: Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(restored["outcome"], "restored");
    assert!(common::same_path(Path::new(restored["actualCwd"].as_str().unwrap()), &actual));
    let credentials = herdr.agent_registration("resume-existing");
    assert_eq!(credentials.agent_id, "history-agent");
    let mut feed = common::sse::SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
    let snapshot: Value = feed.next_event("snapshot").await.json();
    assert_eq!(snapshot["sessions"][0]["agentId"], credentials.agent_id);
    assert_eq!(snapshot["sessions"][0]["cwd"], json!(actual));
    assert_eq!(get_over_tcp(server.addr(), "/api/agents/history").await.body, before.body);
    assert_eq!(common::history_snapshot(&config.data_directory), record);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), native);
}

// The same TUI Pane survives refusal and broken replies. Only the independent
// native identity report can promote a lost receipt from unknown to started.
#[tokio::test]
async fn tui_resume_keeps_the_created_target_independently_of_start_evidence() {
    for (fault, outcome, effect, starts) in [
        (json!({"fail_agent_start":true}), "failed", "not_started", 0),
        (json!({"agent_start_fault":"lost-reply"}), "unconfirmed", "unknown", 1),
        (json!({"agent_start_fault":"lost-reply-after-identity"}), "unconfirmed", "started", 1),
    ] {
        let root = TempDir::new("TUI Resume evidence");
        let host = HerdrFixture::new("TUI Resume evidence");
        let config = config(&root, &host);
        let native = root.path().join("selected.jsonl");
        std::fs::write(&native, format!("{}\n", json!({"type":"session","id":"selected","cwd":root.path()}))).unwrap();
        history(&config, root.path(), "omp", "selected", Some(&native));
        let mut behavior = fault;
        behavior["native_session"] = json!({"agent":"omp","source":"herdr:omp","kind":"path","value":native});
        host.set_behavior(behavior);
        let server = start_tui(&config).await;
        let reply = resume(&server, "selected", "omp").await;
        assert_eq!(reply.status, 502, "{}", reply.body);
        let body: Value = serde_json::from_str(&reply.body).unwrap();
        assert_eq!(body["outcome"], outcome, "{body}");
        let tabs = host.tabs();
        assert_eq!(tabs.len(), 1);
        assert!(body.get("target").is_none());
        let calls = host.calls();
        assert_eq!(calls.iter().find(|c| c["kind"] == "agent_start").unwrap()["pane"], tabs[0]["pane_id"]);
        assert_eq!(calls.iter().filter(|c| c["kind"] == "agent_start").count(), 1);
        assert_eq!(common::read_json_lines(&host.path().join("started.jsonl")).len(), starts);
        assert!(!calls.iter().any(|c| matches!(c["kind"].as_str(), Some("agent_focus" | "tab_close" | "connect_input"))));
        assert_eq!(body["harnessStartOutcome"], effect, "{body}");
    }
}

// S2 / P53: App starts the program in tab.new. Losing its response must not
// turn that dispatch into an unsubmitted start or invent a controllable Pane.
#[tokio::test]
async fn app_resume_lost_combined_receipt_records_dispatch_without_a_target_or_replay() {
    let root = TempDir::new("App lost receipt");
    let app = HerdrFixture::new("App lost receipt");
    std::fs::write(app.path().join("agent-app-mode"), "").unwrap();
    app.set_behavior(json!({"lose_app_tab_reply":true}));
    let mut config = config(&root, &app);
    config.agent_host = crate::common::official_host("app", "bot-playground", app.executable(), app.executable());
    let native = root.path().join("selected.jsonl");
    std::fs::write(&native, format!("{}\n", json!({"type":"session","id":"selected","cwd":root.path()}))).unwrap();
    history(&config, root.path(), "pi", "selected", Some(&native));
    let server = TestServer::start_app(pi_argonauts::app_with_power_off(&config, Arc::new(NeverPowerOff))).await;
    let pending = tokio::spawn(request_resume(server.addr(), agent_selection("history-agent", "selected", "pi")));
    assert!(common::wait_until(std::time::Duration::from_secs(5), || app.path().join("app-started.jsonl").exists()).await);
    let tab = &common::read_json_lines(&app.path().join("app-tabs.jsonl"))[0];
    let report = json!({"launchId":tab["request"]["env"]["PI_ARGONAUTS_LAUNCH_ID"],"harness":"pi","cwd":root.path(),
        "sessionFile":native,"pid":tab["request"]["pid"]});
    assert_eq!(report_app_identity(server.addr(), "selected", &report).await.status, 200);
    tokio::time::pause();
    tokio::time::advance(std::time::Duration::from_secs(31)).await;
    let reply = pending.await.unwrap();
    tokio::time::resume();
    assert_eq!(reply.status, 502, "{}", reply.body);
    let body: Value = serde_json::from_str(&reply.body).unwrap();
    let tabs = common::read_json_lines(&app.path().join("app-tabs.jsonl"));
    assert_eq!(tabs.len(), 1, "{body}");
    assert_eq!(common::read_json_lines(&app.path().join("app-started.jsonl")).len(), 1);
    assert!(tabs[0]["request"]["args"].as_array().unwrap().windows(2)
        .any(|args| args[0] == "--session" && args[1] == json!(native)));
    assert_eq!(body["outcome"], "unconfirmed");
    assert!(body.get("target").is_none());
    assert_eq!(body["progress"]["tabCreated"], Value::Null);
    assert_eq!(body["progress"]["startSubmitted"], true, "{body}");
    assert_eq!(body["harnessStartOutcome"], "started");
    assert!(!app.path().join("app-focused.json").exists());
}

async fn app_launch_report(app: &HerdrFixture, offset: usize, kind: &str, cwd: &Path, file: Option<&Path>) -> Value {
    tokio::time::timeout(std::time::Duration::from_secs(8), async {
        loop {
            let calls = app.calls();
            if let Some(call) = calls[offset..].iter().find(|call| call["kind"] == "tab.new") {
                let request = &call["request"];
                break json!({"launchId":request["env"]["PI_ARGONAUTS_LAUNCH_ID"],
                    "harness":kind,"cwd":cwd,"pid":request["pid"],"sessionFile":file});
            }
            tokio::time::sleep(std::time::Duration::from_millis(15)).await;
        }
    }).await.expect("App received a launch command")
}
async fn report_app_identity(addr: std::net::SocketAddr, session_id: &str, data: &Value) -> common::HttpResponse {
    let report = json!({"kind":"launch_identity","sessionId":session_id,"data":data});
    post_json_over_tcp(addr, "/api/sessions/events", &report.to_string()).await
}

// The App/core observations establish placement and focus. An independent
// correlated native report and registration establish the restored identity.
#[tokio::test]
async fn app_resume_selects_only_the_current_hosts_space_and_directory() {
    for (scenario, name, other_space, expected, has_cwd) in [
        ("same-end", "bot-playground", Some("native-app-space"), "configured-space", true),
        ("cross-end", "bot-playground", Some("tui:w12"), "configured-space", true),
        ("same-value", "Second configured name", Some("tui:w12"), "configured-space", true),
        ("no-original", "Second configured name", None, "configured-space", true),
        ("no-cwd", "Second configured name", Some("native-app-space"), "configured-space", false),
        ("default-dock", "bot-playground", None, "configured-space", false),
        ("named-dock", "custom-name", None, "configured-space", false),
        ("focus-refused", "bot-playground", Some("native-app-space"), "configured-space", true),
        ("wrong-focal-pane", "bot-playground", Some("native-app-space"), "configured-space", true),
    ] {
        let root = TempDir::new("App Resume placement");
        let tui = HerdrFixture::new("Resume unselected TUI");
        let app = HerdrFixture::new("Resume selected App");
        let core = HerdrFixture::new("Resume selected core");
        let mut config = config(&root, &tui);
        config.agent_host = crate::common::official_host("app", name, app.executable(), core.executable());
        let cwd = if has_cwd { root.path().to_path_buf() } else { root.path().join("deleted checkout") };
        let actual = if has_cwd { cwd.clone() } else { root.path().join("App selected cwd") };
        if !has_cwd {
            std::fs::create_dir(&actual).unwrap();
            let docks = match scenario {
                "default-dock" => json!([{"id":"default/bot-playground","path":actual}]),
                "named-dock" => {
                    let decoy = root.path().join("unselected playground");
                    std::fs::create_dir(&decoy).unwrap();
                    json!([{"id":"default/custom-name","path":root.path()},
                        {"id":"bot-playground","path":decoy}, {"id":"custom-name","path":actual}])
                }
                _ => {
                    config.sessions.default_resume_directory = Some(actual.clone());
                    json!([{"id":name,"path":root.path()}])
                }
            };
            config.docks.registry_file = root.path().join("docks.json");
            std::fs::write(&config.docks.registry_file, json!({"docks":docks}).to_string()).unwrap();
            let git = std::process::Command::new("git").args(["init", "--quiet"]).arg(root.path()).output().unwrap();
            assert!(git.status.success(), "{}", String::from_utf8_lossy(&git.stderr));
        }
        common::seed_history(&config.data_directory, json!({"version":1,
            "agents":[{"agentId":"history-agent","firstRecordedAt":123}],
            "sessions":[{"agentId":"history-agent","sessionId":"resume-native","harness":"pi","cwd":cwd,"firstRecordedAt":123}]
        }));
        let decoy_name = if name == "bot-playground" { "Second configured name" } else { "bot-playground" };
        let mut spaces = vec![
            json!({"id":"decoy-space", "name":decoy_name, "active":true, "tabs":[]}),
            json!({"id":"configured-space", "name":name, "tabs":[]}),
        ];
        if let Some(id) = other_space {
            spaces.push(json!({"id":id, "name":"Original App", "tabs":[],
                "worktree":{"checkout_path":cwd, "repo_key":root.path().join(".git")}}));
        }
        app.set_behavior(json!({"app_transport":{
            "ls":{"spaces":spaces},
            "tab.new":{"space":expected,"tab":"tab-owned","terminal":"t27","fixture_pane":"pane-owned"},
            "pane.focus":if scenario == "focus-refused" { json!({"fixture_error":"controlled focus refused"}) } else { json!({"ok":true}) },
            "status":{"space":expected,"tab":"tab-owned",
                "focused_pane":if scenario == "wrong-focal-pane" { "pane-other" } else { "pane-owned" }},
        }}));
        core.set_behavior(json!({"app_launches":app.path().join("app-created.json"),"app_transport":{
            "server status":{"core":{"id":"core-only"}},
            "get":{"address":"t27","state":"live","cwd":actual,
                "labels":{"herdr.space":expected,"herdr.tab":"tab-owned"}},
        }}));
        let server = TestServer::start_app(pi_argonauts::app_with_power_off(&config, Arc::new(NeverPowerOff))).await;
        let before = common::get_over_tcp(server.addr(), "/api/agents/history").await;
        assert_eq!(before.status, 200);
        let history: Value = serde_json::from_str(&before.body).unwrap();
        assert!(history["sessions"][0]["records"][0].get("originalWorkspaceId").is_none());
        let original = common::history_snapshot(&config.data_directory);
        let offset = app.calls().len();
        let addr = server.addr();
        let pending = tokio::spawn(request_resume(addr, agent_selection("history-agent", "resume-native", "pi")));
        let report = app_launch_report(&app, offset, "pi", &actual, None).await;
        let identity = report_app_identity(addr, "resume-native", &report).await;
        assert_eq!(identity.status, 200, "{scenario}: {}", identity.body);
        let credentials = common::register_launch(addr, "resume-native", &report).await;
        assert_eq!(credentials.agent_id, "history-agent");
        let response = pending.await.unwrap();
        let body: Value = serde_json::from_str(&response.body).unwrap();
        if let Some(code) = match scenario {
            "focus-refused" => Some("herdr-command-failed"),
            "wrong-focal-pane" => Some("herdr-command-failed"),
            _ => None,
        } {
            assert_eq!(response.status, 502, "{scenario}: {body}");
            assert_eq!(body["outcome"], "failed", "{scenario}: {body}");
            assert_eq!(body["stage"], "focus", "{scenario}: {body}");
            assert_eq!(body["code"], code, "{scenario}: {body}");
            assert_eq!(body["message"], "会话已恢复，但无法定位到对应终端。请手动检查终端。");
        } else {
            assert_eq!(response.status, 200, "{scenario}: {body}");
            assert_eq!(body["outcome"], "restored", "{scenario}: {body}");
            assert_eq!(body["stage"], "focused", "{scenario}: {body}");
            assert_eq!(body["actualCwd"], json!(actual));
            let expected_message = match scenario {
                "no-cwd" => format!("原工作目录不可用，已在全局缺省恢复目录 `{}` 恢复。未记录会话环境配置，使用了默认环境。", actual.display()),
                "default-dock" | "named-dock" => format!("原工作目录不可用，已在默认 Dock 绑定目录 `{}` 恢复。未记录会话环境配置，使用了默认环境。", actual.display()),
                _ => "未记录会话环境配置，已使用默认环境恢复。".into(),
            };
            assert_eq!(body["message"], expected_message, "{scenario}: {body}");
        }
        assert!(body.get("target").is_none());
        let calls = app.calls();
        let tab = calls.iter().find(|call| call["kind"] == "tab.new").unwrap();
        let catalog = common::test_metadata_file();
        let connect = catalog.with_file_name("pi-connect-argo.ts");
        let argv = tab["request"]["args"].as_array().unwrap();
        assert!(argv[0].as_str().unwrap().contains("@earendil-works"));
        assert_eq!(argv[1..], [json!("--extension"), json!(connect), json!("--session"), json!("resume-native")]);
        let focuses: Vec<_> = calls.iter().filter(|call| call["kind"] == "pane.focus").collect();
        assert_eq!(focuses.len(), 1);
        assert_eq!(focuses[0]["data"], json!({"pane":"pane-owned"}));
        assert_eq!(tab["data"]["space"], expected, "{scenario}: {body}");
        assert_eq!(tab["data"]["folder"], json!(actual), "{scenario}: {body}");
        assert!(!calls.iter().any(|call| call["kind"] == "space.new"));
        assert!(common::read_json_lines(&tui.path().join("invocations.jsonl")).is_empty());
        let after = common::get_over_tcp(server.addr(), "/api/agents/history").await;
        assert_eq!(after.body, before.body, "{scenario}");
        assert_eq!(common::history_snapshot(&config.data_directory), original);
    }
}

// P11: malformed inventory must block even a valid default. A missing or
// ambiguous configured Space must not send Resume to a different Space.
#[tokio::test]
async fn app_original_lookup_fault_never_falls_back_to_a_valid_default() {
    let default = json!({"id":"space-default","name":"Project A","tabs":[]});
    for (fault, inventory, code, diagnostic) in [
        ("command", json!({"fixture_error":"controlled inventory failure"}), "workspace-query-failed", "无法查询"),
        ("malformed", json!({"spaces":[{"id":"space-bad"},default]}), "workspace-query-failed", "无法查询"),
        ("missing", json!({"spaces":[{"id":"decoy","name":"bot-playground","tabs":[]}]}),
            "workspace-not-found", "找不到名为「Project A」的 Herdr App Space。请先创建该 Space，或修改默认 Space 配置后重试。"),
        ("ambiguous", json!({"spaces":[default,{"id":"other","name":"Project A","tabs":[]}]}),
            "workspace-ambiguous", "重名"),
    ] {
        let root = TempDir::new("App original lookup fault");
        let tui = HerdrFixture::new("no TUI lookup");
        let app = HerdrFixture::new("App malformed inventory");
        let core = HerdrFixture::new("no terminal mutation");
        let mut config = config(&root, &tui);
        config.agent_host = crate::common::official_host("app", "Project A", app.executable(), core.executable());
        app.set_behavior(json!({"app_transport":{"ls":inventory}}));
        common::seed_history(&config.data_directory, json!({"version":1,"agents":[{"agentId":"history-agent","firstRecordedAt":123}],
            "sessions":[{"agentId":"history-agent","sessionId":"app-fault","harness":"pi","cwd":root.path(),
                "firstRecordedAt":123}]}));
        let original = common::history_snapshot(&config.data_directory);
        let server = TestServer::start_app(pi_argonauts::app_with_power_off(&config, Arc::new(NeverPowerOff))).await;
        let before = common::get_over_tcp(server.addr(), "/api/agents/history").await;
        let invocations = app.path().join("invocations.jsonl");
        let offset = common::read_json_lines(&invocations).len();
        let response = resume(&server, "app-fault", "pi").await;
        assert_eq!(response.status, 502, "{}", response.body);
        let body: Value = serde_json::from_str(&response.body).unwrap();
        assert_eq!(body["outcome"], "failed");
        assert_eq!(body["stage"], "workspace", "{fault}: {body}");
        assert_eq!(body["code"], code, "{fault}: {body}");
        let detail = body["detail"].as_str().unwrap();
        assert!(detail.contains("Herdr App Space") && detail.contains(diagnostic), "{fault}: {body}");
        if fault == "ambiguous" { assert!(detail.contains("Project A"), "{body}"); }
        assert_eq!(body["message"], format!("恢复失败，{detail}"));
        assert_eq!(common::read_json_lines(&invocations)[offset..], [json!({"argv":["ls"]})]);
        assert!(common::read_json_lines(&tui.path().join("invocations.jsonl")).is_empty());
        assert!(common::read_json_lines(&core.path().join("invocations.jsonl")).is_empty());
        assert_eq!(common::get_over_tcp(server.addr(), "/api/agents/history").await.body, before.body);
        assert_eq!(common::history_snapshot(&config.data_directory), original);
    }
}

// A Tab, matching label or colliding core address does not prove native
// identity or admission. Only the correlated and admitted launch can restore.
#[tokio::test]
async fn app_resume_requires_correlated_native_identity_and_authenticated_admission() {
    for kind in ["pi", "omp"] {
        for scenario in ["verified", "wrong-id", "wrong-type", "header-conflict", "withheld-receipt", "wrong-core-tab"] {
            app_resume_with_correlated_identity(kind, scenario).await;
        }
    }
}

#[tokio::test]
async fn app_resume_uses_agent_occupancy_without_reconciling_retained_host_owners() {
    for harness in ["pi", "omp"] {
        for scenario in ["finished", "live", "query-failed", "missing", "malformed", "wrong-core", "wrong-core-pid", "wrong-address", "wrong-pid"] {
            app_resume_with_correlated_identity(harness, &format!("retained-{scenario}")).await;
        }
    }
}

// A verified identity contradiction fails without another launch. An unproven
// target or an unacknowledged registration remains incomplete.
async fn app_resume_with_correlated_identity(harness: &str, scenario: &str) {
    use std::time::Duration;
    let root = TempDir::new("App managed Resume");
    let tui = HerdrFixture::new("unselected TUI");
    let app = HerdrFixture::new("managed Resume App");
    let core = HerdrFixture::new("managed Resume core");
    let mut config = config(&root, &tui);
    config.agent_host = crate::common::official_host("app", "bot-playground", app.executable(), core.executable());
    config.tasks.storage_file = root.path().join("tasks.json");
    let cwd = root.path();
    let mut metadata: toml::Value = toml::from_str(&std::fs::read_to_string(&config.tasks.metadata_file).unwrap()).unwrap();
    let tui_extension = format!("{harness}-herdr-agent-state");
    let state_extension = metadata["extensions"].as_array_mut().unwrap().iter_mut()
        .find(|entry| entry["id"].as_str() == Some(tui_extension.as_str())).unwrap();
    state_extension["entrypoint"] = toml::Value::String(cwd.join("not-installed-tui-state.ts").display().to_string());
    config.tasks.metadata_file = cwd.join("app-options.toml");
    std::fs::write(&config.tasks.metadata_file, toml::to_string(&metadata).unwrap()).unwrap();
    let core_behavior = |address: &str, tab: &str| json!({"app_launches":app.path().join("app-created.json"),"app_transport":{
        "server status":{"core":{"id":"core-selected"}},
        "get":{"address":address,"state":"live","cwd":cwd,"pid":std::process::id(),"fixture_wrong_launch":tab == "tab-decoy",
            "labels":{"herdr.space":"space-real","herdr.tab":tab}},
    }});
    let app_behavior = |tab: &str, pane: &str, terminal: &str| json!({"app_transport":{
        "ls":{"spaces":[{"id":"space-real","name":"bot-playground","tabs":[]},
            {"id":"space-decoy","name":"Other","tabs":[{"id":"tab-decoy","terminals":[{"pane":"pane-decoy","terminal":"t99"}]}]}]},
        "tab.new":{"space":"space-real","tab":tab,"terminal":terminal,"fixture_pane":pane},
        "pane.focus":{"ok":true},
        "status":{"space":"space-real","tab":tab,"focused_pane":pane},
    }});
    app.set_behavior(app_behavior("tab-real", "pane-real", "t27"));
    core.set_behavior(core_behavior("t27", "tab-real"));
    let server = TestServer::start_app(pi_argonauts::app_with_power_off(&config, Arc::new(NeverPowerOff))).await;
    let stored = post_json_over_tcp(server.addr(), "/api/tasks", &json!({"name":"App origin","harness":harness, "model":"default", "thinking":"default","prompt":""}).to_string()).await;
    assert!((200..300).contains(&stored.status), "{}", stored.body);
    let stored: Value = serde_json::from_str(&stored.body).unwrap();
    let native = cwd.join("history-native.jsonl");
    std::fs::write(&native, format!("{}\n", json!({"type":"session","id":"app-owner","cwd":cwd}))).unwrap();
    common::seed_history(&config.data_directory, json!({"version":1,"agents":[{"agentId":"history-agent","firstRecordedAt":123}],
        "sessions":[{"agentId":"history-agent","sessionId":"app-owner","harness":harness,"cwd":cwd,"sessionFile":native,
            "sourceTaskId":stored["tasks"][0]["id"],"firstRecordedAt":123}]}));
    let original = common::history_snapshot(&config.data_directory);
    let address = server.addr();
    let before = common::get_over_tcp(address, "/api/agents/history").await;
    assert_eq!(before.status, 200);
    let started = tokio::spawn(request_resume(address, agent_selection("history-agent", "app-owner", harness)));
    let report_file = if matches!(scenario, "wrong-id" | "header-conflict") {
        let path = cwd.join("different-native.jsonl");
        std::fs::write(&path, format!("{}\n", json!({"type":"session","id":"different-owner","cwd":cwd}))).unwrap();
        path
    } else { native.clone() };
    let reported_harness = if scenario == "wrong-type" { if harness == "pi" { "omp" } else { "pi" } } else { harness };
    let report = app_launch_report(&app, 0, reported_harness, cwd, Some(&report_file)).await;
    let accepted = report_app_identity(address, if scenario == "wrong-id" { "different-owner" } else { "app-owner" }, &report).await;
    if matches!(scenario, "wrong-id" | "wrong-type" | "header-conflict") {
        let completed = tokio::time::timeout(Duration::from_secs(4), started).await.expect("reliable conflict must not wait as absent evidence").unwrap();
        assert_eq!(completed.status, 502, "{scenario}: {}", completed.body);
        let result: Value = serde_json::from_str(&completed.body).unwrap();
        assert_eq!(result["outcome"], "failed", "{scenario}: {result}");
        assert_eq!(result["stage"], "confirm", "{scenario}: {result}");
        assert_eq!(app.calls().iter().filter(|call| call["kind"] == "tab.new").count(), 1);
        assert!(!app.calls().iter().any(|call| call["kind"] == "pane.focus"));
        assert!(core.calls().iter().all(|call| matches!(call["kind"].as_str(), Some("server status" | "get"))));
        assert_eq!(common::history_snapshot(&config.data_directory), original);
        return;
    }
    assert_eq!(accepted.status, 200, "{}", accepted.body);
    if scenario == "wrong-core-tab" {
        // After binding, admission depends on the process. Control still
        // requires a fresh match with the current core and layout.
        core.set_behavior(core_behavior("t27", "tab-decoy"));
        let admitted = common::register_launch(address, "app-owner", &report).await;
        assert_eq!(admitted.agent_id, "history-agent");
        let reply = started.await.unwrap();
        assert_eq!(reply.status, 502);
        assert_eq!(serde_json::from_str::<Value>(&reply.body).unwrap()["stage"], "focus");
        assert!(!app.calls().iter().any(|call| call["kind"] == "pane.focus"));
        return;
    }
    if scenario == "withheld-receipt" {
        let registration = post_json_over_tcp(address, "/api/sessions/events", &json!({"kind":"register","sessionId":"app-owner","data":{
            "cwd":report["cwd"],"harness":report["harness"],"pid":report["pid"],"sessionFile":report["sessionFile"],
            "launch":{"launchId":report["launchId"]}
        }}).to_string()).await;
        assert_eq!(registration.status, 200);
        assert!(!started.is_finished());
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(31)).await;
        let completed = started.await.unwrap();
        tokio::time::resume();
        let result: Value = serde_json::from_str(&completed.body).unwrap();
        assert_eq!(completed.status, 502, "{result}");
        assert_eq!(result["outcome"], "unconfirmed");
        assert_eq!(result["stage"], "confirm");
        assert_eq!(result["progress"], json!({"startSubmitted":true,"conversationConfirmed":false,"focused":false}));
        assert_eq!(app.calls().iter().filter(|call| call["kind"] == "tab.new").count(), 1);
        assert!(!app.calls().iter().any(|call| call["kind"] == "pane.focus"));
        assert_eq!(common::history_snapshot(&config.data_directory), original);
        return;
    }
    let credentials = common::register_launch(address, "app-owner", &report).await;
    assert_eq!(credentials.agent_id, "history-agent");
    let completed = started.await.unwrap();
    assert_eq!(completed.status, 200, "{}", completed.body);
    let result: Value = serde_json::from_str(&completed.body).unwrap();
    assert_eq!(result["outcome"], "restored");
    let calls = app.calls();
    let argv = calls.iter().find(|c| c["kind"] == "tab.new").unwrap()["request"]["args"].as_array().unwrap();
    let native_args = &argv[1..];
    let connect_name = format!("{harness}-connect-argo.ts");
    assert_eq!(native_args.iter().filter_map(Value::as_str).filter(|arg| arg.ends_with(&connect_name)).count(), 1);
    assert!(!native_args.iter().filter_map(Value::as_str).any(|arg| arg.ends_with("not-installed-tui-state.ts")));
    assert!(result["degradations"].as_array().unwrap().iter().all(|item| item["element"] != "extension"), "App must not validate TUI-only entries: {result}");

    if let Some(condition) = scenario.strip_prefix("retained-") {
        let created_path = app.path().join("app-created.json");
        let mut created: Value = serde_json::from_slice(&std::fs::read(&created_path).unwrap()).unwrap();
        created["space"] = json!("space-closed");
        if condition == "wrong-pid" { created["pid"] = json!(std::process::id() + 1); }
        std::fs::write(&created_path, created.to_string()).unwrap();
        let mut behavior = core_behavior("t27", "tab-real");
        let mut old = behavior["app_transport"]["get"].clone();
        old["state"] = json!(if condition == "live" { "live" } else { "finished" });
        match condition {
            "query-failed" => old = json!({"fixture_error":"core query unavailable"}),
            "missing" => old = json!({"fixture_error":"terminal not found"}),
            "malformed" => old = json!({"state":"finished"}),
            "wrong-core" => behavior["app_transport"]["server status"]["core"]["id"] = json!("another-core"),
            "wrong-core-pid" => behavior["app_transport"]["server status"]["pid"] = json!(43125),
            "wrong-address" => old["address"] = json!("t99"),
            _ => {}
        }
        behavior["app_transport"]["get:t27"] = old.clone();
        core.set_behavior(behavior);
        let offset = app.calls().len();
        let core_offset = core.calls().len();
        let response = resume(&server, "app-owner", harness).await;
        assert_eq!(response.status, 409, "{scenario}: {}", response.body);
        assert_eq!(serde_json::from_str::<Value>(&response.body).unwrap()["code"], "session-occupied");
        assert_eq!(app.calls().len(), offset);
        assert_eq!(core.calls().len(), core_offset);
        assert_eq!(credentials.event(address, "unregister", None).await.status, 200);

        // Keep the previous terminal's independent bad reply, but expose a valid
        // new core target. No exit report or query of t27 authorizes this start.
        let mut next_core = core_behavior("t28", "tab-next");
        next_core["app_transport"]["get:t27"] = old;
        core.set_behavior(next_core);
        app.set_behavior(app_behavior("tab-next", "pane-next", "t28"));
        let restoring = tokio::spawn(request_resume(address, agent_selection("history-agent", "app-owner", harness)));
        let next_report = app_launch_report(&app, offset, harness, cwd, Some(&native)).await;
        let report = report_app_identity(address, "app-owner", &next_report).await;
        assert_eq!(report.status, 200, "{scenario}: {}", report.body);
        let next = common::register_launch(address, "app-owner", &next_report).await;
        assert_eq!(next.agent_id, credentials.agent_id);
        assert!(next.token != credentials.token);
        let response = restoring.await.unwrap();
        let body: Value = serde_json::from_str(&response.body).unwrap();
        assert_eq!(response.status, 200, "{scenario}: {body}");
        assert_eq!(body["outcome"], "restored");
        assert!(app.calls()[offset..].iter().any(|c| c["kind"] == "pane.focus" && c["data"]["pane"] == "pane-next"));
        assert_eq!(app.calls().iter().filter(|call| call["kind"] == "tab.new").count(), 2);
        assert!(core.calls()[core_offset..].iter().all(|call| call["kind"] == "server status" || call["kind"] == "get" && call["data"] == "t28"), "{scenario}");
        assert!(common::read_json_lines(&tui.path().join("invocations.jsonl")).is_empty());
        assert_eq!(common::history_snapshot(&config.data_directory), original);
        return;
    }

    let focuses: Vec<_> = calls.iter().filter(|call| call["kind"] == "pane.focus").collect();
    assert_eq!(focuses.len(), 1);
    assert_eq!(focuses[0]["data"], json!({"pane":"pane-real"}));
    let core_calls = core.calls().len();
    let occupied = resume(&server, "app-owner", harness).await;
    assert_eq!(occupied.status, 409, "{}", occupied.body);
    assert_eq!(serde_json::from_str::<Value>(&occupied.body).unwrap()["code"], "session-occupied");
    assert_eq!(app.calls().len(), calls.len());
    assert_eq!(core.calls().len(), core_calls);
    assert!(common::read_json_lines(&tui.path().join("invocations.jsonl")).is_empty());
    assert_eq!(common::get_over_tcp(address, "/api/agents/history").await.body, before.body);
    assert_eq!(common::history_snapshot(&config.data_directory), original);
}

#[tokio::test]
async fn exact_worktree_metadata_proves_main_root_before_default_cwd_fallback() {
    // AH20: only Git's own exact checkout association counts. Host metadata,
    // a nearby checkout, and two repositories claiming the same path do not.
    for proof in ["unrelated", "unique", "ambiguous", "no-binding"] {
        let root = TempDir::new("resume worktree evidence");
        let herdr = HerdrFixture::new("resume worktree evidence herdr");
        let mut config = config(&root, &herdr);
        let main = root.path().join("main");
        let other = root.path().join("other");
        let old = root.path().join("lost checkout");
        let rebound = root.path().join("rebound");
        let fallback = root.path().join("global");
        std::fs::create_dir(&fallback).unwrap();
        if proof != "no-binding" { std::fs::create_dir(&rebound).unwrap(); }
        let add_checkout = |repo: &Path, checkout: &Path| {
            std::fs::create_dir(repo).unwrap();
            for args in [vec!["init", "--quiet"],
                vec!["-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", "-c", "commit.gpgSign=false", "commit", "--allow-empty", "-m", "fixture"],
                vec!["worktree", "add", "--detach", checkout.to_str().unwrap()]] {
                let output = std::process::Command::new("git").current_dir(repo).args(args).output().unwrap();
                assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
            }
            std::fs::remove_dir_all(checkout).unwrap();
        };
        if matches!(proof, "unique" | "ambiguous") { add_checkout(&main, &old); }
        else { add_checkout(&main, &root.path().join("different checkout")); }
        if proof == "ambiguous" { add_checkout(&other, &old); }
        config.sessions.default_resume_directory = Some(fallback.clone());
        config.docks.registry_file = config.data_directory.join("docks.json");
        std::fs::create_dir_all(&config.data_directory).unwrap();
        std::fs::write(&config.docks.registry_file, json!({"docks":[
            {"id":"repo","path":main},{"id":"other","path":other},{"id":"original-dock","path":rebound}
        ]}).to_string()).unwrap();
        let file = root.path().join("selected.jsonl");
        std::fs::write(&file, format!("{}\n", json!({"type":"session","id":"selected","cwd":old}))).unwrap();
        let options = json!({"harness":"pi","taskType":"normal","role":"standalone","dockId":"original-dock",
            "trigger":{"model":"default","thinking":"default","prompt":"must not replay"},"providerModel":null,"suite":null});
        common::seed_history(&config.data_directory, json!({"version":1,
            "agents":[{"agentId":"history-agent","firstRecordedAt":1}],
            "sessions":[{"agentId":"history-agent","sessionId":"selected","harness":"pi","cwd":old,
                "sessionFile":file,"firstRecordedAt":1,"launchOptions":options}]
        }));
        herdr.set_workspaces(json!([
            {"workspace_id":"w-main","label":"main","worktree":{"checkout_path":old,"repo_key":main.join(".git")}},
            {"workspace_id":"w-default","label":"bot-playground"}
        ]));
        herdr.set_behavior(json!({"native_session":{"agent":"pi","source":"herdr:pi","kind":"path","value":file}}));
        let server = start_tui(&config).await;
        let before = get_over_tcp(server.addr(), "/api/agents/history").await.body;
        let reply = resume(&server, "selected", "pi").await;
        let body: Value = serde_json::from_str(&reply.body).unwrap();
        assert_eq!(reply.status, 200, "{proof}: {body}");
        let (expected, reason) = match proof {
            "unique" => (&main, "主工作树"),
            "no-binding" => (&fallback, "全局缺省恢复目录"),
            _ => (&rebound, "原 Dock 当前绑定目录"),
        };
        assert!(common::same_path(Path::new(body["actualCwd"].as_str().unwrap()), expected), "{proof}: {body}");
        assert!(body["message"].as_str().unwrap().contains(reason), "{proof}: {body}");
        assert_eq!(herdr.tabs()[0]["workspace"], if proof == "unique" { "w-main" } else { "w-default" });
        assert_eq!(get_over_tcp(server.addr(), "/api/agents/history").await.body, before);
        assert!(!herdr.calls().iter().any(|call| matches!(call["kind"].as_str(), Some("agent_prompt" | "connect_input"))));
    }
}

// AH20: a verified file provides a better cwd than the configured fallback,
// but never overrides an available historical directory, even on the next Resume.
#[tokio::test]
async fn ah20_verified_header_preserves_the_selected_directory_across_resumes() {
    let root = TempDir::new("header recovery");
    let herdr = HerdrFixture::new("header recovery host");
    let mut config = config(&root, &herdr);
    config.sessions.default_resume_directory = Some(root.path().to_owned());
    let original = root.path().join("original");
    let header = root.path().join("header");
    let file = root.path().join("selected.jsonl");
    std::fs::create_dir(&header).unwrap();
    std::fs::write(&file, format!("{}\n", json!({"type":"session","id":"selected","cwd":header}))).unwrap();
    common::seed_history(&config.data_directory, json!({"version":1,
        "agents":[{"agentId":"history-agent","firstRecordedAt":1}],
        "sessions":[{"agentId":"history-agent","sessionId":"selected","harness":"omp",
            "cwd":original,"sessionFile":file,"firstRecordedAt":1}]
    }));
    herdr.set_behavior(json!({"native_session":{"agent":"omp","source":"herdr:omp","kind":"path","value":file}}));
    let server = start_tui(&config).await;
    let before = get_over_tcp(server.addr(), "/api/agents/history").await.body;
    for path in [&header, &original] {
        if path == &original { std::fs::create_dir(&original).unwrap(); }
        let response = resume(&server, "selected", "omp").await;
        let body: Value = serde_json::from_str(&response.body).unwrap();
        assert_eq!(body["actualCwd"], json!(path), "{body}");
        assert_eq!(body["message"].as_str().unwrap().contains("文件头"), path == &header);
        // AH31: OMP will otherwise adopt a different, still accessible header
        // directory. The selected runtime directory must reach the native CLI.
        if path == &original {
            let calls = herdr.calls();
            let start = calls.iter().rev().find(|c| c["kind"] == "agent_start").unwrap();
            assert!(start["args"].as_array().unwrap().contains(&json!(format!("--cwd={}", original.display()))), "{start}");
        }
        assert_eq!(get_over_tcp(server.addr(), "/api/agents/history").await.body, before);
        assert_eq!(herdr.agent_registration("selected").event(server.addr(), "unregister", None).await.status, 200);
    }
    std::fs::remove_dir(&original).unwrap();
    std::fs::write(&file, format!("{}\n", json!({"type":"session","id":"foreign","cwd":header}))).unwrap();
    let calls = herdr.calls().len();
    let response = resume(&server, "selected", "omp").await;
    assert_eq!(serde_json::from_str::<Value>(&response.body).unwrap()["code"], "native-session-mismatch");
    assert_eq!(herdr.calls().len(), calls);
}

// AH20 P15: even a usable host default is not a recovery directory. The CLI
// invocation journal catches discovery as well as attempts to create a process.
#[tokio::test]
async fn ah20_missing_default_refuses_before_contacting_the_host() {
    let root = TempDir::new("missing resume default");
    let herdr = HerdrFixture::new("unexpected resume host");
    let mut config = config(&root, &herdr);
    config.docks.registry_file = root.path().join("docks.json");
    let missing = root.path().join("deleted checkout");
    let native = root.path().join("selected.jsonl");
    std::fs::write(&native, format!("{}\n", json!({"type":"session","id":"no-directory","cwd":missing}))).unwrap();
    common::seed_history(&config.data_directory, json!({"version":1,
        "agents":[{"agentId":"history-agent","firstRecordedAt":123}],
        "sessions":[{"agentId":"history-agent","sessionId":"no-directory","harness":"pi","cwd":missing,
            "sessionFile":native,"firstRecordedAt":123}]
    }));
    herdr.set_behavior(json!({"default_cwd":root.path(),
        "native_session":{"agent":"pi","source":"herdr:pi","kind":"path","value":native}}));
    let server = start_tui(&config).await;
    let reply = resume(&server, "no-directory", "pi").await;
    let body: Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(reply.status, 502, "{body}");
    assert_eq!(body["stage"], "cwd");
    assert_eq!(body["harnessStartOutcome"], "not_started");
    assert!(body["message"].as_str().unwrap().contains("未配置"));
    assert!(herdr.calls().is_empty());
    assert!(herdr.tabs().is_empty());
    assert!(!herdr.path().join("started.jsonl").exists());

    let binding = root.path().join("bound directory");
    std::fs::write(&config.docks.registry_file, json!({"docks":[
        {"id":"other/bot-playground","path":root.path()},
        {"id":"default/bot-playground","path":binding}
    ]}).to_string()).unwrap();
    let failed = resume(&server, "no-directory", "pi").await;
    assert_eq!(failed.status, 502, "{}", failed.body);
    assert_eq!(serde_json::from_str::<Value>(&failed.body).unwrap()["code"], "resume-directory-unavailable");
    assert!(herdr.calls().is_empty());

    let rebound = root.path().join("new local path");
    std::fs::create_dir(&rebound).unwrap();
    let update = json!({"id":"default/bot-playground","path":rebound}).to_string();
    let changed = common::request_json_over_tcp(server.addr(), "PUT", "/api/docks", Some(&update)).await;
    assert_eq!(changed.status, 200, "{}", changed.body);
    let restored = resume(&server, "no-directory", "pi").await;
    assert_eq!(restored.status, 200, "{}", restored.body);
    let body: Value = serde_json::from_str(&restored.body).unwrap();
    assert!(common::same_path(Path::new(body["actualCwd"].as_str().unwrap()), &rebound));
}

fn launched_history(config: &pi_argonauts::Config, cwd: &Path, kind: &str, id: &str, origin: Option<Value>) {
    let mut options = json!({"harness":kind,"taskType":"normal","role":"standalone",
        "trigger":{"model":"default","thinking":"default","prompt":""},"providerModel":null,"suite":null});
    if let Some(origin) = origin { options["origin"] = origin; }
    common::seed_history(&config.data_directory, json!({"version":1,
        "agents":[{"agentId":"history-agent","firstRecordedAt":123}],
        "sessions":[{"agentId":"history-agent","sessionId":id,"sessionName":"Same name","harness":kind,
            "cwd":cwd,"firstRecordedAt":123,
            "sourceTaskId":"task-source","launchOptions":options}]
    }));
}

#[tokio::test]
async fn legacy_delegation_ledger_without_claim_id_does_not_block_resume() {
    let root = TempDir::new("legacy delegation ledger");
    let herdr = HerdrFixture::new("legacy delegation ledger");
    let config = config(&root, &herdr);
    launched_history(&config, root.path(), "pi", "native-one", None);
    std::fs::write(config.data_directory.join("session-history.delegations.json"),
        json!([{"id":"bc-legacy","agentId":"another-agent"}]).to_string()).unwrap();
    herdr.set_behavior(json!({"native_session":{"agent":"pi","source":"herdr:pi","kind":"id","value":"native-one"}}));
    let server = start_tui(&config).await;
    let reply = resume(&server, "native-one", "pi").await;
    let body: Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(reply.status, 200, "{body}");
    assert_eq!(body["outcome"], "restored");
    assert_eq!(herdr.agent_registration("native-one").agent_id, "history-agent");
}

#[tokio::test]
async fn unreadable_delegation_ledger_degrades_restore_instead_of_blocking_it() {
    let root = TempDir::new("unreadable delegation ledger");
    let herdr = HerdrFixture::new("unreadable delegation ledger");
    let config = config(&root, &herdr);
    launched_history(&config, root.path(), "pi", "native-one", None);
    std::fs::write(config.data_directory.join("session-history.delegations.json"), "[{").unwrap();
    herdr.set_behavior(json!({"native_session":{"agent":"pi","source":"herdr:pi","kind":"id","value":"native-one"}}));
    let server = start_tui(&config).await;
    let reply = resume(&server, "native-one", "pi").await;
    let body: Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(reply.status, 200, "{body}");
    assert_eq!(body["outcome"], "restored");
    assert!(body["message"].as_str().unwrap().contains("向 chief 报告的能力可能不可用。"), "{body}");
    assert!(body["degradations"].as_array().unwrap().iter()
        .any(|item| item["element"] == "delegation"), "{body}");
}

#[tokio::test]
async fn recorded_task_origin_never_consults_the_delegation_ledger() {
    let root = TempDir::new("recorded task origin");
    let herdr = HerdrFixture::new("recorded task origin");
    let config = config(&root, &herdr);
    launched_history(&config, root.path(), "pi", "native-one", Some(json!({"kind":"task"})));
    std::fs::write(config.data_directory.join("session-history.delegations.json"), "[{").unwrap();
    herdr.set_behavior(json!({"native_session":{"agent":"pi","source":"herdr:pi","kind":"id","value":"native-one"}}));
    let server = start_tui(&config).await;
    let reply = resume(&server, "native-one", "pi").await;
    let body: Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(reply.status, 200, "{body}");
    assert_eq!(body["outcome"], "restored");
    assert!(!body["degradations"].as_array().unwrap().iter()
        .any(|item| item["element"] == "delegation"), "{body}");
}
