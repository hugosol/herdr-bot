#![cfg(windows)]

use axum::{Router, body::{Body, to_bytes}, http::Request};
use serde_json::{Value, json};
use std::{fs, path::{Path, PathBuf}};
use tower::ServiceExt;

struct Fixture {
    router: Router,
    root: Root,
}

struct Root(PathBuf);
impl Drop for Root {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

impl Fixture {
    fn new() -> Self {
        let directory = std::env::temp_dir().join(format!("map-check-{}", crate::agents::new_launch_id()));
        fs::create_dir(&directory).unwrap();
        let root = Root(directory);
        fs::write(root.0.join("setup.toml"), "[core.node.executable]\ntype = 'command'\ncommand = 'node'\n").unwrap();
        let project = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let config = crate::Config::from_toml_at(&format!(r#"core.server.listen_addr = '127.0.0.1:0'
core.roots.project = '{}'
core.roots.data = 'data'
[operations.start]
script = 'unused.cmd'
working_directory = '.'
[operations.stop]
script = 'unused.cmd'
working_directory = '.'
"#, project.display()), &root.0.join("check.toml")).unwrap();
        fs::create_dir_all(&config.scheduler.bot_directory).unwrap();
        fs::create_dir_all(&config.scheduler.map_directory).unwrap();
        let tasks = json!({"tasks":[
            {"id":"worker","name":"Worker","taskType":"normal","harness":"pi","model":"a/b","thinking":"low","prompt":""},
            {"id":"manager","name":"Manager","taskType":"manager","harness":"pi-durable","model":"a/b","thinking":"low","prompt":""}
        ]});
        fs::write(&config.tasks.storage_file, tasks.to_string()).unwrap();
        let fixture = Self { router: crate::app(&config), root };
        fixture.bot("agent", "task_id", "worker");
        fixture
    }

    fn bot(&self, id: &str, kind: &str, target: &str) {
        let bot = json!({"id":id, "name":id, "when":"", "description":"", "input_rule":"", "output_rule":"", (kind):target});
        fs::write(self.root.0.join(format!("meta-data/bots/{id}.json")), bot.to_string()).unwrap();
    }

    fn save(&self, name: &str, definition: Value) {
        fs::write(self.root.0.join("meta-data/workflow-maps").join(name), definition.to_string()).unwrap();
    }

    async fn check(&self, name: &str) -> Value {
        let request = Request::post(format!("/api/scheduler/maps/{name}/check")).body(Body::empty()).unwrap();
        let response = self.router.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), 200);
        serde_json::from_slice(&to_bytes(response.into_body(), 128 * 1024).await.unwrap()).unwrap()
    }
}

fn node(bot: &str) -> Value {
    json!({"title":bot,"bot_id":bot,"input_message":"","dock":"desk","blocked_by":[]})
}

fn child(bot: &str) -> Value {
    let mut call = node(bot);
    call["manager_task_id"] = json!("manager");
    call
}

fn issues(report: &Value) -> &[Value] { report["issues"].as_array().unwrap() }

fn codes(report: &Value) -> Vec<&str> {
    let mut result: Vec<_> = issues(report).iter().map(|i| i["code"].as_str().unwrap()).collect();
    result.sort_unstable();
    result
}

#[tokio::test]
async fn transitive_dependencies_and_shared_reads_are_legal_but_unordered_and_self_reads_are_not() {
    let f = Fixture::new();
    let mut def = json!({"title":"work", "description":"", "variables":[{"id":"draft"}],
        "nodes":{"produce":node("agent"),"review":node("agent"),"a":node("agent"),"b":node("agent")}});
    def["nodes"]["produce"]["outputs"] = json!({"result":"draft"});
    def["nodes"]["review"]["blocked_by"] = json!(["produce"]);
    for id in ["a", "b"] {
        def["nodes"][id]["inputs"] = json!({"source":"draft"});
        def["nodes"][id]["blocked_by"] = json!(["review"]);
    }
    f.save("root.json", def.clone());
    assert_eq!(f.check("root.json").await, json!({"valid":true,"issues":[]}));
    def["nodes"]["a"]["blocked_by"] = json!([]);
    def["nodes"]["produce"]["inputs"] = json!({"source":"draft"});
    f.save("root.json", def);
    let report = f.check("root.json").await;
    assert_eq!(report["valid"], false);
    assert_eq!(codes(&report), ["variable-producer-not-ancestor"; 2]);
    assert_eq!(issues(&report)[0]["nodeId"], "a");
    assert_eq!(issues(&report)[1]["nodeId"], "produce");
    for issue in issues(&report) {
        assert_eq!(issue["variableId"], "draft");
        assert_eq!(issue["inputId"], "source");
        assert_eq!(issue["sources"], json!(["produce"]));
    }
}

#[tokio::test]
async fn independent_errors_survive_cycles_without_blame_on_blocked_descendants() {
    let f = Fixture::new();
    let mut map = json!({"title":"work", "description":"", "variables":[{"id":"dup"},{"id":"dup"},{"id":"lost"},{"id":"x"}],
        "nodes":{"a":node("agent"),"b":node("agent"),"c":node("agent")}});
    map["nodes"]["a"]["blocked_by"] = json!(["b"]);
    map["nodes"]["b"]["blocked_by"] = json!(["a"]);
    map["nodes"]["c"]["blocked_by"] = json!(["b", "absent", "c"]);
    map["nodes"]["a"]["outputs"] = json!({"one":"x"});
    map["nodes"]["b"]["outputs"] = json!({"two":"x"});
    map["nodes"]["c"]["inputs"] = json!({"unknown":"undeclared", "ambiguous":"x"});
    f.save("root.json", map);
    let report = f.check("root.json").await;
    assert_eq!(codes(&report), ["dependency-cycle", "dependency-invalid", "dependency-invalid", "variable-id-duplicate",
        "variable-source-conflict", "variable-source-missing", "variable-undeclared"]);
    let cycle = issues(&report).iter().find(|i| i["code"] == "dependency-cycle").unwrap();
    assert_eq!(cycle["sources"], json!(["a", "b"]));
    assert_eq!(report, f.check("root.json").await);
}

#[tokio::test]
async fn optional_guarantees_are_checked_at_dock_child_and_public_boundaries() {
    let f = Fixture::new();
    f.bot("inner", "map_file", "inner.json");
    f.save("inner.json", json!({"title":"inner","description":"","variables":[{"id":"v"}],
        "inputs":{"doc":{"variable":"v","mode":"text","required":true}},"nodes":{"read":node("agent")}}));
    let mut map = json!({"title":"outer","description":"","variables":[{"id":"v"},{"id":"unused"},{"id":"other","default":{"text":""}}],
        "inputs":{"source":{"variable":"v","mode":"text","required":false},"extra":{"variable":"unused","mode":"file","required":false}},
        "outputs":{"result":"v"},"nodes":{"use":node("agent"),"call":child("inner")}});
    map["nodes"]["use"]["dock"] = json!({"type":"dynamic","input_id":"local"});
    map["nodes"]["use"]["inputs"] = json!({"local":"v"});
    map["nodes"]["call"]["inputs"] = json!({"doc":"v"});
    f.save("root.json", map.clone());
    let report = f.check("root.json").await;
    assert_eq!(codes(&report), ["optional-input-unused", "variable-required-not-guaranteed", "variable-required-not-guaranteed",
        "variable-required-not-guaranteed", "variable-unused"]);
    map["variables"][0]["default"] = json!({"text":""});
    f.save("root.json", map);
    let report = f.check("root.json").await;
    assert_eq!(report["valid"], true);
    assert_eq!(codes(&report), ["optional-input-unused", "variable-unused"]);
    assert!(issues(&report).iter().all(|issue| issue["severity"] == "warning"));
}

#[tokio::test]
async fn traces_renamed_passthroughs_across_nested_calls_and_allows_fresh_sibling_files() {
    let f = Fixture::new();
    f.bot("inner", "map_file", "inner.json");
    f.bot("middle", "map_file", "middle.json");
    let mut inner = json!({"title":"inner","description":"","variables":[{"id":"original"},{"id":"copy"}],
        "inputs":{"draft":{"variable":"original","mode":"text","required":true}},
        "outputs":{"answer":"original","fresh":"copy"},"nodes":{"copy":node("agent")}});
    inner["nodes"]["copy"]["outputs"] = json!({"new":"copy"});
    f.save("inner.json", inner);
    let mut middle = json!({"title":"mid","description":"","variables":[{"id":"source"},{"id":"selected"}],
        "inputs":{"doc":{"variable":"source","mode":"file","required":true}},"outputs":{"result":"selected"},
        "nodes":{"inside":child("inner")}});
    middle["nodes"]["inside"]["inputs"] = json!({"draft":"source"});
    middle["nodes"]["inside"]["outputs"] = json!({"answer":"selected"});
    f.save("middle.json", middle.clone());
    let mut outer = json!({"title":"outer","description":"","variables":[{"id":"in"},{"id":"out1"},{"id":"out2"}],
        "inputs":{"start":{"variable":"in","mode":"file","required":true}},"outputs":{"first":"out1","second":"out2"},
        "nodes":{"one":child("middle"),"two":child("middle")}});
    for (node, id) in [("one", "out1"), ("two", "out2")] {
        outer["nodes"][node]["inputs"] = json!({"doc":"in"});
        outer["nodes"][node]["outputs"] = json!({"result":id});
    }
    f.save("root.json", outer);
    let report = f.check("root.json").await;
    assert_eq!(codes(&report), ["variable-file-alias"; 4]);
    for id in ["one", "two"] {
        assert!(issues(&report).iter().any(|i| i["callChain"] == json!([format!("root.json:{id}"),"middle.json"])));
    }
    middle["nodes"]["inside"]["outputs"] = json!({"fresh":"selected"});
    f.save("middle.json", middle);
    assert_eq!(f.check("root.json").await, json!({"valid":true,"issues":[]}));
}

#[tokio::test]
async fn fixed_locations_alias_but_distinct_docks_and_separate_text_defaults_do_not() {
    let f = Fixture::new();
    let mut def = json!({"title":"files","description":"", "variables":[
        {"id":"a","default":{"path":"docs/source.md","dock_id":"team"}},
        {"id":"b","default":{"path":"docs/source.md","dock_id":"team"}},
        {"id":"c","default":{"text":"same"}}, {"id":"d","default":{"text":"same"}}],
        "outputs":{"first":"a","second":"b","third":"c","last":"d"},"nodes":{"edit":node("agent")}});
    f.save("root.json", def.clone());
    let report = f.check("root.json").await;
    assert_eq!(codes(&report), ["variable-file-alias"]);
    assert_eq!(issues(&report)[0]["sources"].as_array().unwrap().len(), 2);
    def["variables"][1]["default"]["dock_id"] = json!("other");
    f.save("root.json", def.clone());
    assert_eq!(f.check("root.json").await, json!({"valid":true,"issues":[]}));
    def["variables"][0]["default"]["path"] = json!("../source.md");
    def["inputs"] = json!({"bad":{"variable":"d","mode":"file","required":true}});
    f.save("root.json", def);
    assert_eq!(codes(&f.check("root.json").await), ["variable-default-invalid"; 2]);
}

#[tokio::test]
async fn child_ports_and_execution_roles_are_checked_even_with_a_bad_dock() {
    let f = Fixture::new();
    f.bot("inner", "map_file", "inner.json");
    f.bot("wrong", "task_id", "manager");
    f.bot("script", "script", "missing.ts");
    f.save("inner.json", json!({"title":"inner","description":"","variables":[{"id":"x"}],
        "inputs":{"source":{"variable":"x","mode":"file","required":true}},"nodes":{"work":node("agent")}}));
    let mut def = json!({"title":"work","description":"","variables":[{"id":"doc","default":{"text":""}},{"id":"out"}],
        "nodes":{"a":child("inner"),"b":node("wrong"),"c":node("script"),"d":node("agent"),"e":node("agent")}});
    def["nodes"]["a"]["inputs"] = json!({"unknown":"doc"});
    def["nodes"]["a"]["outputs"] = json!({"other":"out"});
    def["nodes"]["a"]["manager_task_id"] = json!("worker");
    def["nodes"]["d"]["dock"] = json!({"type":"dynamic","input_id":"doc"});
    def["nodes"]["d"]["skill_args"] = json!("--option");
    def["nodes"]["e"]["end_node"] = json!(true);
    def["nodes"]["e"]["outputs"] = json!({"invalid":"missing"});
    f.save("root.json", def);
    let report = f.check("root.json").await;
    assert_eq!(codes(&report), ["child-input-mismatch", "child-input-mismatch", "child-output-unknown", "node-dock-input-invalid",
        "node-target-invalid", "node-target-invalid", "node-target-invalid", "node-target-invalid", "node-target-invalid", "variable-undeclared"]);
    assert!(issues(&report).iter().any(|i| i["nodeId"] == "a" && i["taskId"] == "worker"));
    assert!(issues(&report).iter().any(|i| i["nodeId"] == "b" && i["botId"] == "wrong" && i["taskId"] == "manager"));
    assert!(issues(&report).iter().any(|i| i["inputId"] == "source" && i["code"] == "child-input-mismatch"));
}

#[tokio::test]
async fn isolates_unreadable_branches_and_marks_only_actual_recursion() {
    let f = Fixture::new();
    for id in ["root", "nested", "broken", "missing"] { f.bot(id, "map_file", &format!("{id}.json")); }
    f.save("broken.json", json!({"variables":null}));
    f.save("nested.json", json!({"title":"nested","description":"","variables":[],"nodes":{"back":child("root")}}));
    f.save("root.json", json!({"title":"root","description":"","variables":[],"nodes":{
        "a":child("nested"),"b":child("nested"),"c":child("missing"),"d":child("broken")}}));
    let report = f.check("root.json").await;
    assert_eq!(codes(&report), ["child-map-cycle", "child-map-cycle", "map-read-failed", "map-structure-invalid"]);
    assert_eq!(issues(&report)[0]["callChain"], json!(["root.json:a","nested.json:back","root.json"]));
    assert_eq!(issues(&report)[1]["callChain"], json!(["root.json:b","nested.json:back","root.json"]));
    assert_eq!(issues(&report)[2]["file"], "missing.json");
    assert_eq!(issues(&report)[3]["file"], "broken.json");
    assert_eq!(codes(&f.check("broken.json").await), ["map-structure-invalid"]);
    assert_eq!(codes(&f.check("missing.json").await), ["map-read-failed"]);
}
