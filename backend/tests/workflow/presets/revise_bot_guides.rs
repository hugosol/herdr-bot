use super::*;
use super::create_bot_wrapper::{WRITERS, assert_unreadable_material, save_preset_bot, save_preset_graph, save_task_bots};

#[tokio::test]
async fn revise_bot_guides_round_trips_four_independent_field_bindings() {
    let s = Scenario::new().await;
    let file = "revise-bot-guides.json";
    let fixture = serde_json::from_str(include_str!("../../../../fixtures/workflow-presets/revise-bot-guides.json")).unwrap();
    save_task_bots(&s, WRITERS.into_iter().chain([
        ("prepare-bot-revision", "Read the existing Bot and prepare a baseline without changing it"),
        ("replace-text", "Save the four confirmed fields against the baseline revision"),
    ])).await;
    let definition = save_preset_graph(&s, file, &fixture, &["w1", "w2", "w3", "w4", "w6", "w5"]).await;
    save_preset_bot(&s, "revise-bot-guides", json!({
        "name":"Revise an existing Bot","when":"Revise four fields without changing the target",
        "description":"Use a shared baseline and confirm each field separately","input_rule":"Existing Bot ID and authorized revision",
        "output_rule":"Saved Bot and handoff","map_file":file
    })).await;
    // Material guidance is editable; this contract fixes identities and requiredness.
    let inputs: Vec<Value> = definition["map_input_rule"]["files"].as_array().unwrap().iter()
        .map(|input| json!({"id":input["id"],"required":input["required"]})).collect();
    assert_eq!(inputs, vec![json!({"id":"request","required":true}), json!({"id":"materials","required":false})]);
    assert_eq!(definition["nodes"].as_object().unwrap().len(), 6);
    assert_eq!(definition["nodes"]["w1"]["bot_id"], "prepare-bot-revision");
    assert_eq!(definition["nodes"]["w1"]["input_rule"], json!([
        {"id":"request","type":"run","run_file_ref":"request"},
        {"id":"materials","type":"run","run_file_ref":"materials"}
    ]));
    assert_eq!(definition["nodes"]["w1"]["output_rule"], json!([{"id":"baseline"},{"id":"handoff"}]));
    let baseline = json!({"id":"baseline","type":"node","source_node_ref":"w1","node_output_ref":"baseline"});
    let mut final_inputs = vec![baseline.clone()];
    for (id, field, bot) in [("w2","when","write-bot-when"),("w3","description","write-bot-plan-guide"),("w4","input_rule","write-bot-node-guide"),("w6","output_rule","write-bot-output-rule")] {
        let node = &definition["nodes"][id];
        assert_eq!(node["bot_id"], bot);
        assert_eq!(node["input_rule"], json!([baseline.clone()]));
        assert_eq!(node["blocked_by"], json!(["w1"]));
        assert_eq!(node["auto_approved"], false);
        assert_eq!(node["output_rule"], json!([{"id":"text"},{"id":"handoff"}]));
        for role in ["text","handoff"] {
            final_inputs.push(json!({"id":format!("{field}_{role}"),"type":"node","source_node_ref":id,"node_output_ref":role}));
        }
    }
    assert_eq!(definition["nodes"]["w5"]["bot_id"], "replace-text");
    assert_eq!(definition["nodes"]["w5"]["blocked_by"], json!(["w2","w3","w4","w6"]));
    assert_eq!(definition["nodes"]["w5"]["input_rule"], json!(final_inputs));
    assert_eq!(definition["nodes"]["w5"]["output_rule"], json!([{"id":"saved"},{"id":"handoff"}]));

    let request = s.data.path().join("revision-request.md");
    let material = s.data.path().join("reference.md");
    fs::write(&request, "Revise existing Bot worker only. Keep its Task unchanged. No reference material required.").unwrap();
    fs::write(&material, "Preserve the original authorization boundary.").unwrap();
    let addr = s.server.addr();
    let preflight = |inputs: Value| {
        let request = json!({"managerTaskId":s.manager_task,"zone":s.zone,"userInput":"Revise capability summaries, not the target","fileInputs":inputs});
        async move { post_json_over_tcp(addr, &format!("/api/scheduler/maps/{file}/preflight"), &request.to_string()).await }
    };
    for inputs in [json!([]), json!([{"id":"request","path":request}]), json!([{"id":"request","path":request},{"id":"materials","path":material}])] {
        let response = preflight(inputs).await;
        assert_eq!(response.status, 200, "{}", response.body);
    }
    let missing = preflight(json!([{"id":"request","path":request},{"id":"materials","path":s.data.path().join("missing.md")}])).await;
    assert_eq!(missing.status, 400, "{}", missing.body);
    assert_unreadable_material(&missing.body);
    assert!(s.herdr.calls().is_empty(), "saving or preflighting definitions must not start business work");
}
