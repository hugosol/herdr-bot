use super::{history_resume::Backend, *};
use super::super::common::{HttpResponse, launch_commit_path};

const PREVIEW: &str = "/api/scheduler/maps/scheduler.json/launch-preview";
const PREPARE: &str = "/api/scheduler/maps/scheduler.json/prepare";
const REQUEST: &str = "  inspect approved input\nwithout rewriting  ";
const INSTRUCTIONS: &str = "Use the approved scope.\nKeep findings concise.";

// The pipe peer exercises backend admission and crash recovery without a provider
// or Herdr process. It persists the receipt before Ready, as the CLI does.
const DRIVER: &str = r#"
import assert from 'node:assert/strict';
import { readFileSync, realpathSync, writeFileSync } from 'node:fs';
import { createInterface } from 'node:readline';
const lines = createInterface({ input: process.stdin })[Symbol.asyncIterator]();
const init = JSON.parse((await lines.next()).value);
const { chatId, runId, database, nativeMap } = init;
const send = frame => new Promise(resolve => process.stdout.write(JSON.stringify({ chatId, runId, ...frame }) + '\n', resolve));
const stored = () => JSON.parse(readFileSync(database, 'utf8'));
function authorize({ receipt }) {
  assert.equal(init.conversationId, receipt.anchorConversationId);
  assert.equal(init.managerConversationId, receipt.conversationId);
}
async function transcript(record) {
  await send({ type:'conversation', conversationId:record.receipt.conversationId, tools:[],
    messages:[{entryId:1,role:'user',text:record.request},{entryId:2,role:'assistant',text:record.nodeRequest},
      ...(record.parameters ? [{entryId:3,role:'assistant',text:JSON.stringify(record.parameters)}] : [])],
    streamingText:'', working:false });
}
if (process.argv.includes('--map-launch')) {
  assert.equal(init.runtimeKind, 'native');
  assert.equal(init.launchId, chatId);
  const { receipt } = stored();
  await send({ type:'mapLaunchResult', commandId:init.commandId, launchId:init.launchId, receipt });
} else if (process.argv.includes('--history')) {
  assert.equal(init.runtimeKind, 'native');
  const record = stored();
  authorize(record);
  await transcript(record);
  await send({ type:'historyEnd', conversationId:record.receipt.conversationId });
} else {
  assert.equal(Object.hasOwn(init, 'workflow'), false);
  assert.ok(init.nativeWorkflow.module);
  assert.equal(nativeMap.launchId, chatId);
  let record;
  if (init.conversationId === undefined) {
    assert.equal(init.managerConversationId, undefined);
    assert.equal(nativeMap.map, 'scheduler.json');
    assert.equal(init.model, 'fixture/mechanical');
    assert.equal(nativeMap.thinkingLevel, 'high');
    assert.equal(nativeMap.instructions, 'Use the approved scope.\nKeep findings concise.');
    assert.equal(realpathSync(process.cwd()), realpathSync(init.cwd));
    record = { receipt:{ launchId:chatId, callId:`scheduler:${chatId}`, conversationId:17, anchorConversationId:11 },
      request:nativeMap.request, nodeRequest:nativeMap.definition.nodes.work.request, parameters:nativeMap.parameters,
      files:nativeMap.files };
    if (nativeMap.files) {
      assert.deepEqual(nativeMap.files.map(file => file.id), ['brief']);
      assert.ok(nativeMap.files[0].path.endsWith('brief.txt'));
    }
    if (nativeMap.parameters) {
      assert.deepEqual(nativeMap.definition.nodes.work.parameterBindings, { clone_request:'clone_request' });
      assert.deepEqual(nativeMap.definition.nodes.work.target.inputRule, []);
    }
    writeFileSync(database, JSON.stringify(record), { flag:'wx' });
    if (nativeMap.request === 'cut before ready') process.exit(0);
  } else {
    record = stored();
    authorize(record);
    assert.deepEqual(nativeMap, { launchId:chatId });
    await transcript(record);
  }
  await send({ type:'ready', pid:process.pid, conversationId:11, managerConversationId:17 });
  await send({ type:'operation', operationId:'chief-authority', conversationId:11, operation:{ type:'nativeAuthorizeChief' } });
  await send({ type:'nativeProjection', calls:[{callId:record.receipt.callId}], confirmations:[
    {confirmationId:'node:review',title:'Review next node',message:'Approval belongs to the manager',expiresAt:null,replaySafe:true},
  ] });
  for await (const line of lines) {
    const frame = JSON.parse(line);
    if (frame.type === 'resume') continue;
    if (frame.type === 'operationResult' && frame.operationId === 'chief-authority') {
      writeFileSync('scheduler-chief-authority.json', JSON.stringify(frame));
      continue;
    }
    assert.equal(frame.type, 'approval');
    assert.equal(frame.confirmationId, 'node:review');
    await send({ type:'approvalAnswered', commandId:frame.commandId, accepted:frame.approved });
  }
}
await lines.return();
"#;

fn body(response: HttpResponse, status: u16) -> Value {
    assert_eq!(response.status, status, "{}", response.body);
    serde_json::from_str(&response.body).unwrap()
}

struct SchedulerFixture {
    fixture: Fixture,
    source: PathBuf,
    map: PathBuf,
}

impl SchedulerFixture {
    fn new() -> Self { Self::with_driver(DRIVER) }

    fn with_driver(source_driver: &str) -> Self {
        let fixture = Fixture::new();
        let source = fixture.config_source(&node());
        let driver = fixture.path("pi-durable/cli.mjs");
        fs::create_dir_all(driver.parent().unwrap()).unwrap();
        fs::write(driver, source_driver).unwrap();
        let config_file = fixture.path("local/override.toml");
        let project = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let quote = |path: &Path| toml::Value::String(path.to_str().unwrap().into()).to_string();
        let base = fs::read_to_string(&config_file).unwrap().replace(&quote(project), &quote(fixture.root.path()));
        fs::write(config_file, format!("{base}\ncore.chat.pi-durable.native_workflow = {{ module = '../pi-durable/cli.mjs' }}\n")).unwrap();
        let config = Config::load(&source).unwrap();
        fs::create_dir_all(fixture.path("meta-data")).unwrap();
        fs::write(fixture.path("meta-data/task-options.toml"), include_str!("../../../meta-data/task-options.toml")
            .replace("openai-codex/gpt-6.2-sol", "fixture/mechanical")).unwrap();
        fs::write(fixture.path("meta-data/tasks.json"), json!({"tasks":[
            {"id":"manager","name":"Manager","chatName":"Manager","agent":"pi-durable","taskType":"manager",
             "model":"gpt-6.2-sol","thinking":"high","skill":null,"prompt":INSTRUCTIONS},
            {"id":"worker","name":"Worker","chatName":"Worker","agent":"omp","taskType":"normal",
             "model":"default","thinking":"default","skill":null,"prompt":""},
        ]}).to_string()).unwrap();
        fs::create_dir_all(&config.scheduler.bot_directory).unwrap();
        fs::write(config.scheduler.bot_directory.join("worker.json"), json!({"id":"worker","name":"Worker",
            "when":"","description":"","input_rule":"","output_rule":"","task_id":"worker"}).to_string()).unwrap();
        let map = config.scheduler.map_directory.join("scheduler.json");
        fs::create_dir_all(map.parent().unwrap()).unwrap();
        Self { fixture, source, map }
    }

    fn definition(&self, node_request: &str) -> Value {
        json!({"title":"Scheduler map","description":"","nodes":{
            "work":{"title":"Work","bot_id":"worker","input":node_request,"zone":"runtime-zone","blocked_by":[]}
        }})
    }

    async fn start(&self) -> Backend {
        let server = Backend::start(&self.fixture, &self.source).await;
        body(post_json_over_tcp(server.addr(), "/api/zones", &json!({"id":"runtime-zone","path":self.fixture.path("zone")}).to_string()).await, 200);
        server
    }
}

fn options(request: &str) -> Value {
    json!({"managerTaskId":"manager","zone":"runtime-zone","userInput":request})
}

async fn approve(server: &Backend, commit: &str) -> Value {
    body(post_json_over_tcp(server.addr(), commit, r#"{"approved":true}"#).await, 200)
}

#[tokio::test]
async fn native_scheduler_freezes_approved_parameters_without_input_files() {
    let setup = SchedulerFixture::new();
    let mut map = setup.definition("Read the named parameter");
    map["map_input_rule"] = json!({"files":[{"id":"clone_request","required":true,"parameters":"json",
        "schema":{"type":"object","properties":{"github_url":{"type":"string","minLength":1},"parent_directory":{"type":"string","minLength":1}},
        "required":["github_url","parent_directory"],"additionalProperties":false}}]});
    map["nodes"]["work"]["input_rule"] = json!([{"type":"run","id":"clone_request","run_file_ref":"clone_request"}]);
    fs::write(&setup.map, map.to_string()).unwrap();
    let server = setup.start().await;
    let addr = server.addr();
    let zone = setup.fixture.path("zone");
    let material = setup.fixture.path("clone.json");
    let expected = json!({"github_url":"https://github.com/example/repo","parent_directory":zone});
    let parameters = json!({"clone_request":expected});
    let mut form = options(REQUEST);
    form["parameters"] = parameters.clone();
    let mut file = options(REQUEST);
    file["fileInputs"] = json!([{"id":"clone_request","path":material}]);
    let check_preview = |preview: HttpResponse| {
        assert_eq!(preview.status, 200, "{}", preview.body);
        let commit = launch_commit_path(&preview);
        let value = body(preview, 200);
        let display: Value = serde_json::from_str(value["message"].as_str().unwrap()).unwrap();
        assert_eq!(display["parameters"], parameters);
        assert_eq!(display["materials"], json!([]));
        assert_eq!(display["businessInput"], REQUEST);
        commit
    };
    let denied = check_preview(post_json_over_tcp(addr, PREVIEW, &form.to_string()).await);
    assert_eq!(body(post_json_over_tcp(addr, &denied, r#"{"approved":false}"#).await, 409)["code"], "launch-not-approved");
    let mut incomplete_form = form.clone();
    incomplete_form["parameters"]["clone_request"].as_object_mut().unwrap().remove("parent_directory");
    body(post_json_over_tcp(addr, PREVIEW, &incomplete_form.to_string()).await, 400);
    let mut duplicate = form.clone();
    duplicate["fileInputs"] = file["fileInputs"].clone();
    fs::write(&material, expected.to_string()).unwrap();
    body(post_json_over_tcp(addr, PREVIEW, &duplicate.to_string()).await, 400);
    body(post_json_over_tcp(addr, PREVIEW, &file.to_string()).await, 400);
    let commit = check_preview(post_json_over_tcp(addr, PREVIEW, &form.to_string()).await);
    let result = approve(&server, &commit).await;
    let manager = &result["chat"];
    let process = OwnedNode::open(manager);
    let id = manager["chatId"].as_str().unwrap();
    let url = format!("{CREATE}/{id}");
    assert_eq!(approve(&server, &commit).await, result);
    body(post_json_over_tcp(addr, &format!("{url}/release"), &json!({"runId":manager["runId"]}).to_string()).await, 200);
    process.assert_exited().await;
    let resumed = body(post_json_over_tcp(addr, &format!("{url}/resume"), "{}").await, 201);
    let process = OwnedNode::open(&resumed);
    assert_eq!(resumed["conversationId"], manager["conversationId"]);
    assert_eq!(resumed["messages"][0]["text"], REQUEST);
    let saved: Value = serde_json::from_str(resumed["messages"][2]["text"].as_str().unwrap()).unwrap();
    assert_eq!(saved, parameters);
    body(post_json_over_tcp(addr, &format!("{url}/release"), &json!({"runId":resumed["runId"]}).to_string()).await, 200);
    process.assert_exited().await;
    assert_eq!(body(get_over_tcp(addr, &format!("{CREATE}/history")).await, 200)["chats"].as_array().unwrap().len(), 1);
    let entries: Vec<_> = fs::read_dir(zone).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    assert!(entries.iter().all(|name| name == "scheduler-chief-authority.json"), "{entries:?}");
    drop(server);
    setup.fixture.close();
}

#[tokio::test]
async fn native_scheduler_freezes_file_inputs_and_rejects_stale_previews() {
    let setup = SchedulerFixture::new();
    let mut map = setup.definition("Initial node brief");
    map["map_input_rule"] = json!({"files":[{"id":"brief","required":false}]});
    fs::write(&setup.map, map.to_string()).unwrap();
    let server = setup.start().await;
    let addr = server.addr();
    let material = setup.fixture.path("brief.txt");
    fs::write(&material, "this file is frozen by reference").unwrap();
    let mut with_files = options(REQUEST);
    with_files["fileInputs"] = json!([{"id":"brief","path":&material}]);
    let preview = post_json_over_tcp(addr, PREVIEW, &with_files.to_string()).await;
    assert_eq!(preview.status, 200, "{}", preview.body);
    let commit = launch_commit_path(&preview);
    let value = body(preview, 200);
    let display: Value = serde_json::from_str(value["message"].as_str().unwrap()).unwrap();
    assert_eq!(display["materials"], json!([{"id":"brief","path":material}]));

    map["nodes"]["work"]["input"] = "Changed after preview".into();
    fs::write(&setup.map, map.to_string()).unwrap();
    assert_eq!(body(post_json_over_tcp(addr, &commit, r#"{"approved":true}"#).await, 409)["code"], "launch-preview-stale");

    map["map_input_rule"]["files"][0]["required"] = true.into();
    fs::write(&setup.map, map.to_string()).unwrap();
    let rejection = body(post_json_over_tcp(addr, PREVIEW, &options(REQUEST).to_string()).await, 400);
    assert_eq!(rejection["issues"][0]["code"], "run-input-invalid");

    let commit = launch_commit_path(&post_json_over_tcp(addr, PREVIEW, &with_files.to_string()).await);
    let result = approve(&server, &commit).await;
    let manager = &result["chat"];
    let process = OwnedNode::open(manager);
    let id = manager["chatId"].as_str().unwrap();
    body(post_json_over_tcp(addr, &format!("{CREATE}/{id}/release"), &json!({"runId":manager["runId"]}).to_string()).await, 200);
    process.assert_exited().await;
    assert_eq!(body(get_over_tcp(addr, &format!("{CREATE}/history")).await, 200)["chats"].as_array().unwrap().len(), 1);
    drop(server);
    setup.fixture.close();
}

#[tokio::test]
async fn native_scheduler_preflight_defers_targets_but_checks_current_map_and_zones() {
    let setup = SchedulerFixture::new();
    let mut map = setup.definition("Resolve this Bot only when dispatched");
    map["nodes"]["work"]["bot_id"] = "not-created-yet".into();
    fs::write(&setup.map, map.to_string()).unwrap();
    let server = setup.start().await;
    let addr = server.addr();
    body(post_json_over_tcp(addr, PREVIEW, &options(REQUEST).to_string()).await, 200);
    let config = Config::load(&setup.source).unwrap();
    fs::write(config.scheduler.bot_directory.join("not-created-yet.json"), json!({
        "id":"not-created-yet","name":"Nested Map","when":"","description":"","input_rule":"","output_rule":"","map_file":"not-created-yet.json"
    }).to_string()).unwrap();
    body(post_json_over_tcp(addr, PREVIEW, &options(REQUEST).to_string()).await, 200);
    map["nodes"]["work"]["blocked_by"] = json!(["missing-node"]);
    fs::write(&setup.map, map.to_string()).unwrap();
    body(post_json_over_tcp(addr, PREVIEW, &options(REQUEST).to_string()).await, 400);
    map["nodes"]["work"]["blocked_by"] = json!([]);
    map["nodes"]["work"]["zone"] = "missing-zone".into();
    fs::write(&setup.map, map.to_string()).unwrap();
    let rejection = body(post_json_over_tcp(addr, PREVIEW, &options(REQUEST).to_string()).await, 400);
    assert_eq!(rejection["issues"][0]["code"], "zone-not-registered");
    assert_eq!(body(get_over_tcp(addr, &format!("{CREATE}/history")).await, 200), json!({"chats":[]}));
    drop(server);
    setup.fixture.close();
}

#[tokio::test]
async fn native_scheduler_lifecycle_preserves_prepared_map_and_manager_on_resume() {
    let setup = SchedulerFixture::new();
    fs::write(&setup.map, setup.definition("Original shared node brief").to_string()).unwrap();
    let server = setup.start().await;
    let addr = server.addr();
    let prepared = body(post_json_over_tcp(addr, PREPARE, &options(REQUEST).to_string()).await, 201);
    let run_id = prepared["id"].as_str().unwrap();
    let path = prepared["preparation"]["mapPath"].as_str().unwrap();
    fs::write(path, setup.definition("Approved prepared node brief").to_string()).unwrap();
    let preview_path = format!("/api/workflow/runs/{run_id}/launch-preview");
    let preview = post_json_over_tcp(addr, &preview_path, "{}").await;
    assert_eq!(preview.status, 200, "{}", preview.body);
    let commit = launch_commit_path(&preview);
    fs::write(&setup.map, setup.definition("Unapproved shared edit").to_string()).unwrap();
    let result = approve(&server, &commit).await;
    assert_eq!(result["kind"], "durable");
    let manager = &result["chat"];
    let id = manager["chatId"].as_str().unwrap();
    let process = OwnedNode::open(manager);
    assert_eq!(manager["purpose"], "manager");
    assert_eq!(manager["conversationId"], 17);
    assert_eq!(manager["model"], "fixture/mechanical");
    assert_eq!(manager["thinking"], "high");
    assert_eq!(approve(&server, &commit).await, result);
    assert_eq!(body(post_json_over_tcp(addr, &preview_path, "{}").await, 409)["code"], "run-already-started");
    assert_eq!(body(get_over_tcp(addr, "/api/chief").await, 200)["current"], Value::Null);
    let connect = format!("{CREATE}/{id}");
    let confirm = format!("{connect}/confirm");
    let release = format!("{connect}/release");
    let history = format!("{CREATE}/history/{id}");
    let authority = setup.fixture.path("zone/scheduler-chief-authority.json");
    let (snapshot, refusal) = timeout(WAIT, async {
        loop {
            let snapshot = body(get_over_tcp(addr, &connect).await, 200);
            if snapshot["workflow"].is_object()
                && let Some(refusal) = fs::read(&authority).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok()) {
                break (snapshot, refusal);
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.expect("native manager projection and chief authority check");
    assert_eq!(snapshot["workflow"]["calls"][0]["callId"], format!("scheduler:{id}"));
    assert_eq!(refusal["error"]["code"], "chief-not-current");
    body(post_json_over_tcp(addr, &release, &json!({"runId":manager["runId"]}).to_string()).await, 200);
    process.assert_exited().await;
    drop(server);
    fs::remove_file(&setup.map).unwrap();
    let server = Backend::start(&setup.fixture, &setup.source).await;
    let addr = server.addr();
    let stored = body(get_over_tcp(addr, &history).await, 200);
    assert_eq!(stored["runtimeKind"], "native");
    assert!(stored.get("workflowVersion").is_none());
    assert_eq!(stored["launchRunId"], manager["runId"]);
    assert_eq!(stored["messages"][0]["text"], REQUEST);
    assert_eq!(stored["messages"][1]["text"], "Approved prepared node brief");
    let resumed = body(post_json_over_tcp(addr, &format!("{connect}/resume"), "{}").await, 201);
    let process = OwnedNode::open(&resumed);
    assert_eq!(resumed["conversationId"], manager["conversationId"]);
    assert_ne!(resumed["runId"], manager["runId"]);
    assert_eq!(resumed["messages"], stored["messages"]);
    let answer = |run: &Value| json!({"runId":run,"confirmationId":"node:review","approved":true}).to_string();
    assert_eq!(body(post_json_over_tcp(addr, &confirm, &answer(&manager["runId"])).await, 409)["code"], "durable-run-mismatch");
    assert_eq!(body(post_json_over_tcp(addr, &confirm, &answer(&resumed["runId"])).await, 200)["approved"], true);
    body(post_json_over_tcp(addr, &release, &json!({"runId":resumed["runId"]}).to_string()).await, 200);
    process.assert_exited().await;
    drop(server);
    setup.fixture.close();
}

#[tokio::test]
async fn native_scheduler_lifecycle_recovers_receipt_written_before_ready() {
    let setup = SchedulerFixture::new();
    fs::write(&setup.map, setup.definition("Committed before the exit").to_string()).unwrap();
    let server = setup.start().await;
    let preview = post_json_over_tcp(server.addr(), PREVIEW, &options("cut before ready").to_string()).await;
    assert_eq!(preview.status, 200, "{}", preview.body);
    let commit = launch_commit_path(&preview);
    let first = approve(&server, &commit).await;
    let manager = &first["chat"];
    assert_eq!(manager["status"], "released");
    assert_eq!(manager["conversationId"], 17);
    assert_eq!(approve(&server, &commit).await, first);
    let id = manager["chatId"].as_str().unwrap();
    let url = format!("{CREATE}/{id}");
    let resumed = body(post_json_over_tcp(server.addr(), &format!("{url}/resume"), "{}").await, 201);
    let process = OwnedNode::open(&resumed);
    assert_eq!(resumed["conversationId"], manager["conversationId"]);
    assert_eq!(resumed["messages"][1]["text"], "Committed before the exit");
    body(post_json_over_tcp(server.addr(), &format!("{url}/release"), &json!({"runId":resumed["runId"]}).to_string()).await, 200);
    process.assert_exited().await;
    drop(server);
    setup.fixture.close();
}

const SCRIPT_DRIVER: &str = r#"
import assert from 'node:assert/strict';
import { existsSync, readFileSync, renameSync, watch, writeFileSync } from 'node:fs';
import { createInterface } from 'node:readline';
const lines = createInterface({ input: process.stdin })[Symbol.asyncIterator]();
const init = JSON.parse((await lines.next()).value);
const { chatId, runId, database, nativeMap } = init;
const send = frame => new Promise(resolve => process.stdout.write(JSON.stringify({ chatId, runId, ...frame }) + '\n', resolve));
const read = () => JSON.parse(readFileSync(database, 'utf8'));
if (process.argv.includes('--map-launch')) {
  await send({ type:'mapLaunchResult', commandId:init.commandId, launchId:init.launchId, receipt:read().receipt });
} else if (process.argv.includes('--history')) {
  await send({ type:'historyEnd', conversationId:17 });
} else {
  const restored = init.conversationId !== undefined;
  const record = restored ? read() : { receipt:{launchId:chatId, callId:`scheduler:${chatId}`, conversationId:17, anchorConversationId:11} };
  if (!restored) writeFileSync(database, JSON.stringify(record), { flag:'wx' });
  await send({ type:'ready', pid:process.pid, conversationId:11, managerConversationId:17 });
  let next = 0;
  async function op(operation, conversationId = 11) {
    const operationId = `${++next}`;
    await send({ type:'operation', operationId, conversationId, operation });
    return operationId;
  }
  async function receive() {
    for (;;) {
      const { done, value } = await lines.next();
      assert.ok(!done, 'host closed before operation result');
      const frame = JSON.parse(value);
      if (frame.type === 'resume') continue;
      assert.equal(frame.type, 'operationResult');
      return frame;
    }
  }
  async function reply(operation, conversationId) {
    const operationId = await op(operation, conversationId);
    const frame = await receive();
    assert.equal(frame.operationId, operationId);
    return frame;
  }
  function accepted(frame) { assert.equal(frame.ok, true, JSON.stringify(frame)); return frame.value; }
  function rejected(frame, code) { assert.equal(frame.ok, false); assert.equal(frame.error.code, code); }
  const call = async operation => accepted(await reply(operation));
  const awaiting = parent => ({ type:'nativeAwaitScript', parent });
  const blocked = result => {
    assert.equal(result.canComplete, false);
    assert.deepEqual(result.outputs, []);
    assert.ok(result.body);
  };
  async function prepare(nodeId, request, dependencies = []) {
    const node = nativeMap.definition.nodes[nodeId];
    const parent = { callId:record.receipt.callId, nodeId, attemptId:request };
    const resolve = { type:'nativeResolveNode', parent, map:nativeMap.map, target:node.target, request, dependencies };
    if (nodeId === 'W1') resolve.parameters = nativeMap.parameters;
    const prepared = await call(resolve);
    assert.equal(prepared.kind, 'script');
    return { type:'nativeLaunchScript', parent, input:prepared.input, request, expectedOutputs:node.outputs };
  }
  if (restored) {
    assert.equal(init.conversationId, record.receipt.anchorConversationId);
    const outcome = await call(awaiting(record.launch.parent));
    if (record.settled) assert.deepEqual(outcome, record.settled);
    else {
      blocked(outcome);
      assert.match(outcome.body, /not confirmed/);
    }
    assert.deepEqual(await call(record.launch), record.started);
    assert.deepEqual(await call(awaiting(record.launch.parent)), outcome);
    writeFileSync('script-resumed.json', JSON.stringify(outcome));
  } else if (nativeMap.request === 'host-stop') {
    const launch = await prepare('W1', 'stopped');
    const started = await call(launch);
    assert.ok(Number.isInteger(started.pid) && started.pid > 0);
    if (!existsSync('starts-stopped')) await new Promise(resolve => {
      const watcher = watch('.', check);
      function check() { if (existsSync('starts-stopped')) { watcher.close(); resolve(); } }
      check();
    });
    writeFileSync(database, JSON.stringify({ ...record, launch, started }));
    await op(awaiting(launch.parent));
    writeFileSync('script-started.json', JSON.stringify(started));
  } else {
    const launch = await prepare('W1', 'gated');
    rejected(await reply(launch, 17), 'durable-operation-forbidden');
    rejected(await reply({ ...launch, expectedOutputs:[] }), 'durable-operation-invalid');
    const started = await call(launch);
    assert.ok(Number.isInteger(started.pid) && started.pid > 0);
    assert.deepEqual(await call(launch), started);
    const a = await op(awaiting(launch.parent));
    const b = await op(awaiting(launch.parent));
    writeFileSync('gate-gated', '', { flag:'wx' });
    const frames = [await receive(), await receive()];
    assert.deepEqual(frames.map(frame => frame.operationId).sort(), [a, b].sort());
    const settled = accepted(frames[0]);
    assert.deepEqual(accepted(frames[1]), settled);
    assert.equal(settled.canComplete, true);
    assert.equal(settled.outputs.length, 1);
    assert.equal(settled.outputs[0].id, 'cloned_repository');
    assert.deepEqual(JSON.parse(readFileSync(settled.outputs[0].path, 'utf8')), nativeMap.parameters.clone_request);
    assert.deepEqual(await call(awaiting(launch.parent)), settled);
    rejected(await reply(awaiting({ ...launch.parent, nodeId:'W2' })), 'durable-operation-invalid');
    const dependencies = [{ nodeId:'W1', outputs:settled.outputs }];
    for (const mode of ['failure', 'invalid']) {
      const attempt = await prepare('W2', mode, dependencies);
      const started = await call(attempt);
      const result = await call(awaiting(attempt.parent));
      blocked(result);
      assert.match(result.body, mode === 'failure' ? /fixture-failure/ : /invalid-output/);
      assert.deepEqual(await call(attempt), started);
      assert.deepEqual(await call(awaiting(attempt.parent)), result);
      assert.equal(readFileSync(`starts-${mode}`, 'utf8'), 'started\n');
    }
    const attempt = await prepare('W2', 'startup-failed', dependencies);
    const input = settled.outputs[0].path;
    renameSync(input, input + '.hidden');
    rejected(await reply(attempt), 'durable-native-node-launch');
    renameSync(input + '.hidden', input);
    rejected(await reply(attempt), 'durable-native-node-launch');
    blocked(await call(awaiting(attempt.parent)));
    assert.ok(!existsSync('starts-startup-failed'));
    assert.equal(readFileSync('starts-gated', 'utf8'), 'started\n');
    writeFileSync(database, JSON.stringify({ ...record, launch, started, settled }));
    writeFileSync('script-results.json', JSON.stringify(settled));
  }
  for await (const line of lines) {
    // A stopped script must not produce a terminal report before the backend exits.
    assert.equal(JSON.parse(line).type, 'resume');
  }
}
await lines.return();
"#;

const SCRIPT_PROBE: &str = r#"
import { appendFileSync, existsSync, watch } from 'node:fs';
import { join } from 'node:path';
export default async function(ctx) {
  appendFileSync(join(ctx.zone, `starts-${ctx.input}`), 'started\n');
  if (ctx.input === 'gated' || ctx.input === 'stopped') {
    const gate = join(ctx.zone, `gate-${ctx.input}`);
    if (!existsSync(gate)) await new Promise(resolve => {
      const watcher = watch(ctx.zone, check);
      function check() { if (existsSync(gate)) { watcher.close(); resolve(); } }
      check();
    });
  }
  const id = ctx.outputRule[0]?.id;
  const source = id === 'cloned_repository' ? 'clone_request' : 'cloned_repository';
  if (ctx.inputs.length !== 1 || ctx.inputs[0].id !== source) throw Error('wrong input binding');
  const document = await ctx.host('read_json', { path:ctx.inputs[0].path });
  if (document.github_url !== 'https://github.com/fixture/native') throw Error('wrong named input');
  const output = await ctx.host('material', { id, document });
  if (ctx.input === 'failure') return { status:'failure', outputs:[output], failure:{code:'fixture-failure'} };
  if (ctx.input === 'invalid') return { status:'success', outputs:[{ ...output, path:'relative.json' }] };
  return { status:'success', outputs:[output] };
}
"#;

fn script_fixture() -> SchedulerFixture {
    let setup = SchedulerFixture::with_driver(SCRIPT_DRIVER);
    let config = Config::load(&setup.source).unwrap();
    let scripts = config.scheduler.bot_directory.parent().unwrap().join("scripts");
    fs::create_dir_all(&scripts).unwrap();
    fs::write(scripts.join("probe.ts"), SCRIPT_PROBE).unwrap();
    fs::write(config.scheduler.bot_directory.join("script.json"), json!({
        "id":"script","name":"Script probe","when":"","description":"","input_rule":"","output_rule":"","script":"probe.ts"
    }).to_string()).unwrap();
    fs::write(&setup.map, json!({"title":"Native script probes","description":"",
        "map_input_rule":{"files":[{"id":"clone_request","required":true,"parameters":"json"}]},
        "nodes":{
            "W1":{"title":"W1","bot_id":"script","auto_approved":true,"input":"","zone":"runtime-zone","blocked_by":[],
                "input_rule":[{"type":"run","id":"clone_request","run_file_ref":"clone_request"}],"output_rule":[{"id":"cloned_repository"}]},
            "W2":{"title":"W2","bot_id":"script","auto_approved":true,"input":"","zone":"runtime-zone","blocked_by":["W1"],
                "input_rule":[{"type":"node","id":"cloned_repository","source_node_ref":"W1","node_output_ref":"cloned_repository"}],
                "output_rule":[{"id":"registered_zone"}]}
        }
    }).to_string()).unwrap();
    setup
}

async fn start_script_map(setup: &SchedulerFixture, server: &Backend, mode: &str) -> Value {
    let mut input = options(mode);
    input["parameters"] = json!({"clone_request":{"github_url":"https://github.com/fixture/native","parent_directory":setup.fixture.path("zone")}});
    let preview = post_json_over_tcp(server.addr(), PREVIEW, &input.to_string()).await;
    assert_eq!(preview.status, 200, "{}", preview.body);
    approve(server, &launch_commit_path(&preview)).await["chat"].clone()
}

async fn script_evidence(setup: &SchedulerFixture, name: &str) -> Value {
    let path = setup.fixture.path(&format!("zone/{name}"));
    timeout(WAIT, async {
        loop {
            if let Some(value) = fs::read(&path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()) { return value; }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.unwrap_or_else(|_| panic!("native script driver did not write {name}"))
}

#[tokio::test]
async fn native_script_results_replay_but_failed_or_invalid_outputs_never_escape() {
    let setup = script_fixture();
    let server = setup.start().await;
    let chat = start_script_map(&setup, &server, "check-results").await;
    let process = OwnedNode::open(&chat);
    let settled = script_evidence(&setup, "script-results.json").await;
    assert_eq!(settled["canComplete"], true);
    let id = chat["chatId"].as_str().unwrap();
    let url = format!("{CREATE}/{id}");
    body(post_json_over_tcp(server.addr(), &format!("{url}/release"), &json!({"runId":chat["runId"]}).to_string()).await, 200);
    process.assert_exited().await;
    drop(server);
    let server = Backend::start(&setup.fixture, &setup.source).await;
    let resumed = body(post_json_over_tcp(server.addr(), &format!("{url}/resume"), "{}").await, 201);
    let process = OwnedNode::open(&resumed);
    assert_eq!(script_evidence(&setup, "script-resumed.json").await, settled);
    assert_eq!(fs::read_to_string(setup.fixture.path("zone/starts-gated")).unwrap(), "started\n");
    body(post_json_over_tcp(server.addr(), &format!("{url}/release"), &json!({"runId":resumed["runId"]}).to_string()).await, 200);
    process.assert_exited().await;
    drop(server);
    setup.fixture.close();
}

#[tokio::test]
async fn native_script_host_stop_replays_startup_without_inventing_an_outcome() {
    let setup = script_fixture();
    let server = setup.start().await;
    let chat = start_script_map(&setup, &server, "host-stop").await;
    let process = OwnedNode::open(&chat);
    script_evidence(&setup, "script-started.json").await;
    drop(server);
    process.assert_exited().await;
    let server = Backend::start(&setup.fixture, &setup.source).await;
    let id = chat["chatId"].as_str().unwrap();
    let resumed = body(post_json_over_tcp(server.addr(), &format!("{CREATE}/{id}/resume"), "{}").await, 201);
    let process = OwnedNode::open(&resumed);
    let outcome = script_evidence(&setup, "script-resumed.json").await;
    assert_eq!(outcome["canComplete"], false);
    assert_eq!(fs::read_to_string(setup.fixture.path("zone/starts-stopped")).unwrap(), "started\n");
    body(post_json_over_tcp(server.addr(), &format!("{CREATE}/{id}/release"), &json!({"runId":resumed["runId"]}).to_string()).await, 200);
    process.assert_exited().await;
    drop(server);
    setup.fixture.close();
}

#[tokio::test]
async fn trigger_validation_accepts_durable_map_parameters() {
    let setup = SchedulerFixture::new();
    let map_dir = setup.map.parent().unwrap();
    let bot_dir = setup.fixture.path("meta-data/bots");
    let zone = setup.fixture.path("zone");
    fs::write(map_dir.join("trigger.json"), json!({
        "title": "Trigger map", "description": "",
        "map_input_rule": {"files": [{"id": "clone_request", "required": true, "parameters": "json",
            "schema": {"type": "object", "properties": {"github_url": {"type": "string", "minLength": 1}, "parent_directory": {"type": "string", "minLength": 1}},
                "required": ["github_url", "parent_directory"], "additionalProperties": false}}]},
        "nodes": {"work": {"title": "Work", "bot_id": "worker", "input": "Read the parameter", "zone": "runtime-zone", "blocked_by": [],
            "input_rule": [{"type": "run", "id": "clone_request", "run_file_ref": "clone_request"}]}}
    }).to_string()).unwrap();
    fs::write(bot_dir.join("trigger.json"), json!({"id": "trigger", "name": "Trigger", "when": "", "description": "",
        "input_rule": "", "output_rule": "", "map_file": "trigger.json"}).to_string()).unwrap();
    let server = setup.start().await;
    let action = json!({"type": "call_bot", "bot_id": "trigger", "manager_task_id": "manager", "zone_id": "runtime-zone",
        "input": "Trigger input", "file_inputs": [],
        "parameters": {"clone_request": {"github_url": "https://github.com/example/repo", "parent_directory": zone}}});
    let response = post_json_over_tcp(server.addr(), "/api/triggers/validate-action", &json!({"action": action}).to_string()).await;
    assert_eq!(response.status, 200, "{}", response.body);
    assert_eq!(serde_json::from_str::<Value>(&response.body).unwrap(), json!({"valid": true}));
    let mut missing = action.clone();
    missing["parameters"]["clone_request"].as_object_mut().unwrap().remove("parent_directory");
    let response = post_json_over_tcp(server.addr(), "/api/triggers/validate-action", &json!({"action": missing}).to_string()).await;
    assert_eq!(response.status, 400, "{}", response.body);
}

#[tokio::test]
async fn durable_trigger_starts_a_manager_map() {
    let setup = SchedulerFixture::new();
    let bot_dir = setup.fixture.path("meta-data/bots");
    let zone = setup.fixture.path("zone");
    fs::write(&setup.map, json!({
        "title": "Trigger map", "description": "",
        "map_input_rule": {"files": [{"id": "clone_request", "required": true, "parameters": "json",
            "schema": {"type": "object", "properties": {"github_url": {"type": "string", "minLength": 1}, "parent_directory": {"type": "string", "minLength": 1}},
                "required": ["github_url", "parent_directory"], "additionalProperties": false}}]},
        "nodes": {"work": {"title": "Work", "bot_id": "worker", "input": "Read the parameter", "zone": "runtime-zone", "blocked_by": [],
            "input_rule": [{"type": "run", "id": "clone_request", "run_file_ref": "clone_request"}]}}
    }).to_string()).unwrap();
    fs::write(bot_dir.join("trigger.json"), json!({"id": "trigger", "name": "Trigger", "when": "", "description": "",
        "input_rule": "", "output_rule": "", "map_file": "scheduler.json"}).to_string()).unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let at = chrono::DateTime::<chrono::Utc>::from_timestamp((now + 4) as i64, 0).unwrap().to_rfc3339();
    fs::write(setup.fixture.path("meta-data/triggers.json"), json!([{
        "id": "durable-trigger", "enabled": true, "condition": {"type": "once", "at": at},
        "action": {"type": "call_bot", "bot_id": "trigger", "manager_task_id": "manager", "zone_id": "runtime-zone",
            "input": "Trigger input", "file_inputs": [],
            "parameters": {"clone_request": {"github_url": "https://github.com/example/repo", "parent_directory": zone}}},
        "fallbacks": []
    }]).to_string()).unwrap();
    let server = setup.start().await;
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    let mut manager = None;
    while std::time::Instant::now() < deadline {
        let response = get_over_tcp(server.addr(), "/api/chats/pi-durable").await;
        if response.status == 200 {
            let body: Value = serde_json::from_str(&response.body).unwrap();
            if let Some(chat) = body["chats"].as_array().and_then(|chats| chats.iter().find(|chat| chat["name"].as_str().is_some_and(|name| name.contains("Trigger map")))) {
                manager = Some(chat.clone());
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let manager = manager.expect("durable trigger manager did not start");
    let id = manager["chatId"].as_str().unwrap();
    let release = post_json_over_tcp(server.addr(), &format!("/api/chats/pi-durable/{id}/release"), &json!({"runId": manager["runId"]}).to_string()).await;
    assert_eq!(release.status, 200, "{}", release.body);
}
