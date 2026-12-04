//! Public manager HTTP and external host effects own the preparation gate.
use super::*;
use super::file_consumption::declare_inputs;
use super::input_resolution::save_node;

async fn snapshot(s: &Scenario) -> Value {
    s.agent_body("prepare-manager", "/api/workflow/manager/status", json!({}), 200).await["snapshot"].clone()
}
async fn prepare(s: &Scenario, files: Value, confirmed: bool, reason: &str, expected: u16) -> Value {
    s.agent_body("prepare-manager", "/api/workflow/manager/prepare_inputs", json!({"fileInputs":files,"confirmed":confirmed,"reason":reason}), expected).await
}

// Fileless Runs still need semantic scope review; an empty binding list must
// not silently attest readiness at startup.
#[tokio::test]
async fn fileless_runs_require_explicit_preparation_before_business_dispatch() {
    let s = Scenario::new().await;
    let started = common::launch_map(s.server.addr(), "/api/scheduler/maps/work.json/launch-preview", &json!({"managerTaskId":s.manager_task,"zone":s.zone,"userInput":"approved business scope; no inferred bindings"}).to_string()).await;
    assert_eq!(started.status, 201, "{}", started.body);
    // The fixture's initial native identity is manager-05; use the associated
    // identity rather than selecting a Run in manager requests.
    let run: Value = serde_json::from_str(&started.body).unwrap();
    let manager = "manager-05";
    assert_eq!(run["run"]["manager"]["chatId"], s.chat(manager).chat_id);
    assert_eq!(run["run"]["inputsReady"], false);
    let calls = s.herdr.calls();
    let rejected = s.agent_body(&manager, "/api/workflow/manager/dispatch", json!({"nodes":["A"]}), 200).await;
    assert_eq!(rejected["results"][0]["status"], "rejected");
    assert_eq!(s.herdr.calls(), calls);
    s.agent_body(&manager, "/api/workflow/manager/prepare_inputs", json!({"fileInputs":[],"confirmed":true,"reason":"No files needed; scope reviewed"}), 200).await;
    let status = s.agent_body(&manager, "/api/workflow/manager/status", json!({}), 200).await;
    assert_eq!(status["snapshot"]["inputsReady"], true);
}

#[tokio::test]
async fn drafts_confirmation_authority_and_replacement_preserve_the_gate() {
    let s = Scenario::new().await;
    declare_inputs(&s, json!([{"id":"brief","required":true},{"id":"approval","required":true}])).await;
    save_node(&s, "B", json!([{"id":"local","type":"run","run_file_ref":"brief"}]), json!([])).await;
    s.herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":"prepare-manager"},"native_cwd":s.data.path()}));
    let started = common::launch_map(s.server.addr(), "/api/scheduler/maps/work.json/launch-preview", &json!({"managerTaskId":s.manager_task,"zone":s.zone,"userInput":"Business text is not semantic approval"}).to_string()).await;
    assert_eq!(started.status, 200, "{}", started.body);
    assert_eq!(snapshot(&s).await["inputsReady"], false);
    let calls = s.herdr.calls();
    for nodes in [json!(["A"]), json!(["A","B"])] {
        let rejected = s.agent_body("prepare-manager", "/api/workflow/manager/dispatch", json!({"nodes":nodes}), 200).await;
        assert!(rejected["results"].as_array().unwrap().iter().all(|result| result["status"] == "rejected"));
    }
    s.agent_body("prepare-manager", "/api/workflow/manager/retry", json!({"nodeId":"A","confirmed":true,"reason":"Not a preparation"}), 409).await;
    let addr = s.server.addr();
    let stranger = ChatCredentials::register(addr, "stranger", json!({"cwd":s.data.path(),"business":true,"agentType":"omp"})).await;
    let denied = agent_post(addr, &stranger, "/api/workflow/manager/prepare_inputs", json!({"fileInputs":[],"confirmed":false,"reason":""})).await;
    assert_eq!(denied.status, 403, "{}", denied.body);
    assert_eq!(serde_json::from_str::<Value>(&denied.body).unwrap()["code"], "manager-unassociated");
    for invalid in [json!({"fileInputs":[],"reason":"Missing confirmation"}), json!({"fileInputs":[],"confirmed":false,"reason":"","runId":"caller-selected"}), json!({"fileInputs":[{"id":"brief","path":"relative.txt","required":false}],"confirmed":false,"reason":""})] {
        s.agent_body("prepare-manager", "/api/workflow/manager/prepare_inputs", invalid, 400).await;
    }
    // S1 and S4: the original request and bindings are one actual value;
    // a draft may change the bindings, but not the original user text.
    let initial = snapshot(&s).await;
    assert_eq!(initial["mapInput"], json!({"runInput":"Business text is not semantic approval","files":[]}));
    assert!(initial.get("fileInputs").is_none());
    assert!(initial.get("userInput").is_none());
    let brief = s.data.path().join("brief.txt");
    let approval = s.data.path().join("approval.txt");
    fs::write(&brief, "BRIEF-731").unwrap();
    fs::write(&approval, "APPROVAL-492").unwrap();
    let partial = json!([{"id":"brief","path":brief}]);
    prepare(&s, partial.clone(), false, "", 200).await;
    let draft = snapshot(&s).await;
    assert_eq!(draft["mapInput"]["files"], partial);
    assert_eq!(draft["inputsReady"], false);
    for invalid in [json!([{"id":"alien","path":brief}]), json!([{"id":"brief","path":brief},{"id":"brief","path":brief}]), json!([{"id":"brief","path":s.data.path().join("missing.txt")}])] {
        prepare(&s, invalid, false, "Draft cannot bypass file validation", 409).await;
        assert_eq!(snapshot(&s).await, draft);
    }
    prepare(&s, partial, true, "Semantic review cannot supply missing approval", 409).await;
    assert_eq!(snapshot(&s).await, draft);
    let rejected = s.agent_body("prepare-manager", "/api/workflow/manager/dispatch", json!({"nodes":["A"]}), 200).await;
    assert_eq!(rejected["results"][0]["status"], "rejected");
    let complete = json!([{"id":"brief","path":brief},{"id":"approval","path":approval}]);
    for reason in ["", " \n\t "] {
        prepare(&s, complete.clone(), true, reason, 409).await;
        assert_eq!(snapshot(&s).await, draft);
    }
    prepare(&s, complete.clone(), false, "All paths are present but no semantic attestation", 200).await;
    assert_eq!(snapshot(&s).await["inputsReady"], false);
    assert_eq!(s.herdr.calls(), calls, "preparation must never dispatch business work");
    prepare(&s, complete.clone(), true, "Reviewed business scope and both material contents", 200).await;
    assert_eq!(snapshot(&s).await["inputsReady"], true);
    let started: Value = serde_json::from_str(&started.body).unwrap();
    let id = started["id"].as_str().unwrap();
    let run_file = s.config.scheduler.run_directory.join(id).join("run.json");
    let read = get_over_tcp(s.server.addr(), &format!("/api/workflow/runs/{id}")).await;
    let detail: Value = serde_json::from_str(&read.body).unwrap();
    assert_eq!(detail["run"]["mapInput"], json!({"runInput":"Business text is not semantic approval","files":complete}));
    let saved = fs::read(&run_file).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&saved).unwrap(), detail["run"]);

    // B does not consume approval, but the frozen Map still requires it.
    // A confirmation alone must not allow dispatch after that file disappears.
    s.herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":"prepared-consumer"},"native_cwd":s.data.path().join("node-zone")}));
    fs::remove_file(&approval).unwrap();
    let rejected = s.agent_body("prepare-manager", "/api/workflow/manager/dispatch", json!({"nodes":["B"]}), 200).await;
    assert_eq!(rejected["results"][0]["status"], "rejected");
    assert!(rejected["results"][0]["reasons"].to_string().contains("approval"));
    assert_eq!(s.herdr.calls(), calls);
    assert_eq!(fs::read(&run_file).unwrap(), saved);
    fs::write(&approval, "APPROVAL-492").unwrap();
    let dispatched = s.agent_body("prepare-manager", "/api/workflow/manager/dispatch", json!({"nodes":["B"]}), 200).await;
    assert_eq!(dispatched["results"][0]["status"], "running");
    assert_eq!(dispatched["snapshot"]["nodes"]["B"]["execution"]["inputs"], json!([{"id":"local","path":brief}]));
    // Editing remains legal after execution; replacement must remove old bindings
    // and clear readiness, without mutating the already dispatched address.
    let replacement = s.data.path().join("replacement.txt");
    fs::write(&replacement, "LATER-BRIEF-628").unwrap();
    let draft = prepare(&s, json!([{"id":"brief","path":replacement}]), false, "Reconsider approval", 200).await;
    assert_eq!(draft["snapshot"]["mapInput"], json!({"runInput":"Business text is not semantic approval","files":[{"id":"brief","path":replacement}]}));
    assert_eq!(draft["snapshot"]["nodes"]["B"]["execution"]["inputs"], json!([{"id":"local","path":brief}]));
    prepare(&s, json!([]), false, "Clear all bindings", 200).await;
    let replaced = snapshot(&s).await;
    assert_eq!(replaced["mapInput"]["files"], json!([]));
    assert_eq!(replaced["inputsReady"], false);
    assert_eq!(replaced["nodes"]["B"]["execution"]["inputs"], json!([{"id":"local","path":brief}]));
    let calls = s.herdr.calls();
    let rejected = s.agent_body("prepare-manager", "/api/workflow/manager/dispatch", json!({"nodes":["A"]}), 200).await;
    assert_eq!(rejected["results"][0]["status"], "rejected");
    assert_eq!(s.herdr.calls(), calls);
}
