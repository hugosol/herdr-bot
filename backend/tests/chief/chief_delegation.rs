//! S2: real HTTP, isolated definitions/storage, production Herdr CLI adapter
//! with a controlled external executable. Only the native pi-durable chief path
//! remains; generic pi/omp chief entries are retired.
#[path = "../common/mod.rs"]
mod common;
use common::{ChatCredentials, HerdrFixture, HttpResponse, TempDir, get_over_tcp, post_json_over_tcp};
#[path = "chief_delegation/process.rs"]
mod process;
#[cfg(windows)]
#[path = "chief_delegation/native_durable.rs"]
mod native_durable;
use process::TestServer;
use serde_json::{Value, json};
use std::{fs, time::Duration};

fn body(response: HttpResponse, status: u16) -> Value {
    assert_eq!(response.status, status, "{}", response.body);
    serde_json::from_str(&response.body).unwrap()
}
async fn post(server: &TestServer, path: &str, input: Value) -> Value {
    body(post_json_over_tcp(server.addr(), path, &input.to_string()).await, 200)
}
async fn agent_post(addr: std::net::SocketAddr, credentials: &ChatCredentials, path: &str, mut input: Value) -> HttpResponse {
    input["chatId"] = json!(credentials.chat_id);
    credentials.request(addr, "POST", path, Some(&input.to_string())).await
}
async fn terminal(server: &TestServer, id: &str) -> Value {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        let view = body(get_over_tcp(server.addr(), &format!("/api/chats/{id}")).await, 200);
        if matches!(view["stage"].as_str(), Some("succeeded" | "failed")) { return view; }
        assert!(tokio::time::Instant::now() < deadline, "creation did not finish: {view}");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

struct Fixture {
    server: TestServer,
    config: herdr_bot::Config,
    worker: Value,
    herdr: HerdrFixture,
    root: TempDir,
}
impl Fixture {
    async fn new() -> Self {
        let root = TempDir::new("chief delegation S1");
        let herdr = HerdrFixture::new("chief delegation CLI");
        let mut config = common::config(&root.path().join("unused.bat"), root.path());
        config.base_directory = root.path().to_owned();
        config.data_directory = root.path().join("data");
        config.tasks.storage_file = root.path().join("tasks.json");
        config.zones.registry_file = root.path().join("zones.json");
        config.sessions.history_file = root.path().join("history.json");
        config.scheduler.bot_directory = root.path().join("bots");
        config.scheduler.map_directory = root.path().join("maps");
        config.scheduler.run_directory = root.path().join("runs");
        config.suites.definition_file = root.path().join("suites.json");
        config.suites.mcp_directory = root.path().join("mcp");
        config.herdr.executable = herdr.executable().to_owned();
        for dir in ["bots", "work", "materials"] { fs::create_dir(root.path().join(dir)).unwrap(); }
        fs::write(root.path().join("materials/brief.txt"), "Independent source material 731").unwrap();
        let server = TestServer::start(&config).await;
        for (id, dir) in [("work-zone", "work"), ("material-zone", "materials")] {
            post(&server, "/api/zones", json!({"id":id,"path":root.path().join(dir)})).await;
        }
        let worker = post(&server, "/api/tasks", json!({"name":"worker","taskType":"normal","chatName":"work {chat.no}",
            "agent":"pi","model":"default","prompt":"Worker preset"})).await;
        let worker = worker["tasks"].as_array().unwrap().iter().find(|task| task["name"] == "worker").unwrap().clone();
        fs::write(root.path().join("bots/worker.json"), json!({"id":"brief-bot","name":"Brief analyst","when":"Summarize a brief",
            "description":"Use supplied material","input_rule":"Do not invent findings","output_rule":"","task_id":worker["id"]}).to_string()).unwrap();
        let fixture = Self { root, herdr, config, server, worker };
        fixture.identity("worker-a");
        fixture
    }

    fn identity(&self, id: &str) {
        let file = self.root.path().join(format!("{id}.jsonl"));
        fs::write(&file, json!({"type":"session","version":3,"id":id,"timestamp":"2026-11-12T00:00:00.000Z",
            "cwd":self.root.path().join("work")}).to_string()+"\n").unwrap();
        self.herdr.set_behavior(json!({"native_session":{"source":format!("herdr:{}", self.worker["agent"].as_str().unwrap()),
            "agent":self.worker["agent"],"kind":"path","value":file}}));
    }
    fn chat(&self, native_id: &str) -> ChatCredentials {
        self.herdr.chat_registration(native_id)
    }
    async fn admit(&self, native_id: &str) -> ChatCredentials {
        ChatCredentials::register(self.server.addr(), native_id, json!({"cwd":self.root.path().join("work"),
            "agentType":self.worker["agent"],"business":true})).await
    }
}
