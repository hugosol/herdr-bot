//! Public App/core CLI stand-in for the launch matrix. The test owns both
//! surfaces; only the actual Rust backend interprets their output.
use super::{behavior, data_dir, fail, flag, output, read_records, record, usage};
use serde_json::{Value, json};

pub(super) fn socket() -> String {
    if cfg!(windows) {
        use std::hash::{Hash, Hasher};
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        data_dir().hash(&mut hash);
        format!(r"\\.\pipe\herdr-core-fixture-{:016x}.sock", hash.finish())
    } else {
        data_dir().join("core.sock").to_string_lossy().into_owned()
    }
}

pub(super) fn publish_binding(launch: &Value, terminal: &Value) -> Value {
    let argv = &launch["argv"];
    let dir = std::path::Path::new(argv[2].as_str().expect("App request directory"));
    let mut request: Value = serde_json::from_slice(&std::fs::read(dir.join("request")).unwrap()).unwrap();
    let behavior = behavior();
    let (bootstrap, pid) = super::holder(true);
    request["pid"] = json!(pid);
    request["bootstrap"] = json!(bootstrap);
    if !flag(&behavior, "missing_app_binding") {
        let nonce = if flag(&behavior, "wrong_app_binding_nonce") { json!("another-launch") } else { argv[3].clone() };
        let terminal = if flag(&behavior, "wrong_app_binding_terminal") { json!("t9x") } else { terminal.clone() };
        std::fs::write(dir.join("binding"), json!({
            "nonce": nonce,
            "origin": {"HC_TERMINAL_ID": terminal, "HC_TERMINAL_SOCKET": socket()},
            "bootstrap": bootstrap, "parent": std::process::id(), "pid": pid, "cwd": launch["folder"]
        }).to_string()).unwrap();
    }
    request
}

pub(super) fn require_bound_core() {
    if std::env::var("HC_SOCKET").ok().as_deref() != Some(socket().as_str()) {
        fail("wrong_core", "fixture core requires the actual launch endpoint");
    }
}

pub(super) fn dispatch(args: &[String]) {
    const CURRENT: &str = "space-current";
    const DEFAULT: &str = "space-default";
    let tabs = || read_records("app-tabs.jsonl");
    let removed = || read_records("app-removed-tabs.jsonl");
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["ls"] => {
            if flag(&behavior(), "fail_app_ls") { fail("inventory_refused", "controlled App inventory failure"); }
            let tabs = tabs();
            let removed = removed();
            if let Some(mut spaces) = behavior().get("app_spaces").and_then(Value::as_array).cloned() {
                for space in &mut spaces {
                    space.as_object_mut().unwrap().entry("machine").or_insert(Value::Null);
                    let id = space["id"].clone();
                    if let Some(existing) = space.get_mut("tabs").and_then(Value::as_array_mut) {
                        existing.extend(tabs.iter().filter(|tab| tab["space"] == id)
                            .map(|tab| json!({"id":tab["tab"],"terminals":[{"pane":tab["pane"],"terminal":tab["terminal"]}]})));
                    }
                }
                output(json!({"spaces":spaces}));
                return;
            }
            let spaces = [(CURRENT, "alpha"), (DEFAULT, "bot-playground")].into_iter().filter_map(|(id, name)| {
                let selected = tabs.iter().filter(|t| t["space"] == id && !removed.iter().any(|closed| closed["tab"] == t["tab"]))
                    .map(|t| json!({"id":t["tab"],"terminals":[{"pane":t["pane"],"terminal":t["terminal"]}]}))
                    .collect::<Vec<_>>();
                (!selected.is_empty() || !removed.iter().any(|row| row["space"] == id && row["spaceRemoved"] == true))
                    .then(|| json!({"id":id,"name":name,"tabs":selected,"machine":null}))
            }).collect::<Vec<_>>();
            output(json!({"spaces":spaces}));
        }
        ["do", "tab.close", raw] => {
            let request: Value = serde_json::from_str(raw).unwrap();
            let removed = removed();
            let mut tabs = tabs();
            tabs.retain(|tab| !removed.iter().any(|row| row["tab"] == tab["tab"]));
            let Some(tab) = tabs.iter().find(|t| t["tab"] == request["id"]) else { fail("missing_tab", "no such App Tab") };
            record("calls.jsonl", json!({"kind":"app_tab_close","request":request,"terminal":tab["terminal"]}));
            if flag(&behavior(), "fail_app_tab_close") {
                output(json!({"error":"controlled App close refused"}));
                return;
            }
            let last = tabs.iter().filter(|t| t["space"] == tab["space"]).count() == 1;
            if last && request["confirmed"] != true {
                fail("confirmation_required", "space.close ends its terminals: pass confirmed: true");
            }
            record("app-removed-tabs.jsonl", json!({"tab":tab["tab"],"space":tab["space"],"spaceRemoved":last}));
            record("app-close-receipts.jsonl", json!({"tab":tab["tab"],"terminal":tab["terminal"]}));
            output(json!({"ok":true}));
        }
        ["server", "status", "--json"] => {
            require_bound_core();
            let id = if flag(&behavior(), "change_app_core") { "other-core" } else { "fixture-core" };
            output(json!({"core":{"id":id},"pid":43126}));
        }
        ["do", "pane.focus", raw] => {
            let request: Value = serde_json::from_str(raw).unwrap();
            let tab = tabs().into_iter().find(|t| t["pane"] == request["pane"]).unwrap();
            std::fs::write(data_dir().join("app-focused.json"), tab.to_string()).unwrap();
            output(json!({"ok":true}));
        }
        ["status"] => {
            let tab: Value = serde_json::from_slice(&std::fs::read(data_dir().join("app-focused.json")).unwrap()).unwrap();
            let pane = if super::flag(&super::behavior(), "unconfirmed_focus") { json!("wrong-pane") } else { tab["pane"].clone() };
            output(json!({"space":tab["space"],"tab":tab["tab"],"focused_pane":pane}));
        }
        ["do", "tab.new", raw] => {
            let launch: Value = serde_json::from_str(raw).unwrap();
            let n = tabs().len() + 1;
            let mut tab = json!({"space":launch["space"],"tab":format!("tab-{n}"),"pane":format!("pane-{n}"),
                "terminal":behavior().get("app_terminal").cloned().unwrap_or_else(|| json!(format!("t{n}"))),"options":launch});
            tab["request"] = publish_binding(&launch, &tab["terminal"]);
            record("app-tabs.jsonl", tab.clone());
            record("app-started.jsonl", json!({"terminal":tab["terminal"],"pid":tab["request"]["pid"]}));
            if flag(&behavior(), "lose_app_tab_reply") {
                std::process::exit(1);
            }
            output(tab);
        }
        ["get", terminal, "--json"] => {
            require_bound_core();
            if flag(&behavior(), "fail_app_core_get") {
                fail("core_get_failed", "controlled core observation failure");
            }
            if *terminal == "t-unrelated" && data_dir().join("app-unrelated-terminal").is_file() {
                output(json!({"address":terminal,"state":"live","pid":43128}));
                return;
            }
            let tab = tabs().into_iter().find(|t| t["terminal"] == *terminal).unwrap();
            let exiting = data_dir().join("app-release-terminal-exit").is_file()
                && read_records("app-close-receipts.jsonl").iter().any(|receipt| receipt["terminal"] == *terminal);
            if exiting {
                output(json!({"address":terminal,"state":"dead","reason":"killed"}));
            } else {
                output(json!({"address":terminal,"labels":{"herdr.space":tab["space"],"herdr.tab":tab["tab"]},
                    "argv":tab["options"]["argv"],"cwd":tab["options"]["folder"],"state":"live","pid":tab["request"]["bootstrap"]}));
            }
        }
        ["send", ..] => super::reject_terminal_input("core_send"),
        _ => usage(args),
    }
}

pub(super) fn selected() -> bool { data_dir().join("agent-app-mode").is_file() }
