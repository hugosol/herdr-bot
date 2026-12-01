use super::*;

pub(super) const WRAPPER_FILE: &str = "create-bot-wrapper.json";
pub(super) const WRAPPER_GRAPH: &str = include_str!("../../../../fixtures/workflow-presets/create-bot-wrapper.json");
pub(super) const WRITERS: [(&str, &str); 4] = [
    ("write-bot-when", "Write the Bot selection guidance"),
    ("write-bot-plan-guide", "Write the Bot description"),
    ("write-bot-node-guide", "Write the Bot input summary"),
    ("write-bot-output-rule", "Write the Bot output summary"),
];

pub(super) async fn save_preset_bot(s: &Scenario, id: &str, mut bot: Value) {
    let addr = s.server.addr();
    let request = json!({"id":id,"content":bot.to_string(),"revision":null});
    let saved = post_json_over_tcp(addr, "/api/scheduler/bots/save", &request.to_string()).await;
    assert_eq!(saved.status, 200, "{id}: {}", saved.body);
    let read = post_json_over_tcp(addr, "/api/scheduler/bots/edit", &json!({"id":id}).to_string()).await;
    assert_eq!(read.status, 200, "{id}: {}", read.body);
    bot.as_object_mut().unwrap().entry("visible").or_insert(json!(true));
    assert_eq!(serde_json::from_str::<Value>(&read.body).unwrap()["content"], bot);
}

pub(super) async fn save_task_bots(s: &Scenario, roles: impl IntoIterator<Item = (&'static str, &'static str)>) {
    let worker = post_json_over_tcp(s.server.addr(), "/api/scheduler/bots/edit", r#"{"id":"worker"}"#).await;
    assert_eq!(worker.status, 200, "{}", worker.body);
    let worker: Value = serde_json::from_str(&worker.body).unwrap();
    let task = worker["content"]["task_id"].as_str().unwrap();
    for (id, when) in roles {
        save_preset_bot(s, id, json!({
            "name":id,"when":when,"description":"","input_rule":"","output_rule":"","task_id":task
        })).await;
    }
}

pub(super) async fn save_wrapper_workers(s: &Scenario) {
    save_task_bots(s, WRITERS.into_iter().chain([("optimize-prompt", "Polish the confirmed text without changing its meaning")])).await;
    for (id, script) in [("create-blank-bot", "create-blank-bot.ts"), ("save-created-bot-guides", "save-bot-guides.ts")] {
        save_preset_bot(s, id, json!({
            "name":id,"when":"","description":"","input_rule":"","output_rule":"","script":script
        })).await;
    }
}

pub(super) async fn save_wrapper_bot(s: &Scenario) {
    save_preset_bot(s, "create-bot-wrapper", json!({
        "name":"Wrap an existing target","when":"Create a Bot without changing its target",
        "description":"Compose and save four Bot fields","input_rule":"Existing target and authorized scope",
        "output_rule":"Saved Bot and handoff","map_file":WRAPPER_FILE
    })).await;
}

pub(super) async fn save_preset_graph(s: &Scenario, file: &str, fixture: &Value, order: &[&str]) -> Value {
    // The API edits existing Map files. Seed the first node before adding its Run bindings.
    let first = order[0];
    let mut seed_node = fixture["nodes"][first].clone();
    seed_node["input_rule"] = json!([]);
    let seed = json!({"title":fixture["title"],"description":fixture["description"],"nodes":{(first):seed_node}});
    fs::write(s.config.scheduler.map_directory.join(file), seed.to_string()).unwrap();

    let addr = s.server.addr();
    let endpoint = format!("/api/scheduler/maps/{file}");
    let inputs_endpoint = format!("{endpoint}/inputs");
    let draft = get_over_tcp(addr, &inputs_endpoint).await;
    assert_eq!(draft.status, 200, "{}", draft.body);
    let draft: Value = serde_json::from_str(&draft.body).unwrap();
    let mut rules = json!({"map_input_rule":fixture["map_input_rule"],"revision":draft["revision"]});
    if let Some(output) = fixture.get("map_output_rule") {
        rules["map_output_rule"] = output.clone();
    }
    let saved = post_json_over_tcp(addr, &inputs_endpoint, &rules.to_string()).await;
    assert_eq!(saved.status, 200, "{}", saved.body);

    for &id in order {
        let create = id != first;
        let draft = if create {
            get_over_tcp(addr, &format!("{endpoint}/nodes/new")).await
        } else {
            post_json_over_tcp(addr, &format!("{endpoint}/nodes/edit"), &json!({"id":id}).to_string()).await
        };
        assert_eq!(draft.status, 200, "{id}: {}", draft.body);
        let draft: Value = serde_json::from_str(&draft.body).unwrap();
        let request = json!({"id":id,"content":fixture["nodes"][id].to_string(),"revision":draft["revision"],"create":create});
        let saved = post_json_over_tcp(addr, &format!("{endpoint}/nodes/save"), &request.to_string()).await;
        assert_eq!(saved.status, 200, "{id}: {}", saved.body);
    }
    let read = get_over_tcp(addr, &endpoint).await;
    assert_eq!(read.status, 200, "{}", read.body);
    let graph: Value = serde_json::from_str(&read.body).unwrap();
    assert_eq!(&graph, fixture);
    graph
}

pub(super) fn assert_unreadable_material(body: &str) {
    let rejected: Value = serde_json::from_str(body).unwrap();
    let issues = rejected["issues"].as_array().unwrap();
    assert_eq!(issues.len(), 1, "{body}");
    assert_eq!(issues[0]["code"], "run-input-unreadable", "{body}");
    assert_eq!(issues[0]["inputId"], "materials", "{body}");
}

#[tokio::test]
async fn create_bot_wrapper_round_trips_complete_direct_material_interface() {
    let s = Scenario::new().await;
    save_wrapper_workers(&s).await;
    let fixture = serde_json::from_str(WRAPPER_GRAPH).unwrap();
    let definition = save_preset_graph(&s, WRAPPER_FILE, &fixture, &[
        "create_blank", "write_when", "write_plan_guide", "write_node_guide", "write_output_rule",
        "optimize_when", "optimize_plan_guide", "optimize_node_guide", "optimize_output_rule", "save_bot",
    ]).await;
    save_wrapper_bot(&s).await;

    let inputs: Vec<Value> = definition["map_input_rule"]["files"].as_array().unwrap().iter()
        .map(|input| json!({"id":input["id"],"required":input["required"]})).collect();
    assert_eq!(inputs, vec![json!({"id":"request","required":true}), json!({"id":"materials","required":false})]);
    assert_eq!(definition["map_output_rule"]["files"], json!([{"id":"saved"},{"id":"handoff"}]));
    let nodes = &definition["nodes"];
    assert_eq!(nodes.as_object().unwrap().len(), 10);
    assert_eq!(nodes["create_blank"]["bot_id"], "create-blank-bot");
    assert_eq!(nodes["create_blank"]["input_rule"], json!([
        {"id":"request","type":"run","run_file_ref":"request"},
        {"id":"materials","type":"run","run_file_ref":"materials"}
    ]));
    assert_eq!(nodes["create_blank"]["output_rule"], json!([{"id":"baseline"},{"id":"handoff"}]));
    let baseline = json!({"id":"baseline","type":"node","source_node_ref":"create_blank","node_output_ref":"baseline"});
    let mut final_inputs = vec![baseline.clone()];
    for (field, suffix) in [("when","when"),("description","plan_guide"),("input_rule","node_guide"),("output_rule","output_rule")] {
        let writer = format!("write_{suffix}");
        let optimizer = format!("optimize_{suffix}");
        assert_eq!(nodes[&writer]["bot_id"], format!("write-bot-{}", suffix.replace('_', "-")));
        assert_eq!(nodes[&writer]["input_rule"], json!([baseline.clone()]));
        assert_eq!(nodes[&writer]["blocked_by"], json!(["create_blank"]));
        assert_eq!(nodes[&writer]["auto_approved"], false);
        assert_eq!(nodes[&optimizer]["bot_id"], "optimize-prompt");
        assert_eq!(nodes[&optimizer]["input_rule"], json!([baseline.clone(),
            {"id":"text","type":"node","source_node_ref":writer,"node_output_ref":"text"},
            {"id":"handoff","type":"node","source_node_ref":writer,"node_output_ref":"handoff"}]));
        assert_eq!(nodes[&optimizer]["blocked_by"], json!([writer]));
        for id in [&writer, &optimizer] { assert_eq!(nodes[id]["output_rule"], json!([{"id":"text"},{"id":"handoff"}])); }
        final_inputs.push(json!({"id":format!("{field}_text"),"type":"node","source_node_ref":optimizer,"node_output_ref":"text"}));
    }
    assert_eq!(nodes["save_bot"]["bot_id"], "save-created-bot-guides");
    assert_eq!(nodes["save_bot"]["blocked_by"], json!(["optimize_when","optimize_plan_guide","optimize_node_guide","optimize_output_rule"]));
    assert_eq!(nodes["save_bot"]["input_rule"], json!(final_inputs));
    assert_eq!(nodes["save_bot"]["output_rule"], json!([{"id":"saved"},{"id":"handoff"}]));

    let request = s.data.path().join("request.md");
    fs::write(&request, "Target: normal Task invoice-review. Create a wrapper, not a Task. No reference materials.").unwrap();
    let addr = s.server.addr();
    let preflight = |inputs: Value| {
        let request = json!({"managerTaskId":s.manager_task,"zone":s.zone,"userInput":"Create only the authorized Bot","fileInputs":inputs});
        async move { post_json_over_tcp(addr, "/api/scheduler/maps/create-bot-wrapper.json/preflight", &request.to_string()).await }
    };
    for inputs in [json!([]), json!([{"id":"request","path":request}])] {
        let valid = preflight(inputs).await;
        assert_eq!(valid.status, 200, "{}", valid.body);
    }
    let missing = preflight(json!([{"id":"request","path":request},{"id":"materials","path":s.data.path().join("absent.md")}])).await;
    assert_eq!(missing.status, 400, "{}", missing.body);
    assert_unreadable_material(&missing.body);
    assert!(s.herdr.calls().is_empty(), "saving or preflighting definitions must not start business work");
}
