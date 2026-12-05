//! P16 at approved S2/S3: independent TCP requests, real CLI adapter, external gates/records.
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
fn setup(root: &TempDir, herdr: &HerdrFixture) -> herdr_bot::Config {
    let mut config = common::config(Path::new("unused.bat"), root.path());
    config.herdr.executable = herdr.executable().to_owned();
    config.sessions.history_file = root.path().join("history.json");
    config.tasks.storage_file = root.path().join("tasks.json");
    std::fs::write(&config.sessions.history_file, json!({"version":1,
        "chats":[{"chatId":"chat-one","firstRecordedAt":1},{"chatId":"chat-two","firstRecordedAt":2}],
        "sessions":[
            {"chatId":"chat-one","sessionId":"native-shared","agentType":"pi","cwd":root.path(),"firstRecordedAt":1},
            {"chatId":"chat-one","sessionId":"native-branch","agentType":"pi","cwd":root.path(),"firstRecordedAt":2},
            {"chatId":"chat-two","sessionId":"native-secondary","agentType":"pi","cwd":root.path(),"firstRecordedAt":2}
        ]
    }).to_string()).unwrap();
    config
}
async fn resume(addr: SocketAddr, chat_id: &str, session_id: &str) -> common::HttpResponse {
    let selection = common::chat_selection(chat_id, session_id, "pi");
    post_json_over_tcp(addr, "/api/chats/resume", &selection.to_string()).await
}
async fn start(config: &herdr_bot::Config, herdr: &HerdrFixture) -> TestServer {
    let server = TestServer::start_app(herdr_bot::app_with_power_off(config, Arc::new(NeverPowerOff))).await;
    std::fs::write(herdr.path().join("launch_endpoint.txt"), server.addr().to_string()).unwrap();
    server
}
async fn wait_call(herdr: &HerdrFixture, kind: &str, count: usize) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while herdr.calls().iter().filter(|call| call["kind"] == kind).count() < count {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.expect("external CLI must reach the controlled gate");
}
async fn assert_busy(addr: SocketAddr) {
    for session in ["native-shared", "native-branch"] {
        let reply = tokio::time::timeout(Duration::from_secs(3), resume(addr, "chat-one", session))
            .await.expect("duplicate must be rejected before the owner is released, never queued");
        assert_eq!(reply.status, 409, "{}", reply.body);
        let body: Value = serde_json::from_str(&reply.body).unwrap();
        assert_eq!(body["code"], "resume-in-progress");
        assert!(body["message"].as_str().unwrap().contains("不会排队"));
    }
}

// Failed placement and start release the permit. A failed focus also releases
// it, but only clearing the registered Chat makes it eligible again.
#[tokio::test]
async fn explicit_failures_release_the_permit_without_replaying_resume() {
    for (fault, stage, first_starts) in [
        ("fail_workspace_list", "workspace", 0),
        ("fail_agent_start", "start", 1),
        ("fail_agent_focus", "focus", 1),
    ] {
        let root = TempDir::new(fault);
        let herdr = HerdrFixture::new(fault);
        let config = setup(&root, &herdr);
        let native = json!({"source":"herdr:pi","agent":"pi","kind":"id","value":"native-shared"});
        let mut behavior = json!({"native_session":native,"native_cwd":root.path()});
        behavior[fault] = json!(true);
        herdr.set_behavior(behavior);
        let server = start(&config, &herdr).await;
        let addr = server.addr();
        let reply = resume(addr, "chat-one", "native-shared").await;
        assert_eq!(reply.status, 502, "{fault}: {}", reply.body);
        let body: Value = serde_json::from_str(&reply.body).unwrap();
        assert_eq!(body["outcome"], "failed");
        assert_eq!(body["stage"], stage);
        assert_eq!(herdr.calls().iter().filter(|c| c["kind"] == "agent_start").count(), first_starts);
        if stage == "focus" {
            let occupied = resume(addr, "chat-one", "native-shared").await;
            assert_eq!(occupied.status, 409, "{}", occupied.body);
            assert_eq!(serde_json::from_str::<Value>(&occupied.body).unwrap()["code"], "session-occupied");
            assert_eq!(herdr.chat_registration("native-shared").event(addr, "unregister", None).await.status, 200);
        }
        herdr.set_behavior(json!({"native_session":native,"native_cwd":root.path()}));
        let fresh = resume(addr, "chat-one", "native-shared").await;
        assert_eq!(fresh.status, 200, "{fault}: {}", fresh.body);
        assert_eq!(serde_json::from_str::<Value>(&fresh.body).unwrap()["outcome"], "restored");
        let calls = herdr.calls();
        assert_eq!(calls.iter().filter(|c| c["kind"] == "agent_start").count(), first_starts + 1);
        assert!(!calls.iter().any(|c| c["kind"] == "agent_list"));
    }
}

// A held ordinary Resume does not block a same-Chat sibling, another Chat, or a
// different backend instance. They complete before the first release.
#[tokio::test]
async fn ordinary_siblings_other_chats_and_separate_instances_restore_in_parallel() {
    let root = TempDir::new("Independent Resume scopes");
    let herdr = HerdrFixture::new("independent-resume-scopes");
    let config = setup(&root, &herdr);
    let release = root.path().join("release");
    let behavior = json!({"native_session":{"source":"herdr:pi","agent":"pi","kind":"id","value":"native-shared"},"native_cwd":root.path()});
    let mut held = behavior.clone();
    held["agent_start_gate"] = json!({"wait_for_file":release});
    herdr.set_behavior(held);
    let server = start(&config, &herdr).await;
    let addr = server.addr();
    let first = tokio::spawn(resume(addr, "chat-one", "native-shared"));
    wait_call(&herdr, "agent_start", 1).await;
    let independent_host = HerdrFixture::new("separate-resume-instance");
    independent_host.set_behavior(behavior.clone());
    let mut independent_config = config.clone();
    independent_config.herdr.executable = independent_host.executable().to_owned();
    let second_instance = start(&independent_config, &independent_host).await;
    for (requester, chat, session) in [(addr, "chat-one", "native-branch"), (addr, "chat-two", "native-secondary"), (second_instance.addr(), "chat-one", "native-shared")] {
        if requester == addr {
            let mut secondary = behavior.clone();
            secondary["native_session"]["value"] = json!(session);
            herdr.set_behavior(secondary);
        }
        let reply = tokio::time::timeout(Duration::from_secs(8), resume(requester, chat, session))
            .await.expect("unrelated operations must not wait for the held Chat");
        assert_eq!(reply.status, 200, "{}", reply.body);
        assert_eq!(serde_json::from_str::<Value>(&reply.body).unwrap()["outcome"], "restored");
    }
    assert_eq!(herdr.chat_registration("native-branch").chat_id, "chat-one");
    assert_eq!(herdr.chat_registration("native-secondary").chat_id, "chat-two");
    assert_eq!(independent_host.chat_registration("native-shared").chat_id, "chat-one");
    std::fs::write(&release, b"release").unwrap();
    let reply = first.await.unwrap();
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(herdr.chat_registration("native-shared").chat_id, "chat-one");
    assert_eq!(herdr.tabs().len(), 3);
    assert_eq!(independent_host.tabs().len(), 1);
}

// A Resume may start the selected session without having acquired admission.
// The first qualified registration wins even while Resume is still in flight.
#[tokio::test]
async fn session_identity_fork_groups_pending_resume_cannot_preempt_an_admitted_session() {
    let root = TempDir::new("Resume registration race");
    let herdr = HerdrFixture::new("Resume registration race");
    let config = setup(&root, &herdr);
    herdr.set_behavior(json!({
        "manual_launch_events":true,
        "native_session":{"source":"herdr:pi","agent":"pi","kind":"id","value":"native-shared"},
        "native_cwd":root.path()
    }));
    let server = start(&config, &herdr).await;
    let addr = server.addr();
    let recovering = tokio::spawn(resume(addr, "chat-one", "native-shared"));
    wait_call(&herdr, "agent_start", 1).await;
    assert!(common::wait_until(Duration::from_secs(3), || !common::read_json_lines(&herdr.path().join("started.jsonl")).is_empty()).await);
    let cwd = root.path().to_str().unwrap();
    let id = "native-shared";
    let evidence = common::report_launch(&server, &herdr, "pi", cwd, id, None, "launch_identity").await;
    assert_eq!(evidence.status, 200, "{}", evidence.body);
    let winner = common::ChatCredentials::register(addr, id, json!({"cwd":cwd,"agentType":"pi","sessionName":"winning manual admission"})).await;
    assert_eq!(winner.chat_id, "chat-one");
    let launches = common::read_json_lines(&herdr.path().join("tab-launches.jsonl"));
    let launch = &launches[0];
    let command = json!({"kind":"register","sessionId":id,"data":{
        "cwd":cwd,"agentType":"pi","pid":43127,"sessionName":"recovery contender",
        "launch":{"launchId":launch["launch"],"targetId":launch["target"]}
    }}).to_string();
    let rejected = post_json_over_tcp(addr, "/api/sessions/events", &command).await;
    assert_eq!(rejected.status, 409, "{}", rejected.body);
    assert_eq!(serde_json::from_str::<Value>(&rejected.body).unwrap()["code"], "session-occupied");
    let ended = common::report_launch(&server, &herdr, "pi", cwd, id, None, "launch_ended").await;
    assert_eq!(ended.status, 200, "{}", ended.body);
    let result = tokio::time::timeout(Duration::from_secs(3), recovering).await.unwrap().unwrap();
    let result: Value = serde_json::from_str(&result.body).unwrap();
    assert_eq!(result["outcome"], "failed");
    assert_eq!(result["stage"], "confirm");
    let rejected_resume = resume(addr, "chat-one", "native-shared").await;
    assert_eq!(serde_json::from_str::<Value>(&rejected_resume.body).unwrap()["code"], "session-occupied");
    assert_eq!(winner.event(addr, "heartbeat", None).await.status, 200);
    let mut observer = common::sse::SseConnection::open(addr, "/api/sessions/events", &[]).await;
    let sessions = observer.next_event("snapshot").await.json();
    assert_eq!(sessions["sessions"].as_array().unwrap().len(), 1);
    assert_eq!(sessions["sessions"][0]["sessionName"], "winning manual admission");
    assert_eq!(herdr.tabs().len(), 1, "losing requests must not spawn another terminal");
}

// A protected restore excludes another protected record in one Chat through
// startup and admission. The scope comes from actual configured tools.
#[tokio::test]
async fn protected_sibling_resumes_are_rejected_during_start_and_admission_not_queued() {
    let root = TempDir::new("Resume concurrency");
    let herdr = HerdrFixture::new("resume-concurrency");
    let config = setup(&root, &herdr);
    let mut history: Value = serde_json::from_slice(&std::fs::read(&config.sessions.history_file).unwrap()).unwrap();
    for record in &mut history["sessions"].as_array_mut().unwrap()[..2] {
        record["launchOptions"] = json!({"agent":"pi","taskType":"manager","role":"manager",
            "trigger":{"model":"default","thinking":"default","skill":null,"prompt":""},"workspaceName":"bot-playground"});
    }
    std::fs::write(&config.sessions.history_file, history.to_string()).unwrap();
    let tab_release = root.path().join("release-tab");
    let start_release = root.path().join("release-start");
    herdr.set_behavior(json!({
        "tab_create_gate":{"wait_for_file":tab_release},
        "agent_start_gate":{"wait_for_file":start_release},
        "manual_launch_events":true,
        "native_session":{"source":"herdr:pi","agent":"pi","kind":"id","value":"native-shared"},
        "native_cwd":root.path()
    }));
    let server = start(&config, &herdr).await;
    let addr = server.addr();
    let first = tokio::spawn(resume(addr, "chat-one", "native-shared"));
    wait_call(&herdr, "tab_create", 1).await;
    assert_busy(addr).await;
    assert_eq!(herdr.calls().iter().filter(|c| c["kind"] == "tab_create").count(), 1);
    std::fs::write(&tab_release, b"release").unwrap();
    wait_call(&herdr, "agent_start", 1).await;
    assert_busy(addr).await;
    std::fs::write(&start_release, b"release").unwrap();
    let cwd = root.path().to_str().unwrap();
    assert!(common::wait_until(Duration::from_secs(3), || !common::read_json_lines(&herdr.path().join("started.jsonl")).is_empty()).await);
    for kind in ["launch_identity", "launch_ready"] {
        let reply = common::report_launch(&server, &herdr, "pi", cwd, "native-shared", None, kind).await;
        assert_eq!(reply.status, 200, "{kind}: {}", reply.body);
    }
    assert_busy(addr).await;
    assert!(!first.is_finished());
    let launches = common::read_json_lines(&herdr.path().join("tab-launches.jsonl"));
    let launch = &launches[0];
    let credentials = common::ChatCredentials::register(addr, "native-shared", json!({
        "cwd":cwd,"agentType":"pi","pid":43127,"launch":{"launchId":launch["launch"],"targetId":launch["target"]}
    })).await;
    assert_eq!(credentials.chat_id, "chat-one");
    assert_busy(addr).await;
    assert!(!first.is_finished());
    assert_eq!(credentials.event(addr, "heartbeat", None).await.status, 200);
    let reply = first.await.unwrap();
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(serde_json::from_str::<Value>(&reply.body).unwrap()["outcome"], "restored");
    let occupied = resume(addr, "chat-one", "native-branch").await;
    assert_eq!(occupied.status, 409, "{}", occupied.body);
    assert_eq!(serde_json::from_str::<Value>(&occupied.body).unwrap()["code"], "chat-occupied");
    let response = common::get_over_tcp(addr, "/api/chats/history?chatId=chat-one").await;
    let history: Value = serde_json::from_str(&response.body).unwrap();
    assert!(history["sessions"][0]["records"].as_array().unwrap().iter().all(|row| row["business"] == true));
    assert_eq!(herdr.calls().iter().filter(|c| c["kind"] == "agent_start").count(), 1);
    assert_eq!(herdr.tabs().len(), 1, "rejected requests leave no delayed restoration copy");
}
