use super::*;

// S2 P37: reference locations and unchanged bytes are independent observations.
// A scanner treating malformed/unreadable Bot files as an empty catalog would
// wrongly delete the Map despite an unverified live reference.
#[tokio::test]
async fn map_delete_protects_bot_references_and_fails_closed_on_unverifiable_catalog() {
    let s = Scenario::new().await;
    let map = s.config.scheduler.map_directory.join("work.json");
    let before = fs::read(&map).unwrap();
    let bot = s.config.scheduler.bot_directory.join("nested.json");
    let reference = capability("nested", "work.json").to_string();
    fs::write(&bot, &reference).unwrap();
    let delete = || post_json_over_tcp(s.server.addr(), "/api/scheduler/maps/work.json/delete", "{}");
    let rejected = delete().await;
    assert!(rejected.status >= 400, "{}", rejected.body);
    let body: Value = serde_json::from_str(&rejected.body).unwrap();
    assert_eq!(body["code"], "map-referenced");
    for location in ["nested", "nested.json", "work.json"] { assert!(body["message"].as_str().unwrap().contains(location)); }
    assert_eq!(fs::read(&map).unwrap(), before);
    assert_eq!(fs::read_to_string(&bot).unwrap(), reference);
    fs::write(&bot, "{ broken").unwrap();
    let broken = delete().await;
    assert!(broken.status >= 400, "{}", broken.body);
    let body: Value = serde_json::from_str(&broken.body).unwrap();
    assert_eq!(body["code"], "map-reference-check-failed");
    assert!(body["message"].as_str().unwrap().contains("nested.json"));
    assert_eq!(fs::read(&map).unwrap(), before);
    fs::write(&bot, &reference).unwrap();
    #[cfg(windows)] {
        use std::os::windows::fs::OpenOptionsExt;
        let locked = fs::OpenOptions::new().read(true).share_mode(0).open(&bot).unwrap();
        let unreadable = delete().await;
        assert!(unreadable.status >= 400, "{}", unreadable.body);
        assert_eq!(serde_json::from_str::<Value>(&unreadable.body).unwrap()["code"], "map-reference-check-failed");
        assert_eq!(fs::read(&map).unwrap(), before);
        drop(locked);
    }
    fs::remove_file(&bot).unwrap();
    #[cfg(windows)] {
        let outside = s.data.path().join("outside-bots");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("canary.txt"), "OUTSIDE-UNCHANGED").unwrap();
        let link = s.config.scheduler.bot_directory.join("linked.json");
        let output = std::process::Command::new("cmd.exe").args(["/C", "mklink", "/J"]).arg(&link).arg(&outside).output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let linked = delete().await;
        assert!(linked.status >= 400, "{}", linked.body);
        assert_eq!(serde_json::from_str::<Value>(&linked.body).unwrap()["code"], "map-reference-check-failed");
        assert_eq!(fs::read(&map).unwrap(), before);
        assert_eq!(fs::read_to_string(outside.join("canary.txt")).unwrap(), "OUTSIDE-UNCHANGED");
        fs::remove_dir(link).unwrap();
    }
    let removed = delete().await;
    assert_eq!(removed.status, 200, "{}", removed.body);
    assert!(!map.exists());
    assert!(s.herdr.calls().is_empty());
}

fn capability(id: &str, map: &str) -> Value {
    json!({"id":id,"name":id,"when":"","description":"","input_rule":"","output_rule":"","map_file":map})
}
fn call_node(bot: &str, manager: &str) -> Value {
    json!({"title":"Call","bot_id":bot,"input":"business","zone":"node","blocked_by":[],"manager_task_id":manager})
}
async fn check(s: &Scenario, map: &str, start: bool) -> common::HttpResponse {
    post_json_over_tcp(s.server.addr(), &format!("/api/scheduler/maps/{map}/{}", if start {"runs"} else {"preflight"}),
        &json!({"managerTaskId":s.manager_task,"zone":s.zone,"userInput":"literal request"}).to_string()).await
}

// S2 P07: A calls B twice and B calls C. A global visited set would reject
// the second sibling; a shallow traversal would accept the introduced B→A cycle.
// Calls use real files and the real public launch path, never a mocked validator.
#[tokio::test]
async fn recursive_preflight_accepts_repeated_calls_and_rejects_path_cycles_without_launch() {
    let s = Scenario::new().await;
    let maps = &s.config.scheduler.map_directory;
    let bots = &s.config.scheduler.bot_directory;
    fs::write(bots.join("call-b.json"), capability("call-b", "b.json").to_string()).unwrap();
    fs::write(bots.join("call-c.json"), capability("call-c", "work.json").to_string()).unwrap();
    let a = json!({"title":"A","description":"","nodes":{"first":call_node("call-b", &s.manager_task),"second":call_node("call-b", &s.manager_task)}});
    let b = json!({"title":"B","description":"","nodes":{"inner":call_node("call-c", &s.manager_task)}});
    fs::write(maps.join("a.json"), a.to_string()).unwrap();
    fs::write(maps.join("b.json"), b.to_string()).unwrap();
    let valid = check(&s, "a.json", false).await;
    assert_eq!(valid.status, 200, "{}", valid.body);
    for (file, target, chain) in [("call-b.json", "a.json", vec!["a.json", "a.json"]), ("call-c.json", "a.json", vec!["a.json", "b.json", "a.json"])] {
        let id = if file == "call-b.json" {"call-b"} else {"call-c"};
        fs::write(bots.join(file), capability(id, target).to_string()).unwrap();
        for start in [false, true] {
            let rejected = check(&s, "a.json", start).await;
            assert_eq!(rejected.status, 400, "{}", rejected.body);
            let body: Value = serde_json::from_str(&rejected.body).unwrap();
            let issue = body["issues"].as_array().unwrap().iter().find(|i| i["code"] == "map-call-cycle").expect("cycle issue");
            let expected = if start && file == "call-c.json" { &["b.json", "a.json", "b.json"][..] } else { chain.as_slice() };
            assert_eq!(issue["callChain"], json!(expected));
        }
        fs::write(bots.join(file), capability(id, if file == "call-b.json" {"b.json"} else {"work.json"}).to_string()).unwrap();
    }
    assert!(s.herdr.calls().is_empty());
    let response = get_over_tcp(s.server.addr(), "/api/workflow/runs").await;
    assert_eq!(response.status, 200, "{}", response.body);
    let list: Value = serde_json::from_str(&response.body).unwrap();
    let runs = list["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 2, "only direct launch allocates a preparation");
    assert!(runs.iter().all(|run| run["kind"] == "prepared" && run["managed"] == false));
}


// P02 plus manager configuration: real public launches must never reach Herdr
// for drafts, missing targets, wrong roles or a node lacking a manager Task.
#[tokio::test]
async fn invalid_targets_and_manager_configuration_never_start_a_host() {
    let s = Scenario::new().await;
    let original: Value = serde_json::from_str(&fs::read_to_string(s.config.scheduler.bot_directory.join("worker.json")).unwrap()).unwrap();
    let normal = original["task_id"].as_str().unwrap();
    let response = post_json_over_tcp(s.server.addr(), "/api/tasks", &json!({
        "name":"chief-worker-control", "taskType":"chief", "agent":"pi", "chatName":"{chat.no}", "model":"default"
    }).to_string()).await;
    assert_eq!(response.status, 200, "{}", response.body);
    let tasks: Value = serde_json::from_str(&response.body).unwrap();
    let chief = tasks["tasks"].as_array().unwrap().iter().find(|task| task["name"] == "chief-worker-control").unwrap()["id"].as_str().unwrap();
    for (index, (target, manager, expected)) in [
        (None, None, "bot-task-required"),
        (Some(("task_id", "missing-task")), None, "task-missing"),
        (Some(("task_id", s.manager_task.as_str())), None, "task-role-invalid"),
        (Some(("task_id", chief)), None, "task-role-invalid"),
        (Some(("map_file", "missing-map.json")), Some(s.manager_task.as_str()), "map-read-failed"),
        (Some(("map_file", "work.json")), None, "node-manager-required"),
        (Some(("map_file", "work.json")), Some(normal), "task-role-invalid"),
        (Some(("task_id", normal)), Some(s.manager_task.as_str()), "node-manager-unexpected"),
    ].into_iter().enumerate() {
        let mut bot = json!({"name":"Draft","when":"","description":"","input_rule":"","output_rule":""});
        if let Some((field, value)) = target { bot[field] = json!(value); }
        let id = format!("candidate-{index}");
        let saved = post_json_over_tcp(s.server.addr(), "/api/scheduler/bots/save", &json!({"id":id,"content":bot.to_string(),"revision":null}).to_string()).await;
        assert_eq!(saved.status, 200, "{}", saved.body);
        let mut full = bot; full["id"] = json!("candidate");
        fs::write(s.config.scheduler.bot_directory.join("candidate.json"), full.to_string()).unwrap();
        let mut node = call_node("candidate", manager.unwrap_or(""));
        if manager.is_none() { node.as_object_mut().unwrap().remove("manager_task_id"); }
        fs::write(s.config.scheduler.map_directory.join("candidate.json"), json!({"title":"Candidate","description":"","nodes":{"call":node}}).to_string()).unwrap();
        for start in [false, true] {
            let rejected = check(&s, "candidate.json", start).await;
            assert_eq!(rejected.status, 400, "{}", rejected.body);
            let body: Value = serde_json::from_str(&rejected.body).unwrap();
            assert!(body["issues"].as_array().unwrap().iter().any(|issue| issue["code"] == expected), "{body}");
        }
    }
    assert!(s.herdr.calls().is_empty());
}

// P3/P29 (S1 + S4): the approved four-field literal round-trips, including
// empty text and plain descriptions. A legacy parser or partial write after
// rejection is visible in both the public revision and the independent bytes.
#[tokio::test]
async fn map_target_persists_and_dual_binding_never_replaces_definition() {
    let s = Scenario::new().await;
    let mut content = json!({"name":"Nested capability","group":"drafts","when":"","description":"No heading needed","input_rule":"Source note","output_rule":"","map_file":"work.json"});
    let addr = s.server.addr();
    let template = get_over_tcp(addr, "/api/scheduler/bots/new").await;
    assert_eq!(template.status, 200, "{}", template.body);
    assert_eq!(serde_json::from_str::<Value>(&template.body).unwrap()["visible"], true);
    let save = |content: Value, revision: Value| async move {
        post_json_over_tcp(addr, "/api/scheduler/bots/save", &json!({"id":"nested","content":content.to_string(),"revision":revision}).to_string()).await
    };
    let read = || post_json_over_tcp(s.server.addr(), "/api/scheduler/bots/edit", r#"{"id":"nested"}"#);
    let saved = save(content.clone(), Value::Null).await;
    assert_eq!(saved.status, 200, "{}", saved.body);
    assert_eq!(serde_json::from_str::<Value>(&saved.body).unwrap()["visible"], true);
    content["visible"] = json!(true);
    let edit = read().await;
    assert_eq!(edit.status, 200, "{}", edit.body);
    let edit: Value = serde_json::from_str(&edit.body).unwrap();
    assert_eq!(edit["content"], content);
    let path = s.config.scheduler.bot_directory.join(edit["revision"]["file"].as_str().unwrap());
    let bytes = fs::read(&path).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), json!({"id":"nested","name":"Nested capability","group":"drafts","visible":true,"when":"","description":"No heading needed","input_rule":"Source note","output_rule":"","map_file":"work.json"}));
    for value in [json!("false"), Value::Null] {
        let mut invalid = content.clone();
        invalid["visible"] = value;
        let rejected = save(invalid, edit["revision"].clone()).await;
        assert!(rejected.status >= 400, "{}", rejected.body);
        assert_eq!(serde_json::from_str::<Value>(&rejected.body).unwrap()["code"], "bot-invalid");
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    for (key, value) in [("task_id", json!(s.manager_task)), ("plan_guide", json!("old")), ("node_guide", json!("old")), ("extra", json!(true)), ("description", Value::Null), ("input_rule", json!([])), ("output_rule", json!({}))] {
        let mut invalid = content.clone();
        invalid[key] = value;
        let rejected = save(invalid, edit["revision"].clone()).await;
        assert!(rejected.status >= 400, "{key}: {}", rejected.body);
        assert_eq!(fs::read(&path).unwrap(), bytes, "{key}");
    }
    let mut invalid = content.clone();
    invalid.as_object_mut().unwrap().remove("input_rule");
    assert!(save(invalid, edit["revision"].clone()).await.status >= 400);
    let draft = json!({"name":"Draft","when":"","description":"","input_rule":"","output_rule":"","task_id":null,"map_file":null,"script":null,"group":null});
    for path_value in ["../bad.ts", "tools\\bad.ts", "/bad.ts", "tools/bad.js"] {
        let mut invalid = draft.clone();
        invalid["script"] = json!(path_value);
        assert!(save(invalid, edit["revision"].clone()).await.status >= 400, "{path_value}");
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    let again = read().await;
    assert_eq!(serde_json::from_str::<Value>(&again.body).unwrap(), edit);
    let saved = save(draft, edit["revision"].clone()).await;
    assert_eq!(saved.status, 200, "{}", saved.body);
    let draft_bytes = fs::read(&path).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&draft_bytes).unwrap(), json!({"id":"nested","name":"Draft","visible":true,"when":"","description":"","input_rule":"","output_rule":""}));
    assert!(save(content, edit["revision"].clone()).await.status >= 400);
    assert_eq!(fs::read(&path).unwrap(), draft_bytes);
    assert!(s.herdr.calls().is_empty());
}
