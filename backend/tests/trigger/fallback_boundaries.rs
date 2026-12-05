use super::{Backend, DEADLINE, Fixture, ok, rule};
use crate::common::{get_over_tcp, post_json_over_tcp, read_json_lines, register_launch, wait_until};
use serde_json::{Value, json};
use std::{fs, time::Duration};

fn fallback(error: &str) -> Value {
    json!({"on":{"domain":"chat","error":error},
        "action":rule("", true, "other-worker", "disabled", "MUST NOT START A BACKUP")["action"]})
}

fn deploy(fixture: &Fixture, fallbacks: &[Value]) {
    let mut definition = rule("boundary", true, "worker", "selected", "  original only\r\n\t  ");
    definition["fallbacks"] = json!(fallbacks);
    fixture.definitions(json!([definition]));
}

fn log(fixture: &Fixture) -> String {
    fs::read_to_string(fixture.path().join("backend.stderr")).unwrap()
}

async fn creation(fixture: &Fixture, backend: &Backend, ordinal: u8, outcome: &str, effect: &str) -> Value {
    let prefix = format!("[trigger] rule=boundary condition=startup action={ordinal} ");
    let expected = format!(" outcome={outcome} launch_effect={effect} ");
    assert!(wait_until(DEADLINE, || log(fixture).lines().any(|line| line.starts_with(&prefix) && line.contains(&expected))).await,
        "{}", log(fixture));
    let log = log(fixture);
    let line = log.lines().find(|line| line.starts_with(&prefix)).unwrap();
    let id = line.rsplit_once(" creation=").unwrap().1;
    ok(get_over_tcp(backend.addr, &format!("/api/chats/{id}")).await)
}

fn host_count(fixture: &Fixture, kind: &str) -> usize {
    fixture.host.calls().iter().filter(|entry| entry["kind"] == kind).count()
}

fn started(fixture: &Fixture) -> Vec<Value> {
    read_json_lines(&fixture.host.path().join("started.jsonl"))
}

async fn no_more_launches(fixture: &Fixture, expected: usize) {
    // Observe absence after the actual terminal disposition, not while the
    // first action or a lower-level retry is still in progress.
    assert!(!wait_until(Duration::from_millis(300), || host_count(fixture, "workspace_list") > expected).await);
    for kind in ["workspace_list", "tab_create", "agent_start"] {
        assert_eq!(host_count(fixture, kind), expected, "{kind}: {:?}", fixture.host.calls());
    }
    assert_eq!(fixture.host.tabs().len(), expected);
    assert_eq!(host_count(fixture, "tab_close"), 0);
}

// P21: a later matching entry is dangerous evidence for a skipping loop.
#[tokio::test]
async fn stops_at_the_first_nonmatching_entry() {
    let fixture = Fixture::new();
    fixture.configure_bots(json!({})).await;
    fixture.definitions(json!([{
        "id":"do-not-skip", "enabled":true, "condition":{"type":"startup"},
        "action":{"type":"send_message","target":{"type":"current_chief"},"input":"no chief"},
        "fallbacks":[fallback("AgentStartRejected"), fallback("ChiefAbsent")]
    }]));
    let _backend = fixture.start().await;
    assert!(wait_until(DEADLINE, || log(&fixture).contains("outcome=chief-absent")).await, "{}", log(&fixture));
    no_more_launches(&fixture, 0).await;
    assert!(fixture.submitted().is_empty());
}

// P21/P32: the final error would still match if the index were reset or retried.
#[tokio::test]
async fn exhausted_list_does_not_repeat_either_position() {
    let fixture = Fixture::new();
    fixture.configure_bots(json!({})).await;
    deploy(&fixture, &[fallback("AgentStartRejected")]);
    let backend = fixture.start_with_behavior(json!({"fail_agent_start":true})).await;
    for ordinal in [1, 2] {
        let view = creation(&fixture, &backend, ordinal, "chat-launch-failed", "NotStarted").await;
        assert_eq!(view["stage"], "failed");
    }
    no_more_launches(&fixture, 2).await;
    assert!(started(&fixture).is_empty());
    assert!(fixture.submitted().is_empty());
}

// P24/P32: both host commands have recorded start before failing the reply.
// Restart supplies one fresh startup signal but must not replay the first
// uncertain action or resume its unexecuted backup.
#[tokio::test]
async fn uncertain_start_stops_without_retry_or_restart_replay() {
    let fixture = Fixture::new();
    fixture.configure_bots(json!({})).await;
    deploy(&fixture, &[fallback("AgentStartRejected")]);
    for (i, (behavior, code)) in [
        (json!({"agent_start_fault":"lost-reply"}), "herdr-command-failed"),
        (json!({"timeout_agent_start":true}), "herdr-timeout"),
    ].into_iter().enumerate() {
        let backend = fixture.start_with_behavior(behavior).await;
        let view = creation(&fixture, &backend, 1, "chat-launch-failed", "Unknown").await;
        no_more_launches(&fixture, i + 1).await;
        assert_eq!(view["failure"]["code"], code);
        assert!(view["failure"]["message"].as_str().unwrap().contains("无法确认 agent 是否已启动"), "{view}");
        assert_eq!(started(&fixture).len(), i + 1);
        assert_eq!(started(&fixture)[i]["pane_id"], view["paneId"]);
        assert!(fixture.submitted().is_empty());
        assert_eq!(host_count(&fixture, "agent_prompt"), 0);
    }
    fixture.definitions(json!([]));
    let _backend = fixture.start().await;
    no_more_launches(&fixture, 2).await;
}

// P26: a native owner ending before ready, or after ready but before connect-bot
// admission, is a real failure of the launched Chat, not a launch refusal.
#[tokio::test]
async fn started_agent_cannot_fall_back_after_ready_or_admission_failure() {
    for ready in [false, true] {
        let fixture = Fixture::new();
        fixture.configure_bots(json!({})).await;
        deploy(&fixture, &[fallback("AgentStartRejected")]);
        let backend = fixture.start_with_behavior(json!({"manual_launch_events":true})).await;
        assert!(wait_until(DEADLINE, || started(&fixture).len() == 1).await);
        let native = &started(&fixture)[0];
        let links = read_json_lines(&fixture.host.path().join("tab-launches.jsonl"));
        assert_eq!(links[0]["pane"], native["pane_id"]);
        let session = "trigger-boundary-owner";
        let data = json!({"launchId":links[0]["launch"],"targetId":links[0]["target"],
            "agentType":"omp","cwd":native["actual_cwd"],"pid":43127});
        let addr = backend.addr;
        let report = |kind| {
            let body = json!({"kind":kind,"sessionId":session,"data":data}).to_string();
            async move { ok(post_json_over_tcp(addr, "/api/sessions/events", &body).await) }
        };
        report("launch_identity").await;
        let admitted = if ready {
            report("launch_ready").await;
            None
        } else {
            Some(register_launch(addr, session, &data).await)
        };
        report("launch_ended").await;
        let view = creation(&fixture, &backend, 1, "chat-launch-failed", "Started").await;
        assert_eq!(view["stage"], "failed");
        assert_eq!(view["failure"]["stage"], "start");
        let failure = view["failure"]["message"].as_str().unwrap();
        assert!(failure.contains("launch owner ended before input"), "{view}");
        assert!(failure.contains("agent 已启动"), "{view}");
        assert_eq!(view["paneId"], native["pane_id"]);
        assert_eq!(view["chatId"].as_str(), admitted.as_ref().map(|chat| chat.chat_id.as_str()));
        no_more_launches(&fixture, 1).await;
        assert_eq!(host_count(&fixture, "agent_prompt"), 0);
        assert!(fixture.submitted().is_empty());
    }
}

// P24/P26: an already accepted initial input with a lost reply is an
// observable partial effect, distinct from failure to assemble the input.
#[tokio::test]
async fn started_agent_preserves_unknown_submission_and_prompt_failure() {
    for (task_prompt, code, disposition, attempts) in [
        ("fixed", "herdr-command-failed", "unknown", 1),
        ("${missing-resource}", "prompt-dictionary-invalid", "not-submitted", 0),
    ] {
        let fixture = Fixture::new();
        fixture.configure_bots(json!({"prompt":task_prompt})).await;
        deploy(&fixture, &[fallback("AgentStartRejected")]);
        let backend = fixture.start_with_behavior(json!({"prompt_fault":"disconnect"})).await;
        let view = creation(&fixture, &backend, 1, "chat-launch-failed", "Started").await;
        assert_eq!(view["stage"], "failed");
        assert_eq!(view["failure"]["code"], code);
        assert_eq!(view["inputOutcome"], disposition);
        assert_eq!(view["inputSubmitted"], false);
        no_more_launches(&fixture, 1).await;
        assert_eq!(started(&fixture)[0]["pane_id"], view["paneId"]);
        assert_eq!(host_count(&fixture, "agent_prompt"), attempts);
        let submitted = fixture.submitted();
        assert_eq!(submitted.len(), attempts);
        if attempts == 1 {
            assert_eq!(submitted[0]["text"], "fixed\n\n  original only\r\n\t  ");
        }
        assert_eq!(ok(get_over_tcp(backend.addr, "/api/chats/history").await)["total"], 1);
    }
}

// P26/P32: exhausting the existing native retry budget is still one Trigger
// launch. An implementation treating terminal rejection as a launch retry
// would create another Tab; changing underlying retries changes the six calls.
#[tokio::test]
async fn six_bottom_layer_attempts_use_only_one_trigger_action() {
    let fixture = Fixture::new();
    fixture.configure_bots(json!({})).await;
    deploy(&fixture, &[fallback("AgentStartRejected")]);
    let backend = fixture.start_with_behavior(json!({"block_prompt":true})).await;
    let view = creation(&fixture, &backend, 1, "chat-launch-failed", "Started").await;
    assert_eq!(view["stage"], "failed");
    assert_eq!(view["inputOutcome"], "not-submitted");
    no_more_launches(&fixture, 1).await;
    let native = &started(&fixture)[0];
    let calls = fixture.host.calls();
    let prompts: Vec<_> = calls.iter().filter(|entry| entry["kind"] == "agent_prompt").collect();
    assert_eq!(prompts.len(), 6);
    for prompt in prompts {
        assert_eq!(prompt["target"], native["name"]);
        assert_eq!(prompt["text"], "固定 Task 指示\n\n  original only\r\n\t  ");
    }
    assert!(fixture.submitted().is_empty());
}

// P22/P26: a successful input ACK is not a business result. Use the started
// Chat's real credentials to attempt an unauthorized business operation later.
#[tokio::test]
async fn successful_start_is_not_retried_after_a_later_business_failure() {
    let fixture = Fixture::new();
    fixture.configure_bots(json!({})).await;
    deploy(&fixture, &[fallback("AgentStartRejected")]);
    let backend = fixture.start().await;
    let view = creation(&fixture, &backend, 1, "chat-launch-confirmed", "Started").await;
    assert_eq!(view["stage"], "succeeded");
    let native = format!("fixture-session-{}", view["paneId"].as_str().unwrap());
    let chat = fixture.host.chat_registration(&native);
    assert_eq!(view["chatId"], chat.chat_id);
    let request = json!({"chatId":chat.chat_id}).to_string();
    let later = chat.request(backend.addr, "POST", "/api/chief/qualify", Some(&request)).await;
    assert_eq!(later.status, 401, "{}", later.body);
    assert_eq!(serde_json::from_str::<Value>(&later.body).unwrap()["code"], "invalid-chat-credentials");
    assert_eq!(ok(get_over_tcp(backend.addr, "/api/chief").await)["current"], Value::Null);
    no_more_launches(&fixture, 1).await;
    assert_eq!(host_count(&fixture, "agent_prompt"), 1);
    assert_eq!(fixture.submitted().len(), 1);
    assert!(!log(&fixture).contains("business-completed"));
}
