use common::{ChatCredentials, HerdrFixture, HttpResponse, OpenJsonRequest, TempDir, TestServer, get_over_tcp, post_json_over_tcp};

async fn agent_post(addr: std::net::SocketAddr, chat: &ChatCredentials, path: &str, mut input: Value) -> HttpResponse {
    input["chatId"] = json!(chat.chat_id);
    chat.request(addr, "POST", path, Some(&input.to_string())).await
}

async fn agent_open(addr: std::net::SocketAddr, chat: &ChatCredentials, path: &str, mut input: Value) -> OpenJsonRequest {
    input["chatId"] = json!(chat.chat_id);
    OpenJsonRequest::submit_authenticated(addr, path, &input.to_string(), chat).await
}
use serde_json::{Value, json};
use std::{fs, time::Duration};

// Callers state their scenario's declaration explicitly; dispatch and complete
// never manufacture a report on behalf of a node.
async fn submit_report(s: &Scenario, identity: &str, body: &str, can_complete: bool) -> Value {
    let response = s.agent(identity, "/api/workflow/node/report", json!({"body":body,"canComplete":can_complete})).await;
    assert_eq!(response.status, 200, "{}", response.body);
    serde_json::from_str::<Value>(&response.body).unwrap()["report"].clone()
}

// Explicit fixture action: never called by report/dispatch on a node's behalf.
async fn approve_execution(s: &Scenario, identity: &str) {
    let context = s.agent(identity, "/api/workflow/node/context", json!({})).await;
    assert_eq!(context.status, 200, "{}", context.body);
    let context: Value = serde_json::from_str(&context.body).unwrap();
    let response = s.agent(identity, "/api/workflow/node/approve", json!({"executionId":context["executionId"],"source":if context["autoApproved"] == true {"auto"} else {"manual"}})).await;
    assert_eq!(response.status, 200, "{}", response.body);
}

struct Scenario {
    data: TempDir,
    herdr: HerdrFixture,
    config: herdr_bot::Config,
    server: TestServer,
    app: axum::Router,
    zone: String,
    manager_task: String,
    prepared_fixtures: std::sync::Mutex<std::collections::BTreeSet<String>>,
}
impl Scenario {
    async fn new() -> Self {
        Self::with_collect_wait(5400).await
    }
    async fn without_output_contract() -> Self {
        let scenario = Self::new().await;
        let path = scenario.config.scheduler.map_directory.join("work.json");
        let mut map: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        for node in map["nodes"].as_object_mut().unwrap().values_mut() {
            node["output_rule"] = json!([]);
        }
        fs::write(path, map.to_string()).unwrap();
        scenario
    }
    async fn with_collect_wait(seconds: u64) -> Self {
        Self::with_settings(seconds, None).await
    }
    async fn with_settings(seconds: u64, proxy: Option<String>) -> Self {
        Self::configure(seconds, |mut config, _| {
            config.proxy = proxy;
            config
        }).await
    }

    async fn with_local(local: &str) -> Self {
        Self::configure(5400, |config, directory| common::load_local_config(config, directory, local)).await
    }

    async fn configure(seconds: u64, setup: impl FnOnce(herdr_bot::Config, &std::path::Path) -> herdr_bot::Config) -> Self {
        let data = TempDir::new("dispatch records");
        let herdr = HerdrFixture::new("dispatch external");
        let fixtures = common::repo_fixtures_dir();
        let mut config = common::config(&fixtures.join("operations/success.bat"), &fixtures.join("operations"));
        config.data_directory = data.path().join("data");
        config.sessions.history_file = data.path().join("session-history.json");
        // The controlled host acknowledges startup but has no periodic heartbeat loop.
        config.sessions.online_timeout_seconds = herdr_bot::config::SessionWindowSeconds::new(120).unwrap();
        config.tasks.storage_file = data.path().join("tasks.json");
        let mut catalog: toml::Value = toml::from_str(&fs::read_to_string(&config.tasks.metadata_file).unwrap()).unwrap();
        for entry in catalog["extensions"].as_array_mut().unwrap() {
            let path = data.path().join(format!("{}.ts", entry["id"].as_str().unwrap()));
            fs::write(&path, "export default function () {}\n").unwrap();
            entry["entrypoint"] = toml::Value::String(path.to_string_lossy().into_owned());
        }
        config.tasks.metadata_file = data.path().join("options.toml");
        fs::write(&config.tasks.metadata_file, toml::to_string(&catalog).unwrap()).unwrap();
        config.zones.registry_file = data.path().join("zones.json");
        config.scheduler.map_directory = data.path().join("maps");
        config.scheduler.bot_directory = data.path().join("bots");
        config.scheduler.run_directory = data.path().join("runs");
        config.scheduler.collect_wait_seconds = herdr_bot::config::CollectWaitSeconds::new(seconds).unwrap();
        config.scheduler.run_instructions = std::path::absolute(fixtures.parent().unwrap().join("meta-data/docs/workflow-runtime.md")).unwrap();
        config.herdr.executable = herdr.executable().to_owned();
        herdr.set_workspaces(json!([{"workspace_id":"w-manager","label":data.path().file_name().unwrap().to_str().unwrap()}]));
        herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":"manager-05"},"native_cwd":data.path()}));
        fs::create_dir_all(&config.scheduler.map_directory).unwrap();
        fs::create_dir_all(&config.scheduler.bot_directory).unwrap();
        common::install_bot_scripts(&config.scheduler.bot_directory);
        let config = setup(config, data.path());
        let sessions = herdr_bot::sessions::SessionsState::with_policy(config.sessions.policy());
        let (app, state) = herdr_bot::app_with_state(
            &config,
            std::sync::Arc::new(herdr_bot::SystemPowerOff),
            std::sync::Arc::new(sessions),
        );
        let server = TestServer::start_with_state(app.clone(), &state).await;
        fs::write(herdr.path().join("launch_endpoint.txt"), server.addr().to_string()).unwrap();
        let node_zone = data.path().join("node-zone");
        fs::create_dir(&node_zone).unwrap();
        for (id, path) in [("manager", data.path()), ("node", node_zone.as_path())] {
            assert_eq!(post_json_over_tcp(server.addr(), "/api/zones", &json!({"id":id,"path":path}).to_string()).await.status, 200);
        }
        let zone = "manager".to_owned();
        let mut ids = Vec::new();
        for role in ["manager", "node"] {
            let response = post_json_over_tcp(server.addr(), "/api/tasks", &json!({"name":role,"taskType":if role == "node" {"normal"} else {"manager"},"agent":"omp","chatName":"{chat.no}","model":"gpt-6.1-sol","thinking":"high","skill":"teach","prompt":if role == "node" {"NODE-FIXED"} else {"MANAGER-FIXED"}}).to_string()).await;
            assert_eq!(response.status, 200, "{}", response.body);
            let body: Value = serde_json::from_str(&response.body).unwrap();
            ids.push(body["tasks"].as_array().unwrap().iter().find(|t| t["name"] == role).unwrap()["id"].as_str().unwrap().to_owned());
        }
        fs::write(config.scheduler.bot_directory.join("worker.json"), json!({"id":"worker","name":"worker","when":"BOT-WHEN-SECRET","description":"BOT-PLAN-SECRET","input_rule":"BOT-NODE-SECRET","output_rule":"BOT-OUTPUT-SECRET","task_id":ids[1]}).to_string()).unwrap();
        fs::write(config.scheduler.map_directory.join("work.json"), json!({"title":"map","description":"MAP-SECRET","nodes":{
            "A":{"title":"Worker A","bot_id":"worker","input":"NODE-INPUT\n第二行","zone":"node","blocked_by":[],"output_rule":[{"id":"A"},{"id":"B"},{"id":"otherVolume"},{"id":"result"},{"id":"brief"},{"id":"shared"}]},
            "B":{"title":"Worker B","bot_id":"worker","input":"B-INPUT","zone":"node","blocked_by":[],"output_rule":[{"id":"A"},{"id":"B"},{"id":"review"},{"id":"summary"}]},
            "C":{"title":"Worker C","bot_id":"worker","input":"C-INPUT","zone":"node","blocked_by":["A","B"],"output_rule":[{"id":"summary"}]}
        }}).to_string()).unwrap();
        Self { data, herdr, config, server, app, zone, manager_task:ids.remove(0), prepared_fixtures: std::sync::Mutex::new(std::collections::BTreeSet::new()) }
    }
    async fn start(&self, identity: &str) -> Value {
        self.herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":identity},"native_cwd":self.data.path()}));
        let response = common::launch_map(self.server.addr(), "/api/scheduler/maps/work.json/launch-preview", &json!({"managerTaskId":self.manager_task,"zone":self.zone,"userInput":"MANAGER-USER-SECRET"}).to_string()).await;
        assert_eq!(response.status, 200, "{}", response.body);
        let mut started: Value = serde_json::from_str(&response.body).unwrap();
        started["run"] = self.prepare_fixture(identity).await.expect("new fixture run is not prepared yet");
        started
    }
    fn chat(&self, native_id: &str) -> ChatCredentials {
        self.herdr.chat_registration(native_id)
    }
    async fn agent(&self, native_id: &str, path: &str, input: Value) -> HttpResponse {
        agent_post(self.server.addr(), &self.chat(native_id), path, input).await
    }
    async fn agent_body(&self, native_id: &str, path: &str, input: Value, status: u16) -> Value {
        let response = self.agent(native_id, path, input).await;
        assert_eq!(response.status, status, "{path}: {}", response.body);
        serde_json::from_str(&response.body).unwrap()
    }
    // Unrelated dispatch scenarios attest the fixture's actual bindings through
    // the same public API as managers, including independently prepared children.
    async fn prepare_fixture(&self, identity: &str) -> Option<Value> {
        let chat = self.chat(identity);
        if self.prepared_fixtures.lock().unwrap().contains(&chat.chat_id) { return None; }
        let response = agent_post(self.server.addr(), &chat, "/api/workflow/manager/status", json!({})).await;
        assert_eq!(response.status, 200, "{}", response.body);
        let status: Value = serde_json::from_str(&response.body).unwrap();
        if status["snapshot"]["inputsReady"] == true {
            self.prepared_fixtures.lock().unwrap().insert(chat.chat_id);
            return Some(status["snapshot"].clone());
        }
        let response = agent_post(self.server.addr(), &chat, "/api/workflow/manager/prepare_inputs", json!({"fileInputs":status["snapshot"]["mapInput"]["files"],"confirmed":true,"reason":"Fixture bindings reviewed against this scenario's requirements"})).await;
        assert_eq!(response.status, 200, "{}", response.body);
        let snapshot = serde_json::from_str::<Value>(&response.body).unwrap()["snapshot"].clone();
        self.prepared_fixtures.lock().unwrap().insert(chat.chat_id);
        Some(snapshot)
    }
    async fn dispatch(&self, identity: &str, nodes: &[&str]) -> Value {
        let _ = self.prepare_fixture(identity).await;
        let response = self.agent(identity, "/api/workflow/manager/dispatch", json!({"nodes":nodes})).await;
        assert_eq!(response.status, 200, "{}", response.body);
        serde_json::from_str(&response.body).unwrap()
    }
}
