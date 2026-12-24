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
async fn native_delegation_commit_and_read_only_receipts_survive_chief_release() {
    let fixture = Fixture::new();
    let source = fixture.native_driver(r#"
        import { readFileSync, writeFileSync } from 'node:fs';
        import { createInterface } from 'node:readline';
        const lines = createInterface({ input: process.stdin })[Symbol.asyncIterator]();
        const init = JSON.parse((await lines.next()).value);
        const { agentId, runId, database } = init;
        const send = frame => process.stdout.write(JSON.stringify({ agentId, runId, ...frame }) + '\n');
        const receipt = ({ commandId, requestId, confirmationId }) => {
          const decisions = JSON.parse(readFileSync(database, 'utf8'));
          const match = decisions.find(d => d.requestId === requestId && d.confirmationId === confirmationId);
          send({ type: 'approvalAnswered', commandId, accepted: !!match, ...(match ? { approved: match.approved }
            : { error: { code: 'launch-pending', message: 'pending' } }) });
        };
        if (process.argv[2] === '--delegation-receipt') {
          receipt(init);
        } else {
          writeFileSync(database, '[]');
          send({ type: 'ready', pid: process.pid, conversationId: 1 });
          send({ type: 'nativeProjection', calls: [], confirmations: [
            { confirmationId: 'map', delegation: { kind: 'map' } }, { confirmationId: 'task', delegation: { kind: 'task' } },
          ] });
          for await (const line of lines) {
            const frame = JSON.parse(line);
            const { type, commandId, selection } = frame;
            if (type === 'delegationReceipt') { receipt(frame); continue; }
            if (type === 'approval' || selection?.expectedMapSource === 'no-receipt') {
              send({ type: 'approvalAnswered', commandId, accepted: true });
              continue;
            }
            if (type !== 'delegationDecision') throw new Error('unexpected command');
            if (selection?.expectedMapSource === 'old' || selection?.dock === 'missing') {
              const code = selection.dock === 'missing' ? 'console-parameter-invalid' : 'launch-preview-stale';
              send({ type: 'approvalAnswered', commandId, accepted: false, error: { code, message: 'invalid settings' } });
              continue;
            }
            const decisions = JSON.parse(readFileSync(database, 'utf8'));
            decisions.push(frame);
            writeFileSync(database, JSON.stringify(decisions));
            receipt(frame);
          }
        }
    "#);
    fs::create_dir_all(fixture.path("meta-data")).unwrap();
    fs::write(fixture.path("meta-data/task-options.toml"), include_str!("../../../meta-data/task-options.toml")
        .replace("openai-codex/gpt-6.2-sol", "fixture/mechanical")).unwrap();
    fs::write(fixture.path("meta-data/tasks.json"), json!({"tasks":[{"id":"chief-bot","name":"Chief",
        "harness":"pi-durable","taskType":"chief","model":"gpt-6.2-sol","thinking":"medium","skill":null,"prompt":""}]}).to_string()).unwrap();
    let server = Backend::start(&fixture, &source).await;
    let addr = server.addr();
    body(post_json_over_tcp(addr, "/api/docks", &json!({"id":"runtime-dock","path":fixture.path("dock")}).to_string()).await, 200);
    let chief = body(post_json_over_tcp(addr, CREATE, r#"{"taskId":"chief-bot","dockId":"runtime-dock","purpose":"chief"}"#).await, 201);
    let id = chief["agentId"].as_str().unwrap();
    let run = chief["runId"].as_str().unwrap();
    let process = OwnedNode::open(&chief);
    pending(&server, id, "map").await;
    let old = json!({"runId":run,"confirmationId":"map","approved":true});
    assert_eq!(body(post_json_over_tcp(addr, &format!("{CREATE}/{id}/confirm"), &old.to_string()).await, 409)["code"], "console-approval-unavailable");
    let map = "0123456789abcdef0123456789abcdef";
    let task = "abcdef0123456789abcdef0123456789";
    let commit = |request: &str| format!("/api/workflow/launches/{request}/commit");
    let query = |request: &str, confirmation: &str| format!("/api/workflow/launches/{request}?agentId={id}&runId={run}&confirmationId={confirmation}");
    let mut answer = json!({"agentId":id,"runId":run,"confirmationId":"map","approved":true});
    assert_eq!(body(post_json_over_tcp(addr, &commit(map), &answer.to_string()).await, 400)["code"], "console-parameter-invalid");
    answer["selection"] = json!({"kind":"map","mapFile":"example.json","expectedMapSource":"old","managerTaskId":"manager","dock":"runtime-dock","userInput":"operator"});
    answer["runId"] = json!("wrong-run");
    assert_eq!(body(post_json_over_tcp(addr, &commit(map), &answer.to_string()).await, 409)["code"], "console-run-mismatch");
    answer["runId"] = json!(run);
    assert_eq!(body(post_json_over_tcp(addr, &commit(map), &answer.to_string()).await, 409)["code"], "launch-preview-stale");
    assert_eq!(body(get_over_tcp(addr, &query(map, "map")).await, 409)["code"], "launch-pending");
    let uncertain = "11111111111111111111111111111111";
    answer["selection"]["expectedMapSource"] = json!("no-receipt");
    assert_eq!(body(post_json_over_tcp(addr, &commit(uncertain), &answer.to_string()).await, 409)["code"], "launch-unknown");
    answer["selection"]["expectedMapSource"] = json!("current");
    answer["selection"]["dock"] = json!("missing");
    assert_eq!(body(post_json_over_tcp(addr, &commit(map), &answer.to_string()).await, 400)["code"], "console-parameter-invalid");
    answer["selection"]["dock"] = json!("runtime-dock");
    let approved = json!({"kind":"delegation","requestId":map,"confirmationId":"map","approved":true});
    assert_eq!(body(post_json_over_tcp(addr, &commit(map), &answer.to_string()).await, 200), approved);
    assert_eq!(body(get_over_tcp(addr, &query(map, "map")).await, 200), approved);
    let refusal = json!({"agentId":id,"runId":run,"confirmationId":"task","approved":false,"feedback":"change scope"});
    let refused = json!({"kind":"delegation","requestId":task,"confirmationId":"task","approved":false});
    assert_eq!(body(post_json_over_tcp(addr, &commit(task), &refusal.to_string()).await, 200), refused);
    let current = body(get_over_tcp(addr, "/api/chief").await, 200);
    body(post_json_over_tcp(addr, "/api/chief/release", &json!({"claimId":current["current"]["claimId"]}).to_string()).await, 200);
    assert_eq!(body(post_json_over_tcp(addr, &commit(task), &refusal.to_string()).await, 409)["code"], "chief-not-current");
    assert_eq!(body(get_over_tcp(addr, &query(task, "task")).await, 200), refused);
    body(post_json_over_tcp(addr, &format!("{CREATE}/{id}/release"), &json!({"runId":run}).to_string()).await, 200);
    process.assert_exited().await;
    assert_eq!(body(get_over_tcp(addr, &query(task, "task")).await, 200), refused);
    assert_eq!(body(get_over_tcp(addr, &query(task, "map")).await, 409)["code"], "launch-pending");
    let saved: Vec<Value> = serde_json::from_slice(&fs::read(fixture.durable_root().join(id).join("conversation.sqlite")).unwrap()).unwrap();
    assert_eq!(saved.len(), 2);
    assert_eq!(saved[0]["selection"], answer["selection"]);
    assert_eq!(saved[1]["feedback"], "change scope");
    assert!(saved[1].get("selection").is_none());
    drop(server);
    fixture.close().await;
}

#[tokio::test]
async fn native_approval_routes_only_to_current_run_and_correlates_replies() {
    // Drive the public HTTP API against an owned pipe peer. Native decision
    // persistence and effects are exercised by the browser candidate case.
    let fixture = Fixture::new();
    let source = fixture.native_driver(r#"
        import { appendFileSync, writeFileSync } from 'node:fs';
        import { createInterface } from 'node:readline';
        const lines = createInterface({ input: process.stdin })[Symbol.asyncIterator]();
        const { agentId, runId, database, nativeWorkflow, conversationId = 1 } = JSON.parse((await lines.next()).value);
        const send = frame => process.stdout.write(JSON.stringify({ agentId, runId, ...frame }) + '\n');
        writeFileSync(database, 'owned pipe fixture');
        send({ type: 'ready', pid: process.pid, conversationId });
        if (nativeWorkflow) send({ type: 'nativeProjection', calls: [], confirmations: [
          { confirmationId: 'approval:17', title: 'Fixture approval', message: 'Map and request', expiresAt: null, replaySafe: true,
            form: { inputs: [{id:'github_url', mode:'text', required:true}] } },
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
              map: 'root.json', target: value.nodes.child.target, request: 'Dispatch request', files: [],
            });
            if (operationId === 'resolve-child' && frame.ok) operation('load-child', { type: 'nativeLoadMap', map: value.map });
            if (operationId === 'load-child') operation('load-missing', { type: 'nativeLoadMap', map: 'missing-child.json' });
            if (operationId === 'load-missing') operation('legacy-rejected', { type: 'registerMap', callId: 'root', planId: 'plan' });
            continue;
          }
          if (type !== 'approval' || confirmationId !== 'approval:17' || !Number.isSafeInteger(commandId)) throw new Error('unexpected command');
          const rejected = Object.keys(parameters ?? {}).some(name => name !== 'github_url');
          appendFileSync('approval-answers', JSON.stringify({ approved, ...(parameters === undefined ? {} : { parameters }) }) + '\n');
          const accepted = approved === true && !rejected;
          send({ type: 'approvalAnswered', commandId, accepted: !accepted, runId: 'retired-run' });
          send({ type: 'approvalAnswered', commandId: commandId + 100, accepted: !accepted });
          send({ type: 'approvalAnswered', commandId, accepted, ...(rejected ? { error: { code: 'durable-approval-refused', message: 'invalid parameters' } } : {}) });
          if (accepted) send({ type: 'nativeProjection', calls: [], confirmations: [] });
        }
    "#);
    let config = Config::load(&source).unwrap();
    fs::create_dir_all(&config.scheduler.map_directory).unwrap();
    fs::create_dir_all(&config.scheduler.bot_directory).unwrap();
    fs::write(config.scheduler.map_directory.join("root.json"), json!({
        "title":"Root", "description":"", "variables":[{"id":"document"}], "outputs":{"final":"document"}, "nodes":{
            "child":{"title":"Child","bot_id":"child-bot","manager_task_id":"manager","input_message":"Frozen child brief","dock":"runtime-dock","blocked_by":[],
                "auto_approved":false,"outputs":{"artifact":"document"}},
            "review":{"title":"Review","bot_id":"worker","input_message":"","dock":"runtime-dock","blocked_by":["child"],"inputs":{"draft":"document"}}
        }
    }).to_string()).unwrap();
    fs::write(config.scheduler.map_directory.join("child.json"), json!({
        "title":"Child", "description":"", "variables":[{"id":"draft"}], "outputs":{"artifact":"draft"}, "nodes":{
            "write":{"title":"Write","bot_id":"worker","input_message":"Make a draft","dock":"runtime-dock","blocked_by":[],"outputs":{"file":"draft"}}
        }
    }).to_string()).unwrap();
    fs::write(config.scheduler.bot_directory.join("worker.json"), json!({"id":"worker","name":"Worker",
        "when":"","description":"","input_rule":"","output_rule":"","task_id":"worker"}).to_string()).unwrap();
    fs::write(config.scheduler.bot_directory.join("child-bot.json"), json!({"id":"child-bot","name":"Child Bot",
        "when":"","description":"","input_rule":"","output_rule":"","map_file":"child.json"}).to_string()).unwrap();
    fs::create_dir_all(fixture.path("meta-data")).unwrap();
    fs::write(fixture.path("meta-data/task-options.toml"), include_str!("../../../meta-data/task-options.toml")
        .replace("openai-codex/gpt-6.2-sol", "fixture/mechanical")).unwrap();
    fs::write(fixture.path("meta-data/tasks.json"), json!({"tasks":[
        {"id":"worker","name":"Worker","harness":"omp","taskType":"normal","model":"default","thinking":"default","skill":null,"prompt":""},
        {"id":"chief-bot","name":"Chief",
            "harness":"pi-durable","taskType":"chief","model":"gpt-6.2-sol","thinking":"medium","skill":null,"prompt":""},
        {"id":"manager","name":"Manager",
            "harness":"pi-durable","taskType":"manager","model":"gpt-6.2-sol","thinking":"medium","skill":null,"prompt":"Controlled workflow test"}]}).to_string()).unwrap();
    let server = Backend::start(&fixture, &source).await;
    body(post_json_over_tcp(server.addr(), "/api/docks", &json!({"id":"runtime-dock","path":fixture.path("dock")}).to_string()).await, 200);
    let direct = body(post_json_over_tcp(server.addr(), CREATE, r#"{"dockId":"runtime-dock","name":"Direct","model":"fixture/mechanical"}"#).await, 201);
    let direct_id = direct["agentId"].as_str().unwrap();
    let direct_process = OwnedNode::open(&direct);
    assert!(body(get_over_tcp(server.addr(), &format!("{CREATE}/{direct_id}")).await, 200).get("confirmations").is_none());
    body(post_json_over_tcp(server.addr(), &format!("{CREATE}/{direct_id}/release"), &json!({"runId":direct["runId"]}).to_string()).await, 200);
    direct_process.assert_exited().await;

    let chief = body(post_json_over_tcp(server.addr(), CREATE, r#"{"taskId":"chief-bot","dockId":"runtime-dock","purpose":"chief"}"#).await, 201);
    let id = chief["agentId"].as_str().unwrap();
    let process = OwnedNode::open(&chief);
    assert_eq!(pending(&server, id, "approval:17").await, json!({"confirmationId":"approval:17","title":"Fixture approval",
        "message":"Map and request","expiresAt":null,"replaySafe":true,
        "form":{"inputs":[{"id":"github_url","mode":"text","required":true}]}}));
    let files = timeout(WAIT, async {
        let paths = ["load-root", "resolve-child", "load-child", "load-missing", "legacy-rejected"].map(|name| fixture.path(&format!("dock/{name}.json")));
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
    assert_eq!(nodes["child"]["outputBindings"], json!({"artifact":"document"}));
    assert_eq!(nodes["review"]["dependsOn"], json!(["child"]));
    assert_eq!(nodes["review"]["inputBindings"], json!({"draft":"document"}));
    let child_target = &files[1]["value"];
    assert_eq!(child_target["kind"].as_str(), Some("map"));
    assert_eq!(child_target["map"].as_str(), Some("child.json"));
    assert_eq!(child_target["dockId"].as_str(), Some("runtime-dock"));
    assert_eq!(child_target["model"], json!({"provider":"fixture","modelId":"mechanical"}));
    assert_eq!(child_target["thinkingLevel"].as_str(), Some("medium"));
    assert!(child_target["instructions"].as_str().unwrap().contains("Controlled workflow test"));
    assert_eq!(fs::canonicalize(child_target["cwd"].as_str().unwrap()).unwrap(), fs::canonicalize(fixture.path("dock")).unwrap());
    assert_eq!(files[2]["value"]["outputBindings"], json!({"artifact":"draft"}));
    assert_eq!(files[3]["ok"], false);
    assert!(files[3]["error"]["message"].as_str().unwrap().contains("missing-child.json"));
    assert_eq!(files[4]["error"]["code"], "console-operation-invalid");
    let url = format!("{CREATE}/{id}/confirm");
    let answer = |run: &Value, approved| json!({"runId":run,"confirmationId":"approval:17","approved":approved}).to_string();
    let answer_with = |run: &Value, approved, parameters: Value| json!({"runId":run,"confirmationId":"approval:17","approved":approved,"parameters":parameters}).to_string();
    assert_eq!(body(post_json_over_tcp(server.addr(), &url, &answer(&json!("wrong-run"), false)).await, 409)["code"], "console-run-mismatch");
    let answers = fixture.path("dock/approval-answers");
    assert!(!answers.exists());
    assert_eq!(body(post_json_over_tcp(server.addr(), &url, &answer_with(&chief["runId"], true, json!({"unknown":"rejected"}))).await, 400)["code"], "console-parameter-invalid");
    let parameters = json!({"github_url":"https://github.com/example/repo"});
    assert_eq!(body(post_json_over_tcp(server.addr(), &url, &answer_with(&chief["runId"], true, parameters)).await, 200),
        json!({"agentId":id,"runId":chief["runId"],"confirmationId":"approval:17","approved":true}));
    assert_eq!(body(post_json_over_tcp(server.addr(), &url, &answer(&chief["runId"], true)).await, 200),
        json!({"agentId":id,"runId":chief["runId"],"confirmationId":"approval:17","approved":true}));
    assert_eq!(body(post_json_over_tcp(server.addr(), &url, &answer(&chief["runId"], false)).await, 409)["code"], "console-approval-unavailable");
    let lines = fs::read_to_string(answers).unwrap().lines().map(|line| serde_json::from_str::<Value>(line).unwrap()).collect::<Vec<_>>();
    assert_eq!(lines, vec![
        json!({"approved":true,"parameters":{"unknown":"rejected"}}),
        json!({"approved":true,"parameters":{"github_url":"https://github.com/example/repo"}}),
        json!({"approved":true}),
        json!({"approved":false}),
    ]);
    assert_eq!(body(get_over_tcp(server.addr(), &format!("{CREATE}/{id}")).await, 200)["confirmations"], json!([]));
    body(post_json_over_tcp(server.addr(), &format!("{CREATE}/{id}/release"), &json!({"runId":chief["runId"]}).to_string()).await, 200);
    process.assert_exited().await;
    drop(server);

    fixture.remove_native_workflow();
    let legacy = Backend::start(&fixture, &source).await;
    let rejected = body(post_json_over_tcp(legacy.addr(), &format!("{CREATE}/{id}/resume"), "{}").await, 409);
    assert_eq!(rejected["code"], "workflow-incompatible");
    assert!(rejected["message"].as_str().unwrap().contains("core.agent.pi-durable.native_workflow.module"));
    drop(legacy);
    fixture.close().await;
}
