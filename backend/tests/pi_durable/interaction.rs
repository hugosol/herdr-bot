use super::*;
use super::super::common::sse::SseConnection;
use axum::{body::Body, response::IntoResponse, routing::post};
use futures_util::StreamExt;
use std::{convert::Infallible, sync::Arc};
use tokio::sync::{Notify, mpsc};

#[path = "abort_release.rs"]
mod abort_release;
#[path = "reconnect.rs"]
mod reconnect;

#[tokio::test]
async fn renders_partial_assistant_text_before_the_provider_finishes() {
    // S1/S2/S3, P14: a final-only projection cannot expose the literal
    // first segment while the actual provider's second segment is gated.
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    let finish = Arc::new(Notify::new());
    let provider_finish = Arc::clone(&finish);
    let (captured, mut requests) = mpsc::unbounded_channel();
    let provider = TestServer::start_app(axum::Router::new().route("/v1/chat/completions", post(move |axum::Json(request): axum::Json<Value>| {
        let provider_finish = Arc::clone(&provider_finish);
        let captured = captured.clone();
        async move {
            captured.send(request).unwrap();
            let first = futures_util::stream::iter([Ok::<_, Infallible>(chunk(json!({"role":"assistant","content":"First segment"}), Value::Null))]);
            let final_chunks = futures_util::stream::once(async move {
                provider_finish.notified().await;
                Ok(chunk(json!({"content":" and final."}), json!("stop")) + "data: [DONE]\n\n")
            });
            ([("content-type", "text/event-stream")], Body::from_stream(first.chain(final_chunks))).into_response()
        }
    }))).await;
    fixture.configure_model(&format!("http://{}/v1", provider.addr()));
    let server = TestServer::start(&Config::load(&source).unwrap()).await;
    let launch = fixture.launch(&server).await;
    assert_eq!(launch.status, 201, "{}", launch.body);
    let agent: Value = serde_json::from_str(&launch.body).unwrap();
    let process = OwnedNode::open(&agent);
    let id = agent["agentId"].as_str().unwrap();
    let mut events = SseConnection::open(server.addr(), &format!("{CREATE}/{id}/events"), &[]).await;
    let receipt = post_json_over_tcp(server.addr(), &format!("{CREATE}/{id}/input"), &json!({
        "runId":agent["runId"], "requestId":"segmented", "text":"First question"
    }).to_string()).await;
    assert_eq!(receipt.status, 202, "{}", receipt.body);
    let request = timeout(WAIT, requests.recv()).await.unwrap().unwrap();
    assert_eq!(request["messages"].as_array().unwrap().last().unwrap()["content"], "First question");
    let partial = snapshot(&mut events, &agent, |view| view["streamingText"] == "First segment").await;
    assert_eq!(transcript(&partial), json!([["user", "First question"]]));
    finish.notify_one();
    let complete = snapshot(&mut events, &agent, |view| {
        transcript(view) == json!([["user", "First question"], ["assistant", "First segment and final."]])
    }).await;
    assert!(complete.get("streamingText").is_none());
    drop((events, server, provider));
    process.assert_exited().await;
    fixture.close().await;
}

#[tokio::test]
async fn attributes_parallel_progress_outcomes_and_follow_up_to_the_receiving_run() {
    // S1/S2/S3, P11/P12/P13/P14/P18: overlap two native turns, refuse an
    // A-with-B-run POST, and settle B as an error while A remains gated.
    // The provider history (not the POST body) identifies each recipient.
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    let finish_a = Arc::new(Notify::new());
    let fail_b = Arc::new(Notify::new());
    let (a_gate, b_gate) = (finish_a.clone(), fail_b.clone());
    let (captured, mut requests) = mpsc::unbounded_channel();
    let provider = TestServer::start_app(axum::Router::new().route("/v1/chat/completions", post(move |axum::Json(request): axum::Json<Value>| {
        let (a_gate, b_gate, captured) = (a_gate.clone(), b_gate.clone(), captured.clone());
        async move {
            let user_messages: Vec<_> = request["messages"].as_array().unwrap().iter()
                .filter(|msg| msg["role"] == "user").map(|msg| msg["content"].clone()).collect();
            let latest = user_messages.last().unwrap().as_str().unwrap().to_owned();
            captured.send(user_messages).unwrap();
            if latest == "Beta draft: refuse" {
                b_gate.notified().await;
                return (axum::http::StatusCode::BAD_REQUEST, axum::Json(json!({"error":{"message":"Controlled failure"}}))).into_response();
            }
            let text = if latest == "Alpha draft: begin" { "Alpha first answer" } else { "Alpha second answer" };
            let first = futures_util::stream::iter([Ok::<_, Infallible>(chunk(json!({"role":"assistant","content":text}), Value::Null))]);
            let done = futures_util::stream::once(async move {
                if latest == "Alpha draft: begin" { a_gate.notified().await; }
                Ok(chunk(json!({}), json!("stop")) + "data: [DONE]\n\n")
            });
            ([("content-type", "text/event-stream")], Body::from_stream(first.chain(done))).into_response()
        }
    }))).await;
    fixture.configure_model(&format!("http://{}/v1", provider.addr()));
    let server = TestServer::start(&Config::load(&source).unwrap()).await;
    let launch_a = fixture.launch(&server).await;
    assert_eq!(launch_a.status, 201, "{}", launch_a.body);
    let a: Value = serde_json::from_str(&launch_a.body).unwrap();
    let node_a = OwnedNode::open(&a);
    let launch_b = timeout(LAUNCH_WAIT, post_json_over_tcp(server.addr(), CREATE, &json!({
        "zoneId":"runtime-zone", "name":"Beta", "model":"fixture/mechanical"
    }).to_string())).await.unwrap();
    assert_eq!(launch_b.status, 201, "{}", launch_b.body);
    let b: Value = serde_json::from_str(&launch_b.body).unwrap();
    let node_b = OwnedNode::open(&b);
    let a_id = a["agentId"].as_str().unwrap();
    let b_id = b["agentId"].as_str().unwrap();
    let mut a_events = SseConnection::open(server.addr(), &format!("{CREATE}/{a_id}/events"), &[]).await;
    let mut b_events = SseConnection::open(server.addr(), &format!("{CREATE}/{b_id}/events"), &[]).await;
    let rejected = submit(&server, a_id, &b["runId"], "crossed", "Must never reach the provider").await;
    assert_eq!(rejected.status, 409, "{}", rejected.body);
    let result = submit(&server, a_id, &a["runId"], "alpha-1", "Alpha draft: begin").await;
    assert_eq!(result.status, 202, "{}", result.body);
    assert_eq!(timeout(WAIT, requests.recv()).await.unwrap().unwrap(), [json!("Alpha draft: begin")]);
    let result = submit(&server, b_id, &b["runId"], "beta-1", "Beta draft: refuse").await;
    assert_eq!(result.status, 202, "{}", result.body);
    assert_eq!(timeout(WAIT, requests.recv()).await.unwrap().unwrap(), [json!("Beta draft: refuse")]);
    let _: Value = snapshot(&mut a_events, &a, |view| view["working"] == true && view["streamingText"] == "Alpha first answer").await;
    snapshot(&mut b_events, &b, |view| view["working"] == true).await;
    fail_b.notify_one();
    let beta_failure = snapshot(&mut b_events, &b, |view| view["inputFailure"]["requestId"] == "beta-1" && view["working"] == false).await;
    assert_eq!(beta_failure["inputFailure"]["code"], "model-failed");
    assert_eq!(transcript(&beta_failure), json!([["user", "Beta draft: refuse"]]));
    let active_a = view(&server, a_id).await;
    assert_eq!(active_a["working"], true);
    assert!(active_a.get("inputFailure").is_none());
    finish_a.notify_one();
    let alpha_success = snapshot(&mut a_events, &a, |view| view["inputCompleted"] == "alpha-1" && view["working"] == false).await;
    assert_eq!(transcript(&alpha_success), json!([["user", "Alpha draft: begin"], ["assistant", "Alpha first answer"]]));
    let result = submit(&server, a_id, &a["runId"], "alpha-2", "Alpha follow-up").await;
    assert_eq!(result.status, 202, "{}", result.body);
    assert_eq!(timeout(WAIT, requests.recv()).await.unwrap().unwrap(), [json!("Alpha draft: begin"), json!("Alpha follow-up")]);
    let follow_up = snapshot(&mut a_events, &a, |view| view["inputCompleted"] == "alpha-2" && view["messages"].as_array().unwrap().len() == 4).await;
    assert_eq!(transcript(&follow_up), json!([["user", "Alpha draft: begin"], ["assistant", "Alpha first answer"], ["user", "Alpha follow-up"], ["assistant", "Alpha second answer"]]));
    assert_eq!(view(&server, b_id).await["inputFailure"]["requestId"], "beta-1");
    assert!(requests.try_recv().is_err());
    drop((a_events, b_events, server, provider));
    node_a.assert_exited().await;
    node_b.assert_exited().await;
    fixture.close().await;
}

async fn submit(server: &TestServer, id: &str, run: &Value, request: &str, text: &str) -> super::super::common::HttpResponse {
    timeout(WAIT, post_json_over_tcp(server.addr(), &format!("{CREATE}/{id}/input"), &json!({
        "runId":run, "requestId":request, "text":text
    }).to_string())).await.unwrap()
}

fn chunk(delta: Value, reason: Value) -> String {
    format!("data: {}\n\n", json!({
        "id":"fixture-response", "object":"chat.completion.chunk", "created":1, "model":"mechanical",
        "choices":[{"index":0,"delta":delta,"finish_reason":reason}]
    }))
}

async fn snapshot(events: &mut SseConnection, agent: &Value, matches: impl Fn(&Value) -> bool) -> Value {
    let mut last = Value::Null;
    timeout(WAIT, async {
        loop {
            let Some(event) = events.next_frame_within(WAIT).await else { break false; };
            if event.event.is_none() { continue; }
            event.named("snapshot");
            last = event.json();
            assert_eq!(last["agentId"], agent["agentId"]);
            assert_eq!(last["runId"], agent["runId"]);
            if matches(&last) { break true; }
        }
    }).await.ok().filter(|matched| *matched)
        .unwrap_or_else(|| panic!("expected Agent snapshot; last seen: {last}"));
    last
}

fn transcript(view: &Value) -> Value {
    Value::Array(view["messages"].as_array().unwrap().iter().map(|m| json!([m["role"], m["text"]])).collect())
}
