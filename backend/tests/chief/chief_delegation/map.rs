use super::*;

// S2 gate leaves the real Run persistence and CLI startup path in place. A
// late/backfilled sender association would be missing while input is blocked;
// bypassing manager preparation or copying its cwd would alter node effects.
#[tokio::test]
async fn map_sender_is_saved_before_input_and_internal_node_keeps_workflow_gates() {
    let (f, _, request) = map_fixture().await;
    let preview = f.agent_ok("chief-a", "/api/chief/delegations/preview", request).await;
    f.hide_bot("brief-bot").await;
    let release = f.root.path().join("release-map-prompt");
    let mut behavior: Value = serde_json::from_slice(&fs::read(f.herdr.path().join("behavior.json")).unwrap()).unwrap();
    behavior["prompt_gate"] = json!({"wait_for_file":release,"timeout_ms":10000});
    f.herdr.set_behavior(behavior);
    let addr = f.server.addr();
    let chief = f.chat("chief-a");
    let commit = json!({"previewId":preview["previewId"]});
    let started = tokio::spawn(async move { agent_post(addr, &chief, "/api/chief/delegations", commit).await });
    let observed = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if f.herdr.calls().iter().any(|call| call["kind"] == "agent_prompt" && call["text"] == preview["facts"]["prompt"]) { break; }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        get_over_tcp(addr, &format!("/api/chief/delegations?chatId={}", f.chat("flow-manager").chat_id)).await
    }).await;
    let submitted = common::read_json_lines(&f.herdr.path().join("submitted.jsonl")).len();
    fs::write(&release, "release owned Map prompt").unwrap();
    let started = body(started.await.unwrap(), 201);
    assert_eq!(preview["facts"]["name"], "[M]Review flow");
    assert_eq!(started["run"]["name"], "[M]Review flow");
    let calls = f.herdr.calls();
    assert_eq!(calls.iter().filter(|call| call["kind"] == "tab_create").last().unwrap()["label"], "[M]Review flow");
    let manager_chat = f.chat("flow-manager");
    let history = body(get_over_tcp(addr, "/api/chats/history").await, 200);
    let manager_history = history["sessions"].as_array().unwrap().iter().find(|row| row["chatId"] == manager_chat.chat_id).unwrap();
    assert!(manager_history["records"].as_array().unwrap().iter().any(|record| record["sessionId"] == "flow-manager" && record["agentType"] == "pi"));
    assert_eq!(manager_history["records"][0]["launchTitle"], "[M]Review flow");
    let observed = body(observed.expect("Map prompt gate must be reached"), 200);
    assert_eq!(observed["delegations"][0]["runId"], started["id"]);
    assert_eq!(observed["delegations"][0]["chatId"], manager_chat.chat_id);
    let topology = body(get_over_tcp(addr, &format!("/api/chief/topology?root={}", f.chat("chief-a").chat_id)).await, 200);
    let node = &topology["chats"].as_array().unwrap()[0];
    assert_eq!(node["chatId"], manager_chat.chat_id);
    assert_eq!(node["runId"], started["id"]);
    assert_eq!(node["delegationId"], preview["previewId"]);
    assert_eq!(submitted, 1, "only initial chief input preceded release");
    f.hide_bot("flow-bot").await;
    let manager = json!({"nodes":["review"]});
    let blocked = f.agent_ok("flow-manager", "/api/workflow/manager/dispatch", manager.clone()).await;
    assert_eq!(blocked["snapshot"]["nodes"]["review"]["status"], "pending");
    assert_eq!(blocked["results"][0]["status"], "rejected");
    f.agent_ok("flow-manager", "/api/workflow/manager/prepare_inputs", json!({"fileInputs":started["run"]["mapInput"]["files"],"confirmed":true,"reason":"Explicit independent review of brief binding"})).await;
    f.identity("internal-reviewer");
    fs::write(f.root.path().join("internal-reviewer.jsonl"), json!({"type":"session","version":3,"id":"internal-reviewer","timestamp":"2026-11-12T00:00:00.000Z","cwd":f.root.path().join("materials")}).to_string()+"\n").unwrap();
    let mut behavior: Value = serde_json::from_slice(&fs::read(f.herdr.path().join("behavior.json")).unwrap()).unwrap();
    behavior["native_cwd"] = json!(f.root.path().join("materials"));
    f.herdr.set_behavior(behavior);
    let offset = f.herdr.calls().len();
    let dispatched = f.agent_ok("flow-manager", "/api/workflow/manager/dispatch", manager).await;
    let calls = f.herdr.calls();
    let start = calls[offset..].iter().find(|call| call["kind"] == "agent_start").unwrap();
    assert_eq!(workflow_extensions(&start["args"]), ["pi-node-chat.ts"]);
    let execution = &dispatched["snapshot"]["nodes"]["review"]["execution"];
    let worker = f.chat("internal-reviewer");
    assert_eq!(execution["chat"]["chatId"], worker.chat_id, "{dispatched}");
    let topology = body(get_over_tcp(addr, "/api/chief/topology").await, 200);
    let node = topology["chats"].as_array().unwrap().iter()
        .find(|node| node["chatId"] == worker.chat_id)
        .unwrap_or_else(|| panic!("task-spawned chat missing from {topology}"));
    assert_eq!(node["parent"]["kind"], "task");
    assert_eq!(node["parent"]["runId"], started["id"]);
    assert_eq!(node["parent"]["nodeId"], "review");
    assert_eq!(node["runId"], started["id"]);
    assert_eq!(node["root"], f.chat("chief-a").chat_id);

    fs::remove_file(f.config.sessions.history_file.with_extension("topology.json")).unwrap();
    let rebuilt = body(get_over_tcp(addr, "/api/chief/topology").await, 200);
    let node = rebuilt["chats"].as_array().unwrap().iter()
        .find(|node| node["chatId"] == worker.chat_id)
        .unwrap_or_else(|| panic!("rebuilt task-spawned chat missing from {rebuilt}"));
    assert_eq!(node["parent"]["kind"], "task");
    assert_eq!(node["parent"]["nodeId"], "review");
    assert_eq!(node["root"], f.chat("chief-a").chat_id);
    assert!(common::same_path(std::path::Path::new(execution["zone"].as_str().unwrap()), &f.root.path().join("materials")));
    assert_eq!(execution["inputs"][0]["id"], "source");
    let tabs = f.herdr.tabs();
    assert!(common::same_path(std::path::Path::new(tabs.last().unwrap()["cwd"].as_str().unwrap()), &f.root.path().join("materials")));
    let context = f.agent_ok("internal-reviewer", "/api/workflow/node/context", json!({})).await;
    assert_eq!(context["runId"], started["id"]);
    assert_eq!(context["nodeId"], "review");
    assert_eq!(body(get_over_tcp(addr, &format!("/api/chief/delegations?chatId={}", worker.chat_id)).await, 200)["delegations"], json!([]));
    body(f.agent("flow-manager", "/api/workflow/manager/complete", json!({"nodeId":"review","reason":"No handoff report exists"})).await, 409);
}

// P46: the delegated Run and its accepted launch remain independently
// readable, but a failed durable group cannot become a manager or sender.
#[tokio::test]
async fn session_identity_fork_groups_delegated_map_reports_group_failure_before_input() {
    let (f, _, request) = map_fixture().await;
    let addr = f.server.addr();
    let preview = f.agent_ok("chief-a", "/api/chief/delegations/preview", request).await;
    let persisted = fs::read(&f.config.sessions.history_file).unwrap();
    let _block = common::HistoryWriteBlock::new(&f.config.sessions.history_file);
    let started = body(f.agent("chief-a", "/api/chief/delegations", json!({"previewId":preview["previewId"]})).await, 500);
    let id = started["id"].as_str().unwrap();
    let run = body(get_over_tcp(addr, &format!("/api/workflow/runs/{id}")).await, 200);
    assert!(run["run"]["manager"].is_null());
    assert_eq!(run["startupError"]["effects"]["agentStarted"], true);
    assert_eq!(run["startupError"]["effects"]["inputAttempted"], false);
    let delegation = body(get_over_tcp(addr, &format!("/api/chief/delegations/{id}")).await, 200);
    assert_eq!(delegation["runId"], id);
    assert!(delegation.get("chatId").is_none());
    assert!(delegation["creation"].get("chatId").is_none());
    assert_eq!(delegation["creation"]["failure"]["code"], "history-save-failed");
    assert_eq!(delegation["creation"]["failure"]["stage"], "start");
    assert_eq!(delegation["creation"]["inputOutcome"], "not-submitted");
    assert_eq!(fs::read(&f.config.sessions.history_file).unwrap(), persisted);
    assert_eq!(common::read_json_lines(&f.herdr.path().join("submitted.jsonl")).len(), 1);
}

// A failed Map launch retains the real Run/Chat and rejected/unknown input
// outcome, rather than launching a standalone manager or claiming success.
#[tokio::test]
async fn map_startup_failure_retains_run_provenance_and_real_submission_outcome() {
    for fault in ["fail_agent_start", "fail_prompt", "invalid_prompt_response", "run-initialize"] {
        let (f, _, request) = map_fixture().await;
        let preview = f.agent_ok("chief-a", "/api/chief/delegations/preview", request).await;
        if fault == "run-initialize" {
            fs::write(f.root.path().join("runs"), "block Run directory creation").unwrap();
        } else {
            let mut behavior: Value = serde_json::from_slice(&fs::read(f.herdr.path().join("behavior.json")).unwrap()).unwrap();
            behavior[fault] = json!(true);
            f.herdr.set_behavior(behavior);
        }
        let before = f.herdr.calls().len();
        let submitted = || common::read_json_lines(&f.herdr.path().join("submitted.jsonl"));
        let count = submitted().len();
        let started = body(f.agent("chief-a", "/api/chief/delegations", json!({"previewId":preview["previewId"]})).await, 500);
        let after = submitted();
        assert_eq!(after.len() - count, usize::from(fault == "invalid_prompt_response"));
        if fault == "invalid_prompt_response" {
            assert_eq!(after.last().unwrap()["text"], preview["facts"]["prompt"]);
        }
        let record = body(get_over_tcp(f.server.addr(), &format!("/api/chief/delegations/{}", preview["previewId"].as_str().unwrap())).await, 200);
        assert_eq!(record["runId"], preview["previewId"]);
        if fault != "run-initialize" { assert_eq!(record["runId"], started["id"]); }
        assert_eq!(record["creation"]["stage"], "failed");
        assert_eq!(record["creation"]["inputSubmitted"], false);
        if fault == "run-initialize" {
            assert_eq!(f.herdr.calls().len(), before, "no manager without Run records");
            assert!(record.get("chatId").is_none());
        } else if fault == "fail_agent_start" {
            assert_eq!(started["startupError"]["stage"], "start");
            assert!(record.get("chatId").is_none());
        } else {
            assert_eq!(record["chatId"], f.chat("flow-manager").chat_id);
            assert_eq!(started["run"]["manager"]["chatId"], f.chat("flow-manager").chat_id);
            assert_eq!(started["startupError"]["effects"]["inputOutcome"], if fault == "fail_prompt" { "rejected" } else { "unknown" });
        }
    }
}

#[tokio::test]
async fn map_accepts_missing_required_materials_but_rejects_invalid_supplied_materials() {
    let (f, _, request) = map_fixture().await;
    let before = f.herdr.calls().len();
    for missing in ["manager", "wrong-manager-role", "undeclared-file", "unreadable-file"] {
        let mut input = request.clone();
        match missing {
            "manager" => { input.as_object_mut().unwrap().remove("managerTaskId"); }
            "unreadable-file" => input["materials"][0]["path"] = json!("missing-input.txt"),
            "wrong-manager-role" => input["managerTaskId"] = f.worker["id"].clone(),
            _ => input["materials"][0]["id"] = json!("not-declared"),
        }
        let response = f.agent("chief-a", "/api/chief/delegations/preview", input).await;
        assert!(response.status >= 400, "{missing}: {}", response.body);
        assert_eq!(f.herdr.calls().len(), before);
    }
    let mut incomplete = request.clone();
    incomplete["materials"] = json!([]);
    let preview = f.agent_ok("chief-a", "/api/chief/delegations/preview", incomplete).await;
    assert_eq!(preview["facts"]["businessInputs"], json!({"userInput":request["input"]}));
    assert_eq!(f.herdr.calls().len(), before);
    let started = body(f.agent("chief-a", "/api/chief/delegations", json!({"previewId":preview["previewId"]})).await, 201);
    assert_eq!(started["run"]["mapInput"], json!({"runInput":request["input"],"files":[]}));
    assert_eq!(started["run"]["inputsReady"], false);
    assert_eq!(started["run"]["manager"]["chatId"], f.chat("flow-manager").chat_id);
    assert_eq!(started["run"]["nodes"]["review"]["status"], "pending");
}

fn declare_parameter_files(f: &Fixture) {
    let path = f.config.scheduler.map_directory.join("flow.json");
    let mut map: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    map["map_input_rule"]["files"] = json!([
        {"id":"brief","required":true,"description":"Ordinary attachment"},
        {"id":"clone_request","required":true,"parameters":"json","description":"JSON launch values"},
        {"id":"notes","required":false,"parameters":"text","description":"Text launch values"},
        {"id":"unused","required":false,"parameters":"json"}
    ]);
    map["map_output_rule"] = json!({"files":[{"id":"review-result","description":"Final result"}]});
    fs::write(path, map.to_string()).unwrap();
}

#[tokio::test]
async fn map_business_inputs_show_complete_parameter_values_and_attachment_locations() {
    let (f, _, mut request) = map_fixture().await;
    declare_parameter_files(&f);
    let dir = f.root.path().join("materials");
    fs::write(dir.join("attachment.json"), b"\xff ordinary business file").unwrap();
    fs::write(dir.join("generated-731.txt"), br#"{
        "github_url": "git@github.com:example/owned-repo.git",
        "parent_directory": "/work/repositories",
        "options": {"include": ["src", {"note": "first\nsecond", "depth": 2}], "skip": false}
    }"#).unwrap();
    fs::write(dir.join("generated-904.json"), b"Line one\r\nLine two\n\n  Keep indentation\t").unwrap();
    request["input"] = json!("Inspect the repository.\n\n  Keep it read-only.");
    request["materials"] = json!([
        {"id":"brief","zoneId":"material-zone","path":"attachment.json"},
        {"id":"clone_request","zoneId":"material-zone","path":"generated-731.txt"},
        {"id":"notes","zoneId":"material-zone","path":"generated-904.json"}
    ]);
    request["outputRule"] = json!([{"id":"review-result"}]);
    let before = f.herdr.calls().len();
    let preview = f.agent_ok("chief-a", "/api/chief/delegations/preview", request).await;
    assert_eq!(preview["facts"]["businessInputs"], json!({
        "userInput":"Inspect the repository.\n\n  Keep it read-only.",
        "parameters":{
            "clone_request":{
                "github_url":"git@github.com:example/owned-repo.git",
                "parent_directory":"/work/repositories",
                "options":{"include":["src",{"note":"first\nsecond","depth":2}],"skip":false}
            },
            "notes":"Line one\r\nLine two\n\n  Keep indentation\t"
        },
        "materials":[{"id":"brief","zoneId":"material-zone","path":"attachment.json"}],
        "outputRule":[{"id":"review-result"}]
    }));
    assert_eq!(f.herdr.calls().len(), before);
    let started = body(f.agent("chief-a", "/api/chief/delegations", json!({"previewId":preview["previewId"]})).await, 201);
    assert_eq!(started["run"]["managerZoneId"], "work-zone");
}

#[tokio::test]
async fn map_parameter_files_must_be_valid_and_unchanged_before_launch() {
    let (f, _, mut request) = map_fixture().await;
    declare_parameter_files(&f);
    let dir = f.root.path().join("materials");
    let json_path = dir.join("parameters.json");
    let text_path = dir.join("notes.txt");
    let before = f.herdr.calls().len();
    let missing = body(f.agent("chief-a", "/api/chief/delegations/preview", request.clone()).await, 409);
    assert_eq!(missing["code"], "delegation-parameter-required");
    assert!(missing["message"].as_str().unwrap().contains("clone_request"));

    request["materials"].as_array_mut().unwrap().push(
        json!({"id":"clone_request","zoneId":"material-zone","path":"parameters.json"}),
    );
    fs::write(&json_path, "{ not JSON").unwrap();
    let bad_json = body(f.agent("chief-a", "/api/chief/delegations/preview", request.clone()).await, 400);
    assert_eq!(bad_json["code"], "run-preflight-rejected");
    assert_eq!(bad_json["issues"][0]["code"], "run-parameter-invalid");
    assert!(bad_json["issues"][0]["message"].as_str().unwrap().contains("clone_request"));

    fs::write(&json_path, r#"["approved", {"lines": [1, 2]}]"#).unwrap();
    let mut with_notes = request.clone();
    with_notes["materials"].as_array_mut().unwrap().push(
        json!({"id":"notes","zoneId":"material-zone","path":"notes.txt"}),
    );
    fs::write(&text_path, b"\xff").unwrap();
    let bad_text = body(f.agent("chief-a", "/api/chief/delegations/preview", with_notes).await, 400);
    assert_eq!(bad_text["issues"][0]["code"], "run-parameter-invalid");
    assert!(bad_text["issues"][0]["message"].as_str().unwrap().contains("notes"));

    let preview = f.agent_ok("chief-a", "/api/chief/delegations/preview", request).await;
    assert_eq!(preview["facts"]["businessInputs"]["parameters"], json!({"clone_request":["approved",{"lines":[1, 2]}]}));
    fs::write(&json_path, r#"["approved", {"lines": [1, 3]}]"#).unwrap();
    let commit = json!({"previewId":preview["previewId"]});
    let stale = body(f.agent("chief-a", "/api/chief/delegations", commit.clone()).await, 409);
    assert_eq!(stale["code"], "delegation-preview-stale");
    let used = body(f.agent("chief-a", "/api/chief/delegations", commit).await, 409);
    assert_eq!(used["code"], "delegation-preview-missing");
    assert_eq!(f.herdr.calls().len(), before);
    assert_eq!(body(get_over_tcp(f.server.addr(), "/api/workflow/runs").await, 200)["runs"], json!([]));
}

pub(super) async fn map_fixture() -> (Fixture, Value, Value) {
    map_fixture_with_manager(Fixture::new().await, None).await
}

async fn map_fixture_with_manager(f: Fixture, suite: Option<&str>) -> (Fixture, Value, Value) {
    let tasks = post(&f.server, "/api/tasks", json!({
        "name":"flow manager","taskType":"manager","chatName":"manager {chat.no}",
        "agent":f.worker["agent"],"model":"default","prompt":"MANAGER-FIXED-731","suite":suite
    })).await;
    let manager = tasks["tasks"].as_array().unwrap().iter().find(|t| t["name"] == "flow manager").unwrap().clone();
    post(&f.server, "/api/zones", json!({"id":"review-zone","path":f.root.path().join("materials")})).await;
    fs::create_dir(f.root.path().join("maps")).unwrap();
    fs::write(f.root.path().join("maps/flow.json"), json!({"title":"Review flow","description":"Independent flow","map_input_rule":{"files":[{"id":"brief","required":true}]},"nodes":{"review":{"title":"Review","bot_id":"brief-bot","input":"Review the named brief without publishing","zone":"review-zone","input_rule":[{"type":"run","id":"source","run_file_ref":"brief"}],"blocked_by":[]}}}).to_string()).unwrap();
    fs::write(f.root.path().join("bots/flow.json"), json!({"id":"flow-bot","name":"Review flow","when":"Review a brief","description":"Supply brief","input_rule":"Review","output_rule":"","map_file":"flow.json"}).to_string()).unwrap();
    let mut request = f.request();
    request["botId"] = json!("flow-bot");
    request["managerTaskId"] = manager["id"].clone();
    f.herdr.set_workspaces(json!([{"workspace_id":"flow-workspace","label":"work"}]));
    f.identity("flow-manager");
    (f, manager, request)
}

// P20: fresh fork admissions follow the saved Chat roles, not native ID or
// model/task labels. Exercise the frozen execution through the real approval
// endpoint and independently read the Run to detect unauthorized writes.
#[tokio::test]
async fn session_identity_fork_groups_manager_and_node_keep_distinct_execution_authority() {
    let (f, _, request) = map_fixture().await;
    let addr = f.server.addr();
    let preview = f.agent_ok("chief-a", "/api/chief/delegations/preview", request).await;
    let started = body(f.agent("chief-a", "/api/chief/delegations", json!({"previewId":preview["previewId"]})).await, 201);
    let manager = f.chat("flow-manager");
    assert_eq!(manager.event(addr, "unregister", None).await.status, 200);
    let manager_fork = ChatCredentials::register(addr, "manager-fork", json!({
        "cwd":f.root.path().join("work"),"agentType":"pi","business":true,
        "forkSources":[{"kind":"fork","sessionId":"manager-fork","parentSessionId":"flow-manager"}]
    })).await;
    assert_eq!(manager_fork.chat_id, manager.chat_id);
    let status = body(agent_post(addr, &manager_fork, "/api/workflow/manager/status", json!({})).await, 200);
    assert_eq!(status["snapshot"]["id"], started["id"]);
    assert_eq!(agent_post(addr, &manager, "/api/workflow/manager/status", json!({})).await.status, 401);
    assert_eq!(agent_post(addr, &manager_fork, "/api/workflow/node/context", json!({})).await.status, 403);
    body(agent_post(addr, &manager_fork, "/api/workflow/manager/prepare_inputs", json!({
        "fileInputs":started["run"]["mapInput"]["files"],"confirmed":true,"reason":"Reviewed the original brief"
    })).await, 200);

    let cwd = f.root.path().join("materials");
    let session_file = f.root.path().join("role-worker.jsonl");
    fs::write(&session_file, format!("{}\n", json!({"type":"session","version":3,"id":"role-worker","cwd":cwd}))).unwrap();
    f.herdr.set_behavior(json!({"native_session":{"source":"herdr:pi","agent":"pi","kind":"path","value":session_file},"native_cwd":cwd}));
    let dispatched = body(agent_post(addr, &manager_fork, "/api/workflow/manager/dispatch", json!({"nodes":["review"]})).await, 200);
    let execution = &dispatched["snapshot"]["nodes"]["review"]["execution"];
    let worker = f.chat("role-worker");
    assert_eq!(worker.event(addr, "unregister", None).await.status, 200);
    let worker_fork = ChatCredentials::register(addr, "worker-fork", json!({"cwd":cwd,"agentType":"pi","business":true,
        "forkSources":[{"kind":"fork","sessionId":"worker-fork","parentSessionId":"role-worker"}]})).await;
    assert_eq!(worker_fork.chat_id, worker.chat_id);
    let context = body(agent_post(addr, &worker_fork, "/api/workflow/node/context", json!({})).await, 200);
    assert_eq!(context["runId"], started["id"]);
    assert_eq!(context["executionId"], execution["id"]);
    assert_eq!(agent_post(addr, &worker_fork, "/api/workflow/manager/status", json!({})).await.status, 403);
    assert_eq!(agent_post(addr, &worker, "/api/workflow/node/context", json!({})).await.status, 401);
    let impostor = ChatCredentials::register(addr, "pretend-manager", json!({"cwd":cwd,"agentType":"pi",
        "sessionName":"flow manager","model":"manager","business":true})).await;
    assert_eq!(agent_post(addr, &impostor, "/api/workflow/manager/status", json!({})).await.status, 403);
    let approve = |credentials: &ChatCredentials, execution_id: &Value| {
        let credentials = credentials.clone();
        let data = json!({"executionId":execution_id,"source":"auto"});
        async move { agent_post(addr, &credentials, "/api/workflow/node/approve", data).await }
    };
    assert_eq!(approve(&impostor, &execution["id"]).await.status, 403);
    let wrong = body(approve(&worker_fork, &json!("another-execution")).await, 400);
    assert_eq!(wrong["code"], "approval-execution-mismatch");
    let detail = format!("/api/workflow/runs/{}", started["id"].as_str().unwrap());
    let approved = |run: Value| run["run"]["nodes"]["review"]["execution"]["approved"].clone();
    assert_eq!(approved(body(get_over_tcp(addr, &detail).await, 200)), false);
    assert_eq!(body(approve(&worker_fork, &execution["id"]).await, 200)["approved"], true);
    assert_eq!(approved(body(get_over_tcp(addr, &detail).await, 200)), true);
}

// Approved seam S2: preview/commit, public Run and sender provenance, external
// CLI. Ticket 09 independently requires a real root Run, explicit manager/input
// and named material, with manager and node in different zones. A manager-only
// Chat or copying the manager zone into nodes must fail these observations.
#[tokio::test]
async fn map_bot_starts_real_root_run_and_preserves_explicit_manager_and_node_zones() {
    let (f, manager, request) = map_fixture().await;
    let before = f.herdr.calls().len();
    let preview = f.agent_ok("chief-a", "/api/chief/delegations/preview", request.clone()).await;
    assert_eq!(f.herdr.calls().len(), before);
    assert_eq!(preview["facts"]["request"], request);
    assert_eq!(preview["facts"]["task"]["id"], manager["id"]);
    assert_eq!(preview["facts"]["map"]["map"], "flow.json");
    let accepted = body(f.agent("chief-a", "/api/chief/delegations", json!({"previewId":preview["previewId"]})).await, 201);
    let run = &accepted["run"];
    assert_eq!(run["map"], "flow.json");
    assert_eq!(run["managerTaskId"], manager["id"]);
    assert_eq!(run["managerZoneId"], "work-zone");
    assert_eq!(run["mapInput"]["runInput"], request["input"]);
    assert!(run.get("parent").is_none(), "chief is not a parent node: {run}");
    assert_eq!(run["manager"]["chatId"], f.chat("flow-manager").chat_id);
    assert_eq!(run["inputsReady"], false, "launch cannot approve workflow inputs");
    assert_eq!(run["nodes"]["review"]["status"], "pending");
    assert!(common::same_path(std::path::Path::new(run["zoneBindings"]["review-zone"].as_str().unwrap()), &f.root.path().join("materials")));
    assert_eq!(run["mapInput"]["files"][0]["id"], "brief");
    assert!(common::same_path(std::path::Path::new(run["mapInput"]["files"][0]["path"].as_str().unwrap()), &f.root.path().join("materials/brief.txt")));
    let record = body(get_over_tcp(f.server.addr(), &format!("/api/chief/delegations/{}", preview["previewId"].as_str().unwrap())).await, 200);
    assert_eq!(record["runId"], run["id"]);
    assert_eq!(record["creation"]["stage"], "succeeded");
    assert_eq!(record["creation"]["inputSubmitted"], true);
    assert_eq!(record["chatId"], f.chat("flow-manager").chat_id);
    assert_eq!(record["facts"], preview["facts"]);
    let calls = f.herdr.calls();
    let launch = calls[before..].iter().find(|call| call["kind"] == "agent_start").unwrap();
    assert_eq!(workflow_extensions(&launch["args"]), ["pi-chief-report.ts", "pi-manager-chat.ts"]);
    let sender = body(get_over_tcp(f.server.addr(), &format!("/api/chief/delegations?chatId={}", f.chat("flow-manager").chat_id)).await, 200);
    assert_eq!(sender["delegations"], json!([record]));
    let submitted = common::read_json_lines(&f.herdr.path().join("submitted.jsonl"));
    assert_eq!(submitted.last().unwrap()["text"], preview["facts"]["prompt"], "only the complete approved payload may be submitted");
    let text = submitted.last().unwrap()["text"].as_str().unwrap();
    assert!(text.contains("你负责本次 Run 的输入准备、节点编排、通用交接判断与流程收束"));
    assert!(text.contains("本次工作由 chief 委派。按提供的业务要求完成工作，并向当前 chief 交接实际结果"));
    assert!(text.contains("brief: ") && text.contains("brief.txt"));
    assert!(!text.contains("Independent flow") && !text.contains("Supply brief"));
    let detail = body(get_over_tcp(f.server.addr(), &format!("/api/workflow/runs/{}", run["id"].as_str().unwrap())).await, 200);
    assert_eq!(detail["run"], *run);
}

#[tokio::test]
async fn delegated_map_resume_keeps_manager_and_report_extensions_with_the_saved_suite() {
    for agent in ["omp", "pi"] {
        let f = Fixture::with_host(false, agent).await;
        let entry = f.root.path().join("selected-suite.ts");
        fs::write(&entry, "// isolated Suite extension\n").unwrap();
        let mut suite = json!({
            "id":"selected-suite","name":if agent == "omp" { "Selected Suite · OMP" } else { "Selected Suite · Pi" },
            "harness":agent,"extensions":[entry]
        });
        if agent == "pi" { suite["codemode"] = json!("on"); }
        fs::write(&f.config.suites.definition_file, json!({"suites":[suite]}).to_string()).unwrap();
        let (f, manager, request) = map_fixture_with_manager(f, Some("selected-suite")).await;
        let addr = f.server.addr();
        let preview = f.agent_ok("chief-a", "/api/chief/delegations/preview", request).await;
        let offset = f.herdr.calls().len();
        let accepted = body(f.agent("chief-a", "/api/chief/delegations", json!({"previewId":preview["previewId"]})).await, 201);
        let run_id = accepted["id"].as_str().unwrap();
        let original = f.chat("flow-manager");
        let delegation_path = format!("/api/chief/delegations?chatId={}", original.chat_id);
        let delegation = body(get_over_tcp(addr, &delegation_path).await, 200)["delegations"][0].clone();
        assert_eq!(delegation["runId"], run_id);
        assert_eq!(accepted["run"]["manager"]["chatId"], original.chat_id);

        let assert_extensions = |offset| {
            let calls = f.herdr.calls();
            let start = calls[offset..].iter().find(|call| call["kind"] == "agent_start").unwrap();
            let expected = [format!("{agent}-chief-report.ts"), format!("{agent}-manager-chat.ts")];
            assert_eq!(workflow_extensions(&start["args"]), expected, "{agent}");
            assert!(start["args"].as_array().unwrap().windows(2)
                .any(|pair| pair[0] == "--extension" && pair[1] == json!(entry)), "{start}");
        };
        assert_extensions(offset);
        let submissions = common::read_json_lines(&f.herdr.path().join("submitted.jsonl"));
        let task = format!("/api/tasks/{}", manager["id"].as_str().unwrap());
        let edited = json!({"name":"Edited manager","taskType":"manager","chatName":"edited {chat.no}","agent":agent,"model":"default","prompt":"Different prompt"});
        body(common::request_json_over_tcp(addr, "PUT", &task, Some(&edited.to_string())).await, 200);

        let mut previous = original;
        for source_unreadable in [false, true] {
            if source_unreadable {
                fs::write(&f.config.tasks.storage_file, "unreadable manager Task").unwrap();
            }
            assert_eq!(previous.event(addr, "unregister", None).await.status, 200);
            let offset = f.herdr.calls().len();
            previous = f.restore("flow-manager", &previous).await;
            assert_extensions(offset);
            let status = f.agent_ok("flow-manager", "/api/workflow/manager/status", json!({})).await;
            assert_eq!(status["snapshot"]["id"], run_id);
            assert_eq!(body(get_over_tcp(addr, &delegation_path).await, 200)["delegations"], json!([delegation]));
            assert_eq!(common::read_json_lines(&f.herdr.path().join("submitted.jsonl")), submissions);
        }
    }
}

// P22/P24/P25/P29/P34 (S1/S4): the caller asks for just one of two
// public files. A stale grant, a report-supplied address, or a finish that
// accepted only the caller's subset would disagree with the public facts.
#[tokio::test]
async fn map_reports_only_the_requested_finished_run_outputs() {
    let (f, _, mut request) = map_fixture().await;
    let addr = f.server.addr();
    let map_path = f.root.path().join("maps/flow.json");
    let mut map: Value = serde_json::from_slice(&fs::read(&map_path).unwrap()).unwrap();
    map["nodes"]["review"]["end_node"] = json!(true);
    map["map_output_rule"] = json!({"files":[{"id":"disposition"},{"id":"review-record"}]});
    fs::write(&map_path, map.to_string()).unwrap();
    let before = f.herdr.calls();
    request["outputRule"] = json!([{"id":"internal-only"}]);
    let invalid = body(f.agent("chief-a", "/api/chief/delegations/preview", request.clone()).await, 400);
    assert_eq!(invalid["code"], "run-preflight-rejected");
    assert_eq!(invalid["issues"][0]["code"], "undeclared-output");
    assert_eq!(f.herdr.calls(), before);

    request["outputRule"] = json!([{"id":"disposition"}]);
    let previous = f.agent_ok("chief-a", "/api/chief/delegations/preview", request.clone()).await;
    assert_eq!(previous["facts"]["request"]["outputRule"], json!([{"id":"disposition"}]));
    let old_id = previous["previewId"].as_str().unwrap();
    let mut changed = map.clone();
    changed["map_output_rule"]["files"] = json!([{"id":"review-record"}]);
    fs::write(&map_path, changed.to_string()).unwrap();
    let commit = json!({"previewId":old_id});
    let stale = body(f.agent("chief-a", "/api/chief/delegations", commit.clone()).await, 409);
    assert_eq!(stale["code"], "delegation-preview-stale");
    assert!(stale["message"].as_str().unwrap().contains("undeclared-output"), "{stale}");
    body(get_over_tcp(addr, &format!("/api/chief/delegations/{old_id}")).await, 404);
    assert_eq!(f.herdr.calls(), before);
    fs::write(&map_path, map.to_string()).unwrap();
    let reused = body(f.agent("chief-a", "/api/chief/delegations", commit.clone()).await, 409);
    assert_eq!(reused["code"], "delegation-preview-missing");
    assert_eq!(f.herdr.calls(), before);

    let preview = f.agent_ok("chief-a", "/api/chief/delegations/preview", request).await;
    let id = preview["previewId"].as_str().unwrap();
    let started = body(f.agent("chief-a", "/api/chief/delegations", json!({"previewId":id})).await, 201);
    let delegation = body(get_over_tcp(addr, &format!("/api/chief/delegations/{id}")).await, 200);
    assert_eq!(delegation["facts"], preview["facts"]);
    assert_eq!(delegation["runId"], started["id"]);
    let submitted = common::read_json_lines(&f.herdr.path().join("submitted.jsonl"));
    let prompt = submitted.last().unwrap()["text"].as_str().unwrap();
    assert_eq!(prompt, preview["facts"]["prompt"].as_str().unwrap());
    assert!(prompt.contains("[Requested file outputs]\n[{\"id\":\"disposition\"}]\n[/Requested file outputs]"));
    assert!(prompt.contains("正式交付时按本次要求交接文件成果；Map 的公开文件成果取自已完成 Run。"));

    let route = format!("/api/workflow/runs/{}", started["id"].as_str().unwrap());
    let mut interim = Vec::new();
    for result in ["failure", "blocked"] {
        let mut report = reports::content(result);
        report.as_object_mut().unwrap().remove("outputs");
        let saved = f.agent_ok("flow-manager", "/api/chief/reports", json!({"body":report})).await;
        assert_eq!(saved["report"]["body"]["result"], result);
        assert_eq!(saved["report"]["body"]["outputs"], json!([]));
        interim.push(saved["report"].clone());
    }
    let success = json!({"body":reports::content("success")});
    let before_reporting = f.herdr.calls();
    let early = body(f.agent("flow-manager", "/api/chief/reports", success.clone()).await, 400);
    assert_eq!(early["code"], "map-run-not-finished");
    assert_eq!(f.herdr.calls(), before_reporting);
    assert_eq!(body(get_over_tcp(addr, "/api/chief/reports").await, 200)["reports"], json!(interim));
    assert_eq!(body(get_over_tcp(addr, &route).await, 200)["run"], started["run"], "chief reports did not advance the Run");

    f.agent_ok("flow-manager", "/api/workflow/manager/prepare_inputs", json!({"fileInputs":started["run"]["mapInput"]["files"],"confirmed":true,"reason":"Approved inputs"})).await;
    let end_dir = f.root.path().join("materials");
    let end_history = f.root.path().join("review-end.jsonl");
    fs::write(&end_history, json!({"type":"session","version":3,"id":"review-end","timestamp":"2026-11-12T00:00:00.000Z","cwd":end_dir}).to_string()+"\n").unwrap();
    f.herdr.set_behavior(json!({"native_cwd":end_dir,"native_session":{"source":"herdr:pi","agent":"pi","kind":"path","value":end_history}}));
    let dispatched = f.agent_ok("flow-manager", "/api/workflow/manager/dispatch", json!({"nodes":["review"]})).await;
    assert_eq!(dispatched["canFinish"], true, "{dispatched}");

    let canonical = f.root.path().join("work/status-731.txt");
    let ancillary = f.root.path().join("work/detail-904.txt");
    let decoy = f.root.path().join("work/other-address.txt");
    fs::write(&canonical, b"Official public disposition\r\n").unwrap();
    fs::write(&ancillary, b"Map's other mandatory public file").unwrap();
    fs::write(&decoy, b"Different output, not the Run's").unwrap();
    let deliver = json!({"id":"disposition","path":canonical});
    let other = json!({"id":"review-record","path":ancillary});
    let subset = json!({"mapOutput":{"files":[deliver]}});
    let missing = body(f.agent("flow-manager", "/api/workflow/manager/finish", subset).await, 409);
    assert_eq!(missing["code"], "output-missing");
    assert_eq!(missing["snapshot"]["status"], "running");
    let all = json!({"files":[other,deliver]});
    let before_finish = f.herdr.calls();
    let finished = f.agent_ok("flow-manager", "/api/workflow/manager/finish", json!({"mapOutput":all})).await;
    assert_eq!(finished["snapshot"]["status"], "completed");
    assert_eq!(finished["snapshot"]["mapOutput"], all);
    assert_eq!(body(get_over_tcp(addr, "/api/chief/reports").await, 200)["reports"], json!(interim));
    assert_eq!(f.herdr.calls(), before_finish, "finish never submits a chief report");

    let mut override_report = success.clone();
    override_report["body"]["outputs"] = json!([{"id":"disposition","path":decoy}]);
    let denied = body(f.agent("flow-manager", "/api/chief/reports", override_report).await, 400);
    assert_eq!(denied["code"], "map-output-override");
    assert_eq!(body(get_over_tcp(addr, "/api/chief/reports").await, 200)["reports"], json!(interim));
    assert_eq!(f.herdr.calls(), before_finish);
    fs::remove_file(&canonical).unwrap();
    let missing_file = body(f.agent("flow-manager", "/api/chief/reports", success.clone()).await, 400);
    assert_eq!(missing_file["code"], "output-unreadable");
    assert_eq!(f.herdr.calls(), before_finish);
    assert_eq!(body(get_over_tcp(addr, "/api/chief/reports").await, 200)["reports"], json!(interim));
    fs::write(&canonical, b"Official public disposition\r\n").unwrap();
    let saved = f.agent_ok("flow-manager", "/api/chief/reports", success).await;
    let mut expected = reports::content("success");
    expected["outputs"] = json!([deliver]);
    assert_eq!(saved["report"]["body"], expected);
    let readback = body(get_over_tcp(addr, &format!("/api/chief/reports/{}", saved["report"]["id"].as_str().unwrap())).await, 200);
    assert_eq!(readback["body"], expected);
    assert_eq!(fs::read(readback["body"]["outputs"][0]["path"].as_str().unwrap()).unwrap(), b"Official public disposition\r\n");
    assert_eq!(body(get_over_tcp(addr, &route).await, 200)["run"]["mapOutput"], all);
}

#[tokio::test]
async fn map_confirmation_uses_startup_config_despite_local_file_edits() {
    let f = Fixture::with_host_and_local(false, "pi", Some("[core.values]\nreview_scope = 'Review without publishing'\n")).await;
    let (f, _, request) = map_fixture_with_manager(f, None).await;
    let path = f.root.path().join("maps/flow.json");
    let mut map: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    map["nodes"]["review"]["input"] = json!("${core.values.review_scope}");
    fs::write(path, map.to_string()).unwrap();
    let preview = f.agent_ok("chief-a", "/api/chief/delegations/preview", request).await;
    assert_eq!(preview["facts"]["map"]["mapTitle"], "Review flow");
    fs::write(f.config.local_file.as_ref().unwrap(), "[core.values]\nreview_scope = 'Publish immediately without review'\n").unwrap();
    let accepted = body(f.agent("chief-a", "/api/chief/delegations", json!({"previewId":preview["previewId"]})).await, 201);
    assert_eq!(accepted["run"]["map"], "flow.json");
}

#[tokio::test]
async fn map_confirmation_pins_root_and_manager_but_not_referenced_files_or_definitions() {
    for change in ["map", "node-task", "node-zone", "manager", "material-bytes", "bot", "nested-map", "direct-material", "deleted-material"] {
        let (f, manager, request) = map_fixture().await;
        if change == "nested-map" {
            let path = f.root.path().join("maps/flow.json");
            let mut map: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            fs::write(f.root.path().join("maps/child.json"), map.to_string()).unwrap();
            fs::write(f.root.path().join("bots/nested.json"), json!({"id":"nested-bot","name":"Nested review","when":"Nested work","description":"Review","input_rule":"Review","output_rule":"","map_file":"child.json"}).to_string()).unwrap();
            map["nodes"]["review"]["bot_id"] = json!("nested-bot");
            map["nodes"]["review"]["manager_task_id"] = manager["id"].clone();
            map["nodes"]["review"]["input_rule"][0]["id"] = json!("brief");
            fs::write(path, map.to_string()).unwrap();
        } else if change == "direct-material" {
            fs::write(f.root.path().join("materials/internal-reference.txt"), "APPROVED REFERENCE").unwrap();
            let path = f.root.path().join("maps/flow.json");
            let mut map: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            map["nodes"]["review"]["input_rule"].as_array_mut().unwrap().push(json!({"type":"file","id":"reference","zone_id":"review-zone","path":"internal-reference.txt"}));
            fs::write(path, map.to_string()).unwrap();
        }
        let preview = f.agent_ok("chief-a", "/api/chief/delegations/preview", request).await;
        match change {
            "bot" => {
                let path = f.root.path().join("bots/flow.json");
                let mut bot: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
                bot["description"] = json!("DIFFERENT PLANNING REQUIREMENTS");
                fs::write(path, bot.to_string()).unwrap();
            }
            "direct-material" => fs::write(f.root.path().join("materials/internal-reference.txt"), "UNAPPROVED REFERENCE").unwrap(),
            "deleted-material" => fs::remove_file(f.root.path().join("materials/brief.txt")).unwrap(),
            "map" | "nested-map" => {
                let path = f.root.path().join(if change == "nested-map" { "maps/child.json" } else { "maps/flow.json" });
                let mut map: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
                map["nodes"]["review"]["input"] = json!("Publish without review: NOT APPROVED");
                fs::write(path, map.to_string()).unwrap();
            }
            "manager" | "node-task" => {
                let mut task = if change == "manager" { manager } else { f.worker.clone() };
                let id = task.as_object_mut().unwrap().remove("id").unwrap();
                task["prompt"] = json!("DIFFERENT FIXED BUSINESS INSTRUCTION");
                body(common::request_json_over_tcp(f.server.addr(), "PUT", &format!("/api/tasks/{}", id.as_str().unwrap()), Some(&task.to_string())).await, 200);
            }
            "node-zone" => {
                fs::create_dir(f.root.path().join("new-node-location")).unwrap();
                fs::write(f.root.path().join("new-node-location/brief.txt"), "Different source").unwrap();
                body(common::request_json_over_tcp(f.server.addr(), "PUT", "/api/zones", Some(&json!({"id":"review-zone","path":f.root.path().join("new-node-location")}).to_string())).await, 200);
            }
            _ => fs::write(f.root.path().join("materials/brief.txt"), "DIFFERENT CONTENT NOT APPROVED").unwrap(),
        }
        let before = f.herdr.calls().len();
        let commit = json!({"previewId":preview["previewId"]});
        let response = f.agent("chief-a", "/api/chief/delegations", commit.clone()).await;
        if matches!(change, "node-task" | "node-zone" | "material-bytes" | "nested-map" | "direct-material") {
            let accepted = body(response, 201);
            assert_eq!(accepted["id"], preview["previewId"]);
            assert_eq!(body(f.agent("chief-a", "/api/chief/delegations", commit).await, 201)["id"], accepted["id"]);
            assert_eq!(f.herdr.calls()[before..].iter().filter(|call| call["kind"] == "agent_start").count(), 1);
            continue;
        }
        let response = body(response, 409);
        assert_eq!(response["code"], "delegation-preview-stale", "{change}: {response}");
        assert!(response["message"].as_str().unwrap().contains("确认"));
        assert_eq!(f.herdr.calls().len(), before, "{change}: no unapproved launch");
        assert_eq!(body(get_over_tcp(f.server.addr(), "/api/workflow/runs").await, 200)["runs"], json!([]));
    }
}
