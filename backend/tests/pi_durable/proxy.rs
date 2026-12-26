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
    let (seen, mut requests) = tokio::sync::mpsc::unbounded_channel();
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
                let mut upstream = tokio::net::TcpStream::connect(target).await.unwrap();
                match first.split_once("\r\n").unwrap() {
                    ("CONNECT owned-model.invalid:80 HTTP/1.1", _) => {
                        client.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n").await.unwrap();
                    }
                    ("POST http://owned-model.invalid/v1/chat/completions HTTP/1.1", headers) => {
                        upstream.write_all(b"POST /v1/chat/completions HTTP/1.1\r\n").await.unwrap();
                        upstream.write_all(headers.as_bytes()).await.unwrap();
                    }
                    (request, _) => panic!("unexpected proxy request: {request}"),
                }
                seen.send(()).unwrap();
                let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
            });
        }
    });
    fixture.configure_model("http://owned-model.invalid/v1");
    fixture.append_local(&format!("core.server.proxy = 'http://{addr}'"));
    let config = Config::load(&source).unwrap();
    let server = TestServer::start(&config).await;
    let response = fixture.launch(&server).await;
    assert_eq!(response.status, 201, "{}", response.body);
    let agent: Value = serde_json::from_str(&response.body).unwrap();
    let process = OwnedNode::open(&agent);
    let id = agent["agentId"].as_str().unwrap();
    let response = post_json_over_tcp(server.addr(), &format!("{CREATE}/{id}/input"), &json!({
        "runId": agent["runId"], "requestId":"proxy-input", "text":"proxy input"
    }).to_string()).await;
    assert_eq!(response.status, 202, "{}", response.body);
    timeout(WAIT, requests.recv()).await.unwrap().expect("proxy received model request");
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
    fs::copy(repo.join("fixtures/pi-durable/node-without-global-proxy.mjs"), lib.join("pi-durable.mjs")).unwrap();
    let source = fixture.config_source_in(&node(), &project);
    let mut config = Config::load(&source).unwrap();
    let provider = TestServer::start_app(axum::Router::new()).await;
    fixture.configure_model(&format!("http://{}/v1", provider.addr()));
    let server = TestServer::start(&config).await;
    let response = fixture.launch(&server).await;
    assert_eq!(response.status, 201, "{}", response.body);
    let agent: Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(agent["status"], "ready");
    let process = OwnedNode::open(&agent);
    drop(server);
    process.assert_exited().await;

    config.docks.registry_file = fixture.path("proxy-docks.json");
    config.proxy = Some(format!("http://{}", provider.addr()));
    let server = TestServer::start(&config).await;
    expect_launch_failure(&fixture, &server, "proxy-configuration").await;
    drop((server, provider));
    fixture.close().await;
}

#[tokio::test]
async fn malformed_proxy_is_not_treated_as_disabled() {
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    fixture.append_local("core.server.proxy = 'http://private-value@127.0.0.1:10808'");
    let server = TestServer::start(&Config::load(&source).unwrap()).await;
    let failed = expect_launch_failure(&fixture, &server, "proxy-configuration").await;
    assert!(failed["failure"]["message"].as_str().unwrap().contains("core.server.proxy"));
    assert!(!failed.to_string().contains("private-value"));
    assert!(!fixture.durable_root().join(failed["agentId"].as_str().unwrap()).exists());
    drop(server);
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
