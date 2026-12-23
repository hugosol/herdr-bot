use super::*;
use std::sync::{Arc, atomic::{AtomicUsize, Ordering}};

#[tokio::test]
async fn variable_identity_is_not_lexical_or_content_equality() {
    let setup = SchedulerFixture::new();
    let mut map = setup.definition("Compare two files");
    map["variables"] = json!([{"id":"left"}, {"id":"right"}]);
    map["inputs"] = json!({
        "a":{"variable":"left","mode":"file","required":true},
        "b":{"variable":"right","mode":"file","required":true}
    });
    map["nodes"]["work"]["inputs"] = json!({"before":"left", "after":"right"});
    fs::write(&setup.map, map.to_string()).unwrap();
    let original = setup.fixture.path("dock/first.txt");
    let alias = setup.fixture.path("dock/alias.txt");
    let copy = setup.fixture.path("dock/copy.txt");
    fs::write(&original, "identical").unwrap();
    fs::hard_link(&original, &alias).unwrap();
    fs::copy(&original, &copy).unwrap();
    let server = setup.start().await;
    let preview = async |second: &Path| {
        let mut input = options(REQUEST);
        input["fileInputs"] = json!([{"id":"a","path":original}, {"id":"b","path":second}]);
        post_json_over_tcp(server.addr(), PREVIEW, &input.to_string()).await
    };
    for same_file in [&alias, &original] {
        let rejection = body(preview(same_file).await, 400);
        assert_eq!(rejection["issues"][0]["code"], "file-binding-conflict", "{rejection}");
    }
    body(preview(&copy).await, 200);
    drop(server);
    setup.fixture.close().await;
}

// Drive the real manager tools through the isolated loopback provider. No step
// writes the workflow document or advances a node outside its public interface.
async fn handoff_provider(fixture: &Fixture) -> TestServer {
    let step = Arc::new(AtomicUsize::new(0));
    let server = TestServer::start_app(Router::new().route("/v1/chat/completions", post(move || {
        let turn = step.fetch_add(1, Ordering::Relaxed);
        async move {
            let action = match turn {
                0 => Some(("run", json!({"action":"dispatch", "nodeId":"work"}))),
                2 | 5 => Some(("run", json!({"action":"complete", "nodeId":"work", "reason":"checked"}))),
                4 => Some(("collect", json!({}))),
                6 => Some(("run", json!({"action":"finish"}))),
                _ => None,
            };
            let (delta, reason) = match action {
                Some((name, args)) => (json!({"role":"assistant", "tool_calls":[{
                    "index":0, "id":format!("handoff_{turn}"), "type":"function",
                    "function":{"name":name,"arguments":args.to_string()}
                }]}), "tool_calls"),
                None => (json!({"role":"assistant", "content":format!("turn {turn} finished")}), "stop"),
            };
            ([("content-type", "text/event-stream")], format!("data: {}\n\ndata: [DONE]\n\n", json!({
                "id":format!("handoff_{turn}"), "object":"chat.completion.chunk", "created":1,
                "choices":[{"index":0,"delta":delta,"finish_reason":reason}],
            })))
        }
    }))).await;
    fixture.configure_model(&format!("http://{}/v1", server.addr()));
    server
}

#[tokio::test]
#[ignore = "requires HERDR_TEST_NATIVE_WORKFLOW pointing to the matching pi-babel native-workflow build"]
async fn real_file_variable_handoff() {
    let workflow = env::var("HERDR_TEST_NATIVE_WORKFLOW").unwrap();
    let host = HerdrFixture::new("durable-handoff");
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    fixture.append_local(&format!("core.agent.pi-durable.native_workflow.module = '{workflow}'"));
    let setup = SchedulerFixture::configured(fixture, source);
    prepare(&setup, &host, false, false);
    let mut map = setup.definition("Produce the two documents");
    map["variables"] = json!([
        {"id":"internal_brief", "default":{"text":"需求\r\nsecond line"}},
        {"id":"internal_plan", "description":"技术方案"}, {"id":"internal_notes"}
    ]);
    map["nodes"]["work"]["inputs"] = json!({"request":"internal_brief"});
    map["nodes"]["work"]["outputs"] = json!({"design":"internal_plan", "notes":"internal_notes"});
    map["outputs"] = json!({"published":"internal_plan"});
    fs::write(&setup.map, map.to_string()).unwrap();
    let _provider = handoff_provider(&setup.fixture).await;
    let (server, agent, owner) = launch(&setup, &host).await;
    let id = agent["agentId"].as_str().unwrap();
    let view = wait_for_view(&server, id, |v| message_texts(v).contains(&"turn 1 finished")).await;
    let node = &view["workflow"]["calls"][0]["nodes"][0];
    assert_eq!(node["status"], "launched", "{}", view["tools"]);
    let material = node["files"][0]["path"].as_str().unwrap();
    assert_eq!(fs::read_to_string(material).unwrap(), "需求\r\nsecond line");
    let instructions = host.calls().into_iter().find(|call| call["kind"] == "connect_input").unwrap();
    let text = instructions["input"].as_str().unwrap();
    assert!(text.contains("技术方案") && text.contains("design") && text.contains("notes"), "{text}");
    assert!(!text.contains("internal_plan") && !text.contains("internal_brief"));
    let registration = &read_json_lines(&host.path().join("agent-registrations.jsonl"))[0];
    let auth = AgentCredentials { agent_id: registration["agentId"].as_str().unwrap().into(), token: registration["token"].as_str().unwrap().into() };
    let approval = json!({"agentId":auth.agent_id,"executionId":node["attemptId"],"source":"auto"});
    body(auth.request(server.addr(), "POST", "/api/workflow/node/approve", Some(&approval.to_string())).await, 200);
    let report = async |body: &str, outputs: Value| {
        let payload = json!({"agentId":auth.agent_id,"body":body,"canComplete":true,"outputs":outputs});
        auth.request(server.addr(), "POST", "/api/workflow/node/report", Some(&payload.to_string())).await
    };
    let first = setup.fixture.path("dock/draft.txt");
    let revised = setup.fixture.path("dock/final.txt");
    let notes = setup.fixture.path("dock/notes.txt");
    for file in [&first, &revised, &notes] { fs::write(file, "same contents, independent files").unwrap(); }
    let invalid = report("typo", json!([{"id":"wrong","path":first}])).await;
    assert!(invalid.body.contains("report-output-unknown"), "{}", invalid.body);
    let partial = body(report("draft", json!([{"id":"design","path":first}])).await, 200);
    assert_eq!(partial["received"], json!(["design"]));
    assert_eq!(partial["missing"], json!(["notes"]));
    let blocked = wait_for_view(&server, id, |v| message_texts(v).contains(&"turn 3 finished")).await;
    let pending = &blocked["workflow"]["calls"][0];
    assert_eq!(pending["bindings"].as_array().unwrap().len(), 1, "{pending}");
    assert!(blocked["tools"].as_array().unwrap().iter().any(|tool| tool["isError"] == true && tool.to_string().contains("notes")), "{}", blocked["tools"]);
    let complete = body(report("corrected", json!([{"id":"notes","path":notes},{"id":"design","path":revised}])).await, 200);
    assert_eq!(complete["missing"], json!([]));
    let done = wait_for_view(&server, id, |v| v["workflow"]["calls"][0]["status"] == "finished" || message_texts(v).contains(&"turn 7 finished")).await;
    let call = &done["workflow"]["calls"][0];
    assert_eq!(call["status"], "finished", "{}", done["tools"]);
    assert_eq!(call["outputs"], json!([{"id":"published","path":revised}]));
    assert_eq!(call["bindings"].as_array().unwrap().len(), 3);
    release(server, agent, owner).await;
}
