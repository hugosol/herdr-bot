use super::*;

#[tokio::test]
async fn read_only_discovery_and_reopened_event_stream_reattach_the_same_owned_agent() {
    // S1/S2/S3, P15: a new reader has no Agent ID or event cursor. Rediscovery
    // must return the same process, and the gap in observation cannot lose
    // the answer or cause another native submission.
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    let (provider, mut requests) = provider().await;
    fixture.configure_model(&format!("http://{}/v1", provider.addr()));
    let server = TestServer::start(&Config::load(&source).unwrap()).await;
    let launch = fixture.launch(&server).await;
    assert_eq!(launch.status, 201, "{}", launch.body);
    let agent: Value = serde_json::from_str(&launch.body).unwrap();
    let process = OwnedNode::open(&agent);
    let id = agent["agentId"].as_str().unwrap();
    let path = format!("{CREATE}/events?ids={id}");
    let mut original = SseConnection::open(server.addr(), &path, &[]).await;
    snapshot(&mut original, &agent, |view| view["status"] == "ready").await;
    drop(original);

    let response = submit(&server, id, &agent["runId"], "between-streams", "Question while disconnected").await;
    assert_eq!(response.status, 202, "{}", response.body);
    assert_eq!(timeout(WAIT, requests.recv()).await.unwrap().unwrap(), ["Question while disconnected"]);
    let mut reopened = SseConnection::open(server.addr(), &path, &[]).await;
    let expected = json!([["user", "Question while disconnected"], ["assistant", "Committed reconnect reply"]]);
    snapshot(&mut reopened, &agent, |view| transcript(view) == expected).await;

    let listing = get_over_tcp(server.addr(), CREATE).await;
    assert_eq!(listing.status, 200, "{}", listing.body);
    let listed: Value = serde_json::from_str(&listing.body).unwrap();
    let active = listed["agents"].as_array().unwrap();
    assert_eq!(active.len(), 1);
    for field in ["agentId", "runId", "pid", "conversationId", "name", "status"] {
        assert_eq!(active[0][field], agent[field], "active {field}");
    }
    let history = get_over_tcp(server.addr(), &format!("{CREATE}/history/{id}")).await;
    assert_eq!(history.status, 200, "{}", history.body);
    assert_eq!(transcript(&serde_json::from_str(&history.body).unwrap()), expected);
    assert!(requests.try_recv().is_err(), "reopening started another model request");
    let current = view(&server, id).await;
    assert_eq!(current["runId"], agent["runId"]);
    assert_eq!(current["pid"], agent["pid"]);

    let released = post_json_over_tcp(server.addr(), &format!("{CREATE}/{id}/release"), &json!({ "runId":agent["runId"] }).to_string()).await;
    assert_eq!(released.status, 200, "{}", released.body);
    process.assert_exited().await;
    let listing = get_over_tcp(server.addr(), CREATE).await;
    assert_eq!(listing.status, 200, "{}", listing.body);
    assert_eq!(serde_json::from_str::<Value>(&listing.body).unwrap(), json!({"agents": []}));
    drop((reopened, server, provider));
    fixture.close().await;
}

#[tokio::test]
async fn repeated_request_and_lost_receipt_admit_one_native_input_per_identity() {
    // S1/S2/S3, P42: lose an actual accepted HTTP receipt; repeat that ID
    // twice, then deliberately send identical text under a distinct ID. The
    // eventual model's exact user context and native SQLite must agree.
    use tokio::io::AsyncWriteExt;

    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    let (provider, mut requests) = provider().await;
    fixture.configure_model(&format!("http://{}/v1", provider.addr()));
    let server = TestServer::start(&Config::load(&source).unwrap()).await;
    let launch = fixture.launch(&server).await;
    assert_eq!(launch.status, 201, "{}", launch.body);
    let agent: Value = serde_json::from_str(&launch.body).unwrap();
    let process = OwnedNode::open(&agent);
    let id = agent["agentId"].as_str().unwrap();
    let run = &agent["runId"];
    let mut events = SseConnection::open(server.addr(), &format!("{CREATE}/{id}/events"), &[]).await;
    let text = "Exact same text, independent intent";
    let fixed = "first-fixed-request";
    let addr = server.addr();
    let mut disconnected = tokio::net::TcpStream::connect(addr).await.unwrap();
    let body = json!({ "runId":run, "requestId":fixed, "text":text }).to_string();
    disconnected.write_all(format!("POST {CREATE}/{id}/input HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
    assert_eq!(timeout(WAIT, requests.recv()).await.unwrap().unwrap(), [text]);
    drop(disconnected); // Never read the product's HTTP receipt.
    snapshot(&mut events, &agent, |view| view["inputCompleted"] == fixed).await;

    let first_replay = submit(&server, id, run, fixed, text).await;
    let second_replay = submit(&server, id, run, fixed, text).await;
    assert_eq!(first_replay.status, 202, "{}", first_replay.body);
    assert_eq!(second_replay.status, 202, "{}", second_replay.body);
    let receipt: Value = serde_json::from_str(&first_replay.body).unwrap();
    assert_eq!(receipt["requestId"], fixed);
    assert_eq!(serde_json::from_str::<Value>(&second_replay.body).unwrap(), receipt);

    let independent = "second-independent-request";
    let separate = submit(&server, id, run, independent, text).await;
    assert_eq!(separate.status, 202, "{}", separate.body);
    let separate: Value = serde_json::from_str(&separate.body).unwrap();
    assert_ne!(separate["submissionId"], receipt["submissionId"]);
    assert_eq!(timeout(WAIT, requests.recv()).await.unwrap().unwrap(), [text, text]);
    snapshot(&mut events, &agent, |view| view["inputCompleted"] == independent).await;
    assert!(requests.try_recv().is_err(), "a replay reached the model");

    let raw = Command::new(node()).args(["--input-type=module", "-e", r#"
        import { DatabaseSync } from 'node:sqlite';
        const db = new DatabaseSync(process.argv[1], { readOnly: true });
        const id = Number(process.argv[2]);
        const entries = db.prepare('select record from entries where conversation_id = ? order by id').all(id);
        const submissions = db.prepare('select record from submissions where conversation_id = ? order by id').all(id);
        const users = entries.flatMap(({ record }) => JSON.parse(record).model ?? []).filter(message => message.role === 'user');
        console.log(JSON.stringify({
            inputs: users.map(({ content }) => typeof content === 'string' ? content : content.filter(part => part.type === 'text').map(part => part.text).join('')),
            requests: submissions.map(({ record }) => JSON.parse(record)).filter(row => row.type === 'input').map(row => [row.requestId, row.id]),
        }));
        db.close();
    "#]).arg(fixture.durable_root().join(id).join("conversation.sqlite"))
        .arg(agent["conversationId"].to_string()).output().unwrap();
    assert!(raw.status.success(), "{}", String::from_utf8_lossy(&raw.stderr));
    assert_eq!(serde_json::from_slice::<Value>(&raw.stdout).unwrap(), json!({
        "inputs": [text, text],
        "requests": [[fixed, receipt["submissionId"]], [independent, separate["submissionId"]]],
    }));

    drop((events, server, provider));
    process.assert_exited().await;
    fixture.close().await;
}

async fn provider() -> (TestServer, mpsc::UnboundedReceiver<Vec<String>>) {
    let (captured, requests) = mpsc::unbounded_channel();
    let server = TestServer::start_app(axum::Router::new().route("/v1/chat/completions", post(move |axum::Json(request): axum::Json<Value>| {
        let captured = captured.clone();
        async move {
            let users = request["messages"].as_array().unwrap().iter().filter(|message| message["role"] == "user")
                .map(|message| message["content"].as_str().unwrap().to_owned()).collect();
            captured.send(users).unwrap();
            ([ ("content-type", "text/event-stream") ],
                chunk(json!({"role":"assistant","content":"Committed reconnect reply"}), Value::Null) +
                &chunk(json!({}), json!("stop")) + "data: [DONE]\n\n")
        }
    }))).await;
    (server, requests)
}
