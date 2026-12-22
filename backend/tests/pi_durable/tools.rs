use super::*;
use super::super::common::sse::SseConnection;
use axum::{response::IntoResponse, routing::post};
use std::sync::{Arc, atomic::{AtomicUsize, Ordering}};
use tokio::sync::mpsc;

const WRITE_BODY: &str = "write-body-hidden\nsecond line\n";
const EDIT_BEFORE: &str = "old-edit-hidden";
const EDIT_AFTER: &str = "new-edit-hidden";
const READ_RESULT: &str = "native-read-hidden";
const STDOUT: &str = "native-stdout-hidden";
const STDERR: &str = "native-stderr-hidden";
const COMMAND: &str = "read -r pid </proc/$$/winpid; printf '%s\\n' \"$pid\" > bash.pid\nwhile [[ ! -f gate ]]; do sleep .05; done\ncat out.txt | tee ../bash-effect.txt; cat err.txt >&2";

fn call(index: u32, id: &str, name: &str, args: Value) -> Value {
    json!({"index":index, "id":id, "type":"function", "function":{"name":name, "arguments":args.to_string()}})
}

fn completion(delta: Value, reason: &str) -> String {
    let chunk = |delta, finish| json!({
        "id":"tools-fixture", "object":"chat.completion.chunk", "created":1, "model":"mechanical",
        "choices":[{"index":0, "delta":delta, "finish_reason":finish}]
    });
    format!("data: {}\n\ndata: {}\n\ndata: [DONE]\n\n", chunk(delta, Value::Null), chunk(json!({}), json!(reason)))
}

async fn snapshot(events: &mut SseConnection, predicate: impl Fn(&Value) -> bool) -> Value {
    let mut last = Value::Null;
    let result = timeout(WAIT, async {
        loop {
            let Some(frame) = events.next_frame_within(WAIT).await else { return false; };
            if frame.event.is_none() { continue; }
            frame.named("snapshot");
            last = frame.json();
            if predicate(&last) { return true; }
        }
    }).await;
    assert!(matches!(result, Ok(true)), "last tools snapshot: {last}");
    last
}

#[tokio::test]
async fn tools_execute_in_zone_and_reconnect_to_the_same_native_calls() {
    // S1/S2/S3, P4/P28–P32/P44: the loopback provider emits fixed calls, not
    // results. Missing execution cannot produce file bytes or the selected
    // read line. A second assistant record reuses the read callId; a callId-
    // only key would overwrite it. Fresh SSE + GET independently read back
    // the same rows while the allowed command is gated and after it finishes.
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    for dir in ["left", "right"] { fs::create_dir(fixture.path(&format!("zone/{dir}"))).unwrap(); }
    fs::write(fixture.path("zone/right/same.txt"), format!("keep\n{EDIT_BEFORE}\nend\n")).unwrap();
    fs::write(fixture.path("zone/read.txt"), format!("line 1 must not return\n{READ_RESULT}\nline 3 must not return\n")).unwrap();
    fs::write(fixture.path("zone/out.txt"), STDOUT).unwrap();
    fs::write(fixture.path("zone/err.txt"), STDERR).unwrap();
    let rounds = Arc::new(AtomicUsize::new(0));
    let (requests, mut captured) = mpsc::unbounded_channel();
    let provider = TestServer::start_app(axum::Router::new().route("/v1/chat/completions", post(move |axum::Json(request): axum::Json<Value>| {
        let round = rounds.fetch_add(1, Ordering::Relaxed);
        let requests = requests.clone();
        async move {
            requests.send(request).unwrap();
            let (delta, reason) = match round {
                0 => (json!({"role":"assistant", "tool_calls":[
                    call(0, "repeat-read", "read", json!({"path":"read.txt", "offset":2, "limit":1})),
                    call(1, "unique-write", "write", json!({"path":"left/same.txt", "content":WRITE_BODY})),
                    call(2, "unique-edit", "edit", json!({"path":"right/same.txt", "edits":[{"oldText":EDIT_BEFORE, "newText":EDIT_AFTER}]})),
                    call(3, "gated-bash", "bash", json!({"command":COMMAND, "timeout":6})),
                ]}), "tool_calls"),
                1 => (json!({"role":"assistant", "tool_calls":[
                    call(0, "repeat-read", "read", json!({"path":"missing.txt"})),
                ]}), "tool_calls"),
                2 => (json!({"role":"assistant", "content":"Fixture turn ended."}), "stop"),
                _ => return axum::http::StatusCode::BAD_REQUEST.into_response(),
            };
            ([("content-type", "text/event-stream")], completion(delta, reason)).into_response()
        }
    }))).await;
    fixture.configure_model(&format!("http://{}/v1", provider.addr()));
    let server = TestServer::start(&Config::load(&source).unwrap()).await;
    let launch = fixture.launch(&server).await;
    assert_eq!(launch.status, 201, "{}", launch.body);
    let agent: Value = serde_json::from_str(&launch.body).unwrap();
    let process = OwnedNode::open(&agent);
    let id = agent["agentId"].as_str().unwrap();
    let event_path = format!("{CREATE}/{id}/events");
    let mut events = SseConnection::open(server.addr(), &event_path, &[]).await;
    let receipt = post_json_over_tcp(server.addr(), &format!("{CREATE}/{id}/input"), &json!({
        "runId":agent["runId"], "requestId":"do-tools", "text":"Perform the prearranged operations."
    }).to_string()).await;
    assert_eq!(receipt.status, 202, "{}", receipt.body);
    let first = timeout(WAIT, captured.recv()).await.unwrap().unwrap();
    let mut names: Vec<_> = first["tools"].as_array().expect("four tools offered").iter()
        .map(|tool| tool["function"]["name"].as_str().unwrap()).collect();
    names.sort_unstable();
    assert_eq!(names, ["bash", "edit", "read", "write"]);

    let running = snapshot(&mut events, |view| view["tools"].as_array().is_some_and(|tools| tools.iter().any(|tool| {
        tool["callId"] == "gated-bash" && tool["status"] == "running"
    }))).await;
    let shell = timeout(WAIT, async { loop {
        if let Ok(pid) = fs::read_to_string(fixture.path("zone/bash.pid")) {
            if let Ok(pid) = pid.trim().parse::<u32>() { break OwnedNode::open(&json!({"pid":pid})); }
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }}).await.expect("owned Git Bash PID before releasing gate");
    assert!(!fixture.path("bash-effect.txt").exists());
    let active = &running["tools"][3];
    assert_eq!(active["callId"], "gated-bash");
    assert_eq!(active["command"], COMMAND);
    assert_eq!(active["timeout"], 6.0);
    assert!(active.get("isError").is_none());
    drop(events);
    let mut events = SseConnection::open(server.addr(), &event_path, &[]).await;
    let reconnected = snapshot(&mut events, |view| view["tools"][3]["status"] == "running").await;
    assert_eq!(reconnected["tools"].as_array().unwrap().len(), 4);
    assert_eq!(reconnected["tools"][3], *active);
    fs::write(fixture.path("zone/gate"), b"go").unwrap();
    shell.assert_exited().await;
    let second = timeout(WAIT, captured.recv()).await.unwrap().unwrap();
    let results = second["messages"].as_array().unwrap();
    let contains = |id: &str, text: &str| results.iter().any(|item| {
        item["role"] == "tool" && item["tool_call_id"] == id && item["content"].as_str().is_some_and(|content| content.contains(text))
    });
    assert!(contains("repeat-read", READ_RESULT));
    assert!(!contains("repeat-read", "must not return"));
    assert!(contains("gated-bash", STDOUT));
    assert!(contains("gated-bash", STDERR));
    assert_eq!(fs::read(fixture.path("zone/left/same.txt")).unwrap(), WRITE_BODY.as_bytes());
    assert_eq!(fs::read(fixture.path("zone/right/same.txt")).unwrap(), b"keep\nnew-edit-hidden\nend\n");
    assert_eq!(fs::read(fixture.path("bash-effect.txt")).unwrap(), STDOUT.as_bytes());
    let final_view = snapshot(&mut events, |view| view["inputCompleted"] == "do-tools").await;
    let tools = final_view["tools"].as_array().expect("historical tools");
    assert_eq!(tools.len(), 5);
    assert_eq!(tools.iter().map(|tool| (&tool["name"], &tool["status"], &tool["isError"])).collect::<Vec<_>>(), vec![
        (&json!("read"), &json!("done"), &json!(false)), (&json!("write"), &json!("done"), &json!(false)),
        (&json!("edit"), &json!("done"), &json!(false)), (&json!("bash"), &json!("done"), &json!(false)),
        (&json!("read"), &json!("done"), &json!(true)),
    ]);
    assert_eq!(tools[0]["path"], "read.txt");
    assert_eq!((tools[0]["offset"].as_f64(), tools[0]["limit"].as_f64()), (Some(2.0), Some(1.0)));
    assert_eq!(tools[1]["path"], "left/same.txt");
    assert_eq!(tools[2]["path"], "right/same.txt");
    assert_eq!(tools[3]["entryId"], active["entryId"]);
    assert_eq!(tools[4]["path"], "missing.txt");
    assert_eq!(tools[4]["callId"], tools[0]["callId"]);
    assert_ne!(tools[4]["entryId"], tools[0]["entryId"]);
    assert!(tools.iter().all(|tool| tool["conversationId"] == agent["conversationId"]));
    assert_eq!(view(&server, id).await["tools"], final_view["tools"]);
    drop(events);
    let mut fresh = SseConnection::open(server.addr(), &event_path, &[]).await;
    assert_eq!(snapshot(&mut fresh, |view| view["inputCompleted"] == "do-tools").await["tools"], final_view["tools"]);
    let write_args: Value = serde_json::from_str(tools[1]["argumentsText"].as_str().unwrap()).unwrap();
    assert_eq!(write_args["content"], WRITE_BODY);
    let edit_args: Value = serde_json::from_str(tools[2]["argumentsText"].as_str().unwrap()).unwrap();
    assert_eq!(edit_args["edits"][0], json!({"oldText":EDIT_BEFORE,"newText":EDIT_AFTER}));
    assert!(tools[0]["resultText"].as_str().unwrap().contains(READ_RESULT));
    let bash_result = tools[3]["resultText"].as_str().unwrap();
    assert!(bash_result.contains(STDOUT) && bash_result.contains(STDERR));
    assert!(tools[4]["errorText"].as_str().unwrap().contains("missing.txt"));
    assert!(tools.iter().all(|tool| !tool["summary"].as_str().unwrap().contains('\n')));
    drop((fresh, server, provider));
    process.assert_exited().await;
    fixture.close().await;
}
