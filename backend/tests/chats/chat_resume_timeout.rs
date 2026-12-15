//! Approved S2/S3: real TCP requests and the production CLI adapter.
#[path = "../common/mod.rs"]
mod common;
use std::{net::SocketAddr, path::Path, sync::Arc, time::Duration};
use common::{HerdrFixture, TempDir, TestServer, post_json_over_tcp};
use herdr_bot::{PowerOff, PowerOffFailure};
use serde_json::{Value, json};
struct NeverPowerOff;
impl PowerOff for NeverPowerOff {
    fn power_off(&self) -> Result<(), PowerOffFailure> { panic!("Resume must not power off") }
}
fn setup(root: &TempDir, herdr: &HerdrFixture, kind: &str) -> herdr_bot::Config {
    let mut config = common::config(Path::new("unused.bat"), root.path());
    config.herdr.executable = herdr.executable().to_owned();
    config.sessions.history_file = root.path().join("history.json");
    config.tasks.storage_file = root.path().join("tasks.json");
    std::fs::write(&config.sessions.history_file, json!({"version":1,
        "chats":[{"chatId":"timeout-chat","firstRecordedAt":1}],
        "sessions":[{"chatId":"timeout-chat","sessionId":"timeout-native","agentType":kind,"cwd":root.path(),"firstRecordedAt":1}]
    }).to_string()).unwrap();
    config
}
async fn resume(addr: SocketAddr, kind: &str) -> common::HttpResponse {
    let selection = common::chat_selection("timeout-chat", "timeout-native", kind);
    post_json_over_tcp(addr, "/api/chats/resume", &selection.to_string()).await
}
async fn wait_call(herdr: &HerdrFixture, kind: &str, count: usize) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while herdr.calls().iter().filter(|c| c["kind"] == kind).count() < count {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.expect("external control stage must be reached");
}
// P17/P18/P22: timeout while waiting for a mutating CLI response is not a
// safe failure either. Source: retain only identifiers actually returned; a
// Workspace lookup cannot invent the Tab/Pane IDs of a timed-out create. A
// plausible violation reports definite failure or loses the known destination.
#[tokio::test]
async fn session_identity_fork_groups_pi_and_omp_mutating_timeouts_expose_only_observed_destination() {
    for kind in ["pi", "omp"] {
        for stage in ["tab", "start"] {
            let root = TempDir::new("Resume mutating timeout");
            let herdr = HerdrFixture::new("resume-command-timeout");
            let config = setup(&root, &herdr, kind);
            let mut behavior = json!({});
            behavior[if stage == "tab" { "tab_create_gate" } else { "agent_start_gate" }] = json!({"wait_for_file":root.path().join("never-release"),"timeout_ms":120000});
            herdr.set_behavior(behavior);
            let server = TestServer::start_app(herdr_bot::app_with_power_off(&config, Arc::new(NeverPowerOff))).await;
            let addr = server.addr();
            let first = tokio::spawn(resume(addr, kind));
            wait_call(&herdr, if stage == "tab" { "tab_create" } else { "agent_start" }, 1).await;
            busy(addr, kind).await;
            // External gate establishes the wait before advancing only the
            // application's clock; no wall-clock race chooses the interleaving.
            tokio::time::pause();
            tokio::time::advance(Duration::from_secs(if stage == "tab" { 21 } else { 41 })).await;
            tokio::time::resume();
            let reply = first.await.unwrap();
            assert_eq!(reply.status, 502, "{kind}/{stage}: {}", reply.body);
            let body: Value = serde_json::from_str(&reply.body).unwrap();
            assert_eq!(body["outcome"], "unconfirmed", "{kind}/{stage}: {body}");
            assert_eq!(body["stage"], stage);
            assert_eq!(body["message"], "恢复结果未确认，请先检查 Herdr，避免重复启动。");
            assert_eq!(body["target"]["workspaceId"], "w-target");
            assert_eq!(body["progress"], json!({"tabCreated":if stage == "start" { json!(true) } else { Value::Null },"startSubmitted":stage == "start","conversationConfirmed":false,"focused":false}));
            if stage == "tab" {
                assert_eq!(body["target"], json!({"workspaceId":"w-target"}));
                assert!(body["agentName"].is_null());
                assert!(herdr.tabs().is_empty());
            } else {
                let tab = &herdr.tabs()[0];
                assert_eq!(body["target"]["tabId"], tab["tab_id"]);
                assert_eq!(body["target"]["paneId"], tab["pane_id"]);
                assert_eq!(body["agentName"], herdr.calls().last().unwrap()["name"]);
                assert_eq!(herdr.tabs().len(), 1);
            }
            assert!(herdr.calls().iter().all(|c| ["workspace_list","tab_create","agent_start"].contains(&c["kind"].as_str().unwrap())));
            // Qualification is released even when the CLI itself timed out.
            herdr.set_behavior(json!({"fail_workspace_list":true}));
            let retry = resume(addr, kind).await;
            assert_eq!(retry.status, 502);
            assert_eq!(serde_json::from_str::<Value>(&retry.body).unwrap()["stage"], "workspace");
            assert_eq!(herdr.calls().iter().filter(|c| c["kind"] == "tab_create").count(), 1);
        }
    }
}

// Public Resume + controlled launcher: losing the receipt after dispatch is
// not a pre-start rejection and must not trigger a second external attempt.
#[tokio::test]
async fn session_identity_fork_groups_lost_start_reply_is_unconfirmed_without_replay() {
    for kind in ["omp", "pi"] {
        let root = TempDir::new("Resume lost start reply");
        let herdr = HerdrFixture::new("Resume lost start reply");
        let config = setup(&root, &herdr, kind);
        herdr.set_behavior(json!({"agent_start_fault":"lost-reply"}));
        let server = TestServer::start_app(herdr_bot::app_with_power_off(&config, Arc::new(NeverPowerOff))).await;
        let reply = resume(server.addr(), kind).await;
        assert_eq!(reply.status, 502, "{kind}: {}", reply.body);
        let body: Value = serde_json::from_str(&reply.body).unwrap();
        assert_eq!(body["outcome"], "unconfirmed", "{kind}: {body}");
        assert_eq!(body["stage"], "start");
        assert_eq!(body["code"], "restore-unconfirmed");
        assert_eq!(body["target"]["paneId"], herdr.tabs()[0]["pane_id"]);
        assert_retained(&herdr);
    }
}

async fn busy(addr: SocketAddr, kind: &str) {
    let reply = tokio::time::timeout(Duration::from_secs(3), resume(addr, kind)).await.expect("duplicates must not queue");
    assert_eq!(reply.status, 409, "{}", reply.body);
    let body: Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(body["code"], "resume-in-progress");
    assert_eq!(body["message"], "此会话或所属 Chat 正在恢复，请稍后再试。");
}
fn assert_retained(herdr: &HerdrFixture) {
    assert_eq!(herdr.tabs().len(), 1);
    assert_eq!(common::read_json_lines(&herdr.path().join("started.jsonl")).len(), 1);
    let calls = herdr.calls();
    assert_eq!(calls.iter().filter(|c| c["kind"] == "tab_create").count(), 1);
    assert_eq!(calls.iter().filter(|c| c["kind"] == "agent_start").count(), 1);
    assert!(calls.iter().all(|c| ["workspace_list","tab_create","agent_start","agent_get","pane_process_info"].contains(&c["kind"].as_str().unwrap())), "no lookup, focus, close, terminate or input commands: {calls:?}");
}
// A live target without native evidence or admission is incomplete. No retry
// is automatic. An explicit later request may start anew.
#[tokio::test]
async fn session_identity_fork_groups_missing_evidence_retains_target_without_focus_or_replay() {
    for (kind, report_native) in [("pi", false), ("pi", true), ("omp", false), ("omp", true)] {
        let root = TempDir::new("Resume uncertain startup");
        let herdr = HerdrFixture::new("resume-timeout");
        let config = setup(&root, &herdr, kind);
        let reference = json!({"agent":kind,"source":format!("herdr:{kind}"),"kind":"id","value":"timeout-native"});
        herdr.set_behavior(json!({"manual_launch_events":true,"native_session":report_native.then_some(&reference)}));
        let server = TestServer::start_app(herdr_bot::app_with_power_off(&config, Arc::new(NeverPowerOff))).await;
        let addr = server.addr();
        std::fs::write(herdr.path().join("launch_endpoint.txt"), addr.to_string()).unwrap();
        let first = tokio::spawn(resume(addr, kind));
        assert!(common::wait_until(Duration::from_secs(3), || !common::read_json_lines(&herdr.path().join("started.jsonl")).is_empty()).await);
        if report_native {
            for event in ["launch_identity", "launch_ready"] {
                let report = common::report_launch(&server, &herdr, kind, root.path().to_str().unwrap(), "timeout-native", None, event).await;
                assert_eq!(report.status, 200, "{event}: {}", report.body);
            }
        }
        busy(addr, kind).await;
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(31)).await;
        let reply = first.await.unwrap();
        tokio::time::resume();
        assert_eq!(reply.status, 502, "{kind}: {}", reply.body);
        let body: Value = serde_json::from_str(&reply.body).unwrap();
        assert_eq!(body["outcome"], "unconfirmed", "{kind}: {body}");
        assert_eq!(body["code"], "restore-unconfirmed");
        assert_eq!(body["stage"], "confirm");
        // AH21 S2: unlike a lost start reply, this deadline ran after launch.
        assert_eq!(body["agentStartOutcome"], "started");
        assert_eq!(body["admissionTimedOut"], true);
        assert_eq!(body["message"], "恢复结果未确认，请先检查 Herdr，避免重复启动。");
        let target = &common::read_json_lines(&herdr.path().join("started.jsonl"))[0];
        for (public, external) in [("workspaceId","workspace_id"),("tabId","tab_id"),("paneId","pane_id")] {
            assert_eq!(body["target"][public], target[external]);
        }
        assert_eq!(body["agentName"], target["name"]);
        assert_eq!(body["progress"], json!({"tabCreated":true,"startSubmitted":true,"conversationConfirmed":false,"focused":false}));
        assert_retained(&herdr);
        assert!(!herdr.path().join("chat-registrations.jsonl").exists());

        herdr.set_behavior(json!({"native_session":reference,"agents":[target]}));
        let reply = resume(addr, kind).await;
        assert_eq!(reply.status, 200, "{}", reply.body);
        let restored: Value = serde_json::from_str(&reply.body).unwrap();
        assert_eq!(restored["outcome"], "restored");
        assert_ne!(restored["target"], body["target"]);
        assert_eq!(herdr.chat_registration("timeout-native").chat_id, "timeout-chat");
        let calls = herdr.calls();
        assert_eq!(calls.iter().filter(|c| c["kind"] == "agent_start").count(), 2);
        assert_eq!(calls.iter().filter(|c| c["kind"] == "agent_focus").count(), 1);
        assert!(!calls.iter().any(|c| matches!(c["kind"].as_str(), Some("agent_list" | "tab_close" | "agent_prompt" | "agent_input"))));
    }
}
