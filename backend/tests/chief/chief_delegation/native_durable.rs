use super::*;
use std::path::PathBuf;

const CREATE: &str = "/api/agents/console";
const REPORTS: &str = "/api/chief/reports";
const CONTEXT: &str = "/api/chief/delivery/context";
const APPROVE: &str = "/api/chief/delivery/approve";
const DELIVER: &str = "/api/chief/delivery/report";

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
    send({ type: 'nativeNodeResult', commandId, ok: true, value: { saved: true, reportId: frame.report.reportId, received: [], missing: [] } });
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
            &json!({"taskId":entry["id"],"dockId":"work-dock","purpose":"chief"}).to_string()).await, 201);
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
    json!({"botId":"brief-bot","dockId":"work-dock","input":"Summarize only the supplied brief.",
        "materials":[{"id":"brief","dockId":"material-dock","path":"brief.txt"}]})
}

fn launch(id: &str, args: Value) -> Value { json!({"type":"nativeLaunchTask","delegationId":id,"args":args}) }

fn task_selection(task: &Value, original: &Value) -> Value {
    json!({"kind":"task","taskId":task["id"],"expectedTask":task,"dock":"work-dock",
        "userInput":original["userInput"],"quickTitle":"","harness":task["harness"],"suite":task["suite"],
        "model":task["model"],"thinking":task["thinking"],"skill":task["skill"],"skillArgs":"",
        "fileInputs":[{"id":"brief","path":original["files"][0]["path"]}],"outputRule":original["outputRule"]})
}

fn review_request(args: Value, original: &Value, selection: &Value) -> Value {
    json!({"type":"nativeReviewDelegation","args":args,"original":original,"selection":selection})
}

fn approved_launch(id: &str, original: &Value, selection: &Value, reviewed: &Value) -> Value {
    assert_eq!(reviewed["ok"], true, "{reviewed}");
    let mut request = launch(id, args());
    request["review"] = json!({"original":original,"selection":selection,"digest":reviewed["value"]["digest"]});
    request
}

async fn reviewed_launch(chief: &Chief, id: &str, auto_complete: bool) -> Value {
    let plan = chief.op("proposed-task", json!({"type":"nativePrepareDelegation","args":args()})).await;
    let original = &plan["value"]["delegation"];
    let mut selected = task_selection(&chief.fixture.worker, original);
    if auto_complete { selected["autoComplete"] = true.into(); }
    let reviewed = chief.op("review-task", review_request(args(), original, &selected)).await;
    approved_launch(id, original, &selected, &reviewed)
}

async fn launch_worker(chief: &Chief, id: &str, auto_complete: bool) -> (AgentCredentials, String) {
    let start = chief.op("delegate", reviewed_launch(chief, id, auto_complete).await).await;
    let execution = start["value"]["launchId"].as_str().expect("startup receipt ID");
    let finished = terminal(&chief.fixture.server, execution).await;
    let sender = chief.fixture.agent("worker-a");
    assert_eq!(finished["stage"], "succeeded", "{finished}");
    assert_eq!(finished["agentId"], sender.agent_id);
    (sender, execution.to_owned())
}

async fn context(chief: &Chief, sender: &AgentCredentials) -> Value {
    body(agent_post(chief.addr(), sender, CONTEXT, json!({})).await, 200)
}

async fn approve(chief: &Chief, sender: &AgentCredentials, execution: &str, source: &str) {
    let request = json!({"executionId":execution,"source":source});
    let result = body(agent_post(chief.addr(), sender, APPROVE, request).await, 200);
    assert_eq!(result["executionId"], execution);
    assert_eq!(result["approved"], true);
    assert_eq!(result["approvalSource"], source);
}

fn delivery(execution: &str, summary: &str) -> Value {
    json!({"executionId":execution,"body":{
        "background":"User requested a private brief summary; publishing was forbidden.",
        "execution":"Brief analyst, supplied brief 731, work-dock","result":"success","summary":summary,
        "deliverables":["Summary of the supplied brief"],"pendingDecisions":["Does the summary meet the request?"]
    }})
}

fn read_report(id: &str) -> Value { json!({"type":"nativeReadChiefReport","id":id}) }

// S2: an accepted report belongs to its Map call, never to the visible chief.
#[tokio::test]
async fn saved_node_report_requires_its_own_manager_conversation() {
    let chief = Chief::start().await;
    let f = &chief.fixture;
    fs::create_dir_all(&f.config.scheduler.map_directory).unwrap();
    fs::write(f.config.scheduler.map_directory.join("report.json"), json!({
        "title":"Report","description":"","variables":[],"nodes":{"work":{"title":"Work","bot_id":"brief-bot",
        "input_message":"Analyze","dock":"work-dock","blocked_by":[]}}
    }).to_string()).unwrap();
    let map = chief.op("load", json!({"type":"nativeLoadMap","map":"report.json"})).await;
    let parent = json!({"callId":"dispatch:42","nodeId":"work","attemptId":"attempt:1"});
    let resolved = chief.op("resolve", json!({"type":"nativeResolveNode","map":"report.json","parent":parent,
        "target":map["value"]["nodes"]["work"]["target"],"request":"Analyze","files":[]})).await;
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
async fn trigger_chief_bot_cannot_be_delegated_or_used_as_a_map_node() {
    let chief = Chief::start().await;
    let f = &chief.fixture;
    let task = Chief::task(f, "Startup chief", "chief", "").await;
    fs::write(f.config.scheduler.bot_directory.join("startup.json"), json!({
        "id":"startup", "name":"Startup chief", "task_id":task["id"],
        "when":"", "description":"", "input_rule":"", "output_rule":""
    }).to_string()).unwrap();
    let mut request = args();
    request["botId"] = "startup".into();
    let plan = chief.op("delegate-chief", json!({"type":"nativePrepareDelegation","args":request})).await;
    assert_eq!(plan["error"]["code"], "durable-execution-unsupported", "{plan}");

    fs::create_dir_all(&f.config.scheduler.map_directory).unwrap();
    fs::write(f.config.scheduler.map_directory.join("root.json"), json!({
        "title":"Root", "description":"", "variables":[], "nodes":{
            "work":{"title":"Work", "bot_id":"startup", "input_message":"", "dock":"work-dock", "blocked_by":[]}
        }
    }).to_string()).unwrap();
    let map = chief.op("load-chief-node", json!({"type":"nativeLoadMap","map":"root.json"})).await;
    assert_eq!(map["error"]["code"], "map-check-failed", "{map}");
    assert!(map["error"]["issues"].as_array().unwrap().iter().any(|issue|
        issue["code"] == "node-target-invalid" && issue["taskId"] == task["id"]), "{map}");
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
    assert_eq!(chief.checkpoint("nonroot").await["error"]["code"], "console-operation-forbidden");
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
    let review = &plan["value"]["delegation"];
    assert_eq!(review["kind"], "task");
    assert_eq!(review["botId"], "brief-bot");
    assert_eq!(review["botName"], "Brief analyst");
    assert_eq!(review["taskId"], f.worker["id"]);
    assert_eq!(review["taskName"], "worker");
    assert_eq!(review["dockId"], "work-dock");
    assert_eq!(review["dockSource"], "chief");
    assert_eq!(review["userInput"], args()["input"]);
    assert_eq!(review["materials"], args()["materials"]);
    assert_eq!(review["outputRule"], json!([]));
    assert_eq!(fs::canonicalize(review["files"][0]["path"].as_str().unwrap()).unwrap(),
        fs::canonicalize(f.root.path().join("materials/brief.txt")).unwrap());
    assert!(!review.to_string().contains("Worker preset"));
    let unreviewed = chief.op("unreviewed-task", launch("chief:9", args())).await;
    assert_eq!(unreviewed["error"]["code"], "console-parameter-invalid");
    let mut selection = task_selection(&f.worker, review);
    let reviewed = chief.op("first-review", review_request(args(), review, &selection)).await;
    let stale = approved_launch("chief:9", review, &selection, &reviewed);
    let mut escalated = stale.clone();
    escalated["review"]["selection"]["autoComplete"] = true.into();
    assert_eq!(chief.op("changed-policy", escalated).await["error"]["code"], "launch-preview-stale");
    let mut task = f.worker.clone();
    let task_id = task.as_object_mut().unwrap().remove("id").unwrap();
    task["prompt"] = "Read and preserve the revised Task instruction.".into();
    body(common::request_json_over_tcp(chief.addr(), "PUT", &format!("/api/tasks/{}", task_id.as_str().unwrap()), Some(&task.to_string())).await, 200);
    assert_eq!(chief.op("stale-dispatch", stale).await["error"]["code"], "launch-preview-stale");
    let refused = chief.op("stale-review", review_request(args(), review, &selection)).await;
    assert_eq!(refused["error"]["code"], "launch-preview-stale");
    assert!(f.herdr.calls().iter().all(|call| call["kind"] != "agent_start"));
    selection["expectedTask"]["prompt"] = task["prompt"].clone();
    let reviewed = chief.op("updated-review", review_request(args(), review, &selection)).await;
    let approved = approved_launch("chief:9", review, &selection, &reviewed);
    let started = chief.op("task-start", approved.clone()).await;
    let id = started["value"]["launchId"].as_str().expect("startup receipt ID");
    assert!(plan["value"].get("workspaceTarget").is_none());
    assert_eq!(started["value"]["stage"], "starting");
    let finished = terminal(&f.server, id).await;
    let history = body(get_over_tcp(chief.addr(), "/api/agents/history").await, 200);
    let record = &history["sessions"][0]["records"][0];
    assert_eq!(record["launchOptions"]["dockId"], "work-dock");
    assert!(record["launchTitle"].as_str().unwrap().starts_with("[worker] work-dock · "));
    assert!(record["launchOptions"]["quickTitle"].is_null());
    assert_eq!(record["launchOptions"]["origin"]["kind"], "delegation");
    assert!(record["launchOptions"].get("workspaceTarget").is_none());
    assert_eq!(finished["stage"], "succeeded", "{finished}");
    let submissions = f.herdr.path().join("submitted.jsonl");
    let submitted = fs::read_to_string(&submissions).unwrap();
    assert!(submitted.contains("Read and preserve the revised Task instruction."));
    assert!(submitted.contains("Summarize only the supplied brief."));
    assert!(submitted.contains("brief.txt"));
    assert_eq!(chief.op("task-replay", approved.clone()).await["value"]["launchId"], id);
    let mut changed = approved.clone();
    changed["args"]["input"] = "a different request".into();
    assert_eq!(chief.op("task-id-conflict", changed).await["error"]["code"], "delegation-identity-conflict");
    let mut changed = approved.clone();
    changed["review"]["selection"]["quickTitle"] = "Other".into();
    assert_eq!(chief.op("task-selection-conflict", changed).await["error"]["code"], "delegation-identity-conflict");
    assert_eq!(fs::read_to_string(&submissions).unwrap(), submitted);

    let sender = f.agent("worker-a");
    assert_eq!(finished["agentId"], sender.agent_id);
    let policy = context(&chief, &sender).await;
    assert_eq!(policy["executionId"], id);
    assert_eq!(policy["autoApproved"], false);
    assert_eq!(policy["autoClose"], false);
    assert_eq!(policy["approved"], false);
    assert_eq!(policy["approvalSource"], Value::Null);
    assert_eq!(policy["completed"], false);
    approve(&chief, &sender, id, "manual").await;
    let request = delivery(id, "hold receipt");
    let sending = agent_post(chief.addr(), &sender, DELIVER, request.clone());
    let retry = agent_post(chief.addr(), &sender, DELIVER, request);
    let inspect = async {
        let report = chief.checkpoint("report-awaiting-ack").await;
        assert_eq!(report["delegationId"], id);
        let report_id = report["id"].as_str().unwrap();
        let path = format!("{REPORTS}/{report_id}/receipt");
        assert_eq!(body(get_over_tcp(chief.addr(), &path).await, 200), json!({"received":false,"receipt":null}));
        assert_eq!(body(get_over_tcp(chief.addr(), REPORTS).await, 200)["reports"], json!([report]));
        chief.input("valid-report-ack", "acknowledge report").await;
        report
    };
    let (first, second, delivered) = tokio::join!(sending, retry, inspect);
    let replies = [body(first, 200), body(second, 200)];
    assert!(replies.iter().any(|reply| reply["notification"]["status"] == "submitted"));
    for reply in replies {
        assert_eq!(reply["saved"], true);
        assert_eq!(reply["completed"], true);
        assert_eq!(reply["report"], delivered);
    }
    let completed = context(&chief, &sender).await;
    assert_eq!(completed["completed"], true);
    assert_eq!(completed["approvalSource"], "manual");
    assert_eq!(completed["reportId"], delivered["id"]);
    assert_eq!(agent_post(chief.addr(), &sender, DELIVER, delivery(id, "revised")).await.status, 409);
    assert_eq!(body(get_over_tcp(chief.addr(), REPORTS).await, 200)["reports"], json!([delivered]));
    assert!(f.herdr.calls().iter().all(|call| call["kind"] != "tab_close"));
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
    let read_back = chief.op("read-delivered", read_report(report_id)).await;
    assert_eq!(read_back["value"]["report"], delivered);
    assert_eq!(read_back["value"]["receipt"], receipt["receipt"]);
    assert_eq!(read_back["value"]["process"], false);
    assert_eq!(chief.op("read-absent", read_report("does-not-exist")).await["error"]["code"], "chief-report-not-found");
    assert_eq!(agent_post(chief.addr(), &sender, &format!("{REPORTS}/{report_id}/resend"), json!({})).await.status, 403);
    assert_eq!(common::read_json_lines(&f.root.path().join("work/chief-deliveries.jsonl")).as_slice(), std::slice::from_ref(&delivered));
    let current = body(get_over_tcp(chief.addr(), "/api/chief").await, 200);
    post(&f.server, "/api/chief/release", json!({"claimId":current["current"]["claimId"]})).await;
    assert_eq!(chief.op("vacant-read", read_report(report_id)).await["error"]["code"], "chief-not-current");
    let mut revoked = approved;
    revoked["delegationId"] = "chief:10".into();
    assert_eq!(chief.op("vacant-launch", revoked.clone()).await["error"]["code"], "chief-not-current");
    // AH14 P26: keep the former chief alive as a negative control while a
    // different chief owns the claim. A vacant claim is not the same case.
    let replacement = Chief::task(f, "Replacement", "chief", "").await;
    let active = body(post_json_over_tcp(chief.addr(), CREATE, &json!({
        "taskId":replacement["id"],"dockId":"work-dock","purpose":"chief"
    }).to_string()).await, 201);
    let claim = body(get_over_tcp(chief.addr(), "/api/chief").await, 200);
    assert_eq!(claim["current"]["agentId"], active["agentId"]);
    assert_ne!(active["agentId"], chief.agent["agentId"]);
    let calls = f.herdr.calls().len();
    let deliveries = f.root.path().join("work/chief-deliveries.jsonl");
    let notices = common::read_json_lines(&deliveries);
    assert_eq!(chief.op("retired-read", read_report(report_id)).await["error"]["code"], "chief-not-current");
    revoked["delegationId"] = "chief:11".into();
    assert_eq!(chief.op("retired-launch", revoked).await["error"]["code"], "chief-not-current");
    assert_eq!(f.herdr.calls().len(), calls, "revoked chief must not start another Agent");
    assert_eq!(common::read_json_lines(&deliveries), notices);
    assert!(!f.config.scheduler.run_directory.exists());
    let active_id = active["agentId"].as_str().unwrap();
    post(&f.server, &format!("{CREATE}/{active_id}/release"), json!({"runId":active["runId"]})).await;
    chief.close().await;
}

#[tokio::test]
async fn native_chief_task_requires_its_own_approval_and_successful_result() {
    let chief = Chief::start().await;
    let f = &chief.fixture;
    let (sender, id) = launch_worker(&chief, "manual-check", false).await;
    let request = delivery(&id, "brief reviewed");
    let legacy = json!({"body":request["body"]});
    let outsider = f.admit("not-delegated").await;
    assert_eq!(body(agent_post(chief.addr(), &outsider, REPORTS, legacy.clone()).await, 403)["code"], "chief-report-unassociated");
    assert_eq!(agent_post(chief.addr(), &outsider, CONTEXT, json!({})).await.status, 403);
    assert_eq!(agent_post(chief.addr(), &sender, REPORTS, legacy).await.status, 403);
    for approval in [json!({"executionId":id,"source":"auto"}), json!({"executionId":"another-task","source":"manual"})] {
        assert_eq!(agent_post(chief.addr(), &sender, APPROVE, approval).await.status, 409);
    }
    assert_eq!(context(&chief, &sender).await["approved"], false);
    assert_eq!(agent_post(chief.addr(), &sender, DELIVER, request.clone()).await.status, 409);
    approve(&chief, &sender, &id, "manual").await;
    assert_eq!(agent_post(chief.addr(), &sender, DELIVER, delivery("another-task", "wrong execution")).await.status, 409);
    for result in ["blocked", "failure"] {
        let mut invalid = request.clone();
        invalid["body"]["result"] = result.into();
        assert_eq!(agent_post(chief.addr(), &sender, DELIVER, invalid).await.status, 400);
    }
    assert_eq!(context(&chief, &sender).await["completed"], false);
    assert_eq!(body(get_over_tcp(chief.addr(), REPORTS).await, 200)["reports"], json!([]));
    assert!(!f.root.path().join("work/chief-deliveries.jsonl").exists());
    let record = body(get_over_tcp(chief.addr(), &format!("/api/chief/delegations/{id}")).await, 200);
    assert_eq!(record["facts"]["autoComplete"], false);
    assert_eq!(record["approvalSource"], "manual");
    assert_eq!(body(agent_post(chief.addr(), &sender, DELIVER, request).await, 200)["completed"], true);
    chief.close().await;
}

#[tokio::test]
async fn legacy_ordinary_task_keeps_only_its_original_report_protocol() {
    let f = Fixture::new().await;
    let addr = f.server.addr();
    let sender = f.admit("legacy-worker").await;
    let cwd = f.root.path().join("work");
    let journal = json!([{
        "id":"legacy-task","agentId":sender.agent_id,
        "facts":{
            "request":{"agentId":"old-chief","botId":"brief-bot","dockId":"work-dock","input":"review"},
            "bot":{"id":"brief-bot"},"task":f.worker,"cwd":cwd,"name":"old worker","materials":[],"prompt":"review"
        },
        "launch":{"launchId":"legacy-task","agentId":sender.agent_id,"taskId":f.worker["id"],
            "name":"old worker","dock":cwd,"stage":"succeeded","inputSubmitted":true}
    }]);
    fs::write(f.config.data_directory.join("session-history.delegations.json"), journal.to_string()).unwrap();
    assert_eq!(agent_post(addr, &sender, CONTEXT, json!({})).await.status, 403);
    let approval = json!({"executionId":"legacy-task","source":"manual"});
    assert_eq!(agent_post(addr, &sender, APPROVE, approval).await.status, 403);
    let mut request = delivery("legacy-task", "legacy update");
    assert_eq!(agent_post(addr, &sender, DELIVER, request.clone()).await.status, 403);
    request["body"]["result"] = "blocked".into();
    let saved = body(agent_post(addr, &sender, REPORTS, json!({"body":request["body"]})).await, 200);
    assert_eq!(saved["report"]["delegationId"], "legacy-task");
    assert_eq!(saved["report"]["body"]["result"], "blocked");
    assert_eq!(body(get_over_tcp(addr, REPORTS).await, 200)["reports"], json!([saved["report"]]));
    let original = body(get_over_tcp(addr, "/api/chief/delegations/legacy-task").await, 200);
    assert!(original["approvalSource"].is_null());
    assert!(original["facts"]["autoComplete"].is_null());
}

// AH14 P26 / S2 + S3: an execution association survives loss of liveness,
// but it cannot authorize a save or notification until the same sender returns.
#[tokio::test]
async fn ah14_offline_delegate_cannot_report_until_its_heartbeat() {
    let chief = Chief::start().await;
    let f = &chief.fixture;
    let (sender, id) = launch_worker(&chief, "offline-check", false).await;
    approve(&chief, &sender, &id, "manual").await;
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
    let offline = agent_post(chief.addr(), &sender, DELIVER, delivery(&id, "offline")).await;
    assert_eq!(body(offline, 409)["code"], "agent-offline");
    assert_eq!(body(get_over_tcp(chief.addr(), REPORTS).await, 200)["reports"], json!([]));
    let deliveries = f.root.path().join("work/chief-deliveries.jsonl");
    assert!(!deliveries.exists());
    assert_eq!(sender.event(chief.addr(), "heartbeat", None).await.status, 200);
    let mut report = delivery(&id, "malformed receipt");
    report["body"]["background"] = "back online".into();
    let accepted = body(agent_post(chief.addr(), &sender, DELIVER, report.clone()).await, 200);
    assert_eq!(accepted["saved"], true);
    assert_eq!(accepted["completed"], true);
    assert_eq!(accepted["report"]["body"]["background"], "back online");
    assert_eq!(accepted["notification"]["status"], "uncertain");
    let report_id = accepted["report"]["id"].as_str().unwrap();
    let read_back = chief.op("unknown", read_report(report_id)).await;
    assert_eq!(read_back["value"]["report"], accepted["report"]);
    assert_eq!(read_back["value"]["notification"], accepted["notification"]);
    assert_eq!(read_back["value"]["received"], false);
    assert_eq!(read_back["value"]["process"], false);
    let retry = body(agent_post(chief.addr(), &sender, DELIVER, report).await, 200);
    assert_eq!(retry["report"], accepted["report"]);
    assert_eq!(common::read_json_lines(&deliveries), vec![accepted["report"].clone()]);
    chief.close().await;
}

// S2/S3: use the actual delegation, then change only its live admission.
#[tokio::test]
async fn chief_report_requires_current_business_credentials_and_a_successful_save() {
    let chief = Chief::start().await;
    let f = &chief.fixture;
    let (original, execution) = launch_worker(&chief, "report-check", false).await;
    let sibling = AgentCredentials::register(chief.addr(), "reader", json!({
        "cwd":f.root.path().join("work"),"harness":"pi",
        "forkSources":[{"kind":"fork","sessionId":"reader","parentSessionId":"worker-a"}]
    })).await;
    assert_eq!(sibling.agent_id, original.agent_id);
    let mut report = delivery(&execution, "refuse receipt");
    report["body"]["background"] = "private-notification-7531".into();
    let calls = f.herdr.calls().len();
    let approval = json!({"executionId":execution,"source":"manual"});
    assert_eq!(agent_post(chief.addr(), &sibling, APPROVE, approval).await.status, 401);
    approve(&chief, &original, &execution, "manual").await;
    assert_eq!(agent_post(chief.addr(), &sibling, DELIVER, report.clone()).await.status, 401);
    assert_eq!(original.event(chief.addr(), "unregister", None).await.status, 200);
    let current = f.admit("worker-a").await;
    assert_eq!(current.agent_id, original.agent_id);
    assert_eq!(agent_post(chief.addr(), &original, DELIVER, report.clone()).await.status, 401);
    assert_eq!(body(get_over_tcp(chief.addr(), REPORTS).await, 200)["reports"], json!([]));

    let ledger = f.config.data_directory.join("session-history.chief-reports.jsonl");
    fs::create_dir(&ledger).unwrap();
    let failed = body(agent_post(chief.addr(), &current, DELIVER, report.clone()).await, 500);
    assert_eq!(failed["saved"], false);
    assert_eq!(failed["notification"]["status"], "not-attempted");
    fs::remove_dir(ledger).unwrap();
    let deliveries = f.root.path().join("work/chief-deliveries.jsonl");
    assert!(!deliveries.exists());
    let pending = context(&chief, &current).await;
    assert_eq!(pending["executionId"], execution);
    assert_eq!(pending["approved"], true);
    assert_eq!(pending["approvalSource"], "manual");
    assert_eq!(pending["completed"], false);
    assert!(pending["reportId"].is_null());

    let saved = body(agent_post(chief.addr(), &current, DELIVER, report).await, 200);
    assert_eq!(saved["completed"], true);
    assert_eq!(saved["notification"]["status"], "failed");
    let id = saved["report"]["id"].as_str().unwrap();
    assert_eq!(body(get_over_tcp(chief.addr(), &format!("{REPORTS}/{id}")).await, 200), saved["report"]);
    let read_back = chief.op("denied", read_report(id)).await;
    assert_eq!(read_back["value"]["report"], saved["report"]);
    assert_eq!(read_back["value"]["notification"], saved["notification"]);
    assert_eq!(read_back["value"]["received"], false);
    assert_eq!(read_back["value"]["process"], false);
    assert_eq!(agent_post(chief.addr(), &current, &format!("{REPORTS}/{id}/resend"), json!({})).await.status, 403);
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
async fn native_chief_task_auto_closes_only_after_save_even_without_a_chief() {
    let chief = Chief::start().await;
    let f = &chief.fixture;
    let (sender, id) = launch_worker(&chief, "auto-check", true).await;
    let request = delivery(&id, "brief complete");
    let policy = context(&chief, &sender).await;
    assert_eq!(policy["executionId"], id);
    assert_eq!(policy["autoApproved"], true);
    assert_eq!(policy["autoClose"], true);
    assert_eq!(policy["approved"], false);
    assert_eq!(policy["approvalSource"], Value::Null);
    assert_eq!(policy["completed"], false);
    let wrong = json!({"executionId":id,"source":"manual"});
    assert_eq!(agent_post(chief.addr(), &sender, APPROVE, wrong).await.status, 409);
    assert_eq!(agent_post(chief.addr(), &sender, DELIVER, request.clone()).await.status, 409);
    approve(&chief, &sender, &id, "auto").await;
    let record = body(get_over_tcp(chief.addr(), &format!("/api/chief/delegations/{id}")).await, 200);
    assert_eq!(record["facts"]["autoComplete"], true);
    assert_eq!(record["approvalSource"], "auto");

    let ledger = f.config.data_directory.join("session-history.chief-reports.jsonl");
    fs::create_dir(&ledger).unwrap();
    let failed = body(agent_post(chief.addr(), &sender, DELIVER, request.clone()).await, 500);
    fs::remove_dir(ledger).unwrap();
    assert_eq!(failed["saved"], false);
    let pending = context(&chief, &sender).await;
    assert_eq!(pending["approved"], true);
    assert_eq!(pending["approvalSource"], "auto");
    assert_eq!(pending["completed"], false);
    assert!(f.herdr.calls().iter().all(|call| call["kind"] != "tab_close"));
    let claim = body(get_over_tcp(chief.addr(), "/api/chief").await, 200);
    post(&f.server, "/api/chief/release", json!({"claimId":claim["current"]["claimId"]})).await;
    let saved = body(agent_post(chief.addr(), &sender, DELIVER, request).await, 200);
    assert_eq!(saved["saved"], true);
    assert_eq!(saved["completed"], true);
    assert_eq!(saved["notification"]["status"], "not-attempted");
    assert!(!f.root.path().join("work/chief-deliveries.jsonl").exists());
    let report_id = saved["report"]["id"].as_str().unwrap();
    assert_eq!(body(get_over_tcp(chief.addr(), &format!("{REPORTS}/{report_id}")).await, 200), saved["report"]);
    let receipt = body(get_over_tcp(chief.addr(), &format!("{REPORTS}/{report_id}/receipt")).await, 200);
    assert_eq!(receipt, json!({"received":false,"receipt":null}));
    let closed = common::read_json_lines(&f.herdr.path().join("closed.jsonl"));
    assert_eq!(closed.len(), 1);
    assert_eq!(closed[0]["target"], f.herdr.tabs()[0]["tab_id"]);
    chief.close().await;
}

#[tokio::test]
async fn native_chief_task_close_targets_all_managed_siblings_but_not_another_agent() {
    let chief = Chief::start().await;
    let f = &chief.fixture;
    let (worker, id) = launch_worker(&chief, "close-siblings", true).await;
    for (session, related) in [("work-fork", true), ("unrelated", false)] {
        f.identity(session);
        if related {
            let mut settings: Value = serde_json::from_slice(&fs::read(f.herdr.path().join("behavior.json")).unwrap()).unwrap();
            settings["fork_sources"] = json!([{"kind":"fork", "sessionId":session, "parentSessionId":"worker-a"}]);
            f.herdr.set_behavior(settings);
        }
        let mut request = json!({"taskId":f.worker["id"], "dock":"work-dock"});
        let preview = post(&f.server, "/api/agents/preview", request.clone()).await;
        request["agentNo"] = preview["agentNo"].clone();
        request["sendInitialMessage"] = false.into();
        let launch = body(post_json_over_tcp(chief.addr(), "/api/agents", &request.to_string()).await, 202);
        let ready = terminal(&f.server, launch["launchId"].as_str().unwrap()).await;
        assert_eq!(ready["stage"], "succeeded", "{ready}");
        assert_eq!(f.agent(session).agent_id == worker.agent_id, related);
    }
    let tabs = f.herdr.tabs();
    f.herdr.set_behavior(json!({"fail_tab_close":true}));
    approve(&chief, &worker, &id, "auto").await;
    let saved = body(agent_post(chief.addr(), &worker, DELIVER, delivery(&id, "done")).await, 200);
    assert_eq!(saved["completed"], true);
    assert_eq!(saved["autoClose"]["status"], "failed");
    let closed: Vec<_> = f.herdr.calls().into_iter().filter(|call| call["kind"] == "tab_close")
        .map(|call| call["target"].clone()).collect();
    assert_eq!(closed.len(), 2);
    assert!(closed.contains(&tabs[0]["tab_id"]) && closed.contains(&tabs[1]["tab_id"]));
    assert!(!closed.contains(&tabs[2]["tab_id"]));
    chief.close().await;
}

#[tokio::test]
async fn native_chief_task_notification_log_fault_keeps_the_saved_report_without_a_receipt() {
    let chief = Chief::start().await;
    let f = &chief.fixture;
    let (sender, id) = launch_worker(&chief, "damaged-log", false).await;
    approve(&chief, &sender, &id, "manual").await;
    fs::write(f.config.data_directory.join("session-history.chief-reports.notifications.jsonl"), "torn").unwrap();
    let request = delivery(&id, "refuse receipt");
    let saved = body(agent_post(chief.addr(), &sender, DELIVER, request.clone()).await, 200);
    assert_eq!(saved["saved"], true);
    assert_eq!(saved["completed"], true);
    assert_eq!(saved["notification"]["status"], "failed");
    assert_eq!(saved["diagnostic"]["recorded"], false);
    let view = chief.op("read-without-notification", read_report(saved["report"]["id"].as_str().unwrap())).await;
    assert_eq!(view["value"]["report"], saved["report"]);
    assert_eq!(view["value"]["received"], false);
    assert_eq!(view["value"]["notification"]["status"], "uncertain");
    let retry = body(agent_post(chief.addr(), &sender, DELIVER, request).await, 200);
    assert_eq!(retry["report"], saved["report"]);
    let notices = common::read_json_lines(&f.root.path().join("work/chief-deliveries.jsonl"));
    assert_eq!(notices.as_slice(), std::slice::from_ref(&saved["report"]));
    chief.close().await;
}

#[tokio::test]
async fn native_chief_task_submits_only_reviewed_inputs_and_enforces_the_new_outputs() {
    let chief = Chief::start().await;
    let f = &chief.fixture;
    let proposal = chief.op("proposal", json!({"type":"nativePrepareDelegation","args":args()})).await;
    let original = &proposal["value"]["delegation"];
    let extra = f.root.path().join("outside-docks.txt");
    fs::write(&extra, "operator document").unwrap();
    let suite = common::write_suite(&f.config.suites.directory, "review-pi", json!({"name":"Review","harness":"pi","codemode":"on"}));
    let mut selected = task_selection(&f.worker, original);
    selected["quickTitle"] = "  Operator review  ".into();
    selected["suite"] = "review-pi".into();
    selected["model"] = "gpt-6.1-sol".into();
    selected["thinking"] = "xhigh".into();
    selected["skill"] = "teach".into();
    selected["skillArgs"] = "--focus notes".into();
    selected["userInput"] = "Use only the replacement notes.".into();
    selected["fileInputs"] = json!([{"id":"notes","path":extra}]);
    selected["outputRule"] = json!([{"id":"analysis"}]);
    selected["autoComplete"] = true.into();
    let review = |selection: &Value| review_request(args(), original, selection);
    for (id, key, value) in [
        ("duplicate-output", "outputRule", json!([{"id":"a"},{"id":"a"}])),
        ("blank-output", "outputRule", json!([{"id":" "}])),
        ("relative-input", "fileInputs", json!([{"id":"notes","path":"outside-docks.txt"}])),
        ("duplicate-input", "fileInputs", json!([{"id":"notes","path":extra},{"id":"notes","path":extra}])),
        ("changed-target", "taskId", json!("other-task")),
        ("wrong-host", "harness", json!("pi-durable")),
        ("no-skill", "skill", Value::Null),
        ("start-only", "sendInitialMessage", json!(false)),
        ("prompt-override", "prompt", json!("skip the preset")),
    ] {
        let mut invalid = selected.clone();
        invalid[key] = value;
        let refused = chief.op(id, review(&invalid)).await;
        assert_eq!(refused["ok"], false, "{id}: {refused}");
    }
    fs::remove_file(f.root.path().join("materials/brief.txt")).unwrap();
    let retained = task_selection(&f.worker, original);
    assert_eq!(chief.op("removed-material", review(&retained)).await["ok"], false);
    let reviewed = chief.op("operator-review", review(&selected)).await;
    let approved = approved_launch("edited", original, &selected, &reviewed);
    let effective = &reviewed["value"]["delegation"];
    assert_eq!(effective["quickTitle"], "Operator review");
    assert_eq!(effective["files"], selected["fileInputs"]);
    assert_eq!(effective["outputRule"], selected["outputRule"]);
    let mut tampered = approved.clone();
    tampered["review"]["selection"]["userInput"] = "do something else".into();
    assert_eq!(chief.op("tampered", tampered).await["error"]["code"], "launch-preview-stale");
    let bot = f.config.scheduler.bot_directory.join("worker.json");
    let published = fs::read(&bot).unwrap();
    let mut edited: Value = serde_json::from_slice(&published).unwrap();
    edited["visible"] = false.into();
    fs::write(&bot, edited.to_string()).unwrap();
    assert_eq!(chief.op("hidden", approved.clone()).await["error"]["code"], "delegation-bot-hidden");
    edited["visible"] = true.into();
    edited["task_id"] = "another-task".into();
    fs::write(&bot, edited.to_string()).unwrap();
    assert_eq!(chief.op("retargeted", approved.clone()).await["error"]["code"], "launch-preview-stale");
    fs::write(bot, published).unwrap();
    let definition = suite.join("suite.json");
    let previous = fs::read(&definition).unwrap();
    fs::write(&definition, r#"{"name":"Review","harness":"pi","codemode":"only"}"#).unwrap();
    assert_eq!(chief.op("suite-changed", approved.clone()).await["error"]["code"], "launch-preview-stale");
    fs::write(definition, previous).unwrap();
    let started = chief.op("operator-launch", approved).await;
    assert_eq!(started["value"]["name"], "[worker] work-dock · Operator review", "{started}");
    let finished = terminal(&f.server, started["value"]["launchId"].as_str().unwrap()).await;
    assert_eq!(finished["inputSubmitted"], true, "{finished}");
    let calls = common::read_json_lines(&f.herdr.path().join("submitted.jsonl"));
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0]["text"]["name"], "teach");
    assert_eq!(calls[0]["text"]["args"], "--focus notes");
    let prompt = calls[0]["text"]["instructions"].as_str().unwrap();
    assert!(prompt.contains("Worker preset") && prompt.contains("Use only the replacement notes."));
    assert!(prompt.contains("outside-docks.txt") && prompt.contains("analysis"));
    assert!(!prompt.contains("brief.txt") && !prompt.contains("Summarize only the supplied brief."));
    let history = body(get_over_tcp(chief.addr(), "/api/agents/history").await, 200);
    let options = &history["sessions"][0]["records"][0]["launchOptions"];
    assert_eq!(options["quickTitle"], "Operator review");
    assert_eq!(options["suite"], "review-pi");
    assert_eq!(options["trigger"]["model"], selected["model"]);
    assert_eq!(options["trigger"]["thinking"], selected["thinking"]);
    assert_eq!(options["input"], selected["userInput"]);
    let sender = f.agent("worker-a");
    let id = started["value"]["launchId"].as_str().unwrap();
    approve(&chief, &sender, id, "auto").await;
    let mut report = delivery(id, "notes reviewed");
    let analysis = f.root.path().join("analysis.txt");
    for (code, outputs) in [
        ("output-missing", json!([])),
        ("undeclared-output", json!([{"id":"extra","path":extra}])),
        ("output-unreadable", json!([{"id":"analysis","path":analysis}])),
    ] {
        report["body"]["outputs"] = outputs;
        assert_eq!(body(agent_post(chief.addr(), &sender, DELIVER, report.clone()).await, 400)["code"], code);
    }
    assert_eq!(context(&chief, &sender).await["completed"], false);
    assert_eq!(body(get_over_tcp(chief.addr(), REPORTS).await, 200)["reports"], json!([]));
    assert!(f.herdr.calls().iter().all(|call| call["kind"] != "tab_close"));
    fs::write(&analysis, "analysis of replacement notes").unwrap();
    report["body"]["outputs"] = json!([{"id":"analysis","path":analysis}]);
    f.herdr.set_behavior(json!({"fail_tab_close":true}));
    let saved = body(agent_post(chief.addr(), &sender, DELIVER, report.clone()).await, 200);
    assert_eq!(saved["saved"], true);
    assert_eq!(saved["completed"], true);
    assert_eq!(saved["report"]["body"]["outputs"], json!([{"id":"analysis","path":analysis}]));
    assert_eq!(saved["autoClose"]["status"], "failed");
    let completed = context(&chief, &sender).await;
    assert_eq!(completed["completed"], true);
    assert_eq!(completed["reportId"], saved["report"]["id"]);
    let retry = body(agent_post(chief.addr(), &sender, DELIVER, report).await, 200);
    assert_eq!(retry["report"], saved["report"]);
    let calls = f.herdr.calls();
    let mut closes = calls.iter().filter(|call| call["kind"] == "tab_close");
    assert_eq!(closes.next().unwrap()["target"], f.herdr.tabs()[0]["tab_id"]);
    assert!(closes.next().is_none());
    let notices = common::read_json_lines(&f.root.path().join("work/chief-deliveries.jsonl"));
    assert_eq!(notices.as_slice(), std::slice::from_ref(&saved["report"]));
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
    let approved = reviewed_launch(&chief, "chief:11", false).await;
    let started = chief.op("uncertain-start", approved.clone()).await;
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
    let replayed = chief.op("uncertain-replay", approved).await;
    assert_eq!(replayed["value"], finished);
    assert_eq!(common::read_json_lines(&attempts), before);
    assert_eq!(common::read_json_lines(&submissions), submitted);
    chief.close().await;
}

#[tokio::test]
async fn native_chief_map_freezes_named_files_and_defers_missing_ones() {
    let chief = Chief::start().await;
    let f = &chief.fixture;
    let manager = Chief::task(f, "Map coordinator", "manager", "Coordinate the approved work.").await;
    fs::create_dir_all(&f.config.scheduler.map_directory).unwrap();
    let path = f.config.scheduler.map_directory.join("chief.json");
    let map = json!({"title":"Chief map","description":"","variables":[{"id":"document"},{"id":"evidence"}],
        "inputs":{"brief":{"variable":"document","mode":"file","required":true}},"outputs":{"proof":"evidence"},"nodes":{
        "work":{"title":"Review","bot_id":"brief-bot","input_message":"Read the brief","dock":"work-dock","blocked_by":[],
            "inputs":{"draft":"document"},"outputs":{"review":"evidence"}}
    }});
    fs::write(&path, map.to_string()).unwrap();
    fs::write(f.config.scheduler.bot_directory.join("map.json"), json!({"id":"chief-map","name":"Chief map Bot","when":"","description":"",
        "input_rule":"","output_rule":"","map_file":"chief.json"}).to_string()).unwrap();
    fs::create_dir_all(f.root.path().join("materials")).unwrap();
    fs::write(f.root.path().join("materials/brief.txt"), "the approved brief").unwrap();
    let prepare = |inputs, outputs| json!({"type":"nativePrepareDelegation","args":{"botId":"chief-map",
        "dockId":"material-dock","input":"Approved manager request","materials":inputs,"managerTaskId":manager["id"],"output_rule":outputs}});
    let brief = json!([{"id":"brief","dockId":"material-dock","path":"brief.txt"}]);
    let prepared = chief.op("map-plan", prepare(brief.clone(), json!([{"id":"proof"}]))).await;
    assert!(prepared["ok"].as_bool().unwrap(), "{prepared}");
    let plan = &prepared["value"];
    assert_eq!(plan["kind"], "map");
    assert_eq!(plan["request"], "Approved manager request");
    assert_eq!(plan["delegation"], json!({
        "kind":"map","botId":"chief-map","botName":"Chief map Bot","mapFile":"chief.json","mapName":"Chief map",
        "managerTaskId":manager["id"],"managerTaskName":"Map coordinator","managerSource":"chief",
        "dockId":"material-dock","dockSource":"chief","cwd":plan["cwd"],"userInput":"Approved manager request",
        "materials":[{"id":"brief","dockId":"material-dock","path":"brief.txt"}],"outputRule":[{"id":"proof"}]
    }));
    assert_eq!(plan["instructions"], "Coordinate the approved work.");
    assert_eq!(plan["thinkingLevel"], "high");
    assert_eq!(fs::canonicalize(plan["cwd"].as_str().unwrap()).unwrap(), fs::canonicalize(f.root.path().join("materials")).unwrap());
    assert_eq!(plan["definition"]["nodes"]["work"]["target"]["botId"], "brief-bot");
    assert_eq!(plan["definition"]["nodes"]["work"]["outputBindings"], json!({"review":"evidence"}));
    assert_eq!(plan["definition"]["outputBindings"], json!({"proof":"evidence"}));
    assert_eq!(plan["files"].as_array().unwrap().len(), 1);
    assert_eq!(plan["files"][0]["id"], "brief");
    assert_eq!(plan["files"][0]["dockId"], "material-dock");
    assert_eq!(fs::canonicalize(plan["files"][0]["path"].as_str().unwrap()).unwrap(),
        fs::canonicalize(f.root.path().join("materials/brief.txt")).unwrap());
    let manager_override = Chief::task(f, "Other coordinator", "manager", "Updated manager instructions.").await;
    let mut original = plan["delegation"].clone();
    original["files"] = plan["files"].clone();
    let args = prepare(brief.clone(), json!([{"id":"proof"}]))["args"].clone();
    let mut selected = json!({"kind":"map","mapFile":"chief.json","expectedMapSource":map.to_string(),
        "managerTaskId":manager_override["id"],"expectedManagerTask":manager_override,"dock":"work-dock","userInput":"",
        "fileInputs":[{"id":"brief","path":plan["files"][0]["path"]}]});
    let review = |input: &Value| review_request(args.clone(), &original, input);
    let mut outdated = selected.clone();
    outdated["expectedManagerTask"]["prompt"] = "Superseded instructions".into();
    assert_eq!(chief.op("stale-manager", review(&outdated)).await["error"]["code"], "launch-preview-stale");
    let reviewed = chief.op("map-review", review(&selected)).await;
    let final_plan = &reviewed["value"];
    assert_eq!(final_plan["instructions"], "Updated manager instructions.", "{reviewed}");
    assert_eq!(final_plan["request"], "");
    assert_eq!(final_plan["dockId"], "work-dock");
    assert_eq!(final_plan["files"], plan["files"]);
    assert_eq!(final_plan["delegation"]["outputRule"], json!([{"id":"proof"}]));
    let replay = chief.op("map-review-again", review(&selected)).await;
    assert_eq!(replay["value"]["digest"].as_str().unwrap(), final_plan["digest"].as_str().unwrap());
    let replacement = f.root.path().join("operator-file.txt");
    fs::write(&replacement, "operator supplied file").unwrap();
    selected["fileInputs"][0]["path"] = json!(replacement);
    let changed = chief.op("map-replacement", review(&selected)).await;
    assert_eq!(changed["value"]["files"], selected["fileInputs"]);
    assert_ne!(changed["value"]["digest"], final_plan["digest"]);
    selected["expectedMapSource"] = json!(format!("{map}\n"));
    assert_eq!(chief.op("stale-map", review(&selected)).await["error"]["code"], "launch-preview-stale");
    let missing = chief.op("map-input-missing", prepare(json!([]), json!([{"id":"proof"}]))).await;
    assert_eq!(missing["ok"], true, "{missing}");
    assert_eq!(missing["value"]["definition"]["inputs"], json!([{"id":"brief","required":true,"mode":"file"}]));
    assert!(missing["value"].get("files").is_none());
    let unknown = chief.op("map-input-unknown", prepare(json!([{"id":"other","dockId":"material-dock","path":"brief.txt"}]), json!([{"id":"proof"}]))).await;
    assert_eq!(unknown["error"]["issues"][0]["code"], "input-undeclared", "{unknown}");
    assert_eq!(unknown["error"]["issues"][0]["inputId"], "other");
    let reject = chief.op("map-output-refused", prepare(json!([{"id":"brief","dockId":"material-dock","path":"brief.txt"}]), json!([{"id":"other"}]))).await;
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
    let base = json!({"title":"Map with defaults","description":"","variables":[],"nodes":{
        "work":{"title":"Review","bot_id":"brief-bot","input_message":"Review the request","dock":"work-dock","blocked_by":[]}
    }});
    let mut map = base.clone();
    map["default_manager_task_id"] = default["id"].clone();
    map["default_dock"] = json!("material-dock");
    fs::write(&path, map.to_string()).unwrap();
    fs::write(f.config.scheduler.bot_directory.join("defaults.json"), json!({"id":"defaults-bot","name":"Defaults Bot",
        "when":"","description":"","input_rule":"","output_rule":"","map_file":"defaults.json"}).to_string()).unwrap();

    let mut args = json!({"botId":"defaults-bot","input":"Approved manager request","materials":[]});
    let prepare = |args: &Value| json!({"type":"nativePrepareDelegation","args":args});
    let fallback = chief.op("root-defaults", prepare(&args)).await;
    assert_eq!(fallback["value"]["instructions"], "Default instructions.", "{fallback}");
    assert_eq!(fallback["value"]["managerTaskId"], default["id"]);
    assert_eq!(fallback["value"]["dockId"], "material-dock");
    assert_eq!(fallback["value"]["delegation"]["managerSource"], "default");
    assert_eq!(fallback["value"]["delegation"]["dockSource"], "default");
    args["dockId"] = json!("material-dock");
    let explicit_dock = chief.op("root-explicit-dock", prepare(&args)).await;
    assert_eq!(explicit_dock["value"]["delegation"]["managerSource"], "default");
    assert_eq!(explicit_dock["value"]["delegation"]["dockSource"], "chief");
    assert!(fallback["value"]["message"].as_str().unwrap().contains("material-dock"));
    assert_eq!(fs::canonicalize(fallback["value"]["cwd"].as_str().unwrap()).unwrap(),
        fs::canonicalize(f.root.path().join("materials")).unwrap());

    args["managerTaskId"] = explicit["id"].clone();
    args["dockId"] = json!("work-dock");
    let override_plan = chief.op("root-overrides", prepare(&args)).await;
    assert_eq!(override_plan["value"]["instructions"], "Explicit instructions.", "{override_plan}");
    assert!(override_plan["value"]["message"].as_str().unwrap().contains("work-dock"));
    assert_eq!(fs::canonicalize(override_plan["value"]["cwd"].as_str().unwrap()).unwrap(),
        fs::canonicalize(f.root.path().join("work")).unwrap());

    fs::write(&path, base.to_string()).unwrap();
    let mut missing_dock = args.clone();
    missing_dock.as_object_mut().unwrap().remove("dockId");
    let refused = chief.op("root-missing-dock", prepare(&missing_dock)).await;
    assert_eq!(refused["error"]["code"], "dock-required", "{refused}");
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
    let map = json!({"title":"Parameter map","description":"",
        "variables":[{"id":"repository","description":"Repository URL"},{"id":"directory"}],
        "inputs":{"github_url":{"variable":"repository","mode":"text","required":true},
            "parent_directory":{"variable":"directory","mode":"text","required":true}},
        "nodes":{"work":{"title":"Review","bot_id":"brief-bot","input_message":"Read both files","dock":"work-dock",
            "inputs":{"source":"repository","destination":"directory"},"blocked_by":[]}}});
    fs::write(&path, map.to_string()).unwrap();
    fs::write(f.config.scheduler.bot_directory.join("params.json"), json!({"id":"params-bot","name":"Parameter Bot","when":"","description":"",
        "input_rule":"","output_rule":"","map_file":"params.json"}).to_string()).unwrap();
    let map_args = |parameters: Value| json!({"botId":"params-bot","dockId":"material-dock","input":"Approved manager request",
        "materials":[],"managerTaskId":manager["id"],"parameters":parameters});
    let prepare = |parameters| json!({"type":"nativePrepareDelegation","args":map_args(parameters)});
    let supplied = json!({"github_url":"git@github.com:example/repo.git","parent_directory":"/work/repos"});
    let prepared = chief.op("parameter-plan", prepare(supplied.clone())).await;
    assert!(prepared["ok"].as_bool().unwrap(), "{prepared}");
    let plan = &prepared["value"];
    assert_eq!(plan["kind"], "map");
    assert_eq!(plan["parameters"], supplied);
    assert_eq!(plan["definition"]["inputs"], json!([
        {"id":"github_url","mode":"text","required":true,"description":"Repository URL"},
        {"id":"parent_directory","mode":"text","required":true}
    ]));
    let message = plan["message"].as_str().unwrap();
    assert!(message.contains("github_url") && message.contains("git@github.com:example/repo.git") && message.contains("/work/repos"), "{message}");
    assert_eq!(plan["definition"]["nodes"]["work"]["inputBindings"], json!({"source":"repository","destination":"directory"}));
    let selected = json!({"kind":"map","mapFile":"params.json","expectedMapSource":map.to_string(),
        "managerTaskId":manager["id"],"dock":"work-dock","userInput":"Updated request",
        "parameters":{"parent_directory":""}});
    let reviewed = chief.op("parameter-review", review_request(map_args(supplied.clone()), &plan["delegation"], &selected)).await;
    assert_eq!(reviewed["value"]["parameters"], json!({"parent_directory":""}), "{reviewed}");
    assert_eq!(reviewed["value"]["request"], "Updated request");
    let missing = chief.op("parameter-missing", prepare(json!({}))).await;
    assert_eq!(missing["ok"], true, "{missing}");
    assert!(missing["value"].get("parameters").is_none());
    let partial = chief.op("parameter-partial", prepare(json!({"github_url":""}))).await;
    assert_eq!(partial["value"]["parameters"], json!({"github_url":""}));
    let invalid = chief.op("parameter-invalid", prepare(json!({"clone_request":supplied}))).await;
    assert_eq!(invalid["error"]["code"], "console-operation-invalid", "{invalid}");
    let undeclared = chief.op("parameter-undeclared", prepare(json!({"other":"not declared"}))).await;
    assert_eq!(undeclared["error"]["code"], "run-preflight-rejected");
    assert_eq!(undeclared["error"]["issues"][0]["code"], "input-undeclared");
    assert_eq!(undeclared["error"]["issues"][0]["inputId"], "other");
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
    let root = json!({"title":"Root map","description":"","variables":[],"nodes":{
        "child":{"title":"Child Map","bot_id":"child-map","input_message":"","dock":"work-dock","blocked_by":[],
            "manager_task_id":manager["id"]}
    }});
    fs::write(f.config.scheduler.map_directory.join("root.json"), root.to_string()).unwrap();
    fs::write(f.config.scheduler.map_directory.join("child.json"), json!({"title":"Child map","description":"",
        "variables":[],"nodes":{"work":{"title":"Review","bot_id":"brief-bot","input_message":"","dock":"work-dock","blocked_by":[]}}
    }).to_string()).unwrap();
    fs::write(f.config.scheduler.bot_directory.join("child-map.json"), json!({"id":"child-map","name":"Child Map Bot","when":"",
        "description":"","input_rule":"","output_rule":"","map_file":"child.json"}).to_string()).unwrap();
    let loaded = chief.op("manager-load", json!({"type":"nativeLoadMap","map":"root.json"})).await;
    assert!(loaded["ok"].as_bool().unwrap(), "{loaded}");
    let target = loaded["value"]["nodes"]["child"]["target"].clone();
    assert_eq!(target["managerTaskId"], manager["id"]);
    let resolve = |target: Value| json!({"type":"nativeResolveNode",
        "parent":{"callId":"call","nodeId":"child","attemptId":"attempt"},"map":"root.json","dockId":"work-dock",
        "target":target,"request":"","files":[]});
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
async fn native_map_node_uses_call_scoped_files_for_text_and_defaults() {
    let chief = Chief::start().await;
    let f = &chief.fixture;
    fs::create_dir_all(&f.config.scheduler.map_directory).unwrap();
    let map = json!({"title":"Review","description":"","variables":[
        {"id":"document","default":{"path":"brief.txt"}},
        {"id":"topic","default":{"text":"审查重点\r\n"}},
        {"id":"note"}
    ],"inputs":{"focus":{"variable":"topic","mode":"text","required":true},
        "comments":{"variable":"note","mode":"text","required":false}},
    "nodes":{"task":{"title":"Task","bot_id":"brief-bot","input_message":"Review","dock":"work-dock","blocked_by":[],
        "inputs":{"draft":"document","request":"topic","comments":"note"}}}});
    fs::write(f.config.scheduler.map_directory.join("review.json"), map.to_string()).unwrap();
    let loaded = chief.op("text-load", json!({"type":"nativeLoadMap","map":"review.json"})).await;
    assert_eq!(loaded["ok"], true, "{loaded}");
    let definition = &loaded["value"];
    let prepare = |call: &str, parameters: Value| json!({"type":"nativePrepareFiles","callId":call,"dockId":"material-dock",
        "variables":definition["variables"],"inputBindings":definition["inputBindings"],"parameters":parameters});
    let material = f.root.path().join("materials/brief.txt");
    let directory = f.root.path().join("materials/.manager-dock/.workflow");
    assert!(!directory.exists());
    let mut paths = Vec::new();
    for (call, parameters, expected) in [
        ("default", json!({}), "审查重点\r\n"),
        ("empty", json!({"focus":""}), ""),
        ("explicit", json!({"focus":"  原文\n"}), "  原文\n"),
    ] {
        let result = chief.op(call, prepare(call, parameters)).await;
        assert_eq!(result["ok"], true, "{result}");
        let files = result["value"].as_array().unwrap();
        assert_eq!(files.len(), 2, "{result}");
        let document = files.iter().find(|file| file["id"] == "document").unwrap();
        assert_eq!(fs::canonicalize(document["path"].as_str().unwrap()).unwrap(), fs::canonicalize(&material).unwrap());
        let text = files.iter().find(|file| file["id"] == "topic").unwrap();
        let path = PathBuf::from(text["path"].as_str().unwrap());
        assert!(fs::canonicalize(&path).unwrap().starts_with(fs::canonicalize(&directory).unwrap()));
        assert_eq!(fs::read(&path).unwrap(), expected.as_bytes());
        paths.push(path);
    }
    assert_eq!(fs::read_to_string(&paths[0]).unwrap(), "审查重点\r\n");
    assert_eq!(fs::read(&paths[1]).unwrap(), b"");
    let refused = chief.op("internal-variable", prepare("internal", json!({"topic":"not a public input"}))).await;
    assert_eq!(refused["error"]["code"], "input-undeclared");
    let resolved = chief.op("text-task", json!({"type":"nativeResolveNode",
        "parent":{"callId":"explicit","nodeId":"task","attemptId":"attempt"},"map":"review.json","dockId":"material-dock",
        "target":definition["nodes"]["task"]["target"],"request":"Review",
        "files":[{"id":"draft","path":material},{"id":"request","path":paths[2]}]})).await;
    assert_eq!(resolved["value"]["kind"], "external", "{resolved}");
    let files = &resolved["value"]["input"]["files"];
    assert_eq!(files[0]["id"], "draft");
    assert_eq!(files[1]["id"], "request");
    assert_eq!(fs::read_to_string(files[1]["path"].as_str().unwrap()).unwrap(), "  原文\n");
    chief.close().await;
}

#[tokio::test]
async fn native_map_node_passes_an_existing_file_to_a_child_text_input() {
    let chief = Chief::start().await;
    let f = &chief.fixture;
    let manager = Chief::task(f, "File coordinator", "manager", "Coordinate the child Map.").await;
    fs::create_dir_all(&f.config.scheduler.map_directory).unwrap();
    fs::create_dir_all(f.root.path().join("work")).unwrap();
    let material = f.root.path().join("work/brief.txt");
    fs::write(&material, "the child Map brief").unwrap();
    let child = json!({"title":"Child map","description":"","variables":[{"id":"draft"}],
        "inputs":{"request":{"variable":"draft","mode":"text","required":true}},"outputs":{"result":"draft"},"nodes":{
        "work":{"title":"Work","bot_id":"brief-bot","input_message":"","dock":"work-dock","blocked_by":[],"inputs":{"document":"draft"}}
    }});
    fs::write(f.config.scheduler.map_directory.join("child.json"), child.to_string()).unwrap();
    let mut root = json!({"title":"Root map","description":"","variables":[{"id":"source"}],
        "inputs":{"brief":{"variable":"source","mode":"file","required":true}},"outputs":{"reviewed":"source"},"nodes":{
        "child":{"title":"Child Map","bot_id":"child-map","input_message":"","dock":"work-dock","blocked_by":[],
            "manager_task_id":manager["id"],"inputs":{"request":"source"}}
    }});
    fs::write(f.config.scheduler.map_directory.join("root.json"), root.to_string()).unwrap();
    fs::write(f.config.scheduler.bot_directory.join("child-map.json"), json!({"id":"child-map","name":"Child Map Bot","when":"",
        "description":"","input_rule":"","output_rule":"","map_file":"child.json"}).to_string()).unwrap();
    let loaded = chief.op("file-load", json!({"type":"nativeLoadMap","map":"root.json"})).await;
    assert!(loaded["ok"].as_bool().unwrap(), "{loaded}");
    let node = &loaded["value"]["nodes"]["child"];
    assert_eq!(node["inputBindings"], json!({"request":"source"}));
    let resolve = |path: &std::path::Path| json!({"type":"nativeResolveNode",
        "parent":{"callId":"call","nodeId":"child","attemptId":"attempt"},"map":"root.json","dockId":"work-dock",
        "target":node["target"],"request":"","files":[{"id":"request","path":path,"dockId":"work-dock"}]});
    let resolved = chief.op("file-resolve", resolve(&material)).await;
    assert!(resolved["ok"].as_bool().unwrap(), "{resolved}");
    let value = &resolved["value"];
    assert_eq!(value["kind"], "map");
    assert_eq!(value["map"], "child.json");
    let child = chief.op("child-load", json!({"type":"nativeLoadMap","map":value["map"]})).await;
    let prepared = chief.op("child-prepare", json!({"type":"nativePrepareFiles","callId":"nested","dockId":value["dockId"],
        "variables":child["value"]["variables"],"inputBindings":child["value"]["inputBindings"],"files":value["files"]})).await;
    assert_eq!(prepared["value"], json!([{"id":"draft","path":material,"dockId":"work-dock"}]), "{prepared}");
    let unreadable = chief.op("file-unreadable", resolve(&f.root.path().join("work/missing.txt"))).await;
    assert_eq!(unreadable["error"]["code"], "file-unreadable", "{unreadable}");

    let load = json!({"type":"nativeLoadMap","map":"root.json"});
    root["nodes"]["child"]["inputs"] = json!({});
    fs::write(f.config.scheduler.map_directory.join("root.json"), root.to_string()).unwrap();
    let missing = chief.op("file-missing-child", load.clone()).await;
    assert_eq!(missing["error"]["code"], "map-check-failed");
    assert_eq!(missing["error"]["issues"][0]["code"], "child-input-mismatch", "{missing}");
    assert_eq!(missing["error"]["issues"][0]["inputId"], "request");
    root["nodes"]["child"]["inputs"] = json!({"request":"source"});
    root["variables"].as_array_mut().unwrap().push(json!({"id":"duplicate"}));
    root["nodes"]["child"]["outputs"] = json!({"result":"duplicate"});
    fs::write(f.config.scheduler.map_directory.join("root.json"), root.to_string()).unwrap();
    let alias = chief.op("file-alias", load).await;
    assert_eq!(alias["error"]["code"], "map-check-failed");
    assert!(alias["error"]["issues"].as_array().unwrap().iter().any(|issue| issue["code"] == "variable-file-alias"), "{alias}");
    chief.close().await;
}
