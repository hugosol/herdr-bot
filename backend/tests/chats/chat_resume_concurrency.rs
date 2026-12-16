//! Resume admission at approved S2/S3: independent TCP requests, real CLI adapter, external gates/records.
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
fn config_for(root: &TempDir, herdr: &HerdrFixture) -> herdr_bot::Config {
    let mut config = common::config(Path::new("unused.bat"), root.path());
    config.agent_host = crate::common::tui(herdr.executable());
    config.sessions.history_file = root.path().join("history.json");
    config.tasks.storage_file = root.path().join("tasks.json");
    config
}
fn setup(root: &TempDir, herdr: &HerdrFixture) -> herdr_bot::Config {
    let config = config_for(root, herdr);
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
    independent_config.agent_host = crate::common::tui(independent_host.executable());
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
        "cwd":cwd,"agentType":"pi","pid":common::read_json_lines(&herdr.path().join("started.jsonl"))[0]["pid"],"sessionName":"recovery contender",
        "launch":{"launchId":launch["launch"]}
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

fn protected_setup(root: &TempDir, herdr: &HerdrFixture) -> herdr_bot::Config {
    let config = config_for(root, herdr);
    let protected = |id: &str| json!({"chatId":"chat-one","sessionId":id,"agentType":"pi",
        "firstRecordedAt":1,"cwd":root.path(),"sourceTaskId":"report-task","launchOptions":{
            "agent":"pi","taskType":"normal","role":"standalone",
            "trigger":{"model":"default","thinking":"default","prompt":""},
            "origin":{"kind":"delegation","id":"delegated"}
        }});
    std::fs::write(&config.sessions.history_file, json!({"version":1,
        "chats":[{"chatId":"chat-one","firstRecordedAt":1}],
        "sessions":[protected("left"), protected("right"),
            {"chatId":"chat-one","sessionId":"ordinary","agentType":"pi","firstRecordedAt":2,"cwd":root.path()}]
    }).to_string()).unwrap();
    std::fs::write(config.sessions.history_file.with_extension("delegations.json"), json!({
        "version":1,"records":[{"id":"delegated","chatId":"chat-one",
            "facts":{"chiefChatId":"chief","taskId":"report-task","invocationDigest":"digest","outputRule":[]},
            "creation":{"id":"creation","name":"Report","zone":"work","taskId":"report-task","stage":"succeeded","inputSubmitted":true}
        }]
    }).to_string()).unwrap();
    config
}

// P19 (S2/S3): configured report tools alone cannot turn an ordinary
// registration into a business admission when the extension did not load.
#[tokio::test]
async fn protected_resume_cannot_grant_business_access_to_an_ordinary_registration() {
    let root = TempDir::new("missing report tool");
    let herdr = HerdrFixture::new("missing report tool");
    let config = protected_setup(&root, &herdr);
    let server = start(&config, &herdr).await;
    let addr = server.addr();
    herdr.set_behavior(json!({"manual_launch_events":true,"native_cwd":root.path(),
        "native_session":{"source":"herdr:pi","agent":"pi","kind":"id","value":"left"}}));
    let pending = tokio::spawn(resume(addr, "chat-one", "left"));
    assert!(common::wait_until(Duration::from_secs(5), || !common::read_json_lines(&herdr.path().join("started.jsonl")).is_empty()).await);
    let cwd = root.path().to_str().unwrap();
    let identity = common::report_launch(&server, &herdr, "pi", cwd, "left", None, "launch_identity").await;
    assert_eq!(identity.status, 200);
    let launches = common::read_json_lines(&herdr.path().join("tab-launches.jsonl"));
    let launch = &launches[0];
    let request = json!({"kind":"register","sessionId":"left","data":{
        "cwd":cwd,"agentType":"pi","pid":common::read_json_lines(&herdr.path().join("started.jsonl"))[0]["pid"],"business":false,
        "launch":{"launchId":launch["launch"]}
    }});
    let denied = post_json_over_tcp(addr, "/api/sessions/events", &request.to_string()).await;
    assert_eq!(denied.status, 409);
    let denial: Value = serde_json::from_str(&denied.body).unwrap();
    assert_eq!(denial["code"], "chat-role-conflict");
    assert!(denial.get("token").is_none());
    let result = tokio::time::timeout(Duration::from_secs(3), pending).await.unwrap().unwrap();
    assert_eq!(serde_json::from_str::<Value>(&result.body).unwrap()["code"], "chat-role-conflict");
    let mut feed = common::sse::SseConnection::open(addr, "/api/sessions/events", &[]).await;
    assert_eq!(feed.next_event("snapshot").await.json()["sessions"], json!([]));
}

// P19 (S2/S3): two records have a verified chief-report origin. A session-only
// permit would let both launches through; a Chat-wide lock would reject ordinary siblings.
#[tokio::test]
async fn protected_resume_excludes_only_competing_admissions_through_offline_retention() {
    use herdr_bot::{clock::ManualClock, sessions::SessionsState};

    let root = TempDir::new("protected resume scopes");
    let herdr = HerdrFixture::new("protected resume scopes");
    let config = protected_setup(&root, &herdr);
    let clock = Arc::new(ManualClock::new());
    let sessions = Arc::new(SessionsState::with_policy_and_clock(config.sessions.policy(), clock.clone()));
    let (app, _) = herdr_bot::app_with_state(&config, Arc::new(NeverPowerOff), sessions.clone());
    let server = TestServer::start_app(app).await;
    let addr = server.addr();
    std::fs::write(herdr.path().join("launch_endpoint.txt"), addr.to_string()).unwrap();
    let behavior = |id: &str| json!({"native_session":{"source":"herdr:pi","agent":"pi","kind":"id","value":id},"native_cwd":root.path()});
    let release = root.path().join("release");
    let mut held = behavior("left");
    held["agent_start_gate"] = json!({"wait_for_file":release});
    herdr.set_behavior(held);
    let first = tokio::spawn(resume(addr, "chat-one", "left"));
    wait_call(&herdr, "agent_start", 1).await;
    let refused = |reply: common::HttpResponse, code: &str| {
        assert_eq!(reply.status, 409, "{}", reply.body);
        assert_eq!(serde_json::from_str::<Value>(&reply.body).unwrap()["code"], code);
    };
    for id in ["left", "right"] {
        let reply = tokio::time::timeout(Duration::from_secs(3), resume(addr, "chat-one", id)).await
            .expect("competing Resume must be refused, not queued");
        refused(reply, "resume-in-progress");
    }
    std::fs::write(release, b"release").unwrap();
    let granted = first.await.unwrap();
    assert_eq!(granted.status, 200, "{}", granted.body);
    let winner = herdr.chat_registration("left");
    assert_eq!(winner.chat_id, "chat-one");
    refused(resume(addr, "chat-one", "right").await, "chat-occupied");
    clock.advance(Duration::from_secs(11));
    sessions.scan_expired().await;
    refused(resume(addr, "chat-one", "left").await, "session-occupied");
    refused(resume(addr, "chat-one", "right").await, "chat-occupied");
    herdr.set_behavior(behavior("ordinary"));
    let ordinary = resume(addr, "chat-one", "ordinary").await;
    assert_eq!(ordinary.status, 200, "{}", ordinary.body);
    let mut feed = common::sse::SseConnection::open(addr, "/api/sessions/events", &[]).await;
    let snapshot = feed.next_event("snapshot").await.json();
    let rows = snapshot["sessions"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    for (id, protected) in [("left", true), ("ordinary", false)] {
        let row = rows.iter().find(|row| row["sessionId"] == id).unwrap();
        assert_eq!(row["chatId"], "chat-one");
        assert_eq!(row["business"], protected);
        assert_eq!(row["online"], !protected);
    }
    assert_eq!(winner.event(addr, "unregister", None).await.status, 200);
    herdr.set_behavior(behavior("right"));
    let next = resume(addr, "chat-one", "right").await;
    assert_eq!(next.status, 200, "{}", next.body);
    assert_eq!(herdr.chat_registration("right").chat_id, "chat-one");
    assert_eq!(herdr.tabs().len(), 3, "refused operations must never launch");
}
