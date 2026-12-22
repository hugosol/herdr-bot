//! S2/P26 combined source partition. Public HTTP + SSE, real isolated write
//! failure, external Herdr gate; only the existing PowerOff boundary is replaced.
#[path = "../common/mod.rs"]
mod common;
use common::{HerdrFixture, TempDir, TestServer, get_over_tcp, post_json_over_tcp};
use pi_argonauts::{PowerOff, PowerOffFailure, clock::ManualClock, sessions::SessionsState};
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
    let response = get_over_tcp(server.addr(), "/api/agents/history").await;
    assert_eq!(response.status, 200, "{}", response.body);
    serde_json::from_str(&response.body).unwrap()
}
async fn snapshot(server: &TestServer) -> Value {
    let mut stream = common::sse::SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
    stream.next_event("snapshot").await.json()
}
async fn event(server: &TestServer, agent: &common::AgentCredentials, kind: &str, data: Option<Value>) {
    let response = agent.event(server.addr(), kind, data).await;
    assert_eq!(response.status, 200, "{}", response.body);
}
fn by_agent<'a>(view: &'a Value, agent_id: &str) -> &'a Value {
    view["sessions"].as_array().unwrap().iter().find(|row| row["agentId"] == agent_id).unwrap()
}
async fn launch_view(server: &TestServer, path: &str) -> Value {
    let response = get_over_tcp(server.addr(), path).await;
    assert_eq!(response.status, 200, "{}", response.body);
    serde_json::from_str(&response.body).unwrap()
}
async fn launch_pending(server: &TestServer, fixture: &HerdrFixture, dock: &str, task: &str) -> String {
    let preview = post(server, "/api/agents/preview", json!({"dock":dock,"taskId":task})).await;
    let offset = fixture.calls().len();
    let accepted = post(server, "/api/agents", json!({"dock":dock,"taskId":task,"agentNo":preview["agentNo"],"quickTitle":"Cross-source launch","input":"/settings"})).await;
    let path = format!("/api/agents/{}", accepted["launchId"].as_str().unwrap());
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let view = launch_view(server, &path).await;
            assert_ne!(view["stage"], "failed", "{view}");
            assert_eq!(view["inputSubmitted"], false, "{view}");
            if fixture.calls()[offset..].iter().any(|call| call["kind"] == "agent_get") { break; }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.expect("this Agent's identity query reaches the external gate before input");
    path
}
async fn wait_finished(server: &TestServer, path: &str) {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let view = launch_view(server, path).await;
            assert_ne!(view["stage"], "failed", "{view}");
            if view["stage"] == "succeeded" {
                assert_eq!(view["inputSubmitted"], true, "{view}");
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.expect("managed Agent finishes after the native identity gate is released");
}

// A failed history write must not admit a new Agent or disturb another Agent's
// existing monitoring and active countdown.
#[tokio::test]
async fn cross_source_write_failures_preserve_keep_alive_monitoring_and_countdown_for_pi_and_omp() {
    for (harness, id) in [("pi", "pi-357dc800-2546-4095-baaa-000000000011"), ("omp", "omp-357dc800-2546-4095-baaa-000000000012")] {
        let root = TempDir::new("cross-source-intent");
        let fixture = HerdrFixture::new("cross-source-herdr");
        let mut config = common::config(Path::new("unused.bat"), root.path());
        config.agent_host = crate::common::tui(fixture.executable());
        config.tasks.storage_file = root.path().join("tasks.json");
        config.shutdown.countdown_seconds = pi_argonauts::CountdownSeconds::new(3600).unwrap();
        let clock = Arc::new(ManualClock::new());
        let sessions = Arc::new(SessionsState::with_policy_and_clock(config.sessions.policy(), clock.clone()));
        let power = Arc::new(RecordingPowerOff::default());
        let server = TestServer::start_app(pi_argonauts::app_with_sessions(&config, power.clone(), sessions)).await;
        fs::write(fixture.path().join("launch_endpoint.txt"), server.addr().to_string()).unwrap();
        let dock = root.path().join("dock"); fs::create_dir(&dock).unwrap();
        let docks = post(&server, "/api/docks", json!({"id": dock, "path":dock})).await;
        let dock = docks["docks"][0]["id"].as_str().unwrap();
        let tasks = post(&server, "/api/tasks", json!({"name":"Cross source", "harness":harness,"model":"default","thinking":"default","skill":null,"prompt":""})).await;
        let first = tasks["tasks"][0]["id"].as_str().unwrap();
        let renamed = post(&server, "/api/tasks", json!({"name":"Cross source renamed", "harness":harness,"model":"default","thinking":"default","skill":null,"prompt":""})).await;
        let renamed = renamed["tasks"].as_array().unwrap().iter().find(|t| t["name"] == "Cross source renamed").unwrap()["id"].as_str().unwrap();
        let agent = common::AgentCredentials::register(server.addr(), id, json!({"cwd":"C:/current","sessionName":"Connect first literal","harness":harness})).await;
        let original = by_agent(&history(&server).await, &agent.agent_id).clone();
        event(&server, &agent, "state", Some(json!({"value":"working"}))).await;
        post(&server, "/api/shutdown/monitor", json!({"agentId":agent.agent_id,"selected":true})).await;
        let mut managed_ids = Vec::new();
        for (round, task, name) in [(1,first,"[Cross source] dock · Cross-source launch"),
            (2,renamed,"[Cross source renamed] dock · Cross-source launch")] {
            let release = root.path().join(format!("release-{round}"));
            let managed_native = format!("{id}-managed-{round}");
            fixture.set_behavior(json!({"native_session":{"source":format!("herdr:{harness}"),"agent":harness,"kind":"id","value":managed_native},"native_session_gate":{"wait_for_file":release,"timeout_ms":40000}}));
            let pending = launch_pending(&server,&fixture,dock,task).await;
            clock.advance(Duration::from_secs(9));
            event(&server, &agent, "heartbeat", None).await;
            let intent_before_failure = snapshot(&server).await;
            let blocked = common::HistoryWriteBlock::new(&config.data_directory);
            let failed_native = format!("{id}-failed-{round}");
            let receipt = post_json_over_tcp(server.addr(), "/api/sessions/events", &json!({
                "kind":"register", "sessionId":failed_native, "data":{"cwd":"C:/current","sessionName":"Failed connect admission","harness":harness,
                    "forkSources":[{"kind":"root","sessionId":failed_native}]}
            }).to_string()).await;
            assert_eq!(receipt.status, 500);
            let failed: Value = serde_json::from_str(&receipt.body).unwrap();
            assert_eq!(failed["code"], "history-save-failed");
            assert!(failed.get("token").is_none());
            let readable = history(&server).await;
            assert_eq!(readable["total"], round);
            assert_eq!(*by_agent(&readable, &agent.agent_id), original);
            clock.advance(Duration::from_secs(2));
            let current = snapshot(&server).await;
            for field in ["phase", "monitoredAgentIds", "arrangementId", "deadline"] {
                assert_eq!(current["shutdown"][field], intent_before_failure["shutdown"][field], "failed history preserves shutdown {field}");
            }
            assert!(!current["sessions"].as_array().unwrap().iter().any(|row| row["sessionId"] == failed_native));
            let original_row = by_agent(&current, &agent.agent_id);
            assert_eq!(original_row["sessionId"], id);
            assert_eq!(original_row["online"], true);
            assert_eq!(original_row["state"], if round == 1 { "working" } else { "awaiting-input" });
            if round == 1 {
                assert_eq!(current["shutdown"]["monitoredAgentIds"], json!([agent.agent_id]));
                assert_eq!(current["shutdown"]["phase"], "none");
            } else {
                assert_eq!(current["shutdown"]["phase"], "counting-down");
                assert_eq!(current["shutdown"]["monitoredAgentIds"], json!([]));
            }
            drop(blocked);
            fs::write(&release,b"identity ready").unwrap();
            wait_finished(&server, &pending).await;
            let managed = fixture.agent_registration(&managed_native);
            assert_ne!(managed.agent_id, agent.agent_id);
            assert!(!managed_ids.contains(&managed.agent_id));
            managed_ids.push(managed.agent_id.clone());
            let saved = history(&server).await;
            assert_eq!(saved["total"], 1 + round);
            assert_eq!(*by_agent(&saved, &agent.agent_id), original);
            let saved_managed = by_agent(&saved, &managed.agent_id);
            assert_eq!(saved_managed["records"][0]["launchTitle"], name);
            assert_eq!(saved_managed["records"].as_array().unwrap().len(), 1);
            assert_eq!(saved_managed["records"][0]["sessionId"], managed_native);
            assert_eq!(saved_managed["records"][0]["harness"], harness);
            let after = snapshot(&server).await;
            assert_eq!(by_agent(&after, &agent.agent_id), original_row, "managed launch must not mutate the existing Agent");
            assert_eq!(by_agent(&after, &managed.agent_id)["sessionId"], managed_native);
            for field in ["phase", "monitoredAgentIds", "arrangementId", "deadline"] {
                assert_eq!(after["shutdown"][field], current["shutdown"][field], "managed history never changes shutdown {field}");
            }
            if round == 1 {
                clock.advance(Duration::from_secs(9));
                let offline = snapshot(&server).await;
                assert_eq!(by_agent(&offline, &agent.agent_id)["online"], false);
                assert_eq!(offline["shutdown"]["monitoredAgentIds"], json!([agent.agent_id]));
                event(&server, &agent, "heartbeat", None).await;
                assert_eq!(by_agent(&snapshot(&server).await, &agent.agent_id)["online"], true);
                event(&server, &agent, "state", Some(json!({"value":"awaiting-input"}))).await;
                assert_eq!(snapshot(&server).await["shutdown"]["phase"], "counting-down");
            }
        }
        let saved = history(&server).await;
        assert_eq!(saved["total"], 3);
        assert_eq!(power.0.load(Ordering::SeqCst),0);
        drop(server);
        let restarted = TestServer::start_app(pi_argonauts::app_with_power_off(&config,power.clone())).await;
        assert_eq!(history(&restarted).await,saved);
        let current = snapshot(&restarted).await;
        assert_eq!(current["sessions"],json!([]));
        assert_eq!(current["shutdown"]["phase"],"none");
        assert_eq!(current["shutdown"]["monitoredAgentIds"],json!([]));
        assert_eq!(power.0.load(Ordering::SeqCst),0);
    }
}
