use super::*;

pub(super) fn content(result: &str) -> Value {
    json!({"background":"User requested a private brief summary; publishing was forbidden.","execution":"Brief analyst, supplied brief 731, work-zone","result":result,"summary":"The brief was analyzed; publication remains blocked pending user decision.","deliverables":["C:/isolated-delivery/summary.txt"],"pendingDecisions":["Does the summary meet the request?"],"outputs":[]})
}
pub(super) async fn delegated(f: &Fixture) -> Value {
    let preview = f.preview().await;
    launch(f, preview).await
}

pub(super) async fn launch(f: &Fixture, preview: Value) -> Value {
    let accepted = body(f.agent("chief-a", "/api/chief/delegations", json!({"previewId":preview["previewId"]})).await, 202);
    let id = accepted["id"].as_str().unwrap();
    if f.is_app() {
        let tab = f.app_tab(id).await;
        f.app_event(&tab, "worker-a", "launch_identity").await;
        f.app_event(&tab, "worker-a", "launch_ready").await;
    }
    let finished = terminal(&f.server, id).await;
    assert_eq!(finished["stage"], "succeeded", "{finished}");
    accepted
}
pub(super) fn prompts(f: &Fixture) -> usize {
    f.herdr.calls().iter().filter(|call| call["kind"] == "agent_prompt").count()
}
pub(super) fn notification_behavior(f: &Fixture, mut behavior: Value) {
    let mut chief = common::read_json_lines(&f.herdr.path().join("started.jsonl"))[0].clone();
    chief["agent"] = json!("pi");
    chief["agent_session"] = json!({"source":"herdr:pi","agent":"pi","kind":"path","value":f.root.path().join("chief-a.jsonl")});
    behavior["agents"] = json!([chief]);
    f.herdr.set_behavior(behavior);
}

// P23/P25/P26/P29 (S1/S4): a Task gets two required IDs. A report that
// bypasses validation, or derives addresses from prose, must disagree with the
// declared IDs, the independently written files, or the unchanged journal.
#[tokio::test]
async fn task_reports_validate_declared_files_separately_from_prose() {
    let f = Fixture::new().await;
    let mut request = f.request();
    request["outputRule"] = json!([{"id":"x-731"},{"id":"final-notes"}]);
    let preview = body(f.agent("chief-a", "/api/chief/delegations/preview", request).await, 200);
    let delegation = launch(&f, preview).await;
    let first = f.root.path().join("work/alpha.bin");
    let second = f.root.path().join("materials/beta.txt");
    let first_bytes = b"real result: 731\r\n";
    let second_bytes = b"independent result: 904\n";
    fs::write(&first, first_bytes).unwrap();
    fs::write(&second, second_bytes).unwrap();
    let alpha = json!({"id":"x-731","path":first});
    let beta = json!({"id":"final-notes","path":second});
    let journal = f.config.sessions.history_file.with_extension("chief-reports.jsonl");
    notification_behavior(&f, json!({}));
    let before = f.herdr.calls();
    let addr = f.server.addr();
    for (result, outputs, code) in [
        ("success", json!([alpha]), "output-missing"),
        ("success", json!([alpha,alpha]), "invalid-output-id"),
        ("success", json!([alpha,{"id":"unknown","path":second}]), "undeclared-output"),
        ("success", json!([alpha,{"id":"final-notes","path":"beta.txt"}]), "invalid-output-path"),
        ("success", json!([alpha,{"id":"final-notes","path":f.root.path().join("materials")}]), "output-unreadable"),
        ("success", json!([alpha,{"id":"final-notes","path":f.root.path().join("work/missing.txt")}]), "output-unreadable"),
        ("failure", json!([alpha,{"id":"final-notes","path":f.root.path().join("work/missing.txt")}]), "output-unreadable"),
    ] {
        let mut report = content(result);
        report["outputs"] = outputs;
        let result = body(f.agent("worker-a", "/api/chief/reports", json!({"body":report})).await, 400);
        assert_eq!(result["code"], code, "{result}");
        assert_eq!(f.herdr.calls(), before, "validation must precede external lookup and notification");
        assert!(!journal.exists());
        assert_eq!(body(get_over_tcp(addr, "/api/chief/reports").await, 200)["reports"], json!([]));
    }
    let mut reports = Vec::new();
    for (result, outputs) in [("success", json!([alpha,beta])), ("failure", json!([alpha])), ("blocked", json!([]))] {
        let mut expected = content(result);
        expected["deliverables"] = json!(["Prose only: nonexistent.txt with no file binding"]);
        expected["outputs"] = outputs;
        let mut sent = expected.clone();
        if result == "blocked" { sent.as_object_mut().unwrap().remove("outputs"); }
        let saved = body(f.agent("worker-a", "/api/chief/reports", json!({"body":sent})).await, 200);
        assert_eq!(saved["saved"], true);
        assert_eq!(saved["report"]["delegationId"], delegation["id"]);
        assert_eq!(saved["report"]["body"], expected);
        reports.push(saved["report"].clone());
    }
    assert_eq!(common::read_json_lines(&journal), reports);
    let filter = format!("/api/chief/reports?chatId={}", f.chat("worker-a").chat_id);
    drop(f.server);
    let restarted = TestServer::start(&f.config).await;
    let saved = body(get_over_tcp(restarted.addr(), &filter).await, 200);
    assert_eq!(saved["reports"], json!(reports));
    for (output, bytes) in saved["reports"][0]["body"]["outputs"].as_array().unwrap().iter().zip([first_bytes.as_slice(), second_bytes.as_slice()]) {
        assert_eq!(fs::read(output["path"].as_str().unwrap()).unwrap(), bytes);
    }
}

// Approved S2 seam: HTTP submit/list/get, real isolated storage and actual
// backend restart. P21 independently requires saving even without a chief.
// A notification prerequisite or in-memory-only save would fail this readback.
#[tokio::test]
async fn p21_no_chief_report_is_saved_and_survives_actual_backend_restart() {
    let mut f = Fixture::new().await;
    let delegation = delegated(&f).await;
    let worker = f.chat("worker-a");
    let before = prompts(&f);
    drop(f.server);
    f.server = TestServer::start(&f.config).await;
    assert_eq!(body(get_over_tcp(f.server.addr(), "/api/chief").await, 200), json!({"current":null}));
    f.restore("worker-a", &worker).await;
    assert_eq!(body(get_over_tcp(f.server.addr(), "/api/chief").await, 200), json!({"current":null}));
    let saved = body(f.agent("worker-a", "/api/chief/reports", json!({"body":content("blocked")})).await, 200);
    assert_eq!(saved["saved"], true);
    assert_eq!(saved["notification"]["status"], "not-attempted");
    let report = saved["report"].clone();
    assert_eq!(report["delegationId"], delegation["id"]);
    assert_eq!(report["from"], f.chat("worker-a").chat_id);
    assert_eq!(report["body"], content("blocked"));
    assert!(!report["id"].as_str().unwrap().is_empty());
    assert_eq!(prompts(&f), before);
    let list = body(get_over_tcp(f.server.addr(), &format!("/api/chief/reports?chatId={}", f.chat("worker-a").chat_id)).await, 200);
    assert_eq!(list["reports"], json!([report]));
    drop(f.server);
    let recovered = TestServer::start(&f.config).await;
    let read = body(get_over_tcp(recovered.addr(), &format!("/api/chief/reports/{}", report["id"].as_str().unwrap())).await, 200);
    assert_eq!(read, report);
    println!("P21 absent-chief durable report={read}");
}

// P21: the external prompt is held AFTER the real adapter enters it. At that
// point HTTP reads must already expose the immutable fact. A notify-before-save
// implementation, rollback on failure or restart replay fails this scenario.
#[tokio::test]
async fn p21_report_is_public_before_notification_and_failure_survives_restart_without_replay() {
    let f = Fixture::new().await;
    let mut request = f.request();
    request["outputRule"] = json!([{"id":"partial"}]);
    let preview = body(f.agent("chief-a", "/api/chief/delegations/preview", request).await, 200);
    launch(&f, preview).await;
    let file = f.root.path().join("work/partial.txt");
    let bytes = b"Work survived the notification failure\r\n";
    fs::write(&file, bytes).unwrap();
    let mut expected = content("failure");
    expected["outputs"] = json!([{"id":"partial","path":file}]);
    let before = prompts(&f);
    let tabs_before = f.herdr.tabs();
    let journal = f.config.sessions.history_file.with_extension("chief-reports.jsonl");
    let release = f.root.path().join("release-chief-notification");
    struct Release(std::path::PathBuf);
    impl Drop for Release {
        fn drop(&mut self) {
            if let Err(error) = fs::write(&self.0, "release owned notification") {
                eprintln!("owned notification gate cleanup failed: {error}");
                if !std::thread::panicking() { panic!("notification gate cleanup: {error}"); }
            }
        }
    }
    let gate = Release(release.clone());
    notification_behavior(&f, json!({"fail_prompt":true,"prompt_gate":{"wait_for_file":release,"timeout_ms":10000}}));
    let addr = f.server.addr();
    let worker = f.chat("worker-a");
    let filter = format!("/api/chief/reports?chatId={}", worker.chat_id);
    let submission = json!({"body":expected});
    let sending = tokio::spawn(async move { agent_post(addr, &worker, "/api/chief/reports", submission).await });
    let observed = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if prompts(&f) == before + 1 { break; }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        body(get_over_tcp(addr, &filter).await, 200)
    }).await;
    drop(gate);
    let result = body(sending.await.unwrap(), 200);
    let report = result["report"].clone();
    assert_eq!(observed.expect("notification must reach external gate")["reports"], json!([report]));
    assert_eq!(result["saved"], true);
    assert_eq!(result["notification"]["status"], "failed");
    assert_eq!(report["body"], expected);
    let call = f.herdr.calls().into_iter().filter(|call| call["kind"] == "agent_prompt").last().unwrap();
    let started = common::read_json_lines(&f.herdr.path().join("started.jsonl"));
    assert_eq!(call["target"], started[0]["name"], "route by the exact observed chief target, never sender or display name");
    assert!(call["text"].as_str().unwrap().contains(report["id"].as_str().unwrap()));
    assert_eq!(common::read_json_lines(&journal), [report.clone()]);
    let chief = f.chat("chief-a");
    f.identity("chief-a");
    drop(f.server);
    let recovered = TestServer::start(&f.config).await;
    assert_eq!(body(get_over_tcp(recovered.addr(), &format!("/api/chief/reports/{}", report["id"].as_str().unwrap())).await, 200), report);
    // Observe another maintenance/expiry budget after the actual restart and Resume.
    let resumed = post(&recovered, "/api/chats/resume", chief.selection("chief-a", "pi")).await;
    assert_eq!(resumed["outcome"], "restored");
    let calls_after_resume = f.herdr.calls();
    let tabs_after_resume = f.herdr.tabs();
    assert_eq!(calls_after_resume.iter().filter(|call| call["kind"] == "agent_prompt").count(), before + 1);
    assert_eq!(tabs_after_resume.len(), tabs_before.len() + 1);
    let started = tokio::time::Instant::now();
    tokio::time::sleep(Duration::from_secs(46)).await;
    assert_eq!(f.herdr.calls(), calls_after_resume);
    assert_eq!(f.herdr.tabs(), tabs_after_resume);
    assert_eq!(common::read_json_lines(&journal), [report.clone()]);
    assert_eq!(body(get_over_tcp(recovered.addr(), "/api/chief/reports").await, 200)["reports"], json!([report]));
    assert_eq!(fs::read(report["body"]["outputs"][0]["path"].as_str().unwrap()).unwrap(), bytes);
    println!("P27 failed-notification restart observationMs={} report={report}", started.elapsed().as_millis());
}

// P17 independent oracle: actual delegation identity, not shared Task, name,
// tool availability or claimed ownership, grants chief-report eligibility.
// Real root manager / node / same-Task Chat are created through public APIs.
#[tokio::test]
async fn p17_only_actual_independent_chat_or_direct_manager_can_submit_chief_reports() {
    let (f, _, request) = map::map_fixture().await;
    // P25: Map has a mandatory public file, but chief has not requested files.
    let map_path = f.root.path().join("maps/flow.json");
    let mut definition: Value = serde_json::from_slice(&fs::read(&map_path).unwrap()).unwrap();
    definition["map_output_rule"] = json!({"files":[{"id":"map-only"}]});
    fs::write(map_path, definition.to_string()).unwrap();
    let preview = body(f.agent("chief-a", "/api/chief/delegations/preview", request).await, 200);
    let started = body(f.agent("chief-a", "/api/chief/delegations", json!({"previewId":preview["previewId"]})).await, 201);
    body(f.agent("flow-manager", "/api/workflow/manager/prepare_inputs", json!({"fileInputs":started["run"]["mapInput"]["files"],"confirmed":true,"reason":"Independent supplied brief approval"})).await, 200);
    f.identity("internal-reviewer");
    fs::write(f.root.path().join("internal-reviewer.jsonl"), json!({"type":"session","version":3,"id":"internal-reviewer","timestamp":"2026-11-12T00:00:00.000Z","cwd":f.root.path().join("materials")}).to_string()+"\n").unwrap();
    let mut behavior: Value = serde_json::from_slice(&fs::read(f.herdr.path().join("behavior.json")).unwrap()).unwrap();
    behavior["native_cwd"] = json!(f.root.path().join("materials"));
    f.herdr.set_behavior(behavior);
    let dispatched = body(f.agent("flow-manager", "/api/workflow/manager/dispatch", json!({"nodes":["review"]})).await, 200);
    assert_eq!(dispatched["snapshot"]["nodes"]["review"]["execution"]["chat"]["chatId"], f.chat("internal-reviewer").chat_id);
    f.identity("same-task-other-chat");
    f.herdr.set_workspaces(json!([{"workspace_id":"ordinary-workspace","label":f.config.herdr.workspace_name}]));
    let ordinary = post(&f.server, "/api/chats/preview", json!({"zone":"work-zone","taskId":f.worker["id"]})).await;
    let ordinary = body(post_json_over_tcp(f.server.addr(), "/api/chats", &json!({"zone":"work-zone","taskId":f.worker["id"],"chatNo":ordinary["chatNo"],"input":"Unrelated ordinary work"}).to_string()).await, 202);
    let ordinary = terminal(&f.server, ordinary["id"].as_str().unwrap()).await;
    assert_eq!(ordinary["stage"], "succeeded", "{ordinary}");
    let before = prompts(&f);
    let unrelated = f.admit("unknown-chat").await;
    let ordinary = agent_post(f.server.addr(), &f.chat("same-task-other-chat"), "/api/chief/reports", json!({"body":content("success")})).await;
    assert_eq!(body(ordinary, 401)["code"], "invalid-chat-credentials");
    for sender in [unrelated, f.chat("internal-reviewer"), f.chat("chief-a")] {
        let denied = body(agent_post(f.server.addr(), &sender, "/api/chief/reports", json!({"body":content("success")})).await, 403);
        assert_eq!(denied["code"], "chief-report-unassociated", "{denied}");
    }
    for key in ["delegationId", "runId", "botId", "taskId", "from", "to", "recipient", "id"] {
        let mut forged = json!({"body":content("success")});
        forged[key] = preview["previewId"].clone();
        body(f.agent("flow-manager", "/api/chief/reports", forged).await, 400);
    }
    assert_eq!(body(get_over_tcp(f.server.addr(), "/api/chief/reports").await, 200)["reports"], json!([]));
    let mut wrong_class = content("progress");
    body(f.agent("flow-manager", "/api/chief/reports", json!({"body":wrong_class})).await, 400);
    wrong_class = content("success");
    wrong_class["canComplete"] = json!(false);
    body(f.agent("flow-manager", "/api/chief/reports", json!({"body":wrong_class})).await, 400);
    assert_eq!(prompts(&f), before, "unauthorized or invalid reports must neither save nor notify");
    notification_behavior(&f, json!({}));
    let saved = body(f.agent("flow-manager", "/api/chief/reports", json!({"body":content("success")})).await, 200);
    assert_eq!(saved["saved"], true);
    assert_eq!(saved["notification"]["status"], "submitted");
    assert_eq!(saved["report"]["delegationId"], preview["previewId"]);
    assert_eq!(saved["report"]["from"], f.chat("flow-manager").chat_id);
    assert_eq!(saved["report"]["body"], content("success"));
    assert_eq!(prompts(&f), before + 1);
    let run = body(get_over_tcp(f.server.addr(), &format!("/api/workflow/runs/{}", started["id"].as_str().unwrap())).await, 200);
    assert_eq!(run["run"]["status"], "running");
    assert!(run["run"]["finished"].is_null());
    assert_eq!(run["run"]["mapOutput"]["files"], json!([]));
    let submitted = common::read_json_lines(&f.herdr.path().join("submitted.jsonl"));
    let text = submitted.last().unwrap()["text"].as_str().unwrap();
    let delivered: Value = serde_json::from_str(text.split_once("\n\n").unwrap().1).unwrap();
    assert_eq!(delivered, saved["report"], "current chief receives complete original content and stable identity");
    assert_eq!(body(get_over_tcp(f.server.addr(), &format!("/api/chief/reports/{}", saved["report"]["id"].as_str().unwrap())).await, 200), saved["report"]);
    println!("P17 real direct-manager success, unrelated/same-Task/node/forged identities denied; report={}", saved["report"]);
}

// P21: real Windows filesystem permissions, not a mocked store. A path that
// notifies first, ignores save failure or claims success must fail this test.
#[tokio::test]
async fn p21_real_save_failure_neither_notifies_nor_claims_success() {
    let f = Fixture::new().await;
    delegated(&f).await;
    notification_behavior(&f, json!({}));
    let path = f.config.sessions.history_file.with_extension("chief-reports.jsonl");
    fs::write(&path, "").unwrap();
    struct Restore(std::path::PathBuf, fs::Permissions);
    impl Drop for Restore {
        fn drop(&mut self) {
            if let Err(error) = fs::set_permissions(&self.0, self.1.clone()) {
                eprintln!("owned journal permission cleanup failed: {error}");
                if !std::thread::panicking() { panic!("journal permission cleanup: {error}"); }
            }
        }
    }
    let original = fs::metadata(&path).unwrap().permissions();
    let restore = Restore(path.clone(), original.clone());
    let mut readonly = original;
    readonly.set_readonly(true);
    fs::set_permissions(&path, readonly).unwrap();
    let before = f.herdr.calls();
    let failed = body(f.agent("worker-a", "/api/chief/reports", json!({"body":content("failure")})).await, 500);
    drop(restore);
    assert_eq!(failed["code"], "report-save-failed");
    assert_eq!(failed["saved"], false);
    assert_eq!(failed["notification"]["status"], "not-attempted");
    assert!(!failed["message"].as_str().unwrap().is_empty());
    assert_eq!(f.herdr.calls(), before, "no inventory query or notification may precede saving");
    assert_eq!(body(get_over_tcp(f.server.addr(), "/api/chief/reports").await, 200)["reports"], json!([]));
    let original = fs::read(&path).unwrap();
    assert!(original.is_empty());
    let tabs = f.herdr.tabs();
    let started = tokio::time::Instant::now();
    tokio::time::sleep(Duration::from_secs(46)).await;
    assert_eq!(f.herdr.calls(), before);
    assert_eq!(f.herdr.tabs(), tabs);
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(body(get_over_tcp(f.server.addr(), "/api/chief/reports").await, 200)["reports"], json!([]));
    println!("P27 read-only journal observationMs={} error={failed}", started.elapsed().as_millis());
}

// Development regression for this ticket's current-recipient policy and shared
// result categories, not ticket 16's S3/P22 response-loss acceptance. The actual
// CLI records accepted input then returns an unusable acknowledgement. Routing
// to the original delegator or interpreting that as a failed save must fail.
#[tokio::test]
async fn report_targets_current_chief_and_preserves_saved_fact_when_acknowledgement_is_uncertain() {
    for agent in ["omp", "pi"] {
        let f = Fixture::with_host(false, agent).await;
        delegated(&f).await;
        let replacement = replace_chief(&f).await;
        let starts = common::read_json_lines(&f.herdr.path().join("started.jsonl"));
        let mut original = starts[0].clone();
        let mut current = starts.last().unwrap().clone();
        for (row, id) in [(&mut original, "chief-a"), (&mut current, "chief-b")] {
            row["agent_session"] = json!({"source":format!("herdr:{agent}"),"agent":agent,"kind":"path","value":f.root.path().join(format!("{id}.jsonl"))});
        }
        let target = current["pane_id"].clone();
        assert_eq!(target, replacement["paneId"]);
        assert_ne!(target, original["pane_id"]);
        f.herdr.set_behavior(json!({"agents":[original,current],"invalid_prompt_response":true}));
        let before = prompts(&f);
        let result = body(f.agent("worker-a", "/api/chief/reports", json!({"body":content("success")})).await, 200);
        assert_eq!(result["saved"], true);
        assert_eq!(result["notification"]["status"], "uncertain");
        let accepted = common::read_json_lines(&f.herdr.path().join("submitted.jsonl"));
        let selected = starts.iter().find(|start| start["pane_id"] == target).unwrap();
        assert_eq!(accepted.last().unwrap()["target"], selected["name"]);
        assert_eq!(prompts(&f), before + 1);
        assert_eq!(body(get_over_tcp(f.server.addr(), &format!("/api/chief/reports/{}", result["report"]["id"].as_str().unwrap())).await, 200), result["report"]);
        println!("current-chief TUI/{agent} uncertain input outcome={result}");
    }
}

// S1/P38: public chief and report HTTP plus the selected App/core boundary.
// The original and current chief share a title and the original terminal stays
// live; routing by original delegator, title, or TUI inventory cannot pass.
#[tokio::test]
async fn app_report_reaches_the_current_chief_not_the_same_title_delegator() {
    for agent in ["omp", "pi"] {
        let f = Fixture::with_host(true, agent).await;
        let delegation = delegated(&f).await;
        let current = replace_chief(&f).await;
        let tabs = common::read_json_lines(&f.herdr.path().join("app-tabs.jsonl"));
        assert_eq!(tabs.len(), 3);
        assert_eq!(tabs[0]["options"]["name"], tabs[2]["options"]["name"]);
        assert_eq!(current["paneId"], tabs[2]["pane"]);
        assert_ne!(tabs[0]["terminal"], tabs[2]["terminal"]);
        let before = f.herdr.calls().len();
        let expected = content("success");
        let result = body(f.agent("worker-a", "/api/chief/reports", json!({"body":expected})).await, 200);
        assert_eq!(result["saved"], true, "{agent}: {result}");
        assert_eq!(result["notification"]["status"], "submitted", "{agent}: {result}");
        let report = &result["report"];
        assert_eq!(report["from"], f.chat("worker-a").chat_id);
        assert_eq!(report["delegationId"], delegation["id"]);
        assert_eq!(report["body"], expected);
        let calls = f.herdr.calls();
        let sends = calls[before..].iter().filter(|call| call["kind"] == "core_send").collect::<Vec<_>>();
        assert_eq!(sends.len(), 1);
        assert_eq!(sends[0]["terminal"], tabs[2]["terminal"]);
        assert!(sends[0]["text"].as_str().unwrap().contains(report["id"].as_str().unwrap()));
        assert_eq!(body(get_over_tcp(f.server.addr(), &format!("/api/chief/reports/{}", report["id"].as_str().unwrap())).await, 200), *report);
    }
}

// S1/P40/P52: core explicitly rejects exactly one report send. Observe the
// immutable fact while the CLI is waiting, then keep observing past both an
// initial-input retry delay and the complete session maintenance budget.
#[tokio::test]
async fn app_failed_notification_keeps_one_report_without_redispatch_or_replay() {
    async fn observe(agent: &str) {
        let f = Fixture::with_host(true, agent).await;
        let delegation = delegated(&f).await;
        replace_chief(&f).await;
        let tabs_file = f.herdr.path().join("app-tabs.jsonl");
        let tabs = common::read_json_lines(&tabs_file);
        let before = f.herdr.calls();
        let release = f.root.path().join("release-core-notification");
        f.herdr.set_behavior(json!({"fail_prompt":true,"prompt_gate":{"wait_for_file":release,"timeout_ms":10000}}));
        let addr = f.server.addr();
        let expected = content("failure");
        let worker = f.chat("worker-a");
        let filter = format!("/api/chief/reports?chatId={}", worker.chat_id);
        let input = json!({"body":expected});
        let request = tokio::spawn(async move { agent_post(addr, &worker, "/api/chief/reports", input).await });
        let before_delivery = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if f.herdr.calls().len() > before.len() {
                    return get_over_tcp(addr, &filter).await;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        }).await;
        let in_flight = !request.is_finished();
        fs::write(release, "release owned core notification").unwrap();
        let response = body(request.await.unwrap(), 200);
        assert!(in_flight, "public readback must finish while notification is blocked");
        assert_eq!(response["saved"], true);
        assert_eq!(response["notification"]["status"], "failed", "{agent}: {response}");
        assert!(response["notification"]["reason"].as_str().unwrap().contains("core_send_rejected"));
        let report = &response["report"];
        assert_eq!(report["body"], expected);
        assert_eq!(report["delegationId"], delegation["id"]);
        assert_eq!(body(before_delivery.expect("core reached the external gate"), 200)["reports"], json!([report]));
        let calls = f.herdr.calls();
        assert_eq!(calls.len(), before.len() + 1);
        let send = &calls[before.len()];
        assert_eq!(send["kind"], "core_send");
        assert_eq!(send["terminal"], tabs[2]["terminal"]);
        let report_id = report["id"].as_str().unwrap();
        assert!(send["text"].as_str().unwrap().contains(report_id));
        let route = format!("/api/chief/reports/{report_id}");
        let read_as_current = body(f.agent("chief-b", &format!("{route}/view"), json!({})).await, 200);
        assert_eq!(read_as_current["report"], *report);
        assert_eq!(read_as_current["received"], false);
        let started = tokio::time::Instant::now();
        let mut samples = 0;
        loop {
            assert_eq!(body(get_over_tcp(addr, &route).await, 200), *report);
            assert_eq!(f.herdr.calls(), calls, "no extra initial input or report notification");
            assert_eq!(common::read_json_lines(&tabs_file), tabs, "no delegated Chat or Run creation replay");
            samples += 1;
            if started.elapsed() >= Duration::from_secs(46) { break; }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        assert_eq!(body(get_over_tcp(addr, "/api/chief/reports").await, 200)["reports"], json!([report]));
        println!("P40/P52 App/{agent} report={report_id} attempts=1 observationMs={} samples={samples}", started.elapsed().as_millis());
    }
    tokio::join!(observe("omp"), observe("pi"));
}

// Public report submission exercises the real target resolver and send adapter.
// The host switch invalidates the still-registered A. After B admits, an
// ambiguous host reply must not confirm B's receipt or replay the submission.
#[tokio::test]
async fn session_identity_fork_groups_report_refuses_stale_session_and_verifies_the_current_receipt() {
    let f = Fixture::with_host(false, "omp").await;
    delegated(&f).await;
    let old = f.chat("chief-a");
    let pane = &common::read_json_lines(&f.herdr.path().join("started.jsonl"))[0];
    let alias = pane["name"].as_str().unwrap();
    let cwd = pane["actual_cwd"].as_str().unwrap();
    let branch = f.root.path().join("chief-fork.jsonl");
    fs::write(&branch, format!("{}\n", json!({"type":"session","id":"chief-fork","cwd":cwd}))).unwrap();
    f.herdr.set_behavior(json!({"prompt_fault":"ambiguous-ack","native_targets":{(alias):{
        "native_session":{"source":"herdr:omp","agent":"omp","kind":"path","value":branch}
    }}}));
    let before = prompts(&f);
    let submit = || f.agent("worker-a", "/api/chief/reports", json!({"body":content("success")}));
    let stale = body(submit().await, 200);
    assert_eq!(stale["saved"], true);
    assert_eq!(stale["notification"]["status"], "not-attempted");
    assert_eq!(prompts(&f), before);

    let addr = f.server.addr();
    assert_eq!(old.event(addr, "unregister", None).await.status, 200);
    let current = common::ChatCredentials::register(addr, "chief-fork", json!({"agentType":"omp","cwd":cwd,"sessionFile":branch,"pid":43127,"business":true,
        "forkSources":[{"kind":"fork","sessionId":"chief-fork","parentSessionId":"chief-a"}]})).await;
    assert_eq!(current.chat_id, old.chat_id);
    assert_eq!(current.event(addr, "heartbeat", None).await.status, 200);
    let submitted = body(submit().await, 200);
    assert_eq!(submitted["saved"], true);
    assert_eq!(submitted["notification"]["status"], "uncertain");
    let calls = f.herdr.calls();
    let call = calls.iter().filter(|call| call["kind"] == "agent_prompt").last().unwrap();
    assert_eq!(call["target"], alias);
    let text = call["text"].as_str().unwrap();
    assert!(text.contains(submitted["report"]["id"].as_str().unwrap()));
    assert!(!text.contains(stale["report"]["id"].as_str().unwrap()));
    assert_eq!(prompts(&f), before + 1);
}

async fn replace_chief(f: &Fixture) -> Value {
    let chief = body(get_over_tcp(f.server.addr(), "/api/chief").await, 200);
    assert_eq!(chief["current"]["chatId"], f.chat("chief-a").chat_id);
    post(&f.server, "/api/chief/release", json!({"claimId":chief["current"]["claimId"]})).await;
    let tasks = body(get_over_tcp(f.server.addr(), "/api/tasks").await, 200);
    let task = tasks["tasks"].as_array().unwrap().iter().find(|task| task["name"] == "entry").unwrap();
    let creation = f.start_chief("chief-b", task).await;
    let chief = body(get_over_tcp(f.server.addr(), "/api/chief").await, 200);
    assert_eq!(chief["current"]["chatId"], f.chat("chief-b").chat_id);
    assert_eq!(chief["current"]["phase"], "registered");
    creation
}
