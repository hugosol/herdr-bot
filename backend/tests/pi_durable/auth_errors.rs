use super::*;
use super::super::common::sse::SseConnection;

const BAD_KEY: &str = "owned-secret-sentinel-invalid-api-key";
const EXPIRED_ACCESS: &str = "owned-expired-access-sentinel";
const OLD_REFRESH: &str = "owned-old-refresh-sentinel";
const NEW_ACCESS: &str = "owned-new-access-sentinel";
const NEW_REFRESH: &str = "owned-new-refresh-sentinel";

#[tokio::test]
async fn expired_token_refresh_failure_does_not_attempt_a_model() {
    // S3 P37: let the real Radius OAuth adapter send a refresh. The provider
    // deliberately echoes the old token; a generic unanswered result or any
    // subsequent model call is not a safe, explicit refresh failure.
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    let auth = configure_expired_auth(&fixture);
    let (outbound, mut requests) = tokio::sync::mpsc::unbounded_channel();
    let provider = TestServer::start_app(axum::Router::new().fallback(move |
        uri: axum::http::Uri, body: String
    | {
        let outbound = outbound.clone();
        async move {
            outbound.send((uri.path().to_owned(), is_refresh(&body))).unwrap();
            (axum::http::StatusCode::BAD_REQUEST, axum::Json(json!({
                "error":"invalid_grant", "error_description":format!("Refused {OLD_REFRESH}")
            })))
        }
    })).await;
    configure_oauth_model(&fixture, &provider);
    let server = TestServer::start(&Config::load(&source).unwrap()).await;
    let launched = fixture.launch(&server).await;
    assert_eq!(launched.status, 201, "{}", launched.body);
    let secrets = [EXPIRED_ACCESS, OLD_REFRESH];
    assert_no_secret(&launched.body, &secrets);
    let chat: Value = serde_json::from_str(&launched.body).unwrap();
    let process = OwnedNode::open(&chat);
    let (id, run) = (chat["chatId"].as_str().unwrap(), chat["runId"].as_str().unwrap());
    let mut events = SseConnection::open(server.addr(), &format!("{CREATE}/{id}/events"), &[]).await;
    assert_no_secret(&submit(&server, id, run, "refresh-denied", "Answer after refreshing").await, &secrets);
    assert_eq!(timeout(WAIT, requests.recv()).await.unwrap().unwrap(), ("/v1/oauth/token".into(), true));
    let failed = snapshot(&mut events, &secrets, |data| data["inputFailure"]["requestId"] == "refresh-denied").await;
    assert_eq!(failed["inputFailure"]["code"], "auth-refresh-failed");
    assert_eq!(failed["inputFailure"]["message"], "无法刷新所选 provider 的 Pi OAuth 凭据。请启动一次 Pi，使用所选 provider 刷新凭据后，再返回此对话重试。");
    assert!(failed["messages"].as_array().unwrap().iter().all(|message| message["role"] == "user"));
    assert_no_secret(&view(&server, id).await.to_string(), &secrets);
    assert_no_secret(&fs::read_to_string(fixture.path("local/sqlite-root").join(id).join("chat.json")).unwrap(), &secrets);
    assert!(requests.try_recv().is_err(), "a model request followed a failed refresh");
    assert!(fs::read_to_string(fixture.path("local/owned-auth/credentials.json")).unwrap() == auth, "failed refresh changed the file");
    drop((events, server, provider));
    process.assert_exited().await;
    fixture.close();
}

#[tokio::test]
async fn parallel_chats_share_rotating_credentials_under_the_file_lock() {
    // S1/S2/S3 P33/P34/P35/P36: hold the first real refresh in-flight while a
    // second Node admits and places input. Without a shared read/modify/write
    // lock each can spend the old token; both must instead use the rotation.
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    configure_expired_auth(&fixture);
    let (outbound, mut requests) = tokio::sync::mpsc::unbounded_channel();
    let gate = std::sync::Arc::new(tokio::sync::Notify::new());
    let release = gate.clone();
    let provider = TestServer::start_app(axum::Router::new().fallback(move |
        uri: axum::http::Uri, headers: axum::http::HeaderMap, body: String
    | {
        let outbound = outbound.clone();
        let gate = gate.clone();
        async move {
            use axum::response::IntoResponse;
            let path = uri.path().to_owned();
            if path == "/v1/oauth/token" {
                outbound.send((path, is_refresh(&body), String::new())).unwrap();
                gate.notified().await;
                return axum::Json(json!({"access_token":NEW_ACCESS,"refresh_token":NEW_REFRESH,"expires_in":3600})).into_response();
            }
            let authorized = headers.get("authorization").is_some_and(|key| key == format!("Bearer {NEW_ACCESS}").as_str());
            let request: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            let text = request["messages"].as_array().and_then(|messages| messages.iter().find(|message| message["role"] == "user"))
                .and_then(|message| message["content"].as_str()).unwrap_or_default();
            outbound.send((path, authorized, text.to_owned())).unwrap();
            ([ ("content-type", "text/event-stream") ], concat!(
                "data: {\"id\":\"owned\",\"object\":\"chat.completion.chunk\",\"created\":1,\"model\":\"mechanical\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"Rotated answer\"},\"finish_reason\":null}]}\n\n",
                "data: {\"id\":\"owned\",\"object\":\"chat.completion.chunk\",\"created\":1,\"model\":\"mechanical\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
                "data: [DONE]\n\n",
            )).into_response()
        }
    })).await;
    configure_oauth_model(&fixture, &provider);
    let panel = OwnedBackend::start(&fixture, &source);
    let addr = panel.addr;
    let secrets = [EXPIRED_ACCESS, OLD_REFRESH, NEW_ACCESS, NEW_REFRESH];
    register(addr, &fixture).await;
    let first = open_chat(addr, &secrets).await;
    let second = open_chat(addr, &secrets).await;
    let started: Vec<_> = [&first, &second].iter().map(|chat| OwnedNode::open(chat)).collect();
    let identity = |chat: &Value| (chat["chatId"].as_str().unwrap().to_owned(), chat["runId"].as_str().unwrap().to_owned());
    let (first_id, first_run) = identity(&first);
    let (second_id, second_run) = identity(&second);
    assert_ne!(first["pid"], second["pid"]);
    let mut first_events = SseConnection::open(addr, &format!("{CREATE}/{first_id}/events"), &[]).await;
    let mut second_events = SseConnection::open(addr, &format!("{CREATE}/{second_id}/events"), &[]).await;
    assert_no_secret(&submit_at(addr, &first_id, &first_run, "rotation-1", "First caller").await, &secrets);
    assert_eq!(timeout(WAIT, requests.recv()).await.unwrap().unwrap(), ("/v1/oauth/token".into(), true, String::new()));
    assert_no_secret(&submit_at(addr, &second_id, &second_run, "rotation-2", "Second caller").await, &secrets);
    snapshot(&mut second_events, &secrets, |data| data["messages"][0]["text"] == "Second caller").await;
    let early_request = timeout(Duration::from_millis(300), requests.recv()).await;
    release.notify_one();
    assert!(early_request.is_err(), "the second request escaped before the first refresh settled");
    let mut inputs = Vec::new();
    for _ in 0..2 {
        let (path, authorized, text) = timeout(WAIT, requests.recv()).await.unwrap().unwrap();
        assert_eq!(path, "/v1/chat/completions");
        assert!(authorized, "request did not use the rotated access token");
        inputs.push(text);
    }
    inputs.sort_unstable();
    assert_eq!(inputs, ["First caller", "Second caller"]);
    for (id, events) in [(&first_id, &mut first_events), (&second_id, &mut second_events)] {
        snapshot(events, &secrets, |data| data["messages"][1]["text"] == "Rotated answer").await;
        assert_no_secret(&get_over_tcp(addr, &format!("{CREATE}/{id}")).await.body, &secrets);
        assert_no_secret(&fs::read_to_string(fixture.path("local/sqlite-root").join(id).join("chat.json")).unwrap(), &secrets);
    }
    assert!(requests.try_recv().is_err(), "unexpected additional OAuth or model request");
    let saved: Value = serde_json::from_str(&fs::read_to_string(fixture.path("local/owned-auth/credentials.json")).unwrap()).unwrap();
    assert!(saved["fixture"]["access"] == NEW_ACCESS && saved["fixture"]["refresh"] == NEW_REFRESH, "rotation was not persisted");
    assert!(saved["fixture"]["expires"].as_u64().is_some_and(|expiry| expiry > 1));
    assert!(saved["unrelated"]["key"] == "unrelated-owned-test-key", "unrelated credential was overwritten");
    assert!(fs::read_to_string(fixture.path("auth.json")).unwrap().contains("owned-test-key"));
    drop((first_events, second_events, provider, panel));
    for process in started { process.assert_exited().await; }
    check_logs(&fixture, &secrets);
    fixture.close();
}

fn configure_expired_auth(fixture: &Fixture) -> String {
    let overrides = fixture.path("local/override.toml");
    let mut toml = fs::read_to_string(&overrides).unwrap();
    toml.push_str("\ncore.roots.pi_credentials = 'owned-auth'\ncore.chat.pi-durable.auth_file = '${core.roots.pi_credentials}/credentials.json'\n");
    fs::write(overrides, toml).unwrap();
    let auth = json!({
        "fixture":{"type":"oauth","access":EXPIRED_ACCESS,"refresh":OLD_REFRESH,"expires":1},
        "unrelated":{"type":"api_key","key":"unrelated-owned-test-key"}
    }).to_string();
    fs::create_dir(fixture.path("local/owned-auth")).unwrap();
    fs::write(fixture.path("local/owned-auth/credentials.json"), &auth).unwrap();
    auth
}

fn configure_oauth_model(fixture: &Fixture, provider: &TestServer) {
    fs::write(fixture.path("local/owned-auth/models.json"), json!({"providers":{"fixture":{
        "baseUrl":format!("http://{}/v1", provider.addr()), "oauth":"radius", "api":"openai-completions",
        "models":[{"id":"mechanical"}]
    }}}).to_string()).unwrap();
}

fn is_refresh(body: &str) -> bool {
    body.split('&').any(|value| value == format!("refresh_token={OLD_REFRESH}")) &&
        body.split('&').any(|value| value == "grant_type=refresh_token")
}

#[tokio::test]
async fn provider_rejection_is_visible_without_echoing_credentials_or_switching_provider() {
    // P36/P37, S1/S2/S3: a syntactically valid key can still be rejected by the
    // selected API. Its raw 401 includes the key, so copying diagnostic text
    // or silently trying the configured alternative would fail this scenario.
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    fs::write(fixture.path("auth.json"), json!({
        "fixture":{"type":"api_key","key":BAD_KEY},
        "backup":{"type":"api_key","key":"owned-backup-key"}
    }).to_string()).unwrap();
    let (outbound, mut requests) = tokio::sync::mpsc::unbounded_channel();
    let provider = TestServer::start_app(axum::Router::new().fallback(move |
        request: axum::extract::Request
    | {
        let outbound = outbound.clone();
        async move {
            let sent_key = request.headers().get("authorization").is_some_and(|key| key == format!("Bearer {BAD_KEY}").as_str());
            outbound.send((request.uri().path().to_owned(), sent_key)).unwrap();
            (axum::http::StatusCode::UNAUTHORIZED, axum::Json(json!({"error":{"message":format!("Invalid credential: {BAD_KEY}")}})))
        }
    })).await;
    let base_url = format!("http://{}", provider.addr());
    fs::write(fixture.path("models.json"), json!({"providers":{
        "fixture":{"baseUrl":format!("{base_url}/v1"),"api":"openai-completions","models":[{"id":"mechanical"}]},
        "backup":{"baseUrl":format!("{base_url}/backup"),"api":"openai-completions","models":[{"id":"mechanical"}]}
    }}).to_string()).unwrap();
    let panel = OwnedBackend::start(&fixture, &source);
    let addr = panel.addr;
    register(addr, &fixture).await;
    let chat = open_chat(addr, &[BAD_KEY]).await;
    let process = OwnedNode::open(&chat);
    let (id, run) = (chat["chatId"].as_str().unwrap(), chat["runId"].as_str().unwrap());
    let mut events = SseConnection::open(addr, &format!("{CREATE}/{id}/events"), &[]).await;
    let receipt = submit_at(addr, id, run, "refused", "Keep the submitted question").await;
    assert_no_secret(&receipt, &[BAD_KEY]);
    assert_eq!(timeout(WAIT, requests.recv()).await.unwrap().unwrap(), ("/v1/chat/completions".into(), true));
    let failed = snapshot(&mut events, &[BAD_KEY], |data| data["inputFailure"]["requestId"] == "refused").await;
    assert_eq!(failed["inputFailure"]["code"], "auth-invalid");
    assert_eq!(failed["inputFailure"]["message"], "所选 provider 拒绝了 Pi 凭据。");
    assert_eq!(failed["status"], "ready"); // Only the input failed, not the original ready Chat.
    assert_eq!(failed["messages"], json!([{"entryId":failed["messages"][0]["entryId"],"role":"user","text":"Keep the submitted question"}]));
    assert_no_secret(&get_over_tcp(addr, &format!("{CREATE}/{id}")).await.body, &[BAD_KEY]);
    assert_no_secret(&fs::read_to_string(fixture.path("local/sqlite-root").join(id).join("chat.json")).unwrap(), &[BAD_KEY]);
    assert!(requests.try_recv().is_err(), "an additional model request left the runtime");
    drop((events, provider, panel));
    process.assert_exited().await;
    check_logs(&fixture, &[BAD_KEY]);
    fixture.close();
}

struct OwnedBackend {
    child: std::process::Child,
    addr: std::net::SocketAddr,
    drain: Option<std::thread::JoinHandle<()>>,
}

impl OwnedBackend {
    fn start(fixture: &Fixture, source: &Path) -> Self {
        use std::{io::{BufRead, BufReader, Write}, process::Stdio};
        let config = fs::read_to_string(source).unwrap().replace("127.0.0.1:49152", "127.0.0.1:0");
        fs::write(source, config).unwrap();
        fs::create_dir(fixture.path("meta-data")).unwrap();
        fs::copy(super::super::common::test_metadata_file(), fixture.path("meta-data/task-options.toml")).unwrap();
        let mut log = fs::File::create(fixture.path("stdout.log")).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_herdr-bot")).arg("--config").arg(source)
            .current_dir(fixture.root.path()).stdin(Stdio::null()).stdout(Stdio::piped())
            .stderr(fs::File::create(fixture.path("stderr.log")).unwrap()).spawn().unwrap();
        let stream = child.stdout.take().unwrap();
        let (send, receive) = std::sync::mpsc::channel();
        let drain = std::thread::spawn(move || {
            for line in BufReader::new(stream).lines() {
                let line = line.unwrap();
                writeln!(log, "{line}").unwrap();
                if let Some(url) = line.strip_prefix("[herdr-bot] 监听：http://") {
                    let _ = send.send(url.trim_end_matches('/').parse().unwrap());
                }
            }
        });
        let mut panel = Self { child, addr: ([127, 0, 0, 1], 0).into(), drain: Some(drain) };
        panel.addr = receive.recv_timeout(WAIT).unwrap_or_else(|error| panic!(
            "owned backend did not announce its listener: {error}: {}",
            fs::read_to_string(fixture.path("stderr.log")).unwrap(),
        ));
        assert!(panel.addr.ip().is_loopback());
        panel
    }
}

impl Drop for OwnedBackend {
    fn drop(&mut self) {
        let _ = self.child.kill();
        self.child.wait().expect("confirm owned backend exit on its original process handle");
        self.drain.take().unwrap().join().expect("collect owned backend logs");
    }
}

fn check_logs(fixture: &Fixture, secrets: &[&str]) {
    let stdout = fs::read_to_string(fixture.path("stdout.log")).unwrap();
    assert!(stdout.contains("[herdr-bot] 监听："));
    assert_no_secret(&stdout, secrets);
    assert_no_secret(&fs::read_to_string(fixture.path("stderr.log")).unwrap(), secrets);
}

async fn register(addr: std::net::SocketAddr, fixture: &Fixture) {
    let result = post_json_over_tcp(addr, "/api/zones", &json!({"id":"runtime-zone","path":fixture.path("zone")}).to_string()).await;
    assert_eq!(result.status, 200, "{}", result.body);
}

async fn open_chat(addr: std::net::SocketAddr, secrets: &[&str]) -> Value {
    let result = timeout(WAIT, post_json_over_tcp(addr, CREATE, &json!({
        "zoneId":"runtime-zone","name":"Owned authenticated Chat","model":"fixture/mechanical"
    }).to_string())).await.unwrap();
    assert_no_secret(&result.body, secrets);
    assert_eq!(result.status, 201, "{}", result.body);
    serde_json::from_str(&result.body).unwrap()
}

async fn submit(server: &TestServer, id: &str, run: &str, request: &str, text: &str) -> String {
    submit_at(server.addr(), id, run, request, text).await
}

async fn submit_at(addr: std::net::SocketAddr, id: &str, run: &str, request: &str, text: &str) -> String {
    let response = timeout(WAIT, post_json_over_tcp(addr, &format!("{CREATE}/{id}/input"), &json!({
        "runId":run, "requestId":request, "text":text
    }).to_string())).await.unwrap();
    assert_eq!(response.status, 202, "{}", response.body);
    response.body
}

async fn snapshot(events: &mut SseConnection, secrets: &[&str], done: impl Fn(&Value) -> bool) -> Value {
    timeout(WAIT, async {
        loop {
            let frame = events.next_named_frame().await;
            frame.named("snapshot");
            let data = frame.json();
            assert_no_secret(&data.to_string(), secrets);
            if done(&data) { break data; }
        }
    }).await.expect("Chat did not publish the expected state")
}

#[tokio::test]
async fn blank_key_cannot_authorize_launch() {
    // P37/S1/S3: the record exists but does not supply a usable key. Do not
    // count mere presence as valid or allow an ambient SDK key to take over.
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    let provider = TestServer::start_app(axum::Router::new()).await;
    fixture.configure_model(&format!("http://{}/v1", provider.addr()));
    fs::write(fixture.path("auth.json"), r#"{"fixture":{"type":"api_key","key":""}}"#).unwrap();
    let server = TestServer::start(&Config::load(&source).unwrap()).await;
    let failed = expect_launch_failure(&fixture, &server, "auth-invalid").await;
    assert_eq!(failed["failure"]["message"], "无法使用指定文件中所选 provider 的 Pi 凭据。");
    drop((server, provider));
    fixture.close();
}

#[tokio::test]
async fn unknown_model_cannot_start_on_another_model() {
    // P43/S1/S3: a usable credential and a catalog containing a different
    // model must not make an unknown model ready or trigger a model request.
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    let (outbound, mut requests) = tokio::sync::mpsc::unbounded_channel();
    let provider = TestServer::start_app(axum::Router::new().fallback(move || {
        let outbound = outbound.clone();
        async move { outbound.send(()).unwrap(); axum::http::StatusCode::UNAUTHORIZED }
    })).await;
    fs::write(fixture.path("models.json"), json!({"providers":{"fixture":{
        "baseUrl":format!("http://{}/v1", provider.addr()),"api":"openai-completions","models":[{"id":"other-model"}]
    }}}).to_string()).unwrap();
    let server = TestServer::start(&Config::load(&source).unwrap()).await;
    let failed = expect_launch_failure(&fixture, &server, "model-configuration").await;
    assert_eq!(failed["failure"]["message"], "找不到所选模型，或模型配置无效。");
    assert!(requests.try_recv().is_err());
    drop((server, provider));
    fixture.close();
}

#[tokio::test]
async fn ready_receipt_without_native_storage_keeps_partial_effects_but_never_reports_ready() {
    // P43/S1/S2: use the configured process protocol boundary, not an internal
    // stub. The real child writes a marker, pauses for a retained Windows
    // handle, then sends a plausible ready frame without initializing storage.
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    let root = fixture.path("controlled-host");
    fs::create_dir_all(root.join("pi-durable")).unwrap();
    fs::write(root.join("pi-durable/cli.mjs"), r#"
        import { writeFile, access } from 'node:fs/promises';
        import { createInterface } from 'node:readline';
        import { setTimeout as delay } from 'node:timers/promises';
        const rl = createInterface({input:process.stdin});
        const { value } = await rl[Symbol.asyncIterator]().next();
        const { chatId, runId } = JSON.parse(value);
        await writeFile('partial-effect', String(process.pid));
        for (;;) {
            try { await access('send-ready'); break; }
            catch (error) { if (error.code !== 'ENOENT') throw error; await delay(10); }
        }
        process.stdout.write(JSON.stringify({chatId, runId, type:'ready', pid:process.pid, conversationId:1}) + '\n');
        await delay(10_000);
    "#).unwrap();
    let overrides = fixture.path("local/override.toml");
    let config = fs::read_to_string(&overrides).unwrap();
    let explicit = toml::Value::String(root.to_str().unwrap().into()).to_string();
    let selected: String = config.lines().map(|line| {
        if line.trim_start().starts_with("core.roots.project = ") { format!("core.roots.project = {explicit}\n") }
        else { format!("{line}\n") }
    }).collect();
    fs::write(overrides, selected).unwrap();
    let server = TestServer::start(&Config::load(&source).unwrap()).await;
    register(server.addr(), &fixture).await;
    let addr = server.addr();
    let launch = tokio::spawn(async move {
        post_json_over_tcp(addr, CREATE, r#"{"zoneId":"runtime-zone","name":"Unconfirmed Chat","model":"fixture/mechanical"}"#).await
    });
    let marker = fixture.path("zone/partial-effect");
    let pid = timeout(WAIT, async {
        loop {
            if let Ok(raw) = fs::read_to_string(&marker) {
                if let Ok(pid) = raw.parse::<u32>() { break pid; }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.unwrap();
    let process = OwnedNode::open(&json!({"pid":pid}));
    fs::write(fixture.path("zone/send-ready"), b"now").unwrap();
    let response = timeout(WAIT, launch).await.unwrap().unwrap();
    assert_eq!(response.status, 502, "{}", response.body);
    let failed: Value = serde_json::from_str(&response.body).unwrap();
    let id = failed["chatId"].as_str().unwrap();
    assert_eq!(failed["failure"]["code"], "invalid-protocol");
    assert_eq!(view(&server, id).await, failed);
    assert!(failed.get("conversationId").is_none());
    assert!(failed["failure"].get("exitUnconfirmed").is_none());
    assert_eq!(fs::read_to_string(marker).unwrap(), pid.to_string());
    assert!(!fixture.path("local/sqlite-root").join(id).join("chat.json").exists());
    process.assert_exited().await;
    drop(server);
    fixture.close();
}

fn assert_no_secret(public: &str, secrets: &[&str]) {
    for secret in secrets {
        assert!(!public.contains(secret), "a credential escaped to public output");
    }
}

#[tokio::test]
async fn missing_selected_credentials_prevent_ready_without_contacting_model() {
    // S1/S2/S3, P33/P37: a present but empty configured Pi auth file cannot
    // make a selected provider usable. A process-only readiness check returns
    // 201 even though the model cannot run; the launch, SSE and disk distinguish it.
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    let (outbound, mut requests) = tokio::sync::mpsc::unbounded_channel();
    let provider = TestServer::start_app(axum::Router::new().fallback(move || {
        let outbound = outbound.clone();
        async move {
            outbound.send(()).unwrap();
            axum::http::StatusCode::UNAUTHORIZED
        }
    })).await;
    fixture.configure_model(&format!("http://{}/v1", provider.addr()));
    fs::write(fixture.path("auth.json"), "{}").unwrap();
    let server = TestServer::start(&Config::load(&source).unwrap()).await;
    let failed = expect_launch_failure(&fixture, &server, "auth-missing").await;
    let chat_id = failed["chatId"].as_str().unwrap();
    let mut events = super::super::common::sse::SseConnection::open(server.addr(), &format!("{CREATE}/{chat_id}/events"), &[]).await;
    assert_eq!(events.next_named_frame().await.json(), failed);
    assert!(requests.try_recv().is_err());
    assert!(!fixture.path("local/sqlite-root").join(chat_id).join("chat.json").exists());
    drop((events, server, provider));
    fixture.close();
}
