use crate::common::{HerdrFixture, HttpResponse, TempDir, get_over_tcp, post_json_over_tcp, read_json_lines, wait_until};
use serde_json::{Value, json};
use std::{fs, net::SocketAddr, path::Path, process::{Child, Command, Stdio}, time::Duration};

#[path = "scheduled.rs"]
mod scheduled;

const FIRST: &str = "  首次 input\r\n\tkeep blanks  ";
const NEXT: &str = "  新定义\n第二行  ";
pub(super) const DEADLINE: Duration = Duration::from_secs(8);

pub(super) struct Backend {
    child: Child,
    pub(super) addr: SocketAddr,
}

impl Backend {
    #[cfg(windows)]
    pub(super) fn stop(&mut self) -> std::process::ExitStatus {
        self.child.kill().expect("request exit of owned backend");
        self.child.wait().expect("observe owned backend exit")
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub(super) struct Fixture {
    root: TempDir,
    pub(super) host: HerdrFixture,
}

impl Fixture {
    pub(super) fn new() -> Self {
        let root = TempDir::new("startup trigger data");
        let host = HerdrFixture::new("startup trigger external host");
        let config = format!(r#"core.server.listen_addr = '127.0.0.1:0'
core.node = 'node'
static_directory = 'page'
[operations.start]
script = 'unused.bat'
working_directory = '.'
[operations.stop]
script = 'unused.bat'
working_directory = '.'
[mdns]
enabled = false
[core.agent_host]
active = 'tui'
implementations.tui.entry = '{}'
implementations.tui.config = {{ workspace_name = 'bot-playground', executable = '{}' }}
[tasks]
metadata_file = '{}'
"#, std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("agent-host/herdr-tui/index.mts").display(), host.executable().display(), crate::common::test_metadata_file().display());
        fs::write(root.path().join("herdr-bot.toml"), config).unwrap();
        fs::create_dir(root.path().join("page")).unwrap();
        fs::write(root.path().join("page/index.html"), "owned trigger page").unwrap();
        for dir in ["selected", "task-default", "disabled", "unrelated-cwd"] {
            fs::create_dir(root.path().join(dir)).unwrap();
        }
        Self { root, host }
    }

    pub(super) fn path(&self) -> &Path { self.root.path() }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_herdr-bot"));
        command.current_dir(self.path().join("unrelated-cwd"))
            .arg("--config").arg(self.path().join("herdr-bot.toml"))
            .stdin(Stdio::null());
        command
    }

    pub(super) async fn start(&self) -> Backend {
        self.start_with_behavior(json!({})).await
    }

    pub(super) async fn start_with_behavior(&self, mut behavior: Value) -> Backend {
        // Gate only the controlled external Tab response. The real backend still
        // starts autonomously, without even a readiness HTTP request from the test.
        let gate = self.host.path().join("endpoint-installed");
        if gate.exists() { fs::remove_file(&gate).unwrap(); }
        behavior["tab_create_gate"] = json!({"wait_for_file":gate,"timeout_ms":8000});
        self.host.set_behavior(behavior);
        let stdout = self.path().join("backend.stdout");
        let stderr = self.path().join("backend.stderr");
        let child = self.command().stdout(fs::File::create(&stdout).unwrap())
            .stderr(fs::File::create(&stderr).unwrap()).spawn().unwrap();
        let mut backend = Backend { child, addr: "127.0.0.1:0".parse().unwrap() };
        backend.addr = tokio::time::timeout(DEADLINE, async {
            loop {
                let log = fs::read_to_string(&stdout).unwrap();
                if let Some(addr) = log.lines().find_map(|line| {
                    line.strip_prefix("[herdr-bot] 监听：http://")?.strip_suffix('/')?.parse().ok()
                }) { break addr; }
                assert!(backend.child.try_wait().unwrap().is_none(), "{log}\n{}", fs::read_to_string(&stderr).unwrap());
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }).await.expect("production listener started");
        fs::write(self.host.path().join("launch_endpoint.txt"), backend.addr.to_string()).unwrap();
        fs::write(gate, "").unwrap();
        backend
    }

    pub(super) async fn configure_bots(&self, worker_options: Value) -> (Value, Value) {
        let backend = self.start().await;
        for name in ["selected", "task-default", "disabled"] {
            ok(post_json_over_tcp(backend.addr, "/api/zones", &json!({"id":name,"path":self.path().join(name)}).to_string()).await);
        }
        let mut tasks = Vec::new();
        for (agent, bot) in [("omp", "worker"), ("pi", "other-worker")] {
            let mut input = json!({
                "name":bot,"chatName":"{task.name} {chat.no}","agent":agent,
                "model":"default","thinking":"default","prompt":"固定 Task 指示","defaultZone":"task-default"
            });
            if bot == "worker" {
                input.as_object_mut().unwrap().extend(worker_options.as_object().unwrap().clone());
            }
            let response = ok(post_json_over_tcp(backend.addr, "/api/tasks", &input.to_string()).await);
            let task = response["tasks"].as_array().unwrap().iter().find(|task| task["name"] == bot).unwrap().clone();
            assert_eq!(task["defaultZone"], "task-default");
            let bots = self.path().join("meta-data/bots");
            fs::create_dir_all(&bots).unwrap();
            fs::write(bots.join(format!("{bot}.json")), json!({
                "id":bot,"name":bot,"when":"","description":"","input_rule":"","output_rule":"","task_id":task["id"]
            }).to_string()).unwrap();
            tasks.push(task["id"].clone());
        }
        (tasks.remove(0), tasks.remove(0))
    }

    pub(super) fn definitions(&self, rules: Value) {
        let directory = self.path().join("meta-data");
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("triggers.json"), rules.to_string()).unwrap();
    }

    pub(super) fn submitted(&self) -> Vec<Value> { read_json_lines(&self.host.path().join("submitted.jsonl")) }
}

pub(super) fn ok(response: HttpResponse) -> Value {
    assert_eq!(response.status, 200, "{}", response.body);
    serde_json::from_str(&response.body).unwrap()
}

fn rule(id: &str, enabled: bool, bot: &str, zone: &str, input: &str) -> Value {
    json!({"id":id,"enabled":enabled,"condition":{"type":"startup"},
        "action":{"type":"call_bot","bot_id":bot,"zone_id":zone,"input":input,"file_inputs":[]},"fallbacks":[]})
}

// P1/P2/P4/P5/P11/P12/P19. A launch from page activity or before initialization,
// rereading definitions without restart, an ignored Bot binding, or falling
// back to the Task's zone would change the external launch/submission records.
#[tokio::test]
async fn startup_uses_one_snapshot_per_backend_run_without_a_browser() {
    let fixture = Fixture::new();
    let (first_task, next_task) = fixture.configure_bots(json!({})).await;
    let disabled = rule("disabled-control", false, "other-worker", "disabled", "MUST NOT SEND");
    fixture.definitions(json!([disabled]));
    let disabled_run = fixture.start().await;
    assert_eq!(ok(get_over_tcp(disabled_run.addr, "/api/chats/history").await)["total"], 0);
    assert!(!wait_until(Duration::from_millis(350), || !fixture.host.calls().is_empty()).await);
    drop(disabled_run);

    fixture.definitions(json!([rule("boot-work", true, "worker", "selected", FIRST), disabled]));
    let before = fs::read(fixture.path().join("meta-data/triggers.json")).unwrap();
    let bad_migration = fixture.path().join(".data/.definition-layout-v1-bots");
    fs::remove_file(&bad_migration).unwrap();
    fs::create_dir(&bad_migration).unwrap();
    let stderr = fixture.path().join("failed.stderr");
    let child = fixture.command().stdout(Stdio::null())
        .stderr(fs::File::create(&stderr).unwrap()).spawn().unwrap();
    let mut failed = Backend { child, addr: "127.0.0.1:0".parse().unwrap() };
    let status = tokio::time::timeout(DEADLINE, async {
        loop {
            if let Some(status) = failed.child.try_wait().unwrap() { break status; }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.expect("startup must reject invalid migration state");
    assert!(!status.success());
    assert!(fs::read_to_string(stderr).unwrap().contains("定义迁移标记不是文件"));
    assert!(fixture.host.calls().is_empty(), "zero host calls before successful initialization");
    fs::remove_dir(bad_migration).unwrap();

    let backend = fixture.start().await;
    assert!(wait_until(DEADLINE, || fixture.submitted().len() == 1).await, "{:?}", fixture.host.calls());
    assert_eq!(fs::read(fixture.path().join("meta-data/triggers.json")).unwrap(), before);
    fixture.definitions(json!([rule("boot-work", true, "other-worker", "selected", NEXT), disabled]));
    for _ in 0..3 {
        let page = get_over_tcp(backend.addr, "/").await;
        assert_eq!(page.status, 200);
        assert_eq!(page.body, "owned trigger page");
    }
    // A quiet observation window across real repeated page requests.
    assert!(!wait_until(Duration::from_millis(350), || fixture.host.tabs().len() != 1).await);
    let first = ok(get_over_tcp(backend.addr, "/api/chats/history").await);
    assert_eq!(first["total"], 1);
    assert_eq!(first["sessions"][0]["records"][0]["sourceTaskId"], first_task);
    drop(backend);

    let backend = fixture.start().await;
    assert!(wait_until(DEADLINE, || fixture.submitted().len() == 2).await, "{:?}", fixture.host.calls());
    let history = ok(get_over_tcp(backend.addr, "/api/chats/history").await);
    assert_eq!(history["total"], 2);
    let next = history["sessions"].as_array().unwrap().iter().find(|row| row["records"][0]["sourceTaskId"] == next_task).unwrap();
    assert_ne!(next["chatId"], first["sessions"][0]["chatId"]);
    assert_eq!(next["records"][0]["agentType"], "pi");
    assert_eq!(next["records"][0]["cwd"], json!(fixture.path().join("selected")));
    let tabs = fixture.host.tabs();
    assert_eq!(tabs.len(), 2);
    for tab in tabs { assert_eq!(tab["cwd"], json!(fixture.path().join("selected"))); }
    let calls = fixture.host.calls();
    let starts: Vec<_> = calls.iter().filter(|call| call["kind"] == "agent_start").collect();
    assert_eq!(starts.len(), 2);
    assert_eq!([&starts[0]["agent_kind"], &starts[1]["agent_kind"]], [&json!("omp"), &json!("pi")]);
    let submitted = fixture.submitted();
    assert_eq!(submitted[0]["text"], "固定 Task 指示\n\n  首次 input\r\n\tkeep blanks  ");
    assert_eq!(submitted[1]["text"], "固定 Task 指示\n\n  新定义\n第二行  ");
}

// P12/P19: the checked binding is exposed as a named path, not a copy of the
// file or a replacement for the input. The controlled host must receive both
// the original bytes and the environment selected on the bound Task.
#[tokio::test]
async fn startup_preserves_named_files_input_and_task_environment() {
    let fixture = Fixture::new();
    let meta = fixture.path().join("meta-data");
    let package = crate::common::write_suite(&meta.join("suites"), "startup-omp", json!({
        "name":"Startup","harness":"omp","extensions":["startup-owned.ts"]
    }));
    let extension = package.join("startup-owned.ts");
    fs::write(&extension, "// owned environment fixture").unwrap();
    let (source_task, _) = fixture.configure_bots(json!({
        "suite":"startup-omp","model":"gpt-6.1-sol","thinking":"high","skill":"teach"
    })).await;
    let worker = meta.join("bots/worker.json");
    let mut bot: Value = serde_json::from_slice(&fs::read(&worker).unwrap()).unwrap();
    bot["visible"] = json!(false);
    fs::write(worker, bot.to_string()).unwrap();
    let file = fixture.path().join("task-default").join("brief.txt");
    fs::write(&file, b"independent material bytes\r\n").unwrap();
    let mut configured = rule("boot-material", true, "worker", "selected", FIRST);
    configured["action"]["file_inputs"] = json!([{"id":"brief","zone_id":"task-default","path":"brief.txt"}]);
    fixture.definitions(json!([configured]));
    let backend = fixture.start().await;
    assert!(wait_until(DEADLINE, || fixture.submitted().len() == 1).await, "{}\n{:?}",
        fs::read_to_string(fixture.path().join("backend.stderr")).unwrap(), fixture.host.calls());

    let expected = format!("固定 Task 指示\n\n[Named file inputs]\nbrief: {}\n[/Named file inputs]\n\n  首次 input\r\n\tkeep blanks  ", file.display());
    let submitted = fixture.submitted();
    assert_eq!(submitted[0]["text"], json!({"name":"teach","args":"","instructions":expected}));
    assert_eq!(fs::read(&file).unwrap(), b"independent material bytes\r\n");
    let started = read_json_lines(&fixture.host.path().join("started.jsonl"));
    assert_eq!(started.len(), 1);
    assert_eq!(started[0]["actual_cwd"], json!(fixture.path().join("selected")));
    assert_eq!(started[0]["name"], submitted[0]["target"]);
    let calls = fixture.host.calls();
    let native = calls.iter().find(|call| call["kind"] == "agent_start").unwrap();
    let args = native["args"].as_array().unwrap();
    assert_eq!(native["agent_kind"], "omp");
    assert!(args.contains(&json!("--no-skills")));
    assert!(!fixture.path().join(".data/suites").exists());
    assert!(args.windows(4).any(|args| args == ["--model", "openai-codex/gpt-6.1-sol", "--thinking", "high"]));
    for expected in [extension, crate::common::test_metadata_file().with_file_name("omp-connect-bot.ts")] {
        assert_eq!(args.windows(2).filter(|args| args[0] == "--extension" && args[1] == json!(expected)).count(), 1, "{args:?}");
    }
    let history = ok(get_over_tcp(backend.addr, "/api/chats/history").await);
    assert_eq!(history["total"], 1);
    let native = &history["sessions"][0]["records"][0];
    assert_eq!(native["sourceTaskId"], source_task);
    assert_eq!(native["launchOptions"]["zoneId"], "selected");
    assert_eq!(native["launchOptions"]["suite"], "startup-omp");
    assert_eq!(native["launchOptions"]["input"], FIRST);
}

// P11/P19: a known valid worker is used in each negative definition. If a bad
// action executes only its valid prefix, the same controlled host will record it.
#[tokio::test]
async fn startup_rejects_partial_rules_and_unsafe_bindings_without_host_effects() {
    let fixture = Fixture::new();
    let (task, _) = fixture.configure_bots(json!({})).await;
    let positive = rule("valid-control", true, "worker", "selected", "ONLY THIS INPUT");
    let invalid = |id| rule(id, true, "worker", "disabled", "MUST NOT SEND");
    // The last item must still be parsed even though the valid initial action
    // would succeed. A bad rule's initial action would create a real fixture Tab.
    let first_fallback = json!({"on":{"domain":"chat","error":"ChiefAbsent"},"action":positive["action"]});
    let mut invalid_fallbacks = Vec::new();
    let mut rejected = Vec::new();
    for (id, domain, error) in [
        ("unknown-name", "chat", "CheifAbsent"),
        ("case-mismatch", "chat", "chiefabsent"),
        ("unknown-outcome", "chat", "Unknown"),
        ("wildcard", "chat", "*"),
        ("timeout", "chat", "Timeout"),
        ("internal", "chat", "Unclassified"),
        ("offline", "chat", "ChiefOffline"),
        ("unpublished-send", "chat", "SendRejected"),
        ("http-status", "chat", "404"),
        ("exit-status", "chat", "1"),
        ("display-code", "chat", "chief-absent"),
        ("unknown-domain", "other", "ChiefAbsent"),
    ] {
        let mut rule = invalid(id);
        rule["fallbacks"] = json!([first_fallback,
            {"on":{"domain":domain,"error":error},"action":positive["action"]}]);
        invalid_fallbacks.push(rule);
        rejected.push((id, if domain == "chat" { "fallback-error-not-allowed" } else { "fallback-domain-not-allowed" }));
    }
    let mut invalid_action = invalid("fallback-action-invalid");
    let mut action = positive["action"].clone();
    action.as_object_mut().unwrap().remove("input");
    invalid_action["fallbacks"] = json!([first_fallback,
        {"on":{"domain":"chat","error":"ChiefAbsent"},"action":action}]);
    invalid_fallbacks.push(invalid_action);
    rejected.push(("fallback-action-invalid", "definition-invalid"));
    let mut invalid_file = invalid("fallback-file-invalid");
    let mut action = positive["action"].clone();
    action["file_inputs"] = json!([{"id":"brief","zone_id":"disabled","path":"../selected/brief.txt"}]);
    invalid_file["fallbacks"] = json!([first_fallback,
        {"on":{"domain":"chat","error":"ChiefAbsent"},"action":action}]);
    invalid_fallbacks.push(invalid_file);
    rejected.push(("fallback-file-invalid", "definition-invalid"));
    let mut no_zone = invalid("no-zone");
    no_zone["action"].as_object_mut().unwrap().remove("zone_id");
    let unknown_zone = rule("unknown-zone", true, "worker", "not-registered", "MUST NOT SEND");
    let mut outside = invalid("outside-file");
    fs::write(fixture.path().join("selected/brief.txt"), "real file outside the requested zone").unwrap();
    outside["action"]["file_inputs"] = json!([{"id":"brief","zone_id":"disabled","path":"../selected/brief.txt"}]);
    let mut bypasses = Vec::new();
    for (id, field, target) in [
        ("direct-task", "task_id", task),
        ("direct-map", "map_file", json!("map.json")),
        ("direct-script", "script", json!("worker.ts")),
    ] {
        let mut direct = invalid(id);
        let action = direct["action"].as_object_mut().unwrap();
        action.remove("bot_id");
        action.insert(field.into(), target);
        bypasses.push(direct);
    }
    let mut rules = vec![positive, no_zone, unknown_zone, outside, invalid("duplicate"), invalid("duplicate")];
    rules.extend(bypasses);
    rules.extend(invalid_fallbacks);
    fixture.definitions(json!(rules));
    let backend = fixture.start().await;
    let log = || fs::read_to_string(fixture.path().join("backend.stderr")).unwrap();
    assert!(wait_until(DEADLINE, || {
        let diagnostic = log();
        diagnostic.contains("outcome=chat-launch-confirmed") && diagnostic.contains("rule=unknown-zone condition=startup action=1")
            && diagnostic.contains("rule=no-zone condition=startup action=1")
    }).await, "{}", log());
    let diagnostics = log();
    for (id, detail) in rejected.into_iter().chain([
        ("no-zone", "outcome=zone-id-required"),
        ("direct-task", "definition-invalid"),
        ("direct-map", "definition-invalid"),
        ("direct-script", "definition-invalid"),
        ("duplicate", "duplicate-identity"),
        ("unknown-zone", "launch_effect=NotStarted"),
        ("outside-file", "definition-invalid"),
    ]) {
        assert!(diagnostics.lines().any(|line| line.contains(&format!("rule={id} ")) && line.contains(detail)), "{diagnostics}");
    }
    let history = ok(get_over_tcp(backend.addr, "/api/chats/history").await);
    assert_eq!(history["total"], 1);
    let submits = fixture.submitted();
    assert_eq!(submits.len(), 1);
    assert_eq!(submits[0]["text"], "固定 Task 指示\n\nONLY THIS INPUT");
    assert_eq!(fixture.host.tabs().len(), 1);
    let calls = fixture.host.calls();
    for kind in ["tab_create", "agent_start", "connect_input"] {
        assert_eq!(calls.iter().filter(|call| call["kind"] == kind).count(), 1, "unexpected host effect {kind}");
    }
}

// S1 (P20/P22/P23): without a chief claim, sending cannot submit. Only the
// next configured action may run; success must not reuse the initial error.
#[tokio::test]
async fn fallback_for_absent_chief_launches_once_with_its_own_message() {
    let fixture = Fixture::new();
    fixture.configure_bots(json!({})).await;
    fixture.definitions(json!([{
        "id":"missing-chief", "enabled":true, "condition":{"type":"startup"},
        "action":{"type":"send_message","target":{"type":"current_chief"},"input":"MUST NOT SEND"},
        "fallbacks":[
            {"on":{"domain":"chat","error":"ChiefAbsent"},"action":rule("", true, "worker", "selected", FIRST)["action"]},
            {"on":{"domain":"chat","error":"ChiefAbsent"},"action":rule("", true, "other-worker", "disabled", "MUST NOT START")["action"]}
        ]
    }]));
    let backend = fixture.start().await;
    let log = || fs::read_to_string(fixture.path().join("backend.stderr")).unwrap();
    assert!(wait_until(DEADLINE, || log().contains("outcome=chat-launch-confirmed")).await, "{}", log());
    assert_eq!(ok(get_over_tcp(backend.addr, "/api/chief").await).get("current"), Some(&Value::Null));
    assert_eq!(fixture.submitted().iter().map(|row| row["text"].as_str().unwrap()).collect::<Vec<_>>(),
        ["固定 Task 指示\n\n  首次 input\r\n\tkeep blanks  "]);
    assert_eq!(fixture.host.tabs().len(), 1);
    assert_eq!(fixture.host.calls().iter().filter(|call| call["kind"] == "agent_start").count(), 1);
    assert!(log().contains("action=1 recipient=\"current_chief\" outcome=chief-absent"));
}

#[tokio::test]
async fn ah19_migrates_primary_and_fallback_snapshots_before_dispatch() {
    let fixture = Fixture::new();
    fixture.configure_bots(json!({})).await;
    let mut main = rule("first", false, "worker", "selected", "do not send");
    main["action"]["task_launch"] = json!({"agent":"omp","model":"default","thinking":"default","skill":null,
        "suite":null,"prompt":"fixed","sendInitialMessage":false,"chatNameRule":"First {chat.no}"});
    let mut backup = rule("", true, "other-worker", "disabled", "  fallback\ninput  ")["action"].clone();
    backup["task_launch"] = json!({"agent":"pi","model":"default","thinking":"default","skill":null,
        "suite":null,"prompt":"Saved fallback","chatNameRule":"Fallback {chat.no}"});
    let expected = json!([main, {"id":"second","enabled":true,"condition":{"type":"startup"},
        "action":{"type":"send_message","target":{"type":"current_chief"},"input":"no chief"},
        "fallbacks":[{"on":{"domain":"chat","error":"ChiefAbsent"},"action":backup}]}]);
    let mut old = expected.clone();
    old[0]["action"]["task_launch"]["workspaceTarget"] = json!("default");
    old[1]["fallbacks"][0]["action"]["task_launch"]["workspaceTarget"] = json!("current");
    fixture.definitions(old);
    let path = fixture.path().join("meta-data/triggers.json");
    let bytes = fs::read(&path).unwrap();
    let blocked = crate::common::HistoryWriteBlock::new(&path);
    let backend = fixture.start().await;
    assert_eq!(get_over_tcp(backend.addr, "/api/triggers").await.status, 200);
    assert_eq!(fs::read(&path).unwrap(), bytes);
    drop(backend);
    drop(blocked);
    let backend = fixture.start().await;
    let rules = ok(get_over_tcp(backend.addr, "/api/triggers").await);
    let migrated = fs::read(&path).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&migrated).unwrap(), expected);
    for i in 0..2 { assert_eq!(rules["items"][i]["definition"], expected[i]); }
    assert!(wait_until(DEADLINE, || !fixture.submitted().is_empty()).await);
    assert_eq!(fixture.submitted()[0]["text"], "Saved fallback\n\n  fallback\ninput  ");
    assert_eq!(fixture.host.tabs()[0]["cwd"], json!(fixture.path().join("disabled")));
    drop(backend);
    let _restarted = fixture.start().await;
    assert_eq!(get_over_tcp(_restarted.addr, "/api/triggers").await.status, 200);
    assert_eq!(fs::read(&path).unwrap(), migrated);
}

// S1 (P19/P20/P23/P25): a structured refusal after Tab creation allows
// exactly one next action. That action returns a different error; reusing the
// first error would stop before the independent Pi launch and file read.
#[tokio::test]
async fn fallback_uses_latest_error_after_a_refused_agent_start() {
    let fixture = Fixture::new();
    fixture.configure_bots(json!({})).await;
    let action = |bot, zone, text, file_id, file_name| {
        let mut action = rule("", true, bot, zone, text)["action"].clone();
        action["file_inputs"] = json!([{"id":file_id,"zone_id":zone,"path":file_name}]);
        action
    };
    fs::write(fixture.path().join("selected/first.txt"), b"initial file\n").unwrap();
    let final_file = fixture.path().join("disabled").join("final.txt");
    fs::write(&final_file, b"only the fallback's file\r\n").unwrap();
    fixture.definitions(json!([{
        "id":"latest", "enabled":true, "condition":{"type":"startup"},
        "action":action("worker", "selected", "MUST NOT SEND FIRST", "first", "first.txt"),
        "fallbacks":[
            {"on":{"domain":"chat","error":"AgentStartRejected"},
                "action":{"type":"send_message","target":{"type":"current_chief"},"input":"MUST NOT SEND SECOND"}},
            {"on":{"domain":"chat","error":"ChiefAbsent"},
                "action":action("other-worker", "disabled", "  final ${literal}\r\n\t  ", "final", "final.txt")}
        ]
    }]));
    let gate = fixture.path().join("release-agent-start");
    let backend = fixture.start_with_behavior(json!({"fail_agent_start":true,
        "agent_start_gate":{"match":"--kind omp","wait_for_file":gate,"timeout_ms":8000}})).await;
    let log = || fs::read_to_string(fixture.path().join("backend.stderr")).unwrap();
    assert!(wait_until(DEADLINE, || fixture.host.calls().iter().any(|call| call["kind"] == "agent_start")
        || log().contains("definition-rejected")).await);
    assert_eq!(fixture.host.tabs().len(), 1, "{}", log());
    fixture.host.set_behavior(json!({"consume_named_files":true}));
    fs::write(gate, "").unwrap();
    assert!(wait_until(DEADLINE, || log().contains(" stop=")).await, "{}", log());
    let diagnostics = log();
    let actions: Vec<_> = diagnostics.lines().filter(|line| line.contains("rule=latest ")).collect();
    assert_eq!(actions.len(), 4, "{diagnostics}");
    assert!(actions[0].contains(r#"action=1 bot_id="worker""#) && actions[0].contains("fallback_candidate=AgentStartRejected"));
    assert!(actions[1].contains(r#"action=2 recipient="current_chief""#) && actions[1].contains("fallback_candidate=ChiefAbsent"));
    assert!(actions[2].contains(r#"action=3 bot_id="other-worker" outcome=chat-launch-confirmed"#));
    assert!(actions[3].contains("action=3 stop=no-eligible-error"));

    let tabs = fixture.host.tabs();
    assert_eq!(tabs.len(), 2);
    for (tab, zone) in tabs.iter().zip(["selected", "disabled"]) {
        assert_eq!(tab["cwd"], json!(fixture.path().join(zone)));
    }
    let calls = fixture.host.calls();
    let starts: Vec<_> = calls.iter().filter(|call| call["kind"] == "agent_start").collect();
    assert_eq!(starts.len(), 2);
    assert_eq!(starts[0]["pane"], tabs[0]["pane_id"]);
    assert_eq!(starts[1]["pane"], tabs[1]["pane_id"]);
    assert_eq!(starts[0]["agent_kind"], "omp");
    assert_eq!(starts[1]["agent_kind"], "pi");
    assert!(!calls.iter().any(|call| call["kind"] == "tab_close"));
    let started = read_json_lines(&fixture.host.path().join("started.jsonl"));
    assert_eq!(started.len(), 1, "the refused Tab never started an agent");
    assert_eq!(started[0]["actual_cwd"], json!(fixture.path().join("disabled")));
    assert_eq!(started[0]["pane_id"], tabs[1]["pane_id"]);
    let submitted = fixture.submitted();
    assert_eq!(submitted, [json!({"target":started[0]["name"],"text":format!(
        "固定 Task 指示\n\n[Named file inputs]\nfinal: {}\n[/Named file inputs]\n\n  final ${{literal}}\r\n\t  ", final_file.display())})]);
    assert_eq!(read_json_lines(&fixture.host.path().join("consumed.jsonl")),
        [json!({"target":started[0]["name"],"files":{"final":"only the fallback's file\r\n"}})]);

    let first = actions[0];
    assert!(first.contains("launch_effect=NotStarted"), "{first}");
    let creation = first.rsplit_once(" creation=").unwrap().1;
    let view = ok(get_over_tcp(backend.addr, &format!("/api/chats/{creation}")).await);
    assert_eq!(view["stage"], "failed");
    assert_eq!(view["agentStartOutcome"], "not_started");
    assert_eq!(ok(get_over_tcp(backend.addr, "/api/chats/history").await)["total"], 1);
}

// P43 / S2 + S3: each fault follows an actual host start. A nonzero exit
// naming the refusal, missing admission or a lost receipt must not start Pi.
#[tokio::test]
async fn uncertain_or_started_agent_never_authorizes_a_backup() {
    for (behavior, launch, input, requests) in [
        (json!({"agent_start_fault":"refusal-text"}), "unknown", "not-submitted", 0),
        // A contradictory receipt cannot authorize fallback after a real start.
        (json!({"agent_start_fault":"conflicting-reply"}), "unknown", "not-submitted", 0),
        (json!({"timeout_agent_start":true}), "unknown", "not-submitted", 0),
        (json!({"manual_launch_events":true}), "started", "not-submitted", 0),
        (json!({"fail_prompt":true}), "started", "rejected", 1),
        (json!({"prompt_fault":"disconnect"}), "started", "unknown", 1),
    ] {
        let fixture = Fixture::new();
        fixture.configure_bots(json!({})).await;
        let mut primary = rule("uncertain", true, "worker", "selected", FIRST);
        primary["fallbacks"] = json!([{
            "on":{"domain":"chat", "error":"AgentStartRejected"},
            "action":rule("", true, "other-worker", "disabled", NEXT)["action"]
        }]);
        fixture.definitions(json!([primary]));
        let backend = fixture.start_with_behavior(behavior.clone()).await;
        let started = || read_json_lines(&fixture.host.path().join("started.jsonl"));
        if behavior["manual_launch_events"] == true {
            assert!(wait_until(DEADLINE, || !started().is_empty()).await);
            let correlation = &read_json_lines(&fixture.host.path().join("tab-launches.jsonl"))[0];
            for kind in ["launch_identity", "launch_ready", "launch_ended"] {
                let report = json!({"kind":kind,"sessionId":"ended-before-admission","data":{
                    "launchId":correlation["launch"],
                    "agentType":"omp","cwd":started()[0]["cwd"],"pid":started()[0]["pid"]}});
                ok(post_json_over_tcp(backend.addr, "/api/sessions/events", &report.to_string()).await);
            }
        }
        let log = || fs::read_to_string(fixture.path().join("backend.stderr")).unwrap();
        assert!(wait_until(DEADLINE, || log().contains(" stop=")).await, "{behavior}: {}", log());
        let diagnostics = log();
        assert!(diagnostics.contains("action=1 stop=no-eligible-error"), "{diagnostics}");
        let creation = diagnostics.lines().find_map(|line| line.rsplit_once(" creation=")).unwrap().1;
        let view = ok(get_over_tcp(backend.addr, &format!("/api/chats/{creation}")).await);
        assert_eq!(view["stage"], "failed", "{behavior}");
        assert_eq!(view["agentStartOutcome"], launch, "{behavior}");
        assert_eq!(view["inputOutcome"], input, "{behavior}");
        // AH21 S2: a Trigger user has only the rule ID, not a private log.
        // Its public result must expose the very same launch, including uncertain effects.
        let triggers = ok(get_over_tcp(backend.addr, "/api/triggers").await);
        assert_eq!(triggers["items"][0]["latestChatLaunches"], json!([view]));
        if behavior["agent_start_fault"] == "refusal-text" || behavior["timeout_agent_start"] == true {
            assert_eq!(view["failure"]["code"], "herdr-unavailable");
            assert!(view["failure"]["message"].as_str().unwrap().contains("回执不确定"));
        } else if behavior["manual_launch_events"] == true {
            assert!(view["failure"]["message"].as_str().unwrap().contains("launch owner ended before input"));
        }
        let agents = started();
        assert_eq!(agents.len(), 1);
        assert_eq!(agents[0]["agent"], "omp");
        assert_eq!(fixture.host.tabs().len(), 1);
        let calls = fixture.host.calls();
        assert_eq!(calls.iter().filter(|call| call["kind"] == "agent_start").count(), 1);
        let inputs: Vec<_> = calls.iter().filter(|call| call["kind"] == "connect_input").collect();
        assert_eq!(inputs.len(), requests);
        for request in inputs {
            assert_eq!(request["target"], agents[0]["name"]);
            assert_eq!(request["input"], "固定 Task 指示\n\n  首次 input\r\n\tkeep blanks  ");
        }
        assert_eq!(fixture.submitted().len(), usize::from(input == "unknown"));
    }
}

// Both failures retain a Tab. A diagnostic inferred from Tab existence or only
// from the failed final stage would report the same effect for both runs.
#[tokio::test]
async fn startup_diagnostics_distinguish_agent_refusal_from_started_input_failure() {
    let fixture = Fixture::new();
    fixture.configure_bots(json!({})).await;
    const PRIVATE_INPUT: &str = "private-input-must-not-appear-in-the-trigger-log";
    // The next *map* item cannot match the chat refusal. Skipping it in
    // search of the subsequent chat match would create an extra Tab.
    let mut primary = rule("action-failure", true, "worker", "selected", PRIVATE_INPUT);
    primary["fallbacks"] = json!([
        {"on":{"domain":"map","error":"AgentStartRejected"},"action":rule("", true, "other-worker", "disabled", NEXT)["action"]},
        {"on":{"domain":"chat","error":"AgentStartRejected"},"action":rule("", true, "worker", "disabled", FIRST)["action"]}
    ]);
    fixture.definitions(json!([primary]));
    for (flag, effect, started) in [("fail_agent_start", "NotStarted", 0), ("fail_prompt", "Started", 1)] {
        let backend = fixture.start_with_behavior(json!({(flag):true})).await;
        let log = || fs::read_to_string(fixture.path().join("backend.stderr")).unwrap();
        assert!(wait_until(DEADLINE, || log().contains(" stop=")).await, "{}", log());
        let stderr = log();
        let stop = if started == 0 { "next-error-mismatch" } else { "no-eligible-error" };
        assert!(stderr.contains(&format!("action=1 stop={stop}")), "{stderr}");
        assert!(stderr.contains("outcome=chat-launch-failed"));
        let diagnostic = stderr.lines().find(|line| line.contains("rule=action-failure ")).unwrap();
        assert!(diagnostic.contains("condition=startup action=1 bot_id=\"worker\""));
        assert!(diagnostic.contains(&format!("launch_effect={effect} ")), "{diagnostic}");
        assert!(!stderr.contains(PRIVATE_INPUT));
        let tabs = fixture.host.tabs();
        assert_eq!(tabs.len(), started + 1);
        let creation = diagnostic.rsplit_once(" creation=").unwrap().1;
        let view = ok(get_over_tcp(backend.addr, &format!("/api/chats/{creation}")).await);
        assert_eq!(view["stage"], "failed");
        assert_eq!(view["agentStartOutcome"], if started == 0 { "not_started" } else { "started" });
        let history = ok(get_over_tcp(backend.addr, "/api/chats/history").await);
        assert_eq!(history["total"], started);
        assert_eq!(read_json_lines(&fixture.host.path().join("started.jsonl")).len(), started);
        assert!(fixture.submitted().is_empty());
    }
}
