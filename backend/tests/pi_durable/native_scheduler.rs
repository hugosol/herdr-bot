use super::{history_resume::Backend, *};
use super::super::common::{AgentCredentials, HttpResponse, launch_commit_path};

#[path = "external_node.rs"]
mod external_node;

const PREVIEW: &str = "/api/scheduler/maps/scheduler.json/launch-preview";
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
const { agentId, runId, database, nativeMap } = init;
const send = frame => new Promise(resolve => process.stdout.write(JSON.stringify({ agentId, runId, ...frame }) + '\n', resolve));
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
  assert.equal(init.launchId, agentId);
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
  assert.equal(nativeMap.launchId, agentId);
  let record;
  if (init.conversationId === undefined) {
    assert.equal(init.managerConversationId, undefined);
    assert.equal(nativeMap.map, 'scheduler.json');
    assert.equal(init.model, 'fixture/mechanical');
    assert.equal(nativeMap.thinkingLevel, 'high');
    assert.equal(nativeMap.instructions, 'Use the approved scope.\nKeep findings concise.');
    assert.equal(realpathSync(process.cwd()), realpathSync(init.cwd));
    record = { receipt:{ launchId:agentId, callId:`scheduler:${agentId}`, conversationId:17, anchorConversationId:11 },
      request:nativeMap.request, nodeRequest:nativeMap.definition.nodes.work.request, parameters:nativeMap.parameters,
      files:nativeMap.files };
    if (nativeMap.files) {
      assert.deepEqual(nativeMap.files.map(file => file.id), ['brief']);
      assert.ok(nativeMap.files[0].path.endsWith('brief.txt'));
    }
    if (nativeMap.parameters) {
      const { variables, inputBindings, nodes } = nativeMap.definition;
      await send({ type:'operation', operationId:'prepare', conversationId:11, operation:{ type:'nativePrepareFiles',
        callId:record.receipt.callId, variables, inputBindings, parameters:nativeMap.parameters } });
      const prepared = JSON.parse((await lines.next()).value);
      assert.equal(prepared.ok, true, JSON.stringify(prepared));
      const paths = new Map(prepared.value.map(({ id, path }) => [id, path]));
      const url = paths.get(nodes.work.inputBindings.repository);
      const directory = paths.get(nodes.work.inputBindings.destination);
      assert.notEqual(url, directory);
      assert.equal(readFileSync(url, 'utf8'), nativeMap.parameters.github_url);
      assert.equal(readFileSync(directory, 'utf8'), nativeMap.parameters.parent_directory);
    }
    writeFileSync(database, JSON.stringify(record), { flag:'wx' });
    if (nativeMap.request === 'cut before ready') process.exit(0);
  } else {
    record = stored();
    authorize(record);
    assert.deepEqual(nativeMap, { launchId:agentId });
    await transcript(record);
  }
  await send({ type:'ready', pid:process.pid, conversationId:11, managerConversationId:17 });
  await send({ type:'operation', operationId:'chief-authority', conversationId:11, operation:{ type:'nativeAuthorizeChief' } });
  await send({ type:'nativeProjection', calls:[{callId:record.receipt.callId, conversationId:record.receipt.conversationId}], confirmations:[
    {confirmationId:'node:review',title:'Review next node',message:'Approval belongs to the manager',expiresAt:null,replaySafe:true},
  ] });
  for await (const line of lines) {
    const frame = JSON.parse(line);
    if (frame.type === 'resume') continue;
    if (frame.type === 'operationResult' && frame.operationId === 'chief-authority') {
      writeFileSync('scheduler-chief-authority.json', JSON.stringify(frame));
      continue;
    }
    if (frame.type === 'nativeNode') {
      const value = frame.action === 'context'
        ? { runId:'call', nodeId:'work', executionId:'exec-1', autoApproved:false, approved:false, approvalSource:null }
        : frame.action === 'approve'
        ? { runId:'call', nodeId:'work', executionId:frame.executionId, autoApproved:false, approved:true, approvalSource:frame.source, changed:true }
        : { saved:true, reportId:frame.report.reportId, received:[], missing:[] };
      await send({ type:'nativeNodeResult', commandId:frame.commandId, ok:true, value });
      continue;
    }
    if (frame.type === 'input') {
      await send({ type:'inputAccepted', commandId:frame.commandId, submissionId:7 });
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

async fn assert_empty_history(addr: std::net::SocketAddr) {
    let history = body(get_over_tcp(addr, &format!("{CREATE}/history")).await, 200);
    assert_eq!(history, json!({"agents":[], "page":1, "pageSize":50, "total":0, "totalPages":1}));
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
        let source = fixture.native_driver(source_driver);
        Self::configured(fixture, source)
    }

    fn configured(fixture: Fixture, source: PathBuf) -> Self {
        let config = Config::load(&source).unwrap();
        fs::create_dir_all(fixture.path("meta-data")).unwrap();
        fs::write(fixture.path("meta-data/task-options.toml"), include_str!("../../../meta-data/task-options.toml")
            .replace("openai-codex/gpt-6.2-sol", "fixture/mechanical")).unwrap();
        fs::write(fixture.path("meta-data/tasks.json"), json!({"tasks":[
            {"id":"manager","name":"Manager","harness":"pi-durable","taskType":"manager",
             "model":"gpt-6.2-sol","thinking":"high","skill":null,"prompt":INSTRUCTIONS},
            {"id":"worker","name":"Worker","harness":"omp","taskType":"normal",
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
        json!({"title":"Scheduler map","description":"","variables":[],"nodes":{
            "work":{"title":"Work","bot_id":"worker","input_message":node_request,"dock":"runtime-dock","blocked_by":[]}
        }})
    }

    fn repository_map(&self, title: &str) -> Value {
        let mut map = self.definition("Read the repository and destination files");
        map["title"] = title.into();
        map["variables"] = json!([{"id":"url"},{"id":"directory"}]);
        map["inputs"] = json!({
            "github_url":{"variable":"url","mode":"text","required":true},
            "parent_directory":{"variable":"directory","mode":"text","required":true}
        });
        map["nodes"]["work"]["inputs"] = json!({"repository":"url","destination":"directory"});
        map
    }

    async fn start(&self) -> Backend {
        let server = Backend::start(&self.fixture, &self.source).await;
        body(post_json_over_tcp(server.addr(), "/api/docks", &json!({"id":"runtime-dock","path":self.fixture.path("dock")}).to_string()).await, 200);
        server
    }
}

fn options(request: &str) -> Value {
    json!({"managerTaskId":"manager","dock":"runtime-dock","userInput":request})
}

fn assert_numbered_name(name: &Value, expected: &str) {
    let (title, number) = name.as_str().unwrap().rsplit_once(" · ").unwrap();
    assert_eq!(title, expected);
    assert_eq!(number.len(), 6);
    assert!(number.bytes().all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f')));
}

async fn approve(server: &Backend, commit: &str) -> Value {
    let result = body(post_json_over_tcp(server.addr(), commit, r#"{"approved":true}"#).await, 200);
    assert_eq!(result["kind"], "console");
    result
}

#[tokio::test]
async fn native_scheduler_previews_wait_for_approval_but_not_across_restarts() {
    let setup = SchedulerFixture::new();
    fs::write(&setup.map, setup.definition("Wait for approval").to_string()).unwrap();
    let server = setup.start().await;
    let preview = body(post_json_over_tcp(server.addr(), PREVIEW, &options(REQUEST).to_string()).await, 200);
    assert_eq!(preview.get("expiresAt"), Some(&Value::Null));
    let id = preview["previewId"].as_str().unwrap();
    let receipt = format!("/api/workflow/launches/{id}");
    let journal = setup.fixture.data_root().join("workflow-runs.launches").join(format!("{id}.json"));
    let mut saved: Value = serde_json::from_slice(&fs::read(&journal).unwrap()).unwrap();
    assert!(saved.get("deadline").is_none());
    saved["deadline"] = json!(0);
    fs::write(journal, saved.to_string()).unwrap();
    assert_eq!(body(get_over_tcp(server.addr(), &receipt).await, 409)["code"], "launch-pending");
    assert_empty_history(server.addr()).await;
    drop(server);

    let server = Backend::start(&setup.fixture, &setup.source).await;
    assert_eq!(body(get_over_tcp(server.addr(), &receipt).await, 409)["code"], "launch-preview-expired");
    let commit = post_json_over_tcp(server.addr(), &format!("{receipt}/commit"), r#"{"approved":true}"#).await;
    assert_eq!(body(commit, 409)["code"], "launch-preview-expired");
    assert_empty_history(server.addr()).await;
    drop(server);
    setup.fixture.close().await;
}

#[tokio::test]
async fn native_scheduler_quick_title_names_the_manager_without_changing_map_input() {
    let setup = SchedulerFixture::new();
    let mut map = setup.definition("Inspect the request");
    let source = map.to_string();
    fs::write(&setup.map, &source).unwrap();
    let server = setup.start().await;
    let addr = server.addr();
    let mut form = options(REQUEST);
    form["expectedMapSource"] = source.into();
    form["quickTitle"] = json!("Review\nagain");
    let invalid = body(post_json_over_tcp(addr, PREVIEW, &form.to_string()).await, 400);
    assert_eq!(invalid["code"], "invalid-quick-title");

    form["quickTitle"] = json!("  \t ");
    let numbered = body(post_json_over_tcp(addr, PREVIEW, &form.to_string()).await, 200);
    assert_numbered_name(&numbered["title"], "Scheduler map");
    form["quickTitle"] = json!("  复核 {agent.no}  ");
    let preview = body(post_json_over_tcp(addr, PREVIEW, &form.to_string()).await, 200);
    assert_eq!(preview["title"], "Scheduler map · 复核 {agent.no}");
    let display: Value = serde_json::from_str(preview["message"].as_str().unwrap()).unwrap();
    assert_eq!(display["businessInput"], REQUEST);
    assert_eq!(display["parameters"], json!({}));
    assert_empty_history(addr).await;

    let second = body(post_json_over_tcp(addr, PREVIEW, &form.to_string()).await, 200);
    assert_ne!(second["previewId"], preview["previewId"]);
    assert_eq!(second["title"], preview["title"]);
    for launch in [&preview, &second] {
        let id = launch["previewId"].as_str().unwrap();
        let receipt = format!("/api/workflow/launches/{id}");
        let result = approve(&server, &format!("{receipt}/commit")).await;
        let manager = &result["agent"];
        let process = OwnedNode::open(manager);
        assert_eq!(manager["agentId"], id);
        assert_eq!(manager["name"], launch["title"]);
        assert_eq!(body(get_over_tcp(addr, &receipt).await, 200), result);
        body(post_json_over_tcp(addr, &format!("{CREATE}/{id}/release"), &json!({"runId":manager["runId"]}).to_string()).await, 200);
        process.assert_exited().await;
    }
    drop(server);

    map["title"] = json!("Renamed map");
    fs::write(&setup.map, map.to_string()).unwrap();
    let server = Backend::start(&setup.fixture, &setup.source).await;
    let list = body(get_over_tcp(server.addr(), &format!("{CREATE}/history")).await, 200);
    assert_eq!(list["total"], 2);
    for launch in [&preview, &second] {
        let agent = list["agents"].as_array().unwrap().iter().find(|agent| agent["agentId"] == launch["previewId"]).unwrap();
        assert_eq!(agent["name"], launch["title"]);
    }
    let id = preview["previewId"].as_str().unwrap();
    let detail = body(get_over_tcp(server.addr(), &format!("{CREATE}/history/{id}")).await, 200);
    assert_eq!(detail["name"], preview["title"]);
    assert_eq!(detail["launchOptions"]["quickTitle"], "复核 {agent.no}");
    assert_eq!(detail["messages"][0]["text"], REQUEST);
    drop(server);
    setup.fixture.close().await;
}

#[tokio::test]
async fn native_scheduler_freezes_approved_parameters_and_materializes_only_after_acceptance() {
    let setup = SchedulerFixture::new();
    fs::write(&setup.map, setup.repository_map("Scheduler map").to_string()).unwrap();
    let server = setup.start().await;
    let addr = server.addr();
    let dock = setup.fixture.path("dock");
    let material = setup.fixture.path("url.txt");
    let parameters = json!({"github_url":"https://github.com/example/repo","parent_directory":"  中文目录\r\n\t"});
    let mut form = options(REQUEST);
    form["parameters"] = parameters.clone();
    let mut file = options(REQUEST);
    file["fileInputs"] = json!([{"id":"github_url","path":material}]);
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
    assert_eq!(body(post_json_over_tcp(addr, &denied, r#"{"approved":true}"#).await, 409)["code"], "launch-not-approved");
    let mut partial = options(REQUEST);
    partial["parameters"] = json!({"github_url":""});
    let preview = body(post_json_over_tcp(addr, PREVIEW, &partial.to_string()).await, 200);
    let display: Value = serde_json::from_str(preview["message"].as_str().unwrap()).unwrap();
    assert_eq!(display["parameters"], json!({"github_url":""}));
    partial["parameters"] = json!({"clone_request":parameters});
    assert_eq!(body(post_json_over_tcp(addr, PREVIEW, &partial.to_string()).await, 400)["code"], "invalid-request");
    let mut duplicate = form.clone();
    duplicate["fileInputs"] = file["fileInputs"].clone();
    fs::write(&material, "https://github.com/example/repo").unwrap();
    body(post_json_over_tcp(addr, PREVIEW, &duplicate.to_string()).await, 400);
    assert_eq!(body(post_json_over_tcp(addr, PREVIEW, &file.to_string()).await, 400)["issues"][0]["code"], "run-input-invalid");
    let commit = check_preview(post_json_over_tcp(addr, PREVIEW, &form.to_string()).await);
    assert!(!dock.join(".manager-dock/.workflow").exists());
    let result = approve(&server, &commit).await;
    assert!(dock.join(".manager-dock/.workflow").is_dir());
    let manager = &result["agent"];
    let process = OwnedNode::open(manager);
    let id = manager["agentId"].as_str().unwrap();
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
    assert_eq!(body(get_over_tcp(addr, &format!("{CREATE}/history")).await, 200)["agents"].as_array().unwrap().len(), 1);
    let entries: Vec<_> = fs::read_dir(dock).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    assert!(entries.iter().all(|name| name == "scheduler-chief-authority.json" || name == ".manager-dock"), "{entries:?}");
    drop(server);
    setup.fixture.close().await;
}

#[tokio::test]
async fn native_scheduler_freezes_file_inputs_and_rejects_stale_previews() {
    let setup = SchedulerFixture::new();
    let mut map = setup.definition("Initial node brief");
    map["variables"] = json!([{"id":"draft"}]);
    map["inputs"] = json!({"brief":{"variable":"draft","mode":"file","required":false}});
    map["nodes"]["work"]["inputs"] = json!({"document":"draft"});
    fs::write(&setup.map, map.to_string()).unwrap();
    let server = setup.start().await;
    let addr = server.addr();
    let material = setup.fixture.path("brief.txt");
    fs::write(&material, "this file is frozen by reference").unwrap();
    let mut with_files = options(REQUEST);
    with_files["fileInputs"] = json!([{"id":"brief","path":&material}]);
    let tasks: Value = serde_json::from_slice(&fs::read(setup.fixture.path("meta-data/tasks.json")).unwrap()).unwrap();
    let mut changed = with_files.clone();
    changed["expectedManagerTask"] = tasks["tasks"][0].clone();
    changed["expectedManagerTask"]["prompt"] = "Changed after opening the form".into();
    assert_eq!(body(post_json_over_tcp(addr, PREVIEW, &changed.to_string()).await, 409)["code"], "launch-preview-stale");
    let preview = post_json_over_tcp(addr, PREVIEW, &with_files.to_string()).await;
    assert_eq!(preview.status, 200, "{}", preview.body);
    let commit = launch_commit_path(&preview);
    let value = body(preview, 200);
    let display: Value = serde_json::from_str(value["message"].as_str().unwrap()).unwrap();
    assert_eq!(display["materials"], json!([{"id":"brief","path":material}]));

    map["nodes"]["work"]["input_message"] = "Changed after preview".into();
    fs::write(&setup.map, map.to_string()).unwrap();
    assert_eq!(body(post_json_over_tcp(addr, &commit, r#"{"approved":true}"#).await, 409)["code"], "launch-preview-stale");

    map["inputs"]["brief"]["required"] = true.into();
    fs::write(&setup.map, map.to_string()).unwrap();
    let preview = body(post_json_over_tcp(addr, PREVIEW, &options(REQUEST).to_string()).await, 200);
    let display: Value = serde_json::from_str(preview["message"].as_str().unwrap()).unwrap();
    assert_eq!(display["materials"], json!([]));
    let mut invalid = options(REQUEST);
    invalid["fileInputs"] = json!([{"id":"brief","path":setup.fixture.path("missing.txt")}]);
    let rejection = body(post_json_over_tcp(addr, PREVIEW, &invalid.to_string()).await, 400);
    assert_eq!(rejection["issues"][0]["code"], "file-unreadable");
    invalid["fileInputs"] = json!([{"id":"brief","path":material},{"id":"brief","path":material}]);
    let rejection = body(post_json_over_tcp(addr, PREVIEW, &invalid.to_string()).await, 400);
    assert_eq!(rejection["issues"][0]["code"], "input-already-bound");

    let commit = launch_commit_path(&post_json_over_tcp(addr, PREVIEW, &with_files.to_string()).await);
    let tasks = setup.fixture.path("meta-data/tasks.json");
    let mut document: Value = serde_json::from_slice(&fs::read(&tasks).unwrap()).unwrap();
    document["tasks"][0]["cardStyle"] = json!({"front":"starfield"});
    fs::write(&tasks, document.to_string()).unwrap();
    let result = approve(&server, &commit).await;
    let manager = &result["agent"];
    let process = OwnedNode::open(manager);
    let id = manager["agentId"].as_str().unwrap();
    body(post_json_over_tcp(addr, &format!("{CREATE}/{id}/release"), &json!({"runId":manager["runId"]}).to_string()).await, 200);
    process.assert_exited().await;
    assert_eq!(body(get_over_tcp(addr, &format!("{CREATE}/history")).await, 200)["agents"].as_array().unwrap().len(), 1);
    drop(server);
    setup.fixture.close().await;
}

#[tokio::test]
async fn native_scheduler_rejects_duplicate_files_but_allows_identical_contents() {
    let setup = SchedulerFixture::new();
    let mut map = setup.definition("Compare the files");
    map["variables"] = json!([{"id":"original"},{"id":"revision"}]);
    map["inputs"] = json!({"first":{"variable":"original","mode":"file","required":true},
        "second":{"variable":"revision","mode":"file","required":true}});
    map["nodes"]["work"]["inputs"] = json!({"left":"original","right":"revision"});
    fs::write(&setup.map, map.to_string()).unwrap();
    let first = setup.fixture.path("first.txt");
    let second = setup.fixture.path("second.txt");
    fs::write(&first, "same bytes").unwrap();
    fs::write(&second, "same bytes").unwrap();
    let server = setup.start().await;
    let mut form = options(REQUEST);
    form["fileInputs"] = json!([{"id":"first","path":first},{"id":"second","path":first}]);
    let rejected = body(post_json_over_tcp(server.addr(), PREVIEW, &form.to_string()).await, 400);
    assert_eq!(rejected["issues"][0]["code"], "file-binding-conflict");
    form["fileInputs"][1]["path"] = json!(second);
    let preview = body(post_json_over_tcp(server.addr(), PREVIEW, &form.to_string()).await, 200);
    let display: Value = serde_json::from_str(preview["message"].as_str().unwrap()).unwrap();
    assert_eq!(display["materials"], form["fileInputs"]);
    assert_empty_history(server.addr()).await;
    drop(server);
    setup.fixture.close().await;
}

#[tokio::test]
async fn native_scheduler_rechecks_current_definitions_and_shared_dock_after_preview() {
    let setup = SchedulerFixture::new();
    let source = setup.definition("Shared manager and node dock").to_string();
    fs::write(&setup.map, &source).unwrap();
    let server = setup.start().await;
    let addr = server.addr();
    let mut form = options(REQUEST);
    form["expectedMapSource"] = json!(source);
    let request = form.to_string();
    fs::write(&setup.map, setup.repository_map("New required inputs").to_string()).unwrap();
    let stale = body(post_json_over_tcp(addr, PREVIEW, &request).await, 409);
    assert_eq!(stale["code"], "launch-preview-stale");
    fs::write(&setup.map, source).unwrap();
    let tasks = setup.fixture.path("meta-data/tasks.json");
    let catalog = setup.fixture.path("meta-data/task-options.toml");
    for (path, old, new) in [(&tasks, "Manager", "Updated"), (&catalog, "fixture/mechanical", "fixture/substitute")] {
        let commit = launch_commit_path(&post_json_over_tcp(addr, PREVIEW, &request).await);
        let original = fs::read_to_string(path).unwrap();
        fs::write(path, original.replace(old, new)).unwrap();
        let rejected = body(post_json_over_tcp(addr, &commit, r#"{"approved":true}"#).await, 409);
        assert_eq!(rejected["code"], "launch-preview-stale");
        fs::write(path, original).unwrap();
    }

    let original = fs::read_to_string(&tasks).unwrap();
    let mut duplicate: Value = serde_json::from_str(&original).unwrap();
    let manager = duplicate["tasks"][0].clone();
    duplicate["tasks"].as_array_mut().unwrap().push(manager);
    fs::write(&tasks, duplicate.to_string()).unwrap();
    let rejected = body(post_json_over_tcp(addr, PREVIEW, &request).await, 400);
    assert_eq!(rejected["issues"][0]["code"], "task-id-conflict");
    fs::write(&tasks, original).unwrap();

    let commit = launch_commit_path(&post_json_over_tcp(addr, PREVIEW, &request).await);
    fs::rename(setup.fixture.path("dock"), setup.fixture.path("moved")).unwrap();
    let rejected = body(post_json_over_tcp(addr, &commit, r#"{"approved":true}"#).await, 400);
    let issues = rejected["issues"].as_array().unwrap();
    assert_eq!(issues.len(), 2);
    assert!(issues.iter().all(|issue| issue["code"] == "dock-unavailable"));
    assert_eq!(issues[0]["target"], "manager");
    assert_eq!(issues[1]["target"], "node");
    assert_eq!(issues[1]["nodeId"], "work");
    assert_empty_history(addr).await;
    drop(server);
    setup.fixture.close().await;
}

#[tokio::test]
async fn native_scheduler_reports_missing_workflow_file_before_launch() {
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    fixture.append_local("core.agent.pi-durable.native_workflow.module = 'missing.mjs'");
    let setup = SchedulerFixture::configured(fixture, source);
    fs::write(&setup.map, setup.definition("No launch").to_string()).unwrap();
    let server = setup.start().await;
    let rejected = body(post_json_over_tcp(server.addr(), PREVIEW, &options(REQUEST).to_string()).await, 400);
    let issue = &rejected["issues"][0];
    assert_eq!(issue["code"], "durable-workflow-not-configured");
    assert!(issue["message"].as_str().unwrap().contains("core.agent.pi-durable.native_workflow.module"));
    drop(server);
    setup.fixture.close().await;
}

#[tokio::test]
async fn native_scheduler_preflight_checks_targets_and_rechecks_children_after_preview() {
    let setup = SchedulerFixture::new();
    let mut map = setup.definition("Review the brief");
    map["nodes"]["work"]["bot_id"] = "nested".into();
    fs::write(&setup.map, map.to_string()).unwrap();
    let server = setup.start().await;
    let addr = server.addr();
    let request = options(REQUEST).to_string();
    let check = "/api/scheduler/maps/scheduler.json/check";
    let rejected = body(post_json_over_tcp(addr, PREVIEW, &request).await, 400);
    assert_eq!(rejected["issues"][0]["code"], "node-target-invalid");
    assert_eq!(rejected["issues"][0]["botId"], "nested");
    let config = Config::load(&setup.source).unwrap();
    fs::write(config.scheduler.bot_directory.join("nested.json"), json!({
        "id":"nested","name":"Nested Map","when":"","description":"","input_rule":"","output_rule":"","map_file":"nested.json"
    }).to_string()).unwrap();
    map["nodes"]["work"]["manager_task_id"] = json!("manager");
    fs::write(&setup.map, map.to_string()).unwrap();
    let missing = body(post_json_over_tcp(addr, PREVIEW, &request).await, 400);
    assert_eq!(missing["issues"][0]["code"], "map-read-failed");
    let path = config.scheduler.map_directory.join("nested.json");
    let mut nested = setup.definition("Inspect document");
    fs::write(&path, nested.to_string()).unwrap();
    assert_eq!(body(post_json_over_tcp(addr, check, "{}").await, 200)["valid"], true);
    let commit = launch_commit_path(&post_json_over_tcp(addr, PREVIEW, &request).await);
    nested["nodes"]["work"]["blocked_by"] = json!(["missing-node"]);
    fs::write(&path, nested.to_string()).unwrap();
    let checked = body(post_json_over_tcp(addr, check, "{}").await, 200);
    assert_eq!(checked["valid"], false);
    assert_eq!(checked["issues"][0]["code"], "dependency-invalid");
    assert_eq!(checked["issues"][0]["callChain"], json!(["scheduler.json:work", "nested.json"]));
    let rejected = body(post_json_over_tcp(addr, &commit, r#"{"approved":true}"#).await, 400);
    assert_eq!(rejected["issues"][0]["code"], "dependency-invalid");
    assert_eq!(rejected["issues"][0]["callChain"], checked["issues"][0]["callChain"]);
    let mut map = setup.definition("Review the brief");
    map["nodes"]["work"]["dock"] = "missing-dock".into();
    fs::write(&setup.map, map.to_string()).unwrap();
    let rejection = body(post_json_over_tcp(addr, PREVIEW, &options(REQUEST).to_string()).await, 400);
    assert_eq!(rejection["issues"][0]["code"], "dock-not-registered");
    assert_empty_history(addr).await;
    drop(server);
    setup.fixture.close().await;
}

#[tokio::test]
async fn native_scheduler_lifecycle_recovers_receipt_written_before_ready() {
    let setup = SchedulerFixture::new();
    fs::write(&setup.map, setup.definition("Committed before the exit").to_string()).unwrap();
    let server = setup.start().await;
    let preview = post_json_over_tcp(server.addr(), PREVIEW, &options("cut before ready").to_string()).await;
    assert_eq!(preview.status, 200, "{}", preview.body);
    let commit = launch_commit_path(&preview);
    let preview = body(preview, 200);
    assert_numbered_name(&preview["title"], "Scheduler map");
    let first = approve(&server, &commit).await;
    let manager = &first["agent"];
    assert_eq!(manager["name"], preview["title"]);
    assert_eq!(manager["agentId"], preview["previewId"]);
    assert_eq!(manager["status"], "released");
    assert_eq!(manager["conversationId"], 17);
    assert_eq!(approve(&server, &commit).await, first);
    let preview_id = preview["previewId"].as_str().unwrap();
    let journal = setup.fixture.data_root().join("workflow-runs.launches").join(format!("{preview_id}.json"));
    let previous = json!({"stage":"accepted","result":{"kind":"orchestrate","agent":manager}});
    fs::write(journal, previous.to_string()).unwrap();
    assert_eq!(approve(&server, &commit).await, first);
    let id = manager["agentId"].as_str().unwrap();
    let url = format!("{CREATE}/{id}");
    let recorded = setup.fixture.history_record(id).unwrap();
    assert_eq!(recorded["launchRunId"], manager["runId"]);
    assert_eq!(recorded["anchorConversationId"], 11);
    assert_eq!(recorded["conversationId"], 17);
    drop(server);

    // Leave the pending launch and native receipt as if the backend stopped before recording the manager.
    assert_eq!(setup.fixture.history_db(rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)
        .execute("DELETE FROM inner_agents WHERE agent_id = ?1", [id]).unwrap(), 1);
    let server = Backend::start(&setup.fixture, &setup.source).await;
    assert_empty_history(server.addr()).await;
    assert!(setup.fixture.history_record(id).is_none());
    let bundle = setup.fixture.path(CLI);
    let moved = setup.fixture.path("driver.mjs");
    fs::rename(&bundle, &moved).unwrap();
    let missing = body(get_over_tcp(server.addr(), &format!("{CREATE}/history/{id}")).await, 502);
    assert_eq!(missing["code"], "cli-not-found");
    assert!(setup.fixture.history_record(id).is_none(), "pending launch alone published a manager");
    fs::rename(&moved, &bundle).unwrap();
    let detail = body(get_over_tcp(server.addr(), &format!("{CREATE}/history/{id}")).await, 200);
    assert_eq!(detail["messages"][1]["text"], "Committed before the exit");
    let recovered = setup.fixture.history_record(id).unwrap();
    for field in ["agentId", "launchRunId", "anchorConversationId", "conversationId", "purpose", "instructions", "launchOptions"] {
        assert_eq!(recovered[field], recorded[field], "recovered {field}");
    }
    let list = body(get_over_tcp(server.addr(), &format!("{CREATE}/history")).await, 200);
    assert_eq!(list["total"], 1);
    assert_eq!(list["agents"][0]["agentId"], id);
    assert_eq!(list["agents"][0]["name"], preview["title"]);
    let resumed = body(post_json_over_tcp(server.addr(), &format!("{url}/resume"), "{}").await, 201);
    let process = OwnedNode::open(&resumed);
    assert_eq!(resumed["conversationId"], manager["conversationId"]);
    assert_eq!(resumed["messages"][1]["text"], "Committed before the exit");
    assert_eq!(setup.fixture.history_record(id).unwrap(), recovered);
    body(post_json_over_tcp(server.addr(), &format!("{url}/release"), &json!({"runId":resumed["runId"]}).to_string()).await, 200);
    process.assert_exited().await;
    drop(server);
    setup.fixture.close().await;
}

const SCRIPT_DRIVER: &str = r#"
import assert from 'node:assert/strict';
import { existsSync, readFileSync, renameSync, watch, writeFileSync } from 'node:fs';
import { createInterface } from 'node:readline';
const lines = createInterface({ input: process.stdin })[Symbol.asyncIterator]();
const init = JSON.parse((await lines.next()).value);
const { agentId, runId, database, nativeMap } = init;
const send = frame => new Promise(resolve => process.stdout.write(JSON.stringify({ agentId, runId, ...frame }) + '\n', resolve));
const read = () => JSON.parse(readFileSync(database, 'utf8'));
if (process.argv.includes('--map-launch')) {
  await send({ type:'mapLaunchResult', commandId:init.commandId, launchId:init.launchId, receipt:read().receipt });
} else if (process.argv.includes('--history')) {
  await send({ type:'historyEnd', conversationId:17 });
} else {
  const restored = init.conversationId !== undefined;
  const record = restored ? read() : { receipt:{launchId:agentId, callId:`scheduler:${agentId}`, conversationId:17, anchorConversationId:11} };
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
  async function prepare(nodeId, request, files) {
    const { variables, inputBindings, nodes } = nativeMap.definition;
    const node = nodes[nodeId];
    const parent = { callId:record.receipt.callId, nodeId, attemptId:request };
    if (nodeId === 'W1') {
      const bindings = await call({ type:'nativePrepareFiles', callId:parent.callId,
        variables, inputBindings, parameters:nativeMap.parameters });
      files = Object.entries(node.inputBindings).map(([id, variable]) => ({ ...bindings.find(file => file.id === variable), id }));
    }
    const prepared = await call({ type:'nativeResolveNode', parent, map:nativeMap.map, target:node.target, request, files });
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
    rejected(await reply(launch, 17), 'console-operation-forbidden');
    rejected(await reply({ ...launch, expectedOutputs:[] }), 'console-operation-invalid');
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
    assert.deepEqual(JSON.parse(readFileSync(settled.outputs[0].path, 'utf8')), nativeMap.parameters);
    assert.deepEqual(await call(awaiting(launch.parent)), settled);
    rejected(await reply(awaiting({ ...launch.parent, nodeId:'W2' })), 'console-operation-invalid');
    const files = [{ id:'repository', path:settled.outputs[0].path }];
    for (const [mode, diagnostic] of [['failure', /fixture-failure/], ['invalid', /invalid-output/], ['missing', /missing-output/]]) {
      const attempt = await prepare('W2', mode, files);
      const started = await call(attempt);
      const result = await call(awaiting(attempt.parent));
      blocked(result);
      assert.match(result.body, diagnostic);
      assert.deepEqual(await call(attempt), started);
      assert.deepEqual(await call(awaiting(attempt.parent)), result);
      assert.equal(readFileSync(`starts-${mode}`, 'utf8'), 'started\n');
    }
    const attempt = await prepare('W2', 'startup-failed', files);
    const input = settled.outputs[0].path;
    renameSync(input, input + '.hidden');
    rejected(await reply(attempt), 'console-native-node-launch');
    renameSync(input + '.hidden', input);
    rejected(await reply(attempt), 'console-native-node-launch');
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
  appendFileSync(join(ctx.dock, `starts-${ctx.input}`), 'started\n');
  if (ctx.input === 'gated' || ctx.input === 'stopped') {
    const gate = join(ctx.dock, `gate-${ctx.input}`);
    if (!existsSync(gate)) await new Promise(resolve => {
      const watcher = watch(ctx.dock, check);
      function check() { if (existsSync(gate)) { watcher.close(); resolve(); } }
      check();
    });
  }
  const id = ctx.outputRule[0]?.id;
  let document;
  if (id === 'cloned_repository') {
    if (ctx.inputs.length !== 2) throw Error('wrong text inputs');
    document = {};
    for (const file of ctx.inputs) document[file.id] = await ctx.host('read_text', { path:file.path });
  } else {
    if (ctx.inputs.length !== 1 || ctx.inputs[0].id !== 'repository') throw Error('wrong input binding');
    document = await ctx.host('read_json', { path:ctx.inputs[0].path });
  }
  if (document.github_url !== 'https://github.com/fixture/native') throw Error('wrong named input');
  if (ctx.input === 'missing') return { status:'success', outputs:[] };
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
        "variables":[{"id":"url"},{"id":"directory"},{"id":"checkout"},{"id":"registration"}],
        "inputs":{"github_url":{"variable":"url","mode":"text","required":true},
            "parent_directory":{"variable":"directory","mode":"text","required":true}},
        "outputs":{"result":"registration"},
        "nodes":{
            "W1":{"title":"W1","bot_id":"script","auto_approved":true,"input_message":"","dock":"runtime-dock","blocked_by":[],
                "inputs":{"github_url":"url","parent_directory":"directory"},"outputs":{"cloned_repository":"checkout"}},
            "W2":{"title":"W2","bot_id":"script","auto_approved":true,"input_message":"","dock":"runtime-dock","blocked_by":["W1"],
                "inputs":{"repository":"checkout"},"outputs":{"registered_dock":"registration"}}
        }
    }).to_string()).unwrap();
    setup
}

async fn start_script_map(setup: &SchedulerFixture, server: &Backend, mode: &str) -> Value {
    let mut input = options(mode);
    input["parameters"] = json!({"github_url":"https://github.com/fixture/native","parent_directory":setup.fixture.path("dock")});
    let preview = post_json_over_tcp(server.addr(), PREVIEW, &input.to_string()).await;
    assert_eq!(preview.status, 200, "{}", preview.body);
    approve(server, &launch_commit_path(&preview)).await["agent"].clone()
}

async fn script_evidence(setup: &SchedulerFixture, name: &str) -> Value {
    let path = setup.fixture.path(&format!("dock/{name}"));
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
    let agent = start_script_map(&setup, &server, "check-results").await;
    let process = OwnedNode::open(&agent);
    let settled = script_evidence(&setup, "script-results.json").await;
    assert_eq!(settled["canComplete"], true);
    let id = agent["agentId"].as_str().unwrap();
    let url = format!("{CREATE}/{id}");
    body(post_json_over_tcp(server.addr(), &format!("{url}/release"), &json!({"runId":agent["runId"]}).to_string()).await, 200);
    process.assert_exited().await;
    drop(server);
    let server = Backend::start(&setup.fixture, &setup.source).await;
    let resumed = body(post_json_over_tcp(server.addr(), &format!("{url}/resume"), "{}").await, 201);
    let process = OwnedNode::open(&resumed);
    assert_eq!(script_evidence(&setup, "script-resumed.json").await, settled);
    assert_eq!(fs::read_to_string(setup.fixture.path("dock/starts-gated")).unwrap(), "started\n");
    body(post_json_over_tcp(server.addr(), &format!("{url}/release"), &json!({"runId":resumed["runId"]}).to_string()).await, 200);
    process.assert_exited().await;
    drop(server);
    setup.fixture.close().await;
}

#[tokio::test]
async fn native_script_host_stop_replays_startup_without_inventing_an_outcome() {
    let setup = script_fixture();
    let server = setup.start().await;
    let agent = start_script_map(&setup, &server, "host-stop").await;
    let process = OwnedNode::open(&agent);
    script_evidence(&setup, "script-started.json").await;
    drop(server);
    process.assert_exited().await;
    let server = Backend::start(&setup.fixture, &setup.source).await;
    let id = agent["agentId"].as_str().unwrap();
    let resumed = body(post_json_over_tcp(server.addr(), &format!("{CREATE}/{id}/resume"), "{}").await, 201);
    let process = OwnedNode::open(&resumed);
    let outcome = script_evidence(&setup, "script-resumed.json").await;
    assert_eq!(outcome["canComplete"], false);
    assert_eq!(fs::read_to_string(setup.fixture.path("dock/starts-stopped")).unwrap(), "started\n");
    body(post_json_over_tcp(server.addr(), &format!("{CREATE}/{id}/release"), &json!({"runId":resumed["runId"]}).to_string()).await, 200);
    process.assert_exited().await;
    drop(server);
    setup.fixture.close().await;
}

async fn save_trigger(addr: std::net::SocketAddr, definition: &Value, index: Option<usize>) -> HttpResponse {
    let doc = body(get_over_tcp(addr, "/api/triggers").await, 200);
    let mut request = json!({"revision":doc["revision"], "definition":definition});
    if let Some(index) = index { request["index"] = json!(index); }
    post_json_over_tcp(addr, "/api/triggers/save", &request.to_string()).await
}

fn map_trigger(map_file: &str, dock: &Path, condition: Value) -> Value {
    json!({"id":"durable-trigger", "enabled":true, "condition":condition, "action":{
        "type":"call_bot", "bot_id":"trigger", "snapshot":{
            "type":"map", "map_file":map_file, "manager_task_id":"manager", "dock_id":"runtime-dock",
            "input":"Trigger input", "file_inputs":[],
            "parameters":{"github_url":"https://github.com/example/repo", "parent_directory":dock}
        }
    }})
}

#[tokio::test]
async fn trigger_validation_accepts_durable_map_parameters() {
    let setup = SchedulerFixture::new();
    let map_dir = setup.map.parent().unwrap();
    let bot_dir = setup.fixture.path("meta-data/bots");
    let dock = setup.fixture.path("dock");
    fs::write(map_dir.join("trigger.json"), setup.repository_map("Trigger map").to_string()).unwrap();
    fs::write(bot_dir.join("trigger.json"), json!({"id": "trigger", "name": "Trigger", "when": "", "description": "",
        "input_rule": "", "output_rule": "", "map_file": "trigger.json"}).to_string()).unwrap();
    let server = setup.start().await;
    let rule = map_trigger("trigger.json", &dock, json!({"type":"once", "at":"2099-02-01T00:00:00Z"}));
    let saved = body(save_trigger(server.addr(), &rule, None).await, 200);
    assert_eq!(saved["items"][0]["definition"], rule);
    let mut partial = rule.clone();
    partial["action"]["snapshot"]["parameters"].as_object_mut().unwrap().remove("parent_directory");
    let saved = body(save_trigger(server.addr(), &partial, Some(0)).await, 200);
    assert_eq!(saved["items"][0]["definition"], partial);
    let mut legacy = rule.clone();
    legacy["action"]["snapshot"]["parameters"] = json!({"clone_request":rule["action"]["snapshot"]["parameters"]});
    assert_eq!(body(save_trigger(server.addr(), &legacy, Some(0)).await, 400)["code"], "definition-invalid");
    for field in ["manager_task_id", "dock_id", "map_file"] {
        let mut incomplete = rule.clone();
        incomplete["action"]["snapshot"].as_object_mut().unwrap().remove(field);
        let rejected = body(save_trigger(server.addr(), &incomplete, Some(0)).await, 400);
        assert_eq!(rejected["code"], "definition-invalid", "{field}: {rejected}");
    }
    assert_eq!(body(get_over_tcp(server.addr(), "/api/triggers").await, 200), saved);
    assert!(!dock.join(".manager-dock/.workflow").exists());

    drop(server);
    setup.fixture.remove_native_workflow();
    let server = Backend::start(&setup.fixture, &setup.source).await;
    let rejected = body(save_trigger(server.addr(), &rule, Some(0)).await, 400);
    assert_eq!(rejected["code"], "durable-workflow-not-configured");
    assert!(rejected["message"].as_str().unwrap().contains("core.agent.pi-durable.native_workflow.module"));
    assert_eq!(body(get_over_tcp(server.addr(), CREATE).await, 200)["agents"], json!([]));
    drop(server);
    setup.fixture.close().await;
}

#[tokio::test]
async fn durable_trigger_starts_a_manager_map() {
    let setup = SchedulerFixture::new();
    let bot_dir = setup.fixture.path("meta-data/bots");
    let dock = setup.fixture.path("dock");
    fs::write(&setup.map, setup.repository_map("Trigger map").to_string()).unwrap();
    fs::write(bot_dir.join("trigger.json"), json!({"id": "trigger", "name": "Trigger", "when": "", "description": "",
        "input_rule": "", "output_rule": "", "map_file": "scheduler.json"}).to_string()).unwrap();
    let editor = setup.start().await;
    let at = chrono::DateTime::<chrono::Utc>::from(std::time::SystemTime::now() + Duration::from_secs(4)).to_rfc3339();
    let rule = map_trigger("scheduler.json", &dock, json!({"type":"once", "at":at}));
    let saved = body(save_trigger(editor.addr(), &rule, None).await, 200);
    assert_eq!(saved["items"][0]["definition"], rule);
    drop(editor);
    // The Bot remains present, but now names a Task. Only the saved Map may start.
    fs::write(bot_dir.join("trigger.json"), json!({"id":"trigger", "name":"Trigger", "when":"", "description":"",
        "input_rule":"", "output_rule":"", "task_id":"worker"}).to_string()).unwrap();
    let server = Backend::start(&setup.fixture, &setup.source).await;
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    let mut manager = None;
    while std::time::Instant::now() < deadline {
        let response = get_over_tcp(server.addr(), "/api/agents/console").await;
        if response.status == 200 {
            let body: Value = serde_json::from_str(&response.body).unwrap();
            if let Some(agent) = body["agents"].as_array().and_then(|agents| agents.iter().find(|agent| agent["name"].as_str().is_some_and(|name| name.contains("Trigger map")))) {
                manager = Some(agent.clone());
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let manager = manager.expect("durable trigger manager did not start");
    assert_numbered_name(&manager["name"], "Trigger map");
    let id = manager["agentId"].as_str().unwrap();
    let manager_url = format!("{CREATE}/{id}");
    let manager_view = body(get_over_tcp(server.addr(), &manager_url).await, 200);
    assert_eq!(manager_view["purpose"], "manager");
    assert_eq!(manager_view["sourceTaskId"], "manager");
    assert_eq!(manager_view["dockId"], "runtime-dock");
    let process = OwnedNode::open(&manager);
    body(post_json_over_tcp(server.addr(), &format!("{manager_url}/release"), &json!({"runId":manager["runId"]}).to_string()).await, 200);
    process.assert_exited().await;
    let resumed = body(post_json_over_tcp(server.addr(), &format!("{manager_url}/resume"), "{}").await, 201);
    let process = OwnedNode::open(&resumed);
    assert_eq!(resumed["conversationId"], manager["conversationId"]);
    assert_eq!(resumed["messages"][0]["text"], "Trigger input");
    assert_eq!(resumed["messages"][1]["text"], "Read the repository and destination files");
    let parameters: Value = serde_json::from_str(resumed["messages"][2]["text"].as_str().unwrap()).unwrap();
    assert_eq!(parameters, json!({"github_url":"https://github.com/example/repo","parent_directory":dock}));
    body(post_json_over_tcp(server.addr(), &format!("{manager_url}/release"), &json!({"runId":resumed["runId"]}).to_string()).await, 200);
    process.assert_exited().await;
    drop(server);
    setup.fixture.close().await;
}

const TRIGGER_PEER: &str = r#"
import assert from 'node:assert/strict';
import { appendFileSync, existsSync, writeFileSync } from 'node:fs';
import { createInterface } from 'node:readline';
import { setTimeout } from 'node:timers/promises';
const lines = createInterface({ input: process.stdin })[Symbol.asyncIterator]();
const { agentId, runId, database, conversationId = 1, nativeWorkflow, nativeMap, model, thinking } = JSON.parse((await lines.next()).value);
assert.equal(nativeMap, undefined);
assert.equal(model, 'fixture/mechanical');
assert.equal(thinking, 'high');
const send = frame => process.stdout.write(JSON.stringify({ agentId, runId, ...frame }) + '\n');
if (!existsSync(database)) writeFileSync(database, 'owned fixture conversation');
appendFileSync('trigger-starts.jsonl', JSON.stringify({ agentId, runId, workflow: !!nativeWorkflow?.module }) + '\n');
while (!existsSync('trigger-ready')) await setTimeout(5);
send({ type: 'ready', conversationId, pid: process.pid });
for await (const line of lines) {
  const { type, commandId, requestId, text } = JSON.parse(line);
  if (type === 'resume') continue;
  assert.equal(type, 'input');
  appendFileSync('trigger-input.jsonl', JSON.stringify({ agentId, runId, requestId, text }) + '\n');
  send({ type: 'inputAccepted', commandId, submissionId: commandId });
  send({ type: 'inputCompleted', requestId });
}
"#;

#[tokio::test]
async fn durable_trigger_startup_uses_current_task_role_and_saved_launch_mode() {
    use crate::common::{read_json_lines, request_json_over_tcp, wait_until};

    let setup = SchedulerFixture::with_driver(TRIGGER_PEER);
    let fixture = &setup.fixture;
    let mut server = setup.start().await;
    fs::write(fixture.path("dock/trigger-ready"), "").unwrap();
    let mut rule = json!({"id":"start-worker", "enabled":true, "condition":{"type":"startup"}, "action":{
        "type":"call_bot", "bot_id":"worker", "snapshot":{
            "type":"task", "task_id":"worker", "dock_id":"runtime-dock", "input":"Trigger input", "file_inputs":[],
            "launch":{"harness":"pi-durable", "model":"gpt-6.2-sol", "thinking":"high", "prompt":"Saved instructions",
                "sendInitialMessage":true}
        }
    }});
    let task = |role| json!({"name":"Worker", "taskType":role, "harness":"pi-durable",
        "model":"gpt-6.2-sol", "thinking":"low", "prompt":"Task default"}).to_string();
    body(request_json_over_tcp(server.addr(), "PUT", "/api/tasks/worker", Some(&task("normal"))).await, 200);
    let mut mismatch = rule.clone();
    mismatch["action"]["snapshot"]["launch"] = json!({"harness":"omp", "suite":null, "model":"default",
        "thinking":"default", "skill":null, "prompt":"", "sendInitialMessage":true});
    let rejected = body(save_trigger(server.addr(), &mismatch, None).await, 400);
    assert_eq!(rejected["code"], "task-launch-harness-mismatch");
    assert_empty_history(server.addr()).await;
    body(save_trigger(server.addr(), &rule, None).await, 200);

    for (name, send) in [("Agent", true), ("Agent", false), ("Chief", false)] {
        if name == "Chief" {
            body(request_json_over_tcp(server.addr(), "PUT", "/api/tasks/worker", Some(&task("chief"))).await, 200);
        } else if !send {
            rule["action"]["snapshot"]["launch"]["sendInitialMessage"] = json!(false);
            body(save_trigger(server.addr(), &rule, Some(0)).await, 200);
        }
        drop(server);
        server = Backend::start(fixture, &setup.source).await;
        let log = fixture.path(&format!("backend-{}.log", server.addr().port()));
        let diagnostics = || fs::read_to_string(&log).unwrap_or_default();
        assert!(wait_until(WAIT, || diagnostics().contains("outcome=agent-launch-confirmed")).await, "{}", diagnostics());
        let list = body(get_over_tcp(server.addr(), CREATE).await, 200);
        let [agent] = list["agents"].as_array().unwrap().as_slice() else { panic!("{list}") };
        let id = agent["agentId"].as_str().unwrap();
        let view = body(get_over_tcp(server.addr(), &format!("{CREATE}/{id}")).await, 200);
        let process = OwnedNode::open(&view);
        assert_numbered_name(&view["name"], name);
        assert_eq!(view["sourceTaskId"], "worker");
        assert_eq!(view["launchOptions"]["prompt"], "Saved instructions");
        assert_eq!(view["launchOptions"]["sendInitialMessage"], send);
        assert_eq!(view["launchOptions"]["input"], if send { json!("Trigger input") } else { Value::Null });
        let starts = read_json_lines(&fixture.path("dock/trigger-starts.jsonl"));
        let start = starts.last().unwrap();
        assert_eq!(start["agentId"], id);
        assert_eq!(start["workflow"], name == "Chief");
        let claim = body(get_over_tcp(server.addr(), "/api/chief").await, 200);
        if name == "Chief" {
            assert_eq!(view["purpose"], "chief");
            assert_eq!(claim["current"]["target"]["agentId"], id);
        } else {
            assert!(view["purpose"].is_null());
            assert!(claim["current"].is_null());
        }
        body(post_json_over_tcp(server.addr(), &format!("{CREATE}/{id}/release"), &json!({"runId":view["runId"]}).to_string()).await, 200);
        process.assert_exited().await;
        let inputs = read_json_lines(&fixture.path("dock/trigger-input.jsonl"));
        assert_eq!(inputs.len(), 1, "{inputs:?}");
        assert_eq!(inputs[0]["agentId"], starts[0]["agentId"]);
        assert_eq!(inputs[0]["text"], "Saved instructions\n\nTrigger input");
    }
    body(request_json_over_tcp(server.addr(), "PUT", "/api/tasks/worker", Some(&task("manager"))).await, 200);
    let validation = save_trigger(server.addr(), &rule, Some(0)).await;
    assert_eq!(body(validation, 400)["code"], "console-manager-map-required");
    drop(server);
    setup.fixture.close().await;
}

#[tokio::test]
async fn durable_trigger_launches_and_messages_one_native_chief() {
    use chrono::{DateTime, Utc};
    use pi_argonauts::trigger::{Clock, ClockSample, start_with_clock};
    use std::{future::pending, sync::Arc};
    use tokio::sync::mpsc;

    struct TriggerClock(ClockSample, mpsc::UnboundedReceiver<ClockSample>);
    impl Clock for TriggerClock {
        fn sample(&self) -> ClockSample { self.0 }
        async fn sleep(&mut self, _: Duration) {
            self.0 = match self.1.recv().await { Some(sample) => sample, None => pending().await };
        }
    }

    let setup = SchedulerFixture::with_driver(TRIGGER_PEER);
    let fixture = &setup.fixture;
    let config = Config::load(&setup.source).unwrap();
    let sessions = Arc::new(pi_argonauts::sessions::SessionsState::with_policy(config.sessions.policy()));
    let (app, state) = pi_argonauts::app_with_state(&config, Arc::new(pi_argonauts::SystemPowerOff), sessions);
    let server = TestServer::start_with_state(app, &state).await;
    let addr = server.addr();
    body(post_json_over_tcp(addr, "/api/docks", &json!({"id":"runtime-dock", "path":fixture.path("dock")}).to_string()).await, 200);
    let tasks = body(post_json_over_tcp(addr, "/api/tasks", &json!({"name":"Fixture Chief", "taskType":"chief",
        "harness":"pi-durable", "model":"gpt-6.2-sol", "thinking":"high", "prompt":"not the snapshotted prompt"}).to_string()).await, 200);
    let task = tasks["tasks"].as_array().unwrap().iter().find(|task| task["name"] == "Fixture Chief").unwrap();
    fs::write(config.scheduler.bot_directory.join("chief.json"), json!({"id":"chief", "name":"Chief", "when":"",
        "description":"", "input_rule":"", "output_rule":"", "task_id":task["id"]}).to_string()).unwrap();
    let manual = json!({"taskId":task["id"], "dockId":"runtime-dock", "purpose":"chief"}).to_string();
    let brief = fixture.path("dock").join("brief.txt");
    fs::write(&brief, "real named material").unwrap();
    let call = |text| json!({"type":"call_bot", "bot_id":"chief", "snapshot":{
        "type":"task", "task_id":task["id"], "dock_id":"runtime-dock", "input":text,
        "file_inputs":[{"id":"brief", "dock_id":"runtime-dock", "path":"brief.txt"}],
        "launch":{"harness":"pi-durable", "model":"gpt-6.2-sol", "thinking":"high", "prompt":"Scheduled instructions",
            "sendInitialMessage":true}}});
    let current = |text| json!({"type":"send_message", "input":text});
    let origin: DateTime<Utc> = "2099-02-01T00:00:00Z".parse().unwrap();
    let wall = |second| origin + chrono::Duration::seconds(second);
    let rule = |id, second, action| json!({
        "id":id,"enabled":true,"condition":{"type":"once","at":wall(second).to_rfc3339()},"action":action,
    });
    let startup = json!({"id":"chief", "enabled":true, "condition":{"type":"startup"},
        "action":call("  first input\nkeep whitespace  ")});
    let occupied = rule("occupied", 2, call("must not launch another chief"));
    let message = rule("message", 3, current("send once to the current chief"));
    let replacement = rule("replacement", 6, current("  only the replacement chief  "));
    fs::write(fixture.path("meta-data/triggers.json"), json!([startup, occupied, message, replacement]).to_string()).unwrap();
    let (ticks, samples) = mpsc::unbounded_channel();
    // The trigger task owns AppState for the lifetime of its runtime. End
    // that runtime explicitly before waiting for the shared Worker to exit.
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let scheduler = tokio::task::spawn_blocking(move || {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async move {
            start_with_clock(state, TriggerClock(ClockSample::new(origin, Duration::ZERO), samples));
            let _ = stopped.await;
        });
    });
    let tick = |second| ticks.send(ClockSample::new(wall(second), Duration::from_secs(second as u64))).unwrap();
    let wait_records = |file: &str, count| {
        let path = fixture.path(file);
        async move {
            timeout(WAIT, async {
                loop {
                    let records = fs::read_to_string(&path).unwrap_or_default().lines()
                        .filter_map(|line| serde_json::from_str::<Value>(line).ok()).collect::<Vec<_>>();
                    if records.len() >= count { return records; }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            }).await.unwrap_or_else(|_| panic!("missing native records in {path:?}"))
        }
    };
    let claim = || async { body(get_over_tcp(addr, "/api/chief").await, 200)["current"].clone() };

    let starts = wait_records("dock/trigger-starts.jsonl", 1).await;
    assert_eq!(starts[0]["workflow"], true);
    let id = starts[0]["agentId"].as_str().unwrap();
    let run_id = &starts[0]["runId"];
    let url = format!("{CREATE}/{id}");
    assert_eq!(claim().await["phase"], "starting");
    body(post_json_over_tcp(addr, CREATE, &manual).await, 409);
    fs::write(fixture.path("dock/trigger-ready"), "").unwrap();
    let initial = wait_records("dock/trigger-input.jsonl", 1).await;
    assert_eq!(initial[0]["text"], format!("Scheduled instructions\n\n[Named file inputs]\nbrief: {}\n[/Named file inputs]\n\n  first input\nkeep whitespace  ", brief.display()));
    let active = body(get_over_tcp(addr, &url).await, 200);
    let process = OwnedNode::open(&active);
    assert_eq!(active["purpose"], "chief");
    assert_eq!(active["sourceTaskId"], task["id"]);
    assert_numbered_name(&active["name"], "Chief");
    assert_eq!(claim().await["target"]["agentId"], id);

    // Even naming the active chief by ID is invalid. A rejected edit must leave
    // the original schedule armed, without converting it into a fixed delivery.
    let mut fixed = message.clone();
    fixed["action"]["target"] = json!({"type":"agent", "agent_id":id});
    assert_eq!(body(save_trigger(addr, &fixed, Some(2)).await, 400)["code"], "definition-invalid");
    let doc = body(get_over_tcp(addr, "/api/triggers").await, 200);
    assert_eq!(doc["items"][2]["definition"], message);
    let original_claim = claim().await;
    tick(2);
    tick(3);
    let records = wait_records("dock/trigger-input.jsonl", 2).await;
    assert_eq!(records.iter().map(|input| input["text"].as_str().unwrap()).collect::<Vec<_>>(), [
        initial[0]["text"].as_str().unwrap(), "send once to the current chief",
    ]);
    assert!(records.iter().all(|input| input["agentId"] == id && input["runId"] == *run_id));
    assert_ne!(records[0]["requestId"], records[1]["requestId"]);
    assert_eq!(claim().await["claimId"], original_claim["claimId"]);
    assert_eq!(body(get_over_tcp(addr, CREATE).await, 200)["agents"].as_array().unwrap().len(), 1);

    body(post_json_over_tcp(addr, &format!("{url}/release"), &json!({"runId":run_id}).to_string()).await, 200);
    process.assert_exited().await;
    assert!(claim().await.is_null());
    fs::remove_file(fixture.path("dock/trigger-ready")).unwrap();
    let resume_url = format!("{url}/resume");
    let restore = tokio::spawn(async move { post_json_over_tcp(addr, &resume_url, "{}").await });
    let starts = wait_records("dock/trigger-starts.jsonl", 2).await;
    assert_eq!(starts[1]["agentId"], id);
    assert_ne!(starts[1]["runId"], *run_id);
    assert_eq!(claim().await["phase"], "resuming");
    body(post_json_over_tcp(addr, CREATE, &manual).await, 409);
    fs::write(fixture.path("dock/trigger-ready"), "").unwrap();
    let resumed = body(timeout(WAIT, restore).await.unwrap().unwrap(), 201);
    let previous = OwnedNode::open(&resumed);
    assert_eq!(resumed["agentId"], id);
    let old_claim = claim().await;
    assert_eq!(old_claim["target"]["agentId"], id);
    // P43 / S2: release authority only. The original recipient must still
    // be able to observe a message misrouted through a stale chief claim.
    body(post_json_over_tcp(addr, "/api/chief/release", &json!({"claimId":old_claim["claimId"]}).to_string()).await, 200);
    assert_eq!(wait_records("dock/trigger-input.jsonl", 2).await, records);
    assert_eq!(wait_records("dock/trigger-starts.jsonl", 2).await, starts);

    let mut silent: Value = serde_json::from_str(&manual).unwrap();
    silent["sendInitialMessage"] = json!(false);
    silent["input"] = json!("unsent chief draft");
    let pending = rule("pending", 4, current("do not queue while starting"));
    // Observe a separate due action before admitting the new chief. This
    // distinguishes a dropped message from a clock that never advanced.
    let scripts = fixture.path("meta-data/scripts");
    fs::create_dir_all(&scripts).unwrap();
    fs::write(scripts.join("control.ts"), r#"export default async ({input}) => {
        await Bun.write('control.json', JSON.stringify(input));
        return {status:'success'};
    }"#).unwrap();
    fs::write(config.scheduler.bot_directory.join("control.json"), json!({"id":"control", "name":"Control", "when":"",
        "description":"", "input_rule":"", "output_rule":"", "script":"control.ts"}).to_string()).unwrap();
    let control = rule("control", 5, json!({"type":"call_bot", "bot_id":"control", "snapshot":{
        "type":"script", "script":"control.ts", "dock_id":"runtime-dock", "input":"still starting", "file_inputs":[]}}));
    fs::write(fixture.path("meta-data/triggers.json"), json!([pending, control, replacement]).to_string()).unwrap();
    body(post_json_over_tcp(addr, "/api/triggers/reload", "{}").await, 200);
    fs::remove_file(fixture.path("dock/trigger-ready")).unwrap();
    let launch = tokio::spawn(async move { post_json_over_tcp(addr, CREATE, &silent.to_string()).await });
    let starts = wait_records("dock/trigger-starts.jsonl", 3).await;
    assert_eq!(claim().await["phase"], "starting");
    tick(4);
    tick(5);
    assert_eq!(script_evidence(&setup, "control.json").await, "still starting");
    assert_eq!(wait_records("dock/trigger-input.jsonl", 2).await, records);
    fs::write(fixture.path("dock/trigger-ready"), "").unwrap();
    let chief = body(timeout(WAIT, launch).await.unwrap().unwrap(), 201);
    let process = OwnedNode::open(&chief);
    assert_ne!(chief["agentId"], id);
    assert_eq!(claim().await["target"]["agentId"], chief["agentId"]);
    assert_eq!(body(get_over_tcp(addr, &url).await, 200)["status"], "ready");
    assert_eq!(wait_records("dock/trigger-input.jsonl", 2).await, records);
    tick(6);
    let received = wait_records("dock/trigger-input.jsonl", 3).await;
    assert_eq!(&received[..2], records.as_slice());
    assert_eq!(received[2]["agentId"], chief["agentId"]);
    assert_eq!(received[2]["runId"], chief["runId"]);
    assert_eq!(received[2]["text"], "  only the replacement chief  ");
    body(post_json_over_tcp(addr, &format!("{url}/release"), &json!({"runId":resumed["runId"]}).to_string()).await, 200);
    previous.assert_exited().await;
    assert_eq!(claim().await["target"]["agentId"], chief["agentId"]);
    let release = format!("{CREATE}/{}/release", chief["agentId"].as_str().unwrap());
    body(post_json_over_tcp(addr, &release, &json!({"runId":chief["runId"]}).to_string()).await, 200);
    process.assert_exited().await;
    assert_eq!(wait_records("dock/trigger-input.jsonl", 3).await, received);
    assert_eq!(wait_records("dock/trigger-starts.jsonl", 3).await, starts);
    drop(stop);
    scheduler.await.unwrap();
    drop(server);
    setup.fixture.close().await;
}

// Pi/OMP node-agent calls these routes for context, approval and reports. They
// must stay registered even though the old Run manager HTTP surface is gone.
#[tokio::test]
async fn native_node_routes_require_agent_credentials() {
    let setup = SchedulerFixture::new();
    let server = setup.start().await;
    for route in ["/api/workflow/node/context", "/api/workflow/node/approve", "/api/workflow/node/report"] {
        let response = post_json_over_tcp(server.addr(), route, &json!({}).to_string()).await;
        assert_eq!(response.status, 401, "{route}: {}", response.body);
    }
}


#[tokio::test]
async fn native_node_routes_round_trip_context_approve_and_report() {
    let setup = SchedulerFixture::new();
    fs::write(&setup.map, setup.definition("Node work").to_string()).unwrap();
    let server = setup.start().await;
    let preview = post_json_over_tcp(server.addr(), PREVIEW, &options(REQUEST).to_string()).await;
    assert_eq!(preview.status, 200, "{}", preview.body);
    let commit = launch_commit_path(&preview);
    let manager = approve(&server, &commit).await["agent"].clone();
    let manager_id = manager["agentId"].as_str().unwrap();
    let config = Config::load(&setup.source).unwrap();
    let node = AgentCredentials::register(server.addr(), "fake-node", json!({"cwd": setup.fixture.path("dock"), "harness":"omp", "business":true})).await;
    let node_agent = node.agent_id.clone();
    let data = config.pi_durable.as_ref().unwrap().data_directory.clone();
    fs::create_dir_all(&data).unwrap();
    fs::write(data.join("native-launches.json"), json!({
        "fake": {"root": manager_id, "parent": {"callId":format!("scheduler:{manager_id}"),"nodeId":"work","attemptId":"attempt"},
                 "agent_id":node_agent,"outcome": {"Ok": null}}
    }).to_string()).unwrap();
    let context_body = json!({"agentId":node_agent}).to_string();
    let context = node.request(server.addr(), "POST", "/api/workflow/node/context", Some(&context_body)).await;
    assert_eq!(context.status, 200, "{}", context.body);
    assert_eq!(serde_json::from_str::<Value>(&context.body).unwrap()["executionId"], "exec-1");

    let approve_body = json!({"agentId":node_agent,"executionId":"exec-1","source":"manual"}).to_string();
    let approved = node.request(server.addr(), "POST", "/api/workflow/node/approve", Some(&approve_body)).await;
    assert_eq!(approved.status, 200, "{}", approved.body);
    assert_eq!(serde_json::from_str::<Value>(&approved.body).unwrap()["approved"], true);

    let report_body = json!({"agentId":node_agent,"body":"run done","canComplete":true,"outputs":[]}).to_string();
    let report = node.request(server.addr(), "POST", "/api/workflow/node/report", Some(&report_body)).await;
    assert_eq!(report.status, 200, "{}", report.body);
    let report: Value = serde_json::from_str(&report.body).unwrap();
    assert_eq!(report["saved"], true);
    assert_eq!(report["received"], json!([]));
    assert_eq!(report["missing"], json!([]));
    assert_eq!(report["notification"]["status"], "submitted");

    let id = manager_id;
    body(post_json_over_tcp(server.addr(), &format!("{CREATE}/{id}/release"), &json!({"runId": manager["runId"]}).to_string()).await, 200);
    drop(server);
    setup.fixture.close().await;
}

// The focused watch is a CLI protocol fact: one focus command at a time, and
// conversation frames carry their own conversationId so the backend can replace
// the body instead of appending two conversations.
const FOCUS_DRIVER: &str = r#"
import assert from 'node:assert/strict';
import { writeFileSync } from 'node:fs';
import { createInterface } from 'node:readline';
const lines = createInterface({ input: process.stdin })[Symbol.asyncIterator]();
const init = JSON.parse((await lines.next()).value);
const { agentId, runId, database, nativeMap } = init;
const send = frame => new Promise(resolve => process.stdout.write(JSON.stringify({ agentId, runId, ...frame }) + '\n', resolve));
const conversations = new Map([
  [17, [{ entryId:1, role:'user', text:'Root manager question' }, { entryId:2, role:'assistant', text:'Root manager answer' }]],
  [23, [{ entryId:11, role:'user', text:'Child manager question' }, { entryId:12, role:'assistant', text:'Child manager answer' }]],
]);
if (process.argv.includes('--history')) {
  const target = init.historyConversationId ?? 17;
  if (!conversations.has(target)) {
    await send({ type:'error', code:'storage-incomplete' });
    process.exit(1);
  }
  await send({ type:'conversation', conversationId:target, messages:conversations.get(target), tools:[], streamingText:'', working:false });
  await send({ type:'historyEnd', conversationId:target });
} else {
  assert.ok(nativeMap);
  if (init.conversationId === undefined) {
    writeFileSync(database, JSON.stringify({ receipt:{ launchId:agentId, callId:`scheduler:${agentId}`, conversationId:17, anchorConversationId:11 } }), { flag:'wx' });
  }
  await send({ type:'ready', pid:process.pid, conversationId:11, managerConversationId:17 });
  const calls = [
    { callId:'root-call', mapTitle:'Focus root map', conversationId:17, status:'active', outputs:[], nodes:[] },
    { callId:'child-call', parentCallId:'root-call', mapTitle:'Focus child map', conversationId:23, status:'active', outputs:[], nodes:[] },
  ];
  await send({ type:'nativeProjection', confirmations:[], calls, phases:[
    { conversationId:11, phase:'idle' },
    { conversationId:17, phase:'generating' },
    { conversationId:23, phase:'tools' },
  ] });
  await send({ type:'conversation', conversationId:17, messages:conversations.get(17), tools:[], streamingText:'', working:false });
  const commands = [];
  for await (const line of lines) {
    const frame = JSON.parse(line);
    commands.push(frame);
    writeFileSync('focus-commands.json', JSON.stringify(commands));
    if (frame.type === 'focus') {
      if (frame.conversationId === 17 || frame.conversationId === 23) {
        await send({ type:'focusApplied', commandId:frame.commandId, applied:true, conversationId:frame.conversationId });
        if (frame.conversationId === 23) {
          // A delayed frame from the conversation that was focused before the switch.
          await send({ type:'conversation', conversationId:17, messages:[{ entryId:999, role:'assistant', text:'Late root frame' }],
            tools:[], streamingText:'', working:false });
        }
        await send({ type:'conversation', conversationId:frame.conversationId, messages:conversations.get(frame.conversationId), tools:[], streamingText:'', working:false });
        if (frame.conversationId === 23) await send({ type:'nativeProjection', confirmations:[], calls, phases:[
          { conversationId:11, phase:'idle' },
          { conversationId:17, phase:'waiting' },
          { conversationId:23, phase:'tools' },
        ] });
      } else {
        await send({ type:'focusApplied', commandId:frame.commandId, applied:false });
      }
      continue;
    }
    if (frame.type === 'abort') {
      await send({ type:'abortFinished', commandId:frame.commandId, aborted:true });
      continue;
    }
    if (frame.type === 'input') {
      await send({ type:'inputAccepted', commandId:frame.commandId, submissionId:1 });
      continue;
    }
    assert.equal(frame.type, 'resume');
  }
}
await lines.return();
"#;

async fn wait_for_view(server: &Backend, id: &str, predicate: impl Fn(&Value) -> bool) -> Value {
    timeout(WAIT, async {
        loop {
            let view = body(get_over_tcp(server.addr(), &format!("{CREATE}/{id}")).await, 200);
            if predicate(&view) { return view; }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.expect("view did not reach the expected state")
}

fn message_texts(view: &Value) -> Vec<&str> {
    view["messages"].as_array().unwrap().iter().map(|message| message["text"].as_str().unwrap()).collect()
}

#[tokio::test]
async fn native_scheduler_focus_switches_one_conversation_watch_and_reads_only_it() {
    // P3/P5/P20/P28: focus is one command targeting one conversation, its
    // frames replace the body, history can read that conversation alone, and
    // the run-level abort still aborts the Agent.
    let setup = SchedulerFixture::with_driver(FOCUS_DRIVER);
    fs::write(&setup.map, setup.definition("Focus request").to_string()).unwrap();
    let server = setup.start().await;
    let preview = post_json_over_tcp(server.addr(), PREVIEW, &options(REQUEST).to_string()).await;
    assert_eq!(preview.status, 200, "{}", preview.body);
    let manager = approve(&server, &launch_commit_path(&preview)).await["agent"].clone();
    let process = OwnedNode::open(&manager);
    let id = manager["agentId"].as_str().unwrap();
    let url = format!("{CREATE}/{id}");
    let run_id = manager["runId"].as_str().unwrap();
    let ready = wait_for_view(&server, id, |view| view["workflow"]["calls"].as_array().is_some_and(|calls| calls.len() == 2)
        && view["phases"].as_array().is_some_and(|phases| phases.len() == 3)).await;
    assert_eq!(ready["conversationId"], 17);
    assert_eq!(ready["focusedConversationId"], 17);
    assert_eq!(message_texts(&ready), ["Root manager question", "Root manager answer"]);
    assert_eq!(ready["phases"], json!([
        {"conversationId":11,"phase":"idle"},
        {"conversationId":17,"phase":"generating"},
        {"conversationId":23,"phase":"tools"},
    ]));
    let pid = ready["pid"].clone();

    let focus = post_json_over_tcp(server.addr(), &format!("{url}/focus"), &json!({"runId":run_id,"conversationId":23}).to_string()).await;
    let receipt = body(focus, 200);
    assert_eq!(receipt["conversationId"], 23);
    let child = wait_for_view(&server, id, |view| view["focusedConversationId"] == 23 &&
        view["messages"].as_array().is_some_and(|messages| !messages.is_empty()) &&
        view["phases"].as_array().is_some_and(|phases| phases[1]["phase"] == "waiting")).await;
    assert_eq!(message_texts(&child), ["Child manager question", "Child manager answer"],
        "a delayed frame for the old focus must not enter the new body");
    assert_eq!(child["phases"], json!([
        {"conversationId":11,"phase":"idle"},
        {"conversationId":17,"phase":"waiting"},
        {"conversationId":23,"phase":"tools"},
    ]), "an unfocused conversation keeps publishing its phase");
    assert_eq!(child["pid"], pid, "focus must not create a second process");
    assert_eq!(child["working"], false);
    let active = body(get_over_tcp(server.addr(), "/api/agents/console").await, 200);
    assert_eq!(active["agents"].as_array().unwrap().len(), 1, "focus must not create a second Agent");
    assert_eq!(active["agents"][0]["agentId"], id);

    let duplicate = post_json_over_tcp(server.addr(), &format!("{url}/focus"), &json!({"runId":run_id,"conversationId":23}).to_string()).await;
    let duplicate = body(duplicate, 200);
    assert_eq!(duplicate["conversationId"], 23);
    let unchanged = body(get_over_tcp(server.addr(), &format!("{CREATE}/{id}")).await, 200);
    assert_eq!(unchanged["focusedConversationId"], 23);
    assert_eq!(message_texts(&unchanged), ["Child manager question", "Child manager answer"],
        "a repeated focus must not reset the body");

    let commands: Value = serde_json::from_str(&fs::read_to_string(setup.fixture.path("dock/focus-commands.json")).unwrap()).unwrap();
    let focus_commands: Vec<_> = commands.as_array().unwrap().iter().filter(|command| command["type"] == "focus").collect();
    assert_eq!(focus_commands.len(), 1);
    assert_eq!(focus_commands[0].get("conversationId").and_then(Value::as_u64), Some(23));
    assert!(!commands.as_array().unwrap().iter().any(|command| command["type"] == "abort"),
        "switching focus must not abort the previous conversation");
    let history = body(get_over_tcp(server.addr(), &format!("{CREATE}/history/{id}?conversationId=23")).await, 200);
    assert_eq!(history["transcriptConversationId"], 23);
    assert_eq!(message_texts(&history), ["Child manager question", "Child manager answer"]);

    let unknown = post_json_over_tcp(server.addr(), &format!("{url}/focus"), &json!({"runId":run_id,"conversationId":999}).to_string()).await;
    let unknown = body(unknown, 400);
    assert_eq!(unknown["code"], "console-focus-unknown");
    let unchanged = wait_for_view(&server, id, |view| view["focusedConversationId"] == 23).await;
    assert_eq!(message_texts(&unchanged), ["Child manager question", "Child manager answer"]);
    let wrong_run = post_json_over_tcp(server.addr(), &format!("{url}/focus"), &json!({"runId":"other-run","conversationId":17}).to_string()).await;
    assert_eq!(body(wrong_run, 409)["code"], "console-run-mismatch");

    let root = post_json_over_tcp(server.addr(), &format!("{url}/focus"), &json!({"runId":run_id,"conversationId":17}).to_string()).await;
    assert_eq!(body(root, 200)["conversationId"], 17);
    let root = wait_for_view(&server, id, |view| view["focusedConversationId"] == 17 &&
        view["messages"].as_array().is_some_and(|messages| !messages.is_empty())).await;
    assert_eq!(message_texts(&root), ["Root manager question", "Root manager answer"]);

    let child = post_json_over_tcp(server.addr(), &format!("{url}/focus"), &json!({"runId":run_id,"conversationId":23}).to_string()).await;
    assert_eq!(body(child, 200)["conversationId"], 23);
    wait_for_view(&server, id, |view| view["focusedConversationId"] == 23 &&
        view["messages"].as_array().is_some_and(|messages| !messages.is_empty())).await;
    let abort = post_json_over_tcp(server.addr(), &format!("{url}/abort"), &json!({"runId":run_id}).to_string()).await;
    body(abort, 200);
    let aborted = wait_for_view(&server, id, |view| view["abortCompleted"] == true).await;
    assert_eq!(aborted["focusedConversationId"], 23, "abort stays on the run, not the focused child");
    assert_eq!(aborted["status"], "ready");

    body(post_json_over_tcp(server.addr(), &format!("{url}/release"), &json!({"runId":run_id}).to_string()).await, 200);
    process.assert_exited().await;
    assert_eq!(body(get_over_tcp(server.addr(), "/api/agents/console").await, 200)["agents"], json!([]));
    drop(server);
    setup.fixture.close().await;
}

#[tokio::test]
async fn native_scheduler_restart_and_resume_start_from_the_root_conversation() {
    // P6: focus is runtime state only. Releasing, restarting the backend and
    // resuming the Agent starts again from the Agent's own conversation.
    let setup = SchedulerFixture::with_driver(FOCUS_DRIVER);
    fs::write(&setup.map, setup.definition("Restart request").to_string()).unwrap();
    let server = setup.start().await;
    let preview = post_json_over_tcp(server.addr(), PREVIEW, &options(REQUEST).to_string()).await;
    assert_eq!(preview.status, 200, "{}", preview.body);
    let manager = approve(&server, &launch_commit_path(&preview)).await["agent"].clone();
    let process = OwnedNode::open(&manager);
    let id = manager["agentId"].as_str().unwrap();
    let url = format!("{CREATE}/{id}");
    let old_run = manager["runId"].as_str().unwrap();
    let ready = wait_for_view(&server, id, |view| view["focusedConversationId"] == 17 &&
        view["messages"].as_array().is_some_and(|messages| !messages.is_empty())).await;
    assert_eq!(ready["conversationId"], 17);
    body(post_json_over_tcp(server.addr(), &format!("{url}/focus"),
        &json!({"runId":old_run,"conversationId":23}).to_string()).await, 200);
    wait_for_view(&server, id, |view| view["focusedConversationId"] == 23 &&
        view["messages"].as_array().is_some_and(|messages| !messages.is_empty())).await;
    body(post_json_over_tcp(server.addr(), &format!("{url}/release"),
        &json!({"runId":old_run}).to_string()).await, 200);
    process.assert_exited().await;
    drop(server);

    let server = Backend::start(&setup.fixture, &setup.source).await;
    let resumed = body(post_json_over_tcp(server.addr(), &format!("{url}/resume"), "{}").await, 201);
    let process = OwnedNode::open(&resumed);
    assert_ne!(resumed["runId"], old_run);
    let resumed = wait_for_view(&server, id, |view| view["focusedConversationId"] == 17 &&
        view["messages"].as_array().is_some_and(|messages| !messages.is_empty())).await;
    assert_eq!(resumed["conversationId"], 17);
    assert_eq!(resumed["focusedConversationId"], 17, "Resume must not restore the old focused conversation");
    assert_eq!(message_texts(&resumed), ["Root manager question", "Root manager answer"]);
    body(post_json_over_tcp(server.addr(), &format!("{url}/release"),
        &json!({"runId":resumed["runId"]}).to_string()).await, 200);
    process.assert_exited().await;
    drop(server);
    setup.fixture.close().await;
}

#[tokio::test]
async fn native_scheduler_input_forwards_an_optional_conversation_target_inside_the_run() {
    // P4/P16/P21/P28: input may target a Map manager conversation from the same
    // run; root input keeps targeting the visible root; a conversation outside
    // the run is rejected before it reaches the CLI; no Agent or process appears.
    let setup = SchedulerFixture::with_driver(FOCUS_DRIVER);
    fs::write(&setup.map, setup.definition("Input request").to_string()).unwrap();
    let server = setup.start().await;
    let preview = post_json_over_tcp(server.addr(), PREVIEW, &options(REQUEST).to_string()).await;
    let manager = approve(&server, &launch_commit_path(&preview)).await["agent"].clone();
    let process = OwnedNode::open(&manager);
    let id = manager["agentId"].as_str().unwrap();
    let url = format!("{CREATE}/{id}");
    let run_id = manager["runId"].as_str().unwrap();
    let ready = wait_for_view(&server, id, |view| view["workflow"]["calls"].as_array().is_some_and(|calls| calls.len() == 2)).await;
    assert_eq!(ready["focusedConversationId"], 17);
    assert_eq!(message_texts(&ready), ["Root manager question", "Root manager answer"]);
    let pid = ready["pid"].clone();
    let commands = || -> Value {
        serde_json::from_str(&fs::read_to_string(setup.fixture.path("dock/focus-commands.json")).unwrap()).unwrap()
    };
    let input_frame = |request_id: &str| commands().as_array().unwrap().iter()
        .find(|frame| frame["requestId"] == request_id).cloned();

    let child = post_json_over_tcp(server.addr(), &format!("{url}/input"),
        &json!({"runId":run_id,"requestId":"child-input","text":"补充子 manager 指示","conversationId":23}).to_string()).await;
    let receipt = body(child, 202);
    assert_eq!(receipt["requestId"], "child-input");
    assert_eq!(receipt["submissionId"].as_u64(), Some(1));
    let child_frame = input_frame("child-input").expect("child input command");
    assert_eq!(child_frame["type"], "input");
    assert_eq!(child_frame["conversationId"].as_u64(), Some(23));
    assert_eq!(child_frame["text"], "补充子 manager 指示");
    let unchanged = wait_for_view(&server, id, |view| view["focusedConversationId"] == 17).await;
    assert_eq!(message_texts(&unchanged), ["Root manager question", "Root manager answer"],
        "input to a child conversation leaves the visible root body alone");

    let root = post_json_over_tcp(server.addr(), &format!("{url}/input"),
        &json!({"runId":run_id,"requestId":"root-input","text":"补充根 manager 指示","conversationId":17}).to_string()).await;
    body(root, 202);
    assert_eq!(input_frame("root-input").unwrap()["conversationId"].as_u64(), Some(17));

    let visible = post_json_over_tcp(server.addr(), &format!("{url}/input"),
        &json!({"runId":run_id,"requestId":"visible-input","text":"默认目标"}).to_string()).await;
    body(visible, 202);
    assert!(input_frame("visible-input").unwrap()["conversationId"].is_null(),
        "omitting the optional target keeps the visible conversation");

    let unknown = post_json_over_tcp(server.addr(), &format!("{url}/input"),
        &json!({"runId":run_id,"requestId":"unknown-input","text":"未知目标","conversationId":999}).to_string()).await;
    assert_eq!(body(unknown, 400)["code"], "console-input-unknown");
    assert!(input_frame("unknown-input").is_none(), "unknown target never reaches the CLI");
    let wrong_run = post_json_over_tcp(server.addr(), &format!("{url}/input"),
        &json!({"runId":"other-run","requestId":"wrong-run","text":"other run","conversationId":17}).to_string()).await;
    assert_eq!(body(wrong_run, 409)["code"], "console-run-not-ready");

    body(post_json_over_tcp(server.addr(), &format!("{url}/focus"), &json!({"runId":run_id,"conversationId":23}).to_string()).await, 200);
    let child = wait_for_view(&server, id, |view| view["focusedConversationId"] == 23 &&
        view["messages"].as_array().is_some_and(|messages| !messages.is_empty())).await;
    assert_eq!(message_texts(&child), ["Child manager question", "Child manager answer"]);
    body(post_json_over_tcp(server.addr(), &format!("{url}/focus"), &json!({"runId":run_id,"conversationId":17}).to_string()).await, 200);
    let root = wait_for_view(&server, id, |view| view["focusedConversationId"] == 17 &&
        view["messages"].as_array().is_some_and(|messages| !messages.is_empty())).await;
    assert_eq!(message_texts(&root), ["Root manager question", "Root manager answer"],
        "the root conversation body is unchanged after child input and focus");
    assert_eq!(root["pid"], pid, "input must not create a second process");
    assert_eq!(body(get_over_tcp(server.addr(), "/api/agents/console").await, 200)["agents"].as_array().unwrap().len(), 1,
        "input must not create a second Agent");

    body(post_json_over_tcp(server.addr(), &format!("{url}/release"), &json!({"runId":run_id}).to_string()).await, 200);
    process.assert_exited().await;
    assert_eq!(body(get_over_tcp(server.addr(), "/api/agents/console").await, 200)["agents"], json!([]));
    drop(server);
    setup.fixture.close().await;
}
