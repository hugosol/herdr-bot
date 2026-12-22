//! Approved seams S2/S4: public HTTP and the external Herdr process.
#[path = "../common/mod.rs"]
mod common;
use common::{HerdrFixture, TempDir, TestServer, get_over_tcp, post_json_over_tcp};
use serde_json::{Value, json};
use std::{fs, sync::Arc, time::Duration};
struct NeverPowerOff;
impl pi_argonauts::PowerOff for NeverPowerOff {
    fn power_off(&self) -> Result<(), pi_argonauts::PowerOffFailure> { panic!("history must not power off") }
}
async fn start(herdr: &HerdrFixture, root: &TempDir) -> TestServer {
    let server = TestServer::start_app(pi_argonauts::app_with_power_off(&configuration(herdr, root), Arc::new(NeverPowerOff))).await;
    fs::write(herdr.path().join("launch_endpoint.txt"), server.addr().to_string()).unwrap();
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
fn configuration(herdr: &HerdrFixture, root: &TempDir) -> pi_argonauts::Config {
    let mut config = common::config(std::path::Path::new("unused.bat"), root.path());
    config.shutdown.countdown_seconds = pi_argonauts::CountdownSeconds::new(600).unwrap();
    config.agent_host = crate::common::tui(herdr.executable());
    config.docks.registry_file = root.path().join("docks.json");
    config.tasks.storage_file = root.path().join("tasks.json");
    config
}
async fn setup(herdr: &HerdrFixture, root: &TempDir) -> (TestServer, String, String) {
    let server = start(herdr, root).await;
    let dock = root.path().join("project");
    fs::create_dir_all(&dock).unwrap();
    let docks = post(&server, "/api/docks", json!({"id": dock, "path":dock})).await;
    let dock = docks["docks"][0]["id"].as_str().unwrap().to_owned();
    let tasks = post(&server, "/api/tasks", json!({
        "name":"Pi native history", "harness":"pi",
        "model":"default","thinking":"default","skill":null,"prompt":""
    })).await;
    let id = tasks["tasks"].as_array().unwrap().iter().find(|t| t["name"] == "Pi native history").unwrap()["id"].as_str().unwrap().to_owned();
    (server, dock, id)
}
async fn begin(server: &TestServer, dock: &str, task: &str) -> String {
    let preview = post(server, "/api/agents/preview", json!({"dock":dock,"taskId":task})).await;
    let accepted = post(server, "/api/agents", json!({"dock":dock,"taskId":task,"agentNo":preview["agentNo"],"quickTitle":"  Pi Dock Name  ","input":"/settings"})).await;
    accepted["launchId"].as_str().unwrap().to_owned()
}
async fn wait_launch(server: &TestServer, id: &str, stages: &[&str]) -> Value {
    let path = format!("/api/agents/{id}");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    loop {
        let view = get(server, &path).await;
        let stage = view["stage"].as_str().unwrap();
        if stages.contains(&stage) { return view; }
        assert!(!["succeeded", "failed"].contains(&stage) && tokio::time::Instant::now() < deadline, "launch did not reach {stages:?}: {view}");
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
}
async fn launch_agent(server: &TestServer, dock: &str, task: &str) -> Value {
    let id = begin(server, dock, task).await;
    wait_launch(server, &id, &["succeeded", "failed"]).await
}
async fn wait_history(server: &TestServer, id: &str) -> Value {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let history = get(server, "/api/agents/history").await;
        if let Some(row) = history["sessions"].as_array().unwrap().iter().find(|r| r["records"].as_array().unwrap().iter().any(|native| native["sessionId"] == id)) { return row.clone(); }
        assert!(tokio::time::Instant::now() < deadline, "missing exact native id {id}: {history}");
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
}

// A blank prefix and malformed body distinguish exact native header selection
// from a first-line assumption, body import, or selection of the newest file.
#[tokio::test(flavor="multi_thread")]
async fn managed_pi_collects_exact_header_and_leaves_native_files_untouched() {
    let herdr = HerdrFixture::new("pi-history");
    let root = TempDir::new("pi-history-storage");
    let native = root.path().join("exact-native.jsonl");
    let bytes = b"\n{\"type\":\"session\",\"id\":\"pi-native-full-001\",\"cwd\":\"C:/native/actual\"}\nnot session JSON body\n";
    fs::write(&native, bytes).unwrap();
    let old = root.path().join("newest-decoy.jsonl");
    fs::write(&old, b"{\"type\":\"session\",\"id\":\"wrong-decoy\"}\n").unwrap();
    let attached = root.path().join("newest-decoy.records");
    fs::create_dir(&attached).unwrap();
    fs::write(attached.join("tool.bin"), b"\0old-pi-attached\xff\r\n").unwrap();
    fs::create_dir(attached.join("empty")).unwrap();
    herdr.set_behavior(json!({"native_session":{"source":"herdr:pi","agent":"pi","kind":"path","value":native}}));
    let (server, dock, task) = setup(&herdr, &root).await;
    let created = launch_agent(&server, &dock, &task).await;
    assert_eq!(created["stage"], "succeeded");
    let row = wait_history(&server, "pi-native-full-001").await;
    assert_eq!(row["records"][0]["cwd"], dock);
    assert_eq!(row["records"][0]["launchTitle"], "[Pi native history] project · Pi Dock Name");
    assert_eq!(row["records"][0]["harness"], "pi");
    assert_eq!(get(&server, "/api/agents/history").await["total"], 1);
    let mut observation = common::sse::SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
    let agent = herdr.agent_registration("pi-native-full-001");
    assert_eq!(row["agentId"], agent.agent_id);
    assert_eq!(created["agentId"], agent.agent_id);
    let sessions = observation.next_frame().await.json()["sessions"].clone();
    assert_eq!(sessions[0]["agentId"], agent.agent_id);
    assert_eq!(sessions[0]["sessionId"], "pi-native-full-001");
    assert_eq!(fs::read(native).unwrap(), bytes);
    assert_eq!(fs::read(old).unwrap(), b"{\"type\":\"session\",\"id\":\"wrong-decoy\"}\n");
    assert_eq!(fs::read(attached.join("tool.bin")).unwrap(), b"\0old-pi-attached\xff\r\n");
    assert_eq!(fs::read_dir(&attached).unwrap().count(), 2);
    assert_eq!(fs::read_dir(attached.join("empty")).unwrap().count(), 0);
}

async fn wait_get(herdr: &HerdrFixture) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !herdr.calls().iter().any(|c| c["kind"] == "agent_get") {
        assert!(tokio::time::Instant::now() < deadline, "identity read never started");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

// Publish the exact native header and correlated ready at 29 elapsed seconds,
// inside the production 30-second initialization budget. Awaiting readiness
// must not submit an initial turn or write history.
#[tokio::test]
async fn pi_exact_header_can_arrive_before_the_total_deadline() {
    let herdr = HerdrFixture::new("pi-late-header");
    let root = TempDir::new("pi-late-header");
    let native = root.path().join("exact-late.jsonl");
    herdr.set_behavior(json!({"manual_launch_events":true,"native_session":{"source":"herdr:pi","agent":"pi","kind":"path","value":native}}));
    let (server, dock, task) = setup(&herdr, &root).await;
    let id = begin(&server, &dock, &task).await;
    wait_launch(&server, &id, &["initializing"]).await;
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(29)).await;
    tokio::time::resume();
    assert_eq!(get(&server, "/api/agents/history").await["total"], 0);
    assert!(!herdr.calls().iter().any(|c| c["kind"] == "connect_input"));
    fs::write(&native, b"{\"type\":\"session\",\"id\":\"pi-header-at-29s\",\"cwd\":\"C:/late/exact\"}\n").unwrap();
    let agent = common::report_ready(&server, &herdr, "pi", &dock, "pi-header-at-29s", Some(&native)).await;
    wait_launch(&server, &id, &["succeeded"]).await;
    let row = wait_history(&server, "pi-header-at-29s").await;
    assert_eq!(row["agentId"], agent.agent_id);
    assert_eq!(row["records"][0]["cwd"], dock);
    assert_eq!(herdr.calls().iter().filter(|c| c["kind"] == "connect_input").count(), 1);
}

// A missing ready event, an unreadable native header, and a still-running
// external query each prevent submission. Late evidence must not restart
// reads or save history, and cannot alter the current session or shutdown.
#[tokio::test]
async fn pi_identity_budget_ends_reads_and_never_collects_late_identity() {
    for failure in ["missing", "header-unreadable", "query-pending"] {
        let herdr = HerdrFixture::new(failure);
        let root = TempDir::new(failure);
        let native = root.path().join("late.jsonl");
        let release = root.path().join("release-query");
        let mut behavior = match failure {
            "header-unreadable" => json!({"native_session":{"source":"herdr:pi","agent":"pi","kind":"path","value":native}}),
            "query-pending" => json!({"native_session_gate":{"wait_for_file":release,"timeout_ms":60000}}),
            _ => json!({}),
        };
        behavior["manual_launch_events"] = json!(true);
        herdr.set_behavior(behavior);
        let (server, dock, task) = setup(&herdr, &root).await;
        let id = begin(&server, &dock, &task).await;
        // Foreground ownership is now checked during launch, before initialization.
        if failure == "query-pending" { wait_get(&herdr).await; }
        else { wait_launch(&server, &id, &["initializing"]).await; }
        if failure == "header-unreadable" {
            // A missing file is legal for a not-yet-persisted session.
            fs::write(&native, b"{\"type\":").unwrap();
            let rejected = common::report_launch(&server, &herdr, "pi", &dock, "pi-too-late", Some(&native), "launch_identity").await;
            assert_eq!(rejected.status, 409, "{}", rejected.body);
        }
        let control = common::register_working_monitor(server.addr(), "current-timeout-control", "pi").await;
        let mut before = common::sse::SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
        let before = before.next_frame().await.json();
        let expire = async {
            tokio::time::pause();
            tokio::time::advance(Duration::from_secs(31)).await;
            tokio::time::resume();
        };
        if failure == "query-pending" {
            let (rejected, ()) = tokio::join!(common::report_launch(&server, &herdr, "pi", &dock, "pi-too-late", None, "launch_identity"), expire);
            assert_eq!(rejected.status, 409, "{}", rejected.body);
        } else { expire.await; }
        let created = wait_launch(&server, &id, &["failed"]).await;
        let reads_at_expiry = herdr.calls().iter().filter(|c| c["kind"] == "agent_get").count();
        fs::write(&native, b"{\"type\":\"session\",\"id\":\"pi-too-late\",\"cwd\":\"C:/late\"}\n").unwrap();
        herdr.set_behavior(json!({"native_session":{"source":"herdr:pi","agent":"pi","kind":"path","value":native}}));
        fs::write(release, b"release").unwrap();
        let late = common::report_launch(&server, &herdr, "pi", &dock, "pi-too-late", Some(&native), "launch_ready").await;
        assert_eq!(late.status, 409, "{}", late.body);
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(get(&server, "/api/agents/history").await["total"], 1, "{failure}");
        let mut after = common::sse::SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
        let after = after.next_frame().await.json();
        assert_eq!(after["sessions"], before["sessions"]);
        assert_eq!(after["shutdown"]["monitoredAgentIds"], json!([control.agent_id]));
        assert_eq!(after["shutdown"]["phase"], "none");
        assert_eq!(herdr.calls().iter().filter(|c| c["kind"] == "agent_get").count(), reads_at_expiry, "{failure}: reads after deadline");
        assert!(!herdr.calls().iter().any(|c| c["kind"] == "connect_input"));
        let view = get(&server, &format!("/api/agents/{id}")).await;
        assert_eq!(view, created);
    }
}

// P17/P26: while the first exact query is unresolved, another launch,
// register and a fresh SSE snapshot must advance. Collection cannot change
// keepAlive, monitoring or countdown intent or establish current registration.
#[tokio::test(flavor="multi_thread")]
async fn pi_pending_identity_does_not_hold_launch_or_current_state() {
    let herdr = HerdrFixture::new("pi-independent");
    let root = TempDir::new("pi-independent");
    let release = root.path().join("release");
    herdr.set_behavior(json!({"native_session_gate":{"wait_for_file":release,"timeout_ms":60000},"native_session":{"source":"herdr:pi","agent":"pi","kind":"id","value":"pi-first-independent"}}));
    let (server, dock, task) = setup(&herdr, &root).await;
    let first = begin(&server, &dock, &task).await;
    wait_get(&herdr).await;
    let pending = get(&server, &format!("/api/agents/{first}")).await;
    assert_eq!(pending["inputSubmitted"], false);
    herdr.set_behavior(json!({"native_session_gate":{"match":common::read_json_lines(&herdr.path().join("started.jsonl"))[0]["name"],"wait_for_file":release,"timeout_ms":60000},"native_session":{"source":"herdr:pi","agent":"pi","kind":"id","value":"pi-second-independent"}}));
    assert_eq!(launch_agent(&server, &dock, &task).await["stage"], "succeeded");
    wait_history(&server, "pi-second-independent").await;
    assert_eq!(get(&server, &format!("/api/agents/{first}")).await, pending);
    assert_eq!(herdr.calls().iter().filter(|c| c["kind"] == "connect_input").count(), 1);
    let control = common::register_working_monitor(server.addr(), "current-untouched", "pi").await;
    let mut observation = common::sse::SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
    let before = observation.next_frame().await.json();
    let before_rows = before["sessions"].as_array().unwrap();
    assert_eq!(before_rows.len(), 2);
    assert!(before_rows.iter().any(|row| row["agentId"] == control.agent_id && row["online"] == true && row["state"] == "working"));
    assert!(!release.exists());
    fs::write(release, b"release").unwrap();
    wait_launch(&server, &first, &["succeeded"]).await;
    wait_history(&server, "pi-first-independent").await;
    let mut after = common::sse::SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
    let after = after.next_frame().await.json();
    let rows = after["sessions"].as_array().unwrap();
    assert_eq!(rows.len(), before_rows.len() + 1);
    for row in before_rows { assert!(rows.contains(row)); }
    let admitted = herdr.agent_registration("pi-first-independent");
    assert!(rows.iter().any(|row| row["agentId"] == admitted.agent_id));
    assert_eq!(after["shutdown"]["monitoredAgentIds"], json!([control.agent_id]));
    assert_eq!(after["shutdown"]["phase"], "none");
    assert_eq!(herdr.calls().iter().filter(|c| c["kind"] == "connect_input").count(), 2);
}

// P22/P26/P30: a real write failure must be terminal for this collection,
// independent of the current member's keepAlive and armed completion watcher.
// Restoring storage without another event exposes any hidden save retry.
#[tokio::test]
async fn pi_save_failure_does_not_retry_or_change_current_intent() {
    let herdr = HerdrFixture::new("pi-save-failure");
    let root = TempDir::new("pi-save-failure");
    herdr.set_behavior(json!({"manual_launch_events":true,"native_session":{"source":"herdr:pi","agent":"pi","kind":"id","value":"pi-save-once"}}));
    let (server, dock, task) = setup(&herdr, &root).await;
    let control = common::register_working_monitor(server.addr(), "current-save-control", "pi").await;
    let mut before = common::sse::SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
    let before = before.next_frame().await.json();
    let blocked = common::HistoryWriteBlock::new(&root.path().join(".data"));
    let id = begin(&server, &dock, &task).await;
    common::report_history_write_failure(server.addr(), &herdr, "pi", &dock, "pi-save-once").await;
    assert_eq!(get(&server, "/api/agents/history").await["total"], 1);
    drop(blocked);
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(31)).await;
    tokio::time::resume();
    wait_launch(&server, &id, &["failed"]).await;
    assert!(!herdr.calls().iter().any(|c| c["kind"] == "connect_input"));
    let history = get(&server, "/api/agents/history").await;
    assert_eq!(history["total"], 1);
    assert_eq!(history["sessions"][0]["agentId"], control.agent_id);
    assert_eq!(history["sessions"][0]["records"][0]["sessionId"], "current-save-control");
    let mut after = common::sse::SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
    let after = after.next_frame().await.json();
    assert_eq!(after["sessions"], before["sessions"]);
    assert_eq!(after["shutdown"]["monitoredAgentIds"], json!([control.agent_id]));
    assert_eq!(after["shutdown"]["phase"], "none");
    drop(server);
    let server = start(&herdr, &root).await;
    let mut restarted = common::sse::SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
    let restarted = restarted.next_frame().await.json();
    assert_eq!(restarted["sessions"], json!([]));
    assert_eq!(restarted["shutdown"]["monitoredAgentIds"], json!([]));
    assert_eq!(restarted["shutdown"]["phase"], "none");
    assert_eq!(get(&server, "/api/agents/history").await["total"], 1);
}

// P26: an already-running countdown keeps the same arrangement/deadline
// across successful collection, missing identity and a real save failure.
#[tokio::test]
async fn pi_history_outcomes_never_cancel_or_reschedule_an_existing_countdown() {
    for outcome in ["success", "timeout", "save-failed"] {
        let herdr = HerdrFixture::new(outcome);
        let root = TempDir::new(outcome);
        let release = root.path().join("release");
        herdr.set_behavior(json!({"manual_launch_events":outcome != "success","native_session_gate":{"wait_for_file":release,"timeout_ms":60000},"native_session":{"source":"herdr:pi","agent":"pi","kind":"id","value":"pi-countdown-outcome"}}));
        let (server, dock, task) = setup(&herdr, &root).await;
        let started = common::post_over_tcp(server.addr(), "/api/shutdown/start").await;
        assert!((200..300).contains(&started.status), "{}", started.body);
        let mut before = common::sse::SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
        let before = before.next_frame().await.json();
        assert_eq!(before["shutdown"]["phase"], "counting-down");
        let blocked = (outcome == "save-failed")
            .then(|| common::HistoryWriteBlock::new(&root.path().join(".data")));
        let id = begin(&server, &dock, &task).await;
        if outcome == "timeout" {
            fs::write(&release, b"allow foreground proof, withhold admission").unwrap();
            wait_launch(&server, &id, &["initializing"]).await;
            tokio::time::pause();
            tokio::time::advance(Duration::from_secs(31)).await;
            tokio::task::yield_now().await;
            tokio::time::resume();
            wait_launch(&server, &id, &["failed"]).await;
        } else {
            fs::write(&release, b"release").unwrap();
            if outcome == "success" {
                wait_launch(&server, &id, &["succeeded"]).await;
                wait_history(&server, "pi-countdown-outcome").await;
            } else {
                common::report_history_write_failure(server.addr(), &herdr, "pi", &dock, "pi-countdown-outcome").await;
            }
        }
        drop(blocked);
        assert_eq!(get(&server, "/api/agents/history").await["total"], if outcome == "success" { 1 } else { 0 }, "{outcome}");
        let mut after = common::sse::SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
        let after = after.next_frame().await.json();
        for field in ["phase", "arrangementId", "deadline", "monitoredAgentIds"] {
            assert_eq!(after["shutdown"][field], before["shutdown"][field], "{outcome}: {field}");
        }
        let rows = after["sessions"].as_array().unwrap();
        assert_eq!(rows.len(), usize::from(outcome == "success"));
        if outcome == "success" {
            assert_eq!(rows[0]["agentId"], herdr.agent_registration("pi-countdown-outcome").agent_id);
        }
        let cancelled = common::post_over_tcp(server.addr(), "/api/shutdown/cancel").await;
        assert!((200..300).contains(&cancelled.status), "{}", cancelled.body);
    }
}
// A failed start leaves no record. Prompt failure retains the already admitted Agent.
#[tokio::test(flavor="multi_thread")]
async fn failed_pi_start_never_admits_but_prompt_failure_preserves_admitted_agent() {
    for failure in ["fail_agent_start", "fail_prompt"] {
        let herdr = HerdrFixture::new(failure);
        let root = TempDir::new(failure);
        let mut behavior = json!({"native_session":{"source":"herdr:pi","agent":"pi","kind":"id","value":"pi-unconfirmed-id"}});
        behavior[failure] = json!(true);
        herdr.set_behavior(behavior);
        let (server, dock, task) = setup(&herdr, &root).await;
        assert_eq!(launch_agent(&server, &dock, &task).await["stage"], "failed");
        let admitted = usize::from(failure == "fail_prompt");
        assert_eq!(get(&server, "/api/agents/history").await["total"], admitted);
        assert_eq!(herdr.calls().iter().filter(|c| c["kind"] == "connect_input").count(), admitted);
        let independent = common::AgentCredentials::register(server.addr(), "pi-independent-id", json!({"cwd":"C:/native/unconfirmed","sessionName":"Accepted connect","harness":"pi"})).await;
        let history = get(&server, "/api/agents/history").await;
        assert_eq!(history["total"], admitted + 1);
        let row = history["sessions"].as_array().unwrap().iter().find(|row| row["agentId"] == independent.agent_id).unwrap();
        assert_eq!(row["records"][0]["sessionId"], "pi-independent-id");
        assert_eq!(row["records"][0]["sessionName"], "Accepted connect");
    }
}

#[tokio::test(flavor="multi_thread")]
async fn pi_launch_title_survives_reconnect_and_restart_without_overwriting_native_title() {
    let herdr = HerdrFixture::new("pi-name-priority");
    let root = TempDir::new("pi-name-priority-storage");
    let native = "pi-priority-id";
    herdr.set_behavior(json!({"native_session":{"source":"herdr:pi","agent":"pi","kind":"id","value":native}}));
    let (server, dock, task) = setup(&herdr, &root).await;
    let data = |name| json!({"cwd":"C:/connect","sessionName":name,"harness":"pi"});
    let first = common::AgentCredentials::register(server.addr(), native, data("Connect first")).await;
    assert_eq!(first.event(server.addr(), "unregister", None).await.status, 200);
    assert_eq!(launch_agent(&server, &dock, &task).await["stage"], "succeeded");
    let managed = herdr.agent_registration(native);
    assert_eq!(managed.agent_id, first.agent_id);
    assert_eq!(managed.event(server.addr(), "unregister", None).await.status, 200);
    let second = common::AgentCredentials::register(server.addr(), native, data("Connect later")).await;
    assert_eq!(second.agent_id, first.agent_id);
    drop(server);
    let server = start(&herdr, &root).await;
    let third = common::AgentCredentials::register(server.addr(), native, data("Connect after restart")).await;
    let history = get(&server, "/api/agents/history").await;
    assert_eq!(third.agent_id, first.agent_id);
    assert_eq!(history["total"], 1);
    let row = &history["sessions"][0];
    assert_eq!(row["agentId"], first.agent_id);
    assert_eq!(row["records"].as_array().unwrap().len(), 1);
    let record = &row["records"][0];
    assert_eq!(record["sessionId"], native);
    assert_eq!(record["sessionName"], "Connect after restart");
    assert_eq!(record["launchTitle"], "[Pi native history] project · Pi Dock Name");
    assert_eq!(row["title"], "[Pi native history] project · Pi Dock Name");
    assert_eq!(record["displayName"], "Connect after restart");
    assert_eq!(record["sourceTaskId"], task);
    assert_eq!(record["launchOptions"]["quickTitle"], "Pi Dock Name");
}

