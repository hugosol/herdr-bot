//! Approved seams: S1 public Agent HTTP/SSE, S2 real Node/SQLite, S3 loopback provider.
#[path = "auth_errors.rs"]
mod auth_errors;
#[path = "proxy.rs"]
mod proxy;
#[path = "interaction.rs"]
mod interaction;
#[path = "history_resume.rs"]
mod history_resume;
#[path = "tools.rs"]
mod tools;
#[path = "windows_exit.rs"]
mod windows_exit;
#[path = "confirm.rs"]
mod confirm;
#[path = "native_scheduler.rs"]
mod native_scheduler;

use super::common::{TestServer, get_over_tcp, post_json_over_tcp};
use pi_argonauts::Config;
use serde_json::{Value, json};
use std::{env, fs, path::{Path, PathBuf}, process::Command, time::Duration};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows_sys::Win32::{Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT}, System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject}};
use tokio::time::timeout;

const CLI: &str = "pi-durable/dist/cli.mjs";
const CREATE: &str = "/api/agents/console";
const LAUNCH_WAIT: Duration = Duration::from_secs(40);
const WAIT: Duration = Duration::from_secs(8);

fn node() -> PathBuf {
    env::split_paths(&env::var_os("PATH").expect("installed Node on PATH"))
        .map(|line| line.join("node.exe"))
        .find(|path| path.is_absolute() && path.is_file())
        .expect("installed Node executable")
}

struct Fixture {
    root: super::common::TempDir,
}

impl Fixture {
    fn new() -> Self { Self { root: super::common::TempDir::new("pi-durable-runtime") } }

    fn path(&self, path: &str) -> PathBuf { self.root.path().join(path) }

    fn data_root(&self) -> PathBuf { self.path("local/sqlite-root") }

    fn durable_root(&self) -> PathBuf { self.data_root().join("pi-durable-native") }

    fn history_db(&self, flags: rusqlite::OpenFlags) -> rusqlite::Connection {
        rusqlite::Connection::open_with_flags(self.data_root().join("pi-argonauts.db"), flags).unwrap()
    }

    fn history_record(&self, id: &str) -> Option<Value> {
        use rusqlite::OptionalExtension;
        self.history_db(rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).query_row(
            "SELECT json_object('agentId', agent_id, 'conversationId', conversation_id,
                'anchorConversationId', anchor_conversation_id, 'launchRunId', launch_run_id,
                'runtimeKind', runtime_kind, 'purpose', purpose, 'name', name, 'dockId', dock_id,
                'cwd', cwd, 'model', model, 'thinking', thinking, 'sourceTaskId', source_task_id,
                'launchOptions', json(launch_options), 'instructions', instructions,
                'firstRecordedAt', first_recorded_at) FROM inner_agents WHERE agent_id = ?1",
            [id], |row| Ok(serde_json::from_str(row.get_ref(0)?.as_str().unwrap()).unwrap()),
        ).optional().unwrap()
    }

    fn config_source(&self, executable: &Path) -> PathBuf {
        self.config_source_in(executable, Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap())
    }

    fn config_source_in(&self, executable: &Path, project: &Path) -> PathBuf {
        fs::create_dir(self.path("local")).unwrap();
        fs::create_dir(self.path("dock")).unwrap();
        let quote = |path: &Path| toml::Value::String(path.to_str().unwrap().to_owned()).to_string();
        let filename = executable.file_name().unwrap().to_str().unwrap();
        fs::write(self.path("local/override.toml"), format!(r#"
            core.roots.project = {}
            core.roots.runtime = {}
            environment.core.node.executable = {{ type = 'file', entry = '${{core.roots.runtime}}/{filename}' }}
            core.roots.data = 'sqlite-root'
        "#, quote(project), quote(executable.parent().unwrap()))).unwrap();
        let source = self.path("bot.toml");
        let entries = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("agent-host");
        let observer = self.observe_worker(&entries.join("herdr-app/index.mts"));
        fs::write(&source, format!(r#"
            local_file = 'local/override.toml'
            core.server.listen_addr = '127.0.0.1:49152'
            core.agent_host.active = 'app'
            core.agent_host.implementations.app.entry = '{}'
            core.agent_host.implementations.app.config.workspace_name = 'absent'
            core.agent_host.implementations.app.config.app_executable = 'missing-herdr-app.exe'
            core.agent_host.implementations.app.config.core_executable = 'missing-hc.exe'
            core.agent_host.implementations.tui.entry = '{}'
            core.agent_host.implementations.tui.config.workspace_name = 'absent'
            core.roots.data = 'wrong-storage'
            core.agent.pi-durable.auth_file = 'auth.json'
            core.agent.harnesses.omp = 'owned-omp'
            core.agent.harnesses.pi = 'owned-pi'
            core.agent.toolkit = 'owned-toolkit'
            mdns.enabled = false
            operations.start.script = './unused.bat'
            operations.start.working_directory = '.'
            operations.stop.script = './unused.bat'
            operations.stop.working_directory = '.'
        "#, observer.display(), entries.join("herdr-tui/index.mts").display())).unwrap();
        fs::write(self.path("auth.json"), r#"{"fixture":{"type":"api_key","key":"owned-test-key"}}"#).unwrap();
        source
    }

    // The resident host shares the config directory with this fixture.
    // Record its PID separately from each independently owned durable Agent.
    fn observe_worker(&self, entry: &Path) -> PathBuf {
        let observer = self.path("observe-worker.mjs");
        fs::write(&observer, format!(r#"
            import {{ appendFileSync }} from 'node:fs';
            import {{ pathToFileURL }} from 'node:url';
            const host = await import(pathToFileURL({}).href);
            appendFileSync(new URL('./workers', import.meta.url), process.pid + '\n');
            export default host.default;
        "#, serde_json::to_string(entry).unwrap())).unwrap();
        observer
    }

    fn append_local(&self, settings: &str) {
        use std::io::Write;
        let mut local = fs::OpenOptions::new().append(true).open(self.path("local/override.toml")).unwrap();
        writeln!(local, "\n{settings}").unwrap();
    }

    fn native_driver(&self, driver: &str) -> PathBuf {
        let source = self.config_source_in(&node(), self.root.path());
        let cli = self.path(CLI);
        fs::create_dir_all(cli.parent().unwrap()).unwrap();
        fs::write(cli, driver).unwrap();
        self.append_local(&format!("core.agent.pi-durable.native_workflow.module = '../{CLI}'"));
        source
    }

    fn remove_native_workflow(&self) {
        let local = self.path("local/override.toml");
        let config = fs::read_to_string(&local).unwrap();
        let without_native = config.lines().filter(|line| !line.starts_with("core.agent.pi-durable.native_workflow.module")).collect::<Vec<_>>().join("\n");
        fs::write(local, without_native).unwrap();
    }

    async fn close(self) {
        // TestServer::drop schedules cancellation. Let the executor finish
        // dropping the router while we wait on the Worker's actual handle.
        let workers = self.path("workers");
        if workers.exists() {
            for pid in fs::read_to_string(workers).unwrap().lines() {
                let pid = pid.parse().unwrap();
                let raw = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
                if raw.is_null() {
                    // Earlier server generations may already have exited.
                    assert_eq!(std::io::Error::last_os_error().raw_os_error(), Some(87));
                    continue;
                }
                let worker = unsafe { OwnedHandle::from_raw_handle(raw) };
                let status = tokio::task::spawn_blocking(move || unsafe {
                    WaitForSingleObject(worker.as_raw_handle(), WAIT.as_millis() as u32)
                }).await.unwrap();
                assert_eq!(status, WAIT_OBJECT_0, "AgentHost Worker {pid} did not exit");
            }
        }
        fs::remove_dir_all(self.root.path()).expect("remove isolated runtime fixture after process exit");
    }

    fn configure_model(&self, base_url: &str) {
        fs::write(self.path("models.json"), json!({"providers":{"fixture":{
            "baseUrl":base_url, "api":"openai-completions", "models":[{"id":"mechanical"}]
        }}}).to_string()).unwrap();
    }

    async fn launch(&self, server: &TestServer) -> super::common::HttpResponse {
        let response = post_json_over_tcp(server.addr(), "/api/docks", &json!({
            "id":"runtime-dock", "path": self.path("dock")
        }).to_string()).await;
        assert_eq!(response.status, 200, "{}", response.body);
        timeout(LAUNCH_WAIT, post_json_over_tcp(server.addr(), CREATE, &json!({
            "dockId":"runtime-dock", "name":"Owned durable Agent", "model":"fixture/mechanical"
        }).to_string())).await.expect("bounded Agent launch")
    }
}

async fn view(server: &TestServer, agent_id: &str) -> Value {
    let response = get_over_tcp(server.addr(), &format!("{CREATE}/{agent_id}")).await;
    assert_eq!(response.status, 200, "{}", response.body);
    serde_json::from_str(&response.body).unwrap()
}

#[tokio::test]
async fn initializes_real_conversation_without_herdr_or_session_registration() {
    // P9/P33: starting a process isn't evidence of a ready Agent. The public
    // receipt must resolve to an independently readable native conversation
    // under the overridden data root before any input or registration.
    let fixture = Fixture::new();
    let executable = fixture.path("custom-runtime.exe");
    fs::copy(node(), &executable).unwrap();
    let source = fixture.config_source(&executable);
    fs::write(fixture.path("setup.toml"), r#"[core.node.executable]
type = 'file'
entry = '${core.roots.runtime}/wrong/node.exe'
"#).unwrap();
    let provider = TestServer::start_app(axum::Router::new()).await;
    fixture.configure_model(&format!("http://{}/v1", provider.addr()));
    let config = Config::load(&source).unwrap();
    let server = TestServer::start(&config).await;
    let response = fixture.launch(&server).await;
    assert_eq!(response.status, 201, "{}", response.body);
    let agent: Value = serde_json::from_str(&response.body).unwrap();
    let process = OwnedNode::open(&agent);
    assert_eq!(process.image().canonicalize().unwrap(), executable.canonicalize().unwrap());
    let agent_id = agent["agentId"].as_str().unwrap();
    let instance = agent["runId"].as_str().unwrap();
    let conversation = agent["conversationId"].as_u64().unwrap();
    assert_ne!(agent_id, instance);
    assert_ne!(agent_id, conversation.to_string());
    assert_ne!(instance, conversation.to_string());
    assert_eq!(agent["status"], "ready");
    assert_eq!(view(&server, agent_id).await, agent);
    assert!(!fixture.path("wrong-storage").exists());
    let storage = fixture.durable_root().join(agent_id);
    assert!(!storage.join("agent.json").exists());
    let metadata = fixture.history_record(agent_id).unwrap();
    assert_eq!(metadata["agentId"], agent_id);
    assert_eq!(metadata["conversationId"], conversation);
    assert_eq!(metadata["name"], "Owned durable Agent");
    assert!(metadata["launchRunId"].is_null());
    assert!(!metadata.to_string().contains(instance));
    let history = get_over_tcp(server.addr(), &format!("{CREATE}/history")).await;
    assert_eq!(history.status, 200, "{}", history.body);
    let history: Value = serde_json::from_str(&history.body).unwrap();
    assert_eq!(history["agents"][0]["agentId"], agent_id);
    assert_eq!(history["agents"][0]["status"], "ready");
    assert!(history["agents"][0].get("runId").is_none());
    let result = Command::new(node()).args(["--input-type=module", "-e", r#"
        import { DatabaseSync } from 'node:sqlite';
        const db = new DatabaseSync(process.argv[1], { readOnly: true });
        const row = db.prepare('select record from conversations where id = ?').get(Number(process.argv[2]));
        if (JSON.parse(row.record).id !== Number(process.argv[2])) process.exitCode = 1;
    "#]).arg(storage.join("conversation.sqlite")).arg(conversation.to_string()).output().unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    drop((server, provider));
    process.assert_exited().await;
    fixture.close().await;
}

#[tokio::test]
async fn accepts_input_and_observes_native_answer_over_sse() {
    // P9: the request text must reach pi-ai, and the assistant answer must
    // be visible on SSE and in native SQLite, not an echoed HTTP input.
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    let (received, mut requests) = tokio::sync::mpsc::unbounded_channel();
    let gate = std::sync::Arc::new(tokio::sync::Notify::new());
    let release = gate.clone();
    let provider = TestServer::start_app(axum::Router::new().route("/v1/chat/completions", axum::routing::post(move |
        headers: axum::http::HeaderMap, axum::Json(body): axum::Json<Value>
    | {
        let received = received.clone();
        let gate = gate.clone();
        async move {
            let authorized = headers.get("authorization").is_some_and(|header| header == "Bearer owned-test-key");
            received.send((body, authorized)).unwrap();
            gate.notified().await;
            ([("content-type", "text/event-stream")], concat!(
                "data: {\"id\":\"completion-1\",\"object\":\"chat.completion.chunk\",\"created\":1,\"model\":\"mechanical\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"受控答复\"},\"finish_reason\":null}]}\n\n",
                "data: {\"id\":\"completion-1\",\"object\":\"chat.completion.chunk\",\"created\":1,\"model\":\"mechanical\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
                "data: [DONE]\n\n"
            ))
        }
    }))).await;
    fixture.configure_model(&format!("http://{}/v1", provider.addr()));
    let server = TestServer::start(&Config::load(&source).unwrap()).await;
    let response = fixture.launch(&server).await;
    assert_eq!(response.status, 201, "{}", response.body);
    let agent: Value = serde_json::from_str(&response.body).unwrap();
    let process = OwnedNode::open(&agent);
    let agent_id = agent["agentId"].as_str().unwrap();
    let mut events = super::common::sse::SseConnection::open(server.addr(), &format!("{CREATE}/{agent_id}/events"), &[]).await;
    let first = events.next_named_frame().await;
    first.named("snapshot");
    assert_eq!(first.json()["status"], "ready");
    assert_eq!(first.json()["messages"], json!([]));

    let text = "你好，裸连。\n  Keep this indent.";
    let response = timeout(WAIT, post_json_over_tcp(server.addr(), &format!("{CREATE}/{agent_id}/input"), &json!({
        "runId": agent["runId"], "requestId":"first-input", "text":text
    }).to_string())).await.unwrap();
    assert_eq!(response.status, 202, "{}", response.body);
    let receipt: Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(receipt["agentId"], agent_id);
    assert_eq!(receipt["runId"], agent["runId"]);
    assert_eq!(receipt["requestId"], "first-input");
    assert!(receipt["submissionId"].as_u64().is_some());
    let Ok(Some((request, authorized))) = timeout(WAIT, requests.recv()).await else {
        panic!("the selected provider did not receive the input; Agent: {}", view(&server, agent_id).await);
    };
    assert!(authorized, "Pi auth selection did not reach the controlled provider");
    assert_eq!(request["model"], "mechanical");
    let user = request["messages"].as_array().unwrap().iter().find(|m| m["role"] == "user").unwrap();
    assert_eq!(user["content"], text);
    release.notify_one();

    let observed = timeout(WAIT, async {
        loop {
            let event = events.next_named_frame().await;
            event.named("snapshot");
            let data = event.json();
            assert_eq!(data["agentId"], agent_id);
            assert_eq!(data["runId"], agent["runId"]);
            assert_eq!(data["conversationId"], agent["conversationId"]);
            if data["messages"].as_array().unwrap().iter().any(|m| m["role"] == "assistant") { break data; }
        }
    }).await.unwrap();
    let history: Vec<_> = observed["messages"].as_array().unwrap().iter()
        .map(|m| (m["role"].as_str().unwrap(), m["text"].as_str().unwrap())).collect();
    assert_eq!(history, [("user", text), ("assistant", "受控答复")]);
    assert_eq!(view(&server, agent_id).await["messages"], observed["messages"]);
    let storage = fixture.durable_root().join(agent_id);
    let raw = Command::new(node()).args(["--input-type=module", "-e", r#"
        import { DatabaseSync } from 'node:sqlite';
        const db = new DatabaseSync(process.argv[1], { readOnly: true });
        const rows = db.prepare('select record from entries where conversation_id = ? order by id').all(Number(process.argv[2]));
        console.log(JSON.stringify(rows.flatMap(({ record }) => JSON.parse(record).model ?? [])
            .filter(m => m.role === 'user' || m.role === 'assistant')
            .map(m => [m.role, typeof m.content === 'string' ? m.content : m.content.filter(p => p.type === 'text').map(p => p.text).join('')])));
    "#]).arg(storage.join("conversation.sqlite")).arg(agent["conversationId"].to_string()).output().unwrap();
    assert!(raw.status.success(), "{}", String::from_utf8_lossy(&raw.stderr));
    assert_eq!(serde_json::from_slice::<Value>(&raw.stdout).unwrap(), json!([["user",text],["assistant","受控答复"]]));
    let mut registrations = super::common::sse::SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
    assert_eq!(registrations.next_named_frame().await.json()["sessions"], json!([]));
    drop((events, registrations, server, provider));
    process.assert_exited().await;
    fixture.close().await;
}

#[tokio::test]
async fn auth_errors_preserves_unexpected_node_exit_on_the_original_run() {
    // P43: an already initialized Agent must not stay ready or lose the
    // independent process failure. Inject exit through the retained Node handle.
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    let provider = TestServer::start_app(axum::Router::new()).await;
    fixture.configure_model(&format!("http://{}/v1", provider.addr()));
    let server = TestServer::start(&Config::load(&source).unwrap()).await;
    let response = fixture.launch(&server).await;
    assert_eq!(response.status, 201, "{}", response.body);
    let agent: Value = serde_json::from_str(&response.body).unwrap();
    let process = OwnedNode::open(&agent);
    let id = agent["agentId"].as_str().unwrap();
    let mut events = super::common::sse::SseConnection::open(server.addr(), &format!("{CREATE}/{id}/events"), &[]).await;
    assert_eq!(events.next_named_frame().await.json()["status"], "ready");
    assert_ne!(unsafe { TerminateProcess(process.0.as_raw_handle(), 23) }, 0);
    process.assert_exited().await;
    let failed = events.next_named_frame().await.json();
    assert_eq!(failed["agentId"], id);
    assert_eq!(failed["runId"], agent["runId"]);
    assert_eq!(failed["conversationId"], agent["conversationId"]);
    assert_eq!(failed["status"], "failed");
    assert_eq!(failed["failure"]["code"], "process-exited");
    assert_eq!(failed["failure"]["exitCode"], 23);
    assert_eq!(failed["failure"]["message"], "pi-durable 进程已退出。");
    assert_eq!(view(&server, id).await, failed);
    let reply = post_json_over_tcp(server.addr(), &format!("{CREATE}/{id}/input"), &json!({
        "runId": agent["runId"], "requestId":"after-exit", "text":"Do not submit"
    }).to_string()).await;
    assert_eq!(reply.status, 409, "{}", reply.body);
    assert!(fixture.durable_root().join(id).join("conversation.sqlite").is_file());
    drop((events, server, provider));
    fixture.close().await;
}

#[tokio::test]
async fn unset_pi_directory_reports_the_missing_key_only_when_launching() {
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    fixture.append_local("core.agent.harnesses.pi = '/*unset*/'\ncore.agent.pi-durable.auth_file = '${core.agent.harnesses.pi}/auth.json'");
    let server = TestServer::start(&Config::load(&source).unwrap()).await;
    let response = fixture.launch(&server).await;
    assert_eq!(response.status, 503, "{}", response.body);
    let error: Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(error["code"], "durable-not-configured");
    assert!(error["message"].as_str().unwrap().contains("core.agent.harnesses.pi"));
    drop(server);
    fixture.close().await;
}

#[tokio::test]
async fn broken_native_workflow_reference_blocks_chief_but_not_direct_agent() {
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    let provider = TestServer::start_app(axum::Router::new()).await;
    fixture.configure_model(&format!("http://{}/v1", provider.addr()));
    let key = "core.agent.pi-durable.native_workflow.module";
    fixture.append_local(&format!("{key} = '${{core.roots.workflow}}/module.mjs'\ncore.server.proxy = '/*unset*/'"));
    fs::create_dir_all(fixture.path("meta-data")).unwrap();
    fs::write(fixture.path("meta-data/task-options.toml"), include_str!("../../../meta-data/task-options.toml")).unwrap();
    fs::write(fixture.path("meta-data/tasks.json"), json!({"tasks":[{
        "id":"chief-bot", "name":"Chief", "harness":"pi-durable", "taskType":"chief",
        "model":"gpt-6.2-sol", "thinking":"medium", "skill":null, "prompt":""
    }]}).to_string()).unwrap();
    let server = TestServer::start(&Config::load(&source).unwrap()).await;
    let response = fixture.launch(&server).await;
    assert_eq!(response.status, 201, "{}", response.body);
    let direct: Value = serde_json::from_str(&response.body).unwrap();
    let process = OwnedNode::open(&direct);
    let response = post_json_over_tcp(server.addr(), CREATE, r#"{"taskId":"chief-bot","dockId":"runtime-dock","purpose":"chief"}"#).await;
    assert_eq!(response.status, 503, "{}", response.body);
    let rejected: Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(rejected["code"], "durable-workflow-not-configured");
    let message = rejected["message"].as_str().unwrap();
    assert!(message.contains(key) && message.contains("core.roots.workflow"), "{message}");
    assert_eq!(view(&server, direct["agentId"].as_str().unwrap()).await["status"], "ready");
    drop((server, provider));
    process.assert_exited().await;
    fixture.close().await;
}

#[tokio::test]
async fn missing_bundle_rejects_launch_even_when_the_source_cli_exists() {
    let fixture = Fixture::new();
    let project = fixture.path("source-only");
    fs::create_dir_all(project.join("pi-durable")).unwrap();
    fs::write(project.join("pi-durable/cli.mjs"), "throw new Error('source CLI must not run');").unwrap();
    let source = fixture.config_source_in(&node(), &project);
    let server = TestServer::start(&Config::load(&source).unwrap()).await;
    let failed = expect_launch_failure(&fixture, &server, "cli-not-found").await;
    let message = failed["failure"]["message"].as_str().unwrap();
    assert!(message.contains("lib/pi-durable.mjs"), "{message}");
    assert!(message.contains(CLI), "{message}");
    assert!(message.contains("npm --prefix pi-durable run build"), "{message}");
    drop(server);
    fixture.close().await;
}

#[tokio::test]
async fn auth_errors_missing_configured_node_does_not_fall_back_to_path() {
    // P33/P43: PATH contains a working Node, but the explicit configuration
    // is authoritative. Falling back would wrongly accept this launch.
    let fixture = Fixture::new();
    let source = fixture.config_source(&fixture.path("missing/node.exe"));
    // A business router requires the shared Node runtime.
    let config = Config::load(&source).unwrap();
    let sessions = pi_argonauts::sessions::SessionsState::with_policy(config.sessions.policy());
    let Err(error) = pi_argonauts::try_app_with_state(&config, std::sync::Arc::new(pi_argonauts::SystemPowerOff), std::sync::Arc::new(sessions))
        else { panic!("missing configured Node must prevent startup"); };
    assert!(error.to_string().contains("environment.core.node"), "{error:#}");
    assert!(!fixture.path("workers").exists());
    assert!(!fixture.durable_root().exists());
    fixture.close().await;
}

#[tokio::test]
async fn auth_errors_unusable_data_root_does_not_publish_initialized_agent() {
    // P33/P43: block only pi-durable storage, not the server's own database.
    // Neither the main-config location nor an in-memory database may stand in for it.
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    let provider = TestServer::start_app(axum::Router::new()).await;
    fixture.configure_model(&format!("http://{}/v1", provider.addr()));
    let obstruction = fixture.durable_root();
    fs::create_dir_all(obstruction.parent().unwrap()).unwrap();
    fs::write(&obstruction, b"owned obstruction").unwrap();
    let server = TestServer::start(&Config::load(&source).unwrap()).await;
    expect_launch_failure(&fixture, &server, "storage-initialization").await;
    assert_eq!(fs::read(obstruction).unwrap(), b"owned obstruction");
    assert!(!fixture.path("wrong-storage").exists());
    drop((server, provider));
    fixture.close().await;
}

async fn expect_launch_failure(fixture: &Fixture, server: &TestServer, code: &str) -> Value {
    let response = fixture.launch(server).await;
    assert_eq!(response.status, 502, "{}", response.body);
    let failed: Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(failed["status"], "failed");
    assert_eq!(failed["failure"]["code"], code);
    assert!(failed.get("conversationId").is_none());
    assert!(failed.get("pid").is_none());
    assert_ne!(failed["agentId"].as_str().unwrap(), failed["runId"].as_str().unwrap());
    let id = failed["agentId"].as_str().unwrap();
    assert_eq!(view(server, id).await, failed);
    assert!(fixture.history_record(id).is_none());
    failed
}

mod launch {
    use super::*;

    #[tokio::test]
    async fn saves_pi_durable_as_a_task_harness() {
        // S1 / P2: a new selectable harness must survive a public save and independent read.
        // A catalog-only implementation (or fallback to Pi) cannot pass both observations.
        let fixture = Fixture::new();
        let source = fixture.config_source(&node());
        fs::create_dir_all(fixture.path("meta-data")).unwrap();
        fs::write(fixture.path("meta-data/task-options.toml"), include_str!("../../../meta-data/task-options.toml")).unwrap();
        let server = TestServer::start(&Config::load(&source).unwrap()).await;
        let saved = post_json_over_tcp(server.addr(), "/api/tasks", &json!({
            "name":"Owned launch Task", "harness":"pi-durable",
            "taskType":"normal", "model":"gpt-6.2-sol", "thinking":"medium", "prompt":"Fixed launch directive"
        }).to_string()).await;
        assert_eq!(saved.status, 200, "{}", saved.body);
        let saved: Value = serde_json::from_str(&saved.body).unwrap();
        assert!(saved["options"]["harnesses"].as_array().unwrap().contains(&json!("pi-durable")));
        let id = saved["tasks"][0]["id"].as_str().unwrap();
        let read = get_over_tcp(server.addr(), &format!("/api/tasks/{id}")).await;
        assert_eq!(read.status, 200, "{}", read.body);
        let task: Value = serde_json::from_str(&read.body).unwrap();
        assert_eq!(task["task"]["harness"], "pi-durable");
        assert_eq!(task["task"]["thinking"], "medium");
        drop(server);
        fixture.close().await;
    }

    #[tokio::test]
    async fn rejects_incompatible_task_and_direct_launch_options() {
        // S1 / P8: use a valid Pi Suite and known Skill to distinguish lack of
        // durable support from a missing option; exercise direct callers too.
        let fixture = Fixture::new();
        let source = fixture.config_source(&node());
        fs::create_dir_all(fixture.path("meta-data")).unwrap();
        fs::write(fixture.path("meta-data/task-options.toml"), include_str!("../../../meta-data/task-options.toml")).unwrap();
        super::super::common::write_suite(&fixture.path("meta-data/suites"), "pi-tools", json!({
            "name":"Fixture","harness":"pi","codemode":"on"
        }));
        let server = TestServer::start(&Config::load(&source).unwrap()).await;
        let original = json!({"name":"Fixture", "harness":"pi-durable", "model":"gpt-6.2-sol"});
        for (field, value) in [("suite", json!("pi-tools")), ("skill", json!("teach")), ("extensions", json!(["pi-connect-argo"]))] {
            let mut task = original.clone();
            task[field] = value.clone();
            let response = post_json_over_tcp(server.addr(), "/api/tasks", &task.to_string()).await;
            assert_eq!(response.status, 400, "{field}: {}", response.body);
            let mut direct = json!({"dockId":"dock", "name":"Fixture", "model":"fixture/mechanical"});
            direct[field] = value;
            let response = post_json_over_tcp(server.addr(), CREATE, &direct.to_string()).await;
            assert_eq!(response.status, 422, "{field}: {}", response.body);
        }
        let legacy = post_json_over_tcp(server.addr(), "/api/tasks", &json!({
            "name":"Existing Pi Task", "harness":"pi", "skill":"teach", "suite":"pi-tools"
        }).to_string()).await;
        assert_eq!(legacy.status, 200, "{}", legacy.body);
        let saved: Value = serde_json::from_str(&legacy.body).unwrap();
        let route = format!("/api/tasks/{}", saved["tasks"][0]["id"].as_str().unwrap());
        for change in [original.clone(), json!({"name":"Fixture", "harness":"pi-durable", "model":"gpt-6.2-sol", "suite":null})] {
            let response = super::super::common::request_json_over_tcp(server.addr(), "PUT", &route, Some(&change.to_string())).await;
            assert_eq!(response.status, 400, "omission cannot clear previous choices: {}", response.body);
        }
        let read = get_over_tcp(server.addr(), &route).await;
        let task: Value = serde_json::from_str(&read.body).unwrap();
        assert_eq!(task["task"]["harness"], "pi");
        assert_eq!(task["task"]["suite"], "pi-tools");
        assert_eq!(task["task"]["skill"], "teach");
        let mut explicit = original.clone();
        explicit["suite"] = Value::Null;
        explicit["skill"] = Value::Null;
        let changed = super::super::common::request_json_over_tcp(server.addr(), "PUT", &route, Some(&explicit.to_string())).await;
        assert_eq!(changed.status, 200, "explicit removal: {}", changed.body);
        let mut stored = original;
        stored["id"] = json!("incompatible");
        stored["taskType"] = json!("normal");
        stored["thinking"] = json!("medium");
        stored["prompt"] = json!("");
        stored["suite"] = json!("pi-tools");
        stored["skill"] = json!("teach");
        fs::write(fixture.path("meta-data/tasks.json"), json!({"tasks":[stored]}).to_string()).unwrap();
        let reply = post_json_over_tcp(server.addr(), CREATE, r#"{"taskId":"incompatible","dockId":"dock"}"#).await;
        assert_eq!(reply.status, 400, "{}", reply.body);
        assert_eq!(serde_json::from_str::<Value>(&reply.body).unwrap()["code"], "durable-options-unsupported");
        assert!(!fixture.durable_root().exists());
        drop(server);
        fixture.close().await;
    }

    #[tokio::test]
    async fn rejects_durable_through_herdr_launch_and_mismatched_trigger_snapshot() {
        // S1/S2 / P49: configured targets reach each public entry, not an
        // earlier missing-target rejection. Any fallback into Herdr is observable.
        let fixture = Fixture::new();
        let source = fixture.config_source(&node());
        let host = super::super::common::HerdrFixture::new("durable-no-herdr");
        let mut config = Config::load(&source).unwrap();
        config.agent_host = crate::common::tui(host.executable());
        let tui = config.agent_host.implementations.get_mut("tui").unwrap();
        tui.entry = fixture.observe_worker(&tui.entry);
        fs::create_dir_all(fixture.path("meta-data")).unwrap();
        fs::write(fixture.path("meta-data/task-options.toml"), include_str!("../../../meta-data/task-options.toml")).unwrap();
        let task = |id, harness, role, model| json!({"id":id,"name":id,"harness":harness,
            "taskType":role,"model":model,"thinking":"default","skill":null,"prompt":""});
        fs::write(fixture.path("meta-data/tasks.json"), json!({"tasks":[
            task("chief-bot", "pi-durable", "chief", "gpt-6.2-sol"),
            task("manager", "omp", "manager", "default"),
            task("durable-manager", "pi-durable", "manager", "gpt-6.2-sol"),
            task("durable-worker", "pi-durable", "normal", "gpt-6.2-sol")
        ]}).to_string()).unwrap();
        for relative in ["owned-omp/extensions/herdr-omp-agent-state.ts", "owned-toolkit/entrypoints/omp/model-cost.ts",
            "owned-toolkit/entrypoints/omp-auto/manager-agent.ts", "owned-toolkit/entrypoints/omp-auto/connect-argo.ts"] {
            let path = fixture.path(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "export default function() {};").unwrap();
        }
        fs::create_dir_all(&config.scheduler.bot_directory).unwrap();
        fs::write(config.scheduler.bot_directory.join("worker.json"), json!({"id":"worker", "name":"Worker",
            "when":"", "description":"", "input_rule":"", "output_rule":"", "task_id":"durable-worker"}).to_string()).unwrap();
        fs::create_dir_all(&config.scheduler.map_directory).unwrap();
        fs::write(config.scheduler.map_directory.join("owned.json"), json!({"title":"Owned", "description":"", "variables":[], "nodes":{
            "A":{"title":"Worker", "bot_id":"worker", "input_message":"", "blocked_by":[], "dock":"selected"}
        }}).to_string()).unwrap();
        let server = TestServer::start(&config).await;
        let response = post_json_over_tcp(server.addr(), "/api/docks", &json!({"id":"selected", "path":fixture.path("dock")}).to_string()).await;
        assert_eq!(response.status, 200, "{}", response.body);
        for (task_id, label) in [("chief-bot", "Chief"), ("durable-worker", "Agent")] {
            let preview = post_json_over_tcp(server.addr(), "/api/agents/preview", &json!({"dock":"selected", "taskId":task_id}).to_string()).await;
            assert_eq!(preview.status, 200, "{}", preview.body);
            let preview: Value = serde_json::from_str(&preview.body).unwrap();
            assert_eq!(preview["name"], format!("{label} · {}", preview["agentNo"].as_str().unwrap()));
        }
        let chief = post_json_over_tcp(server.addr(), "/api/agents", r#"{"dock":"selected","taskId":"chief-bot","agentNo":"a7f3c2"}"#).await;
        assert_eq!(chief.status, 400, "{}", chief.body);
        assert_eq!(serde_json::from_str::<Value>(&chief.body).unwrap()["code"], "task-role-retired");
        let claim = get_over_tcp(server.addr(), "/api/chief").await;
        assert_eq!(serde_json::from_str::<Value>(&claim.body).unwrap(), json!({"current":null}));
        let trigger = post_json_over_tcp(server.addr(), "/api/triggers/validate-action", &json!({"action":{
            "type":"call_bot", "bot_id":"worker", "dock_id":"selected", "input":"Do not run", "file_inputs":[],
            "task_launch":{"harness":"omp", "suite":null, "model":"default", "thinking":"default", "skill":null,
                "prompt":""}
        }}).to_string()).await;
        assert_eq!(trigger.status, 400, "{}", trigger.body);
        assert_eq!(serde_json::from_str::<Value>(&trigger.body).unwrap()["code"], "task-launch-harness-mismatch");
        assert!(host.calls().is_empty(), "{:?}", host.calls());
        assert!(host.tabs().is_empty());
        assert!(!fixture.durable_root().exists());
        drop(server);
        drop(host);
        fixture.close().await;
    }

    #[tokio::test]
    async fn starts_preset_with_defaults_and_independent_overrides() {
        // S1/S2/S3 / P3, P5–P7, P10, P45: the public launch runs real Node and durable.
        // A missing override or silent trimming is exposed by independent request text and model capture.
        let fixture = Fixture::new();
        let source = fixture.config_source(&node());
        fs::create_dir_all(fixture.path("meta-data")).unwrap();
        fs::write(fixture.path("meta-data/tasks.json"), include_str!("../../../meta-data/tasks.json")).unwrap();
        let catalog = include_str!("../../../meta-data/task-options.toml")
            .replace("openai-codex/gpt-6.2-sol", "fixture/mechanical")
            .replace("openai-codex/gpt-6.3-astra", "fixture/other")
            .replace("openai-codex/gpt-6.1-sol", "fixture/missing");
        fs::write(fixture.path("meta-data/task-options.toml"), catalog).unwrap();
        let (received, mut requests) = tokio::sync::mpsc::unbounded_channel();
        let provider = TestServer::start_app(axum::Router::new().route("/v1/chat/completions", axum::routing::post(move |axum::Json(body): axum::Json<Value>| {
            let received = received.clone();
            async move {
                received.send(body).unwrap();
                ([("content-type", "text/event-stream")], concat!(
                    "data: {\"id\":\"owned-answer\",\"object\":\"chat.completion.chunk\",\"created\":1,\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"fixture answer\"},\"finish_reason\":\"stop\"}]}\n\n",
                    "data: [DONE]\n\n"
                ))
            }
        }))).await;
        fs::write(fixture.path("models.json"), json!({"providers":{"fixture":{
            "baseUrl":format!("http://{}/v1", provider.addr()), "api":"openai-completions",
            "models":[
                {"id":"mechanical", "reasoning":true, "compat":{"supportsReasoningEffort":true}},
                {"id":"other", "reasoning":true, "thinkingLevelMap":{"max":"max"}, "compat":{"supportsReasoningEffort":true}}
            ]
        }}}).to_string()).unwrap();
        let server = TestServer::start(&Config::load(&source).unwrap()).await;
        let preset = get_over_tcp(server.addr(), "/api/tasks/pi-durable-test").await;
        assert_eq!(preset.status, 200, "{}", preset.body);
        let task: Value = serde_json::from_str(&preset.body).unwrap();
        assert_eq!(task["task"]["harness"], "pi-durable");
        for dock in ["north", "south"] {
            fs::create_dir(fixture.path(dock)).unwrap();
            let response = post_json_over_tcp(server.addr(), "/api/docks", &json!({"id":dock, "path":fixture.path(dock)}).to_string()).await;
            assert_eq!(response.status, 200, "{}", response.body);
        }
        let saved = super::super::common::request_json_over_tcp(server.addr(), "PUT", "/api/tasks/pi-durable-test", Some(&json!({
            "name":"pi-durable-test", "harness":"pi-durable", "taskType":"normal", "defaultDock":"north",
            "prompt":"Default directive",
            "model":"gpt-6.2-sol", "thinking":"medium"
        }).to_string())).await;
        assert_eq!(saved.status, 200, "{}", saved.body);
        let mut owned = Vec::new();
        for (input, name, dock, model, thinking, text) in [
            (json!({"taskId":"pi-durable-test", "agentNo":"a7f3c2"}),
                "Agent · a7f3c2", "north", "mechanical", "medium", "Default directive"),
            (json!({"taskId":"pi-durable-test", "dockId":"south", "agentNo":"00a1b2", "quickTitle":"  overridden {agent.no}  ",
                "prompt":"New directive\nLine two", "input":"  Typed input\t尾  ", "model":"gpt-6.3-astra", "thinking":"max"}),
                "Agent · overridden {agent.no}", "south", "other", "max", "New directive\nLine two\n\n  Typed input\t尾  "),
        ] {
            let response = timeout(WAIT, post_json_over_tcp(server.addr(), CREATE, &input.to_string())).await.unwrap();
            assert_eq!(response.status, 201, "{}", response.body);
            let agent: Value = serde_json::from_str(&response.body).unwrap();
            let process = OwnedNode::open(&agent);
            let id = agent["agentId"].as_str().unwrap().to_owned();
            assert_eq!(agent["name"], name);
            assert_eq!(agent["status"], "ready");
            let actual = view(&server, &id).await;
            assert_eq!(actual["sourceTaskId"], "pi-durable-test");
            assert_eq!(actual["dockId"], dock);
            assert_eq!(actual["launchOptions"]["thinking"], thinking);
            let request = timeout(WAIT, requests.recv()).await.unwrap().unwrap();
            assert_eq!(request["model"], model);
            assert_eq!(request["reasoning_effort"], thinking);
            let user_messages: Vec<_> = request["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "user").collect();
            assert_eq!(user_messages.len(), 1);
            assert_eq!(user_messages[0]["content"], text);
            let metadata = fixture.history_record(&id).unwrap();
            assert_eq!(metadata["name"], name);
            assert_eq!(metadata["launchOptions"], actual["launchOptions"]);
            assert_eq!(metadata["sourceTaskId"], "pi-durable-test");
            assert_eq!(Path::new(metadata["cwd"].as_str().unwrap()).canonicalize().unwrap(), fixture.path(dock).canonicalize().unwrap());
            assert_eq!(metadata["model"], if dock == "north" { "fixture/mechanical" } else { "fixture/other" });
            if dock == "north" {
                assert_eq!(actual["launchOptions"], json!({"harness":"pi-durable", "model":"gpt-6.2-sol", "thinking":"medium",
                    "skill":null, "prompt":"Default directive", "input":null, "sendInitialMessage":true}));
            } else {
                assert_eq!(actual["launchOptions"], json!({"harness":"pi-durable", "model":"gpt-6.3-astra", "thinking":"max",
                    "skill":null, "prompt":"New directive\nLine two", "quickTitle":"overridden {agent.no}", "input":"  Typed input\t尾  ", "sendInitialMessage":true}));
            }
            assert!(!owned.iter().any(|(previous, _)| previous == &id));
            owned.push((id, process));
        }
        let history = get_over_tcp(server.addr(), "/api/agents/history").await;
        assert_eq!(history.status, 200, "{}", history.body);
        for (id, _) in &owned { assert!(!history.body.contains(id)); }
        // A Trigger must not acquire durable access by naming an active Agent.
        let trigger = post_json_over_tcp(server.addr(), "/api/triggers/validate-action", &json!({"action":{
            "type":"send_message", "target":{"type":"agent", "agent_id":owned[0].0}, "input":"not authorized here"
        }}).to_string()).await;
        assert_eq!(trigger.status, 400, "{}", trigger.body);
        assert_eq!(serde_json::from_str::<Value>(&trigger.body).unwrap()["code"], "durable-execution-unsupported");
        // A catalog-valid model that the native runtime cannot open must not
        // produce an initialized Agent or actually send the proposed prompt.
        let failed = timeout(WAIT, post_json_over_tcp(server.addr(), CREATE, &json!({
            "taskId":"pi-durable-test", "model":"gpt-6.1-sol", "thinking":"low", "input":"Must not reach provider"
        }).to_string())).await.unwrap();
        assert_eq!(failed.status, 502, "{}", failed.body);
        let failed: Value = serde_json::from_str(&failed.body).unwrap();
        assert_eq!(failed["failure"]["code"], "model-configuration");
        assert!(failed.get("conversationId").is_none());
        assert!(failed.get("pid").is_none());
        assert!(fixture.history_record(failed["agentId"].as_str().unwrap()).is_none());
        assert!(requests.try_recv().is_err());
        drop((server, provider));
        for (_, process) in owned { process.assert_exited().await; }
        fixture.close().await;
    }
}

struct OwnedNode(OwnedHandle);

impl OwnedNode {
    fn open(agent: &Value) -> Self {
        let pid = u32::try_from(agent["pid"].as_u64().unwrap()).unwrap();
        let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, 0, pid) };
        assert!(!raw.is_null(), "open Node {pid}: {}", std::io::Error::last_os_error());
        let process = Self(unsafe { OwnedHandle::from_raw_handle(raw) });
        assert_eq!(unsafe { WaitForSingleObject(process.0.as_raw_handle(), 0) }, WAIT_TIMEOUT);
        process
    }

    fn image(&self) -> PathBuf {
        use std::os::windows::ffi::OsStringExt;
        let mut buffer = vec![0; 32768];
        let mut size = buffer.len() as u32;
        let ok = unsafe { QueryFullProcessImageNameW(self.0.as_raw_handle(), 0, buffer.as_mut_ptr(), &mut size) };
        assert_ne!(ok, 0, "Node image: {}", std::io::Error::last_os_error());
        std::ffi::OsString::from_wide(&buffer[..size as usize]).into()
    }

    async fn assert_exited(&self) {
        let handle = self.0.try_clone().unwrap();
        let wait = tokio::task::spawn_blocking(move || unsafe {
            WaitForSingleObject(handle.as_raw_handle(), WAIT.as_millis() as u32)
        }).await.unwrap();
        assert_eq!(wait, WAIT_OBJECT_0, "owned Node did not exit");
    }
}

impl Drop for OwnedNode {
    fn drop(&mut self) {
        // Panic-path cleanup only. A passing test verifies exit before this runs.
        let handle = self.0.as_raw_handle();
        if unsafe { WaitForSingleObject(handle, 0) } == WAIT_TIMEOUT {
            unsafe { TerminateProcess(handle, 1) };
            let result = unsafe { WaitForSingleObject(handle, WAIT.as_millis() as u32) };
            if result != WAIT_OBJECT_0 { eprintln!("owned Node cleanup unconfirmed: {result}"); }
        }
    }
}
