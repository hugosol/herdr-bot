//! Ticket 08 / S2: real HTTP, isolated definitions/storage, production Herdr CLI
//! adapter with a controlled external executable. No model or native-host claims.
#[path = "../common/mod.rs"]
mod common;
use common::{ChatCredentials, HerdrFixture, HttpResponse, TempDir, get_over_tcp, post_json_over_tcp};
#[path = "chief_delegation/process.rs"]
mod process;
#[path = "chief_delegation/map.rs"]
mod map;
#[path = "chief_delegation/reports.rs"]
mod reports;
#[path = "chief_delegation/receipts.rs"]
mod receipts;
#[path = "chief_delegation/cutover_cleanup.rs"]
mod cutover_cleanup;
#[path = "chief_delegation/role_recovery.rs"]
mod role_recovery;
#[path = "chief_delegation/topology.rs"]
mod topology;
#[cfg(windows)]
#[path = "chief_delegation/native_durable.rs"]
mod native_durable;
use process::TestServer;
use serde_json::{Value, json};
use std::{fs, time::Duration};

fn workflow_extensions(argv: &Value) -> Vec<&str> {
    let mut extensions: Vec<_> = argv.as_array().unwrap().windows(2)
        .filter(|pair| pair[0] == "--extension")
        .filter_map(|pair| std::path::Path::new(pair[1].as_str()?).file_name()?.to_str())
        .filter(|name| ["manager-chat.ts", "node-chat.ts", "chief-report.ts"].iter().any(|suffix| name.ends_with(suffix)))
        .collect();
    extensions.sort_unstable();
    extensions
}

fn body(response: HttpResponse, status: u16) -> Value {
    assert_eq!(response.status, status, "{}", response.body);
    serde_json::from_str(&response.body).unwrap()
}
async fn post(server: &TestServer, path: &str, input: Value) -> Value {
    body(
        post_json_over_tcp(server.addr(), path, &input.to_string()).await,
        200,
    )
}
async fn agent_post(addr: std::net::SocketAddr, credentials: &ChatCredentials, path: &str, mut input: Value) -> HttpResponse {
    input["chatId"] = json!(credentials.chat_id);
    credentials.request(addr, "POST", path, Some(&input.to_string())).await
}
async fn terminal(server: &TestServer, id: &str) -> Value {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        let view = body(
            get_over_tcp(server.addr(), &format!("/api/chats/{id}")).await,
            200,
        );
        if matches!(view["stage"].as_str(), Some("succeeded" | "failed")) {
            return view;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "creation did not finish: {view}"
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}
struct Fixture {
    server: TestServer,
    config: herdr_bot::Config,
    worker: Value,
    herdr: HerdrFixture,
    root: TempDir,
    app_registrations: std::sync::Mutex<std::collections::HashMap<String, ChatCredentials>>,
}
impl Fixture {
    async fn new() -> Self {
        Self::with_host(false, "pi").await
    }

    async fn with_host(app: bool, agent: &str) -> Self {
        Self::with_host_and_local(app, agent, None).await
    }

    async fn with_host_and_local(app: bool, agent: &str, local: Option<&str>) -> Self {
        let root = TempDir::new("chief delegation S1");
        let herdr = HerdrFixture::new("chief delegation CLI");
        let mut config = common::config(&root.path().join("unused.bat"), root.path());
        config.base_directory = root.path().to_owned();
        config.data_directory = root.path().join("data");
        config.tasks.storage_file = root.path().join("tasks.json");
        config.zones.registry_file = root.path().join("zones.json");
        config.sessions.history_file = root.path().join("history.json");
        if let Some(local) = local {
            let file = root.path().join("config.local.toml");
            fs::write(&file, local).unwrap();
            config.local_file = Some(file);
        }
        config.scheduler.bot_directory = root.path().join("bots");
        config.scheduler.map_directory = root.path().join("maps");
        config.scheduler.run_directory = root.path().join("runs");
        config.suites.definition_file = root.path().join("suites.json");
        config.suites.mcp_directory = root.path().join("mcp");
        config.herdr.executable = herdr.executable().to_owned();
        if app {
            fs::write(herdr.path().join("chat-app-mode"), "").unwrap();
            config.herdr.backend = herdr_bot::config::HerdrBackend::App;
            config.herdr.app_executable = herdr.executable().to_owned();
            config.herdr.core_executable = herdr.executable().to_owned();
            // App deployments need neither official TUI state entrypoint.
            let mut catalog: toml::Value = toml::from_str(&fs::read_to_string(&config.tasks.metadata_file).unwrap()).unwrap();
            for extension in catalog["extensions"].as_array_mut().unwrap() {
                if matches!(extension["id"].as_str(), Some("omp-herdr-agent-state" | "pi-herdr-agent-state")) {
                    extension["entrypoint"] = toml::Value::String("not-installed-tui-state.ts".into());
                }
            }
            config.tasks.metadata_file = root.path().join("app-task-options.toml");
            fs::write(&config.tasks.metadata_file, toml::to_string(&catalog).unwrap()).unwrap();
        }
        fs::create_dir(root.path().join("bots")).unwrap();
        fs::create_dir(root.path().join("work")).unwrap();
        fs::create_dir(root.path().join("materials")).unwrap();
        fs::write(
            root.path().join("materials/brief.txt"),
            "Independent source material 731",
        )
        .unwrap();
        let server = TestServer::start(&config).await;
        for (id, dir) in [("work-zone", "work"), ("material-zone", "materials")] {
            post(
                &server,
                "/api/zones",
                json!({"id":id,"path":root.path().join(dir)}),
            )
            .await;
        }
        let mut tasks = Vec::new();
        for (name, role, prompt) in [
            ("entry", "chief", "Chief preset"),
            ("worker", "normal", "Worker preset"),
        ] {
            let chat_name = if app && role == "chief" { "Same chief title" } else { "work {chat.no}" };
            let result=post(&server,"/api/tasks",json!({"name":name,"taskType":role,"chatName":chat_name,"agent":agent,"model":"default","prompt":prompt})).await;
            tasks.push(
                result["tasks"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|t| t["name"] == name)
                    .unwrap()
                    .clone(),
            );
        }
        fs::write(root.path().join("bots/worker.json"),json!({"id":"brief-bot","name":"Brief analyst","when":"Summarize a brief","description":"Use supplied material","input_rule":"Do not invent findings","output_rule":"","task_id":tasks[1]["id"]}).to_string()).unwrap();
        let fixture = Self {
            root,
            herdr,
            config,
            server,
            worker: tasks[1].clone(),
            app_registrations: Default::default(),
        };
        fixture.start_chief("chief-a", &tasks[0]).await;
        if !app {
            fixture.identity("worker-a");
        }
        fixture
    }

    fn is_app(&self) -> bool {
        self.config.herdr.backend == herdr_bot::config::HerdrBackend::App
    }

    async fn start_chief(&self, session_id: &str, task: &Value) -> Value {
        if !self.is_app() {
            self.identity(session_id);
        }
        let preview = post(&self.server, "/api/chats/preview", json!({"zone":"work-zone","taskId":task["id"]})).await;
        let started = body(post_json_over_tcp(self.server.addr(), "/api/chats",
            &json!({"zone":"work-zone","taskId":task["id"],"chatNo":preview["chatNo"]}).to_string()).await, 202);
        let id = started["id"].as_str().unwrap();
        if self.is_app() {
            let tab = self.app_tab(id).await;
            self.app_event(&tab, session_id, "launch_identity").await;
            self.app_event(&tab, session_id, "launch_ready").await;
        }
        let finished = terminal(&self.server, id).await;
        assert_eq!(finished["stage"], "succeeded", "{finished}");
        assert_eq!(finished["chatId"], self.chat(session_id).chat_id);
        finished
    }

    async fn app_tab(&self, id: &str) -> Value {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let view = body(get_over_tcp(self.server.addr(), &format!("/api/chats/{id}")).await, 200);
                if view["stage"] == "initializing" {
                    return common::read_json_lines(&self.herdr.path().join("app-tabs.jsonl"))
                        .into_iter().find(|tab| tab["tab"] == view["tabId"]).expect("created App Tab");
                }
                assert_ne!(view["stage"], "failed", "{view}");
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        }).await.expect("App Chat initializes")
    }

    async fn app_event(&self, tab: &Value, session_id: &str, kind: &str) {
        let argv = &tab["options"]["argv"];
        let native_file = self.root.path().join(format!("{session_id}.jsonl"));
        let file = native_file.is_file().then_some(native_file);
        let addr = self.server.addr();
        let report = json!({"sessionId":session_id,"kind":kind,"data":{
            "launchId":argv[6],"targetId":argv[7],"agentType":argv[8],"cwd":tab["options"]["folder"],"pid":43127,"sessionFile":file
        }});
        let response = post_json_over_tcp(addr, "/api/sessions/events", &report.to_string()).await;
        if kind == "launch_ended" {
            assert_eq!(body(response, 409)["code"], "launch-mismatch");
            return;
        }
        body(response, 200);
        if kind == "launch_ready" {
            let registered = ChatCredentials::register(addr, session_id, json!({
                "launch":{"launchId":argv[6],"targetId":argv[7]},"agentType":argv[8],
                "cwd":tab["options"]["folder"],"pid":43127,"sessionFile":file,"originalWorkspaceId":tab["space"]
            })).await;
            self.app_registrations.lock().unwrap().insert(session_id.to_owned(), registered.clone());
            assert_eq!(registered.event(addr, "heartbeat", None).await.status, 200);
        }
    }
    fn identity(&self, id: &str) {
        let file = self.root.path().join(format!("{id}.jsonl"));
        fs::write(&file,json!({"type":"session","version":3,"id":id,"timestamp":"2026-11-12T00:00:00.000Z","cwd":self.root.path().join("work")}).to_string()+"\n").unwrap();
        self.herdr.set_behavior(
            json!({"native_session":{"source":format!("herdr:{}", self.worker["agent"].as_str().unwrap()),"agent":self.worker["agent"],"kind":"path","value":file}}),
        );
    }
    fn chat(&self, native_id: &str) -> ChatCredentials {
        if let Some(chat) = self.app_registrations.lock().unwrap().get(native_id) {
            return chat.clone();
        }
        self.herdr.chat_registration(native_id)
    }
    async fn admit(&self, native_id: &str) -> ChatCredentials {
        ChatCredentials::register(self.server.addr(), native_id, json!({"cwd":self.root.path().join("work"),"agentType":self.worker["agent"],"business":true})).await
    }
    async fn agent(&self, native_id: &str, path: &str, input: Value) -> HttpResponse {
        agent_post(self.server.addr(), &self.chat(native_id), path, input).await
    }
    async fn agent_ok(&self, native_id: &str, path: &str, input: Value) -> Value {
        body(self.agent(native_id, path, input).await, 200)
    }
    async fn restore(&self, native_id: &str, previous: &ChatCredentials) -> ChatCredentials {
        let agent = self.worker["agent"].as_str().unwrap();
        self.identity(native_id);
        let result = post(&self.server, "/api/chats/resume", previous.selection(native_id, agent)).await;
        assert_eq!(result["outcome"], "restored", "{result}");
        let restored = self.chat(native_id);
        assert_eq!(restored.chat_id, previous.chat_id);
        assert!(restored.token != previous.token);
        restored
    }
    fn request(&self) -> Value {
        json!({"chatId":self.chat("chief-a").chat_id,"botId":"brief-bot","zoneId":"work-zone","input":"Summarize only the supplied brief; do not publish.","materials":[{"id":"brief","zoneId":"material-zone","path":"brief.txt"}]})
    }
    async fn preview(&self) -> Value {
        body(self.agent("chief-a", "/api/chief/delegations/preview", self.request()).await, 200)
    }
    async fn hide_bot(&self, id: &str) {
        let draft = post(&self.server, "/api/scheduler/bots/edit", json!({"id":id})).await;
        let mut content = draft["content"].clone();
        content["visible"] = json!(false);
        let saved = post(&self.server, "/api/scheduler/bots/save", json!({"id":id,"content":content.to_string(),"revision":draft["revision"]})).await;
        assert_eq!(saved["visible"], false);
    }
}

#[tokio::test]
async fn chief_discovery_and_delegation_respect_current_bot_visibility() {
    let f = Fixture::new().await;
    let addr = f.server.addr();
    let chief = f.chat("chief-a");
    let planner = f.admit("planner").await;
    let chief_route = "/api/agent/scheduler/bots";
    let full_route = "/api/scheduler/bots";
    let before = f.herdr.calls().len();
    let catalog = body(chief.request(addr, "GET", chief_route, None).await, 200);
    assert_eq!(catalog["bots"][0]["id"], "brief-bot");
    assert_eq!(catalog["bots"][0]["visible"], true);
    assert_eq!(body(planner.request(addr, "GET", chief_route, None).await, 409)["code"], "chief-not-current");
    let preview = f.preview().await;
    assert_eq!(preview["facts"]["bot"]["visible"], true);

    let spare = json!({"name":"Spare capability","when":"","description":"","input_rule":"","output_rule":"","task_id":f.worker["id"]});
    post(&f.server, "/api/scheduler/bots/save", json!({"id":"spare-bot","content":spare.to_string(),"revision":null})).await;
    f.hide_bot("brief-bot").await;
    let catalog = body(chief.request(addr, "GET", chief_route, None).await, 200);
    let bots = catalog["bots"].as_array().unwrap();
    assert_eq!(bots.len(), 1);
    assert_eq!(bots[0]["id"], "spare-bot");
    let full = body(get_over_tcp(addr, full_route).await, 200);
    let bots = full["bots"].as_array().unwrap();
    assert_eq!(bots.len(), 2);
    assert!(bots.iter().any(|bot| bot["id"] == "brief-bot" && bot["visible"] == false));
    assert_eq!(body(planner.request(addr, "GET", full_route, None).await, 200), full);

    let hidden = f.agent("chief-a", "/api/chief/delegations/preview", f.request()).await;
    assert_eq!(body(hidden, 409)["code"], "delegation-bot-hidden");
    let commit = f.agent("chief-a", "/api/chief/delegations", json!({"previewId":preview["previewId"]})).await;
    assert_eq!(body(commit, 409)["code"], "delegation-preview-stale");
    let id = preview["previewId"].as_str().unwrap();
    body(get_over_tcp(addr, &format!("/api/chief/delegations/{id}")).await, 404);
    assert_eq!(f.herdr.calls().len(), before, "a hidden Bot must not launch");
}

// The preview is the approved S2 public boundary for explicit business facts.
// Missing/escaped material, empty input and wrong target roles must not be
// "helpfully" substituted with a guessed file, Task, zone or another Bot.
#[tokio::test]
async fn preview_rejects_incomplete_or_invalid_business_targets_and_materials() {
    let f = Fixture::new().await;
    let before = f.herdr.calls().len();
    for change in [
        "empty-input",
        "missing-zone",
        "missing-bot",
        "duplicate-material",
        "escaped-material",
        "missing-material",
    ] {
        let mut request = f.request();
        match change {
            "empty-input" => request["input"] = json!("  "),
            "missing-zone" => request["zoneId"] = json!("not-registered"),
            "missing-bot" => request["botId"] = json!("not-defined"),
            "duplicate-material" => {
                let duplicate = request["materials"][0].clone();
                request["materials"].as_array_mut().unwrap().push(duplicate);
            }
            "escaped-material" => request["materials"][0]["path"] = json!("../work/secret.txt"),
            _ => request["materials"][0]["path"] = json!("missing.txt"),
        }
        let response = f.agent("chief-a", "/api/chief/delegations/preview", request)
        .await;
        assert!(response.status >= 400, "{change}: {}", response.body);
    }
    for output_rule in [Value::Null, json!([["id"]]), json!([{"id":"name","path":"ignored"}])] {
        let mut request = f.request();
        request["outputRule"] = output_rule;
        let response = f.agent("chief-a", "/api/chief/delegations/preview", request).await;
        assert_eq!(body(response, 400)["code"], "invalid-request");
    }
    for output_rule in [json!([{"id":"  "}]), json!([{"id":"same"},{"id":"same"}])] {
        let mut request = f.request();
        request["outputRule"] = output_rule;
        let response = f.agent("chief-a", "/api/chief/delegations/preview", request).await;
        assert_eq!(body(response, 409)["code"], "invalid-output-id");
    }
    for role in ["manager", "chief"] {
        let mut task = f.worker.clone();
        task.as_object_mut().unwrap().remove("id");
        task["taskType"] = json!(role);
        body(
            common::request_json_over_tcp(
                f.server.addr(),
                "PUT",
                &format!("/api/tasks/{}", f.worker["id"].as_str().unwrap()),
                Some(&task.to_string()),
            )
            .await,
            200,
        );
        let response = f.agent("chief-a", "/api/chief/delegations/preview", f.request())
        .await;
        assert_eq!(body(response, 409)["code"], "delegation-task-role");
    }
    fs::write(f.root.path().join("bots/worker.json"),json!({"id":"brief-bot","name":"Map only","when":"Flow","description":"Flow","input_rule":"Flow","output_rule":"","map_file":"flow.json"}).to_string()).unwrap();
    let response = f.agent("chief-a", "/api/chief/delegations/preview", f.request())
    .await;
    assert!(
        response.status >= 400,
        "Map Bot cannot silently become a Task dispatch"
    );
    fs::create_dir(f.root.path().join("scripts")).unwrap();
    fs::write(f.root.path().join("scripts/direct.ts"), "throw new Error('must not be started by chief');").unwrap();
    fs::write(f.root.path().join("bots/worker.json"), json!({"id":"brief-bot","name":"Script only","when":"","description":"","input_rule":"","output_rule":"","script":"direct.ts"}).to_string()).unwrap();
    let response = f.agent("chief-a", "/api/chief/delegations/preview", f.request()).await;
    assert!(response.status >= 400, "chief cannot delegate a script: {}", response.body);
    assert_eq!(serde_json::from_str::<Value>(&response.body).unwrap()["code"], "bot-target-required");
    assert_eq!(f.herdr.calls().len(), before);
}

// A malformed official native reference is a concrete adapter failure, not an
// absent identity to poll. Keep its original category instead of swallowing it
// for the 30-second identity budget and eventually claiming a generic timeout.
#[tokio::test]
async fn malformed_native_reference_preserves_failure_without_repeated_identity_commands() {
    let f = Fixture::new().await;
    let preview = f.preview().await;
    f.herdr.set_behavior(json!({"native_session":{"source":"herdr:pi","agent":"omp","kind":"id","value":"not-a-pi-chat"}}));
    let before = f
        .herdr
        .calls()
        .iter()
        .filter(|call| call["kind"] == "agent_get")
        .count();
    let accepted = body(
        f.agent("chief-a", "/api/chief/delegations", json!({"previewId":preview["previewId"]}))
        .await,
        202,
    );
    let observed = tokio::time::timeout(
        Duration::from_secs(5),
        terminal(&f.server, accepted["id"].as_str().unwrap()),
    )
    .await;
    if observed.is_err() {
        // Release the owned creation cleanly even on the old looping violation;
        // then assert the original bounded observation, not this cleanup result.
        f.identity("worker-a");
        terminal(&f.server, accepted["id"].as_str().unwrap()).await;
    }
    let view = observed.expect("malformed reference must return its concrete failure promptly");
    assert_eq!(view["stage"], "failed");
    assert_eq!(view["failure"]["code"], "herdr-unexpected-response");
    assert!(
        view["failure"]["message"]
            .as_str()
            .unwrap()
            .contains("native reference agent/source does not match")
    );
    assert_eq!(
        f.herdr
            .calls()
            .iter()
            .filter(|call| call["kind"] == "agent_get")
            .count()
            - before,
            1,
        "no repeated command after concrete identity failure"
    );
}

// A managed standalone launch cannot claim protected scope in a chief group.
// A new, explicitly business-scoped re-entry may use the original claim.
#[tokio::test]
async fn session_identity_fork_groups_managed_conflict_preserves_chief_for_manual_reentry() {
    let f = Fixture::with_host(true, "pi").await;
    let addr = f.server.addr();
    let chief = f.chat("chief-a");
    let claim = body(get_over_tcp(addr, "/api/chief").await, 200)["current"].clone();
    assert_eq!(chief.event(addr, "unregister", None).await.status, 200);
    let preview = post(&f.server, "/api/chats/preview", json!({"zone":"work-zone","taskId":f.worker["id"]})).await;
    let accepted = body(post_json_over_tcp(addr, "/api/chats", &json!({
        "zone":"work-zone","taskId":f.worker["id"],"chatNo":preview["chatNo"],"input":"must not be sent"
    }).to_string()).await, 202);
    let id = accepted["id"].as_str().unwrap();
    let tab = f.app_tab(id).await;
    f.app_event(&tab, "conflicting-fork", "launch_identity").await;
    let argv = &tab["options"]["argv"];
    let fork = json!([{"kind":"fork","sessionId":"conflicting-fork","parentSessionId":"chief-a"}]);
    let registration = json!({"sessionId":"conflicting-fork","kind":"register","data":{
        "launch":{"launchId":argv[6],"targetId":argv[7]},"agentType":"pi","cwd":tab["options"]["folder"],
        "pid":43127,"forkSources":fork,"business":true
    }});
    let response = post_json_over_tcp(addr, "/api/sessions/events", &registration.to_string()).await;
    assert_eq!(response.status, 409, "conflicting role must not receive registration credentials");
    let denied = body(response, 409);
    assert_eq!(denied["code"], "chat-role-conflict");
    assert!(denied.get("token").is_none());
    let failed = terminal(&f.server, id).await;
    assert_eq!(failed["failure"]["code"], "chat-role-conflict");
    assert!(failed.get("chatId").is_none());
    assert_eq!(failed["inputSubmitted"], false);
    assert_eq!(body(get_over_tcp(addr, "/api/chief").await, 200)["current"], claim);

    let manual = ChatCredentials::register(addr, "conflicting-fork", json!({
        "cwd":f.root.path().join("work"),"agentType":"pi","forkSources":fork,"business":true
    })).await;
    assert_eq!(manual.chat_id, chief.chat_id);
    let qualified = body(agent_post(addr, &manual, "/api/chief/qualify", json!({})).await, 200);
    assert_eq!(qualified["current"], claim);
    assert_eq!(common::read_json_lines(&f.herdr.path().join("submitted.jsonl")).len(), 1);
}

// Distinguish a refused submission from an unreadable response after write.
#[tokio::test]
async fn startup_failures_keep_real_association_and_uncertain_submission_feedback() {
    for fault in [
        "fail_agent_start",
        "fail_prompt",
        "invalid_prompt_response",
        "wrong-cwd",
        "history-write",
    ] {
        let f = Fixture::new().await;
        let preview = f.preview().await;
        let mut behavior: Value = serde_json::from_str(
            &fs::read_to_string(f.herdr.path().join("behavior.json")).unwrap(),
        )
        .unwrap();
        if fault == "wrong-cwd" {
            behavior["native_cwd"] = json!(f.root.path().join("materials"));
        } else if fault == "history-write" {
            behavior["manual_launch_events"] = json!(true);
        } else {
            behavior[fault] = json!(true);
        }
        f.herdr.set_behavior(behavior);
        let _block = (fault == "history-write")
            .then(|| common::HistoryWriteBlock::new(&f.config.sessions.history_file));
        let before = common::read_json_lines(&f.herdr.path().join("submitted.jsonl")).len();
        let accepted = body(
            f.agent("chief-a", "/api/chief/delegations", json!({"previewId":preview["previewId"]}))
            .await,
            202,
        );
        let id = accepted["id"].as_str().unwrap();
        if fault == "history-write" {
            tokio::time::timeout(Duration::from_secs(5), async { loop {
                let view = body(get_over_tcp(f.server.addr(), &format!("/api/chats/{id}")).await, 200);
                if view["stage"] == "initializing" { break; }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }}).await.unwrap();
            common::report_history_write_failure(f.server.addr(), &f.herdr, "pi", f.root.path().join("work").to_str().unwrap(), "worker-a").await;
            let record = body(get_over_tcp(f.server.addr(), &format!("/api/chief/delegations/{id}")).await, 200);
            assert!(record.get("chatId").is_none(), "failed persistence cannot associate a sender");
            assert_eq!(record["creation"]["inputSubmitted"], false);
            assert_eq!(common::read_json_lines(&f.herdr.path().join("submitted.jsonl")).len(), before);
            continue;
        }
        let view = terminal(&f.server, id).await;
        assert_eq!(view["stage"], "failed", "{fault}: {view}");
        assert_eq!(view["inputSubmitted"], false);
        let record = body(
            get_over_tcp(f.server.addr(), &format!("/api/chief/delegations/{id}")).await,
            200,
        );
        assert_eq!(
            record["creation"]["failure"], view["failure"],
            "{fault}: failure remains recoverable"
        );
        let submits =
            common::read_json_lines(&f.herdr.path().join("submitted.jsonl")).len() - before;
        if fault == "invalid_prompt_response" {
            assert_eq!(
                submits, 1,
                "the real adapter must preserve an accepted external effect"
            );
            assert_eq!(view["failure"]["code"], "herdr-unexpected-response");
            assert!(
                view["failure"]["message"]
                    .as_str()
                    .unwrap()
                    .contains("不能据此断定未发送")
            );
        } else {
            assert_eq!(submits, 0, "{fault}: no business input accepted");
        }
        if matches!(fault, "fail_prompt" | "invalid_prompt_response") {
            assert_eq!(record["chatId"], f.chat("worker-a").chat_id);
        } else {
            assert!(
                record.get("chatId").is_none(),
                "{fault}: no invented sender identity"
            );
        }
    }
}

// S1/P23/P37: public dispatch and history, plus the selected host's terminal
// boundary. The gate holds the first real business input: absent or late
// history/provenance fails the public reads, and argv prefill fails independently.
#[tokio::test]
async fn sender_is_durable_before_external_input_is_accepted() {
    for (app, agent) in [(true, "omp"), (true, "pi"), (false, "omp"), (false, "pi")] {
        let f = Fixture::with_host(app, agent).await;
        let current = body(get_over_tcp(f.server.addr(), "/api/chief").await, 200);
        assert_eq!(current["current"]["chatId"], f.chat("chief-a").chat_id);
        assert_eq!(current["current"]["phase"], "registered");
        let before = f.herdr.calls().len();
        let unrelated = f.admit("unrelated-chat").await;
        let denied = body(agent_post(f.server.addr(), &unrelated, "/api/chief/delegations/preview", f.request()).await, 409);
        assert_eq!(denied["code"], "chief-not-current");
        let preview = f.preview().await;
        assert_eq!(f.herdr.calls().len(), before, "preview/denial must not launch work");
        assert_eq!(preview["facts"]["bot"]["id"], "brief-bot");
        assert_eq!(preview["facts"]["task"]["id"], f.worker["id"]);
        let literal = "Summarize only the supplied brief; do not publish.";
        let prompt = preview["facts"]["prompt"].as_str().unwrap();
        assert!(prompt.starts_with(&format!("Worker preset\n\n{literal}\n\n")));
        let release = f.root.path().join("release-prompt");
        let settings = f.herdr.path().join("behavior.json");
        let mut behavior = if app { json!({}) } else { serde_json::from_slice(&fs::read(&settings).unwrap()).unwrap() };
        behavior["prompt_gate"] = json!({"wait_for_file":release,"timeout_ms":10000});
        f.herdr.set_behavior(behavior);
        let accepted = body(f.agent("chief-a", "/api/chief/delegations", json!({"previewId":preview["previewId"]})).await, 202);
        let id = accepted["id"].as_str().unwrap();
        let app_tab = if app {
            let tab = f.app_tab(id).await;
            assert_eq!(tab["space"], "space-default");
            assert!(tab["options"].get("task").is_none());
            assert!(!tab["options"]["argv"].to_string().contains(literal));
            assert!(!tab["options"]["argv"].to_string().contains("not-installed-tui-state"));
            f.app_event(&tab, "worker-a", "launch_identity").await;
            assert_eq!(common::read_json_lines(&f.herdr.path().join("submitted.jsonl")).len(), 1);
            f.app_event(&tab, "worker-a", "launch_ready").await;
            Some(tab)
        } else { None };
        let sent_kind = if app { "core_send" } else { "agent_prompt" };
        let observed = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(call) = f.herdr.calls().into_iter().find(|call| call["kind"] == sent_kind && call["text"] == prompt) {
                    let sender = f.chat("worker-a");
                    let record = get_over_tcp(f.server.addr(), &format!("/api/chief/delegations?chatId={}", sender.chat_id)).await;
                    let history = get_over_tcp(f.server.addr(), "/api/chats/history").await;
                    // Compare the public and persisted source Task before input.
                    let persisted = fs::read(&f.config.sessions.history_file);
                    return (call, record, history, persisted);
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        }).await;
        let submitted_before_release = common::read_json_lines(&f.herdr.path().join("submitted.jsonl")).len();
        fs::write(&release, "release owned external process").unwrap();
        let (call, record, history, persisted) = observed.expect("selected host must reach the input gate");
        let finished = terminal(&f.server, id).await;
        assert_eq!(finished["stage"], "succeeded", "{finished}");
        assert_eq!(finished["inputSubmitted"], true);
        assert_eq!(submitted_before_release, 1, "only the chief input was accepted before release");
        let record = body(record, 200);
        assert_eq!(record["delegations"][0]["id"], id);
        let sender = f.chat("worker-a");
        assert_eq!(record["delegations"][0]["chatId"], sender.chat_id);
        assert_eq!(record["delegations"][0]["facts"], preview["facts"]);
        let history = body(history, 200);
        let worker = history["sessions"].as_array().unwrap().iter().find(|chat| chat["chatId"] == sender.chat_id).expect("worker history must be public before input");
        let worker = worker["records"].as_array().unwrap().iter().find(|record| record["sessionId"] == "worker-a" && record["agentType"] == agent).unwrap();
        let persisted: Value = serde_json::from_slice(&persisted.unwrap()).unwrap();
        let stored_worker = persisted["sessions"].as_array().unwrap().iter().find(|record| record["sessionId"] == "worker-a" && record["chatId"] == sender.chat_id).expect("worker history on disk before input");
        assert_eq!(stored_worker["sourceTaskId"], f.worker["id"]);
        assert_eq!(worker["sourceTaskId"], f.worker["id"]);
        assert!(common::same_path(std::path::Path::new(worker["cwd"].as_str().unwrap()), &f.root.path().join("work")));
        if let Some(tab) = app_tab {
            assert_eq!(call["terminal"], tab["terminal"]);
            assert_eq!(finished["tabId"], tab["tab"]);
            assert_eq!(worker["originalWorkspaceId"], "space-default");
        } else {
            let starts = common::read_json_lines(&f.herdr.path().join("started.jsonl"));
            assert_eq!(call["target"], starts[1]["name"]);
            assert_eq!(finished["paneId"], starts[1]["pane_id"]);
            let invocations = common::read_json_lines(&f.herdr.path().join("invocations.jsonl"));
            assert!(invocations.iter().filter(|row| row["argv"][1] == "create" || row["argv"][1] == "start")
                .all(|row| !row["argv"].to_string().contains(literal)));
        }
        let submitted = common::read_json_lines(&f.herdr.path().join("submitted.jsonl"));
        assert_eq!(submitted.len(), 2);
        assert_eq!(submitted[1]["text"], prompt);
    }
}

#[tokio::test]
async fn initial_association_storage_failure_rejects_without_any_external_launch() {
    let f = Fixture::new().await;
    let preview = f.preview().await;
    let _block = common::HistoryWriteBlock::new(
        &f.config
            .sessions
            .history_file
            .with_extension("delegations.json"),
    );
    let before = f.herdr.calls().len();
    let rejected = body(
        f.agent("chief-a", "/api/chief/delegations", json!({"previewId":preview["previewId"]}))
        .await,
        500,
    );
    assert_eq!(rejected["code"], "delegation-storage-failed");
    assert_eq!(
        f.herdr.calls().len(),
        before,
        "a failed durable reservation never starts a Chat"
    );
}

// Existing authority is the independent source: removing chief-a and launching
// chief-b revokes old operations, even if an old preview remains in memory.
// The real qualifier stays on the path; no internal authority double is used.
#[tokio::test]
async fn revoked_chief_and_forged_payload_cannot_execute_a_saved_preview() {
    let f = Fixture::new().await;
    let preview = f.preview().await;
    let current = body(get_over_tcp(f.server.addr(), "/api/chief").await, 200);
    post(
        &f.server,
        "/api/chief/release",
        json!({"claimId":current["current"]["claimId"]}),
    )
    .await;
    f.identity("chief-b");
    let tasks = body(get_over_tcp(f.server.addr(), "/api/tasks").await, 200);
    let chief = tasks["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|task| task["taskType"] == "chief")
        .unwrap();
    let name = post(
        &f.server,
        "/api/chats/preview",
        json!({"zone":"work-zone","taskId":chief["id"]}),
    )
    .await;
    let started = body(
        post_json_over_tcp(
            f.server.addr(),
            "/api/chats",
            &json!({"zone":"work-zone","taskId":chief["id"],"chatNo":name["chatNo"]}).to_string(),
        )
        .await,
        202,
    );
    assert_eq!(
        terminal(&f.server, started["id"].as_str().unwrap()).await["stage"],
        "succeeded"
    );
    let unrelated = f.admit("unrelated-chat").await;
    let before = f.herdr.calls().len();
    let old_preview = body(f.agent("chief-a", "/api/chief/delegations/preview", f.request()).await, 409);
    assert_eq!(old_preview["code"], "chief-not-current");
    for credentials in [f.chat("chief-a"), f.chat("chief-b"), unrelated] {
        let denied = body(agent_post(f.server.addr(), &credentials, "/api/chief/delegations", json!({"previewId":preview["previewId"]})).await, 409);
        assert_eq!(denied["code"], "chief-not-current");
    }
    let fresh = body(f.agent("chief-b", "/api/chief/delegations/preview", f.request()).await, 200);
    body(f.agent("chief-b", "/api/chief/delegations", json!({"previewId":fresh["previewId"],"input":"unapproved replacement"})).await, 400);
    assert_eq!(
        f.herdr.calls().len(),
        before,
        "rejected calls never reach Herdr"
    );
}

// Independent outcome: approval covers the actual target and location, not only
// stable IDs. A plausible violation caches the old preview yet launches after a
// Bot retarget, Task edit or zone rebind. Observe rejection with no Herdr effect.
#[tokio::test]
async fn approval_rejects_changed_bot_task_or_zone_semantics_before_external_effects() {
    for change in ["bot", "task", "zone", "material-zone"] {
        let f = Fixture::new().await;
        let preview = f.preview().await;
        match change {
            "bot" => {
                let changed=post(&f.server,"/api/tasks",json!({"name":"different work","chatName":"different {chat.no}","agent":"pi","model":"default","prompt":"Different business"})).await;
                let task = changed["tasks"].as_array().unwrap().last().unwrap();
                let mut bot: Value = serde_json::from_str(
                    &fs::read_to_string(f.root.path().join("bots/worker.json")).unwrap(),
                )
                .unwrap();
                bot["task_id"] = task["id"].clone();
                fs::write(f.root.path().join("bots/worker.json"), bot.to_string()).unwrap();
            }
            "task" => {
                let mut task = f.worker.clone();
                task.as_object_mut().unwrap().remove("id");
                task["prompt"] = json!("Changed fixed instruction, not approved");
                body(
                    common::request_json_over_tcp(
                        f.server.addr(),
                        "PUT",
                        &format!("/api/tasks/{}", f.worker["id"].as_str().unwrap()),
                        Some(&task.to_string()),
                    )
                    .await,
                    200,
                );
            }
            _ => {
                let zone = if change == "zone" {
                    "work-zone"
                } else {
                    "material-zone"
                };
                fs::create_dir(f.root.path().join("changed location")).unwrap();
                fs::write(
                    f.root.path().join("changed location/brief.txt"),
                    "different material",
                )
                .unwrap();
                body(
                    common::request_json_over_tcp(
                        f.server.addr(),
                        "PUT",
                        "/api/zones",
                        Some(
                            &json!({"id":zone,"path":f.root.path().join("changed location")})
                                .to_string(),
                        ),
                    )
                    .await,
                    200,
                );
            }
        }
        let before = f.herdr.calls().len();
        let rejected = body(
            f.agent("chief-a", "/api/chief/delegations", json!({"previewId":preview["previewId"]}))
            .await,
            409,
        );
        assert_eq!(
            rejected["code"], "delegation-preview-stale",
            "{change}: {rejected}"
        );
        assert_eq!(
            f.herdr.calls().len(),
            before,
            "{change}: approval drift must not launch old or new work"
        );
    }
}

// Approved seam: S2 HTTP preview/commit/read and the external Herdr effect.
// Independent outcome: ticket 08 requires the explicitly named Bot, input, cwd,
// material and real native identity, with no fabricated Run or business completion.
// Plausible violation: reuse ordinary launch but lose provenance, change input,
// or return before associating the actual Chat. The worker never reports completion.
#[tokio::test]
async fn task_bot_launches_independent_chat_with_previewed_input_and_durable_sender_identity() {
    let f = Fixture::new().await;
    let before = f.herdr.calls().len();
    let mut request = f.request();
    request["outputRule"] = json!([]);
    let empty = body(f.agent("chief-a", "/api/chief/delegations/preview", request.clone()).await, 200);
    assert!(empty["facts"]["request"].get("outputRule").is_none());
    assert_eq!(empty["facts"]["businessInputs"], json!({
        "userInput":"Summarize only the supplied brief; do not publish.",
        "materials":[{"id":"brief","zoneId":"material-zone","path":"brief.txt"}]
    }));
    request["outputRule"] = json!([{"id":"brief-result"}]);
    let unconfirmed = body(f.agent("chief-a", "/api/chief/delegations/preview", request.clone()).await, 200);
    let unconfirmed_id = unconfirmed["previewId"].as_str().unwrap();
    let override_attempt = json!({"previewId":unconfirmed_id,"outputRule":[{"id":"unapproved"}]});
    body(f.agent("chief-a", "/api/chief/delegations", override_attempt).await, 400);
    let cancelled = json!({"previewId":unconfirmed_id,"confirmed":false});
    body(f.agent("chief-a", "/api/chief/delegations", cancelled).await, 400);
    body(get_over_tcp(f.server.addr(), &format!("/api/chief/delegations/{unconfirmed_id}")).await, 404);
    let preview = body(f.agent("chief-a", "/api/chief/delegations/preview", request.clone()).await, 200);
    assert_eq!(f.herdr.calls().len(), before, "preview or cancellation cannot launch work");
    let facts = &preview["facts"];
    assert_eq!(facts["request"], request);
    assert_eq!(facts["businessInputs"]["outputRule"], json!([{"id":"brief-result"}]));
    assert_eq!(facts["bot"]["id"], "brief-bot");
    assert_eq!(facts["task"]["id"], f.worker["id"]);
    assert!(common::same_path(
        std::path::Path::new(facts["cwd"].as_str().unwrap()),
        &f.root.path().join("work")
    ));
    assert_eq!(facts["materials"][0]["id"], "brief");
    assert!(common::same_path(
        std::path::Path::new(facts["materials"][0]["path"].as_str().unwrap()),
        &f.root.path().join("materials/brief.txt")
    ));
    let prompt = facts["prompt"].as_str().unwrap();
    assert!(
        prompt
            .starts_with("Worker preset\n\nSummarize only the supplied brief; do not publish.\n\n")
    );
    assert!(
        prompt.contains("brief-bot") && prompt.contains(&f.chat("chief-a").chat_id) && prompt.contains("brief.txt")
    );
    let output_section = "[Requested file outputs]\n[{\"id\":\"brief-result\"}]\n[/Requested file outputs]";
    assert!(prompt.contains(output_section), "{prompt}");
    assert!(prompt.contains("正式交付时按本次要求交接文件成果；Map 的公开文件成果取自已完成 Run。"));
    let accepted = body(
        f.agent("chief-a", "/api/chief/delegations", json!({"previewId":preview["previewId"]}))
        .await,
        202,
    );
    let id = accepted["id"].as_str().unwrap();
    let creation = terminal(&f.server, id).await;
    assert_eq!(creation["stage"], "succeeded", "{creation}");
    assert_eq!(creation["inputSubmitted"], true);
    assert!(creation.get("runId").is_none() && creation.get("executionId").is_none());
    let submitted = common::read_json_lines(&f.herdr.path().join("submitted.jsonl"));
    assert_eq!(
        submitted.last().unwrap()["text"],
        facts["prompt"],
        "only the full previewed payload may be sent"
    );
    let tabs = f.herdr.tabs();
    assert!(common::same_path(
        std::path::Path::new(tabs.last().unwrap()["cwd"].as_str().unwrap()),
        &f.root.path().join("work")
    ));
    let record = body(
        get_over_tcp(f.server.addr(), &format!("/api/chief/delegations/{id}")).await,
        200,
    );
    assert_eq!(record["chatId"], f.chat("worker-a").chat_id);
    assert_eq!(record["facts"], *facts);
    assert_eq!(record["creation"]["stage"], "succeeded");
    assert!(
        record.get("businessCompleted").is_none(),
        "startup does not observe a business outcome"
    );
    f.identity("worker-b");
    let ordinary = post(
        &f.server,
        "/api/chats/preview",
        json!({"zone":"work-zone","taskId":f.worker["id"]}),
    )
    .await;
    let ordinary=body(post_json_over_tcp(f.server.addr(),"/api/chats",&json!({"zone":"work-zone","taskId":f.worker["id"],"chatNo":ordinary["chatNo"],"input":"Separate ordinary work"}).to_string()).await,202);
    assert_eq!(
        terminal(&f.server, ordinary["id"].as_str().unwrap()).await["stage"],
        "succeeded"
    );
    let ordinary_chat = f.chat("worker-b");
    let history = body(get_over_tcp(f.server.addr(), "/api/chats/history").await, 200);
    assert!(history["sessions"].as_array().unwrap().iter().any(|chat| chat["chatId"] == ordinary_chat.chat_id
        && chat["records"].as_array().unwrap().iter().any(|record| record["sessionId"] == "worker-b")));
    let unrelated = body(get_over_tcp(f.server.addr(), &format!("/api/chief/delegations?chatId={}", ordinary_chat.chat_id)).await, 200);
    assert_eq!(
        unrelated["delegations"],
        json!([]),
        "an actual same-Task Chat has no delegation"
    );
    // New backend instance re-reads real storage; Resume must retain the native
    // sender without creating another delegation or replaying business input.
    let sender = f.chat("worker-a");
    f.identity("worker-a");
    drop(f.server);
    let recovered = TestServer::start(&f.config).await;
    let prompts_before = f
        .herdr
        .calls()
        .iter()
        .filter(|call| call["kind"] == "agent_prompt")
        .count();
    let resumed = post(
        &recovered,
        "/api/chats/resume",
        sender.selection("worker-a", "pi"),
    )
    .await;
    assert_eq!(resumed["outcome"], "restored", "{resumed}");
    assert_eq!(f.herdr.chat_registration("worker-a").chat_id, sender.chat_id);
    assert_eq!(
        f.herdr
            .calls()
            .iter()
            .filter(|call| call["kind"] == "agent_prompt")
            .count(),
        prompts_before,
        "Resume does not replay initial input"
    );
    let after = body(
        get_over_tcp(
            recovered.addr(),
            &format!("/api/chief/delegations?chatId={}", sender.chat_id),
        )
        .await,
        200,
    );
    assert_eq!(
        after["delegations"],
        json!([record]),
        "association survives backend replacement and actual Resume"
    );
    let mut legacy = record;
    legacy["facts"].as_object_mut().unwrap().remove("businessInputs");
    fs::write(
        f.config.sessions.history_file.with_extension("delegations.json"),
        json!([legacy]).to_string(),
    ).unwrap();
    let legacy_readback = body(get_over_tcp(recovered.addr(), &format!("/api/chief/delegations/{id}")).await, 200);
    assert_eq!(legacy_readback, legacy);
}
