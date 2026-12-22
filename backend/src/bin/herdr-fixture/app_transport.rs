//! Scripted public App/core CLI replies for Resume. Separate copies of the
//! executable represent the App layout, its core, and an unselected TUI.

use serde_json::{Value, json};

pub(super) fn intercept(args: &[String]) -> bool {
    let behavior = super::behavior();
    let Some(replies) = behavior.get("app_transport") else { return false; };
    let words: Vec<_> = args.iter().map(String::as_str).collect();
    let (command, data) = match words.as_slice() {
        ["ls"] => ("ls", Value::Null),
        ["status"] => ("status", Value::Null),
        ["do", command, data] => (*command, serde_json::from_str(data).expect("App JSON argument")),
        ["get", terminal, "--json"] => ("get", json!(terminal)),
        ["server", "status", "--json"] => ("server status", Value::Null),
        _ => super::usage(args),
    };
    let mut observation = json!({"kind": command, "argv": args, "data": data, "coreSocket":std::env::var("HC_SOCKET").ok()});
    if command != "tab.new" { super::record("calls.jsonl", observation.clone()); }
    if matches!(command, "server status" | "get") && std::env::var_os("HC_SOCKET").is_none() {
        super::fail("wrong_core", "App terminal operations require an explicit core endpoint");
    }
    let reply = data.as_str().filter(|_| command == "get")
        .and_then(|terminal| replies.get(format!("get:{terminal}")))
        .or_else(|| replies.get(command)).unwrap_or_else(|| super::usage(args));
    if let Some(message) = reply.get("fixture_error").and_then(Value::as_str) {
        super::fail("controlled-failure", message);
    }
    let mut reply = reply.clone();
    let created_path = super::data_dir().join("app-created.json");
    if command == "tab.new" && reply.get("terminal").is_some() {
        let pane = reply.as_object_mut().and_then(|record| record.remove("fixture_pane"))
            .expect("fixture pane for a created terminal");
        let request = super::agent_app::publish_binding(&data, &reply["terminal"]);
        observation["request"] = request;
        let created = json!({"space": reply["space"], "tab": {"id": reply["tab"],
            "terminals":[{"pane":pane, "terminal":reply["terminal"]}]}, "argv":data["argv"], "pid":observation["request"]["bootstrap"]});
        std::fs::write(created_path, created.to_string()).unwrap();
        super::record("calls.jsonl", observation);
    } else if command == "ls" && let Ok(created) = std::fs::read_to_string(created_path) {
        let created: Value = serde_json::from_str(&created).unwrap();
        if let Some(space) = reply["spaces"].as_array_mut().and_then(|spaces| spaces.iter_mut().find(|s| s["id"] == created["space"])) {
            space["tabs"].as_array_mut().unwrap().push(created["tab"].clone());
        }
    }
    if command == "ls" && let Some(spaces) = reply["spaces"].as_array_mut() {
        for space in spaces.iter_mut().filter_map(Value::as_object_mut) { space.entry("machine").or_insert(Value::Null); }
    }
    if command == "server status" && reply.get("pid").is_none() {
        reply["pid"] = json!(43126);
    }
    if command == "get" && let Some(path) = behavior.get("app_launches").and_then(Value::as_str) {
        let created: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        if reply["address"] == created["tab"]["terminals"][0]["terminal"] {
            reply["argv"] = created["argv"].clone();
            reply["pid"] = created["pid"].clone();
            if reply.as_object_mut().unwrap().remove("fixture_wrong_launch").and_then(|value| value.as_bool()) == Some(true) {
                reply["argv"] = json!(["another-launch"]);
            }
        }
    }
    super::output(reply);
    true
}
