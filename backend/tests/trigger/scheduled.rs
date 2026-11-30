use chrono::{DateTime, Utc};
use herdr_bot::{
    Config, PowerOff, PowerOffFailure, app_with_state, sessions::SessionsState,
    trigger::{Clock, ClockSample, start_with_clock},
};
use std::{future::pending, sync::Arc, time::SystemTime};
use tokio::{net::TcpListener, sync::mpsc, task::JoinHandle};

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
    assert_eq!(ok(get_over_tcp(backend.addr, "/api/chats/history").await)["total"], 1);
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

struct RunningBackend {
    addr: SocketAddr,
    server: JoinHandle<()>,
}

impl Drop for RunningBackend {
    fn drop(&mut self) {
        self.server.abort();
    }
}

struct ForbiddenPowerOff;

impl PowerOff for ForbiddenPowerOff {
    fn power_off(&self) -> Result<(), PowerOffFailure> {
        panic!("this fixture cannot power off the workstation")
    }
}

async fn controlled_backend(fixture: &Fixture, initial_wall: &str, behavior: Value) -> (RunningBackend, Timeline) {
    let (tx, samples) = mpsc::unbounded_channel();
    let (waiting, rx) = mpsc::unbounded_channel();
    let clock = ControlledClock { current: ClockSample::new(utc(initial_wall), Duration::ZERO), samples, waiting };
    let config = Config::load(&fixture.path().join("herdr-bot.toml")).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let sessions = Arc::new(SessionsState::with_policy(config.sessions.policy()));
    let (app, state) = app_with_state(&config, Arc::new(ForbiddenPowerOff), sessions);
    state.attach_listener(&listener).unwrap();
    fixture.host.set_behavior(behavior);
    fs::write(fixture.host.path().join("launch_endpoint.txt"), addr.to_string()).unwrap();
    start_with_clock(state, &config.base_directory, clock);
    let server = tokio::spawn(async move {
        axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await.unwrap();
    });
    (RunningBackend { addr, server }, Timeline { samples: tx, waiting: rx })
}

// S1 + S2 / P7 and P9: Shanghai 09:00 is 01:00 UTC on this day. Treating
// the zone as UTC or requiring a zero-latency wake would drop the real start.
#[tokio::test]
async fn cron_uses_configured_zone_and_allows_normal_wake_latency() {
    let fixture = Fixture::new();
    fixture.configure_bots(json!({})).await;
    fixture.definitions(json!([scheduled("shanghai", cron("0 9 * * *", "Asia/Shanghai"), "SHANGHAI NINE AM")]));
    let (backend, timeline) = controlled_backend(&fixture, "2026-12-02T00:59:59Z", json!({})).await;
    timeline.set("2026-12-02T01:00:00.125Z", 1125);
    assert!(wait_until(DEADLINE, || !fixture.submitted().is_empty()).await, "expected the configured Bot at 01:00 UTC");
    assert_eq!(fixture.submitted()[0]["text"], "固定 Task 指示\n\nSHANGHAI NINE AM");
    assert_eq!(ok(get_over_tcp(backend.addr, "/api/chats/history").await)["total"], 1);
}

// S1 + S2 / P3: a permissive startup shape, repaired cron, or default zone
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
    assert_eq!(ok(get_over_tcp(backend.addr, "/api/chats/history").await)["total"], count + 2);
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
    assert_eq!(ok(get_over_tcp(backend.addr, "/api/chats/history").await)["total"], 2);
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
        assert_eq!(ok(get_over_tcp(backend.addr, "/api/chats/history").await)["total"], expected);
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
    assert_eq!(ok(get_over_tcp(backend.addr, "/api/chats/history").await)["total"], 3);
}

// S1 + S2 / P33: hold the first started Chat at the external input boundary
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
    let prompts = || fixture.host.calls().into_iter().filter(|call| call["kind"] == "agent_prompt").collect::<Vec<_>>();
    if !wait_until(DEADLINE, || !prompts().is_empty()).await {
        fs::write(&release, "").unwrap();
        panic!("first due signal did not reach the external gate");
    }
    let first_target = prompts()[0]["target"].clone();
    // The first external process took a copy of its behavior before recording
    // the prompt; only later external processes see the changed behavior.
    fixture.host.set_behavior(json!({}));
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
    assert_eq!(before_release[0]["text"], "固定 Task 指示\n\nOVERLAP ROUND");
    assert!(both_confirmed);
    let submissions = fixture.submitted();
    assert_eq!(submissions.len(), 2);
    assert_eq!(submissions[1]["target"], first_target);
    assert_eq!(prompts().len(), 2);
    assert_eq!(ok(get_over_tcp(backend.addr, "/api/chats/history").await)["total"], 2);
}
