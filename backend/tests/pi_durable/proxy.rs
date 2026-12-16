use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[tokio::test]
async fn configured_proxy_reaches_model_without_resolving_target_locally() {
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    let provider = TestServer::start_app(axum::Router::new().route("/v1/chat/completions", axum::routing::post(
        |axum::Json(body): axum::Json<Value>| async move {
            assert_eq!(body["model"], "mechanical");
            assert!(body["messages"].as_array().unwrap().iter().any(|m| m["content"] == "proxy input"));
            ([("content-type", "text/event-stream")], concat!(
                "data: {\"id\":\"proxy\",\"object\":\"chat.completion.chunk\",\"created\":1,\"model\":\"mechanical\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"proxy answer\"},\"finish_reason\":null}]}\n\n",
                "data: {\"id\":\"proxy\",\"object\":\"chat.completion.chunk\",\"created\":1,\"model\":\"mechanical\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
                "data: [DONE]\n\n"
            ))
        }
    ))).await;
    let listener = super::super::common::reserve_high_loopback();
    listener.set_nonblocking(true).unwrap();
    let listener = tokio::net::TcpListener::from_std(listener).unwrap();
    let addr = listener.local_addr().unwrap();
    let target = provider.addr();
    let (seen, mut tunnels) = tokio::sync::mpsc::unbounded_channel();
    let proxy = tokio::spawn(async move {
        let mut connections = tokio::task::JoinSet::new();
        loop {
            let (mut client, _) = listener.accept().await.unwrap();
            let seen = seen.clone();
            connections.spawn(async move {
                let mut header = Vec::new();
                while !header.ends_with(b"\r\n\r\n") {
                    header.push(client.read_u8().await.unwrap());
                    assert!(header.len() < 8192);
                }
                let first = String::from_utf8(header).unwrap();
                assert!(first.starts_with("CONNECT owned-model.invalid:80 HTTP/1.1\r\n"), "{first}");
                seen.send(()).unwrap();
                let mut upstream = tokio::net::TcpStream::connect(target).await.unwrap();
                client.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n").await.unwrap();
                let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
            });
        }
    });
    fixture.configure_model("http://owned-model.invalid/v1");
    let mut config = Config::load(&source).unwrap();
    config.proxy = Some(format!("http://{addr}"));
    let server = TestServer::start(&config).await;
    let response = fixture.launch(&server).await;
    assert_eq!(response.status, 201, "{}", response.body);
    let chat: Value = serde_json::from_str(&response.body).unwrap();
    let process = OwnedNode::open(&chat);
    let id = chat["chatId"].as_str().unwrap();
    let response = post_json_over_tcp(server.addr(), &format!("{CREATE}/{id}/input"), &json!({
        "runId": chat["runId"], "requestId":"proxy-input", "text":"proxy input"
    }).to_string()).await;
    assert_eq!(response.status, 202, "{}", response.body);
    timeout(WAIT, tunnels.recv()).await.unwrap().expect("proxy received model tunnel");
    timeout(WAIT, async {
        loop {
            let current = view(&server, id).await;
            assert!(current.get("inputFailure").is_none(), "{current}");
            if current["messages"].as_array().unwrap().iter().any(|m| m["text"] == "proxy answer") { break; }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.unwrap();
    drop((server, provider));
    process.assert_exited().await;
    proxy.abort();
    assert!(proxy.await.unwrap_err().is_cancelled());
    fixture.close().await;
}

#[tokio::test]
async fn portable_durable_needs_global_proxy_support_only_for_configured_proxies() {
    let fixture = Fixture::new();
    let project = fixture.path("deployment");
    let lib = project.join("lib");
    fs::create_dir_all(&lib).unwrap();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    fs::copy(repo.join(CLI), lib.join("bundle.mjs")).expect("npm --prefix pi-durable run build");
    // Change only this child's reported version and HTTP API, not the test runner or AgentHost.
    fs::write(lib.join("pi-durable.mjs"), r#"
        import http from 'node:http';
        import { syncBuiltinESMExports } from 'node:module';
        Object.defineProperty(process.versions, 'node', {value:'22.19.0'});
        http.setGlobalProxyFromEnv = undefined;
        syncBuiltinESMExports();
        await import('./bundle.mjs');
    "#).unwrap();
    let source = fixture.config_source_in(&node(), &project);
    let mut config = Config::load(&source).unwrap();
    let provider = TestServer::start_app(axum::Router::new()).await;
    fixture.configure_model(&format!("http://{}/v1", provider.addr()));
    let server = TestServer::start(&config).await;
    let response = fixture.launch(&server).await;
    assert_eq!(response.status, 201, "{}", response.body);
    let chat: Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(chat["status"], "ready");
    let process = OwnedNode::open(&chat);
    drop(server);
    process.assert_exited().await;

    config.zones.registry_file = fixture.path("proxy-zones.json");
    config.proxy = Some(format!("http://{}", provider.addr()));
    let server = TestServer::start(&config).await;
    expect_launch_failure(&fixture, &server, "proxy-configuration").await;
    drop((server, provider));
    fixture.close().await;
}

#[tokio::test]
async fn unsupported_proxy_fails_before_loading_credentials() {
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    fs::remove_file(fixture.path("auth.json")).unwrap();
    let mut config = Config::load(&source).unwrap();
    config.proxy = Some("socks5://127.0.0.1:10808".into());
    let server = TestServer::start(&config).await;
    expect_launch_failure(&fixture, &server, "proxy-configuration").await;
    drop(server);
    fixture.close().await;
}
