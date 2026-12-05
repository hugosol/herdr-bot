use super::*;

const A: &str = "unrouted message A — never replay";
const B: &str = "  独立消息 B\r\n\t保留空白  ";

fn chief_bot(task_id: &Value) -> Value {
    json!({"name":"chief fallback", "when":"", "description":"", "input_rule":"", "output_rule":"", "task_id":task_id})
}

async fn save_chief_bot(backend: &Backend, task_id: &Value) {
    save_bot_as(backend, "fallback-chief", task_id).await;
}

async fn save_bot_as(backend: &Backend, id: &str, task_id: &Value) {
    let content = chief_bot(task_id);
    let saved = ok(post_json_over_tcp(backend.addr, "/api/scheduler/bots/save", &json!({
        "id":id, "content":content.to_string()
    }).to_string()).await);
    assert_eq!(saved["id"], id);
    for (field, expected) in content.as_object().unwrap() {
        assert_eq!(&saved[field], expected, "saved Bot field {field}");
    }
}

// Empty strings are valid summaries, not absent fields or permission to
// change the definition's identity, name, or target exclusivity.
#[tokio::test]
async fn chief_bot_definition_keeps_required_fields_and_target_exclusivity() {
    let fixture = Fixture::new();
    let backend = fixture.start().await;
    let task_id = task(&fixture, &backend, "chief").await;
    let content = chief_bot(&task_id);
    let addr = backend.addr;
    let save = |id: &str, content: Value| {
        let request = json!({"id":id, "content":content.to_string()}).to_string();
        async move { post_json_over_tcp(addr, "/api/scheduler/bots/save", &request).await }
    };
    let invalid = |response: crate::common::HttpResponse| {
        assert!(response.status >= 400, "{}", response.body);
        assert_eq!(serde_json::from_str::<Value>(&response.body).unwrap()["code"], "bot-invalid");
    };
    for field in ["name", "when", "description", "input_rule", "output_rule"] {
        let mut missing = content.clone();
        missing.as_object_mut().unwrap().remove(field);
        invalid(save("fallback-chief", missing).await);
    }
    for (field, value) in [("map_file", "work.json"), ("script", "work.ts"), ("id", "forged-id")] {
        let mut conflicting = content.clone();
        conflicting[field] = json!(value);
        invalid(save("fallback-chief", conflicting).await);
    }
    invalid(save("", content).await);
    save_chief_bot(&backend, &task_id).await;
}

fn call_chief() -> Value {
    json!({"type":"call_bot", "bot_id":"fallback-chief", "zone_id":"selected", "input":B, "file_inputs":[]})
}

fn fall_back_to_chief(id: &str) -> Value {
    let mut definition = rule(id, json!({"type":"startup"}), json!({"type":"current_chief"}), A);
    definition["fallbacks"] = json!([{"on":{"domain":"chat", "error":"ChiefAbsent"}, "action":call_chief()}]);
    definition
}

// S1/P23 (ChiefAbsent)/P28. A real empty authority must select the configured
// Bot. Reusing the primary input or replaying it after creation changes the
// independent terminal writes even if both action diagnostics look right.
#[tokio::test]
async fn absent_chief_starts_bound_chief_with_only_the_fallback_input() {
    let fixture = Fixture::new();
    let backend = fixture.start().await;
    let chief = task(&fixture, &backend, "chief").await;
    save_chief_bot(&backend, &chief).await;
    assert!(current(&backend).await.is_null());
    drop(backend);

    fixture.definitions(json!([fall_back_to_chief("chief-absent")]));
    let backend = fixture.start_with_behavior(native(&fixture, "created-chief")).await;
    action_outcome(&fixture, "chief-absent", "chief-absent").await;
    assert!(crate::common::wait_until(DEADLINE, || !fixture.submitted().is_empty()).await,
        "{}\n{:?}", fs::read_to_string(fixture.path().join("backend.stderr")).unwrap(), fixture.host.calls());
    let chat = fixture.host.chat_registration("created-chief");
    let claim = active_chief(&backend, &chat).await;
    let view = finished(&backend, claim["creationId"].as_str().unwrap()).await;
    assert_eq!(view["stage"], "succeeded", "{view}");
    action_outcome(&fixture, "chief-absent", "chat-launch-confirmed").await;
    assert_eq!(view["chatId"], chat.chat_id);
    let history = ok(get_over_tcp(backend.addr, "/api/chats/history").await);
    assert_eq!(history["total"], 1);
    assert_eq!(history["sessions"][0]["chatId"], chat.chat_id);
    assert_eq!(history["sessions"][0]["records"][0]["sourceTaskId"], chief);
    assert_eq!(history["sessions"][0]["records"][0]["launchOptions"]["input"], B);
    let started = crate::common::read_json_lines(&fixture.host.path().join("started.jsonl"));
    assert_eq!(started.len(), 1);
    assert!(!crate::common::wait_until(std::time::Duration::from_millis(300), || fixture.submitted().len() > 1).await,
        "A must not be replayed after creation");
    let submissions = fixture.submitted();
    assert_eq!(submissions.len(), 1, "no separate delivery or replay of A: {submissions:?}");
    assert_eq!(submissions[0]["target"], started[0]["name"]);
    let text = submissions[0]["text"].as_str().unwrap();
    assert!(!text.contains(A), "primary input leaked into the created chief: {text}");
    assert_eq!(text.matches(B).count(), 1, "B must be submitted once, verbatim: {text}");
}

// A chief still receives the file bindings of its call_bot action. Silently
// applying only the manual-chief prompt would drop the named address.
#[tokio::test]
async fn chief_bot_initial_input_includes_its_own_named_file() {
    let fixture = Fixture::new();
    let backend = fixture.start().await;
    let chief = task(&fixture, &backend, "chief").await;
    save_chief_bot(&backend, &chief).await;
    drop(backend);

    let file = fixture.path().join("selected").join("brief.txt");
    fs::write(&file, "material-content-not-part-of-the-prompt").unwrap();
    let mut definition = fall_back_to_chief("chief-brief");
    definition["fallbacks"][0]["action"]["file_inputs"] =
        json!([{"id":"chief-brief", "zone_id":"selected", "path":"brief.txt"}]);
    fixture.definitions(json!([definition]));
    let _backend = fixture.start_with_behavior(native(&fixture, "chief-with-brief")).await;
    action_outcome(&fixture, "chief-brief", "chat-launch-confirmed").await;
    let submissions = fixture.submitted();
    assert_eq!(submissions.len(), 1);
    let text = submissions[0]["text"].as_str().unwrap();
    let binding = format!("chief-brief: {}", file.display());
    assert!(text.lines().any(|line| line == binding), "named file address missing: {text}");
    assert!(!text.contains("material-content-not-part-of-the-prompt"));
}

fn direct_chief(id: &str, condition: Value, bot_id: &str) -> Value {
    let mut action = call_chief();
    action["bot_id"] = json!(bot_id);
    json!({"id":id, "enabled":true, "condition":condition, "action":action, "fallbacks":[]})
}

// P30: distinct Tasks compete while the first still owns an unbound claim.
// Another due call after registration must also leave that claim unchanged.
#[tokio::test]
async fn concurrent_trigger_calls_cannot_replace_a_starting_or_registered_chief() {
    let fixture = Fixture::new();
    let backend = fixture.start().await;
    let chief = task(&fixture, &backend, "chief").await;
    save_chief_bot(&backend, &chief).await;
    let tasks = ok(post_json_over_tcp(backend.addr, "/api/tasks", &json!({
        "name":"other chief", "taskType":"chief", "chatName":"Other chief", "agent":"pi", "model":"default"
    }).to_string()).await);
    let other = &tasks["tasks"].as_array().unwrap().iter().find(|task| task["name"] == "other chief").unwrap()["id"];
    save_bot_as(&backend, "other-chief", other).await;
    drop(backend);

    fixture.definitions(json!([
        direct_chief("race-one", json!({"type":"startup"}), "fallback-chief"),
        direct_chief("race-two", json!({"type":"startup"}), "other-chief"),
        direct_chief("already-chief", once_after(4), "other-chief"),
    ]));
    let gate = Gate::new(&fixture, "release-trigger-start");
    let mut behavior = native(&fixture, "concurrent-chief");
    behavior["agent_start_gate"] = gate.behavior();
    let backend = fixture.start_with_behavior(behavior).await;
    let log = || fs::read_to_string(fixture.path().join("backend.stderr")).unwrap();
    let rejected_racers = |log: &str| log.lines().filter(|line| {
        line.starts_with("[trigger] rule=race-") && line.contains("outcome=chat-preparation-rejected")
    }).count();
    assert!(crate::common::wait_until(DEADLINE, || rejected_racers(&log()) == 1 &&
        fixture.host.calls().iter().any(|call| call["kind"] == "agent_start")).await, "{}", log());
    let starting = current(&backend).await;
    assert_eq!(starting["phase"], "starting");
    assert!(starting["chatId"].is_null());
    assert!(fixture.submitted().is_empty());
    assert_eq!(fixture.host.tabs().len(), 1);
    drop(gate);

    let view = finished(&backend, starting["creationId"].as_str().unwrap()).await;
    assert_eq!(view["stage"], "succeeded", "{view}");
    let chat = fixture.host.chat_registration("concurrent-chief");
    let registered = active_chief(&backend, &chat).await;
    assert_eq!(registered["claimId"], starting["claimId"]);
    action_outcome(&fixture, "already-chief", "chat-preparation-rejected").await;
    assert_eq!(active_chief(&backend, &chat).await, registered);
    assert_eq!(rejected_racers(&log()), 1);
    assert_eq!(fixture.host.tabs().len(), 1);
    assert_eq!(fixture.host.calls().iter().filter(|call| call["kind"] == "agent_start").count(), 1);
    assert_eq!(fixture.submitted().len(), 1);
    assert_eq!(ok(get_over_tcp(backend.addr, "/api/chats/history").await)["total"], 1);
}

// Restart clears authority and admission without closing the native process.
// ChiefAbsent fallback can launch a distinct chief while that process survives.
#[tokio::test]
async fn trigger_claim_is_independent_of_an_old_process_after_restart() {
    let fixture = Fixture::new();
    let backend = fixture.start().await;
    let chief = task(&fixture, &backend, "chief").await;
    save_chief_bot(&backend, &chief).await;
    let gate = Gate::new(&fixture, "release-old-chief-process");
    let query = json!({"native_targets":{"old-chief-process":{"native_session_gate":gate.behavior()}}});
    fixture.host.set_behavior(query);
    let mut process = OwnedProcess(Command::new(fixture.host.executable())
        .args(["agent", "get", "old-chief-process"]).stdout(Stdio::null()).stderr(Stdio::null())
        .spawn().unwrap());
    let pid = process.0.id();
    assert!(crate::common::wait_until(DEADLINE, || fixture.host.calls().iter().any(|call| {
        call["target"] == "old-chief-process" && call["pid"] == pid
    })).await);
    let mut old_behavior = native(&fixture, "old-chief");
    old_behavior["launch_pid"] = json!(pid);
    let (old, _) = start_chat_with_behavior(&fixture, &backend, &chief, "old-chief", old_behavior).await;
    let old_claim = active_chief(&backend, &old).await;
    let old_target = last_started_alias(&fixture);
    let submissions_before = fixture.submitted();
    drop(backend);

    let backend = fixture.start().await;
    assert_eq!(current(&backend).await, Value::Null);
    assert_eq!(qualify(&backend, &old).await, 401);
    assert_eq!(old.event(backend.addr, "heartbeat", None).await.status, 401);
    assert_eq!(current(&backend).await, Value::Null);
    drop(backend);

    fixture.definitions(json!([fall_back_to_chief("chief-after-restart")]));
    let backend = fixture.start_with_behavior(native(&fixture, "replacement-chief")).await;
    action_outcome(&fixture, "chief-after-restart", "chief-absent").await;
    action_outcome(&fixture, "chief-after-restart", "chat-launch-confirmed").await;
    let new = fixture.host.chat_registration("replacement-chief");
    let new_claim = active_chief(&backend, &new).await;
    assert_ne!(new_claim["claimId"], old_claim["claimId"]);
    assert_ne!(new.chat_id, old.chat_id);
    assert_eq!(qualify(&backend, &old).await, 401);
    assert_eq!(old.event(backend.addr, "heartbeat", None).await.status, 401);
    assert_eq!(current(&backend).await, new_claim);
    assert!(process.0.try_wait().unwrap().is_none(), "revoking the old connection did not exit its process");
    let calls = fixture.host.calls();
    assert_eq!(calls.iter().filter(|call| call["kind"] == "agent_start").count(), 2);
    assert!(!calls.iter().any(|call| call["kind"] == "tab_close"));
    assert_eq!(fixture.host.tabs().len(), 2);
    let submissions = fixture.submitted();
    assert_eq!(submissions.len(), submissions_before.len() + 1);
    assert_eq!(&submissions[..submissions_before.len()], submissions_before.as_slice());
    let last = submissions.last().unwrap();
    assert_ne!(last["target"], old_target);
    assert_eq!(last["target"], last_started_alias(&fixture));
    let text = last["text"].as_str().unwrap();
    assert!(!text.contains(A) && text.contains(B), "new initial input: {text}");
}
