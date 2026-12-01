use std::{fs, time::Duration};

use serde_json::{Value, json};

use crate::common::{get_over_tcp, request_json_over_tcp, wait_until};

use super::startup::{Fixture, ok};

const API: &str = "/api/triggers";

fn bot_action(bot: &str, input: &str) -> Value {
    json!({"type":"call_bot","bot_id":bot,"zone_id":"selected","input":input,"file_inputs":[]})
}

fn definition(id: &str, enabled: bool, condition: Value, action: Value) -> Value {
    json!({"id":id,"enabled":enabled,"condition":condition,"action":action,"fallbacks":[]})
}

#[tokio::test]
async fn missing_config_file_is_empty_even_with_a_file_in_the_working_directory() {
    let fixture = Fixture::new();
    let decoy = fixture.path().join("unrelated-cwd/meta-data");
    fs::create_dir_all(&decoy).unwrap();
    let action = bot_action("unrelated", "not the configured input");
    let rule = definition("decoy", false, json!({"type":"startup"}), action);
    fs::write(decoy.join("triggers.json"), json!([rule]).to_string()).unwrap();

    let backend = fixture.start().await;
    let empty = ok(get_over_tcp(backend.addr, API).await);
    assert_eq!(empty["items"], json!([]));
    assert!(empty["revision"].as_str().is_some_and(|revision| !revision.is_empty()));
    assert!(!fixture.path().join("meta-data/triggers.json").exists());
}

#[tokio::test]
async fn preserves_configured_actions_input_files_and_fallback_order() {
    let fixture = Fixture::new();
    let backend = fixture.start().await;
    let mut task = bot_action("task-bot", "  指示\r\n\tkeep literal whitespace  ");
    task["file_inputs"] = json!([
        {"id":"brief","zone_id":"materials","path":"reports/Brief draft.txt"},
        {"id":"notes","zone_id":"selected","path":"notes.txt"}
    ]);
    let mut map = bot_action("map-bot", "map input");
    map["manager_task_id"] = json!("manager-task");
    let script = bot_action("script-bot", "  script input\n");
    let message = json!({"type":"send_message","target":{"type":"current_chief"},"input":"chief input"});
    let chat = json!({"type":"send_message","target":{"type":"chat","chat_id":"exact-chat"},"input":"  chat input\r\n\t "});

    let mut task_rule = definition("task", true, json!({"type":"startup"}), task);
    task_rule["fallbacks"] = json!([
        {"on":{"domain":"chat","error":"AgentStartRejected"},"action":chat},
        {"on":{"domain":"chat","error":"ChiefAbsent"},"action":script}
    ]);
    let map_rule = definition("map", true, json!({"type":"once","at":"2035-05-09T14:30:00+05:30"}), map);
    let script_rule = definition("script", false, json!({"type":"cron","expression":"5 8 * * 1","time_zone":"Asia/Shanghai"}), script);
    let message_rule = definition("message", true, json!({"type":"startup"}), message);
    fixture.definitions(json!([task_rule, map_rule, script_rule, message_rule]));

    assert_eq!(ok(get_over_tcp(backend.addr, API).await)["items"], json!([
        {"index":0,"definition":task_rule,"error":null},
        {"index":1,"definition":map_rule,"error":null},
        {"index":2,"definition":script_rule,"error":null},
        {"index":3,"definition":message_rule,"error":null}
    ]));
}

#[tokio::test]
async fn keeps_invalid_and_duplicate_definitions_in_source_order() {
    let fixture = Fixture::new();
    let backend = fixture.start().await;
    let startup = json!({"type":"startup"});
    let action = bot_action("worker", "");
    let first = definition("duplicate", true, startup.clone(), action.clone());
    let invalid_duplicate = json!({"id":"duplicate","enabled":"no","other":{"raw":[true,42]}});
    let disabled = definition("disabled-invalid", false, json!({"type":"cron","expression":"0 0 * * *","time_zone":"not-a-zone"}), action.clone());
    let mut unknown_field = definition("unknown-field", false, startup.clone(), action.clone());
    unknown_field["action"]["extra"] = json!({"unknown":["still here"]});
    let mut bad_fallback = definition("bad-fallback", true, startup, action.clone());
    bad_fallback["fallbacks"] = json!([
        {"on":{"domain":"chat","error":"AgentStartRejected"},"action":action},
        {"on":{"domain":"chat","error":"Timeout"},"action":action}
    ]);
    fixture.definitions(json!([first, null, disabled, invalid_duplicate, unknown_field, bad_fallback]));

    assert_eq!(ok(get_over_tcp(backend.addr, API).await)["items"], json!([
        {"index":0,"definition":first,"error":"duplicate-identity"},
        {"index":1,"definition":null,"error":"identity-invalid"},
        {"index":2,"definition":disabled,"error":"expected-iana-time-zone"},
        {"index":3,"definition":invalid_duplicate,"error":"duplicate-identity"},
        {"index":4,"definition":unknown_field,"error":"definition-invalid"},
        {"index":5,"definition":bad_fallback,"error":"fallback-error-not-allowed"}
    ]));
}

#[tokio::test]
async fn reports_file_errors_instead_of_an_empty_list() {
    let fixture = Fixture::new();
    let backend = fixture.start().await;
    let path = fixture.path().join("meta-data/triggers.json");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    for malformed in ["[{", "{\"items\":[]}"] {
        fs::write(&path, malformed).unwrap();
        let response = get_over_tcp(backend.addr, API).await;
        assert_eq!(response.status, 500, "{}", response.body);
        let error: Value = serde_json::from_str(&response.body).unwrap();
        assert_eq!(error["code"], "trigger-definitions-invalid");
        assert!(error["message"].as_str().is_some_and(|message| !message.is_empty()));
    }

    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    let response = get_over_tcp(backend.addr, API).await;
    assert_eq!(response.status, 500, "{}", response.body);
    let error: Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(error["code"], "trigger-definitions-read-failed");
    assert!(error["message"].as_str().is_some_and(|message| !message.is_empty()));
}

#[tokio::test]
async fn gets_current_disk_configuration_without_reloading_or_mutating() {
    let fixture = Fixture::new();
    fixture.configure_bots(json!({})).await;
    let backend = fixture.start().await;
    let empty = ok(get_over_tcp(backend.addr, API).await);
    assert_eq!(empty["items"], json!([]));
    assert!(empty["revision"].as_str().is_some_and(|revision| !revision.is_empty()));

    let enabled = definition("new-startup", true, json!({"type":"startup"}), bot_action("worker", "MUST NOT RUN"));
    let path = fixture.path().join("meta-data/triggers.json");
    let original = serde_json::to_vec_pretty(&json!([enabled])).unwrap();
    fs::write(&path, &original).unwrap();
    let configured = ok(get_over_tcp(backend.addr, API).await);
    assert_ne!(configured["revision"], empty["revision"]);
    assert_eq!(configured["items"], json!([
        {"index":0,"definition":enabled,"error":null}
    ]));
    assert_eq!(ok(get_over_tcp(backend.addr, API).await), configured);
    for method in ["POST", "PUT", "PATCH", "DELETE"] {
        let response = request_json_over_tcp(backend.addr, method, API, Some("[]")).await;
        assert_eq!(response.status, 405, "{method}: {}", response.body);
    }
    assert!(!wait_until(Duration::from_millis(350), || !fixture.host.calls().is_empty()).await);
    assert_eq!(ok(get_over_tcp(backend.addr, "/api/chats/history").await)["total"], 0);
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[tokio::test]
async fn live_edit_rejects_stale_invalid_and_read_only_saves_without_writing() {
    let fixture = Fixture::new();
    fixture.configure_bots(json!({})).await;
    let message = json!({"type":"send_message","target":{"type":"current_chief"},"input":"Original"});
    let original = definition("editable", false, json!({"type":"startup"}), message);
    fixture.definitions(json!([original]));
    let backend = fixture.start().await;
    let path = fixture.path().join("meta-data/triggers.json");
    let baseline = fs::read(&path).unwrap();
    let initial = ok(get_over_tcp(backend.addr, API).await);
    let save = |revision: Value, definition: Value| {
        let body = json!({"revision":revision,"index":0,"definition":definition}).to_string();
        async move { request_json_over_tcp(backend.addr, "POST", "/api/triggers/save", Some(&body)).await }
    };

    let mut renamed = original.clone();
    renamed["id"] = json!("not-an-edit");
    let mut changed_message = original.clone();
    changed_message["action"]["target"] = json!({"type":"chat","chat_id":"another-chat"});
    let mut changed_category = original.clone();
    changed_category["action"] = bot_action("worker", "not-editable");
    let mut changed_fallbacks = original.clone();
    changed_fallbacks["fallbacks"] = json!([{
        "on":{"domain":"chat","error":"ChiefAbsent"},"action":bot_action("worker", "not-editable")
    }]);
    let mut bad_condition = original.clone();
    bad_condition["condition"] = json!({"type":"once","at":"not-a-time"});
    for (candidate, code) in [
        (renamed, "trigger-edit-read-only"),
        (changed_message, "trigger-edit-read-only"),
        (changed_category, "trigger-edit-read-only"),
        (changed_fallbacks, "trigger-edit-read-only"),
        (bad_condition, "expected-rfc3339-time"),
    ] {
        let response = save(initial["revision"].clone(), candidate).await;
        assert_eq!(response.status, 400, "{}", response.body);
        assert_eq!(serde_json::from_str::<Value>(&response.body).unwrap()["code"], code);
        assert_eq!(fs::read(&path).unwrap(), baseline);
    }

    let mut toggled = original.clone();
    toggled["enabled"] = json!(true);
    let saved = ok(save(initial["revision"].clone(), toggled.clone()).await);
    assert_ne!(saved["revision"], initial["revision"]);
    assert_eq!(saved["items"][0]["definition"], toggled);
    let written = fs::read(&path).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&written).unwrap(), json!([toggled]));
    let response = save(initial["revision"].clone(), original.clone()).await;
    assert_eq!(response.status, 409, "{}", response.body);
    assert_eq!(serde_json::from_str::<Value>(&response.body).unwrap()["code"], "trigger-definitions-conflict");
    assert_eq!(fs::read(&path).unwrap(), written);

    fs::write(&path, b"malformed external edit").unwrap();
    let response = save(saved["revision"].clone(), original).await;
    assert_eq!(response.status, 409, "{}", response.body);
    assert_eq!(fs::read(&path).unwrap(), b"malformed external edit");
}

#[tokio::test]
async fn live_edit_message_body_preserves_target_and_does_not_dispatch() {
    for target in [json!({"type":"current_chief"}), json!({"type":"chat","chat_id":"fixed-chat"})] {
        let fixture = Fixture::new();
        fixture.configure_bots(json!({})).await;
        let mut rule = definition("message-edit", false, json!({"type":"startup"}),
            json!({"type":"send_message","target":target,"input":"Original"}));
        fixture.definitions(json!([rule]));
        let backend = fixture.start().await;
        let path = fixture.path().join("meta-data/triggers.json");
        let mut document = ok(get_over_tcp(backend.addr, API).await);
        for input in ["  中文正文\r\n\t保留空白  ", ""] {
            rule["action"]["input"] = json!(input);
            let body = json!({"revision":document["revision"],"index":0,"definition":rule}).to_string();
            document = ok(request_json_over_tcp(backend.addr, "POST", "/api/triggers/save", Some(&body)).await);
            assert_eq!(document["items"][0]["definition"], rule);
            assert_eq!(serde_json::from_slice::<Value>(&fs::read(&path).unwrap()).unwrap(), json!([rule]));
            assert_eq!(ok(get_over_tcp(backend.addr, API).await)["items"][0]["definition"], rule);
        }
        assert!(fixture.host.calls().is_empty());
    }
}

#[tokio::test]
async fn live_edit_action_validation_checks_live_suite_resources_without_assembling_or_starting() {
    let fixture = Fixture::new();
    let meta = fixture.path().join("meta-data");
    fs::create_dir(&meta).unwrap();
    let extension = meta.join("validation-only.ts");
    fs::write(&extension, "// owned validation fixture").unwrap();
    fs::write(meta.join("suites.json"), json!({"suites":[{
        "id":"validation-only","name":"Validation fixture · OMP","harness":"omp","extensions":["validation-only.ts"]
    }]}).to_string()).unwrap();
    fixture.configure_bots(json!({})).await;
    let backend = fixture.start().await;
    let mut action = bot_action("worker", "DO NOT SUBMIT");
    action["task_launch"] = json!({"agent":"omp","suite":"validation-only","model":"default",
        "thinking":"default","skill":null,"prompt":"","chatNameRule":"Validated {chat.no}","workspaceTarget":"default"});
    let url = "/api/triggers/validate-action";
    let body = json!({"action":action}).to_string();
    assert_eq!(ok(request_json_over_tcp(backend.addr, "POST", url, Some(&body)).await), json!({"valid":true}));

    let mut incomplete = action.clone();
    incomplete["task_launch"].as_object_mut().unwrap().remove("skill");
    let response = crate::common::post_json_over_tcp(backend.addr, url, &json!({"action":incomplete}).to_string()).await;
    assert_eq!(response.status, 400, "{}", response.body);
    assert_eq!(serde_json::from_str::<Value>(&response.body).unwrap()["code"], "definition-invalid");

    fs::remove_file(extension).unwrap();
    let response = request_json_over_tcp(backend.addr, "POST", url, Some(&body)).await;
    assert_eq!(response.status, 400, "{}", response.body);
    assert!(!fixture.path().join(".data/suites").exists());
    assert!(!fixture.path().join("meta-data/triggers.json").exists());
    assert!(fixture.host.calls().is_empty());
    assert_eq!(ok(get_over_tcp(backend.addr, "/api/chats/history").await)["total"], 0);
}

#[tokio::test]
async fn live_edit_rejects_invalid_launches_in_other_rules_before_writing() {
    let fixture = Fixture::new();
    fixture.configure_bots(json!({})).await;
    let adjustable = definition("first", false, json!({"type":"startup"}), bot_action("worker", "first"));
    let mut bad = definition("other", false, json!({"type":"startup"}), bot_action("worker", "other"));
    bad["fallbacks"] = json!([{
        "on":{"domain":"chat","error":"AgentStartRejected"},"action":bot_action("absent", "fallback")
    }]);
    fixture.definitions(json!([adjustable, bad]));
    let backend = fixture.start().await;
    let path = fixture.path().join("meta-data/triggers.json");
    let initial = fs::read(&path).unwrap();
    let document = ok(get_over_tcp(backend.addr, API).await);
    let mut candidate = adjustable;
    candidate["enabled"] = json!(true);
    let body = json!({"revision":document["revision"],"index":0,"definition":candidate}).to_string();
    let response = request_json_over_tcp(backend.addr, "POST", "/api/triggers/save", Some(&body)).await;
    assert_eq!(response.status, 400, "{}", response.body);
    assert_eq!(serde_json::from_str::<Value>(&response.body).unwrap()["code"], "bot-not-found");
    assert_eq!(fs::read(&path).unwrap(), initial);
}
