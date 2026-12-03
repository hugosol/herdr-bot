use super::startup::{Backend, DEADLINE, Fixture, ok};
use crate::common::{ChatCredentials, get_over_tcp, post_json_over_tcp};
use serde_json::{Value, json};
use std::{fs, process::{Child, Command, Stdio}};

#[path = "chief_fallback.rs"]
mod chief_fallback;

const MESSAGE: &str = "  Trigger 消息 0521\r\n\t保留末尾空白  ";

fn rule(id: &str, condition: Value, target: Value, input: &str) -> Value {
    json!({"id": id, "enabled": true, "condition": condition,
        "action": {"type": "send_message", "target": target, "input": input}, "fallbacks": []})
}

async fn task(fixture: &Fixture, backend: &Backend, role: &str) -> Value {
    ok(post_json_over_tcp(backend.addr, "/api/zones", &json!({"id":"selected", "path":fixture.path().join("selected")}).to_string()).await);
    let task = ok(post_json_over_tcp(backend.addr, "/api/tasks", &json!({
        "name":"message test", "taskType":role, "chatName":"Same title", "agent":"pi", "model":"default"
    }).to_string()).await);
    task["tasks"][0]["id"].clone()
}

fn native(fixture: &Fixture, id: &str) -> Value {
    let file = fixture.path().join(format!("{id}.jsonl"));
    let header = json!({"type":"session", "version":3, "id":id, "cwd":fixture.path().join("selected")});
    fs::write(&file, format!("{header}\n")).unwrap();
    json!({"native_session":{"source":"herdr:pi", "agent":"pi", "kind":"path", "value":file}})
}

async fn launch(backend: &Backend, task: &Value) -> String {
    let request = json!({"zone":"selected", "taskId":task});
    let preview = ok(post_json_over_tcp(backend.addr, "/api/chats/preview", &request.to_string()).await);
    let created = post_json_over_tcp(backend.addr, "/api/chats", &json!({
        "zone":"selected", "taskId":task, "chatNo":preview["chatNo"]
    }).to_string()).await;
    assert_eq!(created.status, 202, "{}", created.body);
    serde_json::from_str::<Value>(&created.body).unwrap()["id"].as_str().unwrap().to_owned()
}

async fn finished(backend: &Backend, id: &str) -> Value {
    tokio::time::timeout(DEADLINE, async {
        loop {
            let view = ok(get_over_tcp(backend.addr, &format!("/api/chats/{id}")).await);
            if matches!(view["stage"].as_str(), Some("succeeded" | "failed")) { return view; }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }).await.expect("Chat creation finishes")
}

async fn current(backend: &Backend) -> Value {
    ok(get_over_tcp(backend.addr, "/api/chief").await)["current"].clone()
}

async fn qualify(backend: &Backend, chat: &ChatCredentials) -> u16 {
    chat.request(backend.addr, "POST", "/api/chief/qualify", Some(&json!({"chatId":chat.chat_id}).to_string())).await.status
}

async fn action_outcome(fixture: &Fixture, id: &str, outcome: &str) {
    let read = || fs::read_to_string(fixture.path().join("backend.stderr")).unwrap();
    let prefix = format!("[trigger] rule={id} ");
    let expected = format!("outcome={outcome}");
    let fallback = if outcome == "chief-absent" { "fallback_candidate=ChiefAbsent" } else { "fallback_candidate=-" };
    assert!(crate::common::wait_until(DEADLINE, || read().lines().any(|line| {
        line.starts_with(&prefix) && line.split_ascii_whitespace().any(|field| field == expected)
            && line.split_ascii_whitespace().any(|field| field == fallback)
    })).await, "expected {outcome} ({fallback}) for {id}: {}", read());
}

struct OwnedProcess(Child);

impl Drop for OwnedProcess {
    fn drop(&mut self) {
        let _ = self.0.kill();
        self.0.wait().expect("owned host process exits");
    }
}

// S1/P37: keep the control host and its native owner records across an actual
// backend restart. A sender that consults history or guesses from live host
// inventory would contact the old target. Old credentials must not re-register.
#[tokio::test]
async fn session_identity_fork_groups_restart_retains_offline_chief_without_recovering_credentials() {
    let fixture = Fixture::new();
    let backend = fixture.start().await;
    let chief = task(&fixture, &backend, "chief").await;
    let gate = fixture.path().join("release-old-owner");
    fixture.host.set_behavior(json!({"native_targets":{"old-owner-process":{
        "native_session_gate":{"wait_for_file":gate,"timeout_ms":15000}
    }}}));
    let mut old_owner = OwnedProcess(Command::new(fixture.host.executable())
        .args(["agent", "get", "old-owner-process"]).stdout(Stdio::null()).stderr(Stdio::null())
        .spawn().unwrap());
    assert!(crate::common::wait_until(DEADLINE, || fixture.host.calls().iter().any(|call| {
        call["target"] == "old-owner-process" && call["pid"] == old_owner.0.id()
    })).await);
    let mut behavior = native(&fixture, "previous-chief");
    behavior["launch_pid"] = json!(old_owner.0.id());
    behavior["native_targets"] = json!({"old-owner-process": {
        "native_session_gate": {"wait_for_file":gate,"timeout_ms":15000}
    }});
    fixture.host.set_behavior(behavior.clone());
    let creation = launch(&backend, &chief).await;
    let view = finished(&backend, &creation).await;
    assert_eq!(view["stage"], "succeeded", "{view}");
    let old = fixture.host.chat_registration("previous-chief");
    assert_eq!(qualify(&backend, &old).await, 200);
    assert_eq!(current(&backend).await["chatId"], old.chat_id);
    let started = crate::common::read_json_lines(&fixture.host.path().join("started.jsonl"));
    behavior["agents"] = json!([started.last().expect("old target remains in inventory")]);
    let calls_before = fixture.host.calls().len();
    let submissions_before = fixture.submitted();
    drop(backend);

    fixture.definitions(json!([rule("after-restart", json!({"type":"startup"}), json!({"type":"current_chief"}), MESSAGE)]));
    let backend = fixture.start_with_behavior(behavior).await;
    // Let the startup Trigger be the first authority consumer after boot.
    action_outcome(&fixture, "after-restart", "chief-offline").await;
    assert_eq!(current(&backend).await["chatId"], old.chat_id);
    assert_eq!(qualify(&backend, &old).await, 401);
    assert_eq!(old.event(backend.addr, "heartbeat", None).await.status, 401);
    let replay = json!({"kind":"register", "sessionId":"previous-chief",
        "data":{"agentType":"pi", "cwd":fixture.path().join("selected")}});
    assert_eq!(old.request(backend.addr, "POST", "/api/sessions/events", Some(&replay.to_string())).await.status, 401);
    assert_eq!(qualify(&backend, &old).await, 401);
    assert_eq!(current(&backend).await["chatId"], old.chat_id);
    assert!(old_owner.0.try_wait().unwrap().is_none(), "old observed process survived backend restart");
    assert_eq!(fixture.host.calls().len(), calls_before, "no old target lookup or prompt");
    assert_eq!(fixture.submitted(), submissions_before);
    let history = ok(get_over_tcp(backend.addr, "/api/chats/history").await);
    assert_eq!(history["total"], 1, "credential replay did not create a new registration history entry");
    assert_eq!(history["sessions"][0]["chatId"], old.chat_id);
}

fn once_after(seconds: u64) -> Value {
    let due = chrono::DateTime::<chrono::Utc>::from(
        std::time::SystemTime::now() + std::time::Duration::from_secs(seconds),
    );
    json!({"type":"once", "at":due.to_rfc3339()})
}

fn schedule(fixture: &Fixture, condition: Value, target: Value) {
    fixture.definitions(json!([
        rule("load-witness", json!({"type":"startup"}), json!({"type":"current_chief"}), "startup witness, not the due message"),
        rule("deliver", condition, target, MESSAGE)
    ]));
}

async fn start_chat(fixture: &Fixture, backend: &Backend, task: &Value, native_id: &str) -> (ChatCredentials, Value) {
    start_chat_with_behavior(fixture, backend, task, native_id, native(fixture, native_id)).await
}

async fn start_chat_with_behavior(
    fixture: &Fixture, backend: &Backend, task: &Value, native_id: &str, behavior: Value,
) -> (ChatCredentials, Value) {
    fixture.host.set_behavior(behavior);
    let id = launch(backend, task).await;
    let view = finished(backend, &id).await;
    assert_eq!(view["stage"], "succeeded", "{view}");
    let chat = fixture.host.chat_registration(native_id);
    assert_eq!(view["chatId"], chat.chat_id);
    (chat, view)
}

fn last_started_alias(fixture: &Fixture) -> Value {
    crate::common::read_json_lines(&fixture.host.path().join("started.jsonl"))
        .last().expect("fixture observed a native launch")["name"].clone()
}

async fn restore(fixture: &Fixture, backend: &Backend, chat: &ChatCredentials, native_id: &str) -> Value {
    fixture.host.set_behavior(native(fixture, native_id));
    let restored = ok(post_json_over_tcp(backend.addr, "/api/chats/resume", &chat.selection(native_id, "pi").to_string()).await);
    assert_eq!(restored["outcome"], "restored");
    let fresh = fixture.host.chat_registration(native_id);
    assert_eq!(fresh.chat_id, chat.chat_id);
    assert_ne!(fresh.token, chat.token);
    last_started_alias(fixture)
}

fn focus_snapshot(fixture: &Fixture) -> Option<Vec<u8>> {
    match fs::read(fixture.host.path().join("focused.json")) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => panic!("read controlled native focus: {error}"),
    }
}

fn assert_delivery(fixture: &Fixture, expected_target: Value, other_target: Value, calls_before: usize, submissions_before: usize, focus_before: Option<Vec<u8>>) {
    assert_ne!(expected_target, other_target);
    let original = fixture.submitted();
    let submissions = &original[submissions_before..];
    let for_target = |target: &Value| submissions.iter().filter(|entry| &entry["target"] == target).collect::<Vec<_>>();
    let actual = for_target(&expected_target);
    assert_eq!(actual.len(), 1, "one write to the selected native target");
    assert_eq!(actual[0]["text"].as_str().unwrap().as_bytes(), MESSAGE.as_bytes());
    assert!(for_target(&other_target).is_empty(), "the other native target receives no input");
    assert_eq!(submissions.len(), 1, "no other external write");
    assert!(fixture.host.calls()[calls_before..].iter().all(|call| call["kind"] != "agent_focus"));
    assert_eq!(focus_snapshot(fixture), focus_before, "target resolution preserved native focus");
}

// S1/P15/P18/P19: both same-title candidates are explicitly restored; A is
// neither the latest registration nor the latest terminal. Independent
// per-target records distinguish stable Chat ID from title or recency guessing.
#[tokio::test]
async fn fixed_chat_delivers_exact_bytes_only_to_the_configured_id() {
    let fixture = Fixture::new();
    let backend = fixture.start().await;
    let ordinary = task(&fixture, &backend, "normal").await;
    let (first, first_view) = start_chat(&fixture, &backend, &ordinary, "fixed-a").await;
    let (second, second_view) = start_chat(&fixture, &backend, &ordinary, "fixed-b").await;
    assert_ne!(first.chat_id, second.chat_id);
    assert_eq!(first_view["name"], "Same title");
    assert_eq!(second_view["name"], "Same title");
    drop(backend);

    schedule(&fixture, once_after(4), json!({"type":"chat", "chat_id":first.chat_id}));
    let backend = fixture.start().await;
    action_outcome(&fixture, "load-witness", "chief-absent").await;
    let first_target = restore(&fixture, &backend, &first, "fixed-a").await;
    let second_target = restore(&fixture, &backend, &second, "fixed-b").await;
    let calls_before = fixture.host.calls().len();
    let focus_before = focus_snapshot(&fixture);
    let submissions_before = fixture.submitted().len();
    action_outcome(&fixture, "deliver", "message-submitted").await;
    assert_delivery(&fixture, first_target, second_target, calls_before, submissions_before, focus_before);
}

async fn release(backend: &Backend, claim: &Value) {
    let released = ok(post_json_over_tcp(backend.addr, "/api/chief/release",
        &json!({"claimId":claim["claimId"]}).to_string()).await);
    assert_eq!(released["released"], *claim);
    assert!(released["current"].is_null());
}

async fn active_chief(backend: &Backend, chat: &ChatCredentials) -> Value {
    let claim = current(backend).await;
    assert_eq!(claim["chatId"], chat.chat_id);
    assert_eq!(claim["phase"], "registered");
    assert_eq!(qualify(backend, chat).await, 200);
    claim
}

// S1/P16/P18/P19: the startup witness proves the file was loaded before the
// two same-title chiefs. The old registration and Pane remain reachable; only
// its chief claim is superseded. Caching a target at load cannot deliver to B.
#[tokio::test]
async fn due_rule_resolves_the_replacement_chief_without_focusing() {
    let fixture = Fixture::new();
    schedule(&fixture, once_after(4), json!({"type":"current_chief"}));
    let backend = fixture.start().await;
    action_outcome(&fixture, "load-witness", "chief-absent").await;
    let chief = task(&fixture, &backend, "chief").await;
    let (old, old_view) = start_chat(&fixture, &backend, &chief, "chief-a").await;
    let old_target = last_started_alias(&fixture);
    let old_claim = active_chief(&backend, &old).await;
    release(&backend, &old_claim).await;
    let (new, new_view) = start_chat(&fixture, &backend, &chief, "chief-b").await;
    let new_target = last_started_alias(&fixture);
    assert_ne!(old.chat_id, new.chat_id);
    assert_eq!(old_view["name"], "Same title");
    assert_eq!(new_view["name"], "Same title");
    let new_claim = active_chief(&backend, &new).await;
    assert_ne!(new_claim["claimId"], old_claim["claimId"]);
    assert_eq!(old.event(backend.addr, "heartbeat", None).await.status, 200);
    assert_eq!(qualify(&backend, &old).await, 409);
    let latest = ChatCredentials::register(backend.addr, "recent-decoy", json!({
        "agentType":"pi", "cwd":fixture.path().join("selected"), "sessionName":"Same title"
    })).await;
    assert_eq!(qualify(&backend, &latest).await, 409);
    let calls_before = fixture.host.calls().len();
    let focus_before = focus_snapshot(&fixture);
    let submissions_before = fixture.submitted().len();
    action_outcome(&fixture, "deliver", "message-submitted").await;
    assert_delivery(&fixture, new_target, old_target, calls_before, submissions_before, focus_before);
}

struct Gate(std::path::PathBuf);

impl Gate {
    fn new(fixture: &Fixture, name: &str) -> Self { Self(fixture.path().join(name)) }
    fn behavior(&self) -> Value { json!({"wait_for_file":self.0,"timeout_ms":9000}) }
}

impl Drop for Gate {
    fn drop(&mut self) { fs::write(&self.0, b"").expect("release owned external command"); }
}

// S1/P17: replace A after its real target query has started but before it
// returns. The old native target stays valid; without the post-query claim
// check the released gate lets the old target actually receive the message.
#[tokio::test]
async fn replacement_during_target_query_revokes_the_pending_submission() {
    let fixture = Fixture::new();
    schedule(&fixture, once_after(3), json!({"type":"current_chief"}));
    let backend = fixture.start().await;
    action_outcome(&fixture, "load-witness", "chief-absent").await;
    let chief = task(&fixture, &backend, "chief").await;
    let (old, _) = start_chat(&fixture, &backend, &chief, "race-a").await;
    let old_target = last_started_alias(&fixture);
    let old_claim = active_chief(&backend, &old).await;
    let gate = Gate::new(&fixture, "release-old-query");
    let old_lookup = json!({(old_target.as_str().unwrap()):{"native_session_gate":gate.behavior()}});
    fixture.host.set_behavior(json!({"native_targets":old_lookup}));
    let calls_before = fixture.host.calls().len();
    assert!(crate::common::wait_until(DEADLINE, || fixture.host.calls()[calls_before..].iter().any(|call| {
        call["kind"] == "agent_get" && call["target"] == old_target
    })).await, "due Trigger entered the old target's native query");
    release(&backend, &old_claim).await;
    let mut new_behavior = native(&fixture, "race-b");
    new_behavior["native_targets"] = old_lookup;
    let (new, _) = start_chat_with_behavior(&fixture, &backend, &chief, "race-b", new_behavior).await;
    assert_ne!(new.chat_id, old.chat_id);
    active_chief(&backend, &new).await;
    assert_eq!(old.event(backend.addr, "heartbeat", None).await.status, 200);
    assert_eq!(qualify(&backend, &old).await, 409);
    let submissions_before = fixture.submitted();
    let after_replacement = fixture.host.calls().len();
    drop(gate);
    action_outcome(&fixture, "deliver", "chief-changed").await;
    assert_eq!(fixture.submitted(), submissions_before, "no message beyond the two chiefs’ startup input");
    assert!(fixture.host.calls()[after_replacement..].iter().all(|call| call["kind"] != "agent_prompt"));
}

// S1/P29: an invalid authority read is an error, not an empty chief slot.
// Keep it malformed across process initialization and observe the public
// authority error independently of the Trigger's terminal diagnostic.
#[tokio::test]
async fn broken_authority_read_is_not_chief_absence() {
    let fixture = Fixture::new();
    drop(fixture.start().await);
    let config = herdr_bot::Config::load(&fixture.path().join("herdr-bot.toml")).unwrap();
    fs::write(config.sessions.history_file.with_extension("chief.json"), "{").unwrap();
    fixture.definitions(json!([rule("broken-authority", json!({"type":"startup"}), json!({"type":"current_chief"}), MESSAGE)]));
    let backend = fixture.start().await;
    let response = get_over_tcp(backend.addr, "/api/chief").await;
    assert_eq!(response.status, 500, "{}", response.body);
    assert_eq!(serde_json::from_str::<Value>(&response.body).unwrap()["code"], "chief-storage-failed");
    action_outcome(&fixture, "broken-authority", "message-lookup-failed").await;
    assert!(fixture.host.calls().is_empty(), "an unreadable claim cannot authorize native lookup or input");
    assert!(fixture.submitted().is_empty());
}

// S1/P29: the online window expires but the qualifying claim is retained.
// Treating an absent live target as an absent chief would report a match.
#[tokio::test]
async fn retained_offline_chief_is_not_absent() {
    let fixture = Fixture::new();
    let path = fixture.path().join("herdr-bot.toml");
    let mut config = fs::read_to_string(&path).unwrap();
    config.push_str("\n[sessions]\nonline_timeout_seconds = 1\noffline_retention_seconds = 30\n");
    fs::write(path, config).unwrap();
    schedule(&fixture, once_after(3), json!({"type":"current_chief"}));
    let backend = fixture.start().await;
    action_outcome(&fixture, "load-witness", "chief-absent").await;
    let chief = task(&fixture, &backend, "chief").await;
    let (chat, _) = start_chat(&fixture, &backend, &chief, "offline").await;
    assert_eq!(current(&backend).await["chatId"], chat.chat_id);
    let before = fixture.host.calls().len();
    let submissions_before = fixture.submitted();
    action_outcome(&fixture, "deliver", "chief-offline").await;
    assert_eq!(current(&backend).await["chatId"], chat.chat_id);
    let response = chat.request(backend.addr, "POST", "/api/chief/qualify", Some(&json!({"chatId":chat.chat_id}).to_string())).await;
    assert_eq!(serde_json::from_str::<Value>(&response.body).unwrap()["code"], "chat-offline");
    assert_eq!(fixture.host.calls().len(), before);
    assert_eq!(fixture.submitted(), submissions_before);
}

async fn wait_for_native_start(fixture: &Fixture, before: usize) {
    assert!(crate::common::wait_until(DEADLINE, || fixture.host.calls()[before..].iter().any(|call| call["kind"] == "agent_start")).await);
}

// S1/P29: a real chief creation holds authority before Chat registration;
// the due action cannot interpret that as a free slot or produce a prompt.
#[tokio::test]
async fn pending_creation_is_not_chief_absence() {
    let fixture = Fixture::new();
    schedule(&fixture, once_after(3), json!({"type":"current_chief"}));
    let backend = fixture.start().await;
    action_outcome(&fixture, "load-witness", "chief-absent").await;
    let chief = task(&fixture, &backend, "chief").await;
    let gate = Gate::new(&fixture, "release-chief-creation");
    let mut behavior = native(&fixture, "creating");
    behavior["agent_start_gate"] = gate.behavior();
    fixture.host.set_behavior(behavior);
    let before = fixture.host.calls().len();
    let id = launch(&backend, &chief).await;
    wait_for_native_start(&fixture, before).await;
    let claim = current(&backend).await;
    assert_eq!(claim["phase"], "starting");
    assert!(claim["chatId"].is_null());
    let gated = fixture.host.calls().len();
    action_outcome(&fixture, "deliver", "chief-starting").await;
    assert_eq!(current(&backend).await, claim);
    assert_eq!(fixture.host.calls().len(), gated);
    assert!(fixture.submitted().is_empty());
    drop(gate);
    assert_eq!(finished(&backend, &id).await["stage"], "succeeded");
}

// S1/P29: hold a real Resume at the owned process boundary. The reservation
// remains public and suppresses sending even though the old Chat is retained.
#[tokio::test]
async fn pending_restoration_is_not_chief_absence() {
    let fixture = Fixture::new();
    let backend = fixture.start().await;
    let chief = task(&fixture, &backend, "chief").await;
    let (old, _) = start_chat(&fixture, &backend, &chief, "restoring").await;
    let claim = current(&backend).await;
    ok(post_json_over_tcp(backend.addr, "/api/chief/release", &json!({"claimId":claim["claimId"]}).to_string()).await);
    let submissions_before = fixture.submitted();
    drop(backend);
    schedule(&fixture, once_after(4), json!({"type":"current_chief"}));
    let backend = fixture.start().await;
    action_outcome(&fixture, "load-witness", "chief-absent").await;
    let gate = Gate::new(&fixture, "release-chief-restoration");
    let mut behavior = native(&fixture, "restoring");
    behavior["workspace_list_gate"] = gate.behavior();
    fixture.host.set_behavior(behavior);
    let addr = backend.addr;
    let request = old.selection("restoring", "pi").to_string();
    let before = fixture.host.calls().len();
    let resume = tokio::spawn(async move { post_json_over_tcp(addr, "/api/chats/resume", &request).await });
    assert!(crate::common::wait_until(DEADLINE, || fixture.host.calls()[before..].iter().any(|call| call["kind"] == "workspace_list")).await);
    let claim = current(&backend).await;
    assert_eq!(claim["phase"], "resuming");
    assert_eq!(claim["chatId"], old.chat_id);
    let gated = fixture.host.calls().len();
    action_outcome(&fixture, "deliver", "chief-restoring").await;
    assert_eq!(current(&backend).await, claim);
    assert_eq!(fixture.host.calls().len(), gated);
    assert_eq!(fixture.submitted(), submissions_before);
    drop(gate);
    let restored = tokio::time::timeout(DEADLINE, resume).await.unwrap().unwrap();
    assert_eq!(ok(restored)["outcome"], "restored");
    assert_eq!(fixture.submitted(), submissions_before);
}

// S1/P29: a start timeout leaves a real identity reservation, even with no
// Chat ID yet. Verify conflicting public creation is refused and no message
// is attempted; unconfirmed external effects cannot free that slot.
#[tokio::test]
async fn uncertain_start_keeps_the_chief_identity_occupied() {
    let fixture = Fixture::new();
    schedule(&fixture, once_after(3), json!({"type":"current_chief"}));
    let backend = fixture.start().await;
    action_outcome(&fixture, "load-witness", "chief-absent").await;
    let chief = task(&fixture, &backend, "chief").await;
    fixture.host.set_behavior(json!({"timeout_agent_start":true}));
    let id = launch(&backend, &chief).await;
    assert_eq!(finished(&backend, &id).await["failure"]["code"], "herdr-timeout");
    let claim = current(&backend).await;
    assert_eq!(claim["phase"], "uncertain");
    let preview = ok(post_json_over_tcp(backend.addr, "/api/chats/preview", &json!({"zone":"selected", "taskId":chief}).to_string()).await);
    let request = json!({"zone":"selected", "taskId":chief, "chatNo":preview["chatNo"]});
    let before = fixture.host.calls().len();
    let conflict = post_json_over_tcp(backend.addr, "/api/chats", &request.to_string()).await;
    assert_eq!(conflict.status, 409, "{}", conflict.body);
    assert_eq!(serde_json::from_str::<Value>(&conflict.body).unwrap()["code"], "chief-occupied");
    action_outcome(&fixture, "deliver", "chief-occupied").await;
    assert_eq!(current(&backend).await, claim);
    assert_eq!(fixture.host.calls().len(), before);
    assert!(fixture.submitted().is_empty());
}

// S1/P29: failing the selected online chief's native lookup neither changes
// its public authority nor submits a message or publishes an absence match.
#[tokio::test]
async fn native_target_query_failure_is_not_chief_absence() {
    let fixture = Fixture::new();
    schedule(&fixture, once_after(3), json!({"type":"current_chief"}));
    let backend = fixture.start().await;
    action_outcome(&fixture, "load-witness", "chief-absent").await;
    let chief = task(&fixture, &backend, "chief").await;
    let (chat, _) = start_chat(&fixture, &backend, &chief, "query-failure").await;
    let alias = last_started_alias(&fixture);
    let claim = active_chief(&backend, &chat).await;
    fixture.host.set_behavior(json!({"native_targets":{(alias.as_str().unwrap()):{"fail_agent_get":true}}}));
    let before = fixture.host.calls().len();
    let submissions_before = fixture.submitted();
    action_outcome(&fixture, "deliver", "message-lookup-failed").await;
    assert_eq!(active_chief(&backend, &chat).await, claim);
    let calls = fixture.host.calls();
    assert!(calls[before..].iter().any(|call| call["kind"] == "agent_get" && call["target"] == alias));
    assert!(calls[before..].iter().all(|call| call["kind"] != "agent_prompt"));
    assert_eq!(fixture.submitted(), submissions_before);
}

// S1/P24/P29: the host has accepted the full input but loses the acknowledgement.
// A second action is configured against a definite error; it must not send,
// and restarting with the expired definition must not replay either message.
#[tokio::test]
async fn ambiguous_send_does_not_reclassify_or_replay_the_message() {
    let fixture = Fixture::new();
    let target = json!({"type":"current_chief"});
    let mut deliver = rule("deliver", once_after(3), target.clone(), MESSAGE);
    deliver["fallbacks"] = json!([{"on":{"domain":"chat","error":"ChiefAbsent"},
        "action":{"type":"send_message","target":target,"input":"MUST NOT SEND A BACKUP"}}]);
    fixture.definitions(json!([
        rule("load-witness", json!({"type":"startup"}), json!({"type":"current_chief"}), "startup witness"),
        deliver
    ]));
    let backend = fixture.start().await;
    action_outcome(&fixture, "load-witness", "chief-absent").await;
    let chief = task(&fixture, &backend, "chief").await;
    let (chat, _) = start_chat(&fixture, &backend, &chief, "uncertain-send").await;
    let target = last_started_alias(&fixture);
    let claim = active_chief(&backend, &chat).await;
    fixture.host.set_behavior(json!({"prompt_fault":"ambiguous-ack"}));
    let before = fixture.host.calls().len();
    let submissions_before = fixture.submitted().len();
    action_outcome(&fixture, "deliver", "message-send-uncertain").await;
    assert_eq!(current(&backend).await, claim);
    let prompt_count = || fixture.host.calls()[before..].iter().filter(|call| call["kind"] == "agent_prompt").count();
    let window = std::time::Duration::from_millis(300);
    assert!(!crate::common::wait_until(window, || prompt_count() > 1).await);
    assert_eq!(fixture.submitted()[submissions_before..], [json!({"target":target,"text":MESSAGE})]);
    assert_eq!(prompt_count(), 1);
    drop(backend);

    let backend = fixture.start().await;
    action_outcome(&fixture, "load-witness", "chief-offline").await;
    assert_eq!(current(&backend).await, claim);
    assert!(!crate::common::wait_until(window, || {
        fs::read_to_string(fixture.path().join("backend.stderr")).unwrap().contains("rule=deliver ")
    }).await, "the expired invocation cannot resume on restart");
    assert_eq!(fixture.submitted()[submissions_before..], [json!({"target":target,"text":MESSAGE})]);
    assert_eq!(prompt_count(), 1);
}



