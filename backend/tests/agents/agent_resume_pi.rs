//! Approved seams S2/S3: real HTTP, real temporary paths, production CLI adapter.
#[path = "../common/mod.rs"]
mod common;
use std::{path::Path, sync::Arc};
use common::{HerdrFixture, TempDir, TestServer, post_json_over_tcp};
use pi_argonauts::{PowerOff, PowerOffFailure};
use serde_json::{Value, json};
struct NeverPowerOff;
impl PowerOff for NeverPowerOff { fn power_off(&self) -> Result<(), PowerOffFailure> { panic!("resume must not power off") } }
fn setup(root: &TempDir, herdr: &HerdrFixture, file: Option<&Path>) -> pi_argonauts::Config {
    let mut config = common::config(Path::new("unused.bat"), root.path());
    config.agent_host = crate::common::tui(herdr.executable());
    config.tasks.storage_file = root.path().join("tasks.json");
    config.tasks.metadata_file = root.path().join("options.toml");
    let integration = root.path().join("required-pi-integration.ts");
    std::fs::write(&integration,"throw new Error('must not execute during validation')").unwrap();
    std::fs::write(&config.tasks.metadata_file,format!("skills = []\n[[harnesses]]\nid = 'pi'\nlabel = 'Pi'\n[[models]]\nid = 'default'\nlabel = 'Default'\n[[models]]\nid = 'task-model'\nlabel = 'Task Model'\nprovider_model = 'task-provider/task-model'\nthinking = {{ pi = ['high'] }}\n[[extensions]]\nid = 'pi-connect-argo'\nlabel = 'Required connection'\nharness = 'pi'\nkind = 'fixed'\nentrypoint = '{}'\n",integration.display())).unwrap();
    common::seed_history(&config.data_directory, json!({"version":1,
        "agents":[{"agentId":"pi-history-agent","firstRecordedAt":1}],
        "sessions":[{"agentId":"pi-history-agent","sessionId":"pi-old-exact","sessionName":"Old Pi","harness":"pi","cwd":root.path(),"sessionFile":file,"firstRecordedAt":1}]
    }));
    config
}
async fn resume(config: &pi_argonauts::Config) -> common::HttpResponse {
    let server = TestServer::start_app(pi_argonauts::app_with_power_off(config, Arc::new(NeverPowerOff))).await;
    std::fs::write(crate::common::host_executable(config).with_file_name("launch_endpoint.txt"), server.addr().to_string()).unwrap();
    let task = post_json_over_tcp(server.addr(), "/api/tasks", &json!({"name":"Distinct Task", "harness":"pi", "model":"task-model", "thinking":"high", "prompt":"TASK INITIAL MUST NEVER BE SUBMITTED"}).to_string()).await;
    assert_eq!(task.status,200,"{}",task.body);
    let selection = common::agent_selection("pi-history-agent", "pi-old-exact", "pi");
    post_json_over_tcp(server.addr(), "/api/agents/resume", &selection.to_string()).await
}
// P6/P8/P10/P11/P13/P14/P15/P22. The independent session header identifies
// the history. A plausible violation would start a fresh Agent or apply a Task
// preset; observe the external argv, no input, loaded identity and final focus.
#[tokio::test]
async fn pi_history_loads_file_in_recorded_cwd_then_focuses_without_input_or_task_overrides() {
    let root = TempDir::new("Pi resume with spaces");
    let herdr = HerdrFixture::new("pi-resume-file");
    let native = root.path().join("old conversation.jsonl");
    std::fs::write(&native, format!("{}\n{}\n{}\n",json!({"type":"session","id":"pi-old-exact","cwd":root.path()}),json!({"type":"model_change","provider":"native-provider","modelId":"native-model"}),json!({"type":"thinking_level_change","thinkingLevel":"low"}))).unwrap();
    let config = setup(&root,&herdr,Some(&native));
    herdr.set_behavior(json!({"native_session":{"agent":"pi","source":"herdr:pi","kind":"path","value":native},"native_cwd":root.path()}));
    let reply = resume(&config).await;
    assert_eq!(reply.status,200,"{}",reply.body);
    let body: Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(body["outcome"],"restored");
    assert_eq!(body["fallback"],false);
    assert_eq!(body["message"], "未记录会话环境配置，已使用默认环境恢复。");
    let calls = herdr.calls();
    assert_eq!(calls.iter().filter(|c| matches!(c["kind"].as_str(), Some("workspace_list" | "tab_create" | "agent_start" | "agent_focus")))
        .map(|c| c["kind"].as_str().unwrap()).collect::<Vec<_>>(), ["workspace_list", "tab_create", "agent_start", "workspace_list", "agent_focus", "workspace_list"]);
    assert!(calls.iter().all(|c| matches!(c["kind"].as_str(), Some("workspace_list" | "tab_create" | "agent_start" | "agent_get" | "pane_process_info" | "agent_focus"))));
    assert_eq!(herdr.agent_registration("pi-old-exact").agent_id, "pi-history-agent");
    assert_eq!(herdr.tabs()[0]["cwd"],json!(root.path()));
    assert_eq!(herdr.tabs()[0]["workspace"],"w-target");
    let start = calls.iter().find(|c| c["kind"] == "agent_start").unwrap();
    let args = start["args"].as_array().unwrap();
    assert!(args.windows(2).any(|w| w == [json!("--session"),json!(native)]));
    assert!(!args.iter().any(|a| ["--model","--thinking","--continue","--resume"].contains(&a.as_str().unwrap_or(""))));
    let focused: Value = serde_json::from_slice(&std::fs::read(herdr.path().join("focused.json")).unwrap()).unwrap();
    assert_eq!(focused["pane_id"], start["pane"]);
    assert_eq!(start["args"], json!(["--extension", root.path().join("required-pi-integration.ts"), "--session", native]));
    let actual = common::read_json_lines(&herdr.path().join("started.jsonl"));
    assert!(common::same_path(Path::new(actual[0]["actual_cwd"].as_str().unwrap()),root.path()));
}

#[tokio::test]
async fn pi_resume_does_not_accept_omp_continuation_links() {
    let root = TempDir::new("Pi rejects continuation links");
    let herdr = HerdrFixture::new("pi-invalid-continuation");
    let original = root.path().join("original.jsonl");
    let continued = root.path().join("continued.jsonl");
    std::fs::write(&original, format!("{}\n", json!({"type":"session","id":"pi-old-exact","cwd":root.path()}))).unwrap();
    std::fs::write(&continued, format!("{}\n", json!({"type":"session","id":"continued-pi","cwd":root.path(),"continuationOf":"pi-old-exact"}))).unwrap();
    let config = setup(&root, &herdr, Some(&original));
    let before = common::history_snapshot(&config.data_directory);
    herdr.set_behavior(json!({"native_session":{"agent":"pi","source":"herdr:pi","kind":"path","value":continued}}));
    let reply = resume(&config).await;
    assert_eq!(reply.status, 502, "{}", reply.body);
    assert_eq!(serde_json::from_str::<Value>(&reply.body).unwrap()["code"], "native-session-mismatch");
    assert_eq!(common::history_snapshot(&config.data_directory), before);
    assert!(!herdr.calls().iter().any(|call| matches!(call["kind"].as_str(), Some("agent_focus" | "agent_prompt"))));
}

// P10/P12/P14: never load a different file or replace it with a blank launch.
// Missing Task fixed entries are not a precondition for source-less discovery.
#[tokio::test]
async fn session_identity_fork_groups_pi_rejects_a_mismatched_session_header() {
    let root = TempDir::new("Pi invalid restoration settings");
    let herdr = HerdrFixture::new("pi-invalid-settings");
    let native = root.path().join("another.jsonl");
    std::fs::write(&native,format!("{}\n",json!({"type":"session","id":"not-the-selected-agent","cwd":root.path()}))).unwrap();
    let config = setup(&root,&herdr,Some(native.as_path()));
    let reply = resume(&config).await;
    assert_eq!(reply.status,502,"{}",reply.body);
    let body: Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(body["code"], "native-session-mismatch");
    assert!(herdr.calls().is_empty());
    assert!(herdr.tabs().is_empty());
}

// P9: absence, same-name ambiguity and external lookup errors must not
// allocate a substitute workspace or create a Tab.
#[tokio::test]
async fn default_workspace_must_resolve_uniquely_before_creating_any_target() {
    for (workspaces, behavior, code, diagnostic) in [
        (json!([]), json!({}), "workspace-not-found", "找不到名为「项目 A」的 Herdr TUI Workspace"),
        (json!([{"workspace_id":"w1","label":"项目 A"},{"workspace_id":"w2","label":"项目 A"}]),
            json!({}), "workspace-ambiguous", "重名"),
        (json!([{"workspace_id":"w1","label":"项目 A"},{"workspace_id":"w1","label":"other"}]),
            json!({}), "workspace-ambiguous", "项目 A"),
        (json!([{"workspace_id":"w1","label":"项目 A","tab_count":0}]),
            json!({}), "workspace-unavailable", "项目 A"),
        (json!([]), json!({"fail_workspace_list":true}), "workspace-query-failed", "无法查询"),
    ] {
        let root = TempDir::new("Pi workspace failure");
        let herdr = HerdrFixture::new("pi-workspace-failure");
        let mut config = setup(&root,&herdr,None);
        config.agent_host.implementations.get_mut("tui").unwrap().config.insert("workspace_name".into(), "项目 A".into());
        herdr.set_workspaces(workspaces);
        herdr.set_behavior(behavior);
        let reply = resume(&config).await;
        assert_eq!(reply.status,502,"{}",reply.body);
        let body: Value = serde_json::from_str(&reply.body).unwrap();
        assert_eq!(body["stage"], "workspace");
        assert_eq!(body["code"], code, "{body}");
        let detail = body["detail"].as_str().unwrap();
        assert!(detail.contains("Herdr TUI Workspace") && detail.contains(diagnostic), "{body}");
        if code != "workspace-query-failed" { assert!(detail.contains("项目 A"), "{body}"); }
        assert_eq!(body["message"], format!("恢复失败，{detail}"));
        assert_eq!(herdr.calls().iter().map(|c| c["kind"].as_str().unwrap()).collect::<Vec<_>>(),["workspace_list"]);
        assert!(herdr.tabs().is_empty());
    }
}

// Invalid harness metadata remains a visible failure, never permission to infer
// an harness from a JSON file. Missing cwd is covered by the fallback contracts.
#[tokio::test]
async fn unrecognized_harness_never_starts_a_process() {
    for kind in ["", "unknown", "claude"] {
        let root = TempDir::new("Pi invalid history");
        let herdr = HerdrFixture::new("pi-invalid-history");
        let config = setup(&root,&herdr,None);
        let mut records = common::history_snapshot(&config.data_directory);
        records["sessions"][0]["harness"] = json!(kind);
        common::seed_history(&config.data_directory, records);
        let reply = resume(&config).await;
        let body: Value = serde_json::from_str(&reply.body).unwrap();
        assert_eq!(reply.status, 404, "{body}");
        assert_eq!(body["code"], "unknown-agent");
        assert!(herdr.calls().is_empty());
        assert!(herdr.tabs().is_empty());
    }
}

// P6/P12/P22: interactive readiness alone is not identity confirmation;
// neither another conversation nor a refused focus is success. A blank process
// that times out is covered as unconfirmed in agent_resume_timeout.rs.
#[tokio::test]
async fn failed_launch_wrong_identity_and_focus_failure_cannot_be_success() {
    for (behavior,stage,expected_last) in [
        (json!({"fail_tab_create":true}),"tab","tab_create"),
        (json!({"fail_agent_start":true}),"start","agent_start"),
        (json!({"native_session":{"agent":"pi","source":"herdr:pi","kind":"id","value":"different-conversation"}}),"confirm","agent_get"),
        (json!({"native_session":{"agent":"pi","source":"herdr:pi","kind":"id","value":"pi-old-exact"},"fail_agent_focus":true}),"focus","agent_focus"),
    ] {
        let root = TempDir::new("Pi confirmation failure");
        let herdr = HerdrFixture::new("pi-confirm-failure");
        let config = setup(&root,&herdr,None);
        herdr.set_behavior(behavior);
        let reply = resume(&config).await;
        assert_eq!(reply.status,502,"{}",reply.body);
        let body: Value = serde_json::from_str(&reply.body).unwrap();
        assert_eq!(body["outcome"],"failed");
        assert_eq!(body["stage"],stage);
        if stage == "tab" {
            assert_eq!(body["code"], "herdr-unavailable");
            assert_eq!(body["message"], "恢复失败，无法创建终端。");
        }
        let calls = herdr.calls();
        assert!(calls.iter().any(|c| c["kind"] == expected_last));
        if stage != "focus" { assert!(!calls.iter().any(|c| c["kind"] == "agent_focus")); }
        assert_eq!(herdr.calls().iter().filter(|c| c["kind"] == "tab_create").count(),1);
        assert!(!herdr.calls().iter().any(|c| c["kind"] == "agent_prompt"));
    }
}

// P11: the file header's historical cwd cannot stand in for the actual
// foreground cwd. A process launched elsewhere must not be called restored.
#[tokio::test]
async fn pi_file_identity_does_not_hide_an_incorrect_actual_target_cwd() {
    let root = TempDir::new("Pi wrong actual cwd");
    let herdr = HerdrFixture::new("pi-wrong-cwd");
    let native = root.path().join("old.jsonl");
    std::fs::write(&native,format!("{}\n",json!({"type":"session","id":"pi-old-exact","cwd":root.path()}))).unwrap();
    let config = setup(&root,&herdr,Some(&native));
    herdr.set_behavior(json!({"native_session":{"agent":"pi","source":"herdr:pi","kind":"path","value":native},"foreground_cwd":herdr.path()}));
    let reply = resume(&config).await;
    assert_eq!(reply.status,502,"{}",reply.body);
    assert_eq!(serde_json::from_str::<Value>(&reply.body).unwrap()["stage"],"confirm");
    assert!(!herdr.calls().iter().any(|c| c["kind"] == "agent_focus"));
}

// Public Resume rejects a missing recorded Pi file even when the launcher
// would accept the same bare ID. An ID-only record still uses that exact ID.
#[tokio::test]
async fn session_identity_fork_groups_pi_distinguishes_missing_file_from_id_only_history() {
    let root = TempDir::new("Pi exact selected file");
    let herdr = HerdrFixture::new("pi-resume-file-or-id");
    let missing = root.path().join("unavailable.jsonl");
    let config = setup(&root, &herdr, Some(&missing));
    herdr.set_behavior(json!({"native_session":{"agent":"pi","source":"herdr:pi","kind":"id","value":"pi-old-exact"}}));
    let reply = resume(&config).await;
    assert_eq!(reply.status, 502, "{}", reply.body);
    let body: Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(body["stage"], "session");
    assert_eq!(body["code"], "native-session-file-missing");
    assert_eq!(body["message"], format!("恢复失败，会话文件不存在：{}。", missing.display()));
    assert!(herdr.calls().is_empty());
    assert!(!missing.exists(), "Resume must not repair the native file");

    let config = setup(&root, &herdr, None);
    let reply = resume(&config).await;
    assert_eq!(reply.status, 200, "{}", reply.body);
    let body: Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(body["outcome"], "restored");
    assert_eq!(body["message"], "未记录会话环境配置，已使用默认环境恢复。");
    assert_eq!(body["degradations"][0]["element"], "session-file");
    let calls = herdr.calls();
    let start = calls.iter().find(|c| c["kind"] == "agent_start").unwrap();
    assert_eq!(start["args"], json!(["--extension", root.path().join("required-pi-integration.ts"), "--session", "pi-old-exact"]));
    assert_eq!(herdr.agent_registration("pi-old-exact").agent_id, "pi-history-agent");
    assert!(!calls.iter().any(|c| c["kind"] == "agent_prompt"));
}
