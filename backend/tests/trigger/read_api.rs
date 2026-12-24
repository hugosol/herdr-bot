use std::{fs, time::Duration};

use serde_json::{Value, json};

use crate::common::{get_over_tcp, request_json_over_tcp, wait_until};

use super::startup::{Fixture, ok};

const API: &str = "/api/triggers";

fn bot_action(bot: &str, input: &str) -> Value {
    json!({"type":"call_bot","bot_id":bot,"dock_id":"selected","input":input,"file_inputs":[]})
}

fn definition(id: &str, enabled: bool, condition: Value, action: Value) -> Value {
    json!({"id":id,"enabled":enabled,"condition":condition,"action":action})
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
async fn preserves_configured_actions_input_files_and_message_targets() {
    let fixture = Fixture::new();
    let backend = fixture.start().await;
    let mut task = bot_action("task-bot", "  指示\r\n\tkeep literal whitespace  ");
    task["file_inputs"] = json!([
        {"id":"brief","dock_id":"materials","path":"reports/Brief draft.txt"},
        {"id":"notes","dock_id":"selected","path":"notes.txt"}
    ]);
    let mut map = bot_action("map-bot", "map input");
    map["manager_task_id"] = json!("manager-task");
    let script = bot_action("script-bot", "  script input\n");
    let message = json!({"type":"send_message","target":{"type":"current_chief"},"input":"chief input"});
    let agent = json!({"type":"send_message","target":{"type":"agent","agent_id":"exact-agent"},"input":"  agent input\r\n\t "});

    let task_rule = definition("task", true, json!({"type":"startup"}), task);
    let map_rule = definition("map", true, json!({"type":"once","at":"2035-05-09T14:30:00+05:30"}), map);
    let script_rule = definition("script", false, json!({"type":"cron","expression":"5 8 * * 1","time_zone":"Asia/Shanghai"}), script);
    let message_rule = definition("message", true, json!({"type":"startup"}), message);
    let agent_rule = definition("agent", true, json!({"type":"startup"}), agent);
    fixture.definitions(json!([task_rule, map_rule, script_rule, message_rule, agent_rule]));

    assert_eq!(ok(get_over_tcp(backend.addr, API).await)["items"], json!([
        {"index":0,"definition":task_rule,"error":null},
        {"index":1,"definition":map_rule,"error":null},
        {"index":2,"definition":script_rule,"error":null},
        {"index":3,"definition":message_rule,"error":null},
        {"index":4,"definition":agent_rule,"error":null}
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
    let disabled = definition("disabled-invalid", false, json!({"type":"cron","expression":"0 0 * * *","time_zone":"not-a-dock"}), action.clone());
    let mut unknown_field = definition("unknown-field", false, startup.clone(), action.clone());
    unknown_field["action"]["extra"] = json!({"unknown":["still here"]});
    let mut legacy = definition("legacy", true, startup, action);
    legacy["fallbacks"] = json!([]);
    fixture.definitions(json!([first, null, disabled, invalid_duplicate, unknown_field, legacy]));

    assert_eq!(ok(get_over_tcp(backend.addr, API).await)["items"], json!([
        {"index":0,"definition":first,"error":"duplicate-identity"},
        {"index":1,"definition":null,"error":"identity-invalid"},
        {"index":2,"definition":disabled,"error":"expected-iana-time-zone"},
        {"index":3,"definition":invalid_duplicate,"error":"duplicate-identity"},
        {"index":4,"definition":unknown_field,"error":"definition-invalid"},
        {"index":5,"definition":legacy,"error":"definition-invalid"}
    ]));
}

#[tokio::test]
async fn ah19_migration_cannot_make_a_duplicate_action_field_executable() {
    let fixture = Fixture::new();
    fixture.configure_bots(json!({})).await;
    let file = fixture.path().join("meta-data/triggers.json");
    let raw = r#"[{"id":"duplicate","enabled":true,"condition":{"type":"startup"},
        "action":{"type":"call_bot","bot_id":"other-worker","bot_id":"worker","dock_id":"selected",
        "input":"must not run","file_inputs":[],"task_launch":{"harness":"omp","suite":null,"model":"default",
        "thinking":"default","skill":null,"prompt":"","workspaceTarget":"current"}}}]"#;
    fs::write(&file, raw).unwrap();
    let backend = fixture.start().await;
    let list = ok(get_over_tcp(backend.addr, API).await);
    assert_eq!(list["items"][0]["error"], "definition-invalid");
    assert_eq!(fs::read_to_string(file).unwrap(), raw);
    assert!(fixture.host.calls().is_empty());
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
    assert_eq!(ok(get_over_tcp(backend.addr, "/api/agents/history").await)["total"], 0);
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
    let mut empty_agent = original.clone();
    empty_agent["action"]["target"] = json!({"type":"agent","agent_id":" "});
    let mut no_snapshot = original.clone();
    no_snapshot["action"] = bot_action("worker", "not-yet-configured");
    let mut legacy = original.clone();
    legacy["fallbacks"] = json!([]);
    let mut bad_condition = original.clone();
    bad_condition["condition"] = json!({"type":"once","at":"not-a-time"});
    let mut null_name = original.clone();
    null_name["name"] = Value::Null;
    let mut numeric_name = original.clone();
    numeric_name["name"] = json!(42);
    for (candidate, code) in [
        (renamed, "trigger-edit-read-only"),
        (null_name, "definition-invalid"),
        (numeric_name, "definition-invalid"),
        (empty_agent, "agent-id-required"),
        (no_snapshot, "task-launch-required"),
        (legacy, "definition-invalid"),
        (bad_condition, "expected-rfc3339-time"),
    ] {
        let response = save(initial["revision"].clone(), candidate).await;
        assert_eq!(response.status, 400, "{}", response.body);
        assert_eq!(serde_json::from_str::<Value>(&response.body).unwrap()["code"], code);
        assert_eq!(fs::read(&path).unwrap(), baseline);
    }

    let mut toggled = original.clone();
    toggled["enabled"] = json!(true);
    toggled["name"] = json!("每日 \"汇总\"");
    let saved = ok(save(initial["revision"].clone(), toggled.clone()).await);
    assert_eq!(ok(get_over_tcp(backend.addr, API).await), saved);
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
async fn live_delete_can_remove_an_invalid_rule_but_cannot_leave_one_or_reuse_a_stale_index() {
    let fixture = Fixture::new();
    let message = json!({"type":"send_message","target":{"type":"current_chief"},"input":"Keep me"});
    let first = definition("first", false, json!({"type":"startup"}), message.clone());
    let last = definition("last", false, json!({"type":"startup"}), message);
    fixture.definitions(json!([first, null, last]));
    let backend = fixture.start().await;
    let path = fixture.path().join("meta-data/triggers.json");
    let original = fs::read(&path).unwrap();
    let initial = ok(get_over_tcp(backend.addr, API).await);
    let delete = |index: usize| {
        let body = json!({"revision":initial["revision"],"index":index}).to_string();
        async move { request_json_over_tcp(backend.addr, "POST", "/api/triggers/delete", Some(&body)).await }
    };
    for (index, code) in [(3, "trigger-index-invalid"), (0, "identity-invalid")] {
        let response = delete(index).await;
        assert_eq!(response.status, 400, "{}", response.body);
        assert_eq!(serde_json::from_str::<Value>(&response.body).unwrap()["code"], code);
        assert_eq!(fs::read(&path).unwrap(), original);
    }

    let deleted = ok(delete(1).await);
    assert_ne!(deleted["revision"], initial["revision"]);
    assert_eq!(deleted["items"], json!([
        {"index":0,"definition":first,"error":null},
        {"index":1,"definition":last,"error":null}
    ]));
    let stale = delete(1).await;
    assert_eq!(stale.status, 409, "{}", stale.body);
    assert_eq!(serde_json::from_str::<Value>(&stale.body).unwrap()["code"], "trigger-definitions-conflict");
    assert_eq!(ok(get_over_tcp(backend.addr, API).await), deleted);
}

#[tokio::test]
async fn live_create_appends_to_missing_or_empty_documents_and_preserves_existing_rules() {
    for missing in [true, false] {
        let fixture = Fixture::new();
        if !missing { fixture.definitions(json!([])); }
        let backend = fixture.start().await;
        let path = fixture.path().join("meta-data/triggers.json");
        let mut document = ok(get_over_tcp(backend.addr, API).await);
        let mut expected = Vec::new();
        for (id, condition) in [
            ("new-startup", json!({"type":"startup"})),
            ("new-once", json!({"type":"once","at":"2099-12-01T09:00:00Z"})),
            ("new-cron", json!({"type":"cron","expression":"0 9 * * 1","time_zone":"UTC"})),
        ] {
            let rule = definition(id, false, condition,
                json!({"type":"send_message","target":{"type":"current_chief"},"input":"  新规则\n保留空白  "}));
            let body = json!({"revision":document["revision"],"definition":rule}).to_string();
            document = ok(request_json_over_tcp(backend.addr, "POST", "/api/triggers/save", Some(&body)).await);
            expected.push(rule);
            assert_eq!(serde_json::from_slice::<Value>(&fs::read(&path).unwrap()).unwrap(), json!(expected));
            let listed = ok(get_over_tcp(backend.addr, API).await);
            let actual: Vec<_> = listed["items"].as_array().unwrap().iter().map(|item| item["definition"].clone()).collect();
            assert_eq!(actual, expected);
        }
        assert!(fixture.host.calls().is_empty());
    }
}

#[tokio::test]
async fn live_create_rejects_duplicate_stale_and_invalid_rules_without_writing() {
    let fixture = Fixture::new();
    fixture.configure_bots(json!({})).await;
    let message = json!({"type":"send_message","target":{"type":"current_chief"},"input":"Original"});
    let original = definition("existing", false, json!({"type":"startup"}), message);
    fixture.definitions(json!([original]));
    let backend = fixture.start().await;
    let path = fixture.path().join("meta-data/triggers.json");
    let baseline = fs::read(&path).unwrap();
    let document = ok(get_over_tcp(backend.addr, API).await);
    let mut invalid = original.clone();
    invalid["id"] = json!("new-invalid");
    invalid["condition"] = json!({"type":"once","at":"bad time"});
    let mut incomplete = original.clone();
    incomplete["id"] = json!("missing-snapshot");
    incomplete["action"] = bot_action("worker", "must not start");
    let mut legacy = original.clone();
    legacy["id"] = json!("legacy");
    legacy["fallbacks"] = json!([{
        "on":{"domain":"agent","error":"ChiefAbsent"},"action":original["action"]
    }]);
    for (revision, rule, status, code) in [
        (document["revision"].clone(), original.clone(), 400, "duplicate-identity"),
        (json!("stale"), invalid.clone(), 409, "trigger-definitions-conflict"),
        (document["revision"].clone(), invalid, 400, "expected-rfc3339-time"),
        (document["revision"].clone(), incomplete, 400, "task-launch-required"),
        (document["revision"].clone(), legacy, 400, "definition-invalid"),
    ] {
        let body = json!({"revision":revision,"definition":rule}).to_string();
        let response = request_json_over_tcp(backend.addr, "POST", "/api/triggers/save", Some(&body)).await;
        assert_eq!(response.status, status, "{}", response.body);
        assert_eq!(serde_json::from_str::<Value>(&response.body).unwrap()["code"], code);
        assert_eq!(fs::read(&path).unwrap(), baseline);
    }
    assert!(fixture.host.calls().is_empty());
}

#[tokio::test]
async fn live_edit_message_body_preserves_target_and_does_not_dispatch() {
    for target in [json!({"type":"current_chief"}), json!({"type":"agent","agent_id":"fixed-agent"})] {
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
async fn ah19_live_edit_action_validation_checks_live_suite_resources_without_assembling_or_starting() {
    let fixture = Fixture::new();
    let package = crate::common::write_suite(&fixture.path().join("meta-data/suites"), "validation-only", json!({
        "name":"Validation fixture","harness":"omp","extensions":["validation-only.ts"]
    }));
    let extension = package.join("validation-only.ts");
    fs::write(&extension, "// owned validation fixture").unwrap();
    let mcp = package.join("mcp.json");
    fs::write(&mcp, r#"{"mcpServers":{"validator":{"command":"validation-only"}}}"#).unwrap();
    fixture.configure_bots(json!({})).await;
    let backend = fixture.start().await;
    let mut action = bot_action("worker", "DO NOT SUBMIT");
    action["task_launch"] = json!({"harness":"omp","suite":"validation-only","model":"default",
        "thinking":"default","skill":null,"prompt":""});
    let url = "/api/triggers/validate-action";
    let body = json!({"action":action}).to_string();
    assert_eq!(ok(request_json_over_tcp(backend.addr, "POST", url, Some(&body)).await), json!({"valid":true}));

    let mut incomplete = action.clone();
    incomplete["task_launch"].as_object_mut().unwrap().remove("skill");
    let response = crate::common::post_json_over_tcp(backend.addr, url, &json!({"action":incomplete}).to_string()).await;
    assert_eq!(response.status, 400, "{}", response.body);
    assert_eq!(serde_json::from_str::<Value>(&response.body).unwrap()["code"], "definition-invalid");

    action["task_launch"]["sendInitialMessage"] = json!(false);
    action["task_launch"]["skill"] = json!("retired-skill");
    action["file_inputs"] = json!([{"id":"brief","dock_id":"selected","path":"missing.txt"}]);
    let silent = json!({"action":action}).to_string();
    assert_eq!(ok(request_json_over_tcp(backend.addr, "POST", url, Some(&silent)).await), json!({"valid":true}));
    fs::remove_file(extension).unwrap();
    assert_eq!(ok(request_json_over_tcp(backend.addr, "POST", url, Some(&body)).await), json!({"valid":true}));
    fs::write(mcp, r#"{"mcpServers":[]}"#).unwrap();
    assert_eq!(request_json_over_tcp(backend.addr, "POST", url, Some(&silent)).await.status, 400);
    let response = request_json_over_tcp(backend.addr, "POST", url, Some(&body)).await;
    assert_eq!(response.status, 400, "{}", response.body);
    assert!(!fixture.path().join(".data/suites").exists());
    assert!(!fixture.path().join("meta-data/triggers.json").exists());
    assert!(fixture.host.calls().is_empty());
    assert_eq!(ok(get_over_tcp(backend.addr, "/api/agents/history").await)["total"], 0);
}

#[tokio::test]
async fn live_edit_rejects_invalid_launches_in_other_rules_before_writing() {
    let fixture = Fixture::new();
    fixture.configure_bots(json!({})).await;
    let adjustable = definition("first", false, json!({"type":"startup"}), bot_action("worker", "first"));
    let bad = definition("other", false, json!({"type":"startup"}), bot_action("absent", "other"));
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
