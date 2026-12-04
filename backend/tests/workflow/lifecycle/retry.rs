//! Approved S2/S3/S4: HTTP, real storage, production Herdr adapter with owned host.
use super::*;

async fn action(s: &Scenario, name: &str, body: Value, status: u16) -> Value {
    let response = s.agent("retry-manager", &format!("/api/workflow/manager/{name}"), body).await;
    assert_eq!(response.status, status, "{}", response.body);
    serde_json::from_str(&response.body).unwrap()
}
async fn failed_execution(s: &Scenario) -> (Value, Value) {
    let started = s.start("retry-manager").await;
    s.herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":"retry-old"},"native_cwd":s.data.path().join("node-zone")}));
    let dispatched = s.dispatch("retry-manager", &["A"]).await;
    let old = dispatched["snapshot"]["nodes"]["A"]["execution"].clone();
    action(s, "fail", json!({"nodeId":"A","reason":"Original execution left partial output"}), 200).await;
    (started, old)
}
async fn report(s: &Scenario, identity: &str, body: &str) -> Value {
    let response = s.agent(identity, "/api/workflow/node/report", json!({"body":body,"canComplete":body == "NEW-2: current final result"})).await;
    assert_eq!(response.status, 200, "{}", response.body);
    serde_json::from_str::<Value>(&response.body).unwrap()["report"].clone()
}

// P27.02/P41.01/P68.07: old/current/old/current reports retain all literal
// bodies, but only the current execution's latest ID is a handoff pending item.
// Plausible violation: last report wins regardless of execution, or old Chat
// loses report access. Use the real report/collect/complete HTTP interfaces.
#[tokio::test]
async fn late_old_reports_remain_history_without_controlling_new_execution() {
    let s = Scenario::without_output_contract().await;
    let (started, old) = failed_execution(&s).await;
    let root = s.config.scheduler.run_directory.join(started["id"].as_str().unwrap());
    let first = report(&s, "retry-old", "OLD-1: partial output only").await;
    s.herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":"retry-new"},"native_cwd":s.data.path().join("node-zone")}));
    let retry = action(&s, "retry", retry_body(), 200).await;
    let new = retry["snapshot"]["nodes"]["A"]["execution"].clone();
    assert!(retry["pendingReports"].get("A").is_none());
    let late = report(&s, "retry-old", "OLD-2: late old completion claim").await;
    let query = action(&s, "status", json!({}), 200).await;
    assert!(query["pendingReports"].get("A").is_none());
    assert_eq!(query["snapshot"]["nodes"]["A"]["status"], "running");
    let current = report(&s, "retry-new", "NEW-1: current result").await;
    let later = report(&s, "retry-old", "OLD-3: newer timestamp is not applicability").await;
    let collect = action(&s, "collect", json!({}), 200).await;
    assert_eq!(collect["pendingReports"]["A"], current["id"]);
    let latest = report(&s, "retry-new", "NEW-2: current final result").await;
    let query = action(&s, "status", json!({}), 200).await;
    assert_eq!(query["pendingReports"]["A"], latest["id"]);
    assert_eq!(query["reports"], json!([first, late, current, later, latest]));
    for index in [0, 1, 3] {
        assert_eq!(query["reports"][index]["executionId"], old["id"]);
        assert_eq!(query["reports"][index]["from"], old["chat"]);
    }
    for index in [2, 4] { assert_eq!(query["reports"][index]["executionId"], new["id"]); }
    assert_eq!(common::read_json_lines(&root.join("messages.jsonl")), query["reports"].as_array().unwrap().to_owned());
    let calls = s.herdr.calls();
    for (name, body) in [
        ("complete", json!({"nodeId":"A","reason":"old cannot complete new"})),
        ("fail", json!({"nodeId":"A","reason":"old cannot fail new"})),
        ("retry", retry_body()),
    ] {
        let denied = s.agent("retry-old", &format!("/api/workflow/manager/{name}"), body).await;
        assert_eq!(denied.status, 403, "{}", denied.body);
        assert!(serde_json::from_str::<Value>(&denied.body).unwrap()["code"].is_string());
    }
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(s.herdr.calls(), calls);
    assert_eq!(action(&s, "status", json!({}), 200).await["snapshot"], retry["snapshot"]);
    approve_execution(&s, "retry-new").await;
    let completed = action(&s, "complete", json!({"nodeId":"A","reason":"Accept only NEW-2"}), 200).await;
    assert!(completed["pendingReports"].get("A").is_none());
    report(&s, "retry-old", "OLD-4: after handoff").await;
    assert!(action(&s, "status", json!({}), 200).await["pendingReports"].get("A").is_none());
}

#[tokio::test]
async fn startup_retry_ignores_unreadable_history_and_preserves_old_execution() {
    let s = Scenario::new().await;
    let (_, old) = failed_execution(&s).await;
    let historical = s.config.scheduler.run_directory.join("unreadable-history");
    fs::create_dir(&historical).unwrap();
    fs::write(historical.join("run.json"), b"{}").unwrap();
    s.herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":"retry-second"},"native_cwd":s.data.path().join("node-zone")}));
    let result = action(&s, "retry", retry_body(), 200).await;
    assert_eq!(result["result"]["status"], "running", "{result}");
    assert_eq!(result["result"]["effects"]["associationSaved"], true);
    assert_eq!(result["result"]["effects"]["inputSubmitted"], true);
    assert_eq!(result["snapshot"]["nodes"]["A"]["execution"]["chat"]["chatId"], s.chat("retry-second").chat_id);
    assert_eq!(result["snapshot"]["nodes"]["A"]["previousExecutions"][0]["execution"], old);
    let calls = s.herdr.calls();
    let prompts: Vec<_> = calls.iter().filter(|c| c["kind"] == "agent_prompt").collect();
    assert_eq!(prompts.len(), 3);
    let text = common::prompt_body(prompts[2]);
    assert!(text.starts_with("/skill:teach NODE-FIXED\n\n你负责本次派发的工作"));
    assert!(text.contains("\n\nNode ID: A\n"));
    assert!(text.contains("[Run background / runInput]\nMANAGER-USER-SECRET\n[/Run background / runInput]"));
    assert!(text.ends_with("[Business input]\nNODE-INPUT\n第二行"));
    assert_eq!(fs::read(historical.join("run.json")).unwrap(), b"{}");
}

// P13.03/P45.03/P41.01: controlled identity/history/submit failure must retain a
// distinct attempt and old failure; errors cannot be attributed to the old Chat.
// Existing shared launch behavior is verified directly, without fabricated red.
#[tokio::test]
async fn retry_startup_failures_keep_both_attempts_and_do_not_rollback() {
    for stage in ["identity", "history", "submit"] {
        let s = Scenario::new().await;
        let (started, old) = failed_execution(&s).await;
        let root = s.config.scheduler.run_directory.join(started["id"].as_str().unwrap());
        let artifact = s.data.path().join("node-zone/old-artifact");
        fs::write(&artifact, "keep old side effects").unwrap();
        let before_calls = s.herdr.calls().len();
        let original_history = fs::read(&s.config.sessions.history_file).unwrap();
        if stage == "history" {
            fs::remove_file(&s.config.sessions.history_file).unwrap();
            fs::create_dir(&s.config.sessions.history_file).unwrap();
        }
        s.herdr.set_behavior(if stage == "identity" { json!({"native_session":{"source":"untrusted","agent":"omp","kind":"id","value":"retry-invalid-identity"},"native_cwd":s.data.path().join("node-zone")}) } else { json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":"retry-submit-failure"},"native_cwd":s.data.path().join("node-zone"),"fail_prompt":true}) });
        let retried = action(&s, "retry", retry_body(), 200).await;
        let node = &retried["snapshot"]["nodes"]["A"];
        assert_eq!(retried["result"]["status"], "failed");
        assert_eq!(node["failure"]["stage"], if stage == "history" { "identity" } else { stage });
        assert_ne!(node["execution"]["id"], old["id"]);
        assert_eq!(node["previousExecutions"][0]["execution"], old);
        assert_eq!(node["previousExecutions"][0]["failure"]["message"], "Original execution left partial output");
        let effects = &retried["result"]["effects"];
        assert_eq!(effects["agentStarted"], true);
        assert_eq!(effects["associationSaved"], stage == "submit");
        assert_eq!(effects["inputAttempted"], stage == "submit");
        assert_eq!(effects["inputSubmitted"], false);
        assert_ne!(effects["agentName"], old["chat"]["agentName"]);
        assert_ne!(effects["tabId"], old["chat"]["tabId"]);
        if stage == "submit" { assert_eq!(node["execution"]["chat"]["chatId"], s.chat("retry-submit-failure").chat_id); }
        else { assert!(node["execution"]["chat"].is_null()); }
        assert_eq!(common::read_json_lines(&s.herdr.path().join("started.jsonl")).len(), 3);
        let events = common::read_json_lines(&root.join("history.jsonl"));
        assert_eq!(events[3]["action"], "retry");
        assert_eq!(events[3]["failure"], node["failure"]);
        assert_eq!(events[3]["previousExecution"], old);
        assert_eq!(serde_json::from_slice::<Value>(&fs::read(root.join("run.json")).unwrap()).unwrap(), retried["snapshot"]);
        let calls = s.herdr.calls();
        assert_eq!(calls.iter().filter(|c| c["kind"] == "agent_prompt").count(), if stage == "submit" { 3 } else { 2 });
        assert_retry_launch_calls(&calls[before_calls..], stage == "submit");
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(s.herdr.calls(), calls);
        assert_eq!(fs::read_to_string(artifact).unwrap(), "keep old side effects");
        if stage == "history" {
            fs::remove_dir(&s.config.sessions.history_file).unwrap();
            fs::write(&s.config.sessions.history_file, original_history).unwrap();
        }
    }
}

// P13.03/P45.03: disk becomes unavailable only after new Chat started.
// Result must identify the uncommitted new attempt, snapshot stays old, no input.
#[tokio::test]
async fn retry_association_failure_exposes_new_attempt_without_overwriting_old_snapshot() {
    let s = Scenario::new().await;
    let (started, old) = failed_execution(&s).await;
    let root = s.config.scheduler.run_directory.join(started["id"].as_str().unwrap());
    let path = root.join("run.json");
    let original = fs::read(&path).unwrap();
    let history = fs::read(root.join("history.jsonl")).unwrap();
    let release = s.data.path().join("retry-identity-release");
    s.herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":"retry-uncommitted"},"native_cwd":s.data.path().join("node-zone"),"native_session_gate":{"wait_for_file":release,"timeout_ms":10000}}));
    let before_retry = s.herdr.calls().len();
    let addr = s.server.addr();
    let manager = s.chat("retry-manager");
    let request = tokio::spawn(async move { agent_post(addr, &manager, "/api/workflow/manager/retry", retry_body()).await });
    assert!(common::wait_until(Duration::from_secs(5), || s.herdr.calls().iter().skip(before_retry).any(|call| call["kind"] == "agent_get")).await);
    fs::remove_file(&path).unwrap(); fs::create_dir(&path).unwrap();
    fs::write(release, b"release").unwrap();
    let response = request.await.unwrap();
    // Restore the owned fault before assertions, preserving original facts.
    fs::remove_dir(&path).unwrap(); fs::write(&path, &original).unwrap();
    assert_eq!(response.status, 200, "{}", response.body);
    let retry: Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(retry["result"]["failure"]["stage"], "association");
    let registration = s.chat("retry-uncommitted");
    assert_eq!(retry["result"]["effects"]["chatId"], registration.chat_id);
    assert_eq!(retry["result"]["effects"]["sessionId"], "retry-uncommitted");
    assert_eq!(retry["result"]["effects"]["agentStarted"], true);
    assert_eq!(retry["result"]["effects"]["associationSaved"], false);
    assert_eq!(retry["result"]["effects"]["inputAttempted"], false);
    assert!(retry["result"]["persistenceError"].is_string());
    assert!(retry["result"]["execution"]["id"].is_string());
    assert_ne!(retry["result"]["execution"]["id"], old["id"]);
    assert_eq!(retry["result"]["execution"]["chat"]["chatId"], registration.chat_id);
    assert_eq!(retry["snapshot"], serde_json::from_slice::<Value>(&original).unwrap());
    assert_eq!(fs::read(root.join("history.jsonl")).unwrap(), history);
    assert_eq!(s.herdr.calls().iter().filter(|c| c["kind"] == "agent_prompt").count(), 2);
    assert_eq!(common::read_json_lines(&s.herdr.path().join("started.jsonl")).len(), 3);
    let calls = s.herdr.calls();
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(s.herdr.calls(), calls);
}

// P36.03/P41.01: pause rejects before any external call; resume alone does
// nothing. Explicit confirmed retry afterward is the only new launch.
#[tokio::test]
async fn paused_retry_requires_explicit_resume_and_human_confirmation() {
    let s = Scenario::new().await;
    let (started, _) = failed_execution(&s).await;
    let root = s.config.scheduler.run_directory.join(started["id"].as_str().unwrap());
    action(&s, "pause", json!({}), 200).await;
    let before = fs::read(root.join("run.json")).unwrap();
    let history = fs::read(root.join("history.jsonl")).unwrap();
    let calls = s.herdr.calls();
    let paused = action(&s, "retry", retry_body(), 409).await;
    assert_eq!(paused["code"], "run-paused");
    assert_eq!(paused["changed"], false);
    assert_eq!(fs::read(root.join("run.json")).unwrap(), before);
    assert_eq!(fs::read(root.join("history.jsonl")).unwrap(), history);
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(s.herdr.calls(), calls);
    action(&s, "resume", json!({}), 200).await;
    for body in [json!({"nodeId":"A","confirmed":false,"reason":"Not checked"}), json!({"nodeId":"A","confirmed":true,"reason":"  "})] {
        assert_eq!(action(&s, "retry", body, 409).await["code"], "retry-confirmation-required");
    }
    let addr = s.server.addr();
    let stranger = ChatCredentials::register(addr, "stranger", json!({"cwd":s.data.path(),"business":true,"agentType":"omp"})).await;
    for chat in [&s.chat("retry-old"), &stranger] {
        let denied = agent_post(addr, chat, "/api/workflow/manager/retry", retry_body()).await;
        assert_eq!(denied.status, 403, "{}", denied.body);
    }
    for field in ["runId", "executionId", "role"] {
        let mut body = retry_body(); body[field] = json!("forged");
        action(&s, "retry", body, 400).await;
    }
    assert_eq!(action(&s, "retry", json!({"nodeId":"B","confirmed":true,"reason":"pending is not failed"}), 409).await["code"], "node-not-retryable");
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(s.herdr.calls(), calls);
    s.herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":"resumed-retry"},"native_cwd":s.data.path().join("node-zone")}));
    assert_eq!(action(&s, "retry", retry_body(), 200).await["result"]["status"], "running");
    let calls = s.herdr.calls();
    assert_eq!(action(&s, "retry", retry_body(), 409).await["code"], "node-not-retryable");
    assert_eq!(s.herdr.calls(), calls);
}

// P35.04: reach terminal through actual handoffs, not a fabricated snapshot.
// Retry cannot create another Chat or alter the first finish/old failure facts.
#[tokio::test]
async fn terminal_run_rejects_retry_without_new_chat_or_record_changes() {
    let s = Scenario::without_output_contract().await;
    let (started, _) = failed_execution(&s).await;
    submit_report(&s, "retry-old", "Repaired result ready for manual handoff", true).await;
    approve_execution(&s, "retry-old").await;
    action(&s, "complete", json!({"nodeId":"A","reason":"User supplied final result"}), 200).await;
    for (node, native) in [("B", "terminal-B"), ("C", "terminal-C")] {
        s.herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":native},"native_cwd":s.data.path().join("node-zone")}));
        s.dispatch("retry-manager", &[node]).await;
        approve_execution(&s, native).await;
        submit_report(&s, native, "Final output verified", true).await;
        action(&s, "complete", json!({"nodeId":node,"reason":"Verified final output"}), 200).await;
    }
    let finished = action(&s, "finish", json!({}), 200).await;
    let root = s.config.scheduler.run_directory.join(started["id"].as_str().unwrap());
    let bytes = ["run.json", "history.jsonl", "messages.jsonl"].map(|name| fs::read(root.join(name)).unwrap());
    let calls = s.herdr.calls();
    let denied = action(&s, "retry", retry_body(), 409).await;
    assert_eq!(denied["code"], "run-terminal");
    assert_eq!(denied["snapshot"], finished["snapshot"]);
    assert_eq!(action(&s, "status", json!({}), 200).await["snapshot"], finished["snapshot"]);
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(s.herdr.calls(), calls);
    assert_eq!(["run.json", "history.jsonl", "messages.jsonl"].map(|name| fs::read(root.join(name)).unwrap()), bytes);
}

// P41.01: retry confirmation does not erase uncertain effects. Reconciliation
// can retain an admitted Chat, but cannot adopt an unadmitted native session.
#[tokio::test]
async fn session_identity_fork_groups_uncertain_dispatch_cannot_retry_until_original_chat_is_reconciled() {
    for admitted in [false, true] {
        let s = Scenario::new().await;
        let started = s.start("retry-manager").await;
        let native_id = "reconciled-original";
        let cwd = s.data.path().join("node-zone");
        let native = json!({"source":"herdr:omp","agent":"omp","kind":"id","value":native_id});
        let mut observed_native = native.clone();
        if !admitted { observed_native["source"] = json!("untrusted"); }
        s.herdr.set_behavior(json!({"native_session":observed_native,"native_cwd":cwd,"manual_launch_events":admitted}));
        let run_id = started["id"].as_str().unwrap();
        let (failed, confirmed) = if admitted {
            let addr = s.server.addr();
            let external_starts = || common::read_json_lines(&s.herdr.path().join("started.jsonl")).len();
            let before = external_starts();
            let pending = agent_open(addr, &s.chat("retry-manager"), "/api/workflow/manager/dispatch", json!({"nodes":["A"]})).await;
            assert!(common::wait_until(Duration::from_secs(3), || external_starts() > before).await);
            let cwd = cwd.to_str().unwrap();
            let event = |kind| common::report_launch(&s.server, &s.herdr, "omp", cwd, native_id, None, kind);
            assert_eq!(event("launch_identity").await.status, 200);
            let reports = common::read_json_lines(&s.herdr.path().join("tab-launches.jsonl"));
            let launch = reports.last().unwrap();
            let chat = common::register_launch(addr, native_id, &json!({
                "launchId":launch["launch"],"targetId":launch["target"],"agentType":"omp","cwd":cwd,"pid":43127
            })).await;
            // Keep the real admission and its target, but end managed startup
            // without returning ready or submitting initial input.
            let detail = format!("/api/workflow/runs/{run_id}");
            tokio::time::timeout(Duration::from_secs(3), async {
                loop {
                    let response = get_over_tcp(addr, &detail).await;
                    assert_eq!(response.status, 200, "{}", response.body);
                    let readback: Value = serde_json::from_str(&response.body).unwrap();
                    if readback["run"]["nodes"]["A"]["execution"]["chat"]["chatId"] == chat.chat_id { break; }
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            }).await.expect("the verified Chat is associated before readiness");
            assert_eq!(event("launch_ended").await.status, 200);
            let response = pending.response().await;
            assert_eq!(response.status, 200, "{}", response.body);
            (serde_json::from_str::<Value>(&response.body).unwrap(), Some(chat))
        } else {
            (s.dispatch("retry-manager", &["A"]).await, None)
        };
        let root = s.config.scheduler.run_directory.join(run_id);
        let result = &failed["results"][0];
        let original = &failed["snapshot"]["nodes"]["A"]["execution"];
        assert_eq!(result["failure"]["stage"], if admitted { "ready" } else { "identity" });
        assert_eq!(result["effects"]["inputAttempted"], false);
        let calls = s.herdr.calls();
        assert_eq!(action(&s, "retry", retry_body(), 409).await["code"], "dispatch-reconciliation-required");
        let uncertain = action(&s, "reconcile_dispatch", json!({"nodeId":"A","finding":"uncertain","reason":"No verified disposition yet"}), 200).await;
        assert_eq!(uncertain["snapshot"], failed["snapshot"]);
        let bytes = fs::read(root.join("history.jsonl")).unwrap();
        assert_eq!(action(&s, "retry", retry_body(), 409).await["code"], "dispatch-reconciliation-required");
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(s.herdr.calls(), calls);
        let claim = json!({"nodeId":"A","finding":"created","reason":"User located the original native target"});
        if !admitted {
            let alias = result["effects"]["agentName"].as_str().unwrap();
            s.herdr.set_behavior(json!({"native_targets":{(alias):{"native_session":native,"native_cwd":cwd}}}));
            let observed = std::process::Command::new(s.herdr.executable()).args(["agent", "get", alias]).output().unwrap();
            assert!(observed.status.success(), "{}", String::from_utf8_lossy(&observed.stderr));
            let observed: Value = serde_json::from_slice(&observed.stdout).unwrap();
            assert_eq!(observed["result"]["agent"]["agent_session"], native);
            let calls = s.herdr.calls();
            let manual = ChatCredentials::register(s.server.addr(), native_id, json!({"cwd":cwd,"business":true,"agentType":"omp"})).await;
            let denied = agent_post(s.server.addr(), &manual, "/api/workflow/node/context", json!({})).await;
            assert_eq!(denied.status, 403, "{}", denied.body);
            assert!(result["effects"]["chatId"].is_null());
            assert_eq!(action(&s, "reconcile_dispatch", claim, 409).await["code"], "dispatch-chat-unverified");
            assert_eq!(action(&s, "retry", retry_body(), 409).await["code"], "dispatch-reconciliation-required");
            assert_eq!(fs::read(root.join("history.jsonl")).unwrap(), bytes);
            assert_eq!(s.herdr.calls(), calls);
            continue;
        }
        assert_eq!(fs::read(root.join("history.jsonl")).unwrap(), bytes);
        let registration = confirmed.unwrap();
        assert_eq!(result["effects"]["chatId"], registration.chat_id);
        s.herdr.set_behavior(json!({"native_session":native,"native_cwd":cwd}));
        let reconciled = action(&s, "reconcile_dispatch", claim, 200).await;
        let retained = &reconciled["snapshot"]["nodes"]["A"]["execution"];
        assert_eq!(retained["id"], original["id"]);
        assert_eq!(retained["chat"]["chatId"], registration.chat_id);
        action(&s, "fail", json!({"nodeId":"A","reason":"Original Chat confirmed unusable"}), 200).await;
        s.herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":"after-reconciliation-new"},"native_cwd":cwd}));
        let retry = action(&s, "retry", retry_body(), 200).await;
        assert_eq!(retry["result"]["status"], "running");
        assert_ne!(retry["snapshot"]["nodes"]["A"]["execution"]["id"], original["id"]);
        assert_eq!(retry["snapshot"]["nodes"]["A"]["previousExecutions"][0]["execution"], *retained);
        assert!(common::read_json_lines(&root.join("history.jsonl")).iter().any(|event| event["action"] == "reconcile_dispatch" && event["failure"]["stage"] == "ready"));
    }
}

// P14.02/P41.01: unavailable actual Workspace or definition zone cannot
// fall back. Even resolution failure has its own attempt identity and cause.
#[tokio::test]
async fn unavailable_retry_targets_fail_without_fallback_or_reusing_old_execution() {
    for target in ["workspace", "zone"] {
        let s = Scenario::new().await;
        let (started, old) = failed_execution(&s).await;
        let root = s.config.scheduler.run_directory.join(started["id"].as_str().unwrap());
        let before_tabs = s.herdr.tabs();
        if target == "workspace" {
            s.herdr.set_workspaces(json!([{"workspace_id":"w-default","label":"bot-playground","focused":true}]));
        } else { fs::remove_dir(s.data.path().join("node-zone")).unwrap(); }
        let retry = action(&s, "retry", retry_body(), 200).await;
        assert_eq!(retry["result"]["status"], "failed");
        assert_eq!(retry["result"]["failure"]["stage"], if target == "workspace" { "workspace" } else { "resolve" });
        let node = &retry["snapshot"]["nodes"]["A"];
        assert!(node["execution"]["id"].is_string());
        assert_ne!(node["execution"]["id"], old["id"]);
        assert!(node["execution"]["chat"].is_null());
        assert_eq!(node["previousExecutions"][0]["execution"], old);
        assert_eq!(node["previousExecutions"][0]["failure"]["stage"], "execution");
        assert_eq!(common::read_json_lines(&root.join("history.jsonl"))[3]["execution"], node["execution"]);
        assert_eq!(s.herdr.tabs(), before_tabs);
        assert_eq!(s.herdr.calls().iter().filter(|c| c["kind"] == "agent_start").count(), 2);
        let calls = s.herdr.calls();
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(s.herdr.calls(), calls);
    }
}

// Readiness and submission may both verify the same new owner. Only
// identity reads can repeat; creation and submission effects must not.
fn assert_retry_launch_calls(calls: &[Value], submitted: bool) {
    let [workspace, tab, start, rest @ ..] = calls else { panic!("missing retry launch: {calls:?}") };
    assert_eq!([workspace, tab, start].map(|call| call["kind"].as_str()), [Some("workspace_list"), Some("tab_create"), Some("agent_start")]);
    let identity = if submitted {
        let (prompt, identity) = rest.split_last().expect("missing retry prompt");
        assert_eq!(prompt["kind"], "agent_prompt");
        assert_eq!(prompt["target"], start["name"]);
        identity
    } else { rest };
    assert!(!identity.is_empty(), "retry must verify the new native owner");
    assert!(identity.iter().all(|call| call["kind"] == "agent_get" && call["target"] == start["name"]), "unexpected retry calls: {calls:?}");
}

fn retry_body() -> Value {
    json!({"nodeId":"A","confirmed":true,"reason":"User checked old Chat and partial output; start independent work"})
}

// P13.03/P14.02/P15.03/P41.01/P68.07: literal trigger and retained artifact
// distinguish a fresh complete launch from input-only replay or old-Chat reuse.
// At the external prompt gate, the new association must already be durable.
#[tokio::test]
async fn retry_saves_new_identity_before_full_trigger_and_retains_original_facts() {
    let s = Scenario::new().await;
    let (started, old) = failed_execution(&s).await;
    let root = s.config.scheduler.run_directory.join(started["id"].as_str().unwrap());
    let artifact = s.data.path().join("node-zone/partial-result.txt");
    fs::write(&artifact, "OLD SIDE EFFECT: retain exactly\n").unwrap();
    let before_calls = s.herdr.calls().len();
    let release = s.data.path().join("retry-prompt-release");
    s.herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":"retry-new"},"native_cwd":s.data.path().join("node-zone"),"prompt_gate":{"wait_for_file":release,"timeout_ms":10000}}));
    let addr = s.server.addr();
    let manager = s.chat("retry-manager");
    let request = tokio::spawn(async move { agent_post(addr, &manager, "/api/workflow/manager/retry", retry_body()).await });
    common::wait_until(Duration::from_secs(5), || s.herdr.calls().iter().filter(|c| c["kind"] == "agent_prompt").count() == 3).await;
    let saved: Value = serde_json::from_slice(&fs::read(root.join("run.json")).unwrap()).unwrap();
    let new = &saved["nodes"]["A"]["execution"];
    assert_eq!(new["chat"]["chatId"], s.chat("retry-new").chat_id);
    assert_ne!(new["id"], old["id"]);
    assert_eq!(saved["nodes"]["A"]["previousExecutions"][0]["execution"], old);
    assert_eq!(saved["nodes"]["A"]["previousExecutions"][0]["failure"]["message"], "Original execution left partial output");
    let calls = s.herdr.calls();
    assert_retry_launch_calls(&calls[before_calls..], true);
    let prompt = calls.iter().filter(|c| c["kind"] == "agent_prompt").nth(2).unwrap();
    let text = common::prompt_body(prompt);
    assert!(text.starts_with("/skill:teach NODE-FIXED\n\n你负责本次派发的工作"));
    assert!(text.contains(&format!("\n\nNode ID: A\nNode: Worker A\n运行说明: {}\n当前状态: {}\n执行历史: {}\n报告记录: {}\n", s.config.scheduler.run_instructions.display(), root.join("run.json").display(), root.join("history.jsonl").display(), root.join("messages.jsonl").display())));
    assert!(text.contains("[Run background / runInput]\nMANAGER-USER-SECRET\n[/Run background / runInput]"));
    assert!(text.ends_with("[Business input]\nNODE-INPUT\n第二行"));
    assert_eq!(new["autoApproved"], true);
    assert_eq!(new["approved"], false);
    assert_eq!(new["approvalSource"], Value::Null);
    let launch = calls.iter().filter(|c| c["kind"] == "agent_start").nth(2).unwrap();
    assert_eq!(&launch["args"].as_array().unwrap()[..4], &[json!("--model"), json!("openai-codex/gpt-6.1-sol"), json!("--thinking"), json!("high")]);
    let native = common::read_json_lines(&s.herdr.path().join("started.jsonl")).pop().unwrap();
    assert_eq!(native["actual_cwd"], s.data.path().join("node-zone").to_string_lossy().as_ref());
    assert_eq!(native["workspace_id"], "w-manager");
    fs::write(release, b"release").unwrap();
    let response = request.await.unwrap();
    assert_eq!(response.status, 200, "{}", response.body);
    let retried: Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(retried["result"]["status"], "running");
    assert_eq!(retried["snapshot"]["nodes"]["A"]["status"], "running");
    assert!(retried["snapshot"]["nodes"]["A"]["failure"].is_null());
    let events = common::read_json_lines(&root.join("history.jsonl"));
    assert_eq!(events.len(), 4);
    assert_eq!(events[3]["action"], "retry");
    assert_eq!(events[3]["reason"], "User checked old Chat and partial output; start independent work");
    assert_eq!(events[3]["previousExecution"], old);
    assert_eq!(events[3]["previousFailure"]["message"], "Original execution left partial output");
    assert_eq!(s.herdr.tabs().len(), 3);
    assert_eq!(fs::read_to_string(artifact).unwrap(), "OLD SIDE EFFECT: retain exactly\n");
    let calls = s.herdr.calls();
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(s.herdr.calls(), calls);
}
