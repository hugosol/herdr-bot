use crate::common::TestServer;
use chrono::{DateTime, Utc};
use pi_argonauts::{
    Config, PowerOff, PowerOffFailure, app_with_state, sessions::SessionsState,
    trigger::{Clock, ClockSample, start_with_clock},
};
use std::{future::pending, sync::Arc, time::SystemTime};
use tokio::sync::mpsc;

use super::*;

fn once(at: DateTime<Utc>) -> Value {
    json!({"type":"once","at":at.to_rfc3339()})
}

fn scheduled(id: &str, condition: Value, input: &str) -> Value {
    let mut definition = rule(id, true, "worker", "selected", input);
    definition["condition"] = condition;
    definition
}

// S1 / P6: dropping non-startup definitions or starting them immediately both
// violate the contract. Use the production process and real wall time; the
// controlled host records actual starts and input without any page requests.
#[tokio::test]
async fn future_one_shot_starts_a_bot_without_a_browser() {
    let fixture = Fixture::new();
    fixture.configure_bots(json!({})).await;
    let due = DateTime::<Utc>::from(SystemTime::now() + Duration::from_secs(2));
    fixture.definitions(json!([scheduled("future", once(due), "WALL CLOCK ONE SHOT")]));

    let backend = fixture.start().await;
    assert!(DateTime::<Utc>::from(SystemTime::now()) < due, "backend did not start before the test deadline");
    tokio::time::sleep(Duration::from_millis(350)).await;
    assert!(DateTime::<Utc>::from(SystemTime::now()) < due, "lost the pre-deadline observation");
    assert!(fixture.host.calls().is_empty(), "host invoked before the deadline");
    let stderr = fixture.path().join("backend.stderr");
    assert!(wait_until(DEADLINE, || !fixture.submitted().is_empty()).await, "{}", fs::read_to_string(stderr).unwrap());
    assert_eq!(fixture.submitted()[0]["text"], "固定 Task 指示\n\nWALL CLOCK ONE SHOT");
    let calls = fixture.host.calls();
    let starts: Vec<_> = calls.iter().filter(|call| call["kind"] == "agent_start").collect();
    assert_eq!(starts.len(), 1);
    assert!(starts[0]["at"].as_i64().unwrap() >= due.timestamp_millis());
    assert_eq!(ok(get_over_tcp(backend.addr, "/api/agents/history").await)["total"], 1);
}

#[path = "../common/input_receiver.rs"]
mod input_receiver;

// AH06 / S2: the managed Agent has both a terminal and a receiver. Only
// the latter may observe the scheduled message, including all whitespace.
#[tokio::test]
async fn ah06_ordinary_agent_message_uses_only_the_current_receiver() {
    let mut receiver = input_receiver::Receiver::start().await;
    let fixture = Fixture::new();
    fixture.configure_bots(json!({})).await;
    let mut message = json!({
        "id":"ordinary-message", "enabled":false, "condition":once(utc("2026-12-02T01:00:00Z")),
        "action":{"type":"send_message", "target":{"type":"current_chief"}, "input":"  explicit body\r\n\tliteral  "},
    });
    fixture.definitions(json!([rule("ordinary-agent", true, "worker", "selected", "initial Agent input"), message]));
    let (backend, mut timeline) = controlled_backend(&fixture, "2026-12-02T00:59:59Z", json!({"input_port":receiver.port()})).await;
    let initial = receiver.next().await;
    let history = ok(get_over_tcp(backend.addr(), "/api/agents/history").await);
    let agent = &history["sessions"][0]["agentId"];
    assert!(agent.is_string());
    let native = history["sessions"][0]["records"][0]["sessionId"].as_str().unwrap();
    let registration = fixture.host.agent_registration(native);
    assert_eq!(initial.accept(&registration), json!({"harness":"omp", "agentId":agent, "sessionId":native,
        "input":"固定 Task 指示\n\ninitial Agent input"}));
    let document = ok(get_over_tcp(backend.addr(), "/api/triggers").await);
    message["action"]["target"] = json!({"type":"agent", "agent_id":agent});
    message["enabled"] = json!(true);
    let edit = json!({"revision":document["revision"], "index":1, "definition":message});
    ok(post_json_over_tcp(backend.addr(), "/api/triggers/save", &edit.to_string()).await);
    timeline.waiting().await;
    timeline.set("2026-12-02T01:00:00Z", 1000);
    let input = receiver.next().await.accept(&registration);
    assert_eq!(input, json!({"harness":"omp", "agentId":agent, "sessionId":native, "input":"  explicit body\r\n\tliteral  "}));
    // P43 / S2 + S3: arm a second occurrence before the registration
    // changes. The previous port remains live to catch stale delivery.
    message["condition"] = once(utc("2026-12-02T01:01:00Z"));
    message["action"]["input"] = json!(NEXT);
    let document = ok(get_over_tcp(backend.addr(), "/api/triggers").await);
    let edit = json!({"revision":document["revision"], "index":1, "definition":message});
    ok(post_json_over_tcp(backend.addr(), "/api/triggers/save", &edit.to_string()).await);
    timeline.waiting().await;
    let mut replacement = input_receiver::Receiver::start().await;
    assert_eq!(registration.event(backend.addr(), "unregister", None).await.status, 200);
    let current = crate::common::AgentCredentials::register(backend.addr(), native, json!({
        "harness":"omp", "cwd":fixture.path().join("selected"), "inputPort":replacement.port()
    })).await;
    assert_eq!(current.agent_id, agent.as_str().unwrap());
    timeline.set("2026-12-02T01:01:00Z", 61_000);
    assert_eq!(replacement.next().await.accept(&current), json!({
        "harness":"omp", "agentId":agent, "sessionId":native, "input":NEXT
    }));
    replacement.assert_empty();
    receiver.assert_empty();
    assert!(fixture.submitted().is_empty(), "no request may use the terminal");
    assert_eq!(agent_starts(&fixture), 1);
}

#[tokio::test]
async fn offline_fixed_agent_rejects_the_message_without_replay_on_heartbeat() {
    use std::io::Write;
    let fixture = Fixture::new();
    let mut config = fs::OpenOptions::new().append(true).open(fixture.path().join("pi-argonauts.toml")).unwrap();
    writeln!(config, "\n[sessions]\nonline_timeout_seconds = 1\noffline_retention_seconds = 30").unwrap();
    let backend = fixture.start().await;
    let receiver = input_receiver::Receiver::start().await;
    let agent = crate::common::AgentCredentials::register(backend.addr, "offline", json!({
        "cwd":fixture.path().join("selected"), "harness":"pi", "inputPort":receiver.port()
    })).await;
    let due = DateTime::<Utc>::from(SystemTime::now() + Duration::from_secs(2));
    fixture.definitions(json!([{
        "id":"offline", "enabled":true, "condition":once(due),
        "action":{"type":"send_message", "target":{"type":"agent", "agent_id":agent.agent_id}, "input":FIRST},
    }]));
    ok(post_json_over_tcp(backend.addr, "/api/triggers/reload", "{}").await);
    let log = || fs::read_to_string(fixture.path().join("backend.stderr")).unwrap();
    let target = format!("agent_id={:?}", agent.agent_id);
    assert!(wait_until(DEADLINE, || log().lines().any(|line| {
        line.contains("rule=offline condition=once ") && line.contains(&target) && line.contains("outcome=agent-unavailable")
    })).await, "{}", log());
    assert_eq!(agent.event(backend.addr, "heartbeat", None).await.status, 200);
    receiver.assert_empty();
    assert!(fixture.host.calls().is_empty());
}

fn utc(at: &str) -> DateTime<Utc> {
    at.parse().unwrap()
}

fn cron(expression: &str, time_zone: &str) -> Value {
    json!({"type":"cron","expression":expression,"time_zone":time_zone})
}

struct ControlledClock {
    current: ClockSample,
    samples: mpsc::UnboundedReceiver<ClockSample>,
    waiting: mpsc::UnboundedSender<()>,
}

impl Clock for ControlledClock {
    fn sample(&self) -> ClockSample {
        self.current
    }

    async fn sleep(&mut self, _: Duration) {
        let _ = self.waiting.send(());
        self.current = match self.samples.recv().await {
            Some(sample) => sample,
            None => pending().await,
        };
    }
}

struct Timeline {
    samples: mpsc::UnboundedSender<ClockSample>,
    waiting: mpsc::UnboundedReceiver<()>,
}

impl Timeline {
    fn set(&self, wall: &str, awake_ms: u64) {
        // A missing registration must fail on the observed effect, not on a broken test channel.
        let _ = self.samples.send(ClockSample::new(utc(wall), Duration::from_millis(awake_ms)));
    }

    async fn waiting(&mut self) {
        assert!(matches!(tokio::time::timeout(DEADLINE, self.waiting.recv()).await, Ok(Some(()))), "scheduler did not accept the clock sample");
    }
}

struct ForbiddenPowerOff;

impl PowerOff for ForbiddenPowerOff {
    fn power_off(&self) -> Result<(), PowerOffFailure> {
        panic!("this fixture cannot power off the workstation")
    }
}

async fn controlled_backend(fixture: &Fixture, initial_wall: &str, behavior: Value) -> (TestServer, Timeline) {
    let (tx, samples) = mpsc::unbounded_channel();
    let (waiting, rx) = mpsc::unbounded_channel();
    let clock = ControlledClock { current: ClockSample::new(utc(initial_wall), Duration::ZERO), samples, waiting };
    let config = Config::load(&fixture.path().join("pi-argonauts.toml")).unwrap();
    let sessions = Arc::new(SessionsState::with_policy(config.sessions.policy()));
    let (app, state) = app_with_state(&config, Arc::new(ForbiddenPowerOff), sessions);
    let server = TestServer::start_with_state(app, &state).await;
    fixture.host.set_behavior(behavior);
    fs::write(fixture.host.path().join("launch_endpoint.txt"), server.addr().to_string()).unwrap();
    start_with_clock(state, clock);
    (server, Timeline { samples: tx, waiting: rx })
}

async fn save_rule(backend: &TestServer, document: &Value, definition: &Value) -> Value {
    let body = json!({"revision":document["revision"],"index":0,"definition":definition}).to_string();
    ok(post_json_over_tcp(backend.addr(), "/api/triggers/save", &body).await)
}

#[tokio::test]
async fn live_edit_enables_initially_idle_scheduler_without_replaying_startup_or_missed_rules() {
    let fixture = Fixture::new();
    fixture.configure_bots(json!({})).await;
    let mut editable = scheduled("editable", once(utc("2026-12-02T01:00:00Z")), "DISABLED ACTION");
    editable["enabled"] = json!(false);
    fixture.definitions(json!([editable]));
    let (backend, mut timeline) = controlled_backend(&fixture, "2026-12-02T00:59:59Z", json!({})).await;
    let startup = rule("new-startup", true, "worker", "selected", "MUST NOT REPLAY");
    let missed = scheduled("missed", once(utc("2026-12-02T00:59:58Z")), "MUST NOT CATCH UP");
    editable["enabled"] = json!(true);
    fixture.definitions(json!([editable, startup, missed]));
    let reloaded = ok(post_json_over_tcp(backend.addr(), "/api/triggers/reload", "{}").await);
    assert_eq!(reloaded["items"][1]["definition"], startup);
    assert_eq!(reloaded["items"][2]["definition"], missed);
    timeline.waiting().await;
    timeline.set("2026-12-02T01:00:00Z", 1000);
    assert!(wait_until(DEADLINE, || !fixture.submitted().is_empty()).await);
    assert_eq!(fixture.submitted()[0]["text"], "固定 Task 指示\n\nDISABLED ACTION");

    editable["condition"] = once(utc("2026-12-02T01:01:00Z"));
    let keeper = scheduled("keeper", cron("0 2 * * *", "UTC"), "MUST NOT RUN EARLY");
    fixture.definitions(json!([editable, startup, missed, keeper]));
    let armed = ok(post_json_over_tcp(backend.addr(), "/api/triggers/reload", "{}").await);
    timeline.waiting().await;
    editable["enabled"] = json!(false);
    let paused = save_rule(&backend, &armed, &editable).await;
    timeline.waiting().await;
    timeline.set("2026-12-02T01:01:00Z", 61_000);
    timeline.waiting().await;

    editable["enabled"] = json!(true);
    editable["condition"] = once(utc("2026-12-02T01:02:00Z"));
    editable["action"]["input"] = json!("NEW ACTION");
    let invalid = json!({"revision":paused["revision"],"index":0,"definition":editable}).to_string();
    let response = post_json_over_tcp(backend.addr(), "/api/triggers/save", &invalid).await;
    assert_eq!(response.status, 400, "{}", response.body);
    assert_eq!(serde_json::from_str::<Value>(&response.body).unwrap()["code"], "task-launch-required");
    assert_eq!(ok(get_over_tcp(backend.addr(), "/api/triggers").await), paused);
    editable["action"]["task_launch"] = task_snapshot();
    let saved = save_rule(&backend, &paused, &editable).await;
    assert_eq!(ok(get_over_tcp(backend.addr(), "/api/triggers").await), saved);
    timeline.waiting().await;

    timeline.set("2026-12-02T01:02:00Z", 121_000);
    timeline.waiting().await;
    assert!(wait_until(DEADLINE, || fixture.submitted().len() >= 2).await);
    assert_eq!(fixture.submitted()[1]["text"], "NEW ACTION");
    assert_eq!(agent_starts(&fixture), 2);
    assert_eq!(ok(get_over_tcp(backend.addr(), "/api/agents/history").await)["total"], 2);
}

#[tokio::test]
async fn live_delete_retires_only_the_selected_schedule_without_replaying_startup() {
    let fixture = Fixture::new();
    fixture.configure_bots(json!({})).await;
    let mut removed = scheduled("removed", once(utc("2026-12-02T01:00:00Z")), "MUST NOT RUN");
    let mut kept = scheduled("kept", once(utc("2026-12-02T01:01:00Z")), "STILL ACTIVE");
    removed["name"] = json!("同名规则");
    kept["name"] = json!("同名规则");
    fixture.definitions(json!([removed, kept]));
    let (backend, mut timeline) = controlled_backend(&fixture, "2026-12-02T00:59:59Z", json!({})).await;
    timeline.waiting().await;

    let startup = rule("startup", true, "worker", "selected", "MUST NOT REPLAY");
    fixture.definitions(json!([removed, kept, startup]));
    let document = ok(get_over_tcp(backend.addr(), "/api/triggers").await);
    let body = json!({"revision":document["revision"],"index":0}).to_string();
    ok(post_json_over_tcp(backend.addr(), "/api/triggers/delete", &body).await);
    timeline.waiting().await;
    timeline.set("2026-12-02T01:00:00Z", 1000);
    timeline.waiting().await;
    timeline.set("2026-12-02T01:01:00Z", 61_000);
    assert!(wait_until(DEADLINE, || !fixture.submitted().is_empty()).await);
    assert_eq!(fixture.submitted()[0]["text"], "固定 Task 指示\n\nSTILL ACTIVE");
    assert_eq!(agent_starts(&fixture), 1);
}

#[tokio::test]
async fn live_edit_invalid_reload_keeps_all_prior_occurrences_active() {
    let fixture = Fixture::new();
    fixture.configure_bots(json!({})).await;
    let original = scheduled("keep", once(utc("2026-12-02T01:00:00Z")), "PRIOR ACTIVE ACTION");
    fixture.definitions(json!([original]));
    let (backend, mut timeline) = controlled_backend(&fixture, "2026-12-02T00:59:59Z", json!({})).await;
    timeline.waiting().await;
    let mut changed = original;
    changed["enabled"] = json!(false);
    let mut invalid = scheduled("invalid", once(utc("2026-12-02T01:00:00Z")), "NOT A VALID ACTION");
    invalid["action"]["dock_id"] = json!("not-registered");
    fixture.definitions(json!([changed, invalid]));
    let response = post_json_over_tcp(backend.addr(), "/api/triggers/reload", "{}").await;
    assert_eq!(response.status, 400, "{}", response.body);

    assert_eq!(ok(get_over_tcp(backend.addr(), "/api/triggers").await)["items"][0]["definition"], changed);

    changed["fallbacks"] = json!([]);
    fixture.definitions(json!([changed]));
    let response = post_json_over_tcp(backend.addr(), "/api/triggers/reload", "{}").await;
    assert_eq!(response.status, 400, "{}", response.body);
    assert_eq!(serde_json::from_str::<Value>(&response.body).unwrap()["code"], "definition-invalid");

    fs::write(fixture.path().join("meta-data/triggers.json"), "[{").unwrap();
    let response = post_json_over_tcp(backend.addr(), "/api/triggers/reload", "{}").await;
    assert_eq!(response.status, 400, "{}", response.body);
    assert_eq!(serde_json::from_str::<Value>(&response.body).unwrap()["code"], "trigger-definitions-invalid");
    timeline.set("2026-12-02T01:00:00Z", 1000);
    assert!(wait_until(DEADLINE, || !fixture.submitted().is_empty()).await);
    assert_eq!(fixture.submitted()[0]["text"], "固定 Task 指示\n\nPRIOR ACTIVE ACTION");
    assert_eq!(agent_starts(&fixture), 1);
}

#[tokio::test]
async fn live_edit_reload_after_rollback_does_not_rearm_retired_once_or_cron_occurrences() {
    let fixture = Fixture::new();
    fixture.configure_bots(json!({})).await;
    fixture.definitions(json!([
        scheduled("one", once(utc("2026-12-02T01:00:00Z")), "ONCE"),
        scheduled("recurring", cron("* * * * *", "UTC"), "CRON"),
    ]));
    let (backend, mut timeline) = controlled_backend(&fixture, "2026-12-02T00:59:59Z", json!({})).await;
    timeline.waiting().await;
    timeline.set("2026-12-02T01:00:00Z", 1000);
    timeline.waiting().await;
    assert!(wait_until(DEADLINE, || fixture.submitted().len() >= 2).await);
    timeline.set("2026-12-02T00:59:59Z", 1500);
    timeline.waiting().await;
    for _ in 0..2 {
        ok(post_json_over_tcp(backend.addr(), "/api/triggers/reload", "{}").await);
        timeline.waiting().await;
    }
    timeline.set("2026-12-02T01:00:00Z", 2500);
    timeline.waiting().await;
    timeline.set("2026-12-02T01:01:00Z", 62_500);
    timeline.waiting().await;
    assert!(wait_until(DEADLINE, || fixture.submitted().len() >= 3).await);
    assert_eq!(fixture.submitted()[2]["text"], "固定 Task 指示\n\nCRON");
    assert_eq!(agent_starts(&fixture), 3);
}

fn task_snapshot() -> Value {
    json!({"harness":"omp","suite":null,"model":"default","thinking":"default","skill":null,
        "prompt":""})
}

#[tokio::test]
async fn start_only_snapshot_launches_without_resolving_message_files() {
    let fixture = Fixture::new();
    fixture.configure_bots(json!({})).await;
    let mut candidate = rule("start-only", true, "worker", "selected", "not sent");
    let action = &mut candidate["action"];
    action["task_launch"] = task_snapshot();
    action["task_launch"]["sendInitialMessage"] = json!(false);
    action["task_launch"]["prompt"] = json!("not sent either");
    action["file_inputs"] = json!([{"id":"brief","dock_id":"selected","path":"missing.txt"}]);
    fixture.definitions(json!([candidate]));
    let backend = fixture.start().await;
    let log = || fs::read_to_string(fixture.path().join("backend.stderr")).unwrap();
    assert!(wait_until(DEADLINE, || log().contains("outcome=agent-launch-confirmed")).await, "{}", log());
    assert_eq!(agent_starts(&fixture), 1);
    assert!(fixture.submitted().is_empty());
    let history = ok(get_over_tcp(backend.addr, "/api/agents/history").await);
    let launch = &history["sessions"][0]["records"][0]["launchOptions"];
    assert_eq!(launch["sendInitialMessage"], false);
    assert!(launch.get("input").is_none());
}

#[tokio::test]
async fn ah19_live_edit_task_snapshot_clears_defaults_and_keeps_named_input_files() {
    let fixture = Fixture::new();
    let package = crate::common::write_suite(&fixture.path().join("meta-data/suites"), "snapshot-fixture", json!({
        "name":"Snapshot fixture","harness":"omp","extensions":["snapshot-fixture.ts"]
    }));
    fs::write(package.join("snapshot-fixture.ts"), "// owned extension").unwrap();
    fs::write(package.join("mcp.json"), r#"{"mcpServers":{"snapshot":{"command":"snapshot-only"}}}"#).unwrap();
    let (source_task, _) = fixture.configure_bots(json!({})).await;
    let material = fixture.path().join("task-default").join("brief.txt");
    fs::write(&material, b"live named file bytes").unwrap();
    let mut candidate = scheduled("snapshot", once(utc("2026-12-02T01:00:00Z")), "  literal\r\n\tinput  ");
    candidate["enabled"] = json!(false);
    candidate["action"]["file_inputs"] = json!([{"id":"brief","dock_id":"task-default","path":"brief.txt"}]);
    fixture.definitions(json!([candidate]));
    fixture.host.set_workspaces(json!([
        {"workspace_id":"workspace-default","label":"bot-playground"},
        {"workspace_id":"workspace-selected","label":"selected"}
    ]));
    let (backend, mut timeline) = controlled_backend(&fixture, "2026-12-02T00:59:59Z", json!({})).await;
    let document = ok(get_over_tcp(backend.addr(), "/api/triggers").await);
    candidate["enabled"] = json!(true);
    candidate["action"]["task_launch"] = task_snapshot();
    let saved = save_rule(&backend, &document, &candidate).await;
    assert_eq!(saved["items"][0]["definition"], candidate);
    timeline.waiting().await;

    let body = json!({"name":"later task","harness":"omp","taskType":"normal",
        "model":"gpt-6.1-sol","thinking":"high","skill":"teach","prompt":"LATER PROMPT","suite":"snapshot-fixture"}).to_string();
    let url = format!("/api/tasks/{}", source_task.as_str().unwrap());
    ok(crate::common::request_json_over_tcp(backend.addr(), "PUT", &url, Some(&body)).await);
    timeline.set("2026-12-02T01:00:00Z", 1000);
    assert!(wait_until(DEADLINE, || !fixture.submitted().is_empty()).await);
    assert_eq!(fixture.submitted()[0]["text"], format!("[Named file inputs]\nbrief: {}\n[/Named file inputs]\n\n  literal\r\n\tinput  ", material.display()));
    assert_eq!(fs::read(material).unwrap(), b"live named file bytes");
    assert!(!fixture.path().join(".data/suites").exists());
    let history = ok(get_over_tcp(backend.addr(), "/api/agents/history").await);
    let agent = &history["sessions"][0];
    let agent_no = agent["records"][0]["launchTitle"]
        .as_str()
        .unwrap()
        .strip_prefix("[later task] selected · ")
        .unwrap();
    assert_eq!(agent_no.len(), 6);
    assert!(agent_no.bytes().all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f')));
    assert_ne!(agent["agentId"].as_str().unwrap(), agent_no);
    assert_eq!(agent["records"][0]["sourceTaskId"], source_task);
    let launch = &agent["records"][0]["launchOptions"];
    assert!(launch.get("workspaceTarget").is_none());
    assert!(launch.get("workspaceName").is_none());
    assert_eq!(launch["dockId"], "selected");
    assert!(launch["quickTitle"].is_null());
    assert_eq!(fixture.host.tabs()[0]["workspace"], "workspace-selected");
    assert_eq!(launch["suite"], Value::Null);
    assert_eq!(launch["trigger"], json!({"model":"default","thinking":"default","skill":null,"prompt":""}));
}

// S1 + S2 / P7 and P9: Shanghai 09:00 is 01:00 UTC on this day. Treating
// the dock as UTC or requiring a zero-latency wake would drop the real start.
#[tokio::test]
async fn cron_uses_configured_dock_and_allows_normal_wake_latency() {
    let fixture = Fixture::new();
    fixture.configure_bots(json!({})).await;
    fixture.definitions(json!([scheduled("shanghai", cron("0 9 * * *", "Asia/Shanghai"), "SHANGHAI NINE AM")]));
    let (backend, timeline) = controlled_backend(&fixture, "2026-12-02T00:59:59Z", json!({})).await;
    timeline.set("2026-12-02T01:00:00.125Z", 1125);
    assert!(wait_until(DEADLINE, || !fixture.submitted().is_empty()).await, "expected the configured Bot at 01:00 UTC");
    assert_eq!(fixture.submitted()[0]["text"], "固定 Task 指示\n\nSHANGHAI NINE AM");
    assert_eq!(ok(get_over_tcp(backend.addr(), "/api/agents/history").await)["total"], 1);
}

// S1 + S2 / P3: a permissive startup shape, repaired cron, or default dock
// would run one of the bad Bots. Check production diagnostics, then cover the
// candidate cron minute against the very same definition snapshot.
#[tokio::test]
async fn rejects_whole_rules_with_invalid_time_conditions() {
    let fixture = Fixture::new();
    fixture.configure_bots(json!({})).await;
    let diagnostics = [
        ("startup-has-time", json!({"type":"startup","at":"2026-12-02T01:00:00Z"}), "invalid-condition-fields"),
        ("once-missing-offset", json!({"type":"once","at":"2026-12-02T01:00:00"}), "expected-rfc3339-time"),
        ("cron-has-seconds", cron("0 * * * * *", "UTC"), "expected-five-cron-fields"),
        ("cron-bad-minute", cron("61 * * * *", "UTC"), "invalid-cron-expression"),
        ("cron-bad-zone", cron("* * * * *", "+08:00"), "expected-iana-time-zone"),
    ];
    let mut rules: Vec<_> = diagnostics.iter().map(|(id, condition, _)| scheduled(id, condition.clone(), "MUST NOT RUN")).collect();
    rules.push(rule("good-startup", true, "worker", "selected", "STARTUP CONTROL"));
    rules.push(scheduled("good-cron", cron("0 1 2 12 *", "UTC"), "CRON CONTROL"));
    fixture.definitions(json!(rules));

    // The real process validates at initialization. Keep its legitimate cron
    // away from the system's wall time so this diagnostic check cannot race it.
    let backend = fixture.start().await;
    assert!(wait_until(DEADLINE, || !fixture.submitted().is_empty()).await);
    let log = fs::read_to_string(fixture.path().join("backend.stderr")).unwrap();
    for (id, _, reason) in diagnostics {
        assert!(log.lines().any(|line| line.contains(&format!("rule={id} ")) && line.contains(reason)), "{log}");
    }
    drop(backend);

    let count = fixture.submitted().len();
    assert!(fixture.submitted().iter().all(|record| !record["text"].as_str().unwrap().contains("MUST NOT RUN")));
    let (backend, mut timeline) = controlled_backend(&fixture, "2026-12-02T00:59:59Z", json!({})).await;
    timeline.waiting().await;
    timeline.set("2026-12-02T01:00:00.150Z", 1150);
    timeline.waiting().await;
    assert!(wait_until(DEADLINE, || fixture.submitted().len() >= count + 2).await);
    tokio::time::sleep(Duration::from_millis(250)).await;
    let records = fixture.submitted();
    let mut inputs: Vec<_> = records[count..].iter().map(|record| record["text"].as_str().unwrap()).collect();
    inputs.sort_unstable();
    assert_eq!(inputs, ["固定 Task 指示\n\nCRON CONTROL", "固定 Task 指示\n\nSTARTUP CONTROL"]);
    assert_eq!(ok(get_over_tcp(backend.addr(), "/api/agents/history").await)["total"], count + 2);
}

fn agent_starts(fixture: &Fixture) -> usize {
    fixture.host.calls().iter().filter(|call| call["kind"] == "agent_start").count()
}

// S1 + S2 / P9: a wall-clock step and a sleep both cross armed occurrences.
// Only awake continuous observations of 01:03 and 01:06 should launch; treating
// every timer return as an ordinary wake would also start overdue work.
#[tokio::test]
async fn clock_steps_and_resume_skip_missed_occurrences() {
    let fixture = Fixture::new();
    fixture.configure_bots(json!({})).await;
    fixture.definitions(json!([
        scheduled("every-minute", cron("* * * * *", "UTC"), "CRON RUN"),
        scheduled("missed-once", once(utc("2026-12-02T01:00:30Z")), "MUST NEVER RUN"),
    ]));
    let (backend, mut timeline) = controlled_backend(&fixture, "2026-12-02T00:59:59Z", json!({})).await;
    timeline.waiting().await;

    timeline.set("2026-12-02T01:02:15Z", 1000); // UTC jumps during one awake second.
    timeline.waiting().await;
    timeline.set("2026-12-02T01:03:00.150Z", 46_150);
    timeline.waiting().await;
    assert!(wait_until(DEADLINE, || !fixture.submitted().is_empty()).await);
    assert_eq!(agent_starts(&fixture), 1);

    timeline.set("2026-12-02T01:05:30Z", 46_150); // Suspended: awake time is unchanged.
    timeline.waiting().await;
    timeline.set("2026-12-02T01:06:00.150Z", 76_300);
    timeline.waiting().await;
    assert!(wait_until(DEADLINE, || fixture.submitted().len() >= 2).await);
    tokio::time::sleep(Duration::from_millis(250)).await;
    let records = fixture.submitted();
    assert_eq!(records.len(), 2);
    assert!(records.iter().all(|record| record["text"] == "固定 Task 指示\n\nCRON RUN"));
    assert_eq!(agent_starts(&fixture), 2);
    assert_eq!(ok(get_over_tcp(backend.addr(), "/api/agents/history").await)["total"], 2);
}

// S1 / P9: this unchanged file predates both owned production processes. A
// scheduler that replays expired rules on startup would add a non-control start.
#[tokio::test]
async fn an_expired_one_shot_has_no_effect_at_startup_or_restart() {
    let fixture = Fixture::new();
    fixture.configure_bots(json!({})).await;
    fixture.definitions(json!([
        scheduled("expired", json!({"type":"once","at":"2000-01-01T09:00:00+08:00"}), "MUST NEVER RUN"),
        rule("startup-control", true, "worker", "selected", "STARTUP CONTROL"),
    ]));
    for expected in 1..=2 {
        let backend = fixture.start().await;
        assert!(wait_until(DEADLINE, || fixture.submitted().len() >= expected).await);
        tokio::time::sleep(Duration::from_millis(250)).await;
        let records = fixture.submitted();
        assert_eq!(records.len(), expected);
        assert!(records.iter().all(|record| record["text"] == "固定 Task 指示\n\nSTARTUP CONTROL"));
        assert_eq!(agent_starts(&fixture), expected);
        assert_eq!(ok(get_over_tcp(backend.addr, "/api/agents/history").await)["total"], expected);
        drop(backend);
    }
}

// S1 + S2 / P8: a repeated sample must not launch again, nor may a rollback
// through two already retired deadlines resurrect either of them. A third
// independent occurrence proves the scheduler is still live after rollback.
#[tokio::test]
async fn repeated_observations_and_rollback_do_not_relaunch_cron() {
    let fixture = Fixture::new();
    fixture.configure_bots(json!({})).await;
    fixture.definitions(json!([scheduled("repeatable", cron("* * * * *", "UTC"), "INDEPENDENT OCCURRENCE")]));
    let (backend, mut timeline) = controlled_backend(&fixture, "2026-12-02T00:59:59Z", json!({})).await;
    timeline.waiting().await;
    for (wall, awake_ms, expected) in [
        ("2026-12-02T01:00:00.150Z", 1150, 1),
        ("2026-12-02T01:00:00.150Z", 1150, 1),
        ("2026-12-02T01:01:00.150Z", 61_150, 2),
        ("2026-12-02T01:01:00.150Z", 61_150, 2),
        ("2026-12-02T00:59:58Z", 62_150, 2),
        ("2026-12-02T01:00:00.150Z", 64_300, 2),
        ("2026-12-02T01:01:00.150Z", 124_300, 2),
        ("2026-12-02T01:02:00.150Z", 184_300, 3),
    ] {
        timeline.set(wall, awake_ms);
        timeline.waiting().await;
        assert!(wait_until(DEADLINE, || fixture.submitted().len() >= expected).await, "expected launch by {wall}");
        assert_eq!(agent_starts(&fixture), expected, "unexpected launch at {wall}");
    }
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!(agent_starts(&fixture), 3);
    assert_eq!(fixture.submitted().len(), 3);
    assert_eq!(ok(get_over_tcp(backend.addr(), "/api/agents/history").await)["total"], 3);
}

#[tokio::test]
async fn refused_cron_launch_leaves_the_next_occurrence_armed() {
    let fixture = Fixture::new();
    fixture.configure_bots(json!({})).await;
    fixture.definitions(json!([scheduled("recurring", cron("* * * * *", "UTC"), FIRST)]));
    let (backend, mut timeline) = controlled_backend(&fixture, "2026-12-02T00:59:59Z", json!({"fail_agent_start":true})).await;
    timeline.waiting().await;
    timeline.set("2026-12-02T01:00:00Z", 1000);
    timeline.waiting().await;
    let document = tokio::time::timeout(DEADLINE, async {
        loop {
            let document = ok(get_over_tcp(backend.addr(), "/api/triggers").await);
            if document["items"][0]["latestAgentLaunches"][0]["stage"] == "failed" { break document; }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.expect("missing failed launch result");
    let launches = document["items"][0]["latestAgentLaunches"].as_array().unwrap();
    assert_eq!(launches.len(), 1);
    let failed = &launches[0];
    assert_eq!(failed["harnessStartOutcome"], "not_started");
    assert_eq!(agent_starts(&fixture), 1);
    assert!(fixture.submitted().is_empty());

    fixture.host.set_behavior(json!({}));
    timeline.set("2026-12-02T01:01:00Z", 61_000);
    timeline.waiting().await;
    assert!(wait_until(DEADLINE, || !fixture.submitted().is_empty()).await);
    let submitted = fixture.submitted();
    assert_eq!(submitted.len(), 1);
    assert_eq!(submitted[0]["text"], "固定 Task 指示\n\n  首次 input\r\n\tkeep blanks  ");
    assert_eq!(agent_starts(&fixture), 2);
    assert_eq!(ok(get_over_tcp(backend.addr(), "/api/agents/history").await)["total"], 1);
}

// S1 + S2 / P33: hold the first started Agent at the external input boundary
// while the next minute launches and submits to a distinct target. Awaiting the
// Bot in the timer loop, or placing a gate around all invocations, fails here.
#[tokio::test]
async fn next_occurrence_invokes_the_bot_while_the_previous_invocation_is_pending() {
    let fixture = Fixture::new();
    fixture.configure_bots(json!({})).await;
    fixture.definitions(json!([scheduled("overlap", cron("* * * * *", "UTC"), "OVERLAP ROUND")]));
    let release = fixture.host.path().join("release-first-prompt");
    let behavior = json!({"prompt_gate":{"wait_for_file":release,"timeout_ms":12_000}});
    let (backend, mut timeline) = controlled_backend(&fixture, "2026-12-02T00:59:59Z", behavior).await;
    timeline.waiting().await;
    timeline.set("2026-12-02T01:00:00.150Z", 1150);
    let prompts = || fixture.host.calls().into_iter().filter(|call| call["kind"] == "connect_input").collect::<Vec<_>>();
    if !wait_until(DEADLINE, || !prompts().is_empty()).await {
        fs::write(&release, "").unwrap();
        panic!("first due signal did not reach the external gate");
    }
    let first_target = prompts()[0]["target"].clone();
    // The first external process took a copy of its behavior before recording
    // the prompt; only later external processes see the changed behavior.
    fixture.host.set_behavior(json!({}));
    fixture.definitions(json!([scheduled("overlap", cron("* * * * *", "UTC"), "NEW ROUND AFTER RELOAD")]));
    let reload = post_json_over_tcp(backend.addr(), "/api/triggers/reload", "{}").await;
    if reload.status != 200 {
        fs::write(&release, "").unwrap();
        panic!("reload failed: {}", reload.body);
    }
    timeline.set("2026-12-02T01:01:00.150Z", 61_150);
    let reached_second = wait_until(Duration::from_secs(4), || !fixture.submitted().is_empty()).await;
    let before_release = fixture.submitted();
    let started_before_release = agent_starts(&fixture);
    fs::write(&release, "").unwrap();
    let both_confirmed = wait_until(DEADLINE, || fixture.submitted().len() >= 2).await;

    assert!(reached_second, "next due signal was blocked by the first invocation");
    assert_eq!(started_before_release, 2);
    assert_eq!(before_release.len(), 1);
    assert_ne!(before_release[0]["target"], first_target);
    assert_eq!(before_release[0]["text"], "固定 Task 指示\n\nNEW ROUND AFTER RELOAD");
    assert!(both_confirmed);
    let submissions = fixture.submitted();
    assert_eq!(submissions.len(), 2);
    assert_eq!(submissions[1]["target"], first_target);
    assert_eq!(submissions[1]["text"], "固定 Task 指示\n\nOVERLAP ROUND");
    assert_eq!(prompts().len(), 2);
    assert_eq!(ok(get_over_tcp(backend.addr(), "/api/agents/history").await)["total"], 2);
}
