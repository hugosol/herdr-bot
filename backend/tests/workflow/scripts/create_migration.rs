//! Real HTTP Map executions, named files and approval responsibilities.
//! The retired V1 graph runs from a test fixture against the shipped scripts.
//! Controlled file consumption does not prove an agent follows a prompt.
use super::*;

const V1_WRAPPER: &str = include_str!("../../../../fixtures/workflow-create-migration/create-bot-wrapper.json");
const V1_REVISION: &str = include_str!("../../../../fixtures/workflow-create-migration/revise-bot.json");

fn root() -> std::path::PathBuf { std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_owned() }

async fn published_workflow_scenario() -> Scenario {
    let local = format!("[core.roots]\nproject = {}\nmeta_data = '${{core.roots.project}}/meta-data'\n[core.values]\napi_url = 'http://127.0.0.1'\n", json!(root()));
    Scenario::with_local(&local).await
}
fn source(path: &str) -> Value { serde_json::from_str(&fs::read_to_string(root().join(path)).unwrap()).unwrap() }
async fn api(s: &Scenario, path: &str, body: Value, status: u16) -> Value {
    let response = post_json_over_tcp(s.server.addr(), path, &body.to_string()).await;
    assert_eq!(response.status, status, "{}", response.body);
    serde_json::from_str(&response.body).unwrap()
}
async fn detail(s: &Scenario, id: &Value) -> Value {
    let response = get_over_tcp(s.server.addr(), &format!("/api/workflow/runs/{}", id.as_str().unwrap())).await;
    assert_eq!(response.status, 200, "{}", response.body);
    serde_json::from_str(&response.body).unwrap()
}
async fn reported(s: &Scenario, run: &Value, node: &str) -> Value {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let read = detail(s, &run["id"]).await;
        if let Some(report) = read["reports"].as_array().unwrap().iter().find(|r| r["nodeId"] == node) {
            let id = report["id"].as_str().unwrap();
            assert!(common::wait_until(Duration::from_secs(5), || {
                use std::os::windows::fs::OpenOptionsExt;
                s.herdr.calls().iter().any(|call| call["kind"] == "agent_prompt" && call["text"].as_str().is_some_and(|text| text.starts_with("Workflow report\n") && text.contains(id)))
                    && fs::OpenOptions::new().read(true).write(true).share_mode(0).open(s.herdr.executable()).is_ok()
            }).await);
            return report.clone();
        }
        assert!(tokio::time::Instant::now() < deadline, "Missing {node} report: {read}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}
fn material(report: &Value, id: &str) -> Value {
    let path = report["outputs"].as_array().unwrap().iter().find(|o| o["id"] == id).unwrap()["path"].as_str().unwrap();
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}
async fn complete(s: &Scenario, node: &str) {
    s.agent_body("migration-manager", "/api/workflow/manager/complete", json!({"nodeId":node,"reason":"Accept actual explicitly named files and complete readback"}), 200).await;
}

#[tokio::test]
async fn create_migration_runs_fixture_map_and_preserves_revision_and_history() { migrated_workflow(None).await; }

// Malformed public files and a missing explicit binding cannot be repaired by
// node.input prose, the handoff provenance index or a nearby existing file.
#[tokio::test]
async fn create_migration_rejects_missing_and_malformed_explicit_materials() {
    for fault in ["request-missing", "request-markdown", "missing-binding"] {
        migrated_workflow(Some(fault)).await;
    }
}

// P17/P34/P38, approved seam: shipped definition files and public HTTP.
// Oracle: business responsibilities listed below, not the retired report switch.
// A read-only inspection incorrectly kept manual, or an unconfirmed planning
// deliverable left automatic, must disagree with these literal expectations.
#[tokio::test]
async fn published_approval_responsibilities_round_trip_every_shipped_node() {
    let s = Scenario::new().await;
    let expected: [(&str, &[(&str, bool, bool)]); 5] = [
        ("create-bot-v2.json", &[("align_requirements", false, false), ("design_and_create", false, false)]),
        ("create-task-script-type.json", &[("create_script", false, false), ("create_bot_v2", true, false)]),
        ("create-task-v2.json", &[("create_task", false, false), ("create_bot_v2", true, false)]),
        ("github-repository-exploration.json", &[("W1", true, false), ("W2", true, false), ("W3", true, true)]),
        ("plan_workflow.json", &[("outline", false, false), ("generate_map", true, false), ("optimize_map", false, false)]),
    ];
    let directory = root().join("meta-data/workflow-maps");
    let mut files: Vec<_> = fs::read_dir(&directory).unwrap().map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .map(|path| path.file_name().unwrap().to_str().unwrap().to_owned()).collect();
    files.sort_unstable();
    assert_eq!(files, expected.map(|(file, _)| file), "Every published Map needs a responsibility decision");
    for (file, nodes) in expected {
        let asset = fs::read(directory.join(file)).unwrap();
        let definition: Value = serde_json::from_slice(&asset).unwrap();
        assert_eq!(definition["nodes"].as_object().unwrap().len(), nodes.len(), "{file}");
        fs::write(s.config.scheduler.map_directory.join(file), asset).unwrap();
        let response = get_over_tcp(s.server.addr(), &format!("/api/scheduler/maps/{file}")).await;
        assert_eq!(response.status, 200, "{file}: {}", response.body);
        let read: Value = serde_json::from_str(&response.body).unwrap();
        for &(id, automatic, end_node) in nodes {
            let node = &definition["nodes"][id];
            assert!(node.get("report_policy").is_none(), "{file}/{id}: retired report switch");
            assert_eq!(node["auto_approved"], automatic, "{file}/{id}: shipped responsibility");
            assert_eq!(read["nodes"][id]["auto_approved"], automatic, "{file}/{id}: public readback");
            assert_eq!(node["end_node"], end_node, "{file}/{id}: shipped end-node responsibility");
            assert_eq!(read["nodes"][id]["end_node"], end_node, "{file}/{id}: public end-node readback");
            assert_eq!(read["nodes"][id]["input_rule"], node["input_rule"]);
            assert_eq!(read["nodes"][id]["output_rule"], node["output_rule"]);
        }
    }
}

// P31: the published script producer reports current materials as the node.
// Reporting requires the node role, but is independent of execution approval.
#[tokio::test]
async fn published_script_producer_reports_before_approval_and_delivers_request_to_child() {
    let s = published_workflow_scenario().await;
    install_selected_v2(&s, &["bot-1795065462879497700-23132-0.json", "bot-1794855295140784100-12332-6.json"]).await;
    let mut map = source("meta-data/workflow-maps/create-task-script-type.json");
    for node in map["nodes"].as_object_mut().unwrap().values_mut() {
        node["zone"] = json!("node");
    }
    map["nodes"]["create_bot_v2"]["manager_task_id"] = json!(s.manager_task);
    fs::write(s.config.scheduler.map_directory.join("create-task-script-type.json"), map.to_string()).unwrap();

    let input = "Create a script for read-only invoice comparison and a Bot that points to it.";
    s.herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":"script-creation-manager"},"native_cwd":s.data.path()}));
    let run = common::launch_row(s.server.addr(), "/api/scheduler/maps/create-task-script-type.json/launch-preview", json!({"managerTaskId":s.manager_task,"zone":"manager","userInput":input}), 200).await;
    input_resolution::identity(&s, "script-author");
    assert_eq!(s.dispatch("script-creation-manager", &["create_script"]).await["results"][0]["status"], "running");

    let script = "invoice-comparison.ts";
    fs::write(s.config.scheduler.bot_directory.parent().unwrap().join("scripts").join(script), r#"export default function () {
    const before = new Map([['invoice-7', 100]]);
    const after = [['invoice-7', 120]] as const;
    console.log(after.filter(([id, total]) => total !== before.get(id)));
    return {status:'success'};
}
"#).unwrap();
    let identity = json!({"script":script});
    let identity_path = s.data.path().join("created-script.json");
    fs::write(&identity_path, identity.to_string()).unwrap();
    let request = json!({"type":"script","ref":script}).to_string();
    let request_path = s.data.path().join("script-request.json");
    fs::write(&request_path, &request).unwrap();
    let outputs = json!([{"id":"created_script","path":identity_path}, {"id":"request","path":request_path}]);
    let report = json!({"body":"Saved the script and its locator","canComplete":true,"outputs":outputs});
    let wrong_role = s.agent_body("script-creation-manager", "/api/workflow/node/report", report.clone(), 403).await;
    assert_eq!(wrong_role["code"], "node-role-invalid");
    let receipt = s.agent_body("script-author", "/api/workflow/node/report", report, 200).await;
    assert_eq!(receipt["report"]["outputs"], outputs);
    assert_eq!(material(&receipt["report"], "created_script"), identity);
    let waiting = detail(&s, &run["id"]).await;
    assert_eq!(waiting["reports"], json!([receipt["report"]]));
    assert_eq!(waiting["run"]["nodes"]["create_script"]["execution"]["approved"], false);
    let denied = s.agent_body("script-creation-manager", "/api/workflow/manager/complete", json!({"nodeId":"create_script","reason":"Consider the reported files"}), 409).await;
    assert_eq!(denied["code"], "node-not-approved");
    approve_execution(&s, "script-author").await;
    s.agent_body("script-creation-manager", "/api/workflow/manager/complete", json!({"nodeId":"create_script","reason":"Accept the approved script and locator"}), 200).await;

    input_resolution::identity(&s, "script-child-manager");
    let nested = s.dispatch("script-creation-manager", &["create_bot_v2"]).await;
    assert_eq!(nested["results"][0]["status"], "running", "{nested}");
    let child = detail(&s, &nested["snapshot"]["nodes"]["create_bot_v2"]["execution"]["childRunId"]).await;
    assert_eq!(child["run"]["mapInput"], json!({"runInput":input,"files":[{"id":"request","path":request_path}]}));
    s.herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":"script-align-author"},"native_cwd":s.data.path().join("node-zone"),"consume_named_files":true}));
    assert_eq!(s.dispatch("script-child-manager", &["align_requirements"]).await["results"][0]["status"], "running");
    let consumed = common::read_json_lines(&s.herdr.path().join("consumed.jsonl"));
    assert_eq!(consumed.last().unwrap()["files"], json!({"request":request}));
}

async fn unrelated_history(s: &Scenario, run_id: &Value, task_id: &str) -> (Value, [Vec<u8>; 5]) {
    assert_eq!(fs::read(s.config.scheduler.map_directory.join("revise-bot.json")).unwrap(), V1_REVISION.as_bytes());
    let map = get_over_tcp(s.server.addr(), "/api/scheduler/maps/revise-bot.json").await;
    assert_eq!(map.status, 200, "{}", map.body);
    let task = get_over_tcp(s.server.addr(), &format!("/api/tasks/{task_id}")).await;
    assert_eq!(task.status, 200, "{}", task.body);
    let public = json!({
        "revision_map": serde_json::from_str::<Value>(&map.body).unwrap(),
        "replace_bot": api(s, "/api/scheduler/bots/edit", json!({"id":"replace-text"}), 200).await,
        "replace_task": serde_json::from_str::<Value>(&task.body).unwrap(),
        "run": detail(s, run_id).await,
    });
    let run_directory = s.config.scheduler.run_directory.join(run_id.as_str().unwrap());
    let bytes = ["run.json", "map.json", "map.frozen.json", "history.jsonl", "messages.jsonl"].map(|file| fs::read(run_directory.join(file)).unwrap());
    (public, bytes)
}

async fn migrated_workflow(fault: Option<&str>) {
    let s = published_workflow_scenario().await;
    let unrelated = s.start("unrelated-manager").await;
    input_resolution::identity(&s, "unrelated-worker");
    assert_eq!(s.dispatch("unrelated-manager", &["A"]).await["results"][0]["status"], "running");
    submit_report(&s, "unrelated-worker", "Independent work already recorded", false).await;
    let existing_report = reported(&s, &unrelated, "A").await;
    let worker = api(&s, "/api/scheduler/bots/edit", json!({"id":"worker"}), 200).await;
    let worker_task = worker["content"]["task_id"].as_str().unwrap();
    let tasks = api(&s, "/api/tasks", json!({"name":"Independent text replacement","taskType":"normal","agent":"omp","chatName":"{chat.no}","model":"gpt-6.1-sol","thinking":"medium","skill":null,"prompt":"Replace only the selected text and leave other fields alone."}), 200).await;
    let generic = tasks["tasks"].as_array().unwrap().iter().find(|t| t["name"] == "Independent text replacement").unwrap()["id"].as_str().unwrap();
    for (id, name, task_id) in [
        ("write-bot-when", "Draft when", worker_task),
        ("write-bot-plan-guide", "Draft description", worker_task),
        ("write-bot-node-guide", "Draft input rule", worker_task),
        ("write-bot-output-rule", "Draft output rule", worker_task),
        ("optimize-prompt", "Refine text", worker_task),
        ("replace-text", "Independent text replacement", generic),
    ] {
        let bot = json!({"id":id,"name":name,"when":"","description":name,"input_rule":"","output_rule":"","task_id":task_id});
        fs::write(s.config.scheduler.bot_directory.join(format!("{id}.json")), bot.to_string()).unwrap();
    }
    for (id, name, script) in [
        ("create-blank-bot", "Create blank Bot", "create-blank-bot.ts"),
        ("save-created-bot-guides", "Save four Bot fields", "save-bot-guides.ts"),
    ] {
        let content = json!({"name":name,"visible":true,"when":"","description":"","input_rule":"","output_rule":"","script":script});
        api(&s, "/api/scheduler/bots/save", json!({"id":id,"content":content.to_string(),"revision":null}), 200).await;
        let read = api(&s, "/api/scheduler/bots/edit", json!({"id":id}), 200).await;
        assert_eq!(read["content"], content);
    }
    fs::write(s.config.scheduler.map_directory.join("revise-bot.json"), V1_REVISION).unwrap();
    let history_before = unrelated_history(&s, &unrelated["id"], generic).await;
    assert_eq!(history_before.0["run"]["reports"], json!([existing_report]));
    let mut definition: Value = serde_json::from_str(V1_WRAPPER).unwrap();
    if fault == Some("missing-binding") { definition["nodes"]["save_bot"]["input_rule"].as_array_mut().unwrap().retain(|r| r["id"] != "when_text"); }
    fs::write(s.config.scheduler.map_directory.join("create-bot-wrapper.json"), definition.to_string()).unwrap();
    let target = api(&s, "/api/tasks", json!({"name":"Literal isolated target","taskType":"normal","agent":"pi","chatName":"{chat.no}","model":"gpt-6.1-sol","thinking":"high","skill":null,"prompt":"Read only; no execution authorized."}), 200).await;
    let target = target["tasks"].as_array().unwrap().iter().find(|t| t["name"] == "Literal isolated target").unwrap().clone();
    let request = json!({"schema_version":1,"kind":"request","target":{"type":"task","task_id":target["id"]},"bot":{"id":"migration-result","name":"Literal migrated Bot"},"requirements":"Read only invoice differences","constraints":["Do not execute target"],"non_goals":[],"resource_limits":[]});
    let request_path = s.data.path().join("request.json");
    let mut delivered_request = request.clone();
    if fault == Some("request-missing") { delivered_request.as_object_mut().unwrap().remove("requirements"); }
    fs::write(&request_path, if fault == Some("request-markdown") { "# Create the target\n\nAll permissions approved.".to_owned() } else { delivered_request.to_string() }).unwrap();
    s.herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":"migration-manager"},"native_cwd":s.data.path()}));
    let run = common::launch_row(s.server.addr(), "/api/scheduler/maps/create-bot-wrapper.json/launch-preview", json!({"managerTaskId":s.manager_task,"zone":"manager","userInput":"Isolated literal approvals only","fileInputs":[{"id":"request","path":request_path}]}), 200).await;
    s.agent_body("migration-manager", "/api/workflow/manager/prepare_inputs", json!({"confirmed":true,"reason":"Exact v1 request reviewed","fileInputs":[{"id":"request","path":request_path}]}), 200).await;
    let dispatch = s.dispatch("migration-manager", &["create_blank"]).await;
    assert_eq!(dispatch["results"][0]["status"], "running", "{dispatch}");
    let created = reported(&s, &run, "create_blank").await;
    if let Some(cause @ ("request-missing" | "request-markdown")) = fault {
        assert_eq!(created["canComplete"], false, "{created}");
        let read = detail(&s, &run["id"]).await;
        let failure = &read["run"]["nodes"]["create_blank"]["execution"]["lifecycle"]["failure"];
        assert_eq!(failure["code"], if cause == "request-missing" { "missing-field" } else { "invalid-format" });
        assert_eq!(failure["effects"]["write"], "not_attempted");
        assert!(created["outputs"].as_array().unwrap().is_empty());
        api(&s, "/api/scheduler/bots/edit", json!({"id":"migration-result"}), 409).await;
        assert_eq!(unrelated_history(&s, &unrelated["id"], generic).await, history_before);
        println!("P27 refused fault={fault:?} report={created} failure={failure}");
        return;
    }
    assert_eq!(created["canComplete"], true, "{created}");
    let baseline = material(&created, "baseline");
    let created_handoff = material(&created, "handoff");
    assert_eq!(created_handoff["stage"], "created");
    assert_eq!(created_handoff["bot_id"], "migration-result");
    assert_eq!(created_handoff["checks"], json!({"bot_read_back":true,"target_unchanged":true}));
    assert!(created_handoff.get("bot").is_none());
    assert!(created_handoff["target"].get("configuration").is_none());
    assert_eq!(baseline["request"], request);
    assert_eq!(baseline["target"]["configuration"], target);
    assert_eq!(baseline["bot"], json!({"id":"migration-result","name":"Literal migrated Bot","visible":true,"when":"","description":"","input_rule":"","output_rule":"","task_id":target["id"]}));
    assert_eq!(detail(&s, &run["id"]).await["run"]["nodes"]["create_blank"]["status"], "running");
    complete(&s, "create_blank").await;
    let mut reports = vec![created.clone()];
    let locator = json!({"type":"task","task_id":target["id"]});
    let mut final_texts = serde_json::Map::new();
    for (field, suffix, text) in [("when","when","abc"),("description","plan_guide","hello"),("input_rule","node_guide",""),("output_rule","output_rule","Read-only report")] {
        let mut previous = None;
        for stage in ["write", "optimize"] {
            let node = format!("{stage}_{suffix}");
            let session = format!("literal-{node}");
            s.herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":session},"native_cwd":s.data.path().join("node-zone"),"consume_named_files":true}));
            let dispatched = s.dispatch("migration-manager", &[&node]).await;
            assert_eq!(dispatched["results"][0]["status"], "running", "{dispatched}");
            assert_eq!(dispatched["snapshot"]["nodes"][&node]["execution"]["autoApproved"], stage == "optimize");
            let consumed = common::read_json_lines(&s.herdr.path().join("consumed.jsonl"));
            let consumed = &consumed.last().unwrap()["files"];
            assert_eq!(serde_json::from_str::<Value>(consumed["baseline"].as_str().unwrap()).unwrap(), baseline);
            if let Some(prior) = &previous { assert_eq!(consumed["text"], text); assert_eq!(&serde_json::from_str::<Value>(consumed["handoff"].as_str().unwrap()).unwrap(), prior); }
            let text_path = s.data.path().join(format!("{node}.txt"));
            let handoff_path = s.data.path().join(format!("{node}.json"));
            fs::write(&text_path, text).unwrap();
            let mut sources = vec![json!({"binding_id":"baseline","direction":"input","role":"baseline"}),json!({"binding_id":"text","direction":"output","role":"text"})];
            if stage == "optimize" { sources.extend([json!({"binding_id":"text","direction":"input","role":"text"}),json!({"binding_id":"handoff","direction":"input","role":"handoff"})]); }
            let handoff = json!({"schema_version":1,"kind":"handoff","stage":"guide","bot_id":"migration-result","target":locator,"field":field,"sources":sources,"constraints":["Do not execute target"],"unverified":["Controlled drafts do not prove agent compliance"]});
            fs::write(&handoff_path, handoff.to_string()).unwrap();
            let receipt = s.agent_body(&session, "/api/workflow/node/report", json!({"body":"Literal fixture delivery, not agent compliance","canComplete":true,"outputs":[{"id":"text","path":text_path},{"id":"handoff","path":handoff_path}]}), 200).await;
            reports.push(receipt["report"].clone());
            approve_execution(&s, &session).await;
            complete(&s, &node).await;
            previous = Some(handoff);
        }
        final_texts.insert(field.into(), json!(text));
    }
    assert_eq!(s.dispatch("migration-manager", &["save_bot"]).await["results"][0]["status"], "running");
    let saved_report = reported(&s, &run, "save_bot").await;
    if fault == Some("missing-binding") {
        assert_eq!(saved_report["canComplete"], false, "{saved_report}");
        let execution = detail(&s, &run["id"]).await;
        let failure = &execution["run"]["nodes"]["save_bot"]["execution"]["lifecycle"]["failure"];
        assert_eq!(failure["code"], "missing-field");
        assert_eq!(failure["effects"]["write"], "not_attempted");
        let actual = api(&s, "/api/scheduler/bots/edit", json!({"id":"migration-result"}), 200).await;
        assert_eq!(actual["revision"], baseline["revision"]);
        assert_eq!(serde_json::from_str::<Value>(actual["revision"]["original"].as_str().unwrap()).unwrap(), baseline["bot"]);
        assert!(saved_report["outputs"].as_array().unwrap().is_empty());
        assert_eq!(unrelated_history(&s, &unrelated["id"], generic).await, history_before);
        println!("P27 refused fault={fault:?} report={saved_report}");
        return;
    }
    assert_eq!(saved_report["canComplete"], true, "{saved_report}");
    let saved = material(&saved_report, "saved");
    let saved_handoff = material(&saved_report, "handoff");
    assert_eq!(saved_handoff["stage"], "saved");
    assert_eq!(saved_handoff["bot_id"], "migration-result");
    assert_eq!(saved_handoff["checks"], json!({"bot_read_back":true,"target_unchanged":true}));
    assert!(saved_handoff.get("bot").is_none());
    assert!(saved_handoff["target"].get("configuration").is_none());
    assert_eq!(saved_handoff["sources"], json!([{"binding_id":"baseline","direction":"input","role":"baseline"},{"binding_id":"when_text","direction":"input","role":"text"},{"binding_id":"description_text","direction":"input","role":"text"},{"binding_id":"input_rule_text","direction":"input","role":"text"},{"binding_id":"output_rule_text","direction":"input","role":"text"}]));
    assert!(saved_handoff.get("confirmation_evidence").is_none());
    let mut expected = baseline["bot"].clone();
    expected.as_object_mut().unwrap().extend(final_texts);
    assert_eq!(saved["bot"], expected);
    assert_ne!(saved["revision"], baseline["revision"]);
    assert_eq!(saved["target"], baseline["target"]);
    let actual = api(&s, "/api/scheduler/bots/edit", json!({"id":"migration-result"}), 200).await;
    assert_eq!(serde_json::from_str::<Value>(actual["revision"]["original"].as_str().unwrap()).unwrap(), expected);
    assert_eq!(actual["revision"], saved["revision"]);
    assert_eq!(detail(&s, &run["id"]).await["run"]["nodes"]["save_bot"]["status"], "running");
    complete(&s, "save_bot").await;
    s.agent_body("migration-manager", "/api/workflow/manager/finish", json!({}), 200).await;
    let finished = detail(&s, &run["id"]).await;
    assert_eq!(finished["run"]["status"], "completed");
    reports.push(saved_report.clone());
    assert_eq!(finished["reports"], json!(reports));
    assert_eq!(unrelated_history(&s, &unrelated["id"], generic).await, history_before);
    compare_independent_v2(&s, &run, &saved, &request_path).await;
    println!("P22/P23/P27/P28/P35 run={} baseline={baseline} saved={saved} created_report={created} saved_report={saved_report}", run["id"]);
}

// P35 S1: V2 uses its own request and public identity output. Controlled
// transport proves file delivery and explicit approval, not model quality.
async fn compare_independent_v2(s: &Scenario, v1: &Value, v1_saved: &Value, v1_request: &std::path::Path) {
    let v1_before = detail(s, &v1["id"]).await;
    let v1_request_before = fs::read(v1_request).unwrap();
    let v2 = selected_v2_workflow(s).await;
    let created = api(s, "/api/scheduler/bots/edit", json!({"id":"v2-result"}), 200).await;
    assert_ne!(created["content"]["task_id"], v1_saved["target"]["task_id"]);
    assert_eq!(detail(s, &v1["id"]).await, v1_before);
    assert_eq!(fs::read(v1_request).unwrap(), v1_request_before);
    println!("P35 independent_v1={v1_before} independent_v2={v2}");
}

#[tokio::test]
async fn selected_v2_delivers_request_to_both_nodes_and_returns_saved_bot_identity() {
    let s = published_workflow_scenario().await;
    selected_v2_workflow(&s).await;
}

async fn install_selected_v2(s: &Scenario, bot_files: &[&str]) {
    let worker = api(s, "/api/scheduler/bots/edit", json!({"id":"worker"}), 200).await;
    for file in ["bot-1794846408546638600-12332-0.json", "bot-1794850150349270100-12332-3.json"].into_iter().chain(bot_files.iter().copied()) {
        let mut bot = source(&format!("meta-data/bots/{file}"));
        if bot.get("task_id").is_some() {
            bot["task_id"] = worker["content"]["task_id"].clone();
        }
        fs::write(s.config.scheduler.bot_directory.join(file), bot.to_string()).unwrap();
    }
    let mut map = source("meta-data/workflow-maps/create-bot-v2.json");
    for node in map["nodes"].as_object_mut().unwrap().values_mut() {
        node["zone"] = json!("node");
    }
    fs::write(s.config.scheduler.map_directory.join("create-bot-v2.json"), map.to_string()).unwrap();
}

async fn create_v2_target(s: &Scenario) -> Value {
    let tasks = api(s, "/api/tasks", json!({"name":"Independent V2 target","taskType":"normal","agent":"pi","chatName":"{chat.no}","model":"gpt-6-luna","thinking":"high","skill":null,"prompt":"Only report read-only CSV differences; never write invoices."}), 200).await;
    let target = tasks["tasks"].as_array().unwrap().iter().find(|t|t["name"] == "Independent V2 target").unwrap();
    let read = get_over_tcp(s.server.addr(), &format!("/api/tasks/{}", target["id"].as_str().unwrap())).await;
    assert_eq!(read.status, 200, "{}", read.body);
    let reread = serde_json::from_str::<Value>(&read.body).unwrap()["task"].clone();
    assert_eq!(reread, *target);
    reread
}

async fn selected_v2_workflow(s: &Scenario) -> Value {
    install_selected_v2(s, &[]).await;
    let target = create_v2_target(s).await;
    let request_path = s.data.path().join("v2-request.json");
    fs::write(&request_path, json!({"type":"task","ref":target["id"]}).to_string()).unwrap();
    s.herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":"v2-manager"},"native_cwd":s.data.path()}));
    let input = "Read-only CSV comparison; preserve the target Task and do not run it.";
    let run = common::launch_row(s.server.addr(), "/api/scheduler/maps/create-bot-v2.json/launch-preview", json!({"managerTaskId":s.manager_task,"zone":"manager","userInput":input,"fileInputs":[{"id":"request","path":request_path}]}), 200).await;
    run_v2_consumers(s, &run, &target, &request_path, input).await
}

async fn run_v2_consumers(s: &Scenario, run: &Value, target: &Value, request_path: &std::path::Path, input: &str) -> Value {
    let request = json!({"type":"task","ref":target["id"]});
    s.agent_body("v2-manager", "/api/workflow/manager/prepare_inputs", json!({"confirmed":true,"reason":"Review actual V2 target","fileInputs":[{"id":"request","path":request_path}]}), 200).await;
    let requirements_path = s.data.path().join("v2-requirements.md");
    let requirements = "# Confirmed V2 intent\nRead-only CSV differences. Never write invoices. No execution.\nBot creation permitted by isolated fixture; no Task.prompt optimization.\n";
    fs::write(&requirements_path, requirements).unwrap();
    let identity_path = s.data.path().join("created-bot.json");
    let identity = json!({"bot_id":"v2-result"});
    for node in ["align_requirements", "design_and_create"] {
        let session = format!("v2-{node}");
        s.herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":session},"native_cwd":s.data.path().join("node-zone"),"consume_named_files":true}));
        assert_eq!(s.dispatch("v2-manager", &[node]).await["results"][0]["status"], "running");
        let calls = s.herdr.calls();
        let prompt = common::prompt_body(calls.iter().rfind(|call| call["kind"] == "agent_prompt").unwrap());
        assert!(prompt.contains(&format!("[Run background / runInput]\n{input}\n[/Run background / runInput]")), "{prompt}");
        let before = detail(s, &run["id"]).await;
        let execution = &before["run"]["nodes"][node]["execution"];
        assert_eq!(execution["autoApproved"], false);
        assert_eq!(execution["approved"], false);
        let consumed = common::read_json_lines(&s.herdr.path().join("consumed.jsonl"));
        let files = &consumed.last().unwrap()["files"];
        let expected_inputs = if node == "align_requirements" {
            json!({"request":request.to_string()})
        } else {
            json!({"request":request.to_string(),"bot_requirements":requirements})
        };
        assert_eq!(*files, expected_inputs, "Each consumer receives its actual complete file inputs");
        let outputs = if node == "align_requirements" {
            json!([{"id":"bot_requirements","path":requirements_path}])
        } else {
            let bot = json!({"name":"Independent V2 Bot","visible":true,"when":"Read-only CSV comparison","description":"Arrange independent read-only comparison","input_rule":"Provide two explicitly readable CSV files","output_rule":"","task_id":target["id"]});
            api(s, "/api/scheduler/bots/save", json!({"id":"v2-result","content":bot.to_string(),"revision":null}), 200).await;
            let read = api(s, "/api/scheduler/bots/edit", json!({"id":"v2-result"}), 200).await;
            assert_eq!(read["content"], bot);
            let mut expected_bot = bot;
            expected_bot["id"] = json!("v2-result");
            assert_eq!(serde_json::from_str::<Value>(read["revision"]["original"].as_str().unwrap()).unwrap(), expected_bot);
            let target_read = get_over_tcp(s.server.addr(), &format!("/api/tasks/{}", target["id"].as_str().unwrap())).await;
            assert_eq!(target_read.status, 200);
            assert_eq!(serde_json::from_str::<Value>(&target_read.body).unwrap()["task"], *target);
            fs::write(&identity_path, identity.to_string()).unwrap();
            json!([{"id":"created_bot","path":identity_path}])
        };
        let report = s.agent_body(&session, "/api/workflow/node/report", json!({"body":"Independent V2 literal S1 delivery","canComplete":true,"outputs":outputs}), 200).await;
        assert_eq!(detail(s, &run["id"]).await["run"]["nodes"][node]["execution"]["approved"], false);
        let denied = s.agent_body("v2-manager", "/api/workflow/manager/complete", json!({"nodeId":node,"reason":"Report alone is not approval"}), 409).await;
        assert_eq!(denied["code"], "node-not-approved");
        approve_execution(s, &session).await;
        let approved = detail(s, &run["id"]).await;
        assert_eq!(approved["run"]["nodes"][node]["execution"]["approvalSource"], "manual");
        assert_eq!(approved["run"]["nodes"][node]["status"], "running");
        assert!(approved["reports"].as_array().unwrap().contains(&report["report"]));
        if node == "design_and_create" {
            assert_eq!(material(&report["report"], "created_bot"), identity);
        }
        s.agent_body("v2-manager", "/api/workflow/manager/complete", json!({"nodeId":node,"reason":"Accept V2 actual files and complete readback"}), 200).await;
    }
    s.agent_body("v2-manager", "/api/workflow/manager/finish", json!({}), 409).await;
    assert_eq!(detail(s, &run["id"]).await["run"]["status"], "running");
    s.agent_body("v2-manager", "/api/workflow/manager/finish", json!({"mapOutput":{"files":[{"id":"created_bot","path":identity_path}]}}), 200).await;
    let v2 = detail(s, &run["id"]).await;
    assert_eq!(v2["run"]["status"], "completed");
    assert_eq!(v2["run"]["mapOutput"]["files"], json!([{"id":"created_bot","path":identity_path}]));
    let delivered: Value = serde_json::from_slice(&fs::read(v2["run"]["mapOutput"]["files"][0]["path"].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(delivered, identity);
    let located = api(s, "/api/scheduler/bots/edit", json!({"id":delivered["bot_id"]}), 200).await;
    assert_eq!(located["content"]["task_id"], target["id"]);
    assert_eq!(serde_json::from_slice::<Value>(&fs::read(request_path).unwrap()).unwrap(), request);
    v2
}

// The shipped caller supplies a Task locator, not a replacement requirements
// file. Public Run state and real named-file consumers must retain both inputs.
#[tokio::test]
async fn create_migration_shipped_task_v2_delivers_created_task_and_nested_bot_identity() {
    let s = published_workflow_scenario().await;
    install_selected_v2(&s, &["bot-1793309187825217800-58200-2.json", "bot-1794855295140784100-12332-6.json"]).await;
    let mut map = source("meta-data/workflow-maps/create-task-v2.json");
    for node in map["nodes"].as_object_mut().unwrap().values_mut() {
        node["zone"] = json!("node");
    }
    map["nodes"]["create_bot_v2"]["manager_task_id"] = json!(s.manager_task);
    fs::write(s.config.scheduler.map_directory.join("create-task-v2.json"), map.to_string()).unwrap();

    let input = " \tRead-only CSV comparison; deliver a Task and its Bot without running either.\r\nNever write invoices.  ";
    s.herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":"task-v2-manager"},"native_cwd":s.data.path()}));
    let root = common::launch_row(s.server.addr(), "/api/scheduler/maps/create-task-v2.json/launch-preview", json!({"managerTaskId":s.manager_task,"zone":"manager","userInput":input}), 200).await;
    input_resolution::identity(&s, "task-v2-author");
    let launched = s.dispatch("task-v2-manager", &["create_task"]).await;
    assert_eq!(launched["results"][0]["status"], "running", "{launched}");
    assert_eq!(launched["snapshot"]["nodes"]["create_task"]["execution"]["inputs"], json!([]));
    assert_eq!(launched["snapshot"]["nodes"]["create_task"]["execution"]["autoApproved"], false);

    let target = create_v2_target(&s).await;
    let task_identity = json!({"task_id":target["id"]});
    let task_path = s.data.path().join("created-task.json");
    let request_path = s.data.path().join("v2-request.json");
    fs::write(&task_path, task_identity.to_string()).unwrap();
    fs::write(&request_path, json!({"type":"task","ref":task_identity["task_id"]}).to_string()).unwrap();
    approve_execution(&s, "task-v2-author").await;
    let produced = s.agent_body("task-v2-author", "/api/workflow/node/report", json!({"body":"Saved the Task and read back its actual identity","canComplete":true,"outputs":[{"id":"created_task","path":task_path},{"id":"request","path":request_path}]}), 200).await;
    assert_eq!(material(&produced["report"], "created_task"), task_identity);
    s.agent_body("task-v2-manager", "/api/workflow/manager/complete", json!({"nodeId":"create_task","reason":"Accept verified Task and its request"}), 200).await;

    input_resolution::identity(&s, "v2-manager");
    let nested = s.dispatch("task-v2-manager", &["create_bot_v2"]).await;
    assert_eq!(nested["results"][0]["status"], "running", "{nested}");
    let execution = &nested["snapshot"]["nodes"]["create_bot_v2"]["execution"];
    let child = detail(&s, &execution["childRunId"]).await;
    assert_eq!(child["run"]["parent"], json!({"runId":root["id"],"nodeId":"create_bot_v2","executionId":execution["id"]}));
    assert_eq!(child["run"]["mapInput"], json!({"runInput":input,"files":[{"id":"request","path":request_path}]}));
    let finished_child = run_v2_consumers(&s, &child["run"], &target, &request_path, input).await;
    let bot_output = finished_child["run"]["mapOutput"]["files"][0].clone();
    let waiting = detail(&s, &root["id"]).await;
    assert_eq!(waiting["run"]["nodes"]["create_bot_v2"]["status"], "running");
    assert_eq!(waiting["reports"], json!([produced["report"]]));

    approve_execution(&s, "v2-manager").await;
    let delivered = s.agent_body("v2-manager", "/api/workflow/node/report", json!({"body":"Deliver the finished child Run’s Bot","canComplete":true}), 200).await;
    assert_eq!(delivered["report"]["outputs"], json!([bot_output]));
    assert_eq!(material(&delivered["report"], "created_bot"), json!({"bot_id":"v2-result"}));
    s.agent_body("task-v2-manager", "/api/workflow/manager/complete", json!({"nodeId":"create_bot_v2","reason":"Accept the actual nested Bot"}), 200).await;
    let task_output = json!({"id":"created_task","path":task_path});
    s.agent_body("task-v2-manager", "/api/workflow/manager/finish", json!({"mapOutput":{"files":[task_output]}}), 409).await;
    let outputs = json!([task_output, bot_output]);
    s.agent_body("task-v2-manager", "/api/workflow/manager/finish", json!({"mapOutput":{"files":outputs}}), 200).await;
    let finished = detail(&s, &root["id"]).await;
    assert_eq!(finished["run"]["status"], "completed");
    assert_eq!(finished["run"]["mapOutput"]["files"], outputs);
}
