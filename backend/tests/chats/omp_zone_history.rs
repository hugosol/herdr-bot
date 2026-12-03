//! Approved S2/S4: real HTTP router and external Herdr process; no private history seam.
#[path = "../common/mod.rs"]
mod common;
use common::{HerdrFixture, TempDir, TestServer, get_over_tcp, post_json_over_tcp};
use serde_json::{Value, json};
use std::{fs, path::Path, sync::Arc, time::Duration};
use herdr_bot::{PowerOff, PowerOffFailure};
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
fn configuration(root: &TempDir, herdr: &HerdrFixture) -> herdr_bot::Config {
    let mut config = common::config(Path::new("unused.bat"), root.path());
    config.zones.registry_file = root.path().join("zones.json");
    config.tasks.storage_file = root.path().join("tasks.json");
    config.sessions.history_file = root.path().join("history.json");
    config.herdr.workspace_name = "bot-playground".into();
    config.herdr.executable = herdr.executable().to_path_buf();
    config
}
async fn start(config: &herdr_bot::Config) -> TestServer {
    let server = TestServer::start_app(herdr_bot::app_with_power_off(config, Arc::new(NeverPowerOff))).await;
    fs::write(config.herdr.executable.with_file_name("launch_endpoint.txt"), server.addr().to_string()).unwrap();
    server
}
async fn setup(server: &TestServer, root: &TempDir) -> (String, String) {
    let zone = root.path().join("zone");
    fs::create_dir_all(&zone).unwrap();
    let zones = post(server, "/api/zones", json!({"id": zone, "path":zone})).await;
    let zone = zones["zones"][0]["id"].as_str().unwrap().to_owned();
    let tasks = post(server, "/api/tasks", json!({"name":"OMP history", "chatName":"OMP exact {chat.no}", "agent":"omp", "model":"default", "thinking":"default", "skill":null, "prompt":""})).await;
    (zone, tasks["tasks"][0]["id"].as_str().unwrap().to_owned())
}
async fn create(server: &TestServer, zone: &str, task: &str) -> Value {
    let preview = post(server, "/api/chats/preview", json!({"zone":zone, "taskId":task})).await;
    post(server, "/api/chats", json!({"zone":zone,"taskId":task,"chatNo":preview["chatNo"],"input":"/settings"})).await
}
async fn terminal(server: &TestServer, id: &str) -> Value {
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let view = read(server, &format!("/api/chats/{id}")).await;
            if view["stage"] == "succeeded" || view["stage"] == "failed" { return view; }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.expect("creation reaches terminal stage")
}
async fn initializing(server: &TestServer, id: &str) -> Value {
    let path = format!("/api/chats/{id}");
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let view = read(server, &path).await;
            if view["stage"] == "initializing" { return view; }
            assert_eq!(view["stage"], "starting", "{view}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.expect("creation reaches initialization")
}
async fn history_count(server: &TestServer, count: usize) -> Value {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let result = read(server, "/api/chats/history").await;
            if result["sessions"].as_array().unwrap().len() == count { return result; }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.expect("independent history read reaches exact set")
}
// P01/P05/P25: the independent literal is the second-line native header, not
// creation/tab/alias or the newest file. Reading only physical line one (title),
// importing body or using the decoy ID would violate the criterion and fail here.
#[tokio::test(flavor="multi_thread")]
async fn managed_omp_records_exact_header_after_title_without_changing_native_files() {
    let root = TempDir::new("omp-zone-history");
    let herdr = HerdrFixture::new("omp-zone-history-herdr");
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
    let (zone, task) = setup(&server,&root).await;
    let accepted = create(&server,&zone,&task).await;
    let done = terminal(&server, accepted["id"].as_str().unwrap()).await;
    assert_eq!(done["stage"],"succeeded");
    let history = history_count(&server,1).await;
    assert_eq!(history["sessions"][0]["records"][0]["sessionId"],"omp-exact-full-native-id-001");
    assert_eq!(history["sessions"][0]["records"][0]["cwd"],zone);
    assert_eq!(history["sessions"][0]["records"][0]["launchTitle"],done["name"]);
    assert_eq!(history["sessions"][0]["records"][0]["agentType"],"omp");
    let chat = herdr.chat_registration("omp-exact-full-native-id-001");
    assert_eq!(history["sessions"][0]["chatId"], chat.chat_id);
    assert_eq!(done["chatId"], chat.chat_id);
    let active = current(&server).await;
    assert_eq!(active["sessions"][0]["chatId"], chat.chat_id);
    assert_eq!(active["sessions"][0]["sessionId"], "omp-exact-full-native-id-001");
    assert_eq!(fs::read(&file).unwrap(),native);
    assert_eq!(fs::read(&old).unwrap(),b"{\"type\":\"session\",\"id\":\"do-not-import\",\"cwd\":\"C:/decoy\"}\n");
    assert_eq!(fs::read(sidecar.join("tool.bin")).unwrap(),b"\0old-attached-record\xff\r\n");
    assert!(sidecar.join("empty").is_dir());
}

// A rejected start never admits a Chat. A rejected prompt leaves the admitted Chat and history intact.
#[tokio::test(flavor="multi_thread")]
async fn failed_omp_start_never_admits_but_prompt_failure_preserves_admitted_chat() {
    for failure in ["fail_agent_start", "fail_prompt"] {
        let root = TempDir::new("omp-failed-create-history");
        let herdr = HerdrFixture::new("omp-failed-create-herdr");
        let mut behavior = json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":"omp-rejected-native-id"}});
        behavior[failure] = json!(true);
        herdr.set_behavior(behavior);
        let server = start(&configuration(&root,&herdr)).await;
        let (zone,task) = setup(&server,&root).await;
        let accepted = create(&server,&zone,&task).await;
        assert_eq!(terminal(&server,accepted["id"].as_str().unwrap()).await["stage"],"failed");
        let admitted = usize::from(failure == "fail_prompt");
        assert_eq!(read(&server,"/api/chats/history").await["total"], admitted);
        assert_eq!(herdr.calls().iter().filter(|c| c["kind"] == "agent_prompt").count(), admitted);
        let independent = common::ChatCredentials::register(server.addr(), "omp-rejected-native-id", json!({"cwd":"C:/accepted","sessionName":"Independent connect","agentType":"omp"})).await;
        let history = history_count(&server, admitted + 1).await;
        let row = history["sessions"].as_array().unwrap().iter().find(|row| row["chatId"] == independent.chat_id).unwrap();
        assert_eq!(row["records"][0]["sessionId"], "omp-rejected-native-id");
        assert_eq!(row["sessionName"], "Independent connect");
    }
}

// P17/P26/P30: hold the external identity read unfinished, not merely slow.
// A second creation and register/current snapshots must advance while the
// first is held. Neither may submit until its own target is verified.
#[tokio::test(flavor="multi_thread")]
async fn pending_omp_identity_does_not_hold_creation_registration_or_current_state() {
    let root = TempDir::new("omp-detached-history");
    let herdr = HerdrFixture::new("omp-detached-herdr");
    let release = root.path().join("release");
    herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":"omp-pending-exact-id"},"native_session_gate":{"wait_for_file":release,"timeout_ms":40000}}));
    let server = start(&configuration(&root,&herdr)).await;
    let (zone, task) = setup(&server,&root).await;
    let accepted = create(&server,&zone,&task).await;
    let id = accepted["id"].as_str().unwrap();
    wait_get(&herdr).await;
    let first = read(&server, &format!("/api/chats/{id}")).await;
    assert!(!first["inputSubmitted"].as_bool().unwrap());
    assert!(!release.exists());
    assert_eq!(read(&server,"/api/chats/history").await["total"],0);
    herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":"omp-second-exact-id"},"native_session_gate":{"match":first["agentName"],"wait_for_file":release,"timeout_ms":40000}}));
    let second = create(&server,&zone,&task).await;
    assert_eq!(terminal(&server,second["id"].as_str().unwrap()).await["stage"],"succeeded");
    assert_eq!(herdr.calls().iter().filter(|c| c["kind"] == "agent_prompt").count(), 1);
    assert_eq!(read(&server, &format!("/api/chats/{id}")).await, first);
    let control = common::register_working_monitor(server.addr(), "unrelated-current", "omp").await;
    let snapshot = current(&server).await;
    assert_eq!(snapshot["shutdown"]["monitoredChatIds"],json!([control.chat_id]));
    assert_eq!(snapshot["shutdown"]["phase"],"none");
    let before = snapshot["sessions"].as_array().unwrap();
    assert_eq!(before.len(), 2);
    assert!(before.iter().any(|row| row["chatId"] == control.chat_id && row["state"] == "working"));
    assert!(!release.exists());
    fs::write(&release,b"ready").unwrap();
    assert_eq!(terminal(&server, first["id"].as_str().unwrap()).await["stage"], "succeeded");
    assert_eq!(herdr.calls().iter().filter(|c| c["kind"] == "agent_prompt").count(), 2);
    let history = history_count(&server,3).await;
    let pending_chat = herdr.chat_registration("omp-pending-exact-id");
    let pending = history["sessions"].as_array().unwrap().iter().find(|r| r["chatId"]==pending_chat.chat_id).unwrap();
    assert_eq!(pending["records"][0]["sessionId"], "omp-pending-exact-id");
    assert_eq!(pending["cwd"],zone);
    assert!(pending["sessionName"].as_str().unwrap().starts_with("OMP exact "));
    let after = current(&server).await;
    let after_rows = after["sessions"].as_array().unwrap();
    assert_eq!(after_rows.len(), before.len() + 1);
    for row in before { assert!(after_rows.contains(row)); }
    assert!(after_rows.iter().any(|row| row["chatId"] == pending_chat.chat_id));
    assert_eq!(after["shutdown"]["phase"],snapshot["shutdown"]["phase"]);
    assert_eq!(after["shutdown"]["monitoredChatIds"],snapshot["shutdown"]["monitoredChatIds"]);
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
    let (zone,task) = setup(&server,&root).await;
    let accepted = create(&server,&zone,&task).await;
    let creation = accepted["id"].as_str().unwrap();
    initializing(&server,creation).await;
    tokio::time::sleep(Duration::from_secs(29)).await;
    assert!(!herdr.calls().iter().any(|call| call["kind"] == "agent_prompt"));
    fs::write(&native,b"{\"type\":\"title\",\"title\":\"metadata first\"}\n{\"type\":\"session\",\"id\":\"omp-header-at-29-seconds\",\"cwd\":\"C:/late/native\"}\n").unwrap();
    let chat = common::report_ready(&server,&herdr,"omp",&zone,"omp-header-at-29-seconds",Some(&native)).await;
    assert_eq!(terminal(&server,creation).await["stage"],"succeeded");
    let history = history_count(&server,1).await;
    assert_eq!(history["sessions"][0]["chatId"], chat.chat_id);
    assert_eq!(history["sessions"][0]["records"][0]["sessionId"],"omp-header-at-29-seconds");
    assert_eq!(history["sessions"][0]["records"][0]["cwd"],zone);
}

async fn wait_get(herdr: &HerdrFixture) {
    tokio::time::timeout(Duration::from_secs(3),async {
        while !herdr.calls().iter().any(|c|c["kind"]=="agent_get") { tokio::time::sleep(Duration::from_millis(10)).await; }
    }).await.unwrap();
}

// P22/P26/P30: restoration after expiry must not initiate reads, writes, connect,
// resubmission or agent shutdown. Current keepAlive and armed watcher are a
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
        let (zone,task) = setup(&server,&root).await;
        let accepted = create(&server,&zone,&task).await;
        let creation = accepted["id"].as_str().unwrap();
        initializing(&server,creation).await;
        if failure == "header" {
            let rejected = common::report_launch(&server,&herdr,"omp",&zone,"too-late-omp",Some(&native),"launch_identity").await;
            assert_eq!(rejected.status,409,"{}",rejected.body);
        }
        let control = common::register_working_monitor(server.addr(), "omp-current-budget-control", "omp").await;
        let before = current(&server).await;
        let expire = async {
            if failure == "pending-query" { wait_get(&herdr).await; }
            tokio::time::pause();
            tokio::time::advance(Duration::from_secs(31)).await;
            tokio::time::resume();
        };
        if failure == "pending-query" {
            let (rejected, ()) = tokio::join!(common::report_launch(&server,&herdr,"omp",&zone,"too-late-omp",None,"launch_identity"), expire);
            assert_eq!(rejected.status,409,"{}",rejected.body);
        } else { expire.await; }
        let done = terminal(&server, creation).await;
        assert_eq!(done["stage"], "failed", "{failure}: {done}");
        let reads = herdr.calls().iter().filter(|c|c["kind"]=="agent_get").count();
        fs::write(&native,b"{\"type\":\"session\",\"id\":\"too-late-omp\",\"cwd\":\"C:/late\"}\n").unwrap();
        herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"path","value":native}}));
        fs::write(release,b"release").unwrap();
        let late = common::report_launch(&server,&herdr,"omp",&zone,"too-late-omp",Some(&native),"launch_ready").await;
        assert_eq!(late.status,409,"{}",late.body);
        tokio::time::sleep(Duration::from_millis(350)).await;
        let history = read(&server,"/api/chats/history").await;
        assert_eq!(history["total"],1,"{failure}");
        assert_eq!(history["sessions"][0]["records"][0]["sessionId"],"omp-current-budget-control");
        assert_eq!(herdr.calls().iter().filter(|c|c["kind"]=="agent_get").count(),reads,"{failure}: no reads after deadline");
        assert!(!herdr.calls().iter().any(|c| c["kind"] == "agent_prompt"));
        assert_eq!(read(&server,&format!("/api/chats/{}",done["id"].as_str().unwrap())).await,done);
        let after = current(&server).await;
        assert_eq!(after["sessions"],before["sessions"]);
        assert_eq!(after["shutdown"]["monitoredChatIds"],json!([control.chat_id]));
        assert_eq!(after["shutdown"]["phase"],"none");
    }
}

// P22/P26/P30: real isolated filesystem failure followed by restoration with no
// new event exposes background save retry. Restart checks history/current split.
#[tokio::test]
async fn omp_save_failure_is_one_shot_and_does_not_persist_current_shutdown_intent() {
    let root = TempDir::new("omp-one-shot-save");
    let herdr = HerdrFixture::new("omp-one-shot-save-herdr");
    let release = root.path().join("release");
    herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":"omp-not-saved"},"native_session_gate":{"wait_for_file":release,"timeout_ms":60000}}));
    let config = configuration(&root,&herdr);
    let server = start(&config).await;
    let (zone,task) = setup(&server,&root).await;
    let control = common::register_working_monitor(server.addr(), "omp-current-save-control", "omp").await;
    let before = current(&server).await;
    let blocked = common::HistoryWriteBlock::new(&config.sessions.history_file);
    let accepted = create(&server,&zone,&task).await;
    wait_get(&herdr).await;
    fs::write(release,b"release").unwrap();
    let done = terminal(&server,accepted["id"].as_str().unwrap()).await;
    assert_eq!(done["stage"],"succeeded");
    let history = read(&server,"/api/chats/history").await;
    assert_eq!(history["total"],1);
    assert_eq!(history["sessions"][0]["chatId"], control.chat_id);
    let calls = herdr.calls();
    assert_eq!(calls.iter().filter(|c| c["kind"] == "agent_prompt").count(), 1);
    drop(blocked);
    let admitted = herdr.chat_registration("omp-not-saved");
    let change = admitted.event(server.addr(), "session", Some(json!({"sessionId":"after-failed-history","agentType":"omp","cwd":root.path()}))).await;
    assert_eq!(change.status, 500, "{}", change.body);
    assert_eq!(serde_json::from_str::<Value>(&change.body).unwrap()["code"], "history-save-failed");
    assert_eq!(read(&server,"/api/chats/history").await["total"],1);
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(3600)).await;
    tokio::task::yield_now().await;
    tokio::task::yield_now().await;
    tokio::time::resume();
    assert_eq!(read(&server,"/api/chats/history").await["total"],1);
    assert_eq!(herdr.calls(),calls);
    let after = current(&server).await;
    let rows = after["sessions"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.contains(&before["sessions"][0]));
    assert!(rows.iter().any(|row| row["chatId"] == admitted.chat_id));
    assert_eq!(after["shutdown"]["monitoredChatIds"],json!([control.chat_id]));
    assert_eq!(after["shutdown"]["phase"],"none");
    drop(server);
    let restarted = start(&config).await;
    let snapshot = current(&restarted).await;
    assert_eq!(snapshot["sessions"],json!([]));
    assert_eq!(snapshot["shutdown"]["monitoredChatIds"],json!([]));
    assert_eq!(snapshot["shutdown"]["phase"],"none");
    assert_eq!(read(&restarted,"/api/chats/history").await["total"],1);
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
        herdr.set_behavior(json!({"manual_launch_events":outcome == "identity-timeout","native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":"omp-countdown-history"},"native_session_gate":{"wait_for_file":release,"timeout_ms":60000}}));
        let mut config = configuration(&root,&herdr);
        config.shutdown.countdown_seconds = herdr_bot::CountdownSeconds::new(3600).unwrap();
        let server = start(&config).await;
        let (zone,task) = setup(&server,&root).await;
        let started = common::post_over_tcp(server.addr(),"/api/shutdown/start").await;
        assert_eq!(started.status,200,"{}",started.body);
        let before = current(&server).await;
        assert_eq!(before["shutdown"]["phase"],"counting-down");
        let accepted = create(&server,&zone,&task).await;
        let creation = accepted["id"].as_str().unwrap();
        if outcome == "identity-timeout" {
            initializing(&server,creation).await;
            tokio::time::pause();
            tokio::time::advance(Duration::from_secs(31)).await;
            tokio::task::yield_now().await;
            tokio::task::yield_now().await;
            tokio::time::resume();
            assert_eq!(terminal(&server,creation).await["stage"],"failed");
        } else {
            wait_get(&herdr).await;
            let _blocked = (outcome == "save-failure")
                .then(|| common::HistoryWriteBlock::new(&config.sessions.history_file));
            fs::write(&release,b"release").unwrap();
            assert_eq!(terminal(&server,creation).await["stage"],"succeeded");
            if outcome == "success" { history_count(&server,1).await; }
            else { tokio::time::sleep(Duration::from_millis(350)).await; }
        }
        assert_eq!(read(&server,"/api/chats/history").await["total"], if outcome == "success" { 1 } else { 0 }, "{outcome}");
        let after = current(&server).await;
        assert_eq!(after["shutdown"]["phase"],"counting-down","{outcome}");
        assert_eq!(after["shutdown"]["arrangementId"],before["shutdown"]["arrangementId"]);
        assert_eq!(after["shutdown"]["deadline"],before["shutdown"]["deadline"]);
        assert_eq!(after["shutdown"]["monitoredChatIds"],json!([]));
        let rows = after["sessions"].as_array().unwrap();
        assert_eq!(rows.len(), usize::from(outcome != "identity-timeout"));
        if outcome != "identity-timeout" {
            assert_eq!(rows[0]["chatId"], herdr.chat_registration("omp-countdown-history").chat_id);
        }
        common::post_over_tcp(server.addr(),"/api/shutdown/cancel").await;
        fs::write(&release,b"cleanup").unwrap();
        drop(server);
        let restarted = start(&config).await;
        assert_eq!(current(&restarted).await["shutdown"]["phase"],"none");
    }
}


