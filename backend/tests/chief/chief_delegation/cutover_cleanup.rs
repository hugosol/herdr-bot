use super::*;
use sha2::{Digest, Sha256};

// P57 (S1/S4): real chief and Map delegation before cutover; preserved Chats
// can still be recovered, but neither Chat history nor an archived Run can
// stand in for the old delegation or grant live management after cleanup.
#[tokio::test]
async fn cutover_rebuilds_current_chief_without_old_report_or_run_authority() {
    let (f, _, request) = map::map_fixture().await;
    let preview = f.agent_ok("chief-a", "/api/chief/delegations/preview", request).await;
    let started = body(f.agent("chief-a", "/api/chief/delegations", json!({"previewId":preview["previewId"]})).await, 201);
    let run_id = started["id"].as_str().unwrap();
    let outstanding = f.preview().await;
    let unconfirmed = json!({"previewId":outstanding["previewId"]});
    let chief = f.chat("chief-a");
    let manager = f.chat("flow-manager");
    let status = f.agent_ok("flow-manager", "/api/workflow/manager/status", json!({})).await;
    assert_eq!(status["snapshot"]["id"], run_id);
    let artifact = f.root.path().join("work/retained-output.txt");
    fs::write(&artifact, b"Existing work preserved during cutover\r\n").unwrap();
    let mut content = reports::content("blocked");
    content["deliverables"] = json!([artifact]);
    let submission = json!({"body":content});
    let saved = f.agent_ok("flow-manager", "/api/chief/reports", submission.clone()).await;
    assert_eq!(saved["saved"], true);
    let report_id = saved["report"]["id"].as_str().unwrap();
    let receive = format!("/api/chief/reports/{report_id}/receive");
    assert_eq!(f.agent_ok("chief-a", &receive, json!({})).await["process"], true);
    let history = body(get_over_tcp(f.server.addr(), "/api/chats/history").await, 200);
    let root = f.root.path();
    let chat_files = ["history.json", "chief-a.jsonl", "flow-manager.jsonl", "materials/brief.txt", "zones.json", "work/retained-output.txt"];
    let bytes = chat_files.map(|name| fs::read(root.join(name)).unwrap());
    let online_run = f.config.scheduler.run_directory.join(run_id);
    let records = ["run.json", "map.json", "map.frozen.json", "history.jsonl", "messages.jsonl"];
    let run_bytes = records.map(|name| fs::read(online_run.join(name)).unwrap());
    let fresh_request = f.request();
    drop(f.server);

    let archive = root.join("offline-runs");
    fs::create_dir(&archive).unwrap();
    fs::rename(&online_run, archive.join(run_id)).unwrap();
    for extension in ["chief.json", "delegations.json", "chief-reports.jsonl", "chief-reports.receipts.jsonl"] {
        fs::remove_file(f.config.sessions.history_file.with_extension(extension)).unwrap();
    }
    let server = TestServer::start(&f.config).await;
    let addr = server.addr();
    assert!(body(get_over_tcp(addr, "/api/chief").await, 200)["current"].is_null());
    let rejected = body(agent_post(addr, &chief, "/api/chief/qualify", json!({})).await, 401);
    assert_eq!(rejected["code"], "invalid-chat-credentials");
    let prompt_count = f.herdr.calls().into_iter().filter(|call| call["kind"] == "agent_prompt").count();
    f.herdr.set_workspaces(json!([{"workspace_id":"cutover-resume","label":f.config.herdr.workspace_name}]));
    for (session, previous) in [("chief-a", &chief), ("flow-manager", &manager)] {
        f.herdr.set_behavior(json!({"agents":[], "native_session":{"source":"herdr:pi","agent":"pi","kind":"path","value":root.join(format!("{session}.jsonl"))}}));
        let resumed = post(&server, "/api/chats/resume", previous.selection(session, "pi")).await;
        assert_eq!(resumed["outcome"], "restored", "{resumed}");
        let registered = f.herdr.chat_registration(session);
        assert_eq!(registered.chat_id, previous.chat_id);
        assert!(registered.token != previous.token);
    }
    let current_history = body(get_over_tcp(addr, "/api/chats/history").await, 200);
    assert_eq!(fs::read(root.join(chat_files[0])).unwrap(), bytes[0], "old Chat history unchanged before new Chief creation");
    let old_chief = f.herdr.chat_registration("chief-a");
    let manager = f.herdr.chat_registration("flow-manager");
    let denied = body(agent_post(addr, &old_chief, "/api/chief/qualify", json!({})).await, 409);
    assert_eq!(denied["code"], "chief-not-current");
    assert_eq!(f.herdr.calls().iter().filter(|call| call["kind"] == "agent_prompt").count(), prompt_count, "historical recovery does not replay input");
    let tasks = body(get_over_tcp(addr, "/api/tasks").await, 200);
    let task = tasks["tasks"].as_array().unwrap().iter().find(|task| task["taskType"] == "chief").unwrap();
    // A new native root is distinct from the previously recovered Chief session.
    f.herdr.set_behavior(json!({"agents":[], "native_session":{"source":"herdr:pi","agent":"pi","kind":"id","value":"fresh-chief"}}));
    let fresh = post(&server, "/api/chats/preview", json!({"zone":"work-zone","taskId":task["id"]})).await;
    let started = body(post_json_over_tcp(addr, "/api/chats", &json!({"zone":"work-zone","taskId":task["id"],"chatNo":fresh["chatNo"]}).to_string()).await, 202);
    let finished = terminal(&server, started["id"].as_str().unwrap()).await;
    assert_eq!(finished["stage"], "succeeded", "{finished}");
    let chief = f.herdr.chat_registration("fresh-chief");
    assert_ne!(chief.chat_id, old_chief.chat_id);
    let qualified = body(agent_post(addr, &chief, "/api/chief/qualify", json!({})).await, 200);
    assert_eq!(qualified["current"]["chatId"], chief.chat_id);
    assert_eq!(qualified["current"]["phase"], "registered");
    let before_rejections = f.herdr.calls();
    let old_preview = body(agent_post(addr, &chief, "/api/chief/delegations", unconfirmed).await, 409);
    assert_eq!(old_preview["code"], "delegation-preview-missing");
    assert_eq!(body(get_over_tcp(addr, &format!("/api/chief/delegations?chatId={}", manager.chat_id)).await, 200)["delegations"], json!([]));
    let denied = body(agent_post(addr, &manager, "/api/chief/reports", submission).await, 403);
    assert_eq!(denied["code"], "chief-report-unassociated");
    for path in ["view", "receive", "resend"] {
        let caller = if path == "resend" { &manager } else { &chief };
        let missing = body(agent_post(addr, caller, &format!("/api/chief/reports/{report_id}/{path}"), json!({})).await, 404);
        assert_eq!(missing["code"], "chief-report-not-found");
    }
    let manager_denied = body(agent_post(addr, &manager, "/api/workflow/manager/status", json!({})).await, 403);
    assert_eq!(manager_denied["code"], "manager-unassociated");
    let finish_denied = body(agent_post(addr, &manager, "/api/workflow/manager/finish", json!({})).await, 403);
    assert_eq!(finish_denied["code"], "manager-unassociated");
    assert_eq!(body(get_over_tcp(addr, "/api/workflow/runs").await, 200)["runs"], json!([]));
    assert_eq!(body(get_over_tcp(addr, "/api/chief/reports").await, 200)["reports"], json!([]));
    assert_eq!(f.herdr.calls(), before_rejections);
    assert_eq!(before_rejections.iter().filter(|call| call["kind"] == "agent_prompt").count(), prompt_count + 1, "only the new Chief's authorized initial input may be sent");
    let available = body(agent_post(addr, &chief, "/api/chief/delegations/preview", fresh_request).await, 200);
    assert_eq!(available["facts"]["request"]["chatId"], chief.chat_id);
    assert_ne!(available["previewId"], outstanding["previewId"]);
    assert_eq!(f.herdr.calls(), before_rejections);
    for (session, credentials) in [("chief-a", old_chief), ("flow-manager", manager)] {
        for history in [&history, &current_history] {
            let chat = history["sessions"].as_array().unwrap().iter().find(|row| row["chatId"] == credentials.chat_id).unwrap();
            assert!(chat["records"].as_array().unwrap().iter().any(|record| record["sessionId"] == session));
        }
    }
    for (name, expected) in chat_files.into_iter().zip(bytes).skip(1) {
        assert_eq!(fs::read(root.join(name)).unwrap(), expected, "retained {name}");
    }
    for (name, expected) in records.into_iter().zip(run_bytes) {
        assert_eq!(fs::read(archive.join(run_id).join(name)).unwrap(), expected, "archived {name}");
    }
    println!("P57 restored and registered chief-a; old delegation, report {report_id}, and Run {run_id} rejected; actual native Chat and material bytes retained");
}

// P56, S1/S4. Before deleting anything, produce all four chief records through
// the public operations. Deleting the history's containing directory or sweeping
// history.* would destroy a negative control even if the new reports list is empty.
#[tokio::test]
async fn cutover_removes_only_chief_records_and_preserves_chat_zone_and_artifact_bytes() {
    let f = Fixture::new().await;
    reports::delegated(&f).await;
    reports::notification_behavior(&f, json!({}));
    let artifact = f.root.path().join("work/business.bin");
    let artifact_bytes = b"\x00business result\r\n\xff";
    fs::write(&artifact, artifact_bytes).unwrap();
    let mut report = reports::content("success");
    report["deliverables"] = json!([artifact]);
    let saved = f.agent_ok("worker-a", "/api/chief/reports", json!({"body":report})).await;
    assert_eq!(saved["saved"], true);
    let id = saved["report"]["id"].as_str().unwrap();
    let receipt = f.agent_ok("chief-a", &format!("/api/chief/reports/{id}/receive"), json!({})).await;
    assert_eq!(receipt["process"], true);
    assert_eq!(receipt["receipt"]["chatId"], f.chat("chief-a").chat_id);
    let history = body(get_over_tcp(f.server.addr(), "/api/chats/history").await, 200);
    let zones = body(get_over_tcp(f.server.addr(), "/api/zones").await, 200);
    for session in ["chief-a", "worker-a"] {
        let credentials = f.chat(session);
        let chat = history["sessions"].as_array().unwrap().iter().find(|row| row["chatId"] == credentials.chat_id).unwrap();
        assert!(chat["records"].as_array().unwrap().iter().any(|record| record["sessionId"] == session));
    }
    let unrelated = f.root.path().join("history.other.json");
    fs::write(&unrelated, b"{\"unrelated\":true}\r\n").unwrap();
    drop(f.server); // the owned real backend has exited before disk operations
    let root = f.root.path();
    let retain = ["history.json", "chief-a.jsonl", "worker-a.jsonl", "zones.json", "work/business.bin", "history.other.json"];
    let remove = ["history.chief.json", "history.delegations.json", "history.chief-reports.jsonl", "history.chief-reports.receipts.jsonl"];
    let before: Vec<_> = retain.iter().chain(&remove).map(|name| (*name, fs::read(root.join(name)).unwrap())).collect();
    assert_eq!(fs::read(&artifact).unwrap(), artifact_bytes);
    for (name, bytes) in &before {
        assert!(!bytes.is_empty(), "missing pre-cutover fact: {name}");
        println!("P56 before {name}: {} bytes, sha256={:x}", bytes.len(), Sha256::digest(bytes));
    }
    // Rehearse the explicit-path filesystem operations, not a new service API.
    fs::remove_file(root.join("history.chief.json")).unwrap();
    fs::remove_file(root.join("history.delegations.json")).unwrap();
    fs::remove_file(root.join("history.chief-reports.jsonl")).unwrap();
    fs::remove_file(root.join("history.chief-reports.receipts.jsonl")).unwrap();
    let recovered = TestServer::start(&f.config).await;
    assert_eq!(body(get_over_tcp(recovered.addr(), "/api/chief/reports").await, 200)["reports"], json!([]));
    // Removing the delegation also removes its report tool from a future restore.
    // Persisted history stays byte-identical; only this derived tool scope changes.
    let mut expected_history = history;
    let worker = expected_history["sessions"].as_array_mut().unwrap().iter_mut()
        .flat_map(|chat| chat["records"].as_array_mut().unwrap())
        .find(|record| record["sessionId"] == "worker-a").unwrap();
    assert_eq!(worker["business"], true);
    worker["business"] = json!(false);
    assert_eq!(body(get_over_tcp(recovered.addr(), "/api/chats/history").await, 200), expected_history);
    assert_eq!(body(get_over_tcp(recovered.addr(), "/api/zones").await, 200), zones);
    for (name, bytes) in before {
        if retain.contains(&name) {
            let current = fs::read(root.join(name)).unwrap();
            assert_eq!(current, bytes, "retained {name}");
            println!("P56 retained {name}: sha256={:x}", Sha256::digest(&current));
        } else {
            assert_eq!(fs::metadata(root.join(name)).unwrap_err().kind(), std::io::ErrorKind::NotFound, "removed {name}");
            println!("P56 removed {name}");
        }
    }
}
