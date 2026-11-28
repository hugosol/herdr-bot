use super::*;
use super::create_bot_wrapper::{
    WRAPPER_FILE, WRAPPER_GRAPH, assert_unreadable_material, save_preset_graph, save_task_bots,
    save_wrapper_bot, save_wrapper_workers,
};

#[tokio::test]
async fn outer_create_round_trips_task_then_wrapper_handoffs() {
    let s = Scenario::new().await;
    save_wrapper_workers(&s).await;
    save_task_bots(&s, [
        ("create-task", "Create a normal Task from the Run request"),
        ("optimize-bot", "Optimize the delivered Bot and its Task prompt"),
    ]).await;
    fs::write(s.config.scheduler.map_directory.join(WRAPPER_FILE), WRAPPER_GRAPH).unwrap();
    save_wrapper_bot(&s).await;

    let file = "outer-create.json";
    let mut fixture: Value = serde_json::from_str(include_str!("../../../../fixtures/workflow-presets/outer-create.json")).unwrap();
    fixture["nodes"]["wrap_bot"]["manager_task_id"] = json!(s.manager_task);
    let graph = save_preset_graph(&s, file, &fixture, &["w1", "w2", "wrap_bot", "optimize_bot"]).await;
    let nodes = &graph["nodes"];
    assert_eq!(nodes.as_object().unwrap().len(), 4);
    assert_eq!(graph["map_input_rule"]["files"][0]["id"], "materials");
    assert_eq!(graph["map_input_rule"]["files"][0]["required"], false);
    assert_eq!(nodes["w1"]["bot_id"], "create-task");
    assert_eq!(nodes["w1"]["input_rule"], json!([
        {"id":"materials","type":"run","run_file_ref":"materials"}
    ]));
    assert_eq!(nodes["w2"]["bot_id"], "optimize-prompt");
    assert_eq!(nodes["w2"]["blocked_by"], json!(["w1"]));
    assert_eq!(nodes["w2"]["input_rule"], json!([
        {"id":"task_created","type":"node","source_node_ref":"w1","node_output_ref":"handoff"}
    ]));
    assert_eq!(nodes["wrap_bot"]["bot_id"], "create-bot-wrapper");
    assert_eq!(nodes["wrap_bot"]["manager_task_id"], s.manager_task);
    assert_eq!(nodes["wrap_bot"]["blocked_by"], json!(["w2"]));
    assert_eq!(nodes["wrap_bot"]["input_rule"], json!([
        {"id":"request","type":"node","source_node_ref":"w2","node_output_ref":"handoff"},
        {"id":"materials","type":"run","run_file_ref":"materials"}
    ]));
    assert_eq!(nodes["wrap_bot"]["output_rule"], json!([{"id":"saved"},{"id":"handoff"}]));
    assert_eq!(nodes["optimize_bot"]["bot_id"], "optimize-bot");
    assert_eq!(nodes["optimize_bot"]["blocked_by"], json!(["wrap_bot"]));
    assert_eq!(nodes["optimize_bot"]["input_rule"], json!([
        {"id":"bot_saved","type":"node","source_node_ref":"wrap_bot","node_output_ref":"saved"},
        {"id":"bot_handoff","type":"node","source_node_ref":"wrap_bot","node_output_ref":"handoff"},
        {"id":"materials","type":"run","run_file_ref":"materials"}
    ]));

    let material = s.data.path().join("reference.txt");
    fs::write(&material, "Explicit resource limitation: read-only invoice review.").unwrap();
    let addr = s.server.addr();
    let preflight = |inputs: Value| {
        let request = json!({"managerTaskId":s.manager_task,"zone":s.zone,"userInput":"Create an invoice review Task then wrap it","fileInputs":inputs});
        async move { post_json_over_tcp(addr, &format!("/api/scheduler/maps/{file}/preflight"), &request.to_string()).await }
    };
    for inputs in [json!([]), json!([{"id":"materials","path":material}])] {
        let response = preflight(inputs).await;
        assert_eq!(response.status, 200, "{}", response.body);
    }
    fs::remove_file(&material).unwrap();
    let rejected = preflight(json!([{"id":"materials","path":material}])).await;
    assert_eq!(rejected.status, 400, "{}", rejected.body);
    assert_unreadable_material(&rejected.body);
    assert!(s.herdr.calls().is_empty(), "saving or preflighting definitions must not start business work");
}
