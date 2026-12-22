//! Approved S2/S4: real HTTP router and external Herdr process; no private history seam.
#[path = "../common/mod.rs"]
mod common;
use common::{HerdrFixture, TempDir, TestServer, get_over_tcp, post_json_over_tcp};
use serde_json::{Value, json};
use std::{fs, path::Path, sync::Arc, time::Duration};
use pi_argonauts::{PowerOff, PowerOffFailure};
struct NeverPowerOff;
impl PowerOff for NeverPowerOff {
    fn power_off(&self) -> Result<(), PowerOffFailure> { panic!("history must never power off") }
}
async fn read(server: &TestServer, path: &str) -> Value {
    let response = get_over_tcp(server.addr(), path).await;
    assert_eq!(response.status, 200, "{}", response.body);
    serde_json::from_str(&response.body).unwrap()
}
async fn current(server: &TestServer) -> Value {
    let mut stream = common::sse::SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
    stream.next_event("snapshot").await.json()
}
async fn post(server: &TestServer, path: &str, body: Value) -> Value {
    let response = post_json_over_tcp(server.addr(), path, &body.to_string()).await;
    assert!([200, 202].contains(&response.status), "{}", response.body);
    serde_json::from_str(&response.body).unwrap()
}
fn configuration(root: &TempDir, herdr: &HerdrFixture) -> pi_argonauts::Config {
    let mut config = common::config(Path::new("unused.bat"), root.path());
    config.docks.registry_file = root.path().join("docks.json");
    config.tasks.storage_file = root.path().join("tasks.json");
    config.agent_host = crate::common::tui(herdr.executable());
    config
}
async fn start(config: &pi_argonauts::Config) -> TestServer {
    let server = TestServer::start_app(pi_argonauts::app_with_power_off(config, Arc::new(NeverPowerOff))).await;
    fs::write(crate::common::host_executable(config).with_file_name("launch_endpoint.txt"), server.addr().to_string()).unwrap();
    server
}
async fn setup(server: &TestServer, root: &TempDir) -> (String, String) {
    let dock = root.path().join("dock");
    fs::create_dir_all(&dock).unwrap();
    let docks = post(server, "/api/docks", json!({"id": dock, "path":dock})).await;
    let dock = docks["docks"][0]["id"].as_str().unwrap().to_owned();
    let tasks = post(server, "/api/tasks", json!({"name":"OMP history", "harness":"omp", "model":"default", "thinking":"default", "skill":null, "prompt":""})).await;
    (dock, tasks["tasks"][0]["id"].as_str().unwrap().to_owned())
}
async fn launch_agent(server: &TestServer, dock: &str, task: &str) -> Value {
    let preview = post(server, "/api/agents/preview", json!({"dock":dock, "taskId":task})).await;
    post(server, "/api/agents", json!({"dock":dock,"taskId":task,"agentNo":preview["agentNo"],"input":"/settings"})).await
}
async fn terminal(server: &TestServer, id: &str) -> Value {
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let view = read(server, &format!("/api/agents/{id}")).await;
            if view["stage"] == "succeeded" || view["stage"] == "failed" { return view; }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.expect("launch reaches terminal stage")
}
async fn initializing(server: &TestServer, id: &str) -> Value {
    let path = format!("/api/agents/{id}");
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let view = read(server, &path).await;
            if view["stage"] == "initializing" { return view; }
            assert_eq!(view["stage"], "starting", "{view}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.expect("launch reaches initialization")
}
async fn history_count(server: &TestServer, count: usize) -> Value {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let result = read(server, "/api/agents/history").await;
            if result["sessions"].as_array().unwrap().len() == count { return result; }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.expect("independent history read reaches exact set")
}
// P01/P05/P25: the independent literal is the second-line native header, not
// launch/tab/alias or the newest file. Reading only physical line one (title),
// importing body or using the decoy ID would violate the criterion and fail here.
#[tokio::test(flavor="multi_thread")]
async fn managed_omp_records_exact_header_after_title_without_changing_native_files() {
    let root = TempDir::new("omp-dock-history");
    let herdr = HerdrFixture::new("omp-dock-history-herdr");
    let file = root.path().join("native.jsonl");
    let native = b"{\"type\":\"title\",\"title\":\"title before header\"}\n{\"type\":\"session\",\"version\":3,\"id\":\"omp-exact-full-native-id-001\",\"cwd\":\"C:/native/actual-cwd\"}\nnot JSON conversation body must not be read\n";
    fs::write(&file, native).unwrap();
    let old = root.path().join("newer-decoy.jsonl");
    fs::write(&old, b"{\"type\":\"session\",\"id\":\"do-not-import\",\"cwd\":\"C:/decoy\"}\n").unwrap();
    let sidecar = root.path().join("newer-decoy.records");
    fs::create_dir_all(sidecar.join("empty")).unwrap();
    fs::write(sidecar.join("tool.bin"),b"\0old-attached-record\xff\r\n").unwrap();
    herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"path","value":file}}));
    let server = start(&configuration(&root,&herdr)).await;
    let (dock, task) = setup(&server,&root).await;
    let accepted = launch_agent(&server,&dock,&task).await;
    let done = terminal(&server, accepted["launchId"].as_str().unwrap()).await;
    assert_eq!(done["stage"],"succeeded");
    let history = history_count(&server,1).await;
    assert_eq!(history["sessions"][0]["records"][0]["sessionId"],"omp-exact-full-native-id-001");
    assert_eq!(history["sessions"][0]["records"][0]["cwd"],dock);
    assert_eq!(history["sessions"][0]["records"][0]["launchTitle"],done["name"]);
    assert_eq!(history["sessions"][0]["records"][0]["harness"],"omp");
    let agent = herdr.agent_registration("omp-exact-full-native-id-001");
    assert_eq!(history["sessions"][0]["agentId"], agent.agent_id);
    assert_eq!(done["agentId"], agent.agent_id);
    let active = current(&server).await;
    assert_eq!(active["sessions"][0]["agentId"], agent.agent_id);
    assert_eq!(active["sessions"][0]["sessionId"], "omp-exact-full-native-id-001");
    assert_eq!(fs::read(&file).unwrap(),native);
    assert_eq!(fs::read(&old).unwrap(),b"{\"type\":\"session\",\"id\":\"do-not-import\",\"cwd\":\"C:/decoy\"}\n");
    assert_eq!(fs::read(sidecar.join("tool.bin")).unwrap(),b"\0old-attached-record\xff\r\n");
    assert!(sidecar.join("empty").is_dir());
}

// A rejected start never admits a Agent. A rejected prompt leaves the admitted Agent and history intact.
#[tokio::test(flavor="multi_thread")]
async fn failed_omp_start_never_admits_but_prompt_failure_preserves_admitted_agent() {
    for failure in ["fail_agent_start", "fail_prompt"] {
        let root = TempDir::new("omp-failed-create-history");
        let herdr = HerdrFixture::new("omp-failed-create-herdr");
        let mut behavior = json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":"omp-rejected-native-id"}});
        behavior[failure] = json!(true);
        herdr.set_behavior(behavior);
        let server = start(&configuration(&root,&herdr)).await;
        let (dock,task) = setup(&server,&root).await;
        let accepted = launch_agent(&server,&dock,&task).await;
        assert_eq!(terminal(&server,accepted["launchId"].as_str().unwrap()).await["stage"],"failed");
        let admitted = usize::from(failure == "fail_prompt");
        assert_eq!(read(&server,"/api/agents/history").await["total"], admitted);
        assert_eq!(herdr.calls().iter().filter(|c| c["kind"] == "connect_input").count(), admitted);
        let independent = common::AgentCredentials::register(server.addr(), "omp-independent-id", json!({"cwd":"C:/accepted","sessionName":"Independent connect","harness":"omp"})).await;
        let history = history_count(&server, admitted + 1).await;
        let row = history["sessions"].as_array().unwrap().iter().find(|row| row["agentId"] == independent.agent_id).unwrap();
        assert_eq!(row["records"][0]["sessionId"], "omp-independent-id");
        assert_eq!(row["records"][0]["sessionName"], "Independent connect");
    }
}

// P17/P26/P30: hold the external identity read unfinished, not merely slow.
// A second launch and register/current snapshots must advance while the
// first is held. Neither may submit until its own target is verified.
#[tokio::test(flavor="multi_thread")]
async fn pending_omp_identity_does_not_hold_launch_registration_or_current_state() {
    let root = TempDir::new("omp-detached-history");
    let herdr = HerdrFixture::new("omp-detached-herdr");
    let release = root.path().join("release");
    herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":"omp-pending-exact-id"},"native_session_gate":{"wait_for_file":release,"timeout_ms":40000}}));
    let server = start(&configuration(&root,&herdr)).await;
    let (dock, task) = setup(&server,&root).await;
    let accepted = launch_agent(&server,&dock,&task).await;
    let id = accepted["launchId"].as_str().unwrap();
    wait_get(&herdr).await;
    let first = read(&server, &format!("/api/agents/{id}")).await;
    assert!(!first["inputSubmitted"].as_bool().unwrap());
    assert!(!release.exists());
    assert_eq!(read(&server,"/api/agents/history").await["total"],0);
    herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":"omp-second-exact-id"},"native_session_gate":{"match":common::read_json_lines(&herdr.path().join("started.jsonl"))[0]["name"],"wait_for_file":release,"timeout_ms":40000}}));
    let second = launch_agent(&server,&dock,&task).await;
    assert_eq!(terminal(&server,second["launchId"].as_str().unwrap()).await["stage"],"succeeded");
    assert_eq!(herdr.calls().iter().filter(|c| c["kind"] == "connect_input").count(), 1);
    assert_eq!(read(&server, &format!("/api/agents/{id}")).await, first);
    let control = common::register_working_monitor(server.addr(), "unrelated-current", "omp").await;
    let snapshot = current(&server).await;
    assert_eq!(snapshot["shutdown"]["monitoredAgentIds"],json!([control.agent_id]));
    assert_eq!(snapshot["shutdown"]["phase"],"none");
    let before = snapshot["sessions"].as_array().unwrap();
    assert_eq!(before.len(), 2);
    assert!(before.iter().any(|row| row["agentId"] == control.agent_id && row["state"] == "working"));
    assert!(!release.exists());
    fs::write(&release,b"ready").unwrap();
    assert_eq!(terminal(&server, first["launchId"].as_str().unwrap()).await["stage"], "succeeded");
    assert_eq!(herdr.calls().iter().filter(|c| c["kind"] == "connect_input").count(), 2);
    let history = history_count(&server,3).await;
    let pending_agent = herdr.agent_registration("omp-pending-exact-id");
    let pending = history["sessions"].as_array().unwrap().iter().find(|r| r["agentId"]==pending_agent.agent_id).unwrap();
    assert_eq!(pending["records"][0]["sessionId"], "omp-pending-exact-id");
    assert_eq!(pending["records"][0]["cwd"],dock);
    assert_eq!(pending["records"][0]["launchTitle"], accepted["name"]);
    assert!(pending["records"][0]["launchOptions"]["quickTitle"].is_null());
    let after = current(&server).await;
    let after_rows = after["sessions"].as_array().unwrap();
    assert_eq!(after_rows.len(), before.len() + 1);
    for row in before { assert!(after_rows.contains(row)); }
    assert!(after_rows.iter().any(|row| row["agentId"] == pending_agent.agent_id));
    assert_eq!(after["shutdown"]["phase"],snapshot["shutdown"]["phase"]);
    assert_eq!(after["shutdown"]["monitoredAgentIds"],snapshot["shutdown"]["monitoredAgentIds"]);
}

// Publish the exact native file and correlated ready just before the real
// 30-second initialization deadline. No terminal submission may precede them.
#[tokio::test]
async fn omp_header_at_29_seconds_is_recorded_before_the_total_budget_expires() {
    let root = TempDir::new("omp-header-29s");
    let herdr = HerdrFixture::new("omp-header-29s-herdr");
    let native = root.path().join("late.jsonl");
    herdr.set_behavior(json!({"manual_launch_events":true,"native_session":{"source":"herdr:omp","agent":"omp","kind":"path","value":native}}));
    let server = start(&configuration(&root,&herdr)).await;
    let (dock,task) = setup(&server,&root).await;
    let accepted = launch_agent(&server,&dock,&task).await;
    let launch = accepted["launchId"].as_str().unwrap();
    initializing(&server,launch).await;
    tokio::time::sleep(Duration::from_secs(29)).await;
    assert!(!herdr.calls().iter().any(|call| call["kind"] == "connect_input"));
    fs::write(&native,b"{\"type\":\"title\",\"title\":\"metadata first\"}\n{\"type\":\"session\",\"id\":\"omp-header-at-29-seconds\",\"cwd\":\"C:/late/native\"}\n").unwrap();
    let agent = common::report_ready(&server,&herdr,"omp",&dock,"omp-header-at-29-seconds",Some(&native)).await;
    assert_eq!(terminal(&server,launch).await["stage"],"succeeded");
    let history = history_count(&server,1).await;
    assert_eq!(history["sessions"][0]["agentId"], agent.agent_id);
    assert_eq!(history["sessions"][0]["records"][0]["sessionId"],"omp-header-at-29-seconds");
    assert_eq!(history["sessions"][0]["records"][0]["cwd"],dock);
}

async fn wait_get(herdr: &HerdrFixture) {
    tokio::time::timeout(Duration::from_secs(3),async {
        while !herdr.calls().iter().any(|c|c["kind"]=="agent_get") { tokio::time::sleep(Duration::from_millis(10)).await; }
    }).await.unwrap();
}

// P22/P26/P30: restoration after expiry must not initiate reads, writes, connect,
// resubmission or harness shutdown. Current keepAlive and armed watcher are a
// separate authority and must be byte-for-byte semantically unchanged.
#[tokio::test]
async fn omp_total_deadline_ends_missing_unreadable_and_pending_identity_without_changing_current_intent() {
    for failure in ["missing", "header", "pending-query"] {
        let root = TempDir::new("omp-identity-budget");
        let herdr = HerdrFixture::new("omp-identity-budget-herdr");
        let native = root.path().join("late.jsonl");
        let release = root.path().join("release");
        let mut behavior = match failure {
            "header" => json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"path","value":native}}),
            "pending-query" => json!({"native_session_gate":{"wait_for_file":release,"timeout_ms":60000}}),
            _ => json!({}),
        };
        behavior["manual_launch_events"] = json!(true);
        herdr.set_behavior(behavior);
        let server = start(&configuration(&root,&herdr)).await;
        let (dock,task) = setup(&server,&root).await;
        let accepted = launch_agent(&server,&dock,&task).await;
        let launch = accepted["launchId"].as_str().unwrap();
        // Foreground ownership is now checked during launch, before initialization.
        if failure == "pending-query" { wait_get(&herdr).await; }
        else { initializing(&server,launch).await; }
        if failure == "header" {
            // A missing file is legal for a not-yet-persisted session.
            fs::write(&native, b"{\"type\":").unwrap();
            let rejected = common::report_launch(&server,&herdr,"omp",&dock,"too-late-omp",Some(&native),"launch_identity").await;
            assert_eq!(rejected.status,409,"{}",rejected.body);
        }
        let control = common::register_working_monitor(server.addr(), "omp-current-budget-control", "omp").await;
        let before = current(&server).await;
        let expire = async {
            tokio::time::pause();
            tokio::time::advance(Duration::from_secs(31)).await;
            tokio::time::resume();
        };
        if failure == "pending-query" {
            let (rejected, ()) = tokio::join!(common::report_launch(&server,&herdr,"omp",&dock,"too-late-omp",None,"launch_identity"), expire);
            assert_eq!(rejected.status,409,"{}",rejected.body);
        } else { expire.await; }
        let done = terminal(&server, launch).await;
        assert_eq!(done["stage"], "failed", "{failure}: {done}");
        let reads = herdr.calls().iter().filter(|c|c["kind"]=="agent_get").count();
        fs::write(&native,b"{\"type\":\"session\",\"id\":\"too-late-omp\",\"cwd\":\"C:/late\"}\n").unwrap();
        herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"path","value":native}}));
        fs::write(release,b"release").unwrap();
        let late = common::report_launch(&server,&herdr,"omp",&dock,"too-late-omp",Some(&native),"launch_ready").await;
        assert_eq!(late.status,409,"{}",late.body);
        tokio::time::sleep(Duration::from_millis(350)).await;
        let history = read(&server,"/api/agents/history").await;
        assert_eq!(history["total"],1,"{failure}");
        assert_eq!(history["sessions"][0]["records"][0]["sessionId"],"omp-current-budget-control");
        assert_eq!(herdr.calls().iter().filter(|c|c["kind"]=="agent_get").count(),reads,"{failure}: no reads after deadline");
        assert!(!herdr.calls().iter().any(|c| c["kind"] == "connect_input"));
        assert_eq!(read(&server,&format!("/api/agents/{}",done["launchId"].as_str().unwrap())).await,done);
        let after = current(&server).await;
        assert_eq!(after["sessions"],before["sessions"]);
        assert_eq!(after["shutdown"]["monitoredAgentIds"],json!([control.agent_id]));
        assert_eq!(after["shutdown"]["phase"],"none");
    }
}

// P22/P26/P30: real isolated filesystem failure followed by restoration with no
// new event exposes background save retry. Restart checks history/current split.
#[tokio::test]
async fn omp_save_failure_is_one_shot_and_does_not_persist_current_shutdown_intent() {
    let root = TempDir::new("omp-one-shot-save");
    let herdr = HerdrFixture::new("omp-one-shot-save-herdr");
    herdr.set_behavior(json!({"manual_launch_events":true,"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":"omp-not-saved"}}));
    let config = configuration(&root,&herdr);
    let server = start(&config).await;
    let (dock,task) = setup(&server,&root).await;
    let control = common::register_working_monitor(server.addr(), "omp-current-save-control", "omp").await;
    let before = current(&server).await;
    let blocked = common::HistoryWriteBlock::new(&config.data_directory);
    let accepted = launch_agent(&server,&dock,&task).await;
    common::report_history_write_failure(server.addr(), &herdr, "omp", &dock, "omp-not-saved").await;
    let history = read(&server,"/api/agents/history").await;
    assert_eq!(history["total"],1);
    assert_eq!(history["sessions"][0]["agentId"], control.agent_id);
    let calls = herdr.calls();
    assert!(!calls.iter().any(|c| c["kind"] == "connect_input"));
    drop(blocked);
    assert_eq!(read(&server,"/api/agents/history").await["total"],1);
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(3600)).await;
    tokio::task::yield_now().await;
    tokio::task::yield_now().await;
    tokio::time::resume();
    assert_eq!(read(&server,"/api/agents/history").await["total"],1);
    assert!(!herdr.calls().iter().any(|c| c["kind"] == "connect_input"));
    assert_eq!(read(&server, &format!("/api/agents/{}", accepted["launchId"].as_str().unwrap())).await["stage"], "failed");
    let after = current(&server).await;
    assert_eq!(after["sessions"], before["sessions"]);
    assert_eq!(after["shutdown"]["monitoredAgentIds"],json!([control.agent_id]));
    assert_eq!(after["shutdown"]["phase"],"none");
    drop(server);
    let restarted = start(&config).await;
    let snapshot = current(&restarted).await;
    assert_eq!(snapshot["sessions"],json!([]));
    assert_eq!(snapshot["shutdown"]["monitoredAgentIds"],json!([]));
    assert_eq!(snapshot["shutdown"]["phase"],"none");
    assert_eq!(read(&restarted,"/api/agents/history").await["total"],1);
}

// P26: history success, identity failure and save failure must not cancel,
// restart or retime an already-existing countdown. A panic-only power adapter
// and one-hour countdown make real shutdown impossible in this isolated test.
#[tokio::test]
async fn omp_history_outcomes_do_not_retime_or_persist_an_existing_countdown() {
    for outcome in ["success", "identity-timeout", "save-failure"] {
        let root = TempDir::new("omp-existing-countdown");
        let herdr = HerdrFixture::new("omp-existing-countdown-herdr");
        let release = root.path().join("release");
        herdr.set_behavior(json!({"manual_launch_events":outcome != "success","native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":"omp-countdown-history"},"native_session_gate":{"wait_for_file":release,"timeout_ms":60000}}));
        let mut config = configuration(&root,&herdr);
        config.shutdown.countdown_seconds = pi_argonauts::CountdownSeconds::new(3600).unwrap();
        let server = start(&config).await;
        let (dock,task) = setup(&server,&root).await;
        let started = common::post_over_tcp(server.addr(),"/api/shutdown/start").await;
        assert_eq!(started.status,200,"{}",started.body);
        let before = current(&server).await;
        assert_eq!(before["shutdown"]["phase"],"counting-down");
        let accepted = launch_agent(&server,&dock,&task).await;
        let launch = accepted["launchId"].as_str().unwrap();
        if outcome == "identity-timeout" {
            fs::write(&release, b"allow foreground proof, withhold admission").unwrap();
            initializing(&server,launch).await;
            tokio::time::pause();
            tokio::time::advance(Duration::from_secs(31)).await;
            tokio::task::yield_now().await;
            tokio::task::yield_now().await;
            tokio::time::resume();
            assert_eq!(terminal(&server,launch).await["stage"],"failed");
        } else {
            fs::write(&release,b"release").unwrap();
            if outcome == "success" {
                assert_eq!(terminal(&server,launch).await["stage"],"succeeded");
                history_count(&server,1).await;
            } else {
                let _blocked = common::HistoryWriteBlock::new(&config.data_directory);
                common::report_history_write_failure(server.addr(), &herdr, "omp", &dock, "omp-countdown-history").await;
            }
        }
        assert_eq!(read(&server,"/api/agents/history").await["total"], if outcome == "success" { 1 } else { 0 }, "{outcome}");
        let after = current(&server).await;
        assert_eq!(after["shutdown"]["phase"],"counting-down","{outcome}");
        assert_eq!(after["shutdown"]["arrangementId"],before["shutdown"]["arrangementId"]);
        assert_eq!(after["shutdown"]["deadline"],before["shutdown"]["deadline"]);
        assert_eq!(after["shutdown"]["monitoredAgentIds"],json!([]));
        let rows = after["sessions"].as_array().unwrap();
        assert_eq!(rows.len(), usize::from(outcome == "success"));
        if outcome == "success" {
            assert_eq!(rows[0]["agentId"], herdr.agent_registration("omp-countdown-history").agent_id);
        }
        common::post_over_tcp(server.addr(),"/api/shutdown/cancel").await;
        fs::write(&release,b"cleanup").unwrap();
        drop(server);
        let restarted = start(&config).await;
        assert_eq!(current(&restarted).await["shutdown"]["phase"],"none");
    }
}


