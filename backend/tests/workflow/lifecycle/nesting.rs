//! Approved S2: public HTTP, persisted facts and controlled external host.
use super::*;

async fn manager(s: &Scenario, name: &str, host: &str) -> String {
    let response = post_json_over_tcp(s.server.addr(), "/api/tasks", &json!({"name":name,"taskType":"manager","agent":host,"chatName":"{chat.no}","model":"gpt-6.1-sol","thinking":"high","prompt":format!("FIXED-{name}")}).to_string()).await;
    assert_eq!(response.status, 200, "{}", response.body);
    let value: Value = serde_json::from_str(&response.body).unwrap();
    value["tasks"].as_array().unwrap().iter().find(|task| task["name"] == name).unwrap()["id"].as_str().unwrap().to_owned()
}
fn native(s: &Scenario, host: &str, session: &str, zone: &str) {
    s.herdr.set_behavior(json!({"native_session":{"source":format!("herdr:{host}"),"agent":host,"kind":"id","value":session},"native_cwd":s.data.path().join(zone)}));
}
async fn detail(s: &Scenario, id: &str) -> Value {
    let response = get_over_tcp(s.server.addr(), &format!("/api/workflow/runs/{id}")).await;
    assert_eq!(response.status, 200, "{}", response.body);
    serde_json::from_str(&response.body).unwrap()
}
fn nested(s: &Scenario, task: &str, input: &str) {
    fs::write(s.config.scheduler.bot_directory.join("nested.json"), json!({"id":"nested","name":"Nested","when":"","description":"","input_rule":"","output_rule":"","map_file":"inner.json"}).to_string()).unwrap();
    fs::write(s.config.scheduler.map_directory.join("inner.json"), json!({"title":"Inner","description":"","nodes":{"A":{"title":"Internal A","bot_id":"worker","input":"INNER-WORK","zone":"manager","blocked_by":[]}}}).to_string()).unwrap();
    fs::write(s.config.scheduler.map_directory.join("work.json"), json!({"title":"Outer","description":"","nodes":{"A":{"title":"Call","bot_id":"nested","manager_task_id":task,"input":input,"zone":"node","blocked_by":[]},"B":{"title":"Call again","bot_id":"nested","manager_task_id":task,"input":input,"zone":"node","blocked_by":[]}}}).to_string()).unwrap();
}

async fn role_request(s: &Scenario, identity: &str, route: &str, body: Value, status: u16) -> Value {
    let response = s.agent(identity, route, body).await;
    assert_eq!(response.status, status, "{route}: {}", response.body);
    serde_json::from_str(&response.body).unwrap()
}

async fn ui_request(s: &Scenario, route: &str, body: Value, status: u16) -> Value {
    let response = post_json_over_tcp(s.server.addr(), route, &body.to_string()).await;
    assert_eq!(response.status, status, "{route}: {}", response.body);
    serde_json::from_str(&response.body).unwrap()
}

async fn edit_titles_and_rename_run(s: &Scenario, map: &str, node: &str, run_id: &str) {
    let endpoint = format!("/api/scheduler/maps/{map}");
    let title_route = format!("{endpoint}/title");
    let draft = get_over_tcp(s.server.addr(), &title_route).await;
    assert_eq!(draft.status, 200, "{}", draft.body);
    let draft: Value = serde_json::from_str(&draft.body).unwrap();
    let saved = ui_request(s, &title_route, json!({
        "title":"Edited Map", "revision":draft["revision"]
    }), 200).await;
    assert_eq!(saved["title"], "Edited Map");

    let draft = ui_request(s, &format!("{endpoint}/nodes/edit"), json!({"id":node}), 200).await;
    let mut content = draft["content"].clone();
    content["title"] = json!("Edited Node");
    let saved = ui_request(s, &format!("{endpoint}/nodes/save"), json!({
        "id":node, "content":content.to_string(), "revision":draft["revision"], "create":false
    }), 200).await;
    assert_eq!(saved["nodes"][node]["title"], "Edited Node");

    let renamed = common::request_json_over_tcp(
        s.server.addr(), "PATCH", &format!("/api/workflow/runs/{run_id}"),
        Some(r#"{"name":"Renamed Run"}"#),
    ).await;
    assert_eq!(renamed.status, 200, "{}", renamed.body);
    assert_eq!(serde_json::from_str::<Value>(&renamed.body).unwrap()["run"]["name"], "Renamed Run");
}

async fn dispatch_for_naming(s: &Scenario, manager_session: &str, node: &str, chat_session: &str) -> Value {
    native(s, "omp", chat_session, "");
    let result = s.dispatch(manager_session, &[node]).await;
    assert_eq!(result["results"][0]["status"], "running", "{result}");
    result["snapshot"]["nodes"][node]["execution"].clone()
}

// A launch that derives names from live definitions or the editable Run name
// would leak those edits into Chats created after the owning Run started.
#[tokio::test]
async fn nested_chat_names_use_titles_frozen_at_each_run_creation() {
    let s = Scenario::new().await;
    for (bot, map) in [("build", "build.json"), ("release", "release.json")] {
        fs::write(s.config.scheduler.bot_directory.join(format!("{bot}.json")), json!({
            "id":bot, "name":bot, "when":"", "description":"","input_rule":"","output_rule":"", "map_file":map
        }).to_string()).unwrap();
    }
    let maps = &s.config.scheduler.map_directory;
    fs::write(maps.join("work.json"), json!({"title":"Design", "description":"", "nodes":{
        "inspect":{"title":"Inspect inputs", "bot_id":"worker", "input":"Inspect", "zone":"manager", "blocked_by":[]},
        "call":{"title":"Call build", "bot_id":"build", "manager_task_id":s.manager_task, "input":"Build", "zone":"manager", "blocked_by":[]}
    }}).to_string()).unwrap();
    fs::write(maps.join("build.json"), json!({"title":"Build", "description":"", "nodes":{
        "compile":{"title":"Compile source", "bot_id":"worker", "input":"Compile", "zone":"manager", "blocked_by":[]},
        "call":{"title":"Call release", "bot_id":"release", "manager_task_id":s.manager_task, "input":"Release", "zone":"manager", "blocked_by":[]}
    }}).to_string()).unwrap();
    fs::write(maps.join("release.json"), json!({"title":"Release", "description":"", "nodes":{
        "handoff":{"title":"Review release", "bot_id":"worker", "input":"Review", "zone":"manager", "blocked_by":[], "end_node":true}
    }}).to_string()).unwrap();

    let root = s.start("naming-root").await;
    assert_eq!(root["run"]["name"], "[M]Design");
    edit_titles_and_rename_run(&s, "work.json", "inspect", root["id"].as_str().unwrap()).await;
    dispatch_for_naming(&s, "naming-root", "inspect", "naming-inspect").await;
    let child = dispatch_for_naming(&s, "naming-root", "call", "naming-child").await;
    edit_titles_and_rename_run(&s, "build.json", "compile", child["childRunId"].as_str().unwrap()).await;
    dispatch_for_naming(&s, "naming-child", "compile", "naming-compile").await;
    let grand = dispatch_for_naming(&s, "naming-child", "call", "naming-grand").await;
    edit_titles_and_rename_run(&s, "release.json", "handoff", grand["childRunId"].as_str().unwrap()).await;
    dispatch_for_naming(&s, "naming-grand", "handoff", "naming-handoff").await;

    let calls = s.herdr.calls();
    let tab_names: Vec<_> = calls.iter().filter(|call| call["kind"] == "tab_create")
        .map(|call| call["label"].as_str().unwrap()).collect();
    let history = get_over_tcp(s.server.addr(), "/api/chats/history").await;
    assert_eq!(history.status, 200, "{}", history.body);
    let history: Value = serde_json::from_str(&history.body).unwrap();
    let sessions = history["sessions"].as_array().unwrap();
    let expected = [
        ("naming-root", "[M]Design"),
        ("naming-inspect", "Inspect inputs-Design"),
        ("naming-child", "[S]Build-Design"),
        ("naming-compile", "Compile source-Design/Build"),
        ("naming-grand", "[S]Release-Design/Build"),
        ("naming-handoff", "Review release-Design/Build/Release"),
    ];
    assert_eq!(tab_names, expected.map(|(_, name)| name));
    for (id, name) in expected {
        let chat_id = s.chat(id).chat_id;
        let chat = sessions.iter().find(|row| row["chatId"] == chat_id)
            .unwrap_or_else(|| panic!("missing Chat for {id} from history: {history}"));
        assert_eq!(chat["records"][0]["launchTitle"], name, "Chat history for {id}");
        assert!(chat["records"].as_array().unwrap().iter().any(|record| record["sessionId"] == id && record["agentType"] == "omp"));
    }
}

// P14 / S1,S4: replacing the child graph and its worker Bot after the
// parent starts distinguishes own-start freezing from recursive snapshots.
#[tokio::test]
async fn child_freezes_its_own_latest_map_without_freezing_referenced_bots() {
    let s = Scenario::new().await;
    nested(&s, &s.manager_task, "CHILD-BUSINESS");
    let maps = &s.config.scheduler.map_directory;
    let parent_source = fs::read(maps.join("work.json")).unwrap();
    let initial_child = fs::read(maps.join("inner.json")).unwrap();
    let parent = s.start("frozen-parent").await;
    let original_child = maps.join("inner.json");
    let updated_child = json!({"title":"Child at dispatch","description":"Updated after parent launch","nodes":{
        "Z":{"title":"Late worker","bot_id":"worker","zone":"manager","input":"LATEST CHILD INPUT","blocked_by":[]}
    }});
    fs::write(&original_child, updated_child.to_string()).unwrap();
    native(&s, "omp", "frozen-child", "node-zone");
    let dispatched = s.dispatch("frozen-parent", &["A"]).await;
    assert_eq!(dispatched["results"][0]["status"], "running", "{dispatched}");
    let child_id = dispatched["snapshot"]["nodes"]["A"]["execution"]["childRunId"].as_str().unwrap();
    let child = detail(&s, child_id).await;
    let run_root = &s.config.scheduler.run_directory;
    let parent_map = run_root.join(parent["id"].as_str().unwrap()).join("map.frozen.json");
    let child_map = run_root.join(child_id).join("map.frozen.json");
    fs::write(child_map.with_file_name("map.json"), b"invalid external child edit").unwrap();
    assert_eq!(fs::read(parent_map).unwrap(), parent_source);
    assert_eq!(fs::read(&child_map).unwrap(), updated_child.to_string().as_bytes());
    assert_eq!(child["run"]["name"], "[S]Child at dispatch-Outer");
    assert_eq!(child["run"]["manager"]["chatId"], s.chat("frozen-child").chat_id);
    assert_eq!(child["run"]["nodes"]["Z"]["status"], "pending");
    assert!(child["run"]["nodes"].get("A").is_none());

    fs::write(original_child, initial_child).unwrap();
    let new_task = ui_request(&s, "/api/tasks", json!({"name":"Fresh child worker","taskType":"normal","agent":"omp","chatName":"{chat.no}","model":"default","thinking":"default","prompt":"LIVE BOT TARGET"}), 200).await;
    let task_id = &new_task["tasks"].as_array().unwrap().iter().find(|task| task["name"] == "Fresh child worker").unwrap()["id"];
    let worker = s.config.scheduler.bot_directory.join("worker.json");
    let mut bot: Value = serde_json::from_slice(&fs::read(&worker).unwrap()).unwrap();
    bot["task_id"] = task_id.clone();
    fs::write(worker, bot.to_string()).unwrap();
    native(&s, "omp", "frozen-child-worker", "");
    let executed = s.dispatch("frozen-child", &["Z"]).await;
    assert_eq!(executed["results"][0]["status"], "running", "{executed}");
    assert_eq!(executed["snapshot"]["nodes"]["Z"]["execution"]["taskId"], *task_id);
    let calls = s.herdr.calls();
    let mut prompts = calls.iter().filter(|call| call["kind"] == "agent_prompt");
    let manager_prompt = common::prompt_body(prompts.nth(1).unwrap());
    assert!(child_map.is_absolute() && manager_prompt.contains(&child_map.display().to_string()));
    let worker_prompt = common::prompt_body(prompts.next().unwrap());
    assert!(worker_prompt.contains("LIVE BOT TARGET") && worker_prompt.contains("LATEST CHILD INPUT"));
}

#[tokio::test]
async fn dynamic_zone_selects_only_nested_manager_and_preserves_internal_fixed_zones() {
    let s = Scenario::new().await;
    nested(&s, &s.manager_task, "DYNAMIC-CHILD");
    let path = s.config.scheduler.map_directory.join("work.json");
    let mut map: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    map["nodes"]["A"]["zone"] = json!({"type":"dynamic"});
    fs::write(path, map.to_string()).unwrap();
    let started = s.start("dynamic-parent").await;
    let root = s.data.path().join("dynamic-child-root");
    fs::create_dir(&root).unwrap();
    let registered = post_json_over_tcp(s.server.addr(), "/api/zones", &json!({"id":"child-root","path":root}).to_string()).await;
    assert_eq!(registered.status, 200, "{}", registered.body);
    s.herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":"dynamic-child"},"native_cwd":root}));
    let dispatched = role_request(&s, "dynamic-parent", "/api/workflow/manager/dispatch", json!({"nodes":["A"],"zoneIds":{"A":"child-root"}}), 200).await;
    assert_eq!(dispatched["results"][0]["status"], "running", "{dispatched}");
    let execution = &dispatched["snapshot"]["nodes"]["A"]["execution"];
    assert_eq!(execution["zoneId"], "child-root");
    assert_eq!(execution["zone"], json!(root));
    let child = detail(&s, execution["childRunId"].as_str().unwrap()).await;
    assert_eq!(child["run"]["managerZoneId"], "child-root");
    assert_eq!(child["run"]["zone"], json!(root));
    assert_eq!(child["run"]["zoneBindings"]["manager"], json!(s.data.path()));
    assert_eq!(child["run"]["parent"]["runId"], started["id"]);
    assert!(dispatched["snapshot"]["zoneBindings"].get("child-root").is_none());
    s.herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":"dynamic-internal-fixed"},"native_cwd":s.data.path()}));
    let internal = s.dispatch("dynamic-child", &["A"]).await;
    assert_eq!(internal["results"][0]["status"], "running", "{internal}");
    assert_eq!(internal["snapshot"]["nodes"]["A"]["execution"]["zoneId"], "manager");
    assert_eq!(internal["snapshot"]["nodes"]["A"]["execution"]["zone"], json!(s.data.path()));
}

// P21/P22: the same real Chat must address its child manager and exact parent
// attempt without a caller-chosen Run. Rejecting every mixed role breaks report;
// accepting all mixed roles would let a collision act on unrelated work.
#[tokio::test]
async fn dual_role_routes_report_to_parent_and_management_to_child_without_selectors() {
    let s = Scenario::with_collect_wait(1).await;
    nested(&s, &s.manager_task, "DUAL");
    let root = s.start("dual-root").await;
    native(&s, "omp", "dual-child", "node-zone");
    let dispatched = s.dispatch("dual-root", &["A"]).await;
    let execution = &dispatched["snapshot"]["nodes"]["A"]["execution"];
    let child_id = execution["childRunId"].as_str().unwrap();
    for route in ["status", "collect"] {
        let value = role_request(&s, "dual-child", &format!("/api/workflow/manager/{route}"), json!({}), 200).await;
        assert_eq!(value["snapshot"]["id"], child_id);
    }
    let calls = s.herdr.calls();
    let context = role_request(&s, "dual-child", "/api/workflow/node/context", json!({}), 200).await;
    assert_eq!(context, json!({"runId":root["id"],"nodeId":"A","executionId":execution["id"],"autoApproved":true,"approved":false,"approvalSource":null}));
    assert_eq!(s.herdr.calls(), calls);
    assert!(detail(&s, root["id"].as_str().unwrap()).await["reports"].as_array().unwrap().is_empty());
    let report = role_request(&s, "dual-child", "/api/workflow/node/report", json!({"body":"Progress, not complete","canComplete":false}), 200).await;
    assert_eq!(report["report"]["runId"], root["id"]);
    assert_eq!(report["report"]["nodeId"], "A");
    assert_eq!(report["report"]["executionId"], execution["id"]);
    assert_eq!(report["report"]["from"], execution["chat"]);
    assert_eq!(report["report"]["to"], root["run"]["manager"]);
    let calls = s.herdr.calls();
    for (route, body) in [("/api/workflow/manager/status", json!({"runId":root["id"]})), ("/api/workflow/manager/collect", json!({"nodeId":"A"})), ("/api/workflow/node/report", json!({"body":"forge","canComplete":false,"executionId":"other"}))] {
        role_request(&s, "dual-child", route, body, 400).await;
    }
    assert_eq!(s.herdr.calls(), calls);
    assert!(detail(&s, child_id).await["reports"].as_array().unwrap().is_empty());
    // Existing resume consumer must recognize the newly authorized persisted
    // role union; full resume/restart lifecycle coverage belongs to ticket 08.
    let offset = s.herdr.calls().len();
    let old = s.chat("dual-child");
    let addr = s.server.addr();
    assert_eq!(old.event(addr, "unregister", None).await.status, 200);
    let resumed = post_json_over_tcp(addr, "/api/chats/resume", &old.selection("dual-child", "omp").to_string()).await;
    assert_eq!(resumed.status, 200, "{}", resumed.body);
    let resumed: Value = serde_json::from_str(&resumed.body).unwrap();
    assert_eq!(resumed["outcome"], "restored", "{resumed}");
    assert_eq!(resumed["chatId"], old.chat_id);
    assert_eq!(resumed["sessionId"], "dual-child");
    let chat = s.chat("dual-child");
    assert_eq!(chat.chat_id, old.chat_id);
    assert!(chat.token != old.token, "Resume must grant a new token");
    let calls = s.herdr.calls();
    let start = calls[offset..].iter().find(|call| call["kind"] == "agent_start").unwrap();
    for role in ["manager", "node"] { assert!(start["args"].as_array().unwrap().contains(&json!(s.data.path().join(format!("omp-{role}-chat.ts"))))); }
}

// P22: an old child manager remains attached to its exact retained execution,
// not the same-named current node. A lookup by node name or newest child would
// misattribute this late report or let old management select the replacement.
#[tokio::test]
async fn retired_child_session_cannot_select_the_replacement_execution() {
    let s = Scenario::new().await;
    nested(&s, &s.manager_task, "RETRY-ATTRIBUTION");
    let root = s.start("attempt-root").await;
    native(&s, "omp", "attempt-old", "node-zone");
    let first = s.dispatch("attempt-root", &["A"]).await;
    let old = first["snapshot"]["nodes"]["A"]["execution"].clone();
    role_request(&s, "attempt-root", "/api/workflow/manager/fail", json!({"nodeId":"A","reason":"User confirmed parent failure"}), 200).await;
    native(&s, "omp", "attempt-new", "node-zone");
    let retry = role_request(&s, "attempt-root", "/api/workflow/manager/retry", json!({"nodeId":"A","confirmed":true,"reason":"Approved new attempt"}), 200).await;
    let current = &retry["snapshot"]["nodes"]["A"]["execution"];
    assert_ne!(current["id"], old["id"]);
    assert_ne!(current["childRunId"], old["childRunId"]);
    // P10: a retained child may report historical facts, but approval cannot
    // retarget its replacement or mutate either the old child or execution.
    let old_child = detail(&s, old["childRunId"].as_str().unwrap()).await;
    let context = role_request(&s, "attempt-old", "/api/workflow/node/context", json!({}), 200).await;
    assert_eq!(context["executionId"], old["id"]);
    let stale = role_request(&s, "attempt-old", "/api/workflow/node/approve", json!({"executionId":old["id"],"source":"auto"}), 400).await;
    assert_eq!(stale["code"], "approval-execution-stale");
    let forged = role_request(&s, "attempt-old", "/api/workflow/node/approve", json!({"executionId":current["id"],"source":"auto"}), 400).await;
    assert_eq!(forged["code"], "approval-execution-mismatch");
    assert_eq!(detail(&s, old["childRunId"].as_str().unwrap()).await, old_child);
    assert_eq!(detail(&s, root["id"].as_str().unwrap()).await["run"]["nodes"]["A"]["execution"], *current);
    let latest = role_request(&s, "attempt-new", "/api/workflow/node/report", json!({"body":"NEW progress","canComplete":false}), 200).await;
    let late = role_request(&s, "attempt-old", "/api/workflow/node/report", json!({"body":"OLD late progress","canComplete":false}), 200).await;
    assert_eq!(late["report"]["executionId"], old["id"]);
    assert_eq!(late["report"]["runId"], root["id"]);
    let status = role_request(&s, "attempt-root", "/api/workflow/manager/status", json!({}), 200).await;
    assert_eq!(status["pendingReports"]["A"], latest["report"]["id"]);
    assert_eq!(status["snapshot"]["nodes"]["A"]["previousExecutions"][0]["execution"], old);
    for (session, child) in [("attempt-old", &old["childRunId"]), ("attempt-new", &current["childRunId"])] {
        for route in ["status", "collect"] {
            assert_eq!(role_request(&s, session, &format!("/api/workflow/manager/{route}"), json!({}), 200).await["snapshot"]["id"], *child);
        }
    }
}

#[tokio::test]
async fn startup_nested_dispatch_ignores_unreadable_history_and_binds_both_runs() {
    let s = Scenario::new().await;
    nested(&s, &s.manager_task, "NESTED-BUSINESS-INPUT");
    s.start("history-independent-parent").await;
    let historical = s.config.scheduler.run_directory.join("unreadable-history");
    fs::create_dir(&historical).unwrap();
    fs::write(historical.join("run.json"), b"{}").unwrap();
    native(&s, "omp", "history-independent-child", "node-zone");
    let result = s.dispatch("history-independent-parent", &["A"]).await;
    assert_eq!(result["results"][0]["status"], "running", "{result}");
    assert_eq!(result["results"][0]["effects"]["associationSaved"], true);
    assert_eq!(result["results"][0]["effects"]["inputSubmitted"], true);
    let execution = &result["snapshot"]["nodes"]["A"]["execution"];
    assert_eq!(execution["chat"]["chatId"], s.chat("history-independent-child").chat_id);
    let child = detail(&s, execution["childRunId"].as_str().unwrap()).await;
    assert_eq!(child["run"]["manager"], execution["chat"]);
    let calls = s.herdr.calls();
    let prompts: Vec<_> = calls.iter().filter(|c| c["kind"] == "agent_prompt").collect();
    assert_eq!(prompts.len(), 2);
    let text = common::prompt_body(prompts[1]);
    assert!(text.contains("NESTED-BUSINESS-INPUT"));
    assert!(text.contains(execution["childRunId"].as_str().unwrap()));
    assert_eq!(fs::read(historical.join("run.json")).unwrap(), b"{}");
}

// P21: only the reciprocal execution link authorizes dual roles. Each mutation
// is a real persisted foreign association, not a private-code mutation. A blanket
// mixed-role exemption or missing Task/agent check would permit one of these.
#[tokio::test]
async fn invalid_nested_links_and_source_mismatches_are_rejected_without_effects() {
    let s = Scenario::new().await;
    nested(&s, &s.manager_task, "AUTH");
    let root = s.start("auth-root").await;
    native(&s, "omp", "auth-child", "node-zone");
    let valid = s.dispatch("auth-root", &["A"]).await;
    let child_id = valid["snapshot"]["nodes"]["A"]["execution"]["childRunId"].as_str().unwrap();
    let parent_path = s.config.scheduler.run_directory.join(root["id"].as_str().unwrap()).join("run.json");
    let child_path = s.config.scheduler.run_directory.join(child_id).join("run.json");
    let parent: Value = serde_json::from_slice(&fs::read(&parent_path).unwrap()).unwrap();
    let child: Value = serde_json::from_slice(&fs::read(&child_path).unwrap()).unwrap();
    for violation in ["missing-link","missing-child","wrong-child","missing-manager","wrong-execution","cross-run","same-run","duplicate-node","source-task","source-agent","duplicate-manager"] {
        let mut p = parent.clone(); let mut c = child.clone();
        match violation {
            "missing-link" => { c.as_object_mut().unwrap().remove("parent"); },
            "missing-child" => { p["nodes"]["A"]["execution"].as_object_mut().unwrap().remove("childRunId"); },
            "wrong-child" => p["nodes"]["A"]["execution"]["childRunId"] = json!(root["id"]),
            "missing-manager" => c["manager"] = Value::Null,
            "wrong-execution" => c["parent"]["executionId"] = json!("foreign"),
            "cross-run" => c["parent"]["runId"] = json!(child_id),
            "same-run" => { p["manager"] = p["nodes"]["A"]["execution"]["chat"].clone(); c["manager"] = Value::Null; },
            "duplicate-node" => p["nodes"]["B"] = p["nodes"]["A"].clone(),
            "source-task" => p["nodes"]["A"]["execution"]["taskId"] = json!("foreign-task"),
            "source-agent" => p["nodes"]["A"]["execution"]["agent"] = json!("pi"),
            "duplicate-manager" => p["manager"] = c["manager"].clone(),
            _ => unreachable!(),
        }
        fs::write(&parent_path, p.to_string()).unwrap(); fs::write(&child_path, c.to_string()).unwrap();
        let calls = s.herdr.calls();
        for route in ["status", "collect"] {
            role_request(&s, "auth-child", &format!("/api/workflow/manager/{route}"), json!({}), 403).await;
        }
        role_request(&s, "auth-child", "/api/workflow/node/context", json!({}), 403).await;
        role_request(&s, "auth-child", "/api/workflow/node/approve", json!({"executionId":parent["nodes"]["A"]["execution"]["id"],"source":"auto"}), 403).await;
        role_request(&s, "auth-child", "/api/workflow/node/report", json!({"body":"not authorized","canComplete":false}), 403).await;
        assert_eq!(s.herdr.calls(), calls, "{violation}");
        assert_eq!(fs::read_to_string(&parent_path).unwrap(), p.to_string());
        assert_eq!(fs::read_to_string(&child_path).unwrap(), c.to_string());
    }
    fs::write(parent_path, parent.to_string()).unwrap(); fs::write(child_path, child.to_string()).unwrap();
    role_request(&s, "auth-child", "/api/workflow/manager/status", json!({}), 200).await;
}

// Optional and required absence both allow a child manager to start, but only
// optional absence can pass preparation. Never manufacture an input address.
#[tokio::test]
async fn missing_required_child_material_does_not_block_manager_but_blocks_work() {
    let s = Scenario::new().await;
    nested(&s, &s.manager_task, "OPTIONAL");
    let maps = &s.config.scheduler.map_directory;
    let mut outer: Value = serde_json::from_slice(&fs::read(maps.join("work.json")).unwrap()).unwrap();
    outer["map_input_rule"]["files"] = json!([{"id":"maybe","required":false}]);
    for id in ["A","B"] { outer["nodes"][id]["input_rule"] = json!([{"type":"run","id":"material","run_file_ref":"maybe"}]); }
    fs::write(maps.join("work.json"), outer.to_string()).unwrap();
    let mut inner: Value = serde_json::from_slice(&fs::read(maps.join("inner.json")).unwrap()).unwrap();
    inner["map_input_rule"]["files"] = json!([{"id":"material","required":false}]);
    inner["nodes"]["A"]["input_rule"] = json!([{"type":"run","id":"local","run_file_ref":"material"}]);
    fs::write(maps.join("inner.json"), inner.to_string()).unwrap();
    s.start("optional-root").await;
    native(&s, "omp", "optional-child", "node-zone");
    let first = s.dispatch("optional-root", &["A"]).await;
    let child_id = first["snapshot"]["nodes"]["A"]["execution"]["childRunId"].as_str().unwrap();
    assert_eq!(detail(&s, child_id).await["run"]["mapInput"]["files"], json!([]));
    native(&s, "omp", "optional-worker", "");
    let work = s.dispatch("optional-child", &["A"]).await;
    assert_eq!(work["snapshot"]["nodes"]["A"]["status"], "running");
    assert_eq!(work["snapshot"]["nodes"]["A"]["execution"]["inputs"], json!([]));
    inner["map_input_rule"]["files"][0]["required"] = json!(true);
    fs::write(maps.join("inner.json"), inner.to_string()).unwrap();
    native(&s, "omp", "required-child", "node-zone");
    let started = s.dispatch("optional-root", &["B"]).await;
    assert_eq!(started["results"][0]["status"], "running");
    let child_id = started["snapshot"]["nodes"]["B"]["execution"]["childRunId"].as_str().unwrap();
    let child = detail(&s, child_id).await;
    assert_eq!(child["run"]["mapInput"]["files"], json!([]));
    assert_eq!(child["run"]["inputsReady"], false);
    let calls = s.herdr.calls();
    let rejected = role_request(&s, "required-child", "/api/workflow/manager/prepare_inputs", json!({"fileInputs":[],"confirmed":true,"reason":"Review cannot supply the absent material"}), 409).await;
    assert!(rejected.to_string().contains("material"));
    let rejected = role_request(&s, "required-child", "/api/workflow/manager/dispatch", json!({"nodes":["A"]}), 200).await;
    assert_eq!(rejected["results"][0]["status"], "rejected");
    assert_eq!(s.herdr.calls(), calls);
    let runs = get_over_tcp(s.server.addr(), "/api/workflow/runs").await;
    assert_eq!(serde_json::from_str::<Value>(&runs.body).unwrap()["runs"].as_array().unwrap().len(), 3);
}

// P12: output source IDs and child interface IDs are deliberately different.
// Passing upstream IDs through unchanged would reject or misbind this actual
// registered file. Exercise report→complete→dispatch, not hand-built outputs.
#[tokio::test]
async fn upstream_output_uses_parent_local_id_for_the_child_interface() {
    let s = Scenario::new().await;
    nested(&s, &s.manager_task, "CONSUME");
    let maps = &s.config.scheduler.map_directory;
    let mut outer: Value = serde_json::from_slice(&fs::read(maps.join("work.json")).unwrap()).unwrap();
    outer["nodes"]["source"] = json!({"title":"Source","bot_id":"worker","input":"Produce","zone":"node","blocked_by":[],"output_rule":[{"id":"upstream-result"}]});
    outer["nodes"]["A"]["blocked_by"] = json!(["source"]);
    outer["nodes"]["A"]["input_rule"] = json!([{"type":"node","id":"child-material","source_node_ref":"source","node_output_ref":"upstream-result"}]);
    fs::write(maps.join("work.json"), outer.to_string()).unwrap();
    let mut inner: Value = serde_json::from_slice(&fs::read(maps.join("inner.json")).unwrap()).unwrap();
    inner["map_input_rule"]["files"] = json!([{"id":"child-material","required":true}]);
    fs::write(maps.join("inner.json"), inner.to_string()).unwrap();
    s.start("mapping-root").await;
    native(&s, "omp", "mapping-source", "node-zone");
    s.dispatch("mapping-root", &["source"]).await;
    let path = s.data.path().join("produced.txt");
    fs::write(&path, "UPSTREAM-REAL-729").unwrap();
    role_request(&s, "mapping-source", "/api/workflow/node/report", json!({"body":"Produced","canComplete":true,"outputs":[{"id":"upstream-result","path":path}]}), 200).await;
    approve_execution(&s, "mapping-source").await;
    role_request(&s, "mapping-root", "/api/workflow/manager/complete", json!({"nodeId":"source","reason":"Accept actual file"}), 200).await;
    native(&s, "omp", "mapping-child", "node-zone");
    let dispatched = s.dispatch("mapping-root", &["A"]).await;
    let execution = &dispatched["snapshot"]["nodes"]["A"]["execution"];
    assert_eq!(execution["inputs"], json!([{"id":"child-material","path":path}]));
    assert_eq!(detail(&s, execution["childRunId"].as_str().unwrap()).await["run"]["mapInput"]["files"], json!([{"id":"child-material","path":path}]));
    assert_eq!(fs::read_to_string(path).unwrap(), "UPSTREAM-REAL-729");
}

// P12: local IDs, not upstream IDs, form each child interface. A resolver
// using a global same-name binding would send the first Run's path to the
// second Run, or lose the outer→shared rename. Real files and two nested levels
// distinguish both violations through public execution facts.
#[tokio::test]
async fn multilevel_local_ids_bind_only_the_owning_run() {
    let s = Scenario::with_local("[core.values]\nnested_probe = 'rendered in the calling node only'\n").await;
    nested(&s, &s.manager_task, "OUTER");
    let maps = &s.config.scheduler.map_directory;
    fs::write(s.config.scheduler.bot_directory.join("leaf.json"), json!({"id":"leaf","name":"Leaf","when":"","description":"","input_rule":"","output_rule":"","map_file":"leaf.json"}).to_string()).unwrap();
    fs::write(maps.join("work.json"), json!({"title":"Root","description":"","map_input_rule":{"files":[{"id":"outer","required":true}]},"nodes":{"A":{"title":"Call","bot_id":"nested","manager_task_id":s.manager_task,"input":" \tOUTER ${core.values.nested_probe}\r\n  ","zone":"node","blocked_by":[],"input_rule":[{"type":"run","id":"shared","run_file_ref":"outer"}]}}}).to_string()).unwrap();
    fs::write(maps.join("inner.json"), json!({"title":"Middle","description":"","map_input_rule":{"files":[{"id":"shared","required":true}]},"nodes":{"A":{"title":"Call leaf","bot_id":"leaf","manager_task_id":s.manager_task,"input":"MIDDLE","zone":"manager","blocked_by":[],"input_rule":[{"type":"run","id":"shared","run_file_ref":"shared"}]}}}).to_string()).unwrap();
    fs::write(maps.join("leaf.json"), json!({"title":"Leaf","description":"","map_input_rule":{"files":[{"id":"shared","required":true}]},"nodes":{"A":{"title":"Consume","bot_id":"worker","input":"LEAF","zone":"node","blocked_by":[],"input_rule":[{"type":"run","id":"local","run_file_ref":"shared"}]}}}).to_string()).unwrap();
    let mut children = Vec::new();
    for (root_session, child_session, grand_session, worker_session, file, body) in [("r-one","c-one","g-one","w-one","one.txt","FIRST-418"),("r-two","c-two","g-two","w-two","two.txt","SECOND-905")] {
        let path = s.data.path().join(file);
        fs::write(&path, body).unwrap();
        native(&s, "omp", root_session, "");
        let root_input = " \t根要求 ${not-a-dictionary-key}\r\n\r\n第二行  ";
        let response = common::launch_map(s.server.addr(), "/api/scheduler/maps/work.json/launch-preview", &json!({"managerTaskId":s.manager_task,"zone":"manager","userInput":root_input,"fileInputs":[{"id":"outer","path":path}]}).to_string()).await;
        assert_eq!(response.status, 200, "{}", response.body);
        native(&s, "omp", child_session, "node-zone");
        let parent = s.dispatch(root_session, &["A"]).await;
        let child_id = parent["snapshot"]["nodes"]["A"]["execution"]["childRunId"].as_str().unwrap();
        let child = detail(&s, child_id).await;
        let child_input = concat!(
            "[父 Run 本次要求]\n \t根要求 ${not-a-dictionary-key}\r\n\r\n第二行  \n[/父 Run 本次要求]\n\n",
            "[调用节点委托]\n \tOUTER ${core.values.nested_probe}\r\n  \n[/调用节点委托]",
        );
        assert_eq!(child["run"]["mapInput"], json!({"runInput":child_input,"files":[{"id":"shared","path":path}]}));
        assert_eq!(child["run"]["inputsReady"], false, "parent preparation does not attest the child's business scope");
        let calls = s.herdr.calls();
        let rejected = role_request(&s, child_session, "/api/workflow/manager/dispatch", json!({"nodes":["A"]}), 200).await;
        assert_eq!(rejected["results"][0]["status"], "rejected");
        assert_eq!(s.herdr.calls(), calls);
        let _ = s.prepare_fixture(child_session).await;
        native(&s, "omp", grand_session, "");
        let middle = s.dispatch(child_session, &["A"]).await;
        let grand_id = middle["snapshot"]["nodes"]["A"]["execution"]["childRunId"].as_str().unwrap();
        let grand_input = format!("[父 Run 本次要求]\n{child_input}\n[/父 Run 本次要求]\n\n[调用节点委托]\nMIDDLE\n[/调用节点委托]");
        assert_eq!(detail(&s, grand_id).await["run"]["mapInput"], json!({"runInput":grand_input,"files":[{"id":"shared","path":path}]}));
        native(&s, "omp", worker_session, "node-zone");
        let leaf = s.dispatch(grand_session, &["A"]).await;
        assert_eq!(leaf["results"][0]["status"], "running", "{leaf}");
        assert_eq!(leaf["snapshot"]["nodes"]["A"]["execution"]["inputs"], json!([{"id":"local","path":path}]));
        let calls = s.herdr.calls();
        let prompt = common::prompt_body(calls.iter().rfind(|call| call["kind"] == "agent_prompt").unwrap());
        assert!(prompt.contains(&format!("[Run background / runInput]\n{grand_input}\n[/Run background / runInput]")), "{prompt}");
        assert_eq!(fs::read_to_string(&path).unwrap(), body);
        children.push(child_id.to_owned());
    }
    assert_ne!(children[0], children[1]);
}

#[tokio::test]
async fn nested_input_keeps_empty_and_single_source_bytes() {
    let s = Scenario::new().await;
    nested(&s, &s.manager_task, "");
    let path = s.config.scheduler.map_directory.join("work.json");
    let mut map: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let node_only = " \tOnly the node supplied input\r\n  ";
    map["nodes"]["B"]["input"] = json!(node_only);
    fs::write(path, map.to_string()).unwrap();
    native(&s, "omp", "empty-input-root", "");
    common::launch_row(s.server.addr(), "/api/scheduler/maps/work.json/launch-preview", json!({"managerTaskId":s.manager_task,"zone":"manager","userInput":""}), 200).await;
    for (node, session, expected) in [("A", "empty-input-child", ""), ("B", "node-only-input-child", node_only)] {
        native(&s, "omp", session, "node-zone");
        let launch = s.dispatch("empty-input-root", &[node]).await;
        assert_eq!(launch["results"][0]["status"], "running", "{launch}");
        let child_id = launch["snapshot"]["nodes"][node]["execution"]["childRunId"].as_str().unwrap();
        assert_eq!(detail(&s, child_id).await["run"]["mapInput"], json!({"runInput":expected,"files":[]}));
    }
}

// P04/P05/P06/P10/P21: independent launch literals for both hosts. A launcher
// that uses the root manager, overwrites inner zones, expands the graph or omits
// one role cannot satisfy the actual host invocation and public persisted facts.
#[tokio::test]
async fn nested_dispatch_uses_node_manager_business_zone_and_independent_runs() {
    for (host, name, business, session) in [("omp", "Review manager", "REVIEW 原始要求\n保留权限", "nested-review"), ("pi", "Ship manager", "SHIP exact request\nDo not execute", "nested-ship")] {
        let s = Scenario::new().await;
        let task = manager(&s, name, host).await;
        nested(&s, &task, business);
        let root = s.start("root-manager").await;
        let offset = s.herdr.calls().len();
        native(&s, host, session, "node-zone");
        let dispatched = s.dispatch("root-manager", &["A"]).await;
        assert_eq!(dispatched["snapshot"]["nodes"]["A"]["status"], "running", "{dispatched}");
        let execution = &dispatched["snapshot"]["nodes"]["A"]["execution"];
        let child_id = execution["childRunId"].as_str().expect("child run identity");
        let child = detail(&s, child_id).await;
        assert_eq!(child["run"]["managerTaskId"], task);
        assert_eq!(child["run"]["managerZoneId"], "node");
        assert_eq!(child["run"]["zone"], json!(s.data.path().join("node-zone")));
        let expected_input = format!("[父 Run 本次要求]\nMANAGER-USER-SECRET\n[/父 Run 本次要求]\n\n[调用节点委托]\n{business}\n[/调用节点委托]");
        assert_eq!(child["run"]["mapInput"]["runInput"], expected_input);
        assert_eq!(child["run"]["mapInput"]["files"], json!([]));
        assert_eq!(child["run"]["parent"], json!({"runId":root["id"],"nodeId":"A","executionId":execution["id"]}));
        assert_eq!(child["run"]["manager"], execution["chat"]);
        assert_eq!(dispatched["snapshot"]["nodes"].as_object().unwrap().len(), 2);
        let calls = s.herdr.calls();
        let starts: Vec<_> = calls[offset..].iter().filter(|call| call["kind"] == "agent_start").collect();
        assert_eq!(starts.len(), 1);
        assert_eq!(starts[0]["agent_kind"], host);
        for role in ["manager", "node"] { assert!(starts[0]["args"].as_array().unwrap().contains(&json!(s.data.path().join(format!("{host}-{role}-chat.ts")))), "{}", starts[0]); }
        let prompt = calls[offset..].iter().find(|call| call["kind"] == "agent_prompt").unwrap()["text"].as_str().unwrap();
        assert!(prompt.contains(business), "{prompt}");
        assert!(prompt.contains(&format!("FIXED-{name}")), "{prompt}");
        assert!(!prompt.contains("MANAGER-FIXED"), "root manager preset must not replace node manager");
        assert!(prompt.contains("你负责本次 Run 的输入准备、节点编排、通用交接判断与流程收束"));
        assert!(prompt.contains("你同时承担内部 Run 管理者与父节点执行者职责。内部完成后，再向父层交接整体成果；内部结束不自动完成父节点。"));
        assert!(prompt.contains("本次成果批准模式为 true。"));
        assert!(prompt.contains(root["id"].as_str().unwrap()));
        assert!(prompt.contains(child_id));
        assert_eq!(s.herdr.tabs().last().unwrap()["cwd"], json!(s.data.path().join("node-zone")));
        native(&s, host, &format!("{session}-second"), "node-zone");
        let second = s.dispatch("root-manager", &["B"]).await;
        assert_eq!(second["snapshot"]["nodes"]["B"]["status"], "running", "{second}");
        assert_ne!(second["snapshot"]["nodes"]["B"]["execution"]["childRunId"], child_id);
        assert_ne!(second["snapshot"]["nodes"]["B"]["execution"]["id"], execution["id"]);
        native(&s, "omp", "inner-worker", "");
        let inner = s.dispatch(session, &["A"]).await;
        assert_eq!(inner["snapshot"]["id"], child_id);
        assert_eq!(inner["snapshot"]["nodes"]["A"]["status"], "running", "{inner}");
        assert_eq!(inner["snapshot"]["nodes"]["A"]["execution"]["zone"], json!(s.data.path()));
        assert_eq!(s.herdr.tabs().last().unwrap()["cwd"], json!(s.data.path()));
        assert_eq!(detail(&s, root["id"].as_str().unwrap()).await["run"]["nodes"]["A"]["execution"], *execution);
    }
}
