//! S2/P26 combined source partition. Public HTTP + SSE, real isolated write
//! failure, external Herdr gate; only the existing PowerOff boundary is replaced.
#[path = "../common/mod.rs"]
mod common;
use common::{HerdrFixture, TempDir, TestServer, get_over_tcp, post_json_over_tcp};
use herdr_bot::{PowerOff, PowerOffFailure, clock::ManualClock, sessions::SessionsState};
use serde_json::{Value, json};
use std::{fs, path::Path, sync::{Arc, atomic::{AtomicUsize, Ordering}}, time::Duration};

#[derive(Default)]
struct RecordingPowerOff(AtomicUsize);
impl PowerOff for RecordingPowerOff {
    fn power_off(&self) -> Result<(), PowerOffFailure> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(()) // Safety boundary: never calls any OS power API.
    }
}
async fn post(server: &TestServer, path: &str, body: Value) -> Value {
    let response = post_json_over_tcp(server.addr(), path, &body.to_string()).await;
    assert!([200, 202].contains(&response.status), "{}", response.body);
    serde_json::from_str(&response.body).unwrap()
}
async fn history(server: &TestServer) -> Value {
    let response = get_over_tcp(server.addr(), "/api/chats/history").await;
    assert_eq!(response.status, 200, "{}", response.body);
    serde_json::from_str(&response.body).unwrap()
}
async fn snapshot(server: &TestServer) -> Value {
    let mut stream = common::sse::SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
    stream.next_event("snapshot").await.json()
}
async fn register(server: &TestServer, id: &str, data: Value) -> (common::ChatCredentials, Value) {
    let response = post_json_over_tcp(server.addr(), "/api/sessions/events", &json!({"kind":"register","sessionId":id,"data":data}).to_string()).await;
    let chat = common::ChatCredentials::from_registration(&response);
    (chat, serde_json::from_str(&response.body).unwrap())
}
async fn event(server: &TestServer, chat: &common::ChatCredentials, kind: &str, data: Option<Value>) {
    let response = chat.event(server.addr(), kind, data).await;
    assert_eq!(response.status, 200, "{}", response.body);
}
fn by_chat<'a>(view: &'a Value, chat_id: &str) -> &'a Value {
    view["sessions"].as_array().unwrap().iter().find(|row| row["chatId"] == chat_id).unwrap()
}
async fn creation(server: &TestServer, path: &str) -> Value {
    let response = get_over_tcp(server.addr(), path).await;
    assert_eq!(response.status, 200, "{}", response.body);
    serde_json::from_str(&response.body).unwrap()
}
async fn create_pending(server: &TestServer, fixture: &HerdrFixture, zone: &str, task: &str) -> String {
    let preview = post(server, "/api/chats/preview", json!({"zone":zone,"taskId":task})).await;
    let accepted = post(server, "/api/chats", json!({"zone":zone,"taskId":task,"chatId":preview["chatId"],"input":"/settings"})).await;
    let path = format!("/api/chats/{}", accepted["id"].as_str().unwrap());
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let view = creation(server, &path).await;
            assert_ne!(view["stage"], "failed", "{view}");
            assert_eq!(view["inputSubmitted"], false, "{view}");
            if view["agentName"].is_string() && fixture.calls().iter().any(|call| {
                call["kind"] == "agent_get" && call["target"] == view["agentName"]
            }) { break; }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.expect("this Chat's identity query reaches the external gate before input");
    path
}
async fn wait_finished(server: &TestServer, path: &str) {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let view = creation(server, path).await;
            assert_ne!(view["stage"], "failed", "{view}");
            if view["stage"] == "succeeded" {
                assert_eq!(view["inputSubmitted"], true, "{view}");
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.expect("managed Chat finishes after the native identity gate is released");
}

// A failed history write must not invalidate the admitted Chat or disturb another
// Chat's monitoring and active countdown, even when they share a native ID.
#[tokio::test]
async fn cross_source_write_failures_preserve_keep_alive_monitoring_and_countdown_for_pi_and_omp() {
    for (agent, id) in [("pi", "pi-357dc800-2546-4095-baaa-000000000011"), ("omp", "omp-357dc800-2546-4095-baaa-000000000012")] {
        let root = TempDir::new("cross-source-intent");
        let fixture = HerdrFixture::new("cross-source-herdr");
        let mut config = common::config(Path::new("unused.bat"), root.path());
        config.herdr.executable = fixture.executable().to_path_buf();
        config.herdr.workspace_name = "bot-playground".into();
        config.zones.registry_file = root.path().join("zones.json");
        config.tasks.storage_file = root.path().join("tasks.json");
        config.sessions.history_file = root.path().join("history.json");
        config.shutdown.countdown_seconds = herdr_bot::CountdownSeconds::new(3600).unwrap();
        let clock = Arc::new(ManualClock::new());
        let sessions = Arc::new(SessionsState::with_policy_and_clock(config.sessions.policy(), clock.clone()));
        let power = Arc::new(RecordingPowerOff::default());
        let server = TestServer::start_app(herdr_bot::app_with_sessions(&config, power.clone(), sessions)).await;
        fs::write(fixture.path().join("launch_endpoint.txt"), server.addr().to_string()).unwrap();
        let zone = root.path().join("zone"); fs::create_dir(&zone).unwrap();
        let zones = post(&server, "/api/zones", json!({"id": zone, "path":zone})).await;
        let zone = zones["zones"][0]["id"].as_str().unwrap();
        let tasks = post(&server, "/api/tasks", json!({"name":"Cross source", "chatName":"Zone first literal", "agent":agent,"model":"default","thinking":"default","skill":null,"prompt":""})).await;
        let first = tasks["tasks"][0]["id"].as_str().unwrap();
        let renamed = post(&server, "/api/tasks", json!({"name":"Cross source renamed", "chatName":"Zone final literal", "agent":agent,"model":"default","thinking":"default","skill":null,"prompt":""})).await;
        let renamed = renamed["tasks"].as_array().unwrap().iter().find(|t| t["name"] == "Cross source renamed").unwrap()["id"].as_str().unwrap();
        let (chat, registered) = register(&server, id, json!({"cwd":"C:/current","sessionName":"Connect first literal","agentType":agent})).await;
        assert_eq!(registered["historySaved"], true);
        let original = by_chat(&history(&server).await, &chat.chat_id).clone();
        event(&server, &chat, "state", Some(json!({"value":"working"}))).await;
        post(&server, "/api/shutdown/monitor", json!({"chatId":chat.chat_id,"selected":true})).await;
        let mut managed_ids = Vec::new();
        for (round, task, name) in [(1,first,"Zone first literal"), (2,renamed,"Zone final literal")] {
            let release = root.path().join(format!("release-{round}"));
            fixture.set_behavior(json!({"native_session":{"source":format!("herdr:{agent}"),"agent":agent,"kind":"id","value":id},"native_session_gate":{"wait_for_file":release,"timeout_ms":40000}}));
            let pending = create_pending(&server,&fixture,zone,task).await;
            clock.advance(Duration::from_secs(9));
            event(&server, &chat, "heartbeat", None).await;
            let intent_before_failure = snapshot(&server).await;
            let blocked = common::HistoryWriteBlock::new(&config.sessions.history_file);
            let (failed_chat, failed) = register(&server, id, json!({"cwd":"C:/current","sessionName":"Failed connect admission","agentType":agent})).await;
            assert_eq!(failed["outcome"], "registered");
            assert_eq!(failed["historySaved"], false);
            assert_eq!(failed["historyWarning"]["code"], "history-save-failed");
            assert_ne!(failed_chat.chat_id, chat.chat_id);
            event(&server, &failed_chat, "state", Some(json!({"value":"working"}))).await;
            clock.advance(Duration::from_secs(2));
            let current = snapshot(&server).await;
            for field in ["phase", "monitoredChatIds", "arrangementId", "deadline"] {
                assert_eq!(current["shutdown"][field], intent_before_failure["shutdown"][field], "failed history preserves shutdown {field}");
            }
            let admitted = by_chat(&current, &failed_chat.chat_id);
            assert_eq!(admitted["sessionId"], id);
            assert_eq!(admitted["online"], true);
            assert_eq!(admitted["state"], "working");
            let original_row = by_chat(&current, &chat.chat_id);
            assert_eq!(original_row["sessionId"], id);
            assert_eq!(original_row["online"], true);
            assert_eq!(original_row["state"], if round == 1 { "working" } else { "awaiting-input" });
            if round == 1 {
                assert_eq!(current["shutdown"]["monitoredChatIds"], json!([chat.chat_id]));
                assert_eq!(current["shutdown"]["phase"], "none");
            } else {
                assert_eq!(current["shutdown"]["phase"], "counting-down");
                assert_eq!(current["shutdown"]["monitoredChatIds"], json!([]));
            }
            event(&server, &failed_chat, "unregister", None).await;
            drop(blocked);
            fs::write(&release,b"identity ready").unwrap();
            wait_finished(&server, &pending).await;
            let managed = fixture.chat_registration(id);
            assert_ne!(managed.chat_id, chat.chat_id);
            assert_ne!(managed.chat_id, failed_chat.chat_id);
            assert!(!managed_ids.contains(&managed.chat_id));
            managed_ids.push(managed.chat_id.clone());
            let saved = history(&server).await;
            assert_eq!(saved["total"], 1 + round);
            assert_eq!(*by_chat(&saved, &chat.chat_id), original);
            let saved_managed = by_chat(&saved, &managed.chat_id);
            assert_eq!(saved_managed["sessionName"], name);
            assert_eq!(saved_managed["records"].as_array().unwrap().len(), 1);
            assert_eq!(saved_managed["records"][0]["sessionId"], id);
            assert_eq!(saved_managed["records"][0]["agentType"], agent);
            let after = snapshot(&server).await;
            assert_eq!(by_chat(&after, &chat.chat_id), original_row, "managed launch must not mutate the existing Chat");
            assert_eq!(by_chat(&after, &managed.chat_id)["sessionId"], id);
            for field in ["phase", "monitoredChatIds", "arrangementId", "deadline"] {
                assert_eq!(after["shutdown"][field], current["shutdown"][field], "managed history never changes shutdown {field}");
            }
            if round == 1 {
                clock.advance(Duration::from_secs(9));
                let offline = snapshot(&server).await;
                assert_eq!(by_chat(&offline, &chat.chat_id)["online"], false);
                assert_eq!(offline["shutdown"]["monitoredChatIds"], json!([chat.chat_id]));
                event(&server, &chat, "heartbeat", None).await;
                assert_eq!(by_chat(&snapshot(&server).await, &chat.chat_id)["online"], true);
                event(&server, &chat, "state", Some(json!({"value":"awaiting-input"}))).await;
                assert_eq!(snapshot(&server).await["shutdown"]["phase"], "counting-down");
            }
        }
        let saved = history(&server).await;
        assert_eq!(saved["total"], 3);
        assert_eq!(power.0.load(Ordering::SeqCst),0);
        drop(server);
        let restarted = TestServer::start_app(herdr_bot::app_with_power_off(&config,power.clone())).await;
        assert_eq!(history(&restarted).await,saved);
        let current = snapshot(&restarted).await;
        assert_eq!(current["sessions"],json!([]));
        assert_eq!(current["shutdown"]["phase"],"none");
        assert_eq!(current["shutdown"]["monitoredChatIds"],json!([]));
        assert_eq!(power.0.load(Ordering::SeqCst),0);
    }
}
