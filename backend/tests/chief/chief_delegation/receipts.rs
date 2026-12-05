use super::*;
use super::reports::{content, delegated, notification_behavior, prompts};

// Contract's immutable identity oracle is the original literal body. Resend
// accepts only the saved ID; forged/revised content cannot overwrite it. A
// notification failure is not receipt, while reliable receipt suppresses all
// later (including overlapping) sends, even when the sender lost its response.
#[tokio::test]
async fn manual_resend_keeps_original_report_and_stops_notifying_after_receipt() {
    let f = Fixture::new().await;
    let mut request = f.request();
    request["outputRule"] = json!([{"id":"m-904"}]);
    let preview = f.agent_ok("chief-a", "/api/chief/delegations/preview", request).await;
    super::reports::launch(&f, preview).await;
    let artifact = f.root.path().join("work/submitted-analysis.txt");
    let bytes = b"Actual retained analysis, not inferable from m-904\r\n";
    fs::write(&artifact, bytes).unwrap();
    let mut expected = content("blocked");
    expected["outputs"] = json!([{"id":"m-904","path":artifact}]);
    notification_behavior(&f, json!({"fail_prompt":true}));
    let saved = f.agent_ok("worker-a", "/api/chief/reports", json!({"body":expected})).await;
    assert_eq!(saved["report"]["body"], expected);
    assert_eq!(saved["notification"]["status"], "failed");
    let id = saved["report"]["id"].as_str().unwrap();
    let path = format!("/api/chief/reports/{id}/resend");
    let before = prompts(&f);
    let viewed = f.agent_ok("chief-a", &format!("/api/chief/reports/{id}/view"), json!({})).await;
    assert_eq!(viewed["report"], saved["report"]);
    assert_eq!(viewed["process"], false);
    assert_eq!(viewed["received"], false);
    assert_eq!(viewed["receipt"], Value::Null);
    let mut altered = content("success");
    altered["summary"] = json!("Revised outcome must never replace the original");
    let rejected = f.agent("worker-a", &path, json!({"body":altered})).await;
    assert_eq!(rejected.status, 400, "{}", rejected.body);
    assert_eq!(prompts(&f), before);
    assert_eq!(body(get_over_tcp(f.server.addr(), &format!("/api/chief/reports/{id}")).await, 200), saved["report"]);
    let denied = f.agent("chief-a", &path, json!({})).await;
    assert_eq!(denied.status, 403, "{}", denied.body);
    assert_eq!(f.chat("chief-a").event(f.server.addr(), "unregister", None).await.status, 200);
    let absent = f.agent_ok("worker-a", &path, json!({})).await;
    assert_eq!(absent["report"], saved["report"]);
    assert_eq!(absent["received"], false);
    assert_eq!(absent["notification"]["status"], "not-attempted");
    assert_eq!(prompts(&f), before);
    replacement_chief(&f, "chief-b").await;
    // P28: only the replacement is in the host inventory. It can read an
    // unfamiliar saved report and its file before any delivery or receipt.
    let starts = common::read_json_lines(&f.herdr.path().join("started.jsonl"));
    let mut original = starts[0].clone();
    let mut current = starts.last().unwrap().clone();
    for (agent, identity) in [(&mut original, "chief-a"), (&mut current, "chief-b")] {
        agent["agent"] = json!("pi");
        agent["agent_session"] = json!({"source":"herdr:pi","agent":"pi","kind":"path","value":f.root.path().join(format!("{identity}.jsonl"))});
    }
    let target = current["name"].clone();
    assert_ne!(target, original["name"]);
    f.herdr.set_behavior(json!({"agents":[current]}));
    let before_resend = prompts(&f);
    let view = format!("/api/chief/reports/{id}/view");
    let disconnected_chief = f.admit("chief-a").await;
    for chat in [disconnected_chief, f.chat("worker-a")] {
        let denied = body(agent_post(f.server.addr(), &chat, &view, json!({})).await, 409);
        assert_eq!(denied["code"], "chief-not-current");
    }
    let recovered = f.agent_ok("chief-b", &view, json!({})).await;
    assert_eq!(recovered["report"], saved["report"]);
    assert_eq!(recovered["process"], false);
    assert_eq!(recovered["received"], false);
    let path_from_report = recovered["report"]["body"]["outputs"][0]["path"].as_str().unwrap();
    assert_eq!(fs::read(path_from_report).unwrap(), bytes);
    assert_eq!(prompts(&f), before_resend, "explicit read does not notify or resend");
    let resent = f.agent_ok("worker-a", &path, json!({})).await;
    assert_eq!(resent["report"], saved["report"]);
    assert_eq!(resent["notification"]["status"], "submitted");
    assert_eq!(resent["received"], false);
    assert_eq!(prompts(&f), before_resend + 1);
    let calls = f.herdr.calls();
    let sent = calls.iter().filter(|call| call["kind"] == "agent_prompt").last().unwrap();
    assert_eq!(sent["target"], target);
    let accepted = f.agent_ok("chief-b", &format!("/api/chief/reports/{id}/receive"), json!({})).await;
    assert_eq!(accepted["process"], true);
    let (a,b) = tokio::join!(f.agent("worker-a", &path, json!({})), f.agent("worker-a", &path, json!({})));
    for response in [a,b] {
        let result = body(response, 200);
        assert_eq!(result["received"], true);
        assert_eq!(result["receipt"], accepted["receipt"]);
        assert_eq!(result["notification"]["status"], "not-attempted");
        assert_eq!(result["report"], saved["report"]);
    }
    assert_eq!(prompts(&f), before_resend + 1);
    assert_eq!(body(get_over_tcp(f.server.addr(), "/api/chief/reports").await, 200)["reports"], json!([saved["report"]]));
}

// Resume uses actual history/native identity and the production Herdr adapter.
// Original report and delegation IDs are independent literal saved facts. A
// resume that replays startup, invents a new delegation/Run, or loses report
// provenance fails the public counts/readback or external prompt observation.
#[tokio::test]
async fn restored_independent_sender_and_direct_manager_resend_original_without_redelegation() {
    for direct_manager in [false, true] {
        let (mut f, sender) = if direct_manager {
            let (f, _, request) = map::map_fixture().await;
            let preview = f.agent_ok("chief-a", "/api/chief/delegations/preview", request).await;
            body(f.agent("chief-a", "/api/chief/delegations", json!({"previewId":preview["previewId"]})).await, 201);
            (f, "flow-manager")
        } else {
            let f = Fixture::new().await;
            delegated(&f).await;
            // This is an actual distinct native Chat from the same Task, not
            // a fabricated session string claiming the sender's Task name.
            f.identity("same-task-other-chat");
            let preview = post(&f.server, "/api/chats/preview", json!({"zone":"work-zone","taskId":f.worker["id"]})).await;
            let started = body(post_json_over_tcp(f.server.addr(), "/api/chats", &json!({"zone":"work-zone","taskId":f.worker["id"],"chatNo":preview["chatNo"],"input":"Unrelated independent work"}).to_string()).await, 202);
            assert_eq!(terminal(&f.server, started["id"].as_str().unwrap()).await["stage"], "succeeded");
            (f, "worker-a")
        };
        let saved = f.agent_ok(sender, "/api/chief/reports", json!({"body":content("blocked")})).await;
        let path = format!("/api/chief/reports/{}", saved["report"]["id"].as_str().unwrap());
        let chief = f.chat("chief-a");
        let sender_chat = f.chat(sender);
        let independent = (!direct_manager).then(|| f.chat("same-task-other-chat"));
        let filter = format!("/api/chief/delegations?chatId={}", sender_chat.chat_id);
        let delegations = body(get_over_tcp(f.server.addr(), &filter).await, 200);
        let runs_before = body(get_over_tcp(f.server.addr(), "/api/workflow/runs").await, 200);
        let run_ids_before: Vec<_> = runs_before["runs"].as_array().unwrap().iter().map(|run| run["id"].clone()).collect();
        assert_eq!(run_ids_before.len(), usize::from(direct_manager));
        let before_resume = prompts(&f);
        if direct_manager {
            f.herdr.set_workspaces(json!([
                {"workspace_id":"flow-workspace","label":"work"},
                {"workspace_id":"restored-chief-workspace","label":f.config.herdr.workspace_name}
            ]));
        }
        drop(f.server);
        f.server = TestServer::start(&f.config).await;
        f.restore(sender, &sender_chat).await;
        if let Some(independent) = independent {
            f.restore("same-task-other-chat", &independent).await;
            let denied = f.agent("same-task-other-chat", &format!("{path}/resend"), json!({})).await;
            assert_eq!(denied.status, 401, "{}", denied.body);
        }
        assert_eq!(body(get_over_tcp(f.server.addr(), "/api/chief").await, 200), json!({"current":null}));
        assert_eq!(prompts(&f), before_resume, "neither resumed Chat replays its original input");
        assert_eq!(body(get_over_tcp(f.server.addr(), &filter).await, 200), delegations);
        let runs_after = body(get_over_tcp(f.server.addr(), "/api/workflow/runs").await, 200);
        let run_ids_after: Vec<_> = runs_after["runs"].as_array().unwrap().iter().map(|run| run["id"].clone()).collect();
        assert_eq!(run_ids_after, run_ids_before, "Resume cannot create a new Run");
        assert_eq!(body(get_over_tcp(f.server.addr(), &path).await, 200), saved["report"]);
        let no_chief = f.agent_ok(sender, &format!("{path}/resend"), json!({})).await;
        assert_eq!(no_chief["notification"]["status"], "not-attempted");
        assert_eq!(no_chief["report"], saved["report"]);
        f.restore("chief-a", &chief).await;
        let mut chief = common::read_json_lines(&f.herdr.path().join("started.jsonl")).pop().unwrap();
        chief["agent_session"] = json!({"source":"herdr:pi","agent":"pi","kind":"path","value":f.root.path().join("chief-a.jsonl")});
        f.herdr.set_behavior(json!({"agents":[chief]}));
        let resent = f.agent_ok(sender, &format!("{path}/resend"), json!({})).await;
        assert_eq!(resent["notification"]["status"], "submitted");
        assert_eq!(resent["report"], saved["report"]);
        assert_eq!(prompts(&f), before_resume + 1);
        assert_eq!(body(get_over_tcp(f.server.addr(), "/api/chief/reports").await, 200)["reports"], json!([saved["report"]]));
    }
}

// Real read-only receipt journal leaves the immutable report retrievable but
// cannot grant process=true. Existing FileStore sync/write failures must be
// propagated; after repairing this test-owned fault an explicit call may claim.
#[tokio::test]
async fn receipt_storage_failure_never_grants_processing_or_loses_original_report() {
    let f = Fixture::new().await;
    delegated(&f).await;
    let saved = f.agent_ok("worker-a", "/api/chief/reports", json!({"body":content("blocked")})).await;
    let path = format!("/api/chief/reports/{}", saved["report"]["id"].as_str().unwrap());
    let file = f.config.sessions.history_file.with_extension("chief-reports.receipts.jsonl");
    fs::write(&file, "").unwrap();
    struct Restore(std::path::PathBuf, fs::Permissions);
    impl Drop for Restore {
        fn drop(&mut self) {
            if let Err(error) = fs::set_permissions(&self.0, self.1.clone()) {
                eprintln!("owned receipt permission cleanup failed: {error}");
                if !std::thread::panicking() { panic!("receipt permission cleanup: {error}"); }
            }
        }
    }
    let original = fs::metadata(&file).unwrap().permissions();
    let restore = Restore(file.clone(), original.clone());
    let mut readonly = original;
    readonly.set_readonly(true);
    fs::set_permissions(&file, readonly).unwrap();
    let failed = body(f.agent("chief-a", &format!("{path}/receive"), json!({})).await, 500);
    assert_ne!(failed["process"], true);
    assert!(!failed["message"].as_str().unwrap().is_empty());
    assert_eq!(body(get_over_tcp(f.server.addr(), &format!("{path}/receipt")).await, 200), json!({"received":false,"receipt":null}));
    assert_eq!(body(get_over_tcp(f.server.addr(), &path).await, 200), saved["report"]);
    drop(restore);
    let accepted = f.agent_ok("chief-a", &format!("{path}/receive"), json!({})).await;
    assert_eq!(accepted["process"], true);
    assert_eq!(accepted["report"], saved["report"]);
}

// Once notification enters the actual external prompt command its authorized
// effect cannot be retracted by replacing chief. The final result must preserve
// that submitted fact, while the old chief cannot acquire a new receipt grant.
#[tokio::test]
async fn handoff_during_authorized_external_input_preserves_submission_without_stale_receipt_grant() {
    let f = Fixture::new().await;
    delegated(&f).await;
    let saved = f.agent_ok("worker-a", "/api/chief/reports", json!({"body":content("success")})).await;
    let path = format!("/api/chief/reports/{}", saved["report"]["id"].as_str().unwrap());
    let release = f.root.path().join("release-authorized-notification");
    let guard = Release(release.clone());
    notification_behavior(&f, json!({"prompt_gate":{"wait_for_file":release,"timeout_ms":10000}}));
    let before = prompts(&f);
    let addr = f.server.addr();
    let resend_path = format!("{path}/resend");
    let sender = f.chat("worker-a");
        let sending = tokio::spawn(async move { agent_post(addr, &sender, &resend_path, json!({})).await });
    let entered = common::wait_until(Duration::from_secs(5), || prompts(&f) == before + 1).await;
    if entered {
        let chief = body(get_over_tcp(f.server.addr(), "/api/chief").await, 200);
        post(&f.server, "/api/chief/release", json!({"claimId":chief["current"]["claimId"]})).await;
        replacement_chief(&f, "chief-b").await;
    }
    drop(guard);
    let result = body(tokio::time::timeout(Duration::from_secs(15), sending).await.unwrap().unwrap(), 200);
    assert!(entered, "resend must reach the authorized external prompt");
    assert_eq!(result["notification"]["status"], "submitted", "external effect is not rolled back by chief replacement");
    assert_eq!(result["received"], false, "Herdr submission does not manufacture receipt");
    let denied = f.agent("chief-a", &format!("{path}/receive"), json!({})).await;
    assert_eq!(denied.status, 409, "{}", denied.body);
    let accepted = f.agent_ok("chief-b", &format!("{path}/receive"), json!({})).await;
    assert_eq!(accepted["process"], true);
    assert_eq!(accepted["report"], saved["report"]);
}

struct Release(std::path::PathBuf);
impl Drop for Release {
    fn drop(&mut self) {
        if let Err(error) = fs::write(&self.0, "release owned CLI gate") {
            eprintln!("owned inventory gate cleanup failed: {error}");
            if !std::thread::panicking() { panic!("inventory gate cleanup: {error}"); }
        }
    }
}

// A controlled external inventory await exposes the actual authorization race.
// Receipt or revocation while it is blocked must invalidate a pending resend;
// caching the pre-query receipt/chief state would submit an extra external input.
#[tokio::test]
async fn pending_resend_rechecks_receipt_and_chief_after_external_inventory() {
    for revoke in [false, true] {
        let f = Fixture::new().await;
        delegated(&f).await;
        let saved = f.agent_ok("worker-a", "/api/chief/reports", json!({"body":content("success")})).await;
        let path = format!("/api/chief/reports/{}", saved["report"]["id"].as_str().unwrap());
        let release = f.root.path().join("release-resend-inventory");
        let guard = Release(release.clone());
        let chief_alias = common::read_json_lines(&f.herdr.path().join("started.jsonl"))[0]["name"].as_str().unwrap().to_owned();
        notification_behavior(&f, json!({"native_targets":{(chief_alias.clone()):{"native_session_gate":{"wait_for_file":release,"timeout_ms":10000}}}}));
        let calls = f.herdr.calls().len();
        let prompts_before = prompts(&f);
        let addr = f.server.addr();
        let resend_path = format!("{path}/resend");
        let sender = f.chat("worker-a");
        let sending = tokio::spawn(async move { agent_post(addr, &sender, &resend_path, json!({})).await });
        let entered = common::wait_until(Duration::from_secs(5), || f.herdr.calls()[calls..].iter().any(|call| call["kind"] == "agent_get" && call["target"] == chief_alias)).await;
        if entered {
            if revoke {
                assert_eq!(f.chat("chief-a").event(f.server.addr(), "unregister", None).await.status, 200);
                replacement_chief(&f, "chief-b").await;
            } else {
                let received = f.agent_ok("chief-a", &format!("{path}/receive"), json!({})).await;
                assert_eq!(received["process"], true);
            }
        }
        drop(guard);
        let result = body(tokio::time::timeout(Duration::from_secs(15), sending).await.unwrap().unwrap(), 200);
        assert!(entered, "resend must reach external inventory gate");
        assert_eq!(result["report"], saved["report"]);
        assert_eq!(result["notification"]["status"], "not-attempted");
        // A replacement chief has one legitimate startup input of its own.
        assert_eq!(prompts(&f), prompts_before + usize::from(revoke));
        assert_eq!(result["received"], !revoke);
    }
}

async fn replacement_chief(f: &Fixture, id: &str) {
    let current = body(get_over_tcp(f.server.addr(), "/api/chief").await, 200);
    if let Some(claim) = current["current"]["claimId"].as_str() {
        post(&f.server, "/api/chief/release", json!({"claimId":claim})).await;
    }
    let tasks = body(get_over_tcp(f.server.addr(), "/api/tasks").await, 200);
    let task = tasks["tasks"].as_array().unwrap().iter().find(|task| task["name"] == "entry").unwrap();
    f.start_chief(id, task).await;
}

// Reliable receipt is independent of the receiver's response/history. Drop the
// actual TCP caller before reading its response, then terminate the backend.
// An in-memory receipt, restart replay, chief-local dedup or stale authorization
// would fail public reads, the bounded prompt observation or the new-chief read.
#[tokio::test]
async fn lost_receipt_response_and_pre_presentation_crash_allow_only_explicit_current_chief_view() {
    let mut f = Fixture::new().await;
    delegated(&f).await;
    notification_behavior(&f, json!({}));
    let saved = f.agent_ok("worker-a", "/api/chief/reports", json!({"body":content("success")})).await;
    let id = saved["report"]["id"].as_str().unwrap();
    let path = format!("/api/chief/reports/{id}");
    let chief = f.chat("chief-a");
    let worker = f.chat("worker-a");
    let input = json!({"chatId":chief.chat_id}).to_string();
    let caller = common::OpenJsonRequest::submit_authenticated(f.server.addr(), &format!("{path}/receive"), &input, &chief).await;
    // Keep transport alive until the public receipt confirms acceptance. An
    // immediate close can cancel an unaccepted HTTP body, which is not loss of
    // a committed receipt response. The caller never reads any response bytes.
    let receipt = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let result = body(get_over_tcp(f.server.addr(), &format!("{path}/receipt")).await, 200);
            if result["received"] == true { break result["receipt"].clone(); }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }).await.expect("receipt must commit before losing the response");
    drop(caller); // accepted response is lost; no model presentation
    let before_restart = prompts(&f);
    drop(f.server);
    f.server = TestServer::start(&f.config).await;
    f.restore("chief-a", &chief).await;
    // Actual policy: online 10s + retention 30s + maintenance scan 5s. This
    // 46s window crosses restart/registration and the complete maintenance
    // upper bound; it is not a claim of exactly-once visible model output.
    tokio::time::sleep(Duration::from_secs(46)).await;
    assert_eq!(prompts(&f), before_restart, "no replay after receipt-before-presentation crash");
    assert_eq!(body(get_over_tcp(f.server.addr(), &format!("{path}/receipt")).await, 200), json!({"received":true,"receipt":receipt}));
    f.restore("worker-a", &worker).await;
    let formerly_chief = f.admit("chief-a").await;
    replacement_chief(&f, "chief-b").await;
    let before_recovery = prompts(&f);
    let old = agent_post(f.server.addr(), &formerly_chief, &format!("{path}/receive"), json!({})).await;
    assert_eq!(old.status, 409, "{}", old.body);
    let viewed = f.agent_ok("chief-b", &format!("{path}/view"), json!({})).await;
    assert_eq!(viewed["report"], saved["report"]);
    assert_eq!(viewed["receipt"], receipt);
    assert_eq!(viewed["received"], true);
    assert_eq!(viewed["process"], false, "explicit view is not another receive grant");
    let old_view = agent_post(f.server.addr(), &formerly_chief, &format!("{path}/view"), json!({})).await;
    assert_eq!(old_view.status, 409, "{}", old_view.body);
    let duplicate = f.agent_ok("chief-b", &format!("{path}/receive"), json!({})).await;
    assert_eq!(duplicate["process"], false);
    assert_eq!(duplicate["receipt"], receipt);
    let resend = f.agent_ok("worker-a", &format!("{path}/resend"), json!({})).await;
    assert_eq!(resend["received"], true);
    assert_eq!(resend["notification"]["status"], "not-attempted");
    assert_eq!(prompts(&f), before_recovery);
    assert_eq!(body(get_over_tcp(f.server.addr(), "/api/chief/reports").await, 200)["reports"], json!([saved["report"]]));
    // New work cannot be received by a revoked chief, even with a live process.
    let fresh = f.agent_ok("worker-a", "/api/chief/reports", json!({"body":content("blocked")})).await;
    let fresh_path = format!("/api/chief/reports/{}/receive", fresh["report"]["id"].as_str().unwrap());
    let stale = agent_post(f.server.addr(), &formerly_chief, &fresh_path, json!({})).await;
    assert_eq!(stale.status, 409, "{}", stale.body);
    let granted = f.agent_ok("chief-b", &fresh_path, json!({})).await;
    assert_eq!(granted["process"], true);
    assert_eq!(granted["receipt"]["chatId"], f.chat("chief-b").chat_id);
    println!("receipt crash recovery observationMs=46000 receipt={receipt} view={viewed}");
}

// Approved seam S2: actual HTTP, owned storage and real backend processes.
// Independent contract: only one concurrent receiver gets processing authority;
// notification submission itself must NOT be treated as reliable receipt.
// A non-persistent or read-then-write receipt admits two processing winners.
#[tokio::test]
async fn concurrent_receivers_grant_processing_once_and_preserve_receipt_after_restart() {
    let mut f = Fixture::new().await;
    delegated(&f).await;
    notification_behavior(&f, json!({}));
    let sent = f.agent_ok("worker-a", "/api/chief/reports", json!({"body":content("success")})).await;
    assert_eq!(sent["notification"]["status"], "submitted");
    let id = sent["report"]["id"].as_str().unwrap();
    let receipt_path = format!("/api/chief/reports/{id}/receipt");
    let before = body(get_over_tcp(f.server.addr(), &receipt_path).await, 200);
    assert_eq!(before, json!({"received":false,"receipt":null}));
    let receive_path = format!("/api/chief/reports/{id}/receive");
    let chief = f.chat("chief-a");
    let (first, second) = tokio::join!(
        agent_post(f.server.addr(), &chief, &receive_path, json!({})),
        agent_post(f.server.addr(), &chief, &receive_path, json!({}))
    );
    let results = [body(first, 200), body(second, 200)];
    assert_eq!(results.iter().filter(|result| result["process"] == true).count(), 1);
    for result in &results {
        assert_eq!(result["received"], true);
        assert_eq!(result["report"], sent["report"]);
        assert_eq!(result["receipt"]["reportId"], id);
        assert_eq!(result["receipt"]["chatId"], chief.chat_id);
        assert!(!result["receipt"]["claimId"].as_str().unwrap().is_empty());
    }
    assert_eq!(results[0]["receipt"], results[1]["receipt"]);
    let receipt = results[0]["receipt"].clone();
    drop(f.server);
    f.server = TestServer::start(&f.config).await;
    assert_eq!(body(get_over_tcp(f.server.addr(), "/api/chief").await, 200), json!({"current":null}));
    assert_eq!(body(get_over_tcp(f.server.addr(), &receipt_path).await, 200), json!({"received":true,"receipt":receipt}));
    assert_eq!(body(get_over_tcp(f.server.addr(), "/api/chief/reports").await, 200)["reports"], json!([sent["report"]]));
    f.restore("chief-a", &chief).await; // Explicit public Resume, not reconnect.
    let current = body(get_over_tcp(f.server.addr(), "/api/chief").await, 200);
    assert_eq!(current["current"]["chatId"], chief.chat_id);
    assert_ne!(current["current"]["claimId"], receipt["claimId"]);
    let duplicate = f.agent_ok("chief-a", &receive_path, json!({})).await;
    assert_eq!(duplicate["received"], true);
    assert_eq!(duplicate["process"], false);
    assert_eq!(duplicate["receipt"], receipt);
    assert_eq!(duplicate["report"], sent["report"]);
}
