//! Approved S2/S3 seams: real HTTP and production Herdr CLI adapter, with
//! controlled external Herdr and independent OMP native identity fixtures.
#[path = "../common/mod.rs"]
mod common;
use std::{path::Path, sync::Arc};
use common::{HerdrFixture, TempDir, TestServer, post_json_over_tcp};
use herdr_bot::{PowerOff, PowerOffFailure};
use serde_json::{Value, json};
struct NeverPowerOff;
impl PowerOff for NeverPowerOff { fn power_off(&self) -> Result<(), PowerOffFailure> { panic!("resume must not power off") } }
fn setup(root: &TempDir, herdr: &HerdrFixture, file: Option<&Path>) -> herdr_bot::Config {
    let mut config = common::config(Path::new("unused.bat"), root.path());
    config.agent_host = crate::common::tui(herdr.executable());
    config.sessions.history_file = root.path().join("history.json");
    config.tasks.storage_file = root.path().join("tasks.json");
    config.tasks.metadata_file = root.path().join("options.toml");
    let integration = root.path().join("required-omp-integration.ts");
    std::fs::write(&integration,"throw new Error('validation must not execute extensions')").unwrap();
    std::fs::write(&config.tasks.metadata_file,format!("skills = []\n[[agents]]\nid = 'omp'\nlabel = 'OMP'\n[[models]]\nid = 'default'\nlabel = 'Default'\n[[models]]\nid = 'task-model'\nlabel = 'Task Model'\nprovider_model = 'task-provider/task-model'\nthinking = {{ omp = ['high'] }}\n[[extensions]]\nid = 'omp-connect-bot'\nlabel = 'Required connection'\nagent = 'omp'\nkind = 'fixed'\nentrypoint = '{}'\n",integration.display())).unwrap();
    std::fs::write(&config.sessions.history_file, json!({"version":1,
        "chats":[{"chatId":"omp-history-chat","firstRecordedAt":1}],
        "sessions":[{"chatId":"omp-history-chat","sessionId":"omp-old-3b9f-exact","sessionName":"Old OMP","agentType":"omp","cwd":root.path(),"sessionFile":file,"firstRecordedAt":1}]
    }).to_string()).unwrap();
    config
}
async fn resume(config: &herdr_bot::Config) -> common::HttpResponse {
    resume_session(config, "omp-old-3b9f-exact").await
}
async fn resume_session(config: &herdr_bot::Config, session_id: &str) -> common::HttpResponse {
    let server = TestServer::start_app(herdr_bot::app_with_power_off(config, Arc::new(NeverPowerOff))).await;
    std::fs::write(crate::common::host_executable(config).with_file_name("launch_endpoint.txt"), server.addr().to_string()).unwrap();
    let task = post_json_over_tcp(server.addr(), "/api/tasks", &json!({"name":"Distinct Task", "chatName":"Task Chat", "agent":"omp", "model":"task-model", "thinking":"high", "prompt":"TASK INITIAL MUST NEVER BE SUBMITTED"}).to_string()).await;
    assert_eq!(task.status,200,"{}",task.body);
    let selection = common::chat_selection("omp-history-chat", session_id, "omp");
    post_json_over_tcp(server.addr(), "/api/chats/resume", &selection.to_string()).await
}
fn native_file(root: &TempDir) -> std::path::PathBuf {
    let file = root.path().join("old OMP conversation.jsonl");
    std::fs::write(&file, format!("{}\n{}\n{}\n",json!({"type":"session","version":3,"id":"omp-old-3b9f-exact","cwd":root.path()}),json!({"type":"model_change","provider":"native-provider","modelId":"native-model"}),json!({"type":"thinking_level_change","thinkingLevel":"low"}))).unwrap();
    file
}
// P6/P10/P11/P13/P14/P15/P22. Source: ticket requires exact native file,
// recorded cwd, resume (not restore), no Task settings/input, then identity and
// focus confirmation. A blank/new launch or restore flag would violate this;
// observe the complete external sequence, literal argv and actual child cwd.
#[tokio::test]
async fn omp_file_resumes_in_historical_cwd_without_task_overrides_or_input_then_focuses() {
    let root = TempDir::new("OMP resume cwd with spaces");
    let herdr = HerdrFixture::new("omp-resume-file");
    let native = native_file(&root);
    let config = setup(&root,&herdr,Some(&native));
    // A stale unmanaged process does not participate in Resume.
    herdr.set_behavior(json!({
        "agents":[{"agent":"omp","workspace_id":"stale","tab_id":"stale:t1","pane_id":"stale:p1",
            "agent_session":{"agent":"omp","source":"herdr:omp","kind":"path","value":root.path().join("missing.jsonl")}}],
        "native_session":{"agent":"omp","source":"herdr:omp","kind":"path","value":native}
    }));
    let reply = resume(&config).await;
    assert_eq!(reply.status,200,"{}",reply.body);
    let body: Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(body["outcome"],"restored");
    assert_eq!(body["message"], "未记录会话环境配置，已使用默认环境恢复。");
    let calls = herdr.calls();
    assert_eq!(calls.iter().filter(|c| matches!(c["kind"].as_str(), Some("workspace_list" | "tab_create" | "agent_start" | "agent_focus")))
        .map(|c| c["kind"].as_str().unwrap()).collect::<Vec<_>>(), ["workspace_list", "tab_create", "agent_start", "workspace_list", "agent_focus", "workspace_list"]);
    assert!(calls.iter().all(|c| matches!(c["kind"].as_str(), Some("workspace_list" | "tab_create" | "agent_start" | "agent_get" | "pane_process_info" | "agent_focus"))));
    assert_eq!(herdr.chat_registration("omp-old-3b9f-exact").chat_id, "omp-history-chat");
    let start = calls.iter().find(|c| c["kind"] == "agent_start").unwrap();
    assert_eq!(start["args"],json!(["--extension", root.path().join("required-omp-integration.ts"), "--resume", native]));
    assert_eq!(start["agent_kind"],"omp");
    let focused: Value = serde_json::from_slice(&std::fs::read(herdr.path().join("focused.json")).unwrap()).unwrap();
    assert_eq!(focused["pane_id"], start["pane"]);
    assert_eq!(herdr.tabs()[0]["cwd"],json!(root.path()));
    let actual = common::read_json_lines(&herdr.path().join("started.jsonl"));
    assert!(common::same_path(Path::new(actual[0]["actual_cwd"].as_str().unwrap()),root.path()));
}


// AH20 P10: 63 links include 64 identities. Only the actual session is admitted.
#[tokio::test]
async fn omp_continuation_resume_registers_actual_identity_and_preserves_selected_history() {
    for (links, existing, saved_file) in [(1, false, true), (3, false, true), (1, true, true), (63, false, true), (1, false, false)] {
        let root = TempDir::new("OMP continuation restore");
        let herdr = HerdrFixture::new("omp-continuation-restore");
        let original = native_file(&root);
        let config = setup(&root, &herdr, saved_file.then_some(original.as_path()));
        let mut parent = "omp-old-3b9f-exact".to_owned();
        let mut actual_file = original.clone();
        for index in 0..links {
            let id = format!("continued-{index}");
            actual_file = root.path().join(format!("continued-{index}.jsonl"));
            std::fs::write(&actual_file, format!("{}\n{}\n", json!({"type":"title","title":"Continued"}),
                json!({"type":"session","id":id,"cwd":root.path(),"parentSession":parent,"continuationOf":parent}))).unwrap();
            parent = id;
        }
        if existing || !saved_file {
            let mut history: Value = serde_json::from_slice(&std::fs::read(&config.sessions.history_file).unwrap()).unwrap();
            if !saved_file { history["sessions"][0].as_object_mut().unwrap().remove("sessionFile"); }
            if existing {
                history["sessions"].as_array_mut().unwrap().push(json!({"agentType":"omp","sessionId":parent,"chatId":"omp-history-chat","firstRecordedAt":7}));
            }
            std::fs::write(&config.sessions.history_file, history.to_string()).unwrap();
        }
        let before: Value = serde_json::from_slice(&std::fs::read(&config.sessions.history_file).unwrap()).unwrap();
        let original_bytes = std::fs::read(&original).unwrap();
        herdr.set_behavior(json!({"session_name":"Actual continued session",
            "native_session":{"agent":"omp","source":"herdr:omp","kind":"path","value":actual_file}}));
        let reply = resume(&config).await;
        assert_eq!(reply.status, 200, "links={links} existing={existing}: {}", reply.body);
        let body: Value = serde_json::from_str(&reply.body).unwrap();
        assert_eq!(body["outcome"], "restored");
        assert_eq!(body["sessionId"], parent);
        assert_eq!(body["sessionFile"], json!(actual_file));
        assert_eq!(body["requestedSessionId"], "omp-old-3b9f-exact");
        assert_eq!(body["message"], "未记录会话环境配置，已使用默认环境恢复。");
        assert_eq!(herdr.chat_registration(&parent).chat_id, "omp-history-chat");
        let after: Value = serde_json::from_slice(&std::fs::read(&config.sessions.history_file).unwrap()).unwrap();
        assert_eq!(after["chats"], before["chats"]);
        assert_eq!(after["sessions"][0], before["sessions"][0]);
        let records = after["sessions"].as_array().unwrap();
        assert_eq!(records.len(), 2);
        let actual = records.iter().find(|record| record["sessionId"] == parent).unwrap();
        assert_eq!(actual["sessionFile"], json!(actual_file));
        assert_eq!(actual["sessionName"], "Actual continued session");
        if existing { assert_eq!(actual["firstRecordedAt"], 7); }
        assert_eq!(std::fs::read(&original).unwrap(), original_bytes);
        let calls = herdr.calls();
        assert_eq!(calls.iter().filter(|call| call["kind"] == "agent_focus").count(), 1);
        assert!(!calls.iter().any(|call| call["kind"] == "agent_prompt"));
        assert_eq!(calls.iter().find(|call| call["kind"] == "agent_start").unwrap()["args"].as_array().unwrap().last().unwrap(),
            &if saved_file { json!(original) } else { json!("omp-old-3b9f-exact") });
    }
}

#[tokio::test]
async fn omp_continuation_resume_rejects_unproven_chains_without_focus_or_history_changes() {
    for fault in ["cycle-through-selection", "conflicting-file", "ordinary-fork", "unrelated", "missing-parent", "cycle", "duplicate-id", "other-directory", "malformed-parent", "too-long", "conflicting-chat", "conflicting-root"] {
        let root = TempDir::new("OMP invalid continuation");
        let herdr = HerdrFixture::new("omp-invalid-continuation");
        let original = native_file(&root);
        let config = setup(&root, &herdr, Some(&original));
        let mut actual_file = root.path().join("continued.jsonl");
        let mut actual = json!({"type":"session","id":"continued","cwd":root.path(),"continuationOf":"omp-old-3b9f-exact"});
        match fault {
            "ordinary-fork" => { actual.as_object_mut().unwrap().remove("continuationOf"); actual["parentSession"] = json!("omp-old-3b9f-exact"); },
            "unrelated" => {
                actual["continuationOf"] = json!("unrelated");
                std::fs::write(root.path().join("unrelated.jsonl"), format!("{}\n", json!({"type":"session","id":"unrelated","cwd":root.path()}))).unwrap();
            },
            "missing-parent" => actual["continuationOf"] = json!("missing"),
            // Stopping as soon as the ID matches must not admit a loop back
            // from the selected file into the chain being used as proof.
            "cycle-through-selection" => {
                std::fs::write(&original, format!("{}\n", json!({"type":"session","id":"omp-old-3b9f-exact",
                    "cwd":root.path(),"continuationOf":"continued"}))).unwrap();
            },
            "cycle" => {
                actual["continuationOf"] = json!("cycle");
                std::fs::write(root.path().join("cycle.jsonl"), format!("{}\n", json!({"type":"session","id":"cycle","cwd":root.path(),"continuationOf":"continued"}))).unwrap();
            },
            "duplicate-id" => {
                std::fs::write(root.path().join("duplicate.jsonl"), format!("{}\n", json!({"type":"session","id":"omp-old-3b9f-exact","cwd":root.path()}))).unwrap();
            },
            "other-directory" => {
                let directory = root.path().join("other");
                std::fs::create_dir(&directory).unwrap();
                actual_file = directory.join("continued.jsonl");
            },
            "malformed-parent" => actual["continuationOf"] = json!(42),
            "too-long" => {
                let mut parent = "omp-old-3b9f-exact".to_owned();
                for index in 0..63 {
                    let id = format!("intermediate-{index}");
                    std::fs::write(root.path().join(format!("{id}.jsonl")), format!("{}\n", json!({"type":"session","id":id,"cwd":root.path(),"continuationOf":parent}))).unwrap();
                    parent = id;
                }
                actual["continuationOf"] = json!(parent);
            },
            // P18 (S2): a fork can establish ownership before its root has ever connected.
            "conflicting-root" => {
                let mut history: Value = serde_json::from_slice(&std::fs::read(&config.sessions.history_file).unwrap()).unwrap();
                history["chats"].as_array_mut().unwrap().push(json!({"chatId":"fork-group","firstRecordedAt":1,
                    "root":{"agentType":"omp","sessionId":"continued"}}));
                history["sessions"].as_array_mut().unwrap().push(json!({"agentType":"omp","sessionId":"leaf","chatId":"fork-group","firstRecordedAt":1}));
                std::fs::write(&config.sessions.history_file, history.to_string()).unwrap();
            },
            // AH20 P10: a valid chain is not permission to replace a known
            // native file in the same Chat with another path bearing that ID.
            "conflicting-file" => {
                let directory = root.path().join("previous");
                std::fs::create_dir(&directory).unwrap();
                let previous = directory.join("continued.jsonl");
                std::fs::write(&previous, format!("{actual}\n")).unwrap();
                let mut history: Value = serde_json::from_slice(&std::fs::read(&config.sessions.history_file).unwrap()).unwrap();
                history["sessions"].as_array_mut().unwrap().push(json!({"agentType":"omp","sessionId":"continued",
                    "chatId":"omp-history-chat","firstRecordedAt":1,"sessionFile":previous}));
                std::fs::write(&config.sessions.history_file, history.to_string()).unwrap();
            },
            "conflicting-chat" => {
                let mut history: Value = serde_json::from_slice(&std::fs::read(&config.sessions.history_file).unwrap()).unwrap();
                history["chats"].as_array_mut().unwrap().push(json!({"chatId":"other-chat","firstRecordedAt":1}));
                history["sessions"].as_array_mut().unwrap().push(json!({"agentType":"omp","sessionId":"continued","chatId":"other-chat","firstRecordedAt":1}));
                std::fs::write(&config.sessions.history_file, history.to_string()).unwrap();
            },
            _ => unreachable!(),
        }
        std::fs::write(&actual_file, format!("{actual}\n")).unwrap();
        let before = std::fs::read(&config.sessions.history_file).unwrap();
        herdr.set_behavior(json!({"native_session":{"agent":"omp","source":"herdr:omp","kind":"path","value":actual_file}}));
        let reply = resume(&config).await;
        assert_eq!(reply.status, 502, "{fault}: {}", reply.body);
        let body: Value = serde_json::from_str(&reply.body).unwrap();
        assert_eq!(body["stage"], "confirm", "{fault}: {body}");
        assert_eq!(body["code"], if matches!(fault, "conflicting-chat" | "conflicting-root" | "conflicting-file") { "history-save-failed" } else { "native-session-mismatch" }, "{fault}: {body}");
        assert_eq!(std::fs::read(&config.sessions.history_file).unwrap(), before, "{fault}");
        assert_eq!(herdr.tabs().len(), 1);
        assert!(!herdr.calls().iter().any(|call| matches!(call["kind"].as_str(), Some("agent_focus" | "agent_prompt"))));
    }
}

// AH20 P10: resume a previously registered continuation. A temporary cwd must
// not replace its original directory, nor may a stale token own the new entry.
#[tokio::test]
async fn ah20_continuation_reissues_credentials_without_replacing_its_original_cwd() {
    let root = TempDir::new("OMP continuation credentials");
    let herdr = HerdrFixture::new("OMP continuation credentials");
    let selected = native_file(&root);
    let actual = root.path().join("continued.jsonl");
    let old = root.path().join("former directory");
    std::fs::write(&actual, format!("{}\n", json!({"type":"session","id":"continued","cwd":old,
        "continuationOf":"omp-old-3b9f-exact"}))).unwrap();
    let config = setup(&root, &herdr, Some(&selected));
    let server = TestServer::start_app(herdr_bot::app_with_power_off(&config, Arc::new(NeverPowerOff))).await;
    let addr = server.addr();
    std::fs::write(herdr.path().join("launch_endpoint.txt"), addr.to_string()).unwrap();
    let previous = common::ChatCredentials::register(addr, "continued", json!({
        "agentType":"omp","cwd":old,"sessionFile":actual,
        "forkSources":[{"kind":"fork","sessionId":"continued","parentSessionId":"omp-old-3b9f-exact"}]
    })).await;
    assert_eq!(previous.event(addr, "unregister", None).await.status, 200);
    herdr.set_behavior(json!({"native_session":{"agent":"omp","source":"herdr:omp","kind":"path","value":actual}}));
    let selector = common::chat_selection("omp-history-chat", "omp-old-3b9f-exact", "omp");
    let reply = post_json_over_tcp(addr, "/api/chats/resume", &selector.to_string()).await;
    assert_eq!(reply.status, 200, "{}", reply.body);
    let current = herdr.chat_registration("continued");
    assert_eq!(current.chat_id, previous.chat_id);
    assert!(current.token != previous.token);
    assert_eq!(previous.event(addr, "unregister", None).await.status, 401);
    assert_eq!(current.event(addr, "heartbeat", None).await.status, 200);
    let mut feed = common::sse::SseConnection::open(addr, "/api/sessions/events", &[]).await;
    let snapshot: Value = feed.next_event("snapshot").await.json();
    assert_eq!(snapshot["sessions"][0]["sessionId"], "continued");
    assert_eq!(snapshot["sessions"][0]["cwd"], json!(root.path()));
    let history: Value = serde_json::from_str(&common::get_over_tcp(addr, "/api/chats/history").await.body).unwrap();
    let records = history["sessions"][0]["records"].as_array().unwrap();
    let continued = records.iter().find(|row| row["sessionId"] == "continued").unwrap();
    assert_eq!(continued["cwd"], json!(old));
    assert_eq!(continued["sessionFile"], json!(actual));
}

#[tokio::test]
async fn omp_continuation_resume_cannot_duplicate_an_admitted_actual_session() {
    let root = TempDir::new("OMP occupied continuation");
    let herdr = HerdrFixture::new("omp-occupied-continuation");
    let original = native_file(&root);
    let continued = root.path().join("continued.jsonl");
    std::fs::write(&continued, format!("{}\n", json!({"type":"session","id":"continued","cwd":root.path(),"continuationOf":"omp-old-3b9f-exact"}))).unwrap();
    let config = setup(&root, &herdr, Some(&original));
    let server = TestServer::start_app(herdr_bot::app_with_power_off(&config, Arc::new(NeverPowerOff))).await;
    std::fs::write(crate::common::host_executable(&config).with_file_name("launch_endpoint.txt"), server.addr().to_string()).unwrap();
    let registered = post_json_over_tcp(server.addr(), "/api/sessions/events", &json!({"kind":"register","sessionId":"continued","data":{
        "agentType":"omp","cwd":root.path(),"sessionFile":continued,
        "forkSources":[{"kind":"fork","sessionId":"continued","parentSessionId":"omp-old-3b9f-exact"}]
    }}).to_string()).await;
    assert_eq!(registered.status, 200, "{}", registered.body);
    let before = std::fs::read(&config.sessions.history_file).unwrap();
    herdr.set_behavior(json!({"native_session":{"agent":"omp","source":"herdr:omp","kind":"path","value":continued}}));
    let selected = common::chat_selection("omp-history-chat", "omp-old-3b9f-exact", "omp");
    let reply = post_json_over_tcp(server.addr(), "/api/chats/resume", &selected.to_string()).await;
    assert_eq!(reply.status, 502, "{}", reply.body);
    assert_eq!(serde_json::from_str::<Value>(&reply.body).unwrap()["code"], "session-occupied");
    assert_eq!(std::fs::read(&config.sessions.history_file).unwrap(), before);
    assert!(!herdr.calls().iter().any(|call| matches!(call["kind"].as_str(), Some("agent_focus" | "agent_prompt"))));
}

// A different native conversation must fail before creating a target, even
// though an unavailable historical cwd can now use the explicit fallback.
#[tokio::test]
async fn omp_wrong_native_source_fails_without_creating_a_target() {
    let root = TempDir::new("OMP invalid restore source");
    let herdr = HerdrFixture::new("omp-invalid-source");
    let native = root.path().join("another.jsonl");
    std::fs::write(&native,format!("{}\n",json!({"type":"session","id":"another-omp-chat","cwd":root.path()}))).unwrap();
    let config = setup(&root,&herdr,Some(native.as_path()));
    let reply = resume(&config).await;
    assert_eq!(reply.status,502,"{}",reply.body);
    let body: Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(body["stage"],"session");
    assert_eq!(body["code"],"native-session-mismatch");
    assert_eq!(body["message"], "恢复失败，记录的文件属于另一个会话。");
    assert!(herdr.calls().is_empty());
    assert!(herdr.tabs().is_empty());
}

// S1 (P30/P52): even a live ID match must not conceal a conflicting or
// unreadable saved native header. Corrupt history storage is a separate hard
// failure and must not reach the host at all.
#[tokio::test]
async fn selected_history_errors_cannot_be_hidden_by_a_live_native_id_match() {
    for fault in ["conflicting-header", "bad-header", "history-storage"] {
        let root = TempDir::new("Selected resume identity failure");
        let herdr = HerdrFixture::new("selected identity failure");
        let file = native_file(&root);
        let config = setup(&root, &herdr, Some(&file));
        herdr.set_behavior(json!({"agents":[{
            "agent":"omp","workspace_id":"w-target","tab_id":"live-tab","pane_id":"live-pane",
            "agent_session":{"agent":"omp","source":"herdr:omp","kind":"id","value":"omp-old-3b9f-exact"}
        }]}));
        match fault {
            "conflicting-header" => std::fs::write(&file, format!("{}\n", json!({"type":"session","id":"different-native","cwd":root.path()}))).unwrap(),
            "bad-header" => std::fs::write(&file, "{ malformed\n").unwrap(),
            _ => std::fs::write(&config.sessions.history_file, "{ malformed history").unwrap(),
        }
        let before = std::fs::read(&config.sessions.history_file).unwrap();
        let reply = resume(&config).await;
        let result: Value = serde_json::from_str(&reply.body).unwrap();
        if fault == "history-storage" {
            assert_eq!(reply.status, 500, "{result}");
            assert_eq!(result["code"], "history-unreadable");
            assert!(herdr.calls().is_empty());
        } else {
            assert_eq!(reply.status, 502, "{fault}: {result}");
            assert_eq!(result["outcome"], "failed");
            assert_eq!(result["stage"], "session");
            if fault == "conflicting-header" {
                assert_eq!(result["code"], "native-session-mismatch");
            } else {
                assert!(result["message"].as_str().unwrap().starts_with("恢复失败，无法读取会话文件。"), "{result}");
            }
            assert!(herdr.calls().is_empty());
        }
        assert_eq!(std::fs::read(&config.sessions.history_file).unwrap(), before);
    }
}

// P6/P11/P12/P22: readiness alone must not report success. Blank-process timeout
// is covered as unconfirmed in chat_resume_timeout.rs. Wrong identity/cwd,
// failed start or unconfirmed focus stays a visible failure;
// no further focus/input or replacement launch may conceal the failed stage.
#[tokio::test]
async fn omp_requires_same_native_identity_actual_cwd_and_confirmed_focus() {
    for (behavior,stage,last) in [
        (json!({"fail_tab_create":true}),"tab","tab_create"),
        (json!({"fail_agent_start":true}),"start","agent_start"),
        (json!({"native_session":{"agent":"omp","source":"herdr:omp","kind":"id","value":"wrong-omp-chat"}}),"confirm","agent_get"),
        (json!({"native_session":{"agent":"pi","source":"herdr:pi","kind":"id","value":"omp-old-3b9f-exact"}}),"confirm","agent_get"),
        (json!({"native_session":{"agent":"omp","source":"herdr:omp","kind":"id","value":"omp-old-3b9f-exact"},"fail_agent_focus":true}),"focus","agent_focus"),
        (json!({"native_session":{"agent":"omp","source":"herdr:omp","kind":"id","value":"omp-old-3b9f-exact"},"unconfirmed_focus":true}),"focus","agent_focus"),
    ] {
        let root = TempDir::new("OMP confirmation failure");
        let herdr = HerdrFixture::new("omp-confirm-failure");
        let config = setup(&root,&herdr,None);
        herdr.set_behavior(behavior);
        let reply = resume(&config).await;
        assert_eq!(reply.status,502,"{}",reply.body);
        let body: Value = serde_json::from_str(&reply.body).unwrap();
        assert_eq!(body["outcome"],"failed");
        assert_eq!(body["stage"],stage);
        let calls = herdr.calls();
        assert!(calls.iter().any(|c| c["kind"] == last));
        if stage != "focus" { assert!(!calls.iter().any(|c| c["kind"] == "agent_focus")); }
        assert_eq!(calls.iter().filter(|c| c["kind"] == "tab_create").count(),1);
        assert!(calls.iter().filter(|c| c["kind"] == "agent_start").count() <= 1);
        assert!(!calls.iter().any(|c| c["kind"] == "agent_prompt"));
    }
    // A correct historical file header cannot conceal the process's live cwd.
    let root = TempDir::new("OMP incorrect actual cwd");
    let herdr = HerdrFixture::new("omp-wrong-cwd");
    let native = native_file(&root);
    let config = setup(&root,&herdr,Some(&native));
    herdr.set_behavior(json!({"native_session":{"agent":"omp","source":"herdr:omp","kind":"path","value":native},"foreground_cwd":herdr.path()}));
    let reply = resume(&config).await;
    assert_eq!(reply.status,502,"{}",reply.body);
    assert_eq!(serde_json::from_str::<Value>(&reply.body).unwrap()["stage"], "confirm");
    assert!(!herdr.calls().iter().any(|c| c["kind"] == "agent_focus"));
}

// Once the old registration is gone, failures in the removed agent inventory
// path cannot prevent a new managed launch or cause focus of the old process.
#[tokio::test]
async fn omp_unmanaged_match_and_agent_inventory_faults_do_not_block_resume() {
    for fault in ["none", "fail_agent_list", "invalid_agent_list", "fail_agent_focus"] {
        let root = TempDir::new("OMP unmanaged match");
        let herdr = HerdrFixture::new("omp-unmanaged-match");
        let config = setup(&root,&herdr,None);
        let reference = json!({"agent":"omp","source":"herdr:omp","kind":"id","value":"omp-old-3b9f-exact"});
        let mut behavior = json!({"native_session":reference,"agents":[{"agent":"omp","name":"old-live","workspace_id":"w-existing","tab_id":"t-existing","pane_id":"p-existing","agent_status":"working","agent_session":reference}]});
        if fault != "none" { behavior[fault] = json!(true); }
        herdr.set_behavior(behavior);
        let reply = resume(&config).await;
        let body: Value = serde_json::from_str(&reply.body).unwrap();
        assert_eq!(reply.status, if fault == "fail_agent_focus" { 502 } else { 200 }, "{fault}: {body}");
        assert_eq!(body["outcome"], if fault == "fail_agent_focus" { "failed" } else { "restored" });
        assert!(body.get("target").is_none());
        assert_eq!(herdr.chat_registration("omp-old-3b9f-exact").chat_id, "omp-history-chat");
        assert_eq!(herdr.tabs().len(), 1);
        assert!(!herdr.calls().iter().any(|c| c["kind"] == "agent_list" || c["kind"] == "agent_focus" && c["argv"][2] == "p-existing"));
    }
}

// Public Resume + controlled host. A host willing to load the selected bare
// ID cannot hide the loss of the exact file recorded by the catalog.
#[tokio::test]
async fn session_identity_fork_groups_omp_missing_selected_file_never_starts_by_id() {
    let root = TempDir::new("OMP missing selected file");
    let herdr = HerdrFixture::new("omp-resume-missing-file");
    let missing = root.path().join("unavailable OMP.jsonl");
    let config = setup(&root, &herdr, Some(&missing));
    herdr.set_behavior(json!({"native_session":{"agent":"omp","source":"herdr:omp","kind":"id","value":"omp-old-3b9f-exact"}}));
    let reply = resume(&config).await;
    assert_eq!(reply.status, 502, "{}", reply.body);
    let body: Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(body["stage"], "session");
    assert_eq!(body["code"], "native-session-file-missing");
    assert!(herdr.calls().is_empty());
    assert!(!missing.exists());
}

#[tokio::test]
async fn omp_id_only_history_resumes_only_the_selected_native_id() {
    let root = TempDir::new("OMP ID fallback spaces");
    let herdr = HerdrFixture::new("omp-resume-id");
    let config = setup(&root, &herdr, None);
    herdr.set_behavior(json!({"native_session":{"agent":"omp","source":"herdr:omp","kind":"id","value":"omp-old-3b9f-exact"}}));
    let reply = resume(&config).await;
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(serde_json::from_str::<Value>(&reply.body).unwrap()["outcome"], "restored");
    let calls = herdr.calls();
    let start = calls.iter().find(|c| c["kind"] == "agent_start").unwrap();
    assert_eq!(start["args"], json!(["--extension", root.path().join("required-omp-integration.ts"), "--resume", "omp-old-3b9f-exact"]));
    assert!(!calls.iter().any(|c| c["kind"] == "agent_prompt"));
}

const STARTUP_UUID: &str = "01a18564-c4a1-700b-81b2-4ffb35f043ed";
const STARTUP_FILENAME: &str = "2026-10-29T02-02-16-097Z_01a18564-c4a1-700b-81b2-4ffb35f043ed.jsonl";

fn startup_history(root: &TempDir, herdr: &HerdrFixture, file: &Path, with_provenance: bool) -> herdr_bot::Config {
    let config = setup(root, herdr, Some(file));
    let mut record = json!({"chatId":"omp-history-chat","sessionId":STARTUP_UUID,"sessionName":"New OMP before first write",
        "agentType":"omp","cwd":root.path(),"sessionFile":file,"firstRecordedAt":1});
    if with_provenance { record["startupIdentityPath"] = json!(file); }
    std::fs::write(&config.sessions.history_file, json!({"version":1,
        "chats":[{"chatId":"omp-history-chat","firstRecordedAt":1}],"sessions":[record]
    }).to_string()).unwrap();
    config
}

fn startup_candidate(file: &Path) -> Value {
    json!({
        "agent":"omp","name":"startup-live","workspace_id":"w-startup",
        "tab_id":"t-startup","pane_id":"p-startup","agent_status":"working",
        "agent_session":{"agent":"omp","source":"herdr:omp","kind":"path","value":file}
    })
}

// A saved startup path is not evidence of a restorable file; neither an
// unmanaged pane nor a valid timestamped filename substitutes for its header.
#[tokio::test]
async fn session_identity_fork_groups_omp_saved_startup_path_still_requires_a_written_header() {
    let root = TempDir::new("OMP saved startup lookup");
    let herdr = HerdrFixture::new("omp-startup-located");
    let file = root.path().join(STARTUP_FILENAME);
    assert!(file.is_absolute());
    assert!(!file.exists());
    let config = startup_history(&root, &herdr, &file, true);
    let before = std::fs::read(&config.sessions.history_file).unwrap();
    herdr.set_behavior(json!({"agents":[startup_candidate(&file)],
        "native_session":{"agent":"omp","source":"herdr:omp","kind":"id","value":STARTUP_UUID}}));

    let reply = resume_session(&config, STARTUP_UUID).await;
    assert_eq!(reply.status, 502, "{}", reply.body);
    let body: Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(body["outcome"], "failed");
    assert_eq!(body["code"], "native-session-file-missing");
    assert!(herdr.calls().is_empty());
    assert!(!file.exists());
    assert_eq!(std::fs::read(&config.sessions.history_file).unwrap(), before);
}

// Neither a forged external path nor a plausible UUID filename grants an
// unmanaged process access to a historical Chat. The verified saved file wins.
#[tokio::test]
async fn session_identity_fork_groups_omp_unmanaged_startup_path_variants_do_not_affect_resume() {
    for fault in ["no-provenance", "registered-provenance", "different-path", "different-source", "different-agent", "different-uuid"] {
        let root = TempDir::new("OMP startup provenance boundary");
        let herdr = HerdrFixture::new("omp-startup-provenance");
        let saved_file = root.path().join(STARTUP_FILENAME);
        let config = startup_history(&root, &herdr, &saved_file, !matches!(fault, "no-provenance" | "registered-provenance"));
        if fault == "registered-provenance" {
            let server = TestServer::start_app(herdr_bot::app_with_power_off(&config, Arc::new(NeverPowerOff))).await;
            let data = json!({"agentType":"omp","cwd":root.path(),"sessionFile":saved_file});
            let mut forged = data.clone();
            forged["startupIdentityPath"] = json!(saved_file);
            let reply = post_json_over_tcp(server.addr(), "/api/sessions/events", &json!({"kind":"register","sessionId":STARTUP_UUID,"data":forged}).to_string()).await;
            assert_eq!(reply.status, 400, "{}", reply.body);
            assert_eq!(serde_json::from_str::<Value>(&reply.body).unwrap()["code"], "invalid-native-session");
            let external = common::ChatCredentials::register(server.addr(), "external-without-startup-proof", data).await;
            assert_ne!(external.chat_id, "omp-history-chat");
            let history: Value = serde_json::from_slice(&std::fs::read(&config.sessions.history_file).unwrap()).unwrap();
            let external_record = history["sessions"].as_array().unwrap().iter().find(|row| row["chatId"] == external.chat_id).unwrap();
            assert!(external_record.get("startupIdentityPath").is_none());
        }
        let candidate_file = match fault {
            "different-path" => {
                let directory = root.path().join("other-native-directory");
                std::fs::create_dir(&directory).unwrap();
                directory.join(STARTUP_FILENAME)
            }
            "different-uuid" => root.path().join("2026-10-29T02-02-16-097Z_01a18564-c4a1-700b-81b2-4ffb35f043ee.jsonl"),
            _ => saved_file.clone(),
        };
        let mut candidate = startup_candidate(&candidate_file);
        if fault == "different-source" { candidate["agent_session"]["source"] = json!("untrusted:omp"); }
        if fault == "different-agent" { candidate["agent_session"]["agent"] = json!("pi"); }
        assert!(!saved_file.exists());
        assert!(!candidate_file.exists());
        std::fs::write(&saved_file, format!("{}
", json!({"type":"session","id":STARTUP_UUID,"cwd":root.path()}))).unwrap();
        herdr.set_behavior(json!({
            "agents":[candidate],
            "native_session":{"agent":"omp","source":"herdr:omp","kind":"path","value":saved_file}
        }));

        let reply = resume_session(&config, STARTUP_UUID).await;
        assert_eq!(reply.status, 200, "{fault}: {}", reply.body);
        let body: Value = serde_json::from_str(&reply.body).unwrap();
        assert_eq!(body["outcome"], "restored", "{fault}: {}", reply.body);
        assert!(body.get("target").is_none());
        let calls = herdr.calls();
        assert!(!calls.iter().any(|c| c["kind"] == "agent_focus" && c["argv"][2] == "p-startup"), "{fault}: {calls:?}");
        let start = calls.iter().find(|c| c["kind"] == "agent_start").unwrap();
        assert_eq!(start["args"], json!(["--extension", root.path().join("required-omp-integration.ts"), "--resume", saved_file]), "{fault}");
        assert!(!calls.iter().any(|c| c["kind"] == "agent_list"));
        assert_eq!(herdr.chat_registration(STARTUP_UUID).chat_id, "omp-history-chat");
        assert!(!calls.iter().any(|c| c["kind"] == "agent_prompt"), "{fault}");
    }
}

// An unwritten startup path cannot prove a newly launched process loaded the
// selected conversation.
#[tokio::test]
async fn session_identity_fork_groups_omp_startup_path_cannot_confirm_a_new_restore_process_without_native_file() {
    let root = TempDir::new("OMP startup strict restore");
    let herdr = HerdrFixture::new("omp-startup-strict-restore");
    let file = root.path().join(STARTUP_FILENAME);
    let config = setup(&root, &herdr, None);
    std::fs::write(&config.sessions.history_file, json!({"version":1,
        "chats":[{"chatId":"omp-history-chat","firstRecordedAt":1}],
        "sessions":[{"chatId":"omp-history-chat","sessionId":STARTUP_UUID,"agentType":"omp","cwd":root.path(),"firstRecordedAt":1}]
    }).to_string()).unwrap();
    herdr.set_behavior(json!({"manual_launch_events":true,"native_cwd":root.path(),
        "native_session":{"agent":"omp","source":"herdr:omp","kind":"path","value":file}
    }));
    let before = std::fs::read(&config.sessions.history_file).unwrap();
    let server = TestServer::start_app(herdr_bot::app_with_power_off(&config, Arc::new(NeverPowerOff))).await;
    let address = server.addr();
    let request = common::chat_selection("omp-history-chat", STARTUP_UUID, "omp").to_string();
    let pending = tokio::spawn(async move { post_json_over_tcp(address, "/api/chats/resume", &request).await });
    let started = herdr.path().join("started.jsonl");
    assert!(common::wait_until(std::time::Duration::from_secs(5), || !common::read_json_lines(&started).is_empty()).await);
    let report = common::report_launch(&server, &herdr, "omp", root.path().to_str().unwrap(), STARTUP_UUID, Some(&file), "launch_identity").await;
    assert!(report.status >= 400, "{}", report.body);
    tokio::time::pause();
    tokio::time::advance(std::time::Duration::from_secs(31)).await;
    let reply = pending.await.unwrap();
    tokio::time::resume();
    assert_eq!(reply.status, 502, "{}", reply.body);
    let body: Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(body["outcome"], "unconfirmed");
    assert_eq!(body["stage"], "confirm");
    assert_eq!(body["progress"]["conversationConfirmed"], false);
    let calls = herdr.calls();
    assert_eq!(calls.iter().filter(|call| call["kind"] == "agent_start").count(), 1);
    assert!(!calls.iter().any(|call| call["kind"] == "agent_focus"));
    assert!(!calls.iter().any(|call| call["kind"] == "agent_prompt" || call["kind"] == "agent_input"));
    assert!(!file.exists());
    assert_eq!(std::fs::read(&config.sessions.history_file).unwrap(), before);
}

// Once the first write exists, its header wins over the filename and startup
// provenance. Reject the saved record before creating a replacement process.
#[tokio::test]
async fn session_identity_fork_groups_omp_rejects_a_conflicting_native_header_without_history_change() {
    let root = TempDir::new("OMP startup header conflict");
    let herdr = HerdrFixture::new("omp-startup-header-conflict");
    let file = root.path().join(STARTUP_FILENAME);
    let config = startup_history(&root, &herdr, &file, true);
    let before = std::fs::read(&config.sessions.history_file).unwrap();
    std::fs::write(&file, format!("{}\n", json!({
        "type":"session","version":3,"id":"01a18564-c4a1-700b-81b2-4ffb35f043ee","cwd":root.path()
    }))).unwrap();
    herdr.set_behavior(json!({"agents":[startup_candidate(&file)]}));

    let reply = resume_session(&config, STARTUP_UUID).await;
    assert_eq!(reply.status, 502, "{}", reply.body);
    let body: Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(body["outcome"], "failed");
    assert_eq!(body["stage"], "session");
    assert_eq!(body["code"], "native-session-mismatch");
    assert!(herdr.calls().is_empty());
    assert!(herdr.tabs().is_empty());
    assert_eq!(std::fs::read(&config.sessions.history_file).unwrap(), before);
}
