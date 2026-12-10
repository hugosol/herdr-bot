use super::*;
use super::history_resume::Backend;

fn body(response: super::super::common::HttpResponse, status: u16) -> Value {
    assert_eq!(response.status, status, "{}", response.body);
    serde_json::from_str(&response.body).unwrap()
}

async fn pending(server: &Backend, id: &str, confirmation_id: &str) -> Value {
    timeout(WAIT, async {
        loop {
            let snapshot = body(get_over_tcp(server.addr(), &format!("{CREATE}/{id}")).await, 200);
            if let Some(item) = snapshot["confirmations"].as_array().and_then(|items| items.iter().find(|item| item["confirmationId"] == confirmation_id)) {
                return item.clone();
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.unwrap_or_else(|_| panic!("confirmation was not exposed: {confirmation_id}"))
}

#[tokio::test]
async fn native_approval_routes_only_to_current_run_and_correlates_replies() {
    // Drive the public HTTP API against an owned pipe peer. Native decision
    // persistence and effects are exercised by the browser candidate case.
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    let driver = fixture.path("pi-durable/cli.mjs");
    fs::create_dir_all(driver.parent().unwrap()).unwrap();
    fs::write(driver, r#"
        import { appendFileSync, writeFileSync } from 'node:fs';
        import { createInterface } from 'node:readline';
        const lines = createInterface({ input: process.stdin })[Symbol.asyncIterator]();
        const { chatId, runId, database, nativeWorkflow, conversationId = 1 } = JSON.parse((await lines.next()).value);
        const send = frame => process.stdout.write(JSON.stringify({ chatId, runId, ...frame }) + '\n');
        writeFileSync(database, 'owned pipe fixture');
        send({ type: 'ready', pid: process.pid, conversationId });
        if (nativeWorkflow) send({ type: 'nativeProjection', calls: [], confirmations: [
          { confirmationId: 'approval:17', title: 'Fixture approval', message: 'Map and request', expiresAt: null, replaySafe: true },
        ] });
        const operation = (operationId, operation) => send({ type: 'operation', operationId, conversationId, operation });
        if (nativeWorkflow) operation('load-root', { type: 'nativeLoadMap', map: 'root.json' });
        for await (const line of lines) {
          const frame = JSON.parse(line);
          const { type, commandId, confirmationId, approved, parameters, operationId, value } = frame;
          if (type === 'operationResult') {
            writeFileSync(`${operationId}.json`, JSON.stringify(frame));
            if (operationId === 'load-root' && frame.ok) operation('resolve-child', {
              type: 'nativeResolveNode', parent: { callId: 'root', nodeId: 'child', attemptId: 'attempt' },
              map: 'root.json', target: value.nodes.child.target, request: 'Dispatch request', dependencies: [],
            });
            if (operationId === 'resolve-child' && frame.ok) operation('load-child', { type: 'nativeLoadMap', map: value.map });
            if (operationId === 'load-child') operation('legacy-rejected', { type: 'registerMap', callId: 'root', planId: 'plan' });
            continue;
          }
          if (type !== 'approval' || confirmationId !== 'approval:17' || !Number.isSafeInteger(commandId)) throw new Error('unexpected command');
          const rejected = parameters?.invalid === true;
          appendFileSync('approval-answers', JSON.stringify({ approved, ...(parameters === undefined ? {} : { parameters }) }) + '\n');
          const accepted = approved === true && !rejected;
          send({ type: 'approvalAnswered', commandId, accepted: !accepted, runId: 'retired-run' });
          send({ type: 'approvalAnswered', commandId: commandId + 100, accepted: !accepted });
          send({ type: 'approvalAnswered', commandId, accepted, ...(rejected ? { error: { code: 'durable-approval-refused', message: 'invalid parameters' } } : {}) });
          if (accepted) send({ type: 'nativeProjection', calls: [], confirmations: [] });
        }
    "#).unwrap();
    let config_file = fixture.path("local/override.toml");
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let quote = |path: &Path| toml::Value::String(path.to_str().unwrap().into()).to_string();
    let base = fs::read_to_string(&config_file).unwrap().replace(&quote(project), &quote(fixture.root.path()));
    fs::write(&config_file, format!("{base}\ncore.chat.pi-durable.native_workflow = {{ module = '../pi-durable/cli.mjs' }}\n")).unwrap();
    let config = Config::load(&source).unwrap();
    fs::create_dir_all(&config.scheduler.map_directory).unwrap();
    fs::create_dir_all(&config.scheduler.bot_directory).unwrap();
    fs::write(config.scheduler.map_directory.join("root.json"), json!({
        "title":"Root", "description":"", "map_output_rule":{"files":[{"id":"final"}]}, "nodes":{
            "child":{"title":"Child","bot_id":"child-bot","manager_task_id":"manager","input":"Frozen child brief","zone":"runtime-zone","blocked_by":[],
                "auto_approved":false,"output_rule":[{"id":"artifact"}]},
            "unreached":{"title":"Unreached","bot_id":"missing-bot","input":"","zone":"runtime-zone","blocked_by":["child"]}
        }
    }).to_string()).unwrap();
    fs::write(config.scheduler.bot_directory.join("child-bot.json"), json!({"id":"child-bot","name":"Child Bot",
        "when":"","description":"","input_rule":"","output_rule":"","map_file":"missing-child.json"}).to_string()).unwrap();
    fs::create_dir_all(fixture.path("meta-data")).unwrap();
    fs::write(fixture.path("meta-data/task-options.toml"), include_str!("../../../meta-data/task-options.toml")
        .replace("openai-codex/gpt-6.2-sol", "fixture/mechanical")).unwrap();
    fs::write(fixture.path("meta-data/tasks.json"), json!({"tasks":[
        {"id":"chief-bot","name":"Chief","chatName":"Chief",
            "agent":"pi-durable","taskType":"chief","model":"gpt-6.2-sol","thinking":"medium","skill":null,"prompt":""},
        {"id":"manager","name":"Manager","chatName":"Manager",
            "agent":"pi-durable","taskType":"manager","model":"gpt-6.2-sol","thinking":"medium","skill":null,"prompt":"Controlled workflow test"}]}).to_string()).unwrap();
    let server = Backend::start(&fixture, &source).await;
    body(post_json_over_tcp(server.addr(), "/api/zones", &json!({"id":"runtime-zone","path":fixture.path("zone")}).to_string()).await, 200);
    let direct = body(post_json_over_tcp(server.addr(), CREATE, r#"{"zoneId":"runtime-zone","name":"Direct","model":"fixture/mechanical"}"#).await, 201);
    let direct_id = direct["chatId"].as_str().unwrap();
    let direct_process = OwnedNode::open(&direct);
    assert!(body(get_over_tcp(server.addr(), &format!("{CREATE}/{direct_id}")).await, 200).get("confirmations").is_none());
    body(post_json_over_tcp(server.addr(), &format!("{CREATE}/{direct_id}/release"), &json!({"runId":direct["runId"]}).to_string()).await, 200);
    direct_process.assert_exited().await;

    let chief = body(post_json_over_tcp(server.addr(), CREATE, r#"{"taskId":"chief-bot","zoneId":"runtime-zone","purpose":"chief"}"#).await, 201);
    let id = chief["chatId"].as_str().unwrap();
    let process = OwnedNode::open(&chief);
    assert_eq!(pending(&server, id, "approval:17").await, json!({"confirmationId":"approval:17","title":"Fixture approval",
        "message":"Map and request","expiresAt":null,"replaySafe":true}));
    let files = timeout(WAIT, async {
        let paths = ["load-root", "resolve-child", "load-child", "legacy-rejected"].map(|name| fixture.path(&format!("zone/{name}.json")));
        loop {
            if let Some(results) = paths.iter().map(|path| fs::read(path).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok()))
                .collect::<Option<Vec<_>>>() { return results; }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.expect("native host operation replies");
    assert_eq!(files[0]["value"]["outputs"], json!(["final"]));
    let nodes = &files[0]["value"]["nodes"];
    assert_eq!(nodes["child"]["request"], "Frozen child brief");
    assert_eq!(nodes["child"]["approval"], "manual");
    assert_eq!(nodes["child"]["outputs"], json!(["artifact"]));
    assert_eq!(nodes["unreached"]["dependsOn"], json!(["child"]));
    let child_target = &files[1]["value"];
    assert_eq!(child_target["kind"].as_str(), Some("map"));
    assert_eq!(child_target["map"].as_str(), Some("missing-child.json"));
    assert_eq!(child_target["zoneId"].as_str(), Some("runtime-zone"));
    assert_eq!(child_target["model"], json!({"provider":"fixture","modelId":"mechanical"}));
    assert_eq!(child_target["thinkingLevel"].as_str(), Some("medium"));
    assert!(child_target["instructions"].as_str().unwrap().contains("Controlled workflow test"));
    assert_eq!(fs::canonicalize(child_target["cwd"].as_str().unwrap()).unwrap(), fs::canonicalize(fixture.path("zone")).unwrap());
    assert_eq!(files[2]["ok"], false);
    assert!(files[2]["error"]["message"].as_str().unwrap().contains("missing-child.json"));
    assert_eq!(files[3]["error"]["code"], "orchestrate-operation-invalid");
    let url = format!("{CREATE}/{id}/confirm");
    let answer = |run: &Value, approved| json!({"runId":run,"confirmationId":"approval:17","approved":approved}).to_string();
    let answer_with = |run: &Value, approved, parameters: Value| json!({"runId":run,"confirmationId":"approval:17","approved":approved,"parameters":parameters}).to_string();
    assert_eq!(body(post_json_over_tcp(server.addr(), &url, &answer(&json!("wrong-run"), false)).await, 409)["code"], "orchestrate-run-mismatch");
    let answers = fixture.path("zone/approval-answers");
    assert!(!answers.exists());
    assert_eq!(body(post_json_over_tcp(server.addr(), &url, &answer_with(&chief["runId"], true, json!({"invalid":true}))).await, 400)["code"], "orchestrate-parameter-invalid");
    let parameters = json!({"clone":{"github_url":"https://github.com/example/repo"}});
    assert_eq!(body(post_json_over_tcp(server.addr(), &url, &answer_with(&chief["runId"], true, parameters)).await, 200),
        json!({"chatId":id,"runId":chief["runId"],"confirmationId":"approval:17","approved":true}));
    assert_eq!(body(post_json_over_tcp(server.addr(), &url, &answer(&chief["runId"], true)).await, 200),
        json!({"chatId":id,"runId":chief["runId"],"confirmationId":"approval:17","approved":true}));
    assert_eq!(body(post_json_over_tcp(server.addr(), &url, &answer(&chief["runId"], false)).await, 409)["code"], "orchestrate-approval-unavailable");
    let lines = fs::read_to_string(answers).unwrap().lines().map(|line| serde_json::from_str::<Value>(line).unwrap()).collect::<Vec<_>>();
    assert_eq!(lines, vec![
        json!({"approved":true,"parameters":{"invalid":true}}),
        json!({"approved":true,"parameters":{"clone":{"github_url":"https://github.com/example/repo"}}}),
        json!({"approved":true}),
        json!({"approved":false}),
    ]);
    assert_eq!(body(get_over_tcp(server.addr(), &format!("{CREATE}/{id}")).await, 200)["confirmations"], json!([]));
    body(post_json_over_tcp(server.addr(), &format!("{CREATE}/{id}/release"), &json!({"runId":chief["runId"]}).to_string()).await, 200);
    process.assert_exited().await;
    drop(server);

    fs::write(config_file, base).unwrap();
    let legacy = Backend::start(&fixture, &source).await;
    assert_eq!(body(post_json_over_tcp(legacy.addr(), &format!("{CREATE}/{id}/resume"), "{}").await, 409)["code"], "workflow-incompatible");
    drop(legacy);
    fixture.close();
}
