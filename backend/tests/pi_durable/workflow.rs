use super::*;
use super::history_resume::Backend;

const MODULE: &str = r#"
import {existsSync, readFileSync, writeFileSync} from 'node:fs';
import {dirname, join} from 'node:path';
import {fileURLToPath} from 'node:url';
const here = dirname(fileURLToPath(import.meta.url));
const checkpoint = (name, data) => writeFileSync(join(here, name + '.json'), JSON.stringify(data));
async function gate(name) {
  const deadline = Date.now() + 8000;
  while (!existsSync(join(here, name))) {
    if (Date.now() >= deadline) throw new Error('gate timed out: ' + name);
    await new Promise(resolve => setTimeout(resolve, 10));
  }
}
export function createDurableWorkflow({host, context}) {
  let id, harness;
  const op = operation => host(id, operation);
  const getRejection = async operation => {
    try { return {unexpected: await op(operation)}; } catch (error) { return {code: error.code}; }
  };
  const launch = planId => ({type: 'launch', planId, attemptId: 'stable-execution'});
  async function exercise() {
    const parent = await op({type:'planBot',botId:'parent-map',zoneId:'runtime-zone',managerTaskId:'manager',
      request:{input:'Original chief requirement',parameters:{note:'raw text\n"unchanged"'},files:[]}});
    const approved = await op({type:'confirmDelegation',planId:parent.planId,confirmationId:'map-approve'});
    const callId = `map-${approved.plan.planId}`;
    checkpoint('root-map', {callId, origin:approved.plan.origin});
    const manager = await harness.createConversation({ ownership:{kind:'ownerless'} }, context);
    await host(manager.id,{type:'registerMap',callId,planId:parent.planId});
    const parameters = {note:parent.request.parameters.note};
    const childRequest = {type:'planNode',callId,nodeId:'child',attemptId:'child-attempt',request:{input:'Distinct node delegation',parameters,files:[]}};
    checkpoint('wrong-manager',await getRejection(childRequest));
    await gate('dispatch-child');
    const child = await host(manager.id,childRequest);
    checkpoint('planned-child', {title:child.map.title});
    await gate('retry-child');
    const replay = await host(manager.id,childRequest);
    checkpoint('reused-child', {first:child.planId, repeated:replay.planId, title:replay.map.title});
    const nested = await harness.createConversation({ ownership:{kind:'ownerless'} }, context);
    checkpoint('nested',await host(nested.id,{type:'registerMap',callId:'nested-call',planId:child.planId}));
    const work = await host(nested.id,{type:'planNode',callId:'nested-call',nodeId:'work',attemptId:'nested-text',request:{input:'Read text',parameters,files:[]}});
    await host(nested.id,{type:'launch',planId:work.planId,attemptId:'nested-text'});
    const {planId} = await op({type:'planBot', botId:'proof-script', zoneId:'runtime-zone',
      request:{input:'Frozen request',parameters:{seed:{mark:'named material'}},files:[]},outputRule:[{id:'result'}]});
    checkpoint('refusal', await getRejection(launch(planId)));
    const confirm = confirmationId => op({type:'confirmDelegation', planId, confirmationId});
    checkpoint('rejected', await confirm('refuse'));
    await op({type:'cancelConfirmation', confirmationId:'withdrawn'});
    checkpoint('withdrawn', await confirm('withdrawn'));
    checkpoint('granted', await confirm('approve'));
    checkpoint('plan', {planId});
    checkpoint('admitted', await Promise.all([op(launch(planId)), op(launch(planId))]));
  }
  return {
    extensions: [],
    attach(value) { harness = value; },
    async openChief(root) { id = root.id; },
    onChange() {
      if (!existsSync(join(here, 'plan.json'))) void exercise().catch(error => checkpoint('error', {message:error.message,code:error.code}));
      return () => {};
    },
    async recover() {
      const {planId} = JSON.parse(readFileSync(join(here, 'plan.json'), 'utf8'));
      checkpoint('recovered', {attempt:await op(launch(planId)), facts:await op({type:'executionFacts'})});
    },
    async deliver(conversationId, event) {
      if (conversationId !== id) return;
      if (event.type === 'execution' && ['succeeded','failed','unknown'].includes(event.status)) checkpoint('terminal', event);
      if (event.source === 'chief') {
        const request = {type:'receiveChiefReport',requestId:event.requestId};
        checkpoint('receive', {reportId:event.reportId,first:await op(request),duplicate:await op(request)});
        void (async () => {
          const deadline = Date.now() + 8000;
          while (!existsSync(join(here,'authority-revoked'))) {
            if (Date.now() >= deadline) return;
            await new Promise(resolve => setTimeout(resolve,20));
          }
          checkpoint('revoked-receive',await getRejection(request));
        })();
      }
      await op({type:'ackEvent', requestId:event.requestId, stage:'accepted'});
      if (event.source === 'chief') {
        const {planId} = await op({type:'planBot',botId:'proof-script',zoneId:'runtime-zone',request:{input:'New pending work'}});
        void op({type:'confirmDelegation',planId,confirmationId:'revoked-pending'})
          .then(result => checkpoint('revoked-confirmation',result))
          .catch(error => checkpoint('revoked-confirmation',{code:error.code}));
      }
    },
  };
}
"#;

const SCRIPT: &str = r#"
import {appendFileSync, existsSync, writeFileSync} from 'node:fs';
import {join} from 'node:path';
export default async ({zone, inputs, host}) => {
  const note = inputs.find(input => input.id === 'note');
  if (note) {
    const text = await host('read_text', {path:note.path});
    writeFileSync(join(zone, '..', 'nested-text.json'), JSON.stringify(text));
    return {status:'success', outputs:[]};
  }
  appendFileSync(join(zone, 'executed.log'), 'one launch\n');
  const seed = inputs.find(input => input.id === 'seed');
  const document = await host('read_json', {path:seed.path});
  writeFileSync(join(zone, '..', 'script-running.json'), 'true');
  const deadline = Date.now() + 15000;
  while (!existsSync(join(zone, 'finish.ok'))) {
    if (Date.now() >= deadline) throw new Error('isolated restart gate timed out');
    await Bun.sleep(20);
  }
  const result = await host('material', {id:'result', document});
  return {status:'success', outputs:[result]};
};
"#;

fn body(response: super::super::common::HttpResponse, status: u16) -> Value {
    assert_eq!(response.status, status, "{}", response.body);
    serde_json::from_str(&response.body).unwrap()
}

async fn checkpoint(fixture: &Fixture, name: &str) -> Value {
    timeout(WAIT, async {
        loop {
            assert!(!fixture.path("error.json").exists(), "{}", fs::read_to_string(fixture.path("error.json")).unwrap_or_default());
            if let Ok(bytes) = fs::read(fixture.path(&format!("{name}.json"))) {
                if let Ok(value) = serde_json::from_slice(&bytes) { return value; }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.unwrap_or_else(|_| panic!("workflow did not reach {name}"))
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
          send({ type: 'approvalAnswered', commandId, accepted, ...(rejected ? { error: { code: 'durable-parameter-invalid', message: 'invalid parameters' } } : {}) });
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
    assert_eq!(files[3]["error"]["code"], "durable-operation-invalid");
    let url = format!("{CREATE}/{id}/confirm");
    let answer = |run: &Value, approved| json!({"runId":run,"confirmationId":"approval:17","approved":approved}).to_string();
    let answer_with = |run: &Value, approved, parameters: Value| json!({"runId":run,"confirmationId":"approval:17","approved":approved,"parameters":parameters}).to_string();
    assert_eq!(body(post_json_over_tcp(server.addr(), &url, &answer(&json!("wrong-run"), false)).await, 409)["code"], "durable-run-mismatch");
    let answers = fixture.path("zone/approval-answers");
    assert!(!answers.exists());
    assert_eq!(body(post_json_over_tcp(server.addr(), &url, &answer_with(&chief["runId"], true, json!({"invalid":true}))).await, 400)["code"], "durable-parameter-invalid");
    let parameters = json!({"clone":{"github_url":"https://github.com/example/repo"}});
    assert_eq!(body(post_json_over_tcp(server.addr(), &url, &answer_with(&chief["runId"], true, parameters)).await, 200),
        json!({"chatId":id,"runId":chief["runId"],"confirmationId":"approval:17","approved":true}));
    assert_eq!(body(post_json_over_tcp(server.addr(), &url, &answer(&chief["runId"], true)).await, 200),
        json!({"chatId":id,"runId":chief["runId"],"confirmationId":"approval:17","approved":true}));
    assert_eq!(body(post_json_over_tcp(server.addr(), &url, &answer(&chief["runId"], false)).await, 409)["code"], "durable-approval-unavailable");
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

#[tokio::test]
async fn confirmation_replay_never_reexecutes_an_admitted_script() {
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    fixture.configure_model("http://127.0.0.1:1/v1");
    let module = fixture.path("workflow.mjs");
    fs::write(&module, MODULE).unwrap();
    let module = toml::Value::String(module.to_str().unwrap().to_owned());
    let config_text = fs::read_to_string(&source).unwrap();
    fs::write(&source, format!("{config_text}\ncore.chat.pi-durable.runtime_module = {module}\n")).unwrap();
    let config = Config::load(&source).unwrap();
    fs::create_dir_all(fixture.path("meta-data")).unwrap();
    fs::write(fixture.path("meta-data/task-options.toml"), include_str!("../../../meta-data/task-options.toml").replace("openai-codex/gpt-6.2-sol", "fixture/mechanical")).unwrap();
    let task = |id, role| json!({"id":id,"name":id,"chatName":id,"agent":"pi-durable","taskType":role,
        "model":"gpt-6.2-sol","thinking":"medium","skill":null,"prompt":"Controlled workflow test"});
    fs::write(fixture.path("meta-data/tasks.json"), json!({"tasks":[task("chief-bot","chief"),task("manager","manager")]}).to_string()).unwrap();
    fs::create_dir_all(&config.scheduler.bot_directory).unwrap();
    fs::create_dir_all(&config.scheduler.map_directory).unwrap();
    let bot = |id| json!({"id":id,"name":id,"when":"","description":"","input_rule":"","output_rule":""});
    for (id, field, binding) in [("proof-script","script","owned.ts"),("parent-map","map_file","parent.json"),("child-map","map_file","child.json")] {
        let mut definition = bot(id);
        definition[field] = binding.into();
        fs::write(config.scheduler.bot_directory.join(format!("{id}.json")), definition.to_string()).unwrap();
    }
    let mut child_node = json!({"title":"Nested delegate","bot_id":"child-map","manager_task_id":"manager",
        "input":"Distinct node delegation","blocked_by":[],"zone":"runtime-zone",
        "input_rule":[{"id":"note","type":"run","run_file_ref":"note"}]});
    let map_input = json!({"files":[{"id":"note","required":true,"parameters":"text"}]});
    fs::write(config.scheduler.map_directory.join("parent.json"), json!({"title":"Parent","description":"","map_input_rule":map_input,"nodes":{"child":child_node}}).to_string()).unwrap();
    child_node["bot_id"] = "proof-script".into();
    child_node.as_object_mut().unwrap().remove("manager_task_id");
    fs::write(config.scheduler.map_directory.join("child.json"), json!({"title":"Child","description":"","map_input_rule":map_input,"nodes":{"work":child_node}}).to_string()).unwrap();
    let scripts = config.scheduler.bot_directory.parent().unwrap().join("scripts");
    fs::create_dir_all(&scripts).unwrap();
    fs::write(scripts.join("owned.ts"), SCRIPT).unwrap();
    let server = Backend::start(&fixture, &source).await;
    body(post_json_over_tcp(server.addr(), "/api/zones", &json!({"id":"runtime-zone","path":fixture.path("zone")}).to_string()).await, 200);
    body(post_json_over_tcp(server.addr(), CREATE, r#"{"taskId":"chief-bot","zoneId":"runtime-zone"}"#).await, 400);
    let launch_request = r#"{"taskId":"chief-bot","zoneId":"runtime-zone","purpose":"chief"}"#;
    let chat = body(post_json_over_tcp(server.addr(), CREATE, launch_request).await, 201);
    let id = chat["chatId"].as_str().unwrap();
    let run = &chat["runId"];
    let process = OwnedNode::open(&chat);
    let chief = body(get_over_tcp(server.addr(), "/api/chief").await, 200);
    assert_eq!(chief["current"]["target"], json!({"kind":"pi-durable","chatId":id}));
    let confirm_url = format!("{CREATE}/{id}/confirm");
    let confirmation = |run: &Value, key, approved| json!({"runId":run,"confirmationId":key,"approved":approved}).to_string();
    pending(&server, id, "map-approve").await;
    body(post_json_over_tcp(server.addr(), &confirm_url, &confirmation(run, "map-approve", true)).await, 200);
    let root = checkpoint(&fixture, "root-map").await;
    assert_eq!(root["origin"], "chief");
    let parent_file = config.scheduler.map_directory.join("parent.json");
    let child_file = config.scheduler.map_directory.join("child.json");
    let live_child_file = config.scheduler.map_directory.join("child-live.json");
    let mut live: Value = serde_json::from_slice(&fs::read(&child_file).unwrap()).unwrap();
    live["title"] = "Child picked at dispatch".into();
    fs::write(&live_child_file, live.to_string()).unwrap();
    let child_bot = config.scheduler.bot_directory.join("child-map.json");
    let mut changed: Value = serde_json::from_slice(&fs::read(&child_bot).unwrap()).unwrap();
    changed["map_file"] = "child-live.json".into();
    fs::write(&child_bot, changed.to_string()).unwrap();
    fs::write(&parent_file, r#"{"title":"Changed parent","description":"","nodes":{}}"#).unwrap();
    fs::write(fixture.path("dispatch-child"), "").unwrap();
    assert_eq!(checkpoint(&fixture, "planned-child").await["title"], "Child picked at dispatch");
    live["title"] = "Later child edit".into();
    fs::write(&live_child_file, live.to_string()).unwrap();
    fs::write(fixture.path("retry-child"), "").unwrap();
    let reused = checkpoint(&fixture, "reused-child").await;
    assert_eq!(reused["first"], reused["repeated"]);
    assert_eq!(reused["title"], "Child picked at dispatch");
    let nested = checkpoint(&fixture, "nested").await;
    assert_eq!(nested["origin"], "parent");
    assert_eq!(nested["request"]["input"], "Distinct node delegation");
    assert_eq!(nested["background"], format!("Map {} request:\nOriginal chief requirement", root["callId"].as_str().unwrap()));
    assert_eq!(checkpoint(&fixture, "nested-text").await, "raw text\n\"unchanged\"");
    assert_eq!(checkpoint(&fixture, "wrong-manager").await["code"], "durable-operation-forbidden");
    assert_eq!(checkpoint(&fixture, "refusal").await["code"], "durable-operation-forbidden");
    let display = pending(&server, id, "refuse").await;
    assert_eq!(display["request"]["parameters"]["seed"], json!({"mark":"named material"}));
    let wrong_run = json!("another-runtime");
    body(post_json_over_tcp(server.addr(), &confirm_url, &confirmation(&wrong_run, "refuse", true)).await, 409);
    assert_eq!(body(post_json_over_tcp(server.addr(), &confirm_url, &confirmation(run, "refuse", false)).await, 200)["approved"], false);
    assert_eq!(checkpoint(&fixture, "rejected").await["approved"], false);
    assert_eq!(checkpoint(&fixture, "withdrawn").await["approved"], false);
    body(post_json_over_tcp(server.addr(), &confirm_url, &confirmation(run, "withdrawn", true)).await, 409);
    assert!(!fixture.path("zone/executed.log").exists());
    pending(&server, id, "approve").await;
    let approval = confirmation(run, "approve", true);
    let (left, right) = tokio::join!(post_json_over_tcp(server.addr(), &confirm_url, &approval), post_json_over_tcp(server.addr(), &confirm_url, &approval));
    assert_eq!(body(left, 200), body(right, 200));
    body(post_json_over_tcp(server.addr(), &confirm_url, &confirmation(run, "approve", false)).await, 409);
    let admitted = checkpoint(&fixture, "admitted").await;
    assert_eq!(admitted[0]["attemptId"], admitted[1]["attemptId"]);
    checkpoint(&fixture, "script-running").await;
    let release = format!("{CREATE}/{id}/release");
    body(post_json_over_tcp(server.addr(), &release, &json!({"runId":run}).to_string()).await, 200);
    process.assert_exited().await;

    let resumed = body(post_json_over_tcp(server.addr(), &format!("{CREATE}/{id}/resume"), "{}").await, 201);
    assert_ne!(resumed["runId"], *run);
    body(post_json_over_tcp(server.addr(), &confirm_url, &approval).await, 409);
    let recovered = checkpoint(&fixture, "recovered").await;
    assert_eq!(recovered["attempt"]["status"], "launched");
    assert!(recovered["facts"]["events"].as_array().unwrap().iter().any(|frame| frame["event"]["status"] == "launched"));
    fs::write(fixture.path("zone/finish.ok"), "").unwrap();
    let terminal = checkpoint(&fixture, "terminal").await;
    assert_eq!(terminal["attemptId"], "stable-execution");
    assert_eq!(terminal["status"], "succeeded");
    let received = checkpoint(&fixture, "receive").await;
    assert_eq!(received["first"], json!({"received":true,"process":true}));
    assert_eq!(received["duplicate"], json!({"received":true,"process":false}));
    let receipt_url = format!("/api/chief/reports/{}/receipt", received["reportId"].as_str().unwrap());
    let receipt = body(get_over_tcp(server.addr(), &receipt_url).await, 200);
    assert_eq!(receipt["received"], true);
    assert_eq!(receipt["accepted"], true);
    pending(&server, id, "revoked-pending").await;
    let chief = body(get_over_tcp(server.addr(), "/api/chief").await, 200);
    body(post_json_over_tcp(server.addr(), "/api/chief/release", &json!({"claimId":chief["current"]["claimId"]}).to_string()).await, 200);
    body(post_json_over_tcp(server.addr(), &confirm_url, &confirmation(&resumed["runId"], "revoked-pending", true)).await, 409);
    assert_eq!(checkpoint(&fixture, "revoked-confirmation").await["approved"], false);
    fs::write(fixture.path("authority-revoked"), "").unwrap();
    assert_eq!(checkpoint(&fixture, "revoked-receive").await["code"], "durable-operation-forbidden");
    assert_eq!(fs::read_to_string(fixture.path("zone/executed.log")).unwrap(), "one launch\n");
    assert!(!config.scheduler.run_directory.exists(), "durable external work must not create a Map Run");
    let process = OwnedNode::open(&resumed);
    body(post_json_over_tcp(server.addr(), &release, &json!({"runId":resumed["runId"]}).to_string()).await, 200);
    process.assert_exited().await;

    // Stop the backend while a resumed durable chief owns a live claim.
    let resume_url = format!("{CREATE}/{id}/resume");
    let active = body(post_json_over_tcp(server.addr(), &resume_url, "{}").await, 201);
    let process = OwnedNode::open(&active);
    let before_restart = body(get_over_tcp(server.addr(), "/api/chief").await, 200);
    assert_eq!(before_restart["current"]["target"], json!({"kind":"pi-durable","chatId":id}));
    let old_claim = before_restart["current"]["claimId"].as_str().unwrap();
    drop(server);
    process.assert_exited().await;

    let restarted = Backend::start(&fixture, &source).await;
    assert_eq!(body(get_over_tcp(restarted.addr(), "/api/chief").await, 200), json!({"current":null}));
    assert_eq!(get_over_tcp(restarted.addr(), &format!("{CREATE}/{id}")).await.status, 404);
    let history = body(get_over_tcp(restarted.addr(), &format!("{CREATE}/history/{id}")).await, 200);
    assert_eq!(history["chatId"], id);
    assert_eq!(history["conversationId"], chat["conversationId"]);
    assert_eq!(history["purpose"], "chief");
    assert_eq!(body(get_over_tcp(restarted.addr(), &receipt_url).await, 200), receipt);
    let reports = body(get_over_tcp(restarted.addr(), "/api/chief/reports").await, 200);
    let report = &reports["reports"][0];
    assert_eq!(report["body"]["result"], "success");
    let output = &report["body"]["outputs"][0];
    assert_eq!(output["id"], "result");
    assert_eq!(serde_json::from_slice::<Value>(&fs::read(output["path"].as_str().unwrap()).unwrap()).unwrap(), json!({"mark":"named material"}));
    let resumed = body(post_json_over_tcp(restarted.addr(), &resume_url, "{}").await, 201);
    let process = OwnedNode::open(&resumed);
    assert_eq!(resumed["chatId"], id);
    assert_eq!(resumed["conversationId"], chat["conversationId"]);
    assert_ne!(resumed["runId"], active["runId"]);
    let current = body(get_over_tcp(restarted.addr(), "/api/chief").await, 200);
    assert_eq!(current["current"]["target"], before_restart["current"]["target"]);
    assert_ne!(current["current"]["claimId"].as_str().unwrap(), old_claim);
    drop(restarted);
    process.assert_exited().await;
    fixture.close();
}
