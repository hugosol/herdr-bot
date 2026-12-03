//! Approved seams: S1 public Chat HTTP/SSE, S2 real Node/SQLite, S3 loopback provider.
#[path = "auth_errors.rs"]
mod auth_errors;

use super::common::{TestServer, get_over_tcp, post_json_over_tcp};
use herdr_bot::Config;
use serde_json::{Value, json};
use std::{env, fs, path::{Path, PathBuf}, process::Command, time::Duration};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows_sys::Win32::{Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT}, System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject}};
use tokio::time::timeout;

const CREATE: &str = "/api/chats/pi-durable";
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

    fn config_source(&self, executable: &Path) -> PathBuf {
        fs::create_dir(self.path("local")).unwrap();
        fs::create_dir(self.path("zone")).unwrap();
        let quote = |path: &Path| toml::Value::String(path.to_str().unwrap().to_owned()).to_string();
        let project = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        fs::write(self.path("local/override.toml"), format!(r#"
            core.roots.project = {}
            core.roots.runtime = {}
            core.chat.pi-durable.node = '${{core.roots.runtime}}/node.exe'
            core.chat.pi-durable.data_directory = 'sqlite-root'
        "#, quote(project), quote(executable.parent().unwrap()))).unwrap();
        let source = self.path("bot.toml");
        fs::write(&source, r#"
            local_file = 'local/override.toml'
            core.server.listen_addr = '127.0.0.1:49152'
            core.herdr.backend = 'app'
            core.herdr.workspace_name = 'absent'
            core.herdr.app_executable = 'missing-herdr-app.exe'
            core.herdr.core_executable = 'missing-hc.exe'
            core.chat.pi-durable.node = './wrong-node.exe'
            core.chat.pi-durable.data_directory = 'wrong-storage'
            core.chat.pi-durable.auth_file = 'auth.json'
            mdns.enabled = false
            zones.registry_file = 'zones.json'
            operations.start.script = './unused.bat'
            operations.start.working_directory = '.'
            operations.stop.script = './unused.bat'
            operations.stop.working_directory = '.'
        "#).unwrap();
        fs::write(self.path("auth.json"), r#"{"fixture":{"type":"api_key","key":"owned-test-key"}}"#).unwrap();
        source
    }

    fn close(self) {
        fs::remove_dir_all(self.root.path()).expect("remove isolated runtime fixture after process exit");
    }

    fn configure_model(&self, base_url: &str) {
        fs::write(self.path("models.json"), json!({"providers":{"fixture":{
            "baseUrl":base_url, "api":"openai-completions", "models":[{"id":"mechanical"}]
        }}}).to_string()).unwrap();
    }

    async fn launch(&self, server: &TestServer) -> super::common::HttpResponse {
        let response = post_json_over_tcp(server.addr(), "/api/zones", &json!({
            "id":"runtime-zone", "path": self.path("zone")
        }).to_string()).await;
        assert_eq!(response.status, 200, "{}", response.body);
        timeout(LAUNCH_WAIT, post_json_over_tcp(server.addr(), CREATE, &json!({
            "zoneId":"runtime-zone", "name":"Owned durable Chat", "model":"fixture/mechanical"
        }).to_string())).await.expect("bounded Chat launch")
    }
}

async fn view(server: &TestServer, chat_id: &str) -> Value {
    let response = get_over_tcp(server.addr(), &format!("{CREATE}/{chat_id}")).await;
    assert_eq!(response.status, 200, "{}", response.body);
    serde_json::from_str(&response.body).unwrap()
}

#[tokio::test]
async fn initializes_real_conversation_without_herdr_or_session_registration() {
    // P9/P33: starting a process isn't evidence of a ready Chat. The public
    // receipt must resolve to an independently readable native conversation
    // under the overridden data root before any input or registration.
    let fixture = Fixture::new();
    let executable = fixture.path("node.exe");
    fs::copy(node(), &executable).unwrap();
    let source = fixture.config_source(&executable);
    let provider = TestServer::start_app(axum::Router::new()).await;
    fixture.configure_model(&format!("http://{}/v1", provider.addr()));
    let config = Config::load(&source).unwrap();
    let server = TestServer::start(&config).await;
    let response = fixture.launch(&server).await;
    assert_eq!(response.status, 201, "{}", response.body);
    let chat: Value = serde_json::from_str(&response.body).unwrap();
    let process = OwnedNode::open(&chat);
    assert_eq!(process.image().canonicalize().unwrap(), executable.canonicalize().unwrap());
    let chat_id = chat["chatId"].as_str().unwrap();
    let instance = chat["runId"].as_str().unwrap();
    let conversation = chat["conversationId"].as_u64().unwrap();
    assert_ne!(chat_id, instance);
    assert_ne!(chat_id, conversation.to_string());
    assert_ne!(instance, conversation.to_string());
    assert_eq!(chat["status"], "ready");
    assert_eq!(view(&server, chat_id).await, chat);
    assert!(!fixture.path("wrong-storage").exists());
    let storage = fixture.path("local/sqlite-root").join(chat_id);
    let metadata: Value = serde_json::from_slice(&fs::read(storage.join("chat.json")).unwrap()).unwrap();
    assert_eq!(metadata["chatId"], chat_id);
    assert_eq!(metadata["conversationId"], conversation);
    assert_eq!(metadata["name"], "Owned durable Chat");
    assert!(metadata.get("runId").is_none());
    let result = Command::new(node()).args(["--input-type=module", "-e", r#"
        import { DatabaseSync } from 'node:sqlite';
        const db = new DatabaseSync(process.argv[1], { readOnly: true });
        const row = db.prepare('select record from conversations where id = ?').get(Number(process.argv[2]));
        if (JSON.parse(row.record).id !== Number(process.argv[2])) process.exitCode = 1;
    "#]).arg(storage.join("conversation.sqlite")).arg(conversation.to_string()).output().unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    drop((server, provider));
    process.assert_exited().await;
    fixture.close();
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
    let chat: Value = serde_json::from_str(&response.body).unwrap();
    let process = OwnedNode::open(&chat);
    let chat_id = chat["chatId"].as_str().unwrap();
    let mut events = super::common::sse::SseConnection::open(server.addr(), &format!("{CREATE}/{chat_id}/events"), &[]).await;
    let first = events.next_named_frame().await;
    first.named("snapshot");
    assert_eq!(first.json()["status"], "ready");
    assert_eq!(first.json()["messages"], json!([]));

    let text = "你好，裸连。\n  Keep this indent.";
    let response = timeout(WAIT, post_json_over_tcp(server.addr(), &format!("{CREATE}/{chat_id}/input"), &json!({
        "runId": chat["runId"], "requestId":"first-input", "text":text
    }).to_string())).await.unwrap();
    assert_eq!(response.status, 202, "{}", response.body);
    let receipt: Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(receipt["chatId"], chat_id);
    assert_eq!(receipt["runId"], chat["runId"]);
    assert_eq!(receipt["requestId"], "first-input");
    assert!(receipt["submissionId"].as_u64().is_some());
    let Ok(Some((request, authorized))) = timeout(WAIT, requests.recv()).await else {
        panic!("the selected provider did not receive the input; Chat: {}", view(&server, chat_id).await);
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
            assert_eq!(data["chatId"], chat_id);
            assert_eq!(data["runId"], chat["runId"]);
            assert_eq!(data["conversationId"], chat["conversationId"]);
            if data["messages"].as_array().unwrap().iter().any(|m| m["role"] == "assistant") { break data; }
        }
    }).await.unwrap();
    let history: Vec<_> = observed["messages"].as_array().unwrap().iter()
        .map(|m| (m["role"].as_str().unwrap(), m["text"].as_str().unwrap())).collect();
    assert_eq!(history, [("user", text), ("assistant", "受控答复")]);
    assert_eq!(view(&server, chat_id).await["messages"], observed["messages"]);
    let storage = fixture.path("local/sqlite-root").join(chat_id);
    let raw = Command::new(node()).args(["--input-type=module", "-e", r#"
        import { DatabaseSync } from 'node:sqlite';
        const db = new DatabaseSync(process.argv[1], { readOnly: true });
        const rows = db.prepare('select record from entries where conversation_id = ? order by id').all(Number(process.argv[2]));
        console.log(JSON.stringify(rows.flatMap(({ record }) => JSON.parse(record).model ?? [])
            .filter(m => m.role === 'user' || m.role === 'assistant')
            .map(m => [m.role, typeof m.content === 'string' ? m.content : m.content.filter(p => p.type === 'text').map(p => p.text).join('')])));
    "#]).arg(storage.join("conversation.sqlite")).arg(chat["conversationId"].to_string()).output().unwrap();
    assert!(raw.status.success(), "{}", String::from_utf8_lossy(&raw.stderr));
    assert_eq!(serde_json::from_slice::<Value>(&raw.stdout).unwrap(), json!([["user",text],["assistant","受控答复"]]));
    let mut registrations = super::common::sse::SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
    assert_eq!(registrations.next_named_frame().await.json()["sessions"], json!([]));
    drop((events, registrations, server, provider));
    process.assert_exited().await;
    fixture.close();
}

#[tokio::test]
async fn auth_errors_preserves_unexpected_node_exit_on_the_original_run() {
    // P43: an already initialized Chat must not stay ready or lose the
    // independent process failure. Inject exit through the retained Node handle.
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    let provider = TestServer::start_app(axum::Router::new()).await;
    fixture.configure_model(&format!("http://{}/v1", provider.addr()));
    let server = TestServer::start(&Config::load(&source).unwrap()).await;
    let response = fixture.launch(&server).await;
    assert_eq!(response.status, 201, "{}", response.body);
    let chat: Value = serde_json::from_str(&response.body).unwrap();
    let process = OwnedNode::open(&chat);
    let id = chat["chatId"].as_str().unwrap();
    let mut events = super::common::sse::SseConnection::open(server.addr(), &format!("{CREATE}/{id}/events"), &[]).await;
    assert_eq!(events.next_named_frame().await.json()["status"], "ready");
    assert_ne!(unsafe { TerminateProcess(process.0.as_raw_handle(), 23) }, 0);
    process.assert_exited().await;
    let failed = events.next_named_frame().await.json();
    assert_eq!(failed["chatId"], id);
    assert_eq!(failed["runId"], chat["runId"]);
    assert_eq!(failed["conversationId"], chat["conversationId"]);
    assert_eq!(failed["status"], "failed");
    assert_eq!(failed["failure"]["code"], "process-exited");
    assert_eq!(failed["failure"]["exitCode"], 23);
    assert_eq!(failed["failure"]["message"], "pi-durable 进程已退出。");
    assert_eq!(view(&server, id).await, failed);
    let reply = post_json_over_tcp(server.addr(), &format!("{CREATE}/{id}/input"), &json!({
        "runId": chat["runId"], "requestId":"after-exit", "text":"Do not submit"
    }).to_string()).await;
    assert_eq!(reply.status, 409, "{}", reply.body);
    assert!(fixture.path("local/sqlite-root").join(id).join("conversation.sqlite").is_file());
    drop((events, server, provider));
    fixture.close();
}

#[tokio::test]
async fn auth_errors_missing_configured_node_does_not_fall_back_to_path() {
    // P33/P43: PATH contains a working Node, but the explicit configuration
    // is authoritative. Falling back would wrongly accept this launch.
    let fixture = Fixture::new();
    let source = fixture.config_source(&fixture.path("node.exe"));
    let provider = TestServer::start_app(axum::Router::new()).await;
    fixture.configure_model(&format!("http://{}/v1", provider.addr()));
    let server = TestServer::start(&Config::load(&source).unwrap()).await;
    let failed = expect_launch_failure(&fixture, &server, "node-not-found").await;
    assert!(!fixture.path("local/sqlite-root").join(failed["chatId"].as_str().unwrap()).join("chat.json").exists());
    drop((server, provider));
    fixture.close();
}

#[tokio::test]
async fn auth_errors_unusable_data_root_does_not_publish_initialized_chat() {
    // P33/P43: the local override names a file, not a directory. Neither
    // the main-config location nor an in-memory database may stand in for it.
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    let provider = TestServer::start_app(axum::Router::new()).await;
    fixture.configure_model(&format!("http://{}/v1", provider.addr()));
    let obstruction = fixture.path("local/sqlite-root");
    fs::write(&obstruction, b"owned obstruction").unwrap();
    let server = TestServer::start(&Config::load(&source).unwrap()).await;
    expect_launch_failure(&fixture, &server, "storage-initialization").await;
    assert_eq!(fs::read(obstruction).unwrap(), b"owned obstruction");
    assert!(!fixture.path("wrong-storage").exists());
    drop((server, provider));
    fixture.close();
}

async fn expect_launch_failure(fixture: &Fixture, server: &TestServer, code: &str) -> Value {
    let response = fixture.launch(server).await;
    assert_eq!(response.status, 502, "{}", response.body);
    let failed: Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(failed["status"], "failed");
    assert_eq!(failed["failure"]["code"], code);
    assert!(failed.get("conversationId").is_none());
    assert!(failed.get("pid").is_none());
    assert_ne!(failed["chatId"].as_str().unwrap(), failed["runId"].as_str().unwrap());
    assert_eq!(view(server, failed["chatId"].as_str().unwrap()).await, failed);
    failed
}

struct OwnedNode(OwnedHandle);

impl OwnedNode {
    fn open(chat: &Value) -> Self {
        let pid = u32::try_from(chat["pid"].as_u64().unwrap()).unwrap();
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
