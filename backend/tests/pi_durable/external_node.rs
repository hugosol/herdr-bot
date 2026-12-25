//! S2/S3: the real manager's run tool and public Agent/context readback must
//! agree with the authenticated peer. A successful terminal write is not input.
use super::*;
use crate::common::{HerdrFixture, read_json_lines, test_metadata_file};
use axum::{Json, Router, routing::post};

#[path = "../common/input_receiver.rs"]
mod input_receiver;
#[path = "file_variables.rs"]
mod file_variables;

// Control the external workflow peer's checkpoint, not the backend. Replay its
// operation with changed payloads to distinguish the launch from a new dispatch.
const SPLIT: &str = r#"
import { existsSync, watch, writeFileSync } from 'node:fs';
import { createInterface } from 'node:readline';
const lines = createInterface({ input: process.stdin })[Symbol.asyncIterator]();
const { agentId, runId, database, nativeMap, commandId } = JSON.parse((await lines.next()).value);
const send = frame => process.stdout.write(JSON.stringify({ agentId, runId, ...frame }) + '\n');
const receipt = { launchId:agentId, callId:`scheduler:${agentId}`, conversationId:17, anchorConversationId:11 };
if (process.argv.includes('--map-launch')) {
  send({ type:'mapLaunchResult', commandId, launchId:agentId, receipt });
} else {
  writeFileSync(database, JSON.stringify({receipt}), {flag:'wx'});
  send({ type:'ready', pid:process.pid, conversationId:11, managerConversationId:17 });
  async function call(operationId, operation) {
    send({ type:'operation', conversationId:11, operationId, operation });
    const frame = JSON.parse((await lines.next()).value);
    if (frame.operationId !== operationId) throw Error('unexpected operation response');
    return frame;
  }
  const { variables, inputBindings, nodes } = nativeMap.definition;
  const { target, request, outputs:expectedOutputs, end } = nodes.work;
  const parent = { callId:receipt.callId, nodeId:'work', attemptId:'owned-attempt' };
  const prepared = await call('prepare', {type:'nativePrepareFiles', callId:receipt.callId, variables, inputBindings});
  const files = Object.entries(nodes.work.inputBindings).map(([id, variable]) => ({...prepared.value.find(file => file.id === variable), id}));
  const resolved = await call('resolve', {type:'nativeResolveNode', parent, map:nativeMap.map, target, request, files});
  const launch = {parent, request, expectedOutputs, end, input:resolved.value.input};
  const started = await call('start', {type:'nativeStartNode', ...launch});
  writeFileSync('started.json', JSON.stringify(started));
  const waitFor = path => new Promise(resolve => {
    const watcher = watch('.', check);
    function check() { if (existsSync(path)) { watcher.close(); resolve(); } }
    check();
  });
  await waitFor('submit');
  const submit = {type:'nativeSubmitNode', ...launch, agentId:started.value.agentId};
  const wrong = await call('wrong', {...submit, parent:{...parent, nodeId:'other'}});
  const first = await call('submit', {...submit, request:'replacement', expectedOutputs:['replacement'],
    input:{...launch.input, files:[]}});
  const replay = await call('replay', submit);
  writeFileSync('outcomes.json', JSON.stringify({wrong, first, replay}));
  if (existsSync('control')) {
    for (let index = 0; ; index++) {
      await waitFor('close-' + index);
      const reply = await call('close-' + index, {type:'nativeCloseNode', parent, agentId:started.value.agentId});
      writeFileSync('result-' + index, JSON.stringify(reply));
    }
  }
  for await (const _ of lines) {}
}
await lines.return();
"#;

// S2/S3/S5/S6: P56/P57. The external workflow drives real submit and close
// operations. Independent slot contents distinguish replacement and expansion;
// even an affirmative close receipt is not proof of process exit.
#[tokio::test]
async fn p56_worker_loss_preserves_http_and_never_replays_node_close() {
    let setup = SchedulerFixture::with_driver(SPLIT);
    let path = |name: &str| setup.fixture.path(name);
    let config = fs::read_to_string(&setup.source).unwrap().lines()
        .filter(|line| !line.trim_start().starts_with("core.agent_host."))
        .collect::<Vec<_>>().join("\n");
    fs::write(&setup.source, format!("{config}\ncore.agent_host.active='own'\ncore.agent_host.implementations.own.entry='host.mts'\n")).unwrap();
    fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("../agent-host/sdk.mjs"), path("sdk.mjs")).unwrap();
    fs::write(path("host.mts"), r#"
        import {launchInTerminal} from './sdk.mjs';
        import {existsSync, readFileSync, appendFileSync, writeFileSync} from 'node:fs';
        appendFileSync('loads', process.pid + '\n');
        if (existsSync('hold')) {
            writeFileSync('held', '');
            while (existsSync('hold')) await new Promise(resolve => setTimeout(resolve, 10));
        }
        export default {
          launch(request) {
            const target = {slot:'owned', generation:process.pid};
            writeFileSync('slot', JSON.stringify(target));
            return {...launchInTerminal(request, process.execPath, ['../native.mjs']), target};
          },
          close(target, config, {pid}) {
            const slot = JSON.parse(readFileSync('slot'));
            appendFileSync('checks', pid + '\n');
            if (slot.slot !== target.slot || slot.generation !== target.generation || slot.neighbor ||
                pid !== JSON.parse(readFileSync('dock/agent')).pid) return false;
            appendFileSync('effects', pid + '\n');
            if (slot.interrupt) {
                writeFileSync('closing', '');
                return new Promise(() => {});
            }
            if (slot.exit) writeFileSync('dock/exit', '');
            return true;
          }
        };
    "#).unwrap();
    fs::write(path("native.mjs"), r#"
        import {writeFileSync, watch} from 'node:fs';
        watch('.', (_, file) => { if (file === 'exit') process.exit(0); });
        writeFileSync('agent', JSON.stringify({pid:process.pid, launchId:process.env.PI_ARGONAUTS_LAUNCH_ID,
            harness:'omp', cwd:process.cwd()}));
        setTimeout(() => process.exit(1), 30000);
    "#).unwrap();
    fs::write(path("meta-data/task-options.toml"), fs::read_to_string(test_metadata_file()).unwrap()
        .replace("openai-codex/gpt-6.2-sol", "fixture/mechanical")).unwrap();
    let mut definition = setup.definition(WORK);
    definition["nodes"]["work"]["auto_close"] = json!(true);
    fs::write(&setup.map, definition.to_string()).unwrap();
    fs::write(path("dock/control"), "").unwrap();
    let server = setup.start().await;
    let addr = server.addr();
    let preview = post_json_over_tcp(addr, PREVIEW, &options(REQUEST).to_string()).await;
    let agent = approve(&server, &launch_commit_path(&preview)).await["agent"].clone();
    let manager = OwnedNode::open(&agent);
    let report = script_evidence(&setup, "agent").await;
    let node_process = OwnedNode::open(&report);
    let mut receiver = input_receiver::Receiver::start().await;
    let id = "owned-omp";
    let identity = json!({"sessionId":id,"kind":"launch_identity","data":report});
    body(post_json_over_tcp(addr, "/api/sessions/events", &identity.to_string()).await, 200);
    let registration = AgentCredentials::register(addr, id, json!({"harness":"omp","cwd":report["cwd"],
        "pid":report["pid"],"launch":{"launchId":report["launchId"]},"business":true,"inputPort":receiver.port()})).await;
    assert_eq!(registration.event(addr, "heartbeat", None).await.status, 200);
    let started = script_evidence(&setup, "started.json").await;
    assert_eq!(started["value"]["agentId"], registration.agent_id, "{started}");
    let slot: Value = serde_json::from_slice(&fs::read(path("slot")).unwrap()).unwrap();
    let worker = OwnedNode::open(&json!({"pid":slot["generation"]}));
    assert_ne!(unsafe { TerminateProcess(worker.0.as_raw_handle(), 1) }, 0);
    worker.assert_exited().await;
    fs::write(path("dock/submit"), "").unwrap();
    assert_eq!(receiver.next().await.accept(&registration)["sessionId"], id);
    assert_eq!(script_evidence(&setup, "outcomes.json").await["first"]["ok"], true);
    assert_eq!(fs::read_to_string(path("loads")).unwrap().lines().count(), 1);
    // A same-process fork needs a new registration and proof of possession;
    // a stale heartbeat cannot make even the same host target actionable.
    assert_eq!(registration.event(addr, "unregister", None).await.status, 200);
    let switched = AgentCredentials::register(addr, "fork", json!({
        "harness":"omp", "cwd":report["cwd"], "pid":report["pid"], "business":true,
        "forkSources":[{"kind":"fork","sessionId":"fork","parentSessionId":id}]
    })).await;
    assert_eq!(registration.agent_id, switched.agent_id);
    assert!(registration.token != switched.token);
    assert_eq!(registration.event(addr, "heartbeat", None).await.status, 401);
    fs::write(path("dock/close-0"), "").unwrap();
    assert_eq!(script_evidence(&setup, "result-0").await["ok"], false);
    assert!(!path("checks").exists());
    assert_eq!(switched.event(addr, "heartbeat", None).await.status, 200);
    // Revoke the authorizing registration during the first rebuild. Even
    // a newly acknowledged registration for this same PID cannot release
    // an old operation that was still waiting for a Worker.
    fs::write(path("hold"), "").unwrap();
    fs::write(path("dock/close-1"), "").unwrap();
    assert!(crate::common::wait_until(WAIT, || path("held").exists()).await);
    assert_eq!(switched.event(addr, "unregister", None).await.status, 200);
    let back = AgentCredentials::register(addr, id, json!({
        "harness":"omp", "cwd":report["cwd"], "pid":report["pid"], "business":true
    })).await;
    assert_eq!(back.event(addr, "heartbeat", None).await.status, 200);
    fs::remove_file(path("hold")).unwrap();
    assert_eq!(script_evidence(&setup, "result-1").await["ok"], false);
    assert!(!path("checks").exists(), "a new native admission released an old close");
    let current_worker = || {
        let loads = fs::read_to_string(path("loads")).unwrap();
        let pid: u32 = loads.lines().last().unwrap().parse().unwrap();
        OwnedNode::open(&json!({"pid":pid}))
    };
    let replacement = current_worker();
    let mut changed = slot.clone();
    changed["generation"] = json!(0);
    let mut expanded = slot.clone();
    expanded["neighbor"] = json!(true);
    let mut interrupted = slot.clone();
    interrupted["interrupt"] = json!(true);
    let mut exit = slot.clone();
    exit["exit"] = json!(true);
    for (index, state) in (2..).zip([changed, expanded, interrupted, slot.clone(), exit, slot]) {
        fs::write(path("slot"), state.to_string()).unwrap();
        fs::write(path(&format!("dock/close-{index}")), "").unwrap();
        if index == 4 {
            assert!(crate::common::wait_until(WAIT, || path("closing").exists()).await);
            assert_ne!(unsafe { TerminateProcess(replacement.0.as_raw_handle(), 1) }, 0);
            replacement.assert_exited().await;
        }
        let receipt = script_evidence(&setup, &format!("result-{index}")).await;
        assert_eq!(receipt["ok"], index == 6, "{index}: {receipt}");
        if index == 6 { node_process.assert_exited().await; }
        let effects = fs::read_to_string(path("effects")).unwrap_or_default();
        assert_eq!(effects, format!("{}\n", report["pid"]).repeat([0, 0, 1, 2, 3, 3][index - 2]));
    }
    assert_eq!(fs::read_to_string(path("checks")).unwrap().lines().count(), 5);
    assert_eq!(fs::read_to_string(path("loads")).unwrap().lines().count(), 3);
    receiver.assert_empty();
    let last = current_worker();
    release(server, agent, manager).await;
    last.assert_exited().await;
}

#[tokio::test]
async fn split_dispatch_uses_the_started_attempt_and_current_receiver() {
    for end in [false, true] {
        let setup = SchedulerFixture::with_driver(SPLIT);
        let host = HerdrFixture::new("split-dispatch");
        prepare(&setup, &host, end, !end);
        let (server, agent, owner) = launch(&setup, &host).await;
        let started = script_evidence(&setup, "started.json").await;
        assert_eq!(started["ok"], true, "{started}");
        let registration = &read_json_lines(&host.path().join("agent-registrations.jsonl"))[0];
        let session = registration["sessionId"].as_str().unwrap();
        let old = host.agent_registration(session);
        assert_eq!(started["value"]["agentId"], old.agent_id);
        assert_eq!(old.event(server.addr(), "unregister", None).await.status, 200);
        let mut receiver = input_receiver::Receiver::start().await;
        let current = AgentCredentials::register(server.addr(), session, json!({
            "harness":if end {"pi"} else {"omp"}, "cwd":setup.fixture.path("dock"),
            "inputPort":receiver.port(), "business":!end,
        })).await;
        assert_eq!(current.agent_id, old.agent_id);
        fs::write(setup.fixture.path("dock/submit"), "").unwrap();
        let request = receiver.next().await.accept(&current);
        let result = script_evidence(&setup, "outcomes.json").await;
        for stage in ["first", "replay"] {
            assert_eq!(result[stage]["ok"], true, "{result}");
            assert_eq!(result[stage]["value"]["agentId"], current.agent_id);
        }
        assert_eq!(request["sessionId"], session);
        let input = &request["input"];
        let text = if end { input.as_str().unwrap() } else {
            assert_eq!(input["name"], "teach");
            assert_eq!(input["args"], ARGS);
            input["instructions"].as_str().unwrap()
        };
        assert!(text.starts_with(PROMPT));
        let payload: Value = serde_json::from_str(&text[text.rfind("\n\n{").unwrap()+2..]).unwrap();
        assert_eq!(payload["input"], WORK);
        assert_eq!(payload["files"][0]["id"], "evidence");
        assert_eq!(fs::read_to_string(payload["files"][0]["path"].as_str().unwrap()).unwrap(), "owned material");
        assert_eq!(payload["outputRule"], json!([]));
        receiver.assert_empty();
        assert!(!host.calls().iter().any(|call| matches!(call["kind"].as_str(), Some("connect_input" | "agent_prompt"))));
        release(server, agent, owner).await;
    }
}

// P45: once the receiver has invoked native input, losing its acknowledgement
// must not look like a pre-call rejection or authorize a second submission.
#[tokio::test]
async fn split_dispatch_keeps_rejected_and_unknown_results_without_replay() {
    for (end, behavior, reason, submissions) in [
        (true, json!({"fail_prompt":true}), "rejected: controlled refusal", 0),
        (false, json!({"prompt_fault":"disconnect"}), "outcome unknown", 1),
    ] {
        let setup = SchedulerFixture::with_driver(SPLIT);
        let host = HerdrFixture::new("node-receipt");
        host.set_behavior(behavior);
        prepare(&setup, &host, end, end);
        let (server, agent, owner) = launch(&setup, &host).await;
        let started = script_evidence(&setup, "started.json").await;
        assert_eq!(started["ok"], true, "{started}");
        assert!(read_json_lines(&host.path().join("submitted.jsonl")).is_empty());
        fs::write(setup.fixture.path("dock/submit"), "").unwrap();
        let result = script_evidence(&setup, "outcomes.json").await;
        assert_eq!(result["wrong"]["error"]["code"], "console-operation-invalid");
        assert_eq!(result["first"]["ok"], false);
        let message = result["first"]["error"]["message"].as_str().unwrap();
        assert!(message.contains("Agent started") && message.contains(reason), "{message}");
        assert_eq!(result["replay"]["error"], result["first"]["error"]);
        let calls = host.calls();
        assert!(!calls.iter().any(|call| call["kind"] == "agent_prompt"));
        let inputs: Vec<_> = calls.iter().filter(|call| call["kind"] == "connect_input").collect();
        assert_eq!(inputs.len(), 1);
        assert_eq!(inputs[0]["agentId"], started["value"]["agentId"]);
        assert_eq!(read_json_lines(&host.path().join("submitted.jsonl")).len(), submissions);
        let history = body(get_over_tcp(server.addr(), "/api/agents/history").await, 200);
        assert!(history["sessions"].as_array().unwrap().iter().any(|row| row["agentId"] == inputs[0]["agentId"]));
        release(server, agent, owner).await;
    }
}

const WORK: &str = "Inspect the named brief — 甲";
const PROMPT: &str = "/skill:literal\nOnly use the given file.";

const ARGS: &str = r#"  --label "two words" 参数
line two  "#;

fn prepare(setup: &SchedulerFixture, host: &HerdrFixture, end: bool, skill: bool) {
    let config = fs::read_to_string(&setup.source).unwrap()
        .replace("active = 'app'", "active = 'tui'")
        .replace("workspace_name = 'absent'", "workspace_name = 'bot-playground'");
    fs::write(&setup.source, format!("{config}\ncore.agent_host.implementations.tui.config.executable = '{}'\n", host.executable().display())).unwrap();
    fs::write(setup.fixture.path("meta-data/task-options.toml"), fs::read_to_string(test_metadata_file()).unwrap()
        .replace("openai-codex/gpt-6.2-sol", "fixture/mechanical")).unwrap();
    let tasks = setup.fixture.path("meta-data/tasks.json");
    let mut catalog: Value = serde_json::from_slice(&fs::read(&tasks).unwrap()).unwrap();
    catalog["tasks"][1]["prompt"] = json!(PROMPT);
    if end { catalog["tasks"][1]["harness"] = json!("pi"); }
    if skill { catalog["tasks"][1]["skill"] = json!("teach"); }
    fs::write(tasks, catalog.to_string()).unwrap();
    fs::write(setup.fixture.path("dock/brief.txt"), "owned material").unwrap();
    let mut map = setup.definition(WORK);
    map["nodes"]["work"]["end_node"] = json!(end);
    if skill { map["nodes"]["work"]["skill_args"] = json!(ARGS); }
    map["variables"] = json!([{"id":"source","default":{"path":"brief.txt"}}]);
    map["nodes"]["work"]["inputs"] = json!({"evidence":"source"});
    fs::write(&setup.map, map.to_string()).unwrap();
}

async fn launch(setup: &SchedulerFixture, host: &HerdrFixture) -> (Backend, Value, OwnedNode) {
    let server = setup.start().await;
    fs::write(host.path().join("launch_endpoint.txt"), server.addr().to_string()).unwrap();
    let preview = post_json_over_tcp(server.addr(), PREVIEW, &options(REQUEST).to_string()).await;
    assert_eq!(preview.status, 200, "{}", preview.body);
    let agent = approve(&server, &launch_commit_path(&preview)).await["agent"].clone();
    let owner = OwnedNode::open(&agent);
    (server, agent, owner)
}

async fn release(server: Backend, agent: Value, owner: OwnedNode) {
    let id = agent["agentId"].as_str().unwrap();
    body(post_json_over_tcp(server.addr(), &format!("{CREATE}/{id}/release"), &json!({"runId":agent["runId"]}).to_string()).await, 200);
    owner.assert_exited().await;
}

async fn provider(fixture: &Fixture) -> TestServer {
    let provider = TestServer::start_app(Router::new().route("/v1/chat/completions", post(|Json(request): Json<Value>| async move {
        let (delta, reason) = if request["messages"].as_array().unwrap().iter().any(|m| m["role"] == "tool") {
            (json!({"role":"assistant","content":"dispatch returned"}), "stop")
        } else {
            (json!({"role":"assistant","tool_calls":[{"index":0,"id":"owned_dispatch","type":"function",
                "function":{"name":"run","arguments":r#"{"action":"dispatch","nodeId":"work"}"#}}]}), "tool_calls")
        };
        ([("content-type", "text/event-stream")], format!("data: {}\n\ndata: [DONE]\n\n", json!({
            "id":"owned-stream", "object":"chat.completion.chunk", "created":1,
            "choices":[{"index":0,"delta":delta,"finish_reason":reason}],
        })))
    }))).await;
    fixture.configure_model(&format!("http://{}/v1", provider.addr()));
    provider
}

fn test_workflow_fixture() -> SchedulerFixture {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let module = root.join(".test-artifacts/pi-babel/durable-workflow.mjs");
    assert!(module.is_file(), "Missing {}. Run bun scripts/build-test-workflow.mjs", module.display());
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    let quoted = toml::Value::String(module.to_str().unwrap().to_owned());
    fixture.append_local(&format!("core.agent.pi-durable.native_workflow.module = {quoted}"));
    SchedulerFixture::configured(fixture, source)
}

#[tokio::test]
#[ignore = "requires bun scripts/build-test-workflow.mjs"]
async fn real_durable_dispatch() {
    for end in [false, true] {
        dispatch(end, false, json!({}), None).await;
        dispatch(end, true, json!({}), None).await;
    }
    dispatch(false, true, json!({"fail_prompt":true}), Some("rejected: controlled refusal")).await;
    dispatch(true, false, json!({"prompt_fault":"disconnect"}), Some("outcome unknown")).await;
}

async fn dispatch(end: bool, skill: bool, behavior: Value, failure: Option<&str>) {
    let host = HerdrFixture::new("durable-external");
    let setup = test_workflow_fixture();
    prepare(&setup, &host, end, skill);
    host.set_behavior(behavior);
    let _provider = provider(&setup.fixture).await;
    let (server, agent, owner) = launch(&setup, &host).await;
    let ready = wait_for_view(&server, agent["agentId"].as_str().unwrap(), |view| message_texts(view).contains(&"dispatch returned")).await;
    let call = &ready["workflow"]["calls"][0];
    let node = &call["nodes"][0];
    assert_eq!(node["execution"]["kind"], if end { "end" } else { "external" }, "{}", ready["tools"]);
    assert_eq!(node["status"], if end && failure.is_none() { "completed" } else { "launched" });
    let tool = &ready["tools"][0];
    assert_eq!(tool["isError"], failure.is_some(), "{tool}");
    if let Some(reason) = failure {
        let error = tool["errorText"].as_str().unwrap();
        assert!(error.contains("Agent started") && error.contains(reason), "{error}");
    } else {
        let receipt: Value = serde_json::from_str(tool["resultText"].as_str().unwrap()).unwrap();
        assert_eq!(receipt["attemptId"], node["attemptId"]);
        assert_eq!(receipt["agentId"], node["execution"]["agentId"]);
    }
    let submitted = read_json_lines(&host.path().join("submitted.jsonl"));
    assert_eq!(submitted.len(), if failure == Some("rejected: controlled refusal") { 0 } else { 1 });
    let calls = host.calls();
    let inputs: Vec<_> = calls.iter().filter(|c| c["kind"] == "connect_input").collect();
    assert_eq!(inputs.len(), 1, "{}", ready["tools"]);
    assert!(!calls.iter().any(|c| c["kind"] == "agent_prompt"));
    assert_eq!(inputs[0]["agentId"], node["execution"]["agentId"]);
    assert_eq!(inputs[0]["harness"], if end { "pi" } else { "omp" });
    let input = &inputs[0]["input"];
    let text = if skill {
        assert_eq!(input["name"], "teach");
        assert_eq!(input["args"], ARGS);
        input["instructions"].as_str().unwrap()
    } else {
        input.as_str().expect("plain text, not a Skill")
    };
    assert_eq!(text.contains("You are a workflow node."), !end);
    assert_eq!(text.contains("Do not use node approval or report."), end);
    assert!(text.starts_with(PROMPT));
    let payload: Value = serde_json::from_str(&text[text.rfind("\n\n{").unwrap()+2..]).unwrap();
    assert_eq!(payload["input"], format!("{WORK}\n\nParent Map request:\n{REQUEST}"));
    assert_eq!(payload["files"][0]["id"], "evidence");
    assert_eq!(fs::read_to_string(payload["files"][0]["path"].as_str().unwrap()).unwrap(), "owned material");
    let registration = &read_json_lines(&host.path().join("agent-registrations.jsonl"))[0];
    let auth = AgentCredentials { agent_id: registration["agentId"].as_str().unwrap().into(), token: registration["token"].as_str().unwrap().into() };
    let history = body(get_over_tcp(server.addr(), "/api/agents/history").await, 200);
    let saved = history["sessions"].as_array().unwrap().iter().find(|row| row["agentId"] == auth.agent_id).unwrap();
    let options = &saved["records"][0]["launchOptions"];
    assert_eq!(options["role"], if end { "standalone" } else { "node" });
    if skill { assert_eq!(options["skillArgs"], ARGS); }
    if end {
        for (action, request) in [
            ("approve", json!({"agentId":auth.agent_id,"executionId":node["attemptId"],"source":"auto"})),
            ("report", json!({"agentId":auth.agent_id,"body":"not node work","canComplete":true,"outputs":[]})),
        ] {
            let response = auth.request(server.addr(), "POST", &format!("/api/workflow/node/{action}"), Some(&request.to_string())).await;
            assert_eq!(response.status, 401, "{action}: {}", response.body);
        }
    } else {
        let context = body(auth.request(server.addr(), "POST", "/api/workflow/node/context", Some(&json!({"agentId":auth.agent_id}).to_string())).await, 200);
        assert_eq!(context["executionId"], node["attemptId"]);
        assert_eq!(context["runId"], call["callId"]);
        assert_eq!(context["nodeId"], "work");
    }
    release(server, agent, owner).await;
}
