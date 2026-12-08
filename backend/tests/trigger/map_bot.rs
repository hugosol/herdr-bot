use super::startup::{Backend, DEADLINE, Fixture, ok};
use crate::common::{get_over_tcp, post_json_over_tcp, read_json_lines, register_launch, wait_until};
use serde_json::{Value, json};
use std::fs;

const INPUT: &str = "  Map business input\r\n\tkeep these spaces  ";
const FILE_BYTES: &[u8] = b"Map material bytes\r\n";

async fn configure(fixture: &Fixture) -> Value {
    let meta = fixture.path().join("meta-data");
    fs::create_dir(&meta).unwrap();
    fs::write(meta.join("manager-owned.ts"), "// owned manager environment").unwrap();
    fs::write(meta.join("suites.json"), json!({"suites":[{
        "id":"map-omp","name":"Map · OMP","harness":"omp","extensions":["manager-owned.ts"]
    }]}).to_string()).unwrap();
    fixture.configure_bots(json!({})).await;
    fixture.host.set_workspaces(json!([
        {"workspace_id":"w-map","label":"selected"},
        {"workspace_id":"w-chat","label":"bot-playground"}
    ]));
    let backend = fixture.start().await;
    let manager = ok(post_json_over_tcp(backend.addr, "/api/tasks", &json!({
        "name":"map-manager","chatName":"{task.name} {chat.no}","taskType":"manager","agent":"omp",
        "model":"gpt-6.1-sol","thinking":"high","skill":"teach","prompt":"Fixed manager direction",
        "suite":"map-omp","defaultZone":"task-default"
    }).to_string()).await)["tasks"].as_array().unwrap().iter()
        .find(|task| task["name"] == "map-manager").unwrap()["id"].clone();
    let map = json!({"title":"Bound Map","description":"Owned Map definition",
        "map_input_rule":{"files":[{"id":"brief","required":true}]},
        "nodes":{"A":{"title":"A","bot_id":"worker","input":"Node input","zone":"selected","blocked_by":[]}}
    });
    fs::create_dir_all(meta.join("workflow-maps")).unwrap();
    fs::write(meta.join("workflow-maps/bound.json"), map.to_string()).unwrap();
    fs::write(meta.join("bots/flow.json"), json!({"id":"flow","name":"Flow","when":"","description":"",
        "input_rule":"","output_rule":"","map_file":"bound.json"}).to_string()).unwrap();
    let brief = fixture.path().join("task-default").join("brief.txt");
    fs::write(&brief, FILE_BYTES).unwrap();
    ok(post_json_over_tcp(backend.addr, "/api/scheduler/maps/bound.json/preflight", &json!({
        "managerTaskId":manager,"zone":"selected","userInput":INPUT,"fileInputs":[{"id":"brief","path":brief}]
    }).to_string()).await);
    manager
}

fn rule(id: &str, manager: &Value) -> Value {
    json!({"id":id,"enabled":true,"condition":{"type":"startup"},"action":{
        "type":"call_bot","bot_id":"flow","manager_task_id":manager,"zone_id":"selected","input":INPUT,
        "file_inputs":[{"id":"brief","zone_id":"task-default","path":"brief.txt"}]
    },"fallbacks":[]})
}

fn log(fixture: &Fixture) -> String {
    fs::read_to_string(fixture.path().join("backend.stderr")).unwrap()
}

fn started(fixture: &Fixture) -> Vec<Value> {
    read_json_lines(&fixture.host.path().join("started.jsonl"))
}

// S1 (P11/P13/P19): the Bot definition, not the rule, selects the Map. Observe
// manager startup at the real CLI boundary and read Run and Chat independently.
// A plain Task launch or using the manager's default zone cannot meet both facts.
#[tokio::test]
async fn starts_bound_map_and_submits_its_own_requirements_to_the_manager() {
    let fixture = Fixture::new();
    let manager = configure(&fixture).await;
    fixture.definitions(json!([rule("map-start", &manager)]));
    let backend = fixture.start_with_behavior(json!({"consume_named_files":true})).await;
    assert!(wait_until(DEADLINE, || fixture.submitted().len() == 1).await, "{}\n{:?}", log(&fixture), fixture.host.calls());
    let runs = ok(get_over_tcp(backend.addr, "/api/workflow/runs").await);
    assert_eq!(runs["runs"].as_array().unwrap().len(), 1, "{runs}");
    let id = runs["runs"][0]["id"].as_str().unwrap();
    let detail = ok(get_over_tcp(backend.addr, &format!("/api/workflow/runs/{id}")).await);
    let run = &detail["run"];
    let file = fixture.path().join("task-default").join("brief.txt");
    assert_eq!(run["map"], "bound.json");
    assert_eq!(run["managerTaskId"], manager);
    assert_eq!(run["managerZoneId"], "selected");
    assert_eq!(run["mapInput"], json!({"runInput":INPUT,"files":[{"id":"brief","path":file}]}));
    assert_eq!(run["status"], "running");
    assert!(run["finished"].is_null());
    assert_eq!(run["nodes"]["A"]["status"], "pending");
    assert!(detail["startupError"].is_null());

    let host = started(&fixture);
    assert_eq!(host.len(), 1);
    assert_eq!(host[0]["actual_cwd"], json!(fixture.path().join("selected")));
    assert_eq!(host[0]["pane_id"], run["manager"]["paneId"]);
    let history = ok(get_over_tcp(backend.addr, "/api/chats/history").await);
    assert_eq!(history["total"], 1);
    let chat = &history["sessions"][0];
    assert_eq!(chat["chatId"], run["manager"]["chatId"]);
    assert_eq!(chat["records"][0]["sourceTaskId"], manager);
    assert_eq!(chat["records"][0]["launchOptions"]["zoneId"], "selected");
    assert_eq!(chat["records"][0]["launchOptions"]["suite"], "map-omp");

    let calls = fixture.host.calls();
    let native = calls.iter().find(|call| call["kind"] == "agent_start").unwrap();
    let args = native["args"].as_array().unwrap();
    assert_eq!(native["agent_kind"], "omp");
    assert!(args.windows(4).any(|args| args == ["--model", "openai-codex/gpt-6.1-sol", "--thinking", "high"]));
    let metadata = crate::common::test_metadata_file();
    for extension in [fixture.path().join("meta-data").join("manager-owned.ts"),
        metadata.with_file_name("omp-connect-bot.ts"), metadata.with_file_name("omp-manager-chat.ts")] {
        assert!(args.windows(2).any(|args| args[0] == "--extension" && args[1] == json!(extension)), "{args:?}");
    }
    let submissions = fixture.submitted();
    assert_eq!(submissions[0]["target"], host[0]["name"]);
    let text = submissions[0]["text"].as_str().unwrap();
    assert!(text.starts_with("/skill:teach Fixed manager direction\n\n"), "{text}");
    assert!(text.contains(&format!("Run ID: {id}\n")), "{text}");
    assert!(text.contains(&format!("[Named file inputs]\nbrief: {}\n[/Named file inputs]\n\n{INPUT}", file.display())), "{text}");
    assert_eq!(fs::read(file).unwrap(), FILE_BYTES);
    assert_eq!(read_json_lines(&fixture.host.path().join("consumed.jsonl")),
        [json!({"target":host[0]["name"],"files":{"brief":"Map material bytes\r\n"}})]);
}

#[tokio::test]
async fn map_trigger_uses_defaults_only_for_omitted_launch_values() {
    let fixture = Fixture::new();
    let manager = configure(&fixture).await;
    let path = fixture.path().join("meta-data/workflow-maps/bound.json");
    let base: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let mut map = base.clone();
    map["default_manager_task_id"] = manager.clone();
    map["default_zone"] = json!(" selected ");
    fs::write(&path, map.to_string()).unwrap();

    let explicit = rule("map-default-launch", &manager);
    let mut omitted = explicit.clone();
    let call = omitted["action"].as_object_mut().unwrap();
    call.remove("manager_task_id");
    call.remove("zone_id");
    fixture.definitions(json!([omitted]));
    let backend = fixture.start().await;
    assert!(wait_until(DEADLINE, || fixture.submitted().len() == 1).await, "{}", log(&fixture));
    let runs = ok(get_over_tcp(backend.addr, "/api/workflow/runs").await);
    let id = runs["runs"][0]["id"].as_str().unwrap();
    let detail = ok(get_over_tcp(backend.addr, &format!("/api/workflow/runs/{id}")).await);
    assert_eq!(detail["run"]["managerTaskId"], manager);
    assert_eq!(detail["run"]["managerZoneId"], "selected");

    let api = "/api/triggers/validate-action";
    map["default_manager_task_id"] = json!("missing-manager");
    map["default_zone"] = json!("unregistered-zone");
    fs::write(&path, map.to_string()).unwrap();
    let response = post_json_over_tcp(backend.addr, api, &json!({"action":explicit["action"]}).to_string()).await;
    assert_eq!(ok(response), json!({"valid":true}));

    fs::write(&path, base.to_string()).unwrap();
    for (field, code) in [("manager_task_id", "manager-task-id-required"), ("zone_id", "zone-id-required")] {
        let mut action = explicit["action"].clone();
        action.as_object_mut().unwrap().remove(field);
        let response = post_json_over_tcp(backend.addr, api, &json!({"action":action}).to_string()).await;
        assert_eq!(response.status, 400, "{}", response.body);
        assert_eq!(serde_json::from_str::<Value>(&response.body).unwrap()["code"], code);
    }
}

const BACKUP: &str = "  Independent Pi backup\n\t  ";

fn with_backup(id: &str, manager: &Value) -> Value {
    let mut definition = rule(id, manager);
    definition["fallbacks"] = json!([{
        "on":{"domain":"map","error":"AgentStartRejected"},"action":{
            "type":"call_bot","bot_id":"other-worker","zone_id":"disabled","input":BACKUP,
            "file_inputs":[{"id":"backup","zone_id":"disabled","path":"backup.txt"}]
        }
    }]);
    definition
}

fn write_backup(fixture: &Fixture) -> std::path::PathBuf {
    let path = fixture.path().join("disabled").join("backup.txt");
    fs::write(&path, b"independent backup bytes\r\n").unwrap();
    path
}

// S1 (P19/P23): a genuine host response that guarantees a pre-write refusal
// permits one fallback even with the original Map Tab and Run still present.
// Mapping every failure to Unknown, or requiring no Tab, would lose the backup.
#[tokio::test]
async fn structured_pre_start_refusal_allows_only_the_independently_configured_backup() {
    let fixture = Fixture::new();
    let manager = configure(&fixture).await;
    let file = write_backup(&fixture);
    fixture.definitions(json!([with_backup("map-refused", &manager)]));
    let gate = fixture.path().join("release-manager-start");
    let backend = fixture.start_with_behavior(json!({"fail_agent_start":true,
        "agent_start_gate":{"match":"--kind omp","wait_for_file":gate,"timeout_ms":8000}})).await;
    assert!(wait_until(DEADLINE, || fixture.host.calls().iter().any(|call| call["kind"] == "agent_start")
        || log(&fixture).contains("definition-rejected")).await);
    assert_eq!(fixture.host.tabs().len(), 1, "{}", log(&fixture));
    fixture.host.set_behavior(json!({"consume_named_files":true}));
    fs::write(gate, "").unwrap();
    assert!(wait_until(DEADLINE, || log(&fixture).contains("outcome=chat-launch-confirmed")).await, "{}", log(&fixture));

    let runs = ok(get_over_tcp(backend.addr, "/api/workflow/runs").await);
    assert_eq!(runs["runs"].as_array().unwrap().len(), 1, "{runs}");
    let id = runs["runs"][0]["id"].as_str().unwrap();
    let detail = ok(get_over_tcp(backend.addr, &format!("/api/workflow/runs/{id}")).await);
    let failure = &detail["startupError"];
    let tabs = fixture.host.tabs();
    assert_eq!(tabs.len(), 2);
    assert_eq!(failure["stage"], "start");
    assert_eq!(failure["effects"]["agentStarted"], false);
    assert_eq!(failure["effects"]["paneId"], tabs[0]["pane_id"]);
    assert!(detail["run"]["manager"].is_null());
    let calls = fixture.host.calls();
    let launches: Vec<_> = calls.iter().filter(|call| call["kind"] == "agent_start").collect();
    assert_eq!(launches.len(), 2);
    assert_eq!(launches[0]["pane"], tabs[0]["pane_id"]);
    assert_eq!(launches[0]["agent_kind"], "omp");
    assert_eq!(launches[1]["pane"], tabs[1]["pane_id"]);
    assert_eq!(launches[1]["agent_kind"], "pi");
    assert!(!calls.iter().any(|call| call["kind"] == "tab_close"));
    let host = started(&fixture);
    assert_eq!(host.len(), 1);
    assert_eq!(host[0]["pane_id"], tabs[1]["pane_id"]);
    assert_eq!(host[0]["actual_cwd"], json!(fixture.path().join("disabled")));
    assert_eq!(fixture.submitted(), [json!({"target":host[0]["name"],"text":format!(
        "固定 Task 指示\n\n[Named file inputs]\nbackup: {}\n[/Named file inputs]\n\n{BACKUP}", file.display())})]);
    assert_eq!(read_json_lines(&fixture.host.path().join("consumed.jsonl")),
        [json!({"target":host[0]["name"],"files":{"backup":"independent backup bytes\r\n"}})]);
}

async fn terminal_run(fixture: &Fixture, backend: &Backend, id: &str, outcome: &str, effect: &str) -> Value {
    let prefix = format!("[trigger] rule={id} condition=startup action=1 ");
    let marker = format!(" outcome={outcome} launch_effect={effect} domain=map ");
    let matches = |line: &str| line.starts_with(&prefix) && line.contains(&marker);
    assert!(wait_until(DEADLINE, || log(fixture).lines().any(matches)).await, "{}", log(fixture));
    let log = log(fixture);
    let run_id = log.lines().find(|line| matches(line)).unwrap().rsplit_once(" run=").unwrap().1;
    ok(get_over_tcp(backend.addr, &format!("/api/workflow/runs/{run_id}")).await)
}

fn host_count(fixture: &Fixture, kind: &str) -> usize {
    fixture.host.calls().iter().filter(|call| call["kind"] == kind).count()
}

async fn assert_no_backup(fixture: &Fixture, tab_count: usize) {
    // Observe after the terminal launch disposition or later business failure,
    // not while the fallback would still be pending.
    assert!(!wait_until(std::time::Duration::from_millis(300), || fixture.host.tabs().len() > tab_count).await);
    assert_eq!(fixture.host.tabs().len(), tab_count);
    assert!(!fixture.host.calls().iter().any(|call| call["kind"] == "agent_start" && call["agent_kind"] == "pi"));
    assert!(!log(fixture).contains(" action=2 "));
}

// P24: in both variants the host records the manager's start before failing
// its reply. A timeout or incomplete response cannot prove a pre-write block.
#[tokio::test]
async fn timeout_and_lost_start_reply_leave_external_start_but_no_backup() {
    for (behavior, code) in [
        (json!({"agent_start_fault":"lost-reply"}), "herdr-command-failed"),
        (json!({"timeout_agent_start":true}), "herdr-timeout"),
    ] {
        let fixture = Fixture::new();
        let manager = configure(&fixture).await;
        write_backup(&fixture);
        fixture.definitions(json!([with_backup("map-uncertain", &manager)]));
        let backend = fixture.start_with_behavior(behavior).await;
        let detail = terminal_run(&fixture, &backend, "map-uncertain", "map-launch-failed", "Unknown").await;
        let failure = &detail["startupError"];
        assert_eq!(failure["stage"], "start");
        assert_eq!(failure["effects"]["agentStartOutcome"], "unknown");
        assert_eq!(failure["effects"]["agentStarted"], false);
        assert!(detail["run"]["manager"].is_null());
        let host = started(&fixture);
        assert_eq!(host.len(), 1);
        assert_eq!(failure["effects"]["paneId"], host[0]["pane_id"]);
        assert!(log(&fixture).contains(&format!("reason={code} fallback_candidate=-")));
        assert_no_backup(&fixture, 1).await;
        assert_eq!(host_count(&fixture, "agent_start"), 1);
        assert_eq!(host_count(&fixture, "agent_prompt"), 0);
        assert!(fixture.submitted().is_empty());
    }
}

// P26: end an independently started manager with only one of ready and
// admission observed. Neither incomplete launch may masquerade as a refusal.
#[tokio::test]
async fn ready_and_admission_failures_after_manager_start_do_not_fall_back() {
    for ready in [false, true] {
        let fixture = Fixture::new();
        let manager = configure(&fixture).await;
        write_backup(&fixture);
        fixture.definitions(json!([with_backup("map-owner-ended", &manager)]));
        let backend = fixture.start_with_behavior(json!({"manual_launch_events":true})).await;
        assert!(wait_until(DEADLINE, || started(&fixture).len() == 1).await);
        let host = started(&fixture);
        let links = read_json_lines(&fixture.host.path().join("tab-launches.jsonl"));
        assert_eq!(links[0]["pane"], host[0]["pane_id"]);
        let session = "owned-map-manager";
        let data = json!({"launchId":links[0]["launch"],"targetId":links[0]["target"],
            "agentType":"omp","cwd":host[0]["actual_cwd"],"pid":43127});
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

        let detail = terminal_run(&fixture, &backend, "map-owner-ended", "map-launch-failed", "Started").await;
        let failure = &detail["startupError"];
        assert_eq!(failure["stage"], "identity");
        assert!(failure["message"].as_str().unwrap().contains("launch owner ended before input"), "{failure}");
        assert_eq!(failure["effects"]["agentStarted"], true);
        assert_eq!(failure["effects"]["paneId"], host[0]["pane_id"]);
        assert_eq!(failure["effects"]["chatId"].as_str(), admitted.as_ref().map(|chat| chat.chat_id.as_str()));
        assert!(detail["run"]["manager"].is_null());
        assert_no_backup(&fixture, 1).await;
        assert_eq!(host_count(&fixture, "agent_start"), 1);
        assert_eq!(host_count(&fixture, "agent_prompt"), 0);
        assert!(fixture.submitted().is_empty());
    }
}

// P26: one real input reaches the controlled terminal but its reply is lost.
// A second Tab would duplicate work; a rejected result would misstate delivery.
#[tokio::test]
async fn lost_manager_input_reply_keeps_its_run_chat_and_unknown_delivery() {
    let fixture = Fixture::new();
    let manager = configure(&fixture).await;
    write_backup(&fixture);
    fixture.definitions(json!([with_backup("map-input-uncertain", &manager)]));
    let backend = fixture.start_with_behavior(json!({"prompt_fault":"disconnect"})).await;
    let detail = terminal_run(&fixture, &backend, "map-input-uncertain", "map-launch-failed", "Started").await;
    let failure = &detail["startupError"];
    let effects = &failure["effects"];
    assert_eq!(failure["stage"], "submit");
    assert_eq!(effects["agentStarted"], true);
    assert_eq!(effects["associationSaved"], true);
    assert_eq!(effects["inputAttempted"], true);
    assert_eq!(effects["inputSubmitted"], false);
    assert_eq!(effects["inputOutcome"], "unknown");
    assert_eq!(effects["chatId"], detail["run"]["manager"]["chatId"]);
    let history = ok(get_over_tcp(backend.addr, "/api/chats/history").await);
    assert_eq!(history["total"], 1);
    assert_eq!(effects["chatId"], history["sessions"][0]["chatId"]);
    assert_no_backup(&fixture, 1).await;
    let host = started(&fixture);
    assert_eq!(host.len(), 1);
    assert_eq!(effects["paneId"], host[0]["pane_id"]);
    assert_eq!(host_count(&fixture, "agent_prompt"), 1);
    let submitted = fixture.submitted();
    assert_eq!(submitted.len(), 1);
    assert_eq!(submitted[0]["target"], host[0]["name"]);
    assert!(submitted[0]["text"].as_str().unwrap().contains(INPUT));
}

// P26: exercise an actual node launch refusal after manager startup succeeded.
// The node has a known pre-start error for its own agent, not for the manager.
#[tokio::test]
async fn a_later_node_start_refusal_is_not_a_manager_launch_refusal() {
    let fixture = Fixture::new();
    let manager = configure(&fixture).await;
    write_backup(&fixture);
    fixture.definitions(json!([with_backup("map-later-failure", &manager)]));
    let backend = fixture.start().await;
    let detail = terminal_run(&fixture, &backend, "map-later-failure", "map-manager-launch-confirmed", "Started").await;
    let pane = detail["run"]["manager"]["paneId"].as_str().unwrap();
    let chat = fixture.host.chat_registration(&format!("fixture-session-{pane}"));
    assert_eq!(detail["run"]["manager"]["chatId"], chat.chat_id);
    assert_eq!(fs::read(fixture.path().join("task-default").join("brief.txt")).unwrap(), FILE_BYTES);
    let prepare = json!({"chatId":chat.chat_id,"fileInputs":detail["run"]["mapInput"]["files"],
        "confirmed":true,"reason":"Verified the brief bytes"}).to_string();
    ok(chat.request(backend.addr, "POST", "/api/workflow/manager/prepare_inputs", Some(&prepare)).await);
    fixture.host.set_behavior(json!({"fail_agent_start":true}));
    let request = json!({"chatId":chat.chat_id,"nodes":["A"]}).to_string();
    let dispatch = ok(chat.request(backend.addr, "POST", "/api/workflow/manager/dispatch", Some(&request)).await);
    assert_eq!(dispatch["results"][0]["status"], "failed", "{dispatch}");
    assert_eq!(dispatch["results"][0]["failure"]["stage"], "start");
    let id = detail["id"].as_str().unwrap();
    let readback = ok(get_over_tcp(backend.addr, &format!("/api/workflow/runs/{id}")).await);
    assert_eq!(readback["run"]["nodes"]["A"]["status"], "failed");
    assert_eq!(readback["run"]["status"], "running");
    assert_eq!(readback["run"]["manager"], detail["run"]["manager"]);
    assert!(readback["startupError"].is_null());
    assert_no_backup(&fixture, 2).await;
    assert_eq!(started(&fixture).len(), 1);
    assert_eq!(host_count(&fixture, "agent_start"), 2);
    assert_eq!(host_count(&fixture, "agent_prompt"), 1);
    assert_eq!(fixture.submitted().len(), 1);
}

// S1 (P11/P19/P23/P24): direct Map selection and unapproved matcher names
// fail at initialization. A normal Task or an undeclared file reaches the
// existing Run preflight, but neither can launch or authorize the backup.
#[tokio::test]
async fn rejects_direct_map_selection_unapproved_matches_and_invalid_preflight() {
    let fixture = Fixture::new();
    let manager = configure(&fixture).await;
    write_backup(&fixture);
    let worker: Value = serde_json::from_slice(&fs::read(fixture.path().join("meta-data/bots/worker.json")).unwrap()).unwrap();
    let mut direct = with_backup("direct-map", &manager);
    direct["action"].as_object_mut().unwrap().remove("bot_id");
    direct["action"]["map_file"] = json!("bound.json");
    let mut unknown = with_backup("map-unknown", &manager);
    unknown["fallbacks"][0]["on"]["error"] = json!("Unknown");
    let mut wildcard = with_backup("map-wildcard", &manager);
    wildcard["fallbacks"][0]["on"]["error"] = json!("*");
    let mut missing = with_backup("map-no-manager", &manager);
    missing["action"].as_object_mut().unwrap().remove("manager_task_id");
    let mut wrong_role = with_backup("map-wrong-manager", &worker["task_id"]);
    wrong_role["action"]["input"] = json!("must not start a normal Task as manager");
    let mut undeclared = with_backup("map-undeclared-file", &manager);
    undeclared["action"]["file_inputs"][0]["id"] = json!("other");
    fixture.definitions(json!([direct, unknown, wildcard, missing, wrong_role, undeclared]));
    let backend = fixture.start().await;
    let expected = [
        ("direct-map", "definition-invalid"),
        ("map-unknown", "fallback-error-not-allowed"),
        ("map-wildcard", "fallback-error-not-allowed"),
        ("map-no-manager", "manager-task-id-required"),
        ("map-wrong-manager", "reason=run-preflight-rejected"),
        ("map-undeclared-file", "reason=run-preflight-rejected"),
    ];
    assert!(wait_until(DEADLINE, || {
        let log = log(&fixture);
        expected.iter().all(|(id, reason)| log.lines().any(|line| line.starts_with(&format!("[trigger] rule={id} ")) && line.contains(reason)))
    }).await, "{}", log(&fixture));
    assert_no_backup(&fixture, 0).await;
    assert!(fixture.host.calls().is_empty());
    assert!(fixture.submitted().is_empty());
    let list = ok(get_over_tcp(backend.addr, "/api/workflow/runs").await);
    let rows = list["runs"].as_array().unwrap();
    let origins: std::collections::BTreeSet<_> = rows.iter().map(|row| row["preparation"]["origin"]["triggerId"].as_str().unwrap()).collect();
    assert_eq!(origins, std::collections::BTreeSet::from(["map-undeclared-file", "map-wrong-manager"]));
    for row in rows {
        assert_eq!(row["kind"], "prepared");
        assert_eq!(row["preparation"]["mode"], "automatic");
        let id = row["id"].as_str().unwrap();
        let denied = post_json_over_tcp(backend.addr, &format!("/api/workflow/runs/{id}/launch-preview"), "{}").await;
        assert_eq!(denied.status, 409, "{}", denied.body);
    }
    assert_eq!(ok(get_over_tcp(backend.addr, "/api/chats/history").await)["total"], 0);
}

// P23: the same error name in the Chat domain is not a match for a Map failure.
#[tokio::test]
async fn map_refusal_is_not_matchable_as_a_chat_refusal() {
    let fixture = Fixture::new();
    let manager = configure(&fixture).await;
    write_backup(&fixture);
    let mut definition = with_backup("map-wrong-domain", &manager);
    definition["fallbacks"][0]["on"]["domain"] = json!("chat");
    fixture.definitions(json!([definition]));
    let backend = fixture.start_with_behavior(json!({"fail_agent_start":true})).await;
    let detail = terminal_run(&fixture, &backend, "map-wrong-domain", "map-launch-failed", "NotStarted").await;
    assert_eq!(detail["startupError"]["effects"]["agentStartOutcome"], "not_started");
    assert_no_backup(&fixture, 1).await;
    assert_eq!(host_count(&fixture, "agent_start"), 1);
    assert!(started(&fixture).is_empty());
    assert!(fixture.submitted().is_empty());
}
