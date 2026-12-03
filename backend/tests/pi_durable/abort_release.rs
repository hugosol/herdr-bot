use super::*;

// S1/S2/S3, P16/P17: hold the real Node at a known model wait with a
// follow-up already accepted. An early acknowledgement would complete while
// Node is suspended; a fake cancellation would replay the follow-up later.
#[tokio::test]
async fn abort_withdraws_queued_input_and_the_same_node_answers_again() {
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    let (captured, mut requests) = mpsc::unbounded_channel();
    let provider = answer_provider(captured).await;
    fixture.configure_model(&format!("http://{}/v1", provider.addr()));
    let server = TestServer::start(&Config::load(&source).unwrap()).await;
    let launch = fixture.launch(&server).await;
    assert_eq!(launch.status, 201, "{}", launch.body);
    let chat: Value = serde_json::from_str(&launch.body).unwrap();
    let process = OwnedNode::open(&chat);
    let id = chat["chatId"].as_str().unwrap();
    let run = &chat["runId"];
    let mut events = SseConnection::open(server.addr(), &format!("{CREATE}/{id}/events"), &[]).await;
    assert_eq!(submit(&server, id, run, "active", "Wait at the provider").await.status, 202);
    assert_eq!(next_request(&mut requests).await, json!(["Wait at the provider"]));
    snapshot(&mut events, &chat, |view| view["streamingText"] == "Unfinished partial").await;
    assert_eq!(submit(&server, id, run, "queued", "Must not run").await.status, 202);
    assert!(requests.try_recv().is_err());

    let suspended = Suspended::new(&chat);
    let addr = server.addr();
    let route = format!("{CREATE}/{id}/abort");
    let body = json!({"runId": run}).to_string();
    let abort = tokio::spawn(async move { post_json_over_tcp(addr, &route, &body).await });
    snapshot(&mut events, &chat, |view| view["status"] == "aborting").await;
    assert!(!abort.is_finished(), "abort succeeded before Node could handle it");
    assert_eq!(submit(&server, id, run, "while-aborting", "Do not admit during abort").await.status, 409);
    drop(suspended);
    let result = timeout(WAIT, abort).await.unwrap().unwrap();
    assert_eq!(result.status, 200, "{}", result.body);
    let receipt: Value = serde_json::from_str(&result.body).unwrap();
    assert_eq!(receipt, json!({"chatId": id, "runId": run, "outcome": "aborted"}));
    let idle = snapshot(&mut events, &chat, |view| view["status"] == "ready" && view["abortCompleted"] == true).await;
    assert_eq!(idle["working"], false);
    assert!(idle.get("streamingText").is_none());
    assert_eq!(transcript(&idle), json!([["user", "Wait at the provider"]]));
    assert_eq!(unsafe { WaitForSingleObject(process.0.as_raw_handle(), 0) }, WAIT_TIMEOUT);

    assert_eq!(submit(&server, id, run, "fresh", "After cancellation").await.status, 202);
    assert_eq!(next_request(&mut requests).await, json!(["Wait at the provider", "After cancellation"]));
    let answered = snapshot(&mut events, &chat, |view| view["inputCompleted"] == "fresh" && view["working"] == false).await;
    assert_eq!(answered["pid"], chat["pid"]);
    assert_eq!(transcript(&answered), json!([
        ["user", "Wait at the provider"], ["user", "After cancellation"], ["assistant", "A fresh answer."]
    ]));
    drop((events, server, provider));
    process.assert_exited().await;
    fixture.close();
}

// S1/S2/S3, P19/P50: the provider requests a real tool that leaves a
// descendant alive; hold its handle and Node's before any release. Do not
// resume the timed-out Node before forcing release. A root-only kill or a
// global kill would fail the held-handle and sibling-interaction assertions.
#[tokio::test]
async fn releases_real_tool_tree_after_unconfirmed_abort_without_stopping_sibling() {
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    fs::write(fixture.path("zone/owned-tool.cjs"), "require('node:fs').writeFileSync('owned-tool.pid', String(process.pid)); setTimeout(() => {}, 20000)").unwrap();
    let executable = node().to_str().unwrap().replace('\\', "/").replace('\'', "'\\''");
    let command = format!("'{executable}' owned-tool.cjs");
    let (captured, mut requests) = mpsc::unbounded_channel();
    let provider = mechanical_provider(captured, Some(command)).await;
    fixture.configure_model(&format!("http://{}/v1", provider.addr()));
    let server = TestServer::start(&Config::load(&source).unwrap()).await;
    let launch = fixture.launch(&server).await;
    assert_eq!(launch.status, 201, "{}", launch.body);
    let a: Value = serde_json::from_str(&launch.body).unwrap();
    let node_a = OwnedNode::open(&a);
    let a_id = a["chatId"].as_str().unwrap();
    let open_b = post_json_over_tcp(server.addr(), CREATE, &json!({
        "zoneId":"runtime-zone", "name":"Surviving sibling", "model":"fixture/mechanical"
    }).to_string()).await;
    assert_eq!(open_b.status, 201, "{}", open_b.body);
    let b: Value = serde_json::from_str(&open_b.body).unwrap();
    let node_b = OwnedNode::open(&b);
    let b_id = b["chatId"].as_str().unwrap();
    let mut events = SseConnection::open(server.addr(), &format!("{CREATE}/{a_id}/events"), &[]).await;
    let mut sibling = SseConnection::open(server.addr(), &format!("{CREATE}/{b_id}/events"), &[]).await;

    assert_eq!(submit(&server, a_id, &a["runId"], "save", "Persist this first").await.status, 202);
    assert_eq!(next_request(&mut requests).await, json!(["Persist this first"]));
    snapshot(&mut events, &a, |view| view["inputCompleted"] == "save").await;
    assert_eq!(submit(&server, a_id, &a["runId"], "tool", "Run an owned tool").await.status, 202);
    assert_eq!(next_request(&mut requests).await, json!(["Persist this first", "Run an owned tool"]));
    let marker = fixture.path("zone/owned-tool.pid");
    let tool_pid = timeout(WAIT, async {
        loop {
            if let Ok(pid) = fs::read_to_string(&marker).and_then(|pid| pid.parse::<u32>().map_err(std::io::Error::other)) { break pid; }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    }).await.expect("real tool descendant did not create its PID marker");
    let tool = OwnedNode::open(&json!({"pid":tool_pid}));
    assert_eq!(tool.image().canonicalize().unwrap(), node().canonicalize().unwrap());

    for operation in ["abort", "release"] {
        assert_eq!(operate(&server, a_id, &b["runId"], operation).await.status, 409);
    }
    assert_eq!(view(&server, a_id).await["working"], true);
    let suspended = Suspended::new(&a);
    let aborted = operate(&server, a_id, &a["runId"], "abort").await;
    assert_eq!(aborted.status, 502, "{}", aborted.body);
    assert_eq!(serde_json::from_str::<Value>(&aborted.body).unwrap()["code"], "durable-abort-unconfirmed");
    let retained = view(&server, a_id).await;
    assert_eq!(retained["status"], "aborting");
    assert_eq!(retained["abortFailure"]["code"], "durable-abort-unconfirmed");
    assert_eq!(unsafe { WaitForSingleObject(tool.0.as_raw_handle(), 0) }, WAIT_TIMEOUT);

    let storage = fixture.path("local/sqlite-root").join(a_id);
    let metadata = fs::read(storage.join("chat.json")).unwrap();
    let release = operate(&server, a_id, &a["runId"], "release").await;
    assert_eq!(release.status, 200, "{}", release.body);
    assert_eq!(serde_json::from_str::<Value>(&release.body).unwrap(), json!({"chatId":a_id, "runId":a["runId"], "outcome":"released"}));
    for handle in [&node_a, &tool] {
        assert_eq!(unsafe { WaitForSingleObject(handle.0.as_raw_handle(), 0) }, WAIT_OBJECT_0, "release acknowledged a live process");
    }
    drop(suspended);
    snapshot(&mut events, &a, |view| view["status"] == "released").await;
    assert_eq!(get_over_tcp(server.addr(), &format!("{CREATE}/{a_id}")).await.status, 404);
    assert_eq!(fs::read(storage.join("chat.json")).unwrap(), metadata);
    let read = Command::new(node()).args(["--input-type=module", "-e", r#"
        import { DatabaseSync } from 'node:sqlite';
        const db = new DatabaseSync(process.argv[1], { readOnly: true });
        const rows = db.prepare('select record from entries').all();
        if (!rows.some(row => row.record.includes('Persist this first')) ||
            !rows.some(row => row.record.includes('A fresh answer.'))) process.exitCode = 1;
    "#]).arg(storage.join("conversation.sqlite")).output().unwrap();
    assert!(read.status.success(), "{}", String::from_utf8_lossy(&read.stderr));

    assert_eq!(submit(&server, b_id, &b["runId"], "sibling", "Only sibling continues").await.status, 202);
    assert_eq!(next_request(&mut requests).await, json!(["Only sibling continues"]));
    let answered = snapshot(&mut sibling, &b, |view| view["inputCompleted"] == "sibling").await;
    assert_eq!(transcript(&answered), json!([["user", "Only sibling continues"], ["assistant", "A fresh answer."]]));
    assert_eq!(unsafe { WaitForSingleObject(node_b.0.as_raw_handle(), 0) }, WAIT_TIMEOUT);
    assert_eq!(operate(&server, b_id, &b["runId"], "release").await.status, 200);
    node_b.assert_exited().await;
    drop((events, sibling, server, provider));
    fixture.close();
}

// S1/S2, P21: Windows does not signal the real Node handle while a
// debugger holds EXIT_PROCESS_DEBUG_EVENT. Hold that exact event throughout
// the response deadline; a successful termination request is not proof of exit.
#[tokio::test]
async fn retains_the_original_run_when_windows_has_not_confirmed_exit() {
    let fixture = Fixture::new();
    let source = fixture.config_source(&node());
    let provider = TestServer::start_app(axum::Router::new()).await;
    fixture.configure_model(&format!("http://{}/v1", provider.addr()));
    let server = TestServer::start(&Config::load(&source).unwrap()).await;
    let launch = fixture.launch(&server).await;
    assert_eq!(launch.status, 201, "{}", launch.body);
    let chat: Value = serde_json::from_str(&launch.body).unwrap();
    let process = OwnedNode::open(&chat);
    let id = chat["chatId"].as_str().unwrap();
    let run = &chat["runId"];
    let (attached, ready) = tokio::sync::oneshot::channel();
    let (exiting, exit_held) = tokio::sync::oneshot::channel();
    let (continue_exit, gate) = std::sync::mpsc::channel();
    let pid = chat["pid"].as_u64().unwrap() as u32;
    let debug = std::thread::spawn(move || hold_windows_exit(pid, attached, exiting, gate));
    timeout(WAIT, ready).await.unwrap().expect("debugger attached to owned Node");
    let addr = server.addr();
    let route = format!("{CREATE}/{id}/release");
    let body = json!({"runId": run}).to_string();
    let releasing = tokio::spawn(async move { post_json_over_tcp(addr, &route, &body).await });
    timeout(WAIT, exit_held).await.unwrap().expect("Windows delivered the exit debug event");
    let refused = timeout(WAIT, releasing).await.unwrap().unwrap();
    assert_eq!(refused.status, 502, "{}", refused.body);
    assert_eq!(serde_json::from_str::<Value>(&refused.body).unwrap()["code"], "durable-release-unconfirmed");
    assert_eq!(unsafe { WaitForSingleObject(process.0.as_raw_handle(), 0) }, WAIT_TIMEOUT);
    let retained = view(&server, id).await;
    assert_eq!(retained["runId"], *run);
    assert_eq!(retained["status"], "release-unconfirmed");
    assert_eq!(retained["releaseFailure"]["code"], "durable-release-unconfirmed");
    assert_eq!(submit(&server, id, run, "late", "Do not write during unconfirmed exit").await.status, 409);
    continue_exit.send(()).unwrap();
    debug.join().unwrap();
    process.assert_exited().await;
    assert_eq!(view(&server, id).await["status"], "release-unconfirmed");
    assert_eq!(operate(&server, id, run, "release").await.status, 200);
    assert_eq!(get_over_tcp(server.addr(), &format!("{CREATE}/{id}")).await.status, 404);
    drop((server, provider));
    fixture.close();
}

fn hold_windows_exit(
    pid: u32,
    ready: tokio::sync::oneshot::Sender<()>,
    exiting: tokio::sync::oneshot::Sender<()>,
    gate: std::sync::mpsc::Receiver<()>,
) {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, DBG_CONTINUE, DBG_EXCEPTION_NOT_HANDLED, EXCEPTION_BREAKPOINT},
        System::Diagnostics::Debug::{ContinueDebugEvent, CREATE_PROCESS_DEBUG_EVENT, DEBUG_EVENT, DebugActiveProcess,
            DebugActiveProcessStop, DebugSetProcessKillOnExit, EXCEPTION_DEBUG_EVENT, EXIT_PROCESS_DEBUG_EVENT,
            LOAD_DLL_DEBUG_EVENT, WaitForDebugEvent},
    };

    struct Detach(u32);
    impl Drop for Detach {
        fn drop(&mut self) { unsafe { DebugActiveProcessStop(self.0) }; }
    }
    // Attach only to the independently identified test Node. Keep the OS
    // termination path genuine: ContinueDebugEvent is the sole gate.
    assert_ne!(unsafe { DebugActiveProcess(pid) }, 0, "{}", std::io::Error::last_os_error());
    let _detach = Detach(pid);
    assert_ne!(unsafe { DebugSetProcessKillOnExit(0) }, 0);
    let mut ready = Some(ready);
    loop {
        let mut event = DEBUG_EVENT::default();
        assert_ne!(unsafe { WaitForDebugEvent(&mut event, (WAIT + WAIT).as_millis() as u32) }, 0, "{}", std::io::Error::last_os_error());
        let status = match event.dwDebugEventCode {
            CREATE_PROCESS_DEBUG_EVENT | LOAD_DLL_DEBUG_EVENT => {
                let file = unsafe { if event.dwDebugEventCode == CREATE_PROCESS_DEBUG_EVENT {
                    event.u.CreateProcessInfo.hFile
                } else { event.u.LoadDll.hFile } };
                if !file.is_null() { unsafe { CloseHandle(file) }; }
                DBG_CONTINUE
            }
            EXCEPTION_DEBUG_EVENT if unsafe { event.u.Exception.ExceptionRecord.ExceptionCode } == EXCEPTION_BREAKPOINT
                && ready.is_some() => DBG_CONTINUE,
            EXCEPTION_DEBUG_EVENT => DBG_EXCEPTION_NOT_HANDLED,
            EXIT_PROCESS_DEBUG_EVENT => {
                let _ = exiting.send(());
                let _ = gate.recv_timeout(WAIT); // Release also on assertion failure.
                assert_ne!(unsafe { ContinueDebugEvent(event.dwProcessId, event.dwThreadId, DBG_CONTINUE) }, 0);
                return;
            }
            _ => DBG_CONTINUE,
        };
        assert_ne!(unsafe { ContinueDebugEvent(event.dwProcessId, event.dwThreadId, status) }, 0);
        if event.dwDebugEventCode == EXCEPTION_DEBUG_EVENT && status == DBG_CONTINUE
            && let Some(ready) = ready.take()
        {
            let _ = ready.send(());
        }
    }
}

async fn operate(server: &TestServer, id: &str, run: &Value, operation: &str) -> super::super::super::common::HttpResponse {
    timeout(WAIT, post_json_over_tcp(server.addr(), &format!("{CREATE}/{id}/{operation}"), &json!({"runId": run}).to_string())).await.unwrap()
}

async fn answer_provider(captured: mpsc::UnboundedSender<Value>) -> TestServer {
    mechanical_provider(captured, None).await
}

async fn mechanical_provider(captured: mpsc::UnboundedSender<Value>, command: Option<String>) -> TestServer {
    TestServer::start_app(axum::Router::new().route("/v1/chat/completions", post(move |axum::Json(request): axum::Json<Value>| {
        let (captured, command) = (captured.clone(), command.clone());
        async move {
            let users: Vec<_> = request["messages"].as_array().unwrap().iter()
                .filter(|msg| msg["role"] == "user").map(|msg| msg["content"].clone()).collect();
            let blocked = users.last().unwrap() == "Wait at the provider";
            let use_tool = users.last().unwrap() == "Run an owned tool";
            captured.send(json!(users)).unwrap();
            let (delta, finish) = if use_tool {
                assert!(request["tools"].as_array().unwrap().iter().any(|tool| tool["function"]["name"] == "bash"));
                let args = json!({"command":command.unwrap(), "timeout": 30}).to_string();
                (json!({"role":"assistant", "tool_calls":[{"index":0,"id":"call_owned_tool","type":"function",
                    "function":{"name":"bash","arguments":args}}]}), "tool_calls")
            } else {
                let text = if blocked { "Unfinished partial" } else { "A fresh answer." };
                (json!({"role":"assistant","content":text}), "stop")
            };
            let first = futures_util::stream::iter([Ok::<_, Infallible>(chunk(delta, Value::Null))]);
            let done = futures_util::stream::once(async move {
                if blocked { std::future::pending::<()>().await; }
                Ok(chunk(json!({}), json!(finish)) + "data: [DONE]\n\n")
            });
            ([("content-type", "text/event-stream")], Body::from_stream(first.chain(done))).into_response()
        }
    }))).await
}

async fn next_request(requests: &mut mpsc::UnboundedReceiver<Value>) -> Value {
    timeout(WAIT, requests.recv()).await.unwrap().unwrap()
}

// Suspend the test-owned real process only; the backend, actual CLI, Harness,
// storage and model cancellation path all remain unchanged.
struct Suspended(OwnedHandle);

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtSuspendProcess(process: *mut std::ffi::c_void) -> i32;
    fn NtResumeProcess(process: *mut std::ffi::c_void) -> i32;
}

impl Suspended {
    fn new(chat: &Value) -> Self {
        use windows_sys::Win32::System::Threading::PROCESS_SUSPEND_RESUME;
        let pid = chat["pid"].as_u64().unwrap() as u32;
        let raw = unsafe { OpenProcess(PROCESS_SUSPEND_RESUME, 0, pid) };
        assert!(!raw.is_null(), "{}", std::io::Error::last_os_error());
        let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
        assert_eq!(unsafe { NtSuspendProcess(raw) }, 0);
        Self(handle)
    }
}

impl Drop for Suspended {
    fn drop(&mut self) { unsafe { NtResumeProcess(self.0.as_raw_handle()) }; }
}
