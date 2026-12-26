//! S1: public Agent HTTP; S2: real Windows Node/SQLite and process handles;
//! S3: owned loopback provider. A read must reconstruct committed bytes,
//! not start another runtime or serve the departed run's cached watch.
use super::*;
use axum::{Json, Router, routing::post};

const HISTORY: &str = "/api/agents/console/history";
const QUESTION: &str = "Original stored question";
const ANSWER: &str = "A committed answer.";

fn body(response: super::super::common::HttpResponse, status: u16) -> Value {
    assert_eq!(response.status, status, "{}", response.body);
    serde_json::from_str(&response.body).unwrap()
}

async fn send(server: &TestServer, agent: &Value, request_id: &str, text: &str) -> Value {
    let id = agent["agentId"].as_str().unwrap();
    body(post_json_over_tcp(server.addr(), &format!("{CREATE}/{id}/input"), &json!({
        "runId":agent["runId"], "requestId":request_id, "text":text,
    }).to_string()).await, 202)
}

async fn operate(server: &TestServer, agent: &Value, operation: &str) -> super::super::common::HttpResponse {
    let id = agent["agentId"].as_str().unwrap();
    post_json_over_tcp(server.addr(), &format!("{CREATE}/{id}/{operation}"), &json!({"runId":agent["runId"]}).to_string()).await
}

async fn answer_provider() -> (TestServer, tokio::sync::mpsc::UnboundedReceiver<Value>) {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let provider = TestServer::start_app(Router::new().route("/v1/chat/completions", post(move |Json(request): Json<Value>| {
        let tx = tx.clone();
        async move {
            tx.send(request).unwrap();
            ([ ("content-type", "text/event-stream") ], concat!(
                "data: {\"id\":\"owned-answer\",\"object\":\"chat.completion.chunk\",\"created\":1,\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"A committed answer.\"},\"finish_reason\":\"stop\"}]}\n\n",
                "data: [DONE]\n\n"
            ))
        }
    }))).await;
    (provider, rx)
}

fn transcript(agent: &Value) -> Vec<(&str, &str)> {
    agent["messages"].as_array().unwrap().iter().map(|entry| (
        entry["role"].as_str().unwrap(), entry["text"].as_str().unwrap(),
    )).collect()
}

async fn committed(server: &TestServer, id: &str, request_id: &str) -> Value {
    timeout(WAIT, async {
        loop {
            let current = view(server, id).await;
            if current["inputCompleted"] == request_id { return current; }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.expect("provider response committed")
}

fn id(n: u32) -> String { format!("{n:032x}") }

async fn paged_history() -> (Fixture, Config, TestServer) {
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    let config = Config::load(&source).unwrap();
    let server = TestServer::start(&config).await;
    {
        // Insert the tied rows backwards. The two newest names each lack one literal wildcard.
        let mut db = fixture.history_db(rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE);
        let tx = db.transaction().unwrap();
        let dock = fixture.path("dock");
        for n in (0..=53).rev() {
            let (name, time) = match n {
                0 => ("Review 100%x done", 3),
                53 => ("Review 100x_ done", 3),
                52 => ("Review 100%_ done", 2),
                _ => ("Review 100%_ done", 1),
            };
            let (kind, purpose, anchor, run) = match n {
                0 | 51 => ("native", Some("chief"), None, None),
                53 | 50 => ("native", Some("manager"), Some(2), Some("map-run")),
                _ => ("legacy", None, None, None),
            };
            tx.execute(
                "INSERT INTO inner_agents (agent_id, conversation_id, runtime_kind, name, dock_id,
                    cwd, model, thinking, first_recorded_at, purpose, anchor_conversation_id, launch_run_id)
                 VALUES (?1, 1, ?2, ?3, 'needle-dock', ?4, 'fixture/mechanical', 'off', ?5, ?6, ?7, ?8)",
                rusqlite::params![id(n), kind, name, dock.to_str().unwrap(), 946684800000_i64 + time, purpose, anchor, run],
            ).unwrap();
        }
        tx.commit().unwrap();
    }
    (fixture, config, server)
}

fn ids(page: &Value) -> Vec<&str> {
    page["agents"].as_array().unwrap().iter().map(|agent| agent["agentId"].as_str().unwrap()).collect()
}

async fn save_memo(server: &TestServer, agent_id: &str, memo: &str) {
    let input = json!({"agentId":agent_id, "memo":memo});
    let response = super::super::common::request_json_over_tcp(
        server.addr(), "PUT", &format!("{HISTORY}/memo"), Some(&input.to_string()),
    ).await;
    assert_eq!(body(response, 200), input);
}

#[tokio::test]
async fn history_memo_search_matches_literal_text_across_pages_and_purposes() {
    let (fixture, _, server) = paged_history().await;
    // These three rows only appear on the second page before filtering.
    for n in [49, 50, 51] {
        save_memo(&server, &id(n), "Pinned 100%_ done").await;
    }
    save_memo(&server, &id(1), "Pinned 100x_ done").await;
    save_memo(&server, &id(2), "Pinned 100%x done").await;
    let search = format!("{HISTORY}?q=%20iNnEd%20100%25_%09&page=2");
    let matches = body(get_over_tcp(server.addr(), &search).await, 200);
    assert_eq!(matches["total"], 3);
    assert_eq!(matches["page"], 1);
    assert_eq!(matches["totalPages"], 1);
    assert_eq!(ids(&matches), [id(49), id(50), id(51)]);
    for (purpose, n) in [("normal", 49), ("manager", 50), ("chief", 51)] {
        let page = body(get_over_tcp(server.addr(), &format!("{search}&purpose={purpose}")).await, 200);
        assert_eq!(page["total"], 1);
        assert_eq!(ids(&page), [id(n)]);
        assert_eq!(page["agents"][0]["memo"], "Pinned 100%_ done");
    }
    let combined = body(get_over_tcp(server.addr(), &format!("{HISTORY}?q=100%25x")).await, 200);
    assert_eq!(ids(&combined), [id(0), id(2)]);
    drop(server);
    fixture.close().await;
}

#[tokio::test]
async fn history_memo_persists_overwrites_and_clears_without_touching_agent_history() {
    let (fixture, config, server) = paged_history().await;
    super::super::common::seed_history(&config.data_directory, json!({
        "version":1, "agents":[
            {"agentId":id(0), "memo":"ordinary", "firstRecordedAt":1},
            {"agentId":id(99), "firstRecordedAt":2}
        ], "sessions":[]
    }));
    let ordinary = body(get_over_tcp(server.addr(), "/api/agents/history").await, 200);
    let mut expected = body(get_over_tcp(server.addr(), HISTORY).await, 200);
    assert!(expected["agents"].as_array().unwrap().iter().all(|row| row.get("memo").is_none()));
    assert_eq!(expected["agents"][0]["agentId"], id(0));
    save_memo(&server, &id(0), "old note").await;
    let text = "  第一行\nsecond line\r\n  ";
    save_memo(&server, &id(0), text).await;
    drop(server);
    let server = TestServer::start(&config).await;
    expected["agents"][0]["memo"] = json!(text);
    assert_eq!(body(get_over_tcp(server.addr(), HISTORY).await, 200), expected);
    let missing = super::super::common::request_json_over_tcp(
        server.addr(), "PUT", &format!("{HISTORY}/memo"),
        Some(&json!({"agentId":id(99), "memo":"must not create"}).to_string()),
    ).await;
    assert_eq!(missing.status, 404, "{}", missing.body);
    save_memo(&server, &id(0), "").await;
    expected["agents"][0]["memo"] = json!("");
    assert_eq!(body(get_over_tcp(server.addr(), HISTORY).await, 200), expected);
    let cleared = body(get_over_tcp(server.addr(), &format!("{HISTORY}?q=second")).await, 200);
    assert_eq!(cleared["total"], 0);
    assert_eq!(body(get_over_tcp(server.addr(), "/api/agents/history").await, 200), ordinary);
    drop(server);
    fixture.close().await;
}

#[tokio::test]
async fn history_filters_literal_names_before_paging_and_breaks_time_ties_by_agent_id() {
    let (fixture, _, server) = paged_history().await;
    let all = body(get_over_tcp(server.addr(), HISTORY).await, 200);
    assert_eq!(all["total"], 54);
    assert_eq!(ids(&all), [0, 53, 52].into_iter().chain(1..=47).map(id).collect::<Vec<_>>());

    let search = format!("{HISTORY}?q=%20vIeW%20100%25_%09");
    let first = body(get_over_tcp(server.addr(), &format!("{search}&page=1")).await, 200);
    assert_eq!(first["page"], 1);
    assert_eq!(first["pageSize"], 50);
    assert_eq!(first["total"], 52);
    assert_eq!(first["totalPages"], 2);
    assert_eq!(first["agents"][0]["name"], "Review 100%_ done");
    assert_eq!(first["agents"][0]["firstRecordedAt"], 946_684_800_002_i64);
    assert_eq!(first["agents"][1]["firstRecordedAt"], 946_684_800_001_i64);
    assert_eq!(ids(&first), std::iter::once(52).chain(1..=49).map(id).collect::<Vec<_>>());
    let last = body(get_over_tcp(server.addr(), &format!("{search}&page=2")).await, 200);
    assert_eq!(last["page"], 2);
    assert_eq!(last["total"], 52);
    assert_eq!(ids(&last), [id(50), id(51)]);
    assert_eq!(body(get_over_tcp(server.addr(), &format!("{search}&page=999")).await, 200), last);
    // Both matching special-purpose Agents fall beyond the first page of name matches.
    for (purpose, newest, matching) in [("chief", 0, 51), ("manager", 53, 50)] {
        let group = body(get_over_tcp(server.addr(), &format!("{HISTORY}?purpose={purpose}")).await, 200);
        assert_eq!(group["total"], 2);
        assert_eq!(ids(&group), [id(newest), id(matching)]);
        let filtered = body(get_over_tcp(server.addr(), &format!("{search}&purpose={purpose}&page=2")).await, 200);
        assert_eq!(filtered["total"], 1);
        assert_eq!(filtered["totalPages"], 1);
        assert_eq!(filtered["page"], 1);
        assert_eq!(ids(&filtered), [id(matching)]);
        assert_eq!(filtered["agents"][0]["purpose"], purpose);
    }
    let normal = body(get_over_tcp(server.addr(), &format!("{HISTORY}?purpose=normal")).await, 200);
    assert_eq!(normal["total"], 50);
    assert_eq!(ids(&normal), ids(&first));
    assert!(normal["agents"].as_array().unwrap().iter().all(|agent| agent.get("purpose").is_none()));
    for invalid in ["", "all", "map", "chat"] {
        let response = get_over_tcp(server.addr(), &format!("{HISTORY}?purpose={invalid}")).await;
        assert_eq!(response.status, 400, "purpose={invalid}: {}", response.body);
    }
    for query in ["needle-dock".to_owned(), id(52)] {
        let empty = body(get_over_tcp(server.addr(), &format!("{HISTORY}?q={query}&page=999")).await, 200);
        assert_eq!(empty, json!({"agents":[], "page":1, "pageSize":50, "total":0, "totalPages":1}));
    }
    drop(server);
    fixture.close().await;
}

#[tokio::test]
async fn reads_committed_sqlite_without_a_writer_after_release_and_restart() {
    let fixture = Fixture::new();
    let project = fixture.path("deployment");
    let bundle = project.join(CLI);
    fs::create_dir_all(bundle.parent().unwrap()).unwrap();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    fs::copy(repo.join(CLI), &bundle).expect("npm --prefix pi-durable run build");
    let source = fixture.config_source_in(&node(), &project);
    let (provider, mut requests) = answer_provider().await;
    fixture.configure_model(&format!("http://{}/v1", provider.addr()));
    let config = Config::load(&source).unwrap();
    let server = TestServer::start(&config).await;
    let agent = body(fixture.launch(&server).await, 201);
    let id = agent["agentId"].as_str().unwrap();
    let process = OwnedNode::open(&agent);
    send(&server, &agent, "first", QUESTION).await;
    timeout(WAIT, requests.recv()).await.unwrap().unwrap();
    let before = committed(&server, id, "first").await;
    let expected = vec![("user", QUESTION), ("assistant", ANSWER)];
    assert_eq!(transcript(&before), expected);
    assert_eq!(body(operate(&server, &agent, "release").await, 200)["outcome"], "released");
    process.assert_exited().await;

    fs::remove_file(fixture.path("auth.json")).unwrap();
    let source_cli = project.join("pi-durable/cli.mjs");
    fs::rename(&bundle, &source_cli).unwrap();
    let missing = body(get_over_tcp(server.addr(), &format!("{HISTORY}/{id}")).await, 502);
    assert_eq!(missing["code"], "cli-not-found");
    save_memo(&server, id, "list only").await;
    fs::rename(&source_cli, &bundle).unwrap();
    for backend in [server, TestServer::start(&config).await] {
        let list = body(get_over_tcp(backend.addr(), HISTORY).await, 200);
        assert_eq!(list["agents"][0]["agentId"], id);
        assert_eq!(list["agents"][0]["memo"], "list only");
        let history = body(get_over_tcp(backend.addr(), &format!("{HISTORY}/{id}")).await, 200);
        assert!(history.get("memo").is_none());
        assert_eq!(history["agentId"], id);
        assert_eq!(history["conversationId"], agent["conversationId"]);
        assert_eq!(history["status"], "released");
        assert_eq!(history["working"], false);
        assert!(history.get("pid").is_none());
        assert_eq!(transcript(&history), expected);
        for index in 0..expected.len() {
            let timestamp = before["messages"][index]["timestamp"].as_u64().unwrap();
            assert_eq!(history["messages"][index]["timestamp"], timestamp);
        }
        assert!(requests.try_recv().is_err(), "viewing committed history used the provider");
    }
    drop(provider);
    fixture.close().await;
}

#[tokio::test]
async fn session_identity_fork_groups_ordinary_history_keeps_the_real_durable_conversation() {
    let fixture = Fixture::new();
    let executable = node();
    let source = fixture.config_source(&executable);
    let (provider, mut requests) = answer_provider().await;
    fixture.configure_model(&format!("http://{}/v1", provider.addr()));
    let config = Config::load(&source).unwrap();
    let server = TestServer::start(&config).await;
    let agent = body(fixture.launch(&server).await, 201);
    let id = agent["agentId"].as_str().unwrap();
    let process = OwnedNode::open(&agent);
    send(&server, &agent, "before-restart", QUESTION).await;
    timeout(WAIT, requests.recv()).await.unwrap().unwrap();
    committed(&server, id, "before-restart").await;
    body(operate(&server, &agent, "release").await, 200);
    process.assert_exited().await;
    drop(server);

    let storage = fixture.durable_root().join(id);
    let snapshot = || {
        let mut files = fs::read_dir(&storage).unwrap().map(|entry| {
            let entry = entry.unwrap();
            (entry.file_name(), fs::read(entry.path()).unwrap())
        }).collect::<Vec<_>>();
        files.sort_by(|a, b| a.0.cmp(&b.0));
        files
    };
    let before = snapshot();
    assert!(before.iter().any(|(file, bytes)| file == "conversation.sqlite" && !bytes.is_empty()));
    let recorded = fixture.history_record(id).unwrap();
    super::super::common::seed_history(&config.data_directory, json!({
        "version": 1,
        "agents": [{"agentId":"ordinary-group","firstRecordedAt":1}],
        "sessions": [{"agentId":"ordinary-group","harness":"omp","sessionId":"ordinary-session","firstRecordedAt":2}]
    }));
    assert_eq!(snapshot(), before, "ordinary history changed the durable directory");
    assert_eq!(fixture.history_record(id).unwrap(), recorded, "ordinary history changed the durable record");

    let server = TestServer::start(&config).await;
    let ordinary = body(get_over_tcp(server.addr(), "/api/agents/history").await, 200);
    assert_eq!(ordinary["total"], 1);
    assert_eq!(ordinary["sessions"][0]["agentId"], "ordinary-group");
    let list = body(get_over_tcp(server.addr(), HISTORY).await, 200);
    assert_eq!(list["agents"].as_array().unwrap().len(), 1);
    assert_eq!(list["agents"][0]["agentId"], id);
    let reopened = body(resume(&server, id).await, 201);
    let reopened_process = OwnedNode::open(&reopened);
    assert_eq!(reopened["conversationId"], agent["conversationId"]);
    assert_eq!(fixture.history_record(id).unwrap(), recorded, "Resume changed the first recording");
    assert_eq!(transcript(&reopened), [("user", QUESTION), ("assistant", ANSWER)]);
    assert_ne!(reopened["runId"], agent["runId"]);
    assert!(requests.try_recv().is_err(), "Resume replayed the original input");
    body(operate(&server, &reopened, "release").await, 200);
    reopened_process.assert_exited().await;
    drop((server, provider));
    fixture.close().await;
}

async fn resume(server: &TestServer, id: &str) -> super::super::common::HttpResponse {
    timeout(LAUNCH_WAIT, post_json_over_tcp(server.addr(), &format!("{CREATE}/{id}/resume"), "{}")).await.unwrap()
}

fn users(request: &Value) -> Vec<&str> {
    request["messages"].as_array().unwrap().iter().filter(|message| message["role"] == "user")
        .map(|message| message["content"].as_str().unwrap()).collect()
}

async fn save_task(server: &TestServer, model: &str, thinking: &str, prompt: &str) {
    let response = super::super::common::request_json_over_tcp(server.addr(), "PUT", "/api/tasks/pi-durable-test", Some(&json!({
        "name":"pi-durable-test", "harness":"pi-durable", "taskType":"normal", "defaultDock":"runtime-dock",
        "model":model, "thinking":thinking, "prompt":prompt,
    }).to_string())).await;
    assert_eq!(response.status, 200, "{}", response.body);
}

#[tokio::test]
async fn launch_only_skips_oversized_input_and_persists_the_launch_choice() {
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    fs::create_dir(fixture.path("meta-data")).unwrap();
    fs::write(fixture.path("meta-data/tasks.json"), include_str!("../../../meta-data/tasks.json")).unwrap();
    fs::write(fixture.path("meta-data/task-options.toml"), include_str!("../../../meta-data/task-options.toml")
        .replace("openai-codex/gpt-6.2-sol", "fixture/mechanical")).unwrap();
    let (provider, mut requests) = answer_provider().await;
    fixture.configure_model(&format!("http://{}/v1", provider.addr()));
    let server = TestServer::start(&Config::load(&source).unwrap()).await;
    body(post_json_over_tcp(server.addr(), "/api/docks", &json!({
        "id":"runtime-dock", "path":fixture.path("dock"),
    }).to_string()).await, 200);
    save_task(&server, "gpt-6.2-sol", "default", "Saved directive").await;
    let mut request = json!({
        "taskId":"pi-durable-test", "quickTitle":"  Review {agent.no}  ", "prompt":"Launch directive", "input":"x".repeat(64 * 1024 + 1),
    });
    let rejected = post_json_over_tcp(server.addr(), CREATE, &request.to_string()).await;
    assert_eq!(body(rejected, 400)["code"], "invalid-console-input");

    request["sendInitialMessage"] = json!(false);
    let opened = timeout(LAUNCH_WAIT, post_json_over_tcp(server.addr(), CREATE, &request.to_string())).await.unwrap();
    let agent = body(opened, 201);
    let process = OwnedNode::open(&agent);
    assert_eq!(agent["status"], "ready");
    assert!(transcript(&agent).is_empty());
    send(&server, &agent, "first", "First manual message").await;
    let first = timeout(WAIT, requests.recv()).await.unwrap().unwrap();
    assert_eq!(users(&first), ["First manual message"]);
    let id = agent["agentId"].as_str().unwrap();
    committed(&server, id, "first").await;
    body(operate(&server, &agent, "release").await, 200);
    process.assert_exited().await;

    let history = body(get_over_tcp(server.addr(), &format!("{HISTORY}/{id}")).await, 200);
    assert_eq!(history["name"], "Agent · Review {agent.no}");
    assert_eq!(history["launchOptions"]["quickTitle"], "Review {agent.no}");
    assert_eq!(history["launchOptions"]["sendInitialMessage"], false);
    assert_eq!(history["launchOptions"]["prompt"], "Launch directive");
    assert!(history["launchOptions"]["input"].is_null());
    assert_eq!(transcript(&history), [("user", "First manual message"), ("assistant", ANSWER)]);
    drop((server, provider));
    fixture.close().await;
}

#[tokio::test]
async fn resumes_same_conversation_with_the_actual_options_and_never_replays_initial_input() {
    // P23/P24/P25/P18: current Task defaults would produce a different
    // provider request; an old run's input and release could damage the new one.
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    fs::create_dir(fixture.path("meta-data")).unwrap();
    fs::write(fixture.path("meta-data/tasks.json"), include_str!("../../../meta-data/tasks.json")).unwrap();
    fs::write(fixture.path("meta-data/task-options.toml"), include_str!("../../../meta-data/task-options.toml")
        .replace("openai-codex/gpt-6.2-sol", "fixture/mechanical")
        .replace("openai-codex/gpt-6.2-astra", "fixture/changed")).unwrap();
    let (provider, mut requests) = answer_provider().await;
    fs::write(fixture.path("models.json"), json!({"providers":{"fixture":{
        "baseUrl":format!("http://{}/v1", provider.addr()), "api":"openai-completions", "models":[
            {"id":"mechanical", "reasoning":true, "compat":{"supportsReasoningEffort":true}},
            {"id":"changed", "reasoning":true, "compat":{"supportsReasoningEffort":true}},
        ],
    }}}).to_string()).unwrap();
    let server = TestServer::start(&Config::load(&source).unwrap()).await;
    body(post_json_over_tcp(server.addr(), "/api/docks", &json!({
        "id":"runtime-dock", "path":fixture.path("dock"),
    }).to_string()).await, 200);
    save_task(&server, "gpt-6.2-astra", "low", "Ignored preset prompt").await;
    let old = body(post_json_over_tcp(server.addr(), CREATE, &json!({
        "taskId":"pi-durable-test", "input":"Typed once", "prompt":"Actual directive",
        "thinking":"high", "model":"gpt-6.2-sol",
    }).to_string()).await, 201);
    let id = old["agentId"].as_str().unwrap();
    let process = OwnedNode::open(&old);
    let initial = timeout(WAIT, requests.recv()).await.unwrap().unwrap();
    assert_eq!(users(&initial), ["Actual directive\n\nTyped once"]);
    assert_eq!(initial["model"], "mechanical");
    assert_eq!(initial["reasoning_effort"], "high");
    let before = committed(&server, id, "initial").await;
    let first_recorded_at = body(get_over_tcp(server.addr(), HISTORY).await, 200)["agents"][0]["firstRecordedAt"].as_u64().unwrap();
    assert_eq!(transcript(&before), [("user", "Actual directive\n\nTyped once"), ("assistant", ANSWER)]);
    save_task(&server, "gpt-6.2-astra", "low", "Different current directive").await;
    body(operate(&server, &old, "release").await, 200);
    process.assert_exited().await;

    let reopened = body(resume(&server, id).await, 201);
    let reopened_process = OwnedNode::open(&reopened);
    for field in ["agentId", "conversationId", "name", "sourceTaskId", "launchOptions"] {
        assert_eq!(reopened[field], old[field], "{field} changed on Resume");
    }
    assert_ne!(reopened["runId"], old["runId"]);
    assert_eq!(transcript(&reopened), transcript(&before));
    let focused = body(resume(&server, id).await, 200);
    assert_eq!(focused["runId"], reopened["runId"]);
    assert_eq!(focused["pid"], reopened["pid"]);
    assert_eq!(body(operate(&server, &old, "release").await, 409)["code"], "console-run-mismatch");
    let stale = post_json_over_tcp(server.addr(), &format!("{CREATE}/{id}/input"), &json!({
        "runId":old["runId"], "requestId":"stale", "text":"Must not reach the new run",
    }).to_string()).await;
    assert_eq!(stale.status, 409, "{}", stale.body);
    send(&server, &reopened, "next", "New follow-up").await;
    let follow_up = timeout(WAIT, requests.recv()).await.unwrap().unwrap();
    assert_eq!(users(&follow_up), ["Actual directive\n\nTyped once", "New follow-up"]);
    assert_eq!(follow_up["model"], "mechanical");
    assert_eq!(follow_up["reasoning_effort"], "high");
    committed(&server, id, "next").await;
    assert!(requests.try_recv().is_err(), "Resume replayed initial input");
    let history = body(get_over_tcp(server.addr(), HISTORY).await, 200);
    assert_eq!(history["agents"].as_array().unwrap().len(), 1);
    assert_eq!(history["agents"][0]["firstRecordedAt"], first_recorded_at);
    let previous_history = get_over_tcp(server.addr(), "/api/agents/history").await;
    assert_eq!(previous_history.status, 200);
    assert!(!previous_history.body.contains(id), "console Agent leaked into Herdr history");
    body(operate(&server, &reopened, "release").await, 200);
    reopened_process.assert_exited().await;
    drop((server, provider));
    fixture.close().await;
}

pub(super) struct Backend {
    process: std::process::Child,
    addr: std::net::SocketAddr,
}

impl Backend {
    pub(super) fn addr(&self) -> std::net::SocketAddr { self.addr }

    pub(super) async fn start(fixture: &Fixture, source: &Path) -> Self {
        // Reserve a numeric high loopback port; only this owned child binds it.
        let listener = super::super::common::reserve_high_loopback();
        let addr = listener.local_addr().unwrap();
        let saved = fixture.path(&format!("backend-{}.toml", addr.port()));
        let config = fs::read_to_string(source).unwrap().replace("127.0.0.1:49152", &addr.to_string());
        fs::write(&saved, config).unwrap();
        fs::create_dir_all(fixture.path("meta-data")).unwrap();
        let options = fixture.path("meta-data/task-options.toml");
        if !options.is_file() { fs::write(options, include_str!("../../../meta-data/task-options.toml")).unwrap(); }
        let log = fixture.path(&format!("backend-{}.log", addr.port()));
        let output = fs::File::create(&log).unwrap();
        drop(listener);
        let process = Command::new(env!("CARGO_BIN_EXE_pi-argonauts")).args(["--config"]).arg(saved)
            .current_dir(fixture.root.path()).stdout(output.try_clone().unwrap()).stderr(output).spawn().unwrap();
        let mut backend = Self { process, addr };
        timeout(WAIT, async {
            while tokio::net::TcpStream::connect(addr).await.is_err() {
                assert!(backend.process.try_wait().unwrap().is_none(), "{}", fs::read_to_string(&log).unwrap());
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }).await.unwrap_or_else(|_| panic!("backend listening timeout: {}", fs::read_to_string(log).unwrap()));
        backend
    }

    fn terminate(&mut self) {
        self.process.kill().unwrap();
        // Child owns the Windows process handle acquired at spawn.
        assert!(!self.process.wait().unwrap().success());
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        if self.process.try_wait().unwrap().is_none() { self.terminate(); }
    }
}

#[tokio::test]
async fn refuses_concurrent_writers_while_starting_and_across_backends() {
    // P26: the first private wrapper delays importing the real CLI, so no
    // Harness can have said Ready when independent callers try to take over.
    // A real second backend prevents a process-local mutex from passing.
    let fixture = Fixture::new();
    let source = fixture.config_source_in(&node(), fixture.root.path());
    let (provider, mut requests) = answer_provider().await;
    fixture.configure_model(&format!("http://{}/v1", provider.addr()));
    let gate = fixture.path("gate");
    let observation = fixture.path("started.txt");
    let retired = fixture.path("retired.json");
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let wrapper = fixture.path(CLI);
    fs::create_dir_all(wrapper.parent().unwrap()).unwrap();
    fs::write(&wrapper, format!(r#"
        import {{ existsSync, appendFileSync, readFileSync }} from 'node:fs';
        import {{ pathToFileURL }} from 'node:url';
        const gate = {};
        if (existsSync(gate)) {{
          appendFileSync({}, String(process.pid) + '\n');
          while (existsSync(gate)) await new Promise(resolve => setTimeout(resolve, 20));
          const old = JSON.parse(readFileSync({}, 'utf8'));
          process.stdout.write(JSON.stringify({{ ...old, type: 'conversation',
            messages: [{{ entryId: 999, role: 'assistant', text: 'Late retired transcript' }}],
            tools: [], streamingText: 'Late retired partial', working: true }}) + '\n');
        }}
        await import(pathToFileURL({}));
    "#, json!(gate), json!(observation), json!(retired), json!(project.join(CLI)))).unwrap();
    let first = TestServer::start(&Config::load(&source).unwrap()).await;
    let original = body(fixture.launch(&first).await, 201);
    let id = original["agentId"].as_str().unwrap();
    let old = OwnedNode::open(&original);
    fs::write(retired, json!({"agentId":id, "runId":original["runId"]}).to_string()).unwrap();
    body(operate(&first, &original, "release").await, 200);
    old.assert_exited().await;
    let second = Backend::start(&fixture, &source).await;
    fs::write(&gate, "hold real Node before readiness").unwrap();
    let first_addr = first.addr();
    let route = format!("{CREATE}/{id}/resume");
    let start_route = route.clone();
    let starting = tokio::spawn(async move { post_json_over_tcp(first_addr, &start_route, "{}").await });
    let held_pid = timeout(WAIT, async {
        loop {
            if let Ok(pid) = fs::read_to_string(&observation).unwrap_or_default().trim().parse::<u32>() { break pid; }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.unwrap();
    let held = OwnedNode::open(&json!({"pid":held_pid}));
    assert_eq!(view(&first, id).await["status"], "starting");
    let local = resume(&first, id).await;
    // Do not hang the test fixture if the contender wrongly starts a Node.
    let contender = timeout(Duration::from_secs(2), post_json_over_tcp(second.addr, &route, "{}")).await;
    fs::remove_file(gate).unwrap();
    let winner = body(timeout(WAIT, starting).await.unwrap().unwrap(), 201);
    assert_eq!(body(local, 409)["code"], "console-agent-occupied");
    assert_eq!(body(contender.expect("a second backend must reject before it starts Node"), 409)["code"], "console-agent-occupied");
    assert_eq!(winner["pid"], held_pid);
    assert!(transcript(&winner).is_empty());
    assert_eq!(winner["working"], false);
    assert!(winner.get("streamingText").is_none());
    assert_eq!(body(get_over_tcp(second.addr, HISTORY).await, 200)["agents"][0]["status"], "occupied");
    assert_eq!(fs::read_to_string(&observation).unwrap().lines().count(), 1);
    assert_eq!(body(post_json_over_tcp(second.addr, &route, "{}").await, 409)["code"], "console-agent-occupied");
    body(operate(&first, &winner, "release").await, 200);
    held.assert_exited().await;
    let transferred = body(post_json_over_tcp(second.addr, &route, "{}").await, 201);
    let transferred_node = OwnedNode::open(&transferred);
    assert_eq!(transferred["conversationId"], original["conversationId"]);
    assert_ne!(transferred["runId"], winner["runId"]);
    assert!(requests.try_recv().is_err());
    drop(second);
    transferred_node.assert_exited().await;
    drop((first, provider));
    fixture.close().await;
}

#[tokio::test]
async fn refuses_resume_during_release_and_keeps_the_writer_until_exit_is_confirmed() {
    // P21/P26: the real Windows exit event is withheld after termination
    // begins. Neither a local operation nor a new backend can take the store.
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    let (provider, mut requests) = answer_provider().await;
    fixture.configure_model(&format!("http://{}/v1", provider.addr()));
    let first = TestServer::start(&Config::load(&source).unwrap()).await;
    let agent = body(fixture.launch(&first).await, 201);
    let id = agent["agentId"].as_str().unwrap();
    let old = OwnedNode::open(&agent);
    let other = Backend::start(&fixture, &source).await;
    let (attached, ready) = tokio::sync::oneshot::channel();
    let (exiting, exit_held) = tokio::sync::oneshot::channel();
    let (continue_exit, gate) = std::sync::mpsc::channel();
    let pid = agent["pid"].as_u64().unwrap() as u32;
    let debug = std::thread::spawn(move || super::windows_exit::hold_windows_exit(pid, attached, exiting, gate));
    timeout(WAIT, ready).await.unwrap().unwrap();
    let addr = first.addr();
    let release_path = format!("{CREATE}/{id}/release");
    let run = json!({"runId":agent["runId"]}).to_string();
    let releasing = tokio::spawn(async move { post_json_over_tcp(addr, &release_path, &run).await });
    timeout(WAIT, exit_held).await.unwrap().unwrap();
    assert_eq!(view(&first, id).await["status"], "releasing");
    let path = format!("{CREATE}/{id}/resume");
    assert_eq!(body(resume(&first, id).await, 409)["code"], "console-agent-occupied");
    assert_eq!(body(post_json_over_tcp(other.addr, &path, "{}").await, 409)["code"], "console-agent-occupied");
    let failure = body(timeout(WAIT, releasing).await.unwrap().unwrap(), 502);
    assert_eq!(failure["code"], "console-release-unconfirmed");
    assert_eq!(unsafe { WaitForSingleObject(old.0.as_raw_handle(), 0) }, WAIT_TIMEOUT);
    assert_eq!(view(&first, id).await["status"], "release-unconfirmed");
    assert_eq!(body(resume(&first, id).await, 409)["code"], "console-agent-occupied");
    continue_exit.send(()).unwrap();
    debug.join().unwrap();
    old.assert_exited().await;
    assert_eq!(body(post_json_over_tcp(other.addr, &path, "{}").await, 409)["code"], "console-agent-occupied");
    assert_eq!(body(operate(&first, &agent, "release").await, 200)["outcome"], "released");
    let reopened = body(post_json_over_tcp(other.addr, &path, "{}").await, 201);
    let new = OwnedNode::open(&reopened);
    assert_eq!(reopened["agentId"], id);
    assert_ne!(reopened["runId"], agent["runId"]);
    assert!(requests.try_recv().is_err());
    drop(other);
    new.assert_exited().await;
    drop((first, provider));
    fixture.close().await;
}

const WORK: &str = "Run the owned waiting tool";

async fn waiting_tool(fixture: &Fixture) -> (TestServer, tokio::sync::mpsc::UnboundedReceiver<Value>) {
    // This tool writes one line per actual execution, then waits on an owned
    // gate. Provider requests and tool effects are independent observations.
    fs::write(fixture.path("dock/waiting.cjs"), r#"
        const fs = require('node:fs');
        fs.appendFileSync('tool-effects.txt', String(process.pid) + '\n');
        const gate = setInterval(() => { if (!fs.existsSync('keep-waiting')) clearInterval(gate); }, 25);
    "#).unwrap();
    fs::write(fixture.path("dock/keep-waiting"), "hold first tool instance").unwrap();
    let node = node().to_str().unwrap().replace('\\', "/").replace('\'', "'\\''");
    let command = format!("'{node}' waiting.cjs");
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let provider = TestServer::start_app(Router::new().route("/v1/chat/completions", post(move |Json(request): Json<Value>| {
        let (tx, command) = (tx.clone(), command.clone());
        async move {
            let messages = request["messages"].as_array().unwrap();
            let needs_tool = users(&request).last() == Some(&WORK) && messages.last().unwrap()["role"] == "user";
            let (delta, reason) = if needs_tool {
                (json!({"role":"assistant", "tool_calls":[{"index":0,"id":"owned_waiting_tool","type":"function",
                    "function":{"name":"bash","arguments":json!({"command":command,"timeout":30}).to_string()}}]}), "tool_calls")
            } else {
                (json!({"role":"assistant", "content":ANSWER}), "stop")
            };
            tx.send(request).unwrap();
            ([ ("content-type", "text/event-stream") ], format!("data: {}\n\ndata: [DONE]\n\n", json!({
                "id":"owned-stream", "object":"chat.completion.chunk", "created":1,
                "choices":[{"index":0,"delta":delta,"finish_reason":reason}],
            })))
        }
    }))).await;
    fixture.configure_model(&format!("http://{}/v1", provider.addr()));
    (provider, rx)
}

async fn actual_launch(addr: std::net::SocketAddr, fixture: &Fixture) -> Value {
    body(post_json_over_tcp(addr, "/api/docks", &json!({"id":"runtime-dock", "path":fixture.path("dock")}).to_string()).await, 200);
    body(post_json_over_tcp(addr, CREATE, &json!({
        "dockId":"runtime-dock", "name":"Crash and abort fixture", "model":"fixture/mechanical",
    }).to_string()).await, 201)
}

async fn actual_input(addr: std::net::SocketAddr, agent: &Value, key: &str, text: &str) {
    let id = agent["agentId"].as_str().unwrap();
    body(post_json_over_tcp(addr, &format!("{CREATE}/{id}/input"), &json!({
        "runId":agent["runId"], "requestId":key, "text":text,
    }).to_string()).await, 202);
}

async fn actual_view(addr: std::net::SocketAddr, id: &str, matches: impl Fn(&Value) -> bool) -> Value {
    timeout(WAIT, async {
        loop {
            let current = body(get_over_tcp(addr, &format!("{CREATE}/{id}")).await, 200);
            if matches(&current) { return current; }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.expect("owned runtime view did not reach expected state")
}

async fn wait_for_tool(fixture: &Fixture) -> (String, OwnedNode) {
    let marker = fixture.path("dock/tool-effects.txt");
    timeout(WAIT, async {
        loop {
            let effects = fs::read_to_string(&marker).unwrap_or_default();
            if let Some(pid) = effects.lines().next().and_then(|line| line.parse::<u32>().ok()) {
                let tool = OwnedNode::open(&json!({"pid":pid}));
                assert_eq!(tool.image().canonicalize().unwrap(), node().canonicalize().unwrap());
                return (effects, tool);
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.expect("the real tool did not create its marker")
}

#[tokio::test]
async fn writer_stays_occupied_after_root_exit_until_the_last_tool_signals() {
    // P59 (S2/S6): the root can signal and the Job can report zero active
    // processes while a tool is still stopped at EXIT_PROCESS_DEBUG_EVENT.
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    let (_provider, mut requests) = waiting_tool(&fixture).await;
    let owner = Backend::start(&fixture, &source).await;
    let agent = actual_launch(owner.addr, &fixture).await;
    let root = OwnedNode::open(&agent);
    actual_input(owner.addr, &agent, "hold", WORK).await;
    assert_eq!(users(&timeout(WAIT, requests.recv()).await.unwrap().unwrap()), [WORK]);
    let (effect, tool) = wait_for_tool(&fixture).await;
    let other = Backend::start(&fixture, &source).await;
    let (attached, ready) = tokio::sync::oneshot::channel();
    let (exiting, held) = tokio::sync::oneshot::channel();
    let (proceed, gate) = std::sync::mpsc::channel();
    let pid = effect.trim().parse().unwrap();
    let debug = std::thread::spawn(move || super::windows_exit::hold_windows_exit(pid, attached, exiting, gate));
    timeout(WAIT, ready).await.unwrap().unwrap();
    let path = format!("{CREATE}/{}", agent["agentId"].as_str().unwrap());
    let release = format!("{path}/release");
    let run = json!({"runId": agent["runId"]}).to_string();
    let pending = post_json_over_tcp(owner.addr, &release, &run);
    let (response, ()) = tokio::join!(pending, async {
        timeout(WAIT, held).await.unwrap().unwrap();
        root.assert_exited().await;
    });
    assert_eq!(body(response, 502)["code"], "console-release-unconfirmed");
    assert_eq!(unsafe { WaitForSingleObject(tool.0.as_raw_handle(), 0) }, WAIT_TIMEOUT);
    assert_eq!(body(post_json_over_tcp(other.addr, &format!("{path}/resume"), "{}").await, 409)["code"],
               "console-agent-occupied");
    // A subsequent explicit release must still wait on the original handle,
    // even though a new Job snapshot can no longer find the terminating tool.
    let (response, ()) = tokio::join!(post_json_over_tcp(owner.addr, &release, &run), async {
        actual_view(owner.addr, agent["agentId"].as_str().unwrap(), |view| view["status"] == "releasing").await;
        proceed.send(()).unwrap();
        debug.join().unwrap();
        tool.assert_exited().await;
    });
    assert_eq!(body(response, 200)["outcome"], "released");
}

#[tokio::test]
async fn crash_commits_remain_readable_and_only_explicit_resume_continues_pending_tools() {
    // P22/P27: the first backend really dies while Node and a tool are live.
    // Looking at the stored assistant/user entries must not re-run that tool.
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    let (provider, mut requests) = waiting_tool(&fixture).await;
    let mut first = Backend::start(&fixture, &source).await;
    let agent = actual_launch(first.addr, &fixture).await;
    let id = agent["agentId"].as_str().unwrap();
    let node = OwnedNode::open(&agent);
    actual_input(first.addr, &agent, "committed", QUESTION).await;
    assert_eq!(users(&timeout(WAIT, requests.recv()).await.unwrap().unwrap()), [QUESTION]);
    let saved = actual_view(first.addr, id, |view| view["inputCompleted"] == "committed").await;
    let expected = [("user", QUESTION), ("assistant", ANSWER)];
    assert_eq!(transcript(&saved), expected);
    actual_input(first.addr, &agent, "waiting", WORK).await;
    assert_eq!(users(&timeout(WAIT, requests.recv()).await.unwrap().unwrap()), [QUESTION, WORK]);
    let (effects, tool) = wait_for_tool(&fixture).await;
    first.terminate();
    node.assert_exited().await;
    tool.assert_exited().await;
    fs::remove_file(fixture.path("dock/keep-waiting")).unwrap();

    let restarted = Backend::start(&fixture, &source).await;
    let list = body(get_over_tcp(restarted.addr, HISTORY).await, 200);
    assert_eq!(list["agents"][0]["agentId"], id);
    let history = body(get_over_tcp(restarted.addr, &format!("{HISTORY}/{id}")).await, 200);
    assert_eq!(&transcript(&history)[..2], expected);
    assert_eq!(transcript(&history).last(), Some(&("user", WORK)));
    assert_eq!(history["working"], false);
    assert_eq!(history["tools"][0]["command"], format!("'{}' waiting.cjs", super::node().to_str().unwrap().replace('\\', "/").replace('\'', "'\\''")));
    assert_eq!(fs::read_to_string(fixture.path("dock/tool-effects.txt")).unwrap(), effects);
    assert!(requests.try_recv().is_err());
    assert_eq!(get_over_tcp(restarted.addr, &format!("{CREATE}/{id}")).await.status, 404);

    let resumed = body(post_json_over_tcp(restarted.addr, &format!("{CREATE}/{id}/resume"), "{}").await, 201);
    let current = OwnedNode::open(&resumed);
    let continuation = timeout(WAIT, requests.recv()).await.unwrap().unwrap();
    assert_eq!(users(&continuation), [QUESTION, WORK]);
    assert!(continuation["messages"].as_array().unwrap().iter().any(|message| message["role"] == "tool"));
    let done = actual_view(restarted.addr, id, |view| view["messages"].as_array().is_some_and(|messages| messages.len() == 4)).await;
    assert_eq!(transcript(&done), [("user", QUESTION), ("assistant", ANSWER), ("user", WORK), ("assistant", ANSWER)]);
    let after = fs::read_to_string(fixture.path("dock/tool-effects.txt")).unwrap();
    assert!(after.starts_with(&effects), "previous tool effects must remain on disk");
    assert!(requests.try_recv().is_err());
    drop(restarted);
    current.assert_exited().await;
    drop((first, provider));
    fixture.close().await;
}

#[tokio::test]
async fn confirmed_abort_does_not_rerun_requests_or_tools_after_resume() {
    // P46: abort a genuinely running native tool and independently read its
    // append-only effect before and after restart/Resume and a new question.
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    let (provider, mut requests) = waiting_tool(&fixture).await;
    let server = Backend::start(&fixture, &source).await;
    let agent = actual_launch(server.addr, &fixture).await;
    let old = OwnedNode::open(&agent);
    let id = agent["agentId"].as_str().unwrap();
    let path = format!("{CREATE}/{id}");
    let run = json!({"runId":agent["runId"]}).to_string();
    actual_input(server.addr, &agent, "abort-me", WORK).await;
    assert_eq!(users(&timeout(WAIT, requests.recv()).await.unwrap().unwrap()), [WORK]);
    let (effects, tool) = wait_for_tool(&fixture).await;
    assert_eq!(body(post_json_over_tcp(server.addr, &format!("{path}/abort"), &run).await, 200)["outcome"], "aborted");
    body(post_json_over_tcp(server.addr, &format!("{path}/release"), &run).await, 200);
    old.assert_exited().await;
    tool.assert_exited().await;
    drop(server);
    fs::remove_file(fixture.path("dock/keep-waiting")).unwrap();

    let restarted = Backend::start(&fixture, &source).await;
    let resumed = body(post_json_over_tcp(restarted.addr, &format!("{path}/resume"), "{}").await, 201);
    let current = OwnedNode::open(&resumed);
    actual_input(restarted.addr, &resumed, "fresh", "A fresh question after abort").await;
    let request = timeout(WAIT, requests.recv()).await.unwrap().unwrap();
    assert_eq!(users(&request).last(), Some(&"A fresh question after abort"));
    actual_view(restarted.addr, id, |view| view["inputCompleted"] == "fresh").await;
    assert_eq!(fs::read_to_string(fixture.path("dock/tool-effects.txt")).unwrap(), effects);
    assert!(requests.try_recv().is_err());
    let run = json!({"runId":resumed["runId"]}).to_string();
    body(post_json_over_tcp(restarted.addr, &format!("{path}/release"), &run).await, 200);
    current.assert_exited().await;
    drop((restarted, provider));
    fixture.close().await;
}

#[tokio::test]
async fn rejects_missing_original_working_directory_but_keeps_committed_history() {
    // P47: the durable runtime has a real pending task when the original cwd
    // vanishes. Resuming from another directory could run the provider again.
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    let (provider, mut requests) = waiting_tool(&fixture).await;
    let server = TestServer::start(&Config::load(&source).unwrap()).await;
    let agent = body(fixture.launch(&server).await, 201);
    let id = agent["agentId"].as_str().unwrap();
    let node = OwnedNode::open(&agent);
    send(&server, &agent, "work", WORK).await;
    assert_eq!(users(&timeout(WAIT, requests.recv()).await.unwrap().unwrap()), [WORK]);
    let (effects, tool) = wait_for_tool(&fixture).await;
    body(operate(&server, &agent, "release").await, 200);
    node.assert_exited().await;
    tool.assert_exited().await;
    fs::rename(fixture.path("dock"), fixture.path("moved-dock")).unwrap();
    let refused = body(resume(&server, id).await, 502);
    assert_eq!(refused["failure"]["code"], "cwd-unavailable");
    assert!(refused.get("pid").is_none());
    let history = body(get_over_tcp(server.addr(), &format!("{HISTORY}/{id}")).await, 200);
    assert_eq!(history["status"], "released");
    assert_eq!(transcript(&history), [("user", WORK)]);
    assert_eq!(fs::read_to_string(fixture.path("moved-dock/tool-effects.txt")).unwrap(), effects);
    assert!(!fixture.path("tool-effects.txt").exists());
    assert!(requests.try_recv().is_err());
    drop((server, provider));
    fixture.close().await;
}

#[tokio::test]
async fn rejects_missing_corrupt_or_incomplete_sqlite_without_replacing_records() {
    // P48: all three inputs began as separate real Agents. Invalid SQLite must
    // not be recreated, migrated, or silently replaced by a fresh conversation.
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    let (provider, mut requests) = answer_provider().await;
    fixture.configure_model(&format!("http://{}/v1", provider.addr()));
    let server = TestServer::start(&Config::load(&source).unwrap()).await;
    body(post_json_over_tcp(server.addr(), "/api/docks", &json!({
        "id":"runtime-dock", "path": fixture.path("dock"),
    }).to_string()).await, 200);
    for defect in ["missing", "corrupt", "incomplete"] {
        let agent = body(post_json_over_tcp(server.addr(), CREATE, &json!({
            "dockId":"runtime-dock", "name":defect, "model":"fixture/mechanical",
        }).to_string()).await, 201);
        let id = agent["agentId"].as_str().unwrap();
        let process = OwnedNode::open(&agent);
        body(operate(&server, &agent, "release").await, 200);
        process.assert_exited().await;
        let storage = fixture.durable_root().join(id);
        let database = storage.join("conversation.sqlite");
        let before_metadata = fixture.history_record(id).unwrap();
        let before_database = match defect {
            "missing" => { fs::remove_file(&database).unwrap(); None }
            "corrupt" => {
                // A surviving valid WAL could reconstruct the old pages over
                // the damaged database. This fault is intentionally unrecoverable.
                for sidecar in ["conversation.sqlite-wal", "conversation.sqlite-shm"] {
                    match fs::remove_file(storage.join(sidecar)) {
                        Ok(()) => (),
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                        Err(error) => panic!("remove test-owned SQLite sidecar: {error}"),
                    }
                }
                let bytes = b"not a SQLite database; keep unchanged".to_vec();
                fs::write(&database, &bytes).unwrap();
                Some(bytes)
            }
            "incomplete" => {
                let result = Command::new(node()).args(["--input-type=module", "-e", r#"
                    import { DatabaseSync } from 'node:sqlite';
                    const db = new DatabaseSync(process.argv[1]);
                    db.exec('DELETE FROM conversations; PRAGMA wal_checkpoint(TRUNCATE)');
                    db.close();
                "#]).arg(&database).output().unwrap();
                assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
                Some(fs::read(&database).unwrap())
            }
            _ => unreachable!(),
        };
        let response = body(resume(&server, id).await, 502);
        assert_eq!(response["failure"]["code"], format!("storage-{defect}"));
        assert!(response.get("pid").is_none());
        assert_eq!(fixture.history_record(id).unwrap(), before_metadata);
        assert_eq!(fs::read(&database).ok(), before_database);
        let history_error = body(get_over_tcp(server.addr(), &format!("{HISTORY}/{id}")).await, 502);
        assert_eq!(history_error["code"], format!("storage-{defect}"));
        let list = body(get_over_tcp(server.addr(), &format!("{HISTORY}?q={defect}")).await, 200);
        assert_eq!(list["total"], 1);
        assert_eq!(list["agents"][0]["agentId"], id);
        assert_eq!(list["agents"][0]["conversationId"], agent["conversationId"]);
        assert_eq!(fixture.history_record(id).unwrap(), before_metadata);
        assert_eq!(fs::read(&database).ok(), before_database);
    }
    let history = body(get_over_tcp(server.addr(), HISTORY).await, 200);
    let items = history["agents"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    for name in ["missing", "corrupt", "incomplete"] { assert!(items.iter().any(|agent| agent["name"] == name)); }
    assert_eq!(fs::read_dir(fixture.durable_root()).unwrap().count(), 3);
    assert!(requests.try_recv().is_err());
    drop((server, provider));
    fixture.close().await;
}
