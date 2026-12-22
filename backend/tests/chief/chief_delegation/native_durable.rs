use super::*;
use std::path::PathBuf;

const CREATE: &str = "/api/agents/orchestrate";
const REPORTS: &str = "/api/chief/reports";

const PEER: &str = r#"
import { appendFileSync, writeFileSync } from 'node:fs';
import { createInterface } from 'node:readline';
const lines = createInterface({ input: process.stdin })[Symbol.asyncIterator]();
const { agentId, runId, database, conversationId = 1 } = JSON.parse((await lines.next()).value);
const send = frame => process.stdout.write(JSON.stringify({ agentId, runId, ...frame }) + '\n');
writeFileSync(database, 'owned native chief peer');
send({ type: 'ready', conversationId, pid: process.pid });
let pending;
for await (const line of lines) {
  const frame = JSON.parse(line);
  const { type, commandId, requestId, report, text } = frame;
  if (type === 'input') {
    if (requestId.startsWith('workflow-report:')) {
      appendFileSync('manager-inputs.jsonl', JSON.stringify({ conversationId: frame.conversationId, text }) + '\n');
    } else if (text === 'acknowledge report') {
      send({ type: 'nativeChiefReportResult', commandId: pending, ok: true, value: { received: true, process: true } });
      pending = undefined;
    } else {
      const request = JSON.parse(text);
      send({ type: 'operation', operationId: requestId, conversationId: request.conversationId ?? conversationId, operation: request.operation });
    }
    send({ type: 'inputAccepted', commandId, submissionId: commandId });
    send({ type: 'inputCompleted', requestId });
  } else if (type === 'operationResult') {
    writeFileSync(`${frame.operationId}.json`, JSON.stringify(frame));
  } else if (type === 'nativeNode' && frame.action === 'report') {
    appendFileSync('node-reports.jsonl', JSON.stringify(frame.report) + '\n');
    if (frame.report.body === 'manager-only-492') {
      send({ type: 'nativeProjection', calls: [{callId: 'dispatch:42', conversationId: 23}], confirmations: [] });
    }
    send({ type: 'nativeNodeResult', commandId, ok: true, value: { saved: true, reportId: frame.report.reportId } });
  } else if (type === 'nativeChiefReport') {
    appendFileSync('chief-deliveries.jsonl', JSON.stringify(report) + '\n');
    if (frame.reportId !== report.id) throw new Error('report identity mismatch');
    if (report.body.summary === 'hold receipt') {
      pending = commandId;
      send({ type: 'nativeNodeResult', commandId, ok: true, value: { received: true, process: true } });
      writeFileSync('report-awaiting-ack.json', JSON.stringify(report));
    } else if (report.body.summary === 'refuse receipt') {
      send({ type: 'nativeChiefReportResult', commandId, ok: false, error: { code: 'native-chief-report-refused', message: 'refused' } });
    } else {
      send({ type: 'nativeChiefReportResult', commandId, ok: true, value: { received: true } });
    }
  } else if (type !== 'resume') throw new Error(`unexpected command: ${type}`);
}
"#;

struct Chief { fixture: Fixture, agent: Value }

impl Chief {
    async fn start() -> Self {
        let mut fixture = Fixture::new().await;
        let root = fixture.root.path();
        let node = std::env::split_paths(&std::env::var_os("PATH").expect("Node on PATH"))
            .map(|path| path.join("node.exe"))
            .find(|path| path.is_absolute() && path.is_file()).expect("installed Node");
        let cli = root.join("pi-durable/dist/cli.mjs");
        fs::create_dir_all(cli.parent().unwrap()).unwrap();
        fs::write(&cli, PEER).unwrap();
        fs::write(root.join("auth.json"), "{}").unwrap();
        let quote = |path: PathBuf| toml::Value::String(path.to_str().unwrap().into()).to_string();
        let local = root.join("config.toml");
        fs::write(&local, format!(r#"
            core.roots.project = {}
            environment.core.node.executable = {{ type = 'file', entry = {} }}
            core.agent.pi-durable.auth_file = {}
            core.agent.pi-durable.native_workflow.module = {}
        "#, quote(root.to_owned()), quote(node), quote(root.join("auth.json")), quote(cli))).unwrap();
        fixture.config.local_file = Some(local);
        drop(fixture.server);
        fixture.server = TestServer::start(&fixture.config).await;
        let entry = Self::task(&fixture, "Durable chief", "chief", "").await;
        let agent = body(post_json_over_tcp(fixture.server.addr(), CREATE,
            &json!({"taskId":entry["id"],"zoneId":"work-zone","purpose":"chief"}).to_string()).await, 201);
        Self { fixture, agent }
    }

    async fn task(f: &Fixture, name: &str, role: &str, prompt: &str) -> Value {
        let tasks = post(&f.server, "/api/tasks", json!({"name":name,"taskType":role,
            "harness":"pi-durable","model":"gpt-6.2-sol","thinking":"high","prompt":prompt})).await;
        tasks["tasks"].as_array().unwrap().iter().find(|task| task["name"] == name).unwrap().clone()
    }

    fn addr(&self) -> std::net::SocketAddr { self.fixture.server.addr() }
    fn url(&self) -> String { format!("{CREATE}/{}", self.agent["agentId"].as_str().unwrap()) }

    async fn input(&self, id: &str, text: &str) {
        body(post_json_over_tcp(self.addr(), &format!("{}/input", self.url()), &json!({
            "runId":self.agent["runId"],"requestId":id,"text":text,
        }).to_string()).await, 202);
    }

    async fn checkpoint(&self, name: &str) -> Value {
        let path = self.fixture.root.path().join("work").join(format!("{name}.json"));
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if let Some(value) = fs::read(&path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()) { return value; }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }).await.unwrap_or_else(|_| panic!("missing native operation response {name}"))
    }

    async fn op(&self, id: &str, operation: Value) -> Value {
        self.input(id, &json!({"operation":operation}).to_string()).await;
        self.checkpoint(id).await
    }

    async fn close(self) {
        body(post_json_over_tcp(self.addr(), &format!("{}/release", self.url()), &json!({"runId":self.agent["runId"]}).to_string()).await, 200);
    }
}

fn args() -> Value {
    json!({"botId":"brief-bot","zoneId":"work-zone","input":"Summarize only the supplied brief.",
        "materials":[{"id":"brief","zoneId":"material-zone","path":"brief.txt"}]})
}

fn launch(id: &str, args: Value) -> Value { json!({"type":"nativeLaunchTask","delegationId":id,"args":args}) }

// S2: an accepted report belongs to its Map call, never to the visible chief.
#[tokio::test]
async fn saved_node_report_requires_its_own_manager_conversation() {
    let chief = Chief::start().await;
    let f = &chief.fixture;
    fs::create_dir_all(&f.config.scheduler.map_directory).unwrap();
    fs::write(f.config.scheduler.map_directory.join("report.json"), json!({
        "title":"Report","description":"","nodes":{"work":{"title":"Work","bot_id":"brief-bot",
        "input":"Analyze","zone":"work-zone","blocked_by":[]}}
    }).to_string()).unwrap();
    let map = chief.op("load", json!({"type":"nativeLoadMap","map":"report.json"})).await;
    let parent = json!({"callId":"dispatch:42","nodeId":"work","attemptId":"attempt:1"});
    let resolved = chief.op("resolve", json!({"type":"nativeResolveNode","map":"report.json","parent":parent,
        "target":map["value"]["nodes"]["work"]["target"],"request":"Analyze","dependencies":[]})).await;
    assert_eq!(resolved["value"]["kind"], "external", "{resolved}");
    let started = chief.op("start", json!({"type":"nativeStartNode","parent":parent,
        "input":resolved["value"]["input"],"request":"Analyze","expectedOutputs":[]})).await;
    assert_eq!(started["ok"], true, "{started}");
    let node = f.agent("worker-a");
    assert_eq!(started["value"]["agentId"], node.agent_id);
    for (marker, status) in [("no-manager-731", "not-attempted"), ("manager-only-492", "submitted")] {
        let sent = body(agent_post(chief.addr(), &node, "/api/workflow/node/report",
            json!({"body":marker,"canComplete":false,"outputs":[]})).await, 200);
        assert_eq!(sent["saved"], true);
        assert_eq!(sent["report"]["body"], marker);
        assert_eq!(sent["notification"]["status"], status);
    }
    // A replay of the same native report receipt must not enqueue another input.
    let replay = body(agent_post(chief.addr(), &node, "/api/workflow/node/report",
        json!({"body":"manager-only-492","canComplete":false,"outputs":[]})).await, 200);
    assert_eq!(replay["saved"], true);
    let reports = common::read_json_lines(&f.root.path().join("work/node-reports.jsonl"));
    assert_eq!(reports[1]["reportId"], replay["report"]["id"]);
    let inputs = common::read_json_lines(&f.root.path().join("work/manager-inputs.jsonl"));
    assert_eq!(inputs.len(), 1);
    assert_eq!(inputs[0]["conversationId"], 23);
    assert!(inputs[0]["text"].as_str().unwrap().ends_with("manager-only-492"));
    chief.close().await;
}

#[tokio::test]
async fn bot_rejects_ambiguous_task_then_resolves_the_bundled_copy_after_repair() {
    let chief = Chief::start().await;
    let f = &chief.fixture;
    let package = common::write_suite(&f.config.suites.directory, "shared", json!({"name":"Shared", "harness":"omp"}));
    fs::write(package.join("tasks.json"), json!({"tasks":[f.worker]}).to_string()).unwrap();
    let plan = json!({"type":"nativePrepareDelegation","args":args()});
    let rejected = chief.op("ambiguous", plan.clone()).await;
    assert_eq!(rejected["error"]["code"], "task-id-conflict", "{rejected}");
    let root = &f.config.tasks.storage_file;
    let mut definitions: Value = serde_json::from_slice(&fs::read(root).unwrap()).unwrap();
    definitions["tasks"].as_array_mut().unwrap().retain(|task| task["id"] != f.worker["id"]);
    fs::write(root, definitions.to_string()).unwrap();
    let accepted = chief.op("repaired", plan).await;
    assert_eq!(accepted["value"]["kind"], "task", "{accepted}");
    chief.close().await;
}

#[tokio::test]
async fn ah19_native_chief_task_starts_once_reads_and_receives_the_original_report() {
    let chief = Chief::start().await;
    let f = &chief.fixture;
    let definitions = json!({"type":"nativeChiefDefinitions","args":{"kind":"bots"}});
    chief.input("nonroot", &json!({"conversationId":2,"operation":definitions}).to_string()).await;
    assert_eq!(chief.checkpoint("nonroot").await["error"]["code"], "orchestrate-operation-forbidden");
    assert_eq!(chief.op("visible-bots", definitions).await["value"]["bots"][0]["id"], "brief-bot");
    let mut invalid = args();
    invalid["managerTaskId"] = "not-for-tasks".into();
    assert_eq!(chief.op("task-manager-refused", json!({"type":"nativePrepareDelegation","args":invalid})).await["error"]["code"],
        "delegation-manager-unexpected");
    let mut invalid = args();
    invalid["materials"][0]["path"] = "../work/unapproved.txt".into();
    assert_eq!(chief.op("material-refused", json!({"type":"nativePrepareDelegation","args":invalid})).await["ok"], false);
    let plan = chief.op("task-plan", json!({"type":"nativePrepareDelegation","args":args()})).await;
    assert_eq!(plan["value"]["kind"], "task");
    assert_eq!(plan["value"]["title"], "确认 Bot 委派启动");
    assert!(plan["value"].get("definition").is_none());
    let mut task = f.worker.clone();
    let task_id = task.as_object_mut().unwrap().remove("id").unwrap();
    task["prompt"] = "Read and preserve the revised Task instruction.".into();
    body(common::request_json_over_tcp(chief.addr(), "PUT", &format!("/api/tasks/{}", task_id.as_str().unwrap()), Some(&task.to_string())).await, 200);
    let started = chief.op("task-start", launch("chief:9", args())).await;
    let id = started["value"]["launchId"].as_str().expect("startup receipt ID");
    assert!(plan["value"].get("workspaceTarget").is_none());
    assert_eq!(started["value"]["stage"], "starting");
    let finished = terminal(&f.server, id).await;
    let history = body(get_over_tcp(chief.addr(), "/api/agents/history").await, 200);
    let record = &history["sessions"][0]["records"][0];
    assert_eq!(record["launchOptions"]["zoneId"], "work-zone");
    assert!(record["launchTitle"].as_str().unwrap().starts_with("[worker] work-zone · "));
    assert!(record["launchOptions"]["quickTitle"].is_null());
    assert_eq!(record["launchOptions"]["origin"]["kind"], "delegation");
    assert!(record["launchOptions"].get("workspaceTarget").is_none());
    assert_eq!(finished["stage"], "succeeded", "{finished}");
    let submissions = f.herdr.path().join("submitted.jsonl");
    let submitted = fs::read_to_string(&submissions).unwrap();
    assert!(submitted.contains("Read and preserve the revised Task instruction."));
    assert!(submitted.contains("Summarize only the supplied brief."));
    assert!(submitted.contains("brief.txt"));
    assert_eq!(chief.op("task-replay", launch("chief:9", args())).await["value"]["launchId"], id);
    let mut changed = args();
    changed["input"] = "a different request".into();
    assert_eq!(chief.op("task-id-conflict", launch("chief:9", changed)).await["error"]["code"], "delegation-identity-conflict");
    assert_eq!(fs::read_to_string(&submissions).unwrap(), submitted);

    let submit = |summary: &str| {
        let mut report = json!({"background":"User requested a private brief summary; publishing was forbidden.",
            "execution":"Brief analyst, supplied brief 731, work-zone","result":"success",
            "summary":"The brief was analyzed; publication remains blocked pending user decision.",
            "deliverables":["C:/isolated-delivery/summary.txt"],"pendingDecisions":["Does the summary meet the request?"],"outputs":[]});
        report["summary"] = summary.into();
        json!({"body":report})
    };
    let outsider = f.admit("not-delegated").await;
    assert_eq!(body(agent_post(chief.addr(), &outsider, REPORTS, submit("not eligible")).await, 403)["code"], "chief-report-unassociated");
    let sender = f.agent("worker-a");
    assert_eq!(finished["agentId"], sender.agent_id);
    let sending = agent_post(chief.addr(), &sender, REPORTS, submit("hold receipt"));
    let inspect = async {
        let report = chief.checkpoint("report-awaiting-ack").await;
        assert_eq!(report["delegationId"], id);
        let report_id = report["id"].as_str().unwrap();
        let path = format!("{REPORTS}/{report_id}/receipt");
        assert_eq!(body(get_over_tcp(chief.addr(), &path).await, 200), json!({"received":false,"receipt":null}));
        chief.input("valid-report-ack", "acknowledge report").await;
        report
    };
    let (sent, delivered) = tokio::join!(sending, inspect);
    let sent = body(sent, 200);
    assert_eq!(sent["notification"]["status"], "submitted");
    assert_eq!(sent["report"], delivered);
    let bytes = fs::read(f.config.data_directory.join("session-history.delegations.json")).unwrap();
    let ledger: Value = serde_json::from_slice(&bytes).unwrap();
    let saved_launch = &ledger["records"][0]["launch"];
    assert_eq!(saved_launch["agentId"], sender.agent_id);
    assert_eq!(saved_launch["stage"], "succeeded");
    for field in ["workspace", "tabId", "paneId"] {
        assert!(saved_launch.get(field).is_none(), "saved host location: {field}");
    }
    let report_id = delivered["id"].as_str().unwrap();
    let path = format!("{REPORTS}/{report_id}/receipt");
    let receipt = body(get_over_tcp(chief.addr(), &path).await, 200);
    assert_eq!(receipt["received"], true);
    assert_eq!(receipt["receipt"]["agentId"], chief.agent["agentId"]);
    let read = |id: &str| json!({"type":"nativeReadChiefReport","id":id});
    let read_back = chief.op("read-delivered", read(report_id)).await;
    assert_eq!(read_back["value"]["report"], delivered);
    assert_eq!(read_back["value"]["receipt"], receipt["receipt"]);
    assert_eq!(read_back["value"]["process"], false);
    assert_eq!(chief.op("read-absent", read("does-not-exist")).await["error"]["code"], "chief-report-not-found");
    let repeat = body(agent_post(chief.addr(), &sender, &format!("{REPORTS}/{report_id}/resend"), json!({})).await, 200);
    assert_eq!(repeat["notification"]["status"], "not-attempted");
    assert_eq!(repeat["report"], delivered);
    assert_eq!(common::read_json_lines(&f.root.path().join("work/chief-deliveries.jsonl")).as_slice(), std::slice::from_ref(&delivered));

    for (summary, status, sequence) in [("refuse receipt", "failed", "denied"), ("malformed receipt", "uncertain", "unknown")] {
        let sent = body(agent_post(chief.addr(), &sender, REPORTS, submit(summary)).await, 200);
        assert_eq!(sent["notification"]["status"], status);
        let read_back = chief.op(sequence, read(sent["report"]["id"].as_str().unwrap())).await;
        assert_eq!(read_back["value"]["report"], sent["report"]);
        assert_eq!(read_back["value"]["notification"], sent["notification"]);
        assert_eq!(read_back["value"]["received"], false);
        assert_eq!(read_back["value"]["process"], false);
    }
    // A damaged notification log must not hide the report or manufacture a receipt.
    fs::write(f.config.data_directory.join("session-history.chief-reports.notifications.jsonl"), "torn").unwrap();
    let saved = body(agent_post(chief.addr(), &sender, REPORTS, submit("refuse receipt")).await, 200);
    assert_eq!(saved["saved"], true);
    assert_eq!(saved["notification"]["status"], "failed");
    assert_eq!(saved["diagnostic"]["recorded"], false);
    let view = chief.op("read-without-notification", read(saved["report"]["id"].as_str().unwrap())).await;
    assert!(view["value"]["report"] == saved["report"], "saved report unavailable after notification log fault");
    assert_eq!(view["value"]["received"], false);
    assert_eq!(view["value"]["notification"]["status"], "uncertain");
    let current = body(get_over_tcp(chief.addr(), "/api/chief").await, 200);
    post(&f.server, "/api/chief/release", json!({"claimId":current["current"]["claimId"]})).await;
    assert_eq!(chief.op("vacant-read", read(report_id)).await["error"]["code"], "chief-not-current");
    assert_eq!(chief.op("vacant-launch", launch("chief:10", args())).await["error"]["code"], "chief-not-current");
    // AH14 P26: keep the former chief alive as a negative control while a
    // different chief owns the claim. A vacant claim is not the same case.
    let replacement = Chief::task(f, "Replacement", "chief", "").await;
    let active = body(post_json_over_tcp(chief.addr(), CREATE, &json!({
        "taskId":replacement["id"],"zoneId":"work-zone","purpose":"chief"
    }).to_string()).await, 201);
    let claim = body(get_over_tcp(chief.addr(), "/api/chief").await, 200);
    assert_eq!(claim["current"]["agentId"], active["agentId"]);
    assert_ne!(active["agentId"], chief.agent["agentId"]);
    let calls = f.herdr.calls().len();
    let deliveries = f.root.path().join("work/chief-deliveries.jsonl");
    let notices = common::read_json_lines(&deliveries);
    assert_eq!(chief.op("retired-read", read(report_id)).await["error"]["code"], "chief-not-current");
    assert_eq!(chief.op("retired-launch", launch("chief:11", args())).await["error"]["code"], "chief-not-current");
    assert_eq!(f.herdr.calls().len(), calls, "revoked chief must not start another Agent");
    assert_eq!(common::read_json_lines(&deliveries), notices);
    assert!(!f.config.scheduler.run_directory.exists());
    let active_id = active["agentId"].as_str().unwrap();
    post(&f.server, &format!("{CREATE}/{active_id}/release"), json!({"runId":active["runId"]})).await;
    chief.close().await;
}

// AH14 P26 / S2 + S3: an execution association survives loss of liveness,
// but it cannot authorize a save or notification until the same sender returns.
#[tokio::test]
async fn ah14_offline_delegate_cannot_report_until_its_heartbeat() {
    let chief = Chief::start().await;
    let f = &chief.fixture;
    let start = chief.op("delegate", launch("offline-check", args())).await;
    let finished = terminal(&f.server, start["value"]["launchId"].as_str().unwrap()).await;
    let sender = f.agent("worker-a");
    assert_eq!(finished["agentId"], sender.agent_id);
    let mut events = common::sse::SseConnection::open(chief.addr(), "/api/sessions/events", &[]).await;
    let snapshot = events.next_event("snapshot").await.json();
    assert_eq!(snapshot["sessions"][0]["online"], true);
    loop {
        let frame = events.next_frame_within(Duration::from_secs(20)).await.expect("offline update");
        if frame.event.is_none() { continue; }
        frame.named("upsert");
        assert_eq!(frame.json()["session"]["sessionId"], "worker-a");
        assert_eq!(frame.json()["session"]["online"], false);
        break;
    }
    let report = |marker: &str| json!({"body":{"background":marker,"execution":"assigned worker",
        "result":"blocked","summary":"refuse receipt","deliverables":[],"pendingDecisions":[]}});
    let offline = agent_post(chief.addr(), &sender, REPORTS, report("offline")).await;
    assert_eq!(body(offline, 409)["code"], "agent-offline");
    assert_eq!(body(get_over_tcp(chief.addr(), REPORTS).await, 200)["reports"], json!([]));
    let deliveries = f.root.path().join("work/chief-deliveries.jsonl");
    assert!(!deliveries.exists());
    assert_eq!(sender.event(chief.addr(), "heartbeat", None).await.status, 200);
    let accepted = body(agent_post(chief.addr(), &sender, REPORTS, report("back online")).await, 200);
    assert_eq!(accepted["saved"], true);
    assert_eq!(accepted["report"]["body"]["background"], "back online");
    assert_eq!(common::read_json_lines(&deliveries), vec![accepted["report"].clone()]);
    chief.close().await;
}

// S2/S3: use the actual delegation, then change only its live admission.
#[tokio::test]
async fn chief_report_requires_current_business_credentials_and_a_successful_save() {
    let chief = Chief::start().await;
    let f = &chief.fixture;
    let start = chief.op("delegate", launch("report-check", args())).await;
    let finished = terminal(&f.server, start["value"]["launchId"].as_str().unwrap()).await;
    let original = f.agent("worker-a");
    assert_eq!(finished["agentId"], original.agent_id);
    let sibling = AgentCredentials::register(chief.addr(), "reader", json!({
        "cwd":f.root.path().join("work"),"harness":"pi",
        "forkSources":[{"kind":"fork","sessionId":"reader","parentSessionId":"worker-a"}]
    })).await;
    assert_eq!(sibling.agent_id, original.agent_id);
    let report = json!({"body":{"background":"private-notification-7531","execution":"assigned worker",
        "result":"blocked","summary":"refuse receipt","deliverables":[],"pendingDecisions":[]}});
    let calls = f.herdr.calls().len();
    assert_eq!(agent_post(chief.addr(), &sibling, REPORTS, report.clone()).await.status, 401);
    assert_eq!(original.event(chief.addr(), "unregister", None).await.status, 200);
    let current = f.admit("worker-a").await;
    assert_eq!(current.agent_id, original.agent_id);
    assert_eq!(agent_post(chief.addr(), &original, REPORTS, report.clone()).await.status, 401);
    assert_eq!(body(get_over_tcp(chief.addr(), REPORTS).await, 200)["reports"], json!([]));

    let ledger = f.config.data_directory.join("session-history.chief-reports.jsonl");
    fs::create_dir(&ledger).unwrap();
    let failed = body(agent_post(chief.addr(), &current, REPORTS, report.clone()).await, 500);
    assert_eq!(failed["saved"], false);
    assert_eq!(failed["notification"]["status"], "not-attempted");
    fs::remove_dir(ledger).unwrap();
    let deliveries = f.root.path().join("work/chief-deliveries.jsonl");
    assert!(!deliveries.exists());

    let saved = body(agent_post(chief.addr(), &current, REPORTS, report.clone()).await, 200);
    assert_eq!(saved["notification"]["status"], "failed");
    let id = saved["report"]["id"].as_str().unwrap();
    assert_eq!(body(get_over_tcp(chief.addr(), &format!("{REPORTS}/{id}")).await, 200), saved["report"]);
    let claim = body(get_over_tcp(chief.addr(), "/api/chief").await, 200);
    post(&f.server, "/api/chief/release", json!({"claimId":claim["current"]["claimId"]})).await;
    let no_chief = body(agent_post(chief.addr(), &current, REPORTS, report).await, 200);
    assert_eq!(no_chief["saved"], true);
    assert_eq!(no_chief["notification"]["status"], "not-attempted");
    assert_eq!(common::read_json_lines(&deliveries).as_slice(), std::slice::from_ref(&saved["report"]));
    assert_eq!(f.herdr.calls().len(), calls, "notification must not use a terminal");
    let diagnostics = fs::read_dir(f.root.path()).unwrap().flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("stderr-"))
        .map(|entry| fs::read_to_string(entry.path()).unwrap()).collect::<String>();
    assert!(diagnostics.contains(id));
    assert!(!diagnostics.contains("private-notification-7531"));
    assert!(!diagnostics.contains(&current.token));
    chief.close().await;
}

#[tokio::test]
async fn native_chief_task_uncertain_input_keeps_one_startup_receipt() {
    let chief = Chief::start().await;
    let f = &chief.fixture;
    let path = f.herdr.path().join("behavior.json");
    let mut behavior: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    behavior["prompt_fault"] = "disconnect".into();
    f.herdr.set_behavior(behavior);
    let started = chief.op("uncertain-start", launch("chief:11", args())).await;
    assert_eq!(started["value"]["stage"], "starting");
    let id = started["value"]["launchId"].as_str().unwrap();
    let finished = terminal(&f.server, id).await;
    assert_eq!(finished["stage"], "failed");
    assert_eq!(finished["inputOutcome"], "unknown");
    assert_eq!(finished["agentId"], f.agent("worker-a").agent_id);
    let attempts = f.herdr.path().join("started.jsonl");
    let before = common::read_json_lines(&attempts);
    let submissions = f.herdr.path().join("submitted.jsonl");
    let submitted = common::read_json_lines(&submissions);
    assert_eq!(submitted.len(), 1);
    assert!(submitted[0]["text"].as_str().unwrap().contains("Summarize only the supplied brief."));
    let replayed = chief.op("uncertain-replay", launch("chief:11", args())).await;
    assert_eq!(replayed["value"], finished);
    assert_eq!(common::read_json_lines(&attempts), before);
    assert_eq!(common::read_json_lines(&submissions), submitted);
    chief.close().await;
}

#[tokio::test]
async fn native_chief_map_freezes_named_files_and_rejects_missing_or_unknown_ones() {
    let chief = Chief::start().await;
    let f = &chief.fixture;
    let manager = Chief::task(f, "Map coordinator", "manager", "Coordinate the approved work.").await;
    fs::create_dir_all(&f.config.scheduler.map_directory).unwrap();
    let path = f.config.scheduler.map_directory.join("chief.json");
    let map = json!({"title":"Chief map","description":"","map_input_rule":{"files":[{"id":"brief","required":true}]},
        "map_output_rule":{"files":[{"id":"proof"}]},"nodes":{
        "work":{"title":"Review","bot_id":"not-yet-created","input":"Read the brief","zone":"work-zone","blocked_by":[]}
    }});
    fs::write(&path, map.to_string()).unwrap();
    fs::write(f.config.scheduler.bot_directory.join("map.json"), json!({"id":"chief-map","name":"Chief map Bot","when":"","description":"",
        "input_rule":"","output_rule":"","map_file":"chief.json"}).to_string()).unwrap();
    fs::create_dir_all(f.root.path().join("materials")).unwrap();
    fs::write(f.root.path().join("materials/brief.txt"), "the approved brief").unwrap();
    let prepare = |inputs, outputs| json!({"type":"nativePrepareDelegation","args":{"botId":"chief-map",
        "zoneId":"material-zone","input":"Approved manager request","materials":inputs,"managerTaskId":manager["id"],"output_rule":outputs}});
    let brief = json!([{"id":"brief","zoneId":"material-zone","path":"brief.txt"}]);
    let prepared = chief.op("map-plan", prepare(brief, json!([{"id":"proof"}]))).await;
    assert!(prepared["ok"].as_bool().unwrap(), "{prepared}");
    let plan = &prepared["value"];
    assert_eq!(plan["kind"], "map");
    assert_eq!(plan["request"], "Approved manager request");
    assert_eq!(plan["instructions"], "Coordinate the approved work.");
    assert_eq!(plan["thinkingLevel"], "high");
    assert_eq!(fs::canonicalize(plan["cwd"].as_str().unwrap()).unwrap(), fs::canonicalize(f.root.path().join("materials")).unwrap());
    assert_eq!(plan["definition"]["nodes"]["work"]["target"]["botId"], "not-yet-created");
    assert_eq!(plan["files"].as_array().unwrap().len(), 1);
    assert_eq!(plan["files"][0]["id"], "brief");
    assert_eq!(plan["files"][0]["zoneId"], "material-zone");
    assert_eq!(fs::canonicalize(plan["files"][0]["path"].as_str().unwrap()).unwrap(),
        fs::canonicalize(f.root.path().join("materials/brief.txt")).unwrap());
    let missing = chief.op("map-input-missing", prepare(json!([]), json!([{"id":"proof"}]))).await;
    assert!(missing["error"]["message"].as_str().unwrap().contains("brief"), "{missing}");
    let unknown = chief.op("map-input-unknown", prepare(json!([{"id":"other","zoneId":"material-zone","path":"brief.txt"}]), json!([{"id":"proof"}]))).await;
    assert!(unknown["error"]["message"].as_str().unwrap().contains("other"), "{unknown}");
    let reject = chief.op("map-output-refused", prepare(json!([{"id":"brief","zoneId":"material-zone","path":"brief.txt"}]), json!([{"id":"other"}]))).await;
    assert_eq!(reject["error"]["code"], "run-preflight-rejected");
    assert!(!f.config.scheduler.run_directory.exists());
    chief.close().await;
}

#[tokio::test]
async fn native_chief_map_resolves_only_missing_root_launch_values() {
    let chief = Chief::start().await;
    let f = &chief.fixture;
    let default = Chief::task(f, "Map default coordinator", "manager", "Default instructions.").await;
    let explicit = Chief::task(f, "Map explicit coordinator", "manager", "Explicit instructions.").await;
    fs::create_dir_all(&f.config.scheduler.map_directory).unwrap();
    fs::create_dir_all(f.root.path().join("materials")).unwrap();
    let path = f.config.scheduler.map_directory.join("defaults.json");
    let base = json!({"title":"Map with defaults","description":"","nodes":{
        "work":{"title":"Review","bot_id":"not-yet-created","input":"Review the request","zone":"work-zone","blocked_by":[]}
    }});
    let mut map = base.clone();
    map["default_manager_task_id"] = json!(format!(" {} ", default["id"].as_str().unwrap()));
    map["default_zone"] = json!(" material-zone ");
    fs::write(&path, map.to_string()).unwrap();
    fs::write(f.config.scheduler.bot_directory.join("defaults.json"), json!({"id":"defaults-bot","name":"Defaults Bot",
        "when":"","description":"","input_rule":"","output_rule":"","map_file":"defaults.json"}).to_string()).unwrap();

    let mut args = json!({"botId":"defaults-bot","input":"Approved manager request","materials":[]});
    let prepare = |args: &Value| json!({"type":"nativePrepareDelegation","args":args});
    let fallback = chief.op("root-defaults", prepare(&args)).await;
    assert_eq!(fallback["value"]["instructions"], "Default instructions.", "{fallback}");
    assert_eq!(fallback["value"]["managerTaskId"], default["id"]);
    assert_eq!(fallback["value"]["zoneId"], "material-zone");
    assert!(fallback["value"]["message"].as_str().unwrap().contains("material-zone"));
    assert_eq!(fs::canonicalize(fallback["value"]["cwd"].as_str().unwrap()).unwrap(),
        fs::canonicalize(f.root.path().join("materials")).unwrap());

    args["managerTaskId"] = explicit["id"].clone();
    args["zoneId"] = json!("work-zone");
    let override_plan = chief.op("root-overrides", prepare(&args)).await;
    assert_eq!(override_plan["value"]["instructions"], "Explicit instructions.", "{override_plan}");
    assert!(override_plan["value"]["message"].as_str().unwrap().contains("work-zone"));
    assert_eq!(fs::canonicalize(override_plan["value"]["cwd"].as_str().unwrap()).unwrap(),
        fs::canonicalize(f.root.path().join("work")).unwrap());

    fs::write(&path, base.to_string()).unwrap();
    let mut missing_zone = args.clone();
    missing_zone.as_object_mut().unwrap().remove("zoneId");
    let refused = chief.op("root-missing-zone", prepare(&missing_zone)).await;
    assert_eq!(refused["error"]["code"], "zone-required", "{refused}");
    args.as_object_mut().unwrap().remove("managerTaskId");
    let refused = chief.op("root-missing-manager", prepare(&args)).await;
    assert_eq!(refused["error"]["code"], "delegation-manager-required", "{refused}");
    chief.close().await;
}

#[tokio::test]
async fn native_chief_map_freezes_named_parameters_and_preview_shows_them() {
    let chief = Chief::start().await;
    let f = &chief.fixture;
    let manager = Chief::task(f, "Parameter coordinator", "manager", "Coordinate the approved work.").await;
    fs::create_dir_all(&f.config.scheduler.map_directory).unwrap();
    let path = f.config.scheduler.map_directory.join("params.json");
    let schema = json!({
        "type":"object",
        "properties":{"github_url":{"type":"string"},"parent_directory":{"type":"string"}},
        "required":["github_url","parent_directory"],
        "additionalProperties":false
    });
    let map = json!({"title":"Parameter map","description":"",
        "map_input_rule":{"files":[{"id":"clone_request","required":true,"parameters":"json","schema":schema.clone()}]},
        "map_output_rule":{"files":[]},"nodes":{"work":{"title":"Review","bot_id":"not-yet-created","input":"Read the brief","zone":"work-zone",
            "input_rule":[{"type":"run","id":"source","run_file_ref":"clone_request"}],"blocked_by":[]}}});
    fs::write(&path, map.to_string()).unwrap();
    fs::write(f.config.scheduler.bot_directory.join("params.json"), json!({"id":"params-bot","name":"Parameter Bot","when":"","description":"",
        "input_rule":"","output_rule":"","map_file":"params.json"}).to_string()).unwrap();
    let map_args = |parameters: Value| json!({"botId":"params-bot","zoneId":"material-zone","input":"Approved manager request",
        "materials":[],"managerTaskId":manager["id"],"parameters":parameters});
    let prepared = chief.op("parameter-plan", json!({"type":"nativePrepareDelegation","args":map_args(json!({
        "clone_request":{"github_url":"git@github.com:example/repo.git","parent_directory":"/work/repos"}}))})).await;
    assert!(prepared["ok"].as_bool().unwrap(), "{prepared}");
    let plan = &prepared["value"];
    assert_eq!(plan["kind"], "map");
    assert_eq!(plan["parameters"], json!({"clone_request":{"github_url":"git@github.com:example/repo.git","parent_directory":"/work/repos"}}));
    assert_eq!(plan["definition"]["inputs"], json!([{"id":"clone_request","required":true,"schema":schema}]));
    let message = plan["message"].as_str().unwrap();
    assert!(message.contains("clone_request") && message.contains("git@github.com:example/repo.git"), "{message}");
    assert_eq!(plan["definition"]["nodes"]["work"]["parameterBindings"], json!({"source":"clone_request"}));
    let missing = chief.op("parameter-missing", json!({"type":"nativePrepareDelegation","args":map_args(json!({}))})).await;
    assert_eq!(missing["error"]["code"], "needs-input");
    assert!(missing["error"]["message"].as_str().unwrap().contains("clone_request"));
    let partial = chief.op("parameter-partial", json!({"type":"nativePrepareDelegation","args":map_args(json!({
        "clone_request":{"github_url":"git@github.com:example/repo.git"}}))})).await;
    assert_eq!(partial["error"]["code"], "needs-input");
    assert!(partial["error"]["message"].as_str().unwrap().contains("parent_directory"));
    let invalid = chief.op("parameter-invalid", json!({"type":"nativePrepareDelegation","args":map_args(json!({
        "clone_request":{"github_url":1,"parent_directory":true}}))})).await;
    assert_eq!(invalid["error"]["code"], "run-preflight-rejected");
    assert!(invalid["error"]["message"].as_str().unwrap().contains("必须是字符串"));
    let undeclared = chief.op("parameter-undeclared", json!({"type":"nativePrepareDelegation","args":map_args(json!({
        "clone_request":{"github_url":"git@github.com:example/repo.git","parent_directory":"/work/repos"},"other":1}))})).await;
    assert_eq!(undeclared["error"]["code"], "run-preflight-rejected");
    assert!(undeclared["error"]["message"].as_str().unwrap().contains("other"));
    let mut task_args = args();
    task_args["parameters"] = json!({"note":"not for tasks"});
    let refused = chief.op("task-parameters-refused", json!({"type":"nativePrepareDelegation","args":task_args.clone()})).await;
    assert_eq!(refused["error"]["code"], "delegation-parameters-unexpected");
    let refused = chief.op("task-parameter-launch", launch("chief:parameters", task_args)).await;
    assert_eq!(refused["error"]["code"], "delegation-parameters-unexpected");
    assert!(!f.config.scheduler.run_directory.exists());
    chief.close().await;
}

#[tokio::test]
async fn native_map_node_uses_the_declared_pi_durable_manager() {
    let chief = Chief::start().await;
    let f = &chief.fixture;
    let manager = Chief::task(f, "Child coordinator", "manager", "Coordinate the child Map.").await;
    let normal = Chief::task(f, "Plain worker", "normal", "Do the node work.").await;
    fs::create_dir_all(&f.config.scheduler.map_directory).unwrap();
    let root = json!({"title":"Root map","description":"","map_output_rule":{"files":[]},"nodes":{
        "child":{"title":"Child Map","bot_id":"child-map","input":"","zone":"work-zone","blocked_by":[],
            "manager_task_id":manager["id"]}
    }});
    fs::write(f.config.scheduler.map_directory.join("root.json"), root.to_string()).unwrap();
    fs::write(f.config.scheduler.map_directory.join("child.json"), json!({"title":"Child map","description":"",
        "map_output_rule":{"files":[]},"nodes":{}}).to_string()).unwrap();
    fs::write(f.config.scheduler.bot_directory.join("child-map.json"), json!({"id":"child-map","name":"Child Map Bot","when":"",
        "description":"","input_rule":"","output_rule":"","map_file":"child.json"}).to_string()).unwrap();
    let loaded = chief.op("manager-load", json!({"type":"nativeLoadMap","map":"root.json"})).await;
    assert!(loaded["ok"].as_bool().unwrap(), "{loaded}");
    let target = loaded["value"]["nodes"]["child"]["target"].clone();
    assert_eq!(target["managerTaskId"], manager["id"]);
    let resolve = |target: Value| json!({"type":"nativeResolveNode",
        "parent":{"callId":"call","nodeId":"child","attemptId":"attempt"},"map":"root.json","zoneId":"work-zone",
        "target":target,"request":"","dependencies":[],"parameters":{}});
    let resolved = chief.op("manager-resolve", resolve(target.clone())).await;
    assert!(resolved["ok"].as_bool().unwrap(), "{resolved}");
    let value = &resolved["value"];
    assert_eq!(value["kind"], "map");
    assert_eq!(value["map"], "child.json");
    assert_eq!(value["instructions"], "Coordinate the child Map.");
    assert_eq!(value["thinkingLevel"], "high");
    assert!(value["model"]["provider"].as_str().is_some_and(|text| !text.is_empty()));
    assert!(value["model"]["modelId"].as_str().is_some_and(|text| !text.is_empty()));
    assert_eq!(fs::canonicalize(value["cwd"].as_str().unwrap()).unwrap(),
        fs::canonicalize(f.root.path().join("work")).unwrap());
    let mut missing = target.clone();
    missing.as_object_mut().unwrap().remove("managerTaskId");
    let missing = chief.op("manager-missing", resolve(missing)).await;
    assert_eq!(missing["error"]["code"], "native-manager-required");
    let mut ordinary = target.clone();
    ordinary["managerTaskId"] = normal["id"].clone();
    let ordinary = chief.op("manager-ordinary", resolve(ordinary)).await;
    assert_eq!(ordinary["error"]["code"], "native-manager-incompatible");
    chief.close().await;
}

#[tokio::test]
async fn native_map_node_resolves_named_parameters() {
    let chief = Chief::start().await;
    let f = &chief.fixture;
    let manager = Chief::task(f, "Parameter coordinator", "manager", "Coordinate the child Map.").await;
    fs::create_dir_all(&f.config.scheduler.map_directory).unwrap();
    let root = json!({"title":"Root map","description":"","map_input_rule":{"files":[
        {"id":"source","required":true,"parameters":"json"}
    ]},"nodes":{
        "child":{"title":"Child Map","bot_id":"child-map","input":"","zone":"work-zone","blocked_by":[],
            "manager_task_id":manager["id"],"input_rule":[{"type":"run","id":"request","run_file_ref":"source"}]},
        "task":{"title":"Task","bot_id":"brief-bot","input":"","zone":"work-zone","blocked_by":[],
            "input_rule":[{"type":"run","id":"request","run_file_ref":"source"}]}
    }});
    let child = json!({"title":"Child map","description":"","map_input_rule":{"files":[
        {"id":"request","required":true,"parameters":"json","schema":{
            "type":"object","properties":{"topic":{"type":"string"}},"required":["topic"],"additionalProperties":false
        }},
        {"id":"brief","required":false}
    ]},"nodes":{}});
    fs::write(f.config.scheduler.map_directory.join("root.json"), root.to_string()).unwrap();
    fs::write(f.config.scheduler.map_directory.join("child.json"), child.to_string()).unwrap();
    fs::write(f.config.scheduler.bot_directory.join("child-map.json"), json!({"id":"child-map","name":"Child Map Bot","when":"",
        "description":"","input_rule":"","output_rule":"","map_file":"child.json"}).to_string()).unwrap();
    let loaded = chief.op("nested-parameters-load", json!({"type":"nativeLoadMap","map":"root.json"})).await;
    assert!(loaded["ok"].as_bool().unwrap(), "{loaded}");
    let resolve = |node: &str, parameters: Value| json!({"type":"nativeResolveNode",
        "parent":{"callId":"call","nodeId":node,"attemptId":"attempt"},"map":"root.json","zoneId":"work-zone",
        "target":loaded["value"]["nodes"][node]["target"],"request":"","dependencies":[],"parameters":parameters});
    let parameters = json!({"request":{"topic":"Review the brief"}});
    let resolved = chief.op("nested-parameters-valid", resolve("child", parameters.clone())).await;
    assert!(resolved["ok"].as_bool().unwrap(), "{resolved}");
    assert_eq!(resolved["value"]["kind"], "map");
    assert_eq!(resolved["value"]["parameters"], parameters);
    for (id, value, detail) in [
        ("nested-parameter-missing", json!({}), "requires parameter request"),
        ("nested-parameter-schema-missing", json!({"request":{}}), "topic: 缺少必填字段"),
        ("nested-parameter-invalid", json!({"request":{"topic":42}}), "topic: 必须是字符串"),
        ("nested-parameter-undeclared", json!({"request":{"topic":"Review the brief"},"extra":true}), "does not declare parameter extra"),
        ("nested-parameter-is-file", json!({"request":{"topic":"Review the brief"},"brief":true}), "input brief is a file"),
    ] {
        let refused = chief.op(id, resolve("child", value)).await;
        assert_eq!(refused["error"]["code"], "native-node-parameters-invalid", "{refused}");
        assert!(refused["error"]["message"].as_str().unwrap().contains(detail), "{refused}");
    }
    let refused = chief.op("task-node-parameters-unsupported", resolve("task", parameters)).await;
    assert_eq!(refused["error"]["code"], "native-node-parameters-unsupported", "{refused}");
    chief.close().await;
}

#[tokio::test]
async fn native_map_node_binds_child_root_files_from_run_rules() {
    let chief = Chief::start().await;
    let f = &chief.fixture;
    let manager = Chief::task(f, "File coordinator", "manager", "Coordinate the child Map.").await;
    fs::create_dir_all(&f.config.scheduler.map_directory).unwrap();
    fs::create_dir_all(f.root.path().join("work")).unwrap();
    let material = f.root.path().join("work/brief.txt");
    fs::write(&material, "the child Map brief").unwrap();
    let child = json!({"title":"Child map","description":"","map_input_rule":{"files":[{"id":"request","required":true}]},
        "map_output_rule":{"files":[]},"nodes":{
        "work":{"title":"Work","bot_id":"not-yet-created","input":"","zone":"work-zone","blocked_by":[],
            "input_rule":[{"type":"run","id":"request","run_file_ref":"request"}]}
    }});
    fs::write(f.config.scheduler.map_directory.join("child.json"), child.to_string()).unwrap();
    let root = json!({"title":"Root map","description":"","map_input_rule":{"files":[{"id":"brief","required":true}]},
        "map_output_rule":{"files":[]},"nodes":{
        "child":{"title":"Child Map","bot_id":"child-map","input":"","zone":"work-zone","blocked_by":[],
            "manager_task_id":manager["id"],"input_rule":[{"type":"run","id":"request","run_file_ref":"brief"}]}
    }});
    fs::write(f.config.scheduler.map_directory.join("root.json"), root.to_string()).unwrap();
    fs::write(f.config.scheduler.bot_directory.join("child-map.json"), json!({"id":"child-map","name":"Child Map Bot","when":"",
        "description":"","input_rule":"","output_rule":"","map_file":"child.json"}).to_string()).unwrap();
    let loaded = chief.op("file-load", json!({"type":"nativeLoadMap","map":"root.json"})).await;
    assert!(loaded["ok"].as_bool().unwrap(), "{loaded}");
    let target = loaded["value"]["nodes"]["child"]["target"].clone();
    let resolve = |target: Value, files: Value| json!({"type":"nativeResolveNode",
        "parent":{"callId":"call","nodeId":"child","attemptId":"attempt"},"map":"root.json","zoneId":"work-zone",
        "target":target,"request":"","dependencies":[],"parameters":{},"files":files});
    let brief = json!([{"id":"brief","path":material,"zoneId":"work-zone"}]);
    let resolved = chief.op("file-resolve", resolve(target.clone(), brief.clone())).await;
    assert!(resolved["ok"].as_bool().unwrap(), "{resolved}");
    let value = &resolved["value"];
    assert_eq!(value["kind"], "map");
    assert_eq!(value["map"], "child.json");
    assert_eq!(value["files"], json!([{"id":"request","path":material,"zoneId":"work-zone"}]));

    let missing_source = chief.op("file-missing-source", resolve(target.clone(), json!([]))).await;
    assert!(missing_source["error"]["message"].as_str().unwrap().contains("Missing Map input brief"), "{missing_source}");

    let mut unbound = target;
    unbound["inputRule"] = json!([]);
    let missing_child = chief.op("file-missing-child", resolve(unbound, brief)).await;
    assert!(missing_child["error"]["message"].as_str().unwrap().contains("requires file input request"), "{missing_child}");
    chief.close().await;
}
