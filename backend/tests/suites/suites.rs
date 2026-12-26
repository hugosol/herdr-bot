//! Public Suite package API and the editable bytes in a deployment directory.
#[path = "../common/mod.rs"]
mod common;

use common::{TempDir, TestServer, request_json_over_tcp, write_suite};
use serde_json::{Value, json};
use std::{fs, path::Path};

fn config(root: &TempDir) -> pi_argonauts::Config {
    let mut config = common::config(Path::new("unused.bat"), root.path());
    config.suites.directory = root.path().join("portable packages");
    config.tasks.storage_file = root.path().join("tasks.json");
    config
}

async fn api(server: &TestServer, method: &str, path: &str, body: Option<Value>, status: u16) -> Value {
    let payload = body.map(|value| value.to_string());
    let reply = request_json_over_tcp(server.addr(), method, path, payload.as_deref()).await;
    assert_eq!(reply.status, status, "{method} {path}: {}", reply.body);
    serde_json::from_str(&reply.body).unwrap()
}

async fn get(server: &TestServer, path: &str) -> Value {
    api(server, "GET", path, None, 200).await
}

fn definition(id: &str, value: Value, hash: &Value) -> Value {
    json!({"id":id, "files":{"suite.json":{"text":value.to_string(), "hash":hash}}})
}

#[tokio::test]
async fn malformed_packages_are_isolated_and_raw_text_can_be_repaired_without_migration() {
    let root = TempDir::new("isolated Suite packages");
    let config = config(&root);
    let directory = &config.suites.directory;
    let good = write_suite(directory, "Good_1", json!({"name":"Tools", "harness":"omp"}));
    let mcp = r#"{"mcpServers":{"private":{"command":"sensitive-program"}}}"#;
    fs::write(good.join("mcp.json"), mcp).unwrap();
    let broken = directory.join("broken");
    fs::create_dir(&broken).unwrap();
    let damaged = "{\r\n  \"name\":\"待修复\", BROKEN\r\n";
    fs::write(broken.join("suite.json"), damaged).unwrap();
    let native = write_suite(directory, "bad-native", json!({"name":"Tools", "harness":"omp"}));
    fs::write(native.join("dap.json"), "{not valid JSON").unwrap();
    let unreadable = write_suite(directory, "invalid-utf8", json!({"name":"Tools", "harness":"omp"}));
    fs::write(unreadable.join("mcp.json"), [0xff, 0xfe]).unwrap();
    fs::create_dir(directory.join("assets")).unwrap();
    fs::write(directory.join("assets/lsp.json"), "not a package").unwrap();
    fs::write(directory.join("suites.json"), "not a catalog").unwrap();
    let server = TestServer::start(&config).await;
    let list = get(&server, "/api/suites").await;
    let valid = json!([{"id":"Good_1","name":"Tools","harness":"omp","skills":[],"extensions":[]}]);
    assert_eq!(list["suites"], valid);
    assert_eq!(list["nativeNames"], json!({"Good_1":{"mcp":["private"]}}));
    let errors = list["errors"].as_array().unwrap();
    assert_eq!(errors.len(), 3, "{list}");
    for (id, file) in [("broken", "suite.json"), ("bad-native", "dap.json"), ("invalid-utf8", "mcp.json")] {
        let error = errors.iter().find(|error| error["id"] == id).unwrap();
        assert!(error["message"].as_str().unwrap().contains(file), "{error}");
    }
    let tasks = get(&server, "/api/tasks").await;
    assert_eq!(tasks["options"]["suites"], valid);
    assert!(tasks["options"].get("mcp").is_none());
    assert!(tasks["options"].get("nativeNames").is_none());
    for key in ["mcp", "lsp", "dap", "extensions"] {
        assert!(list.get(key).is_none(), "{list}");
    }
    assert!(!tasks.to_string().contains("sensitive-program"));
    assert!(!list.to_string().contains("sensitive-program"));
    let raw = get(&server, "/api/suites/broken").await;
    assert_eq!(raw["id"], "broken");
    assert_eq!(raw["files"]["suite.json"]["text"], damaged);
    assert!(raw["files"]["suite.json"]["hash"].is_string());
    assert_eq!(fs::read_to_string(directory.join("suites.json")).unwrap(), "not a catalog");
    assert_eq!(fs::read(unreadable.join("mcp.json")).unwrap(), [0xff, 0xfe]);
    assert!(!config.suites.generated_directory.exists());
    let repair = definition("broken", json!({"name":"Tools","harness":"pi","codemode":"only"}), &raw["files"]["suite.json"]["hash"]);
    let repaired = api(&server, "PUT", "/api/suites/broken", Some(repair), 200).await;
    assert!(repaired["suites"].as_array().unwrap().contains(&json!({
        "id":"broken","name":"Tools","harness":"pi","codemode":"only","skills":[],"extensions":[],"prompts":[]
    })));
    let raw = get(&server, "/api/suites/bad-native").await;
    assert_eq!(raw["files"]["dap.json"]["text"], "{not valid JSON");
    let remove = json!({"id":"bad-native", "files":{"dap.json":{"hash":raw["files"]["dap.json"]["hash"], "text":""}}});
    let repaired = api(&server, "PUT", "/api/suites/bad-native", Some(remove), 200).await;
    assert_eq!(repaired["errors"].as_array().unwrap().len(), 1);
    assert_eq!(repaired["errors"][0]["id"], "invalid-utf8");
    assert!(!native.join("dap.json").exists());
    assert_eq!(fs::read_to_string(good.join("mcp.json")).unwrap(), mcp);
}

#[tokio::test]
async fn setup_returns_only_existing_setup_text_and_requires_a_suite() {
    let root = TempDir::new("Suite setup documents");
    let config = config(&root);
    let server = TestServer::start(&config).await;
    let package = write_suite(&config.suites.directory, "tools", json!({"name":"Tools", "harness":"omp"}));
    let path = "/api/suites/tools/setup";
    fs::write(package.join("private.md"), "not a setup file").unwrap();
    let editor = get(&server, "/api/suites/tools").await;
    assert_eq!(get(&server, path).await, json!({"files":{}}));
    assert!(!package.join("setup.toml").exists());
    assert!(!package.join("setup.md").exists());

    fs::write(package.join("setup.toml"), "").unwrap();
    assert_eq!(get(&server, path).await, json!({"files":{"setup.toml":""}}));
    let toml = "# 待修复\r\n[broken\r\n";
    let markdown = "初始化  \r\n\t保留缩进\r\n";
    fs::write(package.join("setup.toml"), toml).unwrap();
    fs::write(package.join("setup.md"), markdown).unwrap();
    assert_eq!(get(&server, path).await, json!({"files":{"setup.toml":toml,"setup.md":markdown}}));
    assert_eq!(get(&server, "/api/suites/tools").await, editor);

    fs::remove_file(package.join("suite.json")).unwrap();
    api(&server, "GET", path, None, 404).await;
    api(&server, "GET", "/api/suites/bad.id/setup", None, 400).await;
}

#[tokio::test]
async fn package_edits_preserve_raw_native_bytes_and_delete_only_managed_files() {
    let root = TempDir::new("raw native documents");
    let config = config(&root);
    let server = TestServer::start(&config).await;
    let suite = "{\n  \"name\": \"调试\", \"harness\": \"omp\"\n}\n";
    let mcp = "{\r\n  \"mcpServers\": {\"tool\": {\"command\": \"my-tool\"}}, \"extra\": 1\r\n}\r\n";
    let lsp = r#"{ "servers": {"rust": {"future": [1,2]}}, "more": true }"#;
    let dap = r#"{"adapters":{"rust":{"command":"./debug","native":{"extra":true}}}}"#;
    let payload = json!({"id":"tools", "files":{
        "suite.json":{"text":suite,"hash":null}, "mcp.json":{"text":mcp,"hash":null},
        "lsp.json":{"text":lsp,"hash":null}, "dap.json":{"text":dap,"hash":null}
    }});
    let list = api(&server, "POST", "/api/suites", Some(payload.clone()), 200).await;
    assert_eq!(list, get(&server, "/api/suites").await);
    assert_eq!(list["nativeNames"], json!({"tools":{"mcp":["tool"],"lsp":["rust"],"dap":["rust"]}}));
    assert_eq!(list["suites"], json!([{"id":"tools","name":"调试","harness":"omp","skills":[],"extensions":[]}]));
    assert_eq!(list["errors"], json!([]));
    api(&server, "POST", "/api/suites", Some(payload), 409).await;
    let path = "/api/suites/tools";
    let package = config.suites.directory.join("tools");
    fs::create_dir(package.join("skills")).unwrap();
    fs::write(package.join("skills/SKILL.md"), "owned by user").unwrap();
    fs::write(package.join("private.json"), "unmanaged").unwrap();
    let raw = get(&server, path).await;
    assert_eq!(raw["files"].as_object().unwrap().len(), 4);
    for (file, text) in [("suite.json", suite), ("mcp.json", mcp), ("lsp.json", lsp), ("dap.json", dap)] {
        assert_eq!(raw["files"][file]["text"], text);
        assert!(raw["files"][file]["hash"].is_string());
        assert_eq!(fs::read_to_string(package.join(file)).unwrap(), text);
    }
    let update = json!({"id":"tools", "files":{"lsp.json":{"text":"", "hash":raw["files"]["lsp.json"]["hash"]}}});
    let removed = api(&server, "PUT", path, Some(update), 200).await;
    assert_eq!(removed["nativeNames"], json!({"tools":{"mcp":["tool"],"dap":["rust"]}}));
    assert!(!package.join("lsp.json").exists());
    assert!(get(&server, path).await["files"].get("lsp.json").is_none());
    let edited = "{ \"servers\": {}, \"extra\": \"新配置\" }\n";
    let add = json!({"id":"tools", "files":{"lsp.json":{"text":edited,"hash":null}}});
    let empty = api(&server, "PUT", path, Some(add), 200).await;
    assert_eq!(empty["nativeNames"], removed["nativeNames"]);
    assert_eq!(fs::read_to_string(package.join("lsp.json")).unwrap(), edited);
    assert_eq!(fs::read_to_string(package.join("suite.json")).unwrap(), suite);
    assert_eq!(fs::read_to_string(package.join("mcp.json")).unwrap(), mcp);
    assert_eq!(fs::read_to_string(package.join("dap.json")).unwrap(), dap);
    for file in ["tasks.json", "setup.toml", "setup.md"] {
        assert!(!package.join(file).exists(), "created {file} without a declaration");
    }
    fs::write(package.join("tasks.json"), r#"{"tasks":[]}"#).unwrap();
    fs::write(package.join("setup.toml"), "[features.debug.config]\nfeatures.suite.dap.debug = '/*unset*/'\n").unwrap();
    fs::write(package.join("setup.md"), "Install the debugger.").unwrap();
    let preview = get(&server, "/api/suites/tools/removal").await;
    assert_eq!(preview["removed"], json!([]));
    assert_eq!(preview["retained"], json!([]));
    assert_eq!(preview["unreadable"], json!([]));
    let revision = preview["revision"].as_str().unwrap();
    assert!(!revision.is_empty());
    api(&server, "DELETE", path, None, 400).await;
    api(&server, "DELETE", path, Some(json!({})), 400).await;
    assert_eq!(fs::read_to_string(package.join("suite.json")).unwrap(), suite);
    let deleted = api(&server, "DELETE", path, Some(json!({"revision":revision})), 200).await;
    assert_eq!(deleted["suites"], json!([]));
    assert_eq!(deleted["errors"], json!([]));
    assert_eq!(deleted["fixedExtensions"], list["fixedExtensions"]);
    assert!(deleted.get("nativeNames").is_none());
    api(&server, "GET", path, None, 404).await;
    for file in ["suite.json", "mcp.json", "lsp.json", "dap.json", "tasks.json", "setup.toml", "setup.md"] {
        assert!(!package.join(file).exists());
    }
    assert_eq!(fs::read_to_string(package.join("private.json")).unwrap(), "unmanaged");
    assert_eq!(fs::read_to_string(package.join("skills/SKILL.md")).unwrap(), "owned by user");
}

#[tokio::test]
async fn removal_rejects_non_regular_managed_paths_before_deleting_any_files() {
    let root = TempDir::new("protected Suite files");
    let config = config(&root);
    let server = TestServer::start(&config).await;
    for (index, blocked) in ["tasks.json", "setup.toml", "setup.md"].iter().enumerate() {
        let id = format!("protected-{index}");
        let package = write_suite(&config.suites.directory, &id, json!({"name":"Protected", "harness":"omp"}));
        let definition = fs::read(package.join("suite.json")).unwrap();
        let mcp = r#"{"mcpServers":{}}"#;
        fs::write(package.join("mcp.json"), mcp).unwrap();
        let path = format!("/api/suites/{id}");
        let preview = get(&server, &format!("{path}/removal")).await;
        let dir = package.join(blocked);
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("keep"), "private").unwrap();
        if *blocked != "tasks.json" {
            let error = api(&server, "GET", &format!("{path}/setup"), None, 400).await;
            assert_eq!(error["code"], "invalid-suite");
        }
        let deletion = json!({"revision":preview["revision"].as_str().unwrap()});
        let error = api(&server, "DELETE", &path, Some(deletion), 400).await;
        assert_eq!(error["code"], "invalid-suite");
        assert_eq!(fs::read(package.join("suite.json")).unwrap(), definition);
        assert_eq!(fs::read_to_string(package.join("mcp.json")).unwrap(), mcp);
        assert_eq!(fs::read_to_string(dir.join("keep")).unwrap(), "private");
    }
}

#[tokio::test]
async fn file_hashes_detect_stale_edits_before_any_write_and_allow_independent_changes() {
    let root = TempDir::new("per file Suite conflicts");
    let config = config(&root);
    let package = write_suite(&config.suites.directory, "a", json!({"harness":"omp","name":"One"}));
    let server = TestServer::start(&config).await;
    let path = "/api/suites/a";
    let original = get(&server, path).await;
    let rename = definition("a", json!({"harness":"omp","name":"Two"}), &original["files"]["suite.json"]["hash"]);
    let add = json!({"id":"a", "files":{"mcp.json":{"text":"{\"mcpServers\":{}}", "hash":null}}});
    let (first, second) = tokio::join!(
        api(&server, "PUT", path, Some(rename.clone()), 200),
        api(&server, "PUT", path, Some(add.clone()), 200)
    );
    assert_eq!(first["suites"][0]["name"], "Two");
    assert_eq!(second["errors"], json!([]));
    let latest = get(&server, path).await;
    assert_eq!(latest["files"]["suite.json"]["text"], rename["files"]["suite.json"]["text"]);
    assert_eq!(latest["files"]["mcp.json"]["text"], add["files"]["mcp.json"]["text"]);
    let mut batch = definition("a", json!({"harness":"omp","name":"Never saved"}), &latest["files"]["suite.json"]["hash"]);
    batch["files"]["mcp.json"] = json!({"text":"", "hash":latest["files"]["mcp.json"]["hash"]});
    batch["files"]["dap.json"] = json!({"text":"{\"adapters\":{}}", "hash":null});
    // A whitespace-only change is still an external edit to raw bytes.
    fs::write(package.join("mcp.json"), "{\"mcpServers\":{}}\n").unwrap();
    let external = get(&server, path).await;
    assert_ne!(external["files"]["mcp.json"]["hash"], latest["files"]["mcp.json"]["hash"]);
    let missing_hash = json!({"id":"a","files":{"lsp.json":{"text":"{\"servers\":{}}"}}});
    api(&server, "PUT", path, Some(missing_hash), 400).await;
    assert_eq!(get(&server, path).await, external);
    for draft in [rename, add, batch] {
        let conflict = api(&server, "PUT", path, Some(draft), 409).await;
        assert_eq!(conflict["code"], "suite-conflict");
        assert!(!conflict["message"].as_str().unwrap().is_empty());
        assert_eq!(get(&server, path).await, external);
    }
    let mut overwrite = definition("a", json!({"harness":"omp","name":"Three"}), &latest["files"]["suite.json"]["hash"]);
    overwrite["files"]["mcp.json"] = external["files"]["mcp.json"].clone();
    fs::remove_file(package.join("mcp.json")).unwrap();
    api(&server, "PUT", path, Some(overwrite), 409).await;
    assert!(!package.join("mcp.json").exists());
    assert_eq!(get(&server, path).await["files"]["suite.json"], latest["files"]["suite.json"]);
}

#[tokio::test]
async fn same_version_concurrent_edits_have_one_winner() {
    let root = TempDir::new("concurrent Suite saves");
    let config = config(&root);
    write_suite(&config.suites.directory, "a", json!({"harness":"omp","name":"Original"}));
    let server = TestServer::start(&config).await;
    let path = "/api/suites/a";
    let saved = get(&server, path).await;
    let edit = |name: &str| definition("a", json!({"harness":"omp","name":name}), &saved["files"]["suite.json"]["hash"]).to_string();
    let a = edit("First");
    let b = edit("Second");
    let (left, right) = tokio::join!(
        request_json_over_tcp(server.addr(), "PUT", path, Some(&a)),
        request_json_over_tcp(server.addr(), "PUT", path, Some(&b))
    );
    let winner = match (left.status, right.status) {
        (200, 409) => "First",
        (409, 200) => "Second",
        _ => panic!("{left:?} {right:?}"),
    };
    assert_eq!(get(&server, "/api/suites").await["suites"][0]["name"], winner);
}

#[tokio::test]
async fn suite_ids_are_harness_independent_but_validated_on_reads_and_writes() {
    let root = TempDir::new("Suite identifier boundaries");
    let config = config(&root);
    let server = TestServer::start(&config).await;
    assert_eq!(get(&server, "/api/suites").await["suites"], json!([]));
    assert!(!config.suites.directory.exists());
    let omp = json!({"name":"Shared","harness":"omp"});
    let pi = json!({"name":"Shared","harness":"pi","codemode":"only"});
    for id in ["", " ", "../escape", "folder/name", "folder\\name", "tools.name", "工具"] {
        api(&server, "POST", "/api/suites", Some(definition(id, omp.clone(), &Value::Null)), 400).await;
    }
    assert!(!root.path().join("escape").exists());
    for (id, value) in [("Plain_1-pi", &omp), ("other-omp", &pi)] {
        let create = definition(id, value.clone(), &Value::Null);
        let list = api(&server, "POST", "/api/suites", Some(create), 200).await;
        let suite = list["suites"].as_array().unwrap().iter().find(|s| s["id"] == id).unwrap();
        assert_eq!(suite["name"], "Shared");
        assert_eq!(suite["harness"], value["harness"]);
    }
    let path = "/api/suites/Plain_1-pi";
    let before = get(&server, path).await;
    let hash = &before["files"]["suite.json"]["hash"];
    for draft in [definition("other-omp", omp, hash), definition("Plain_1-pi", pi, hash)] {
        api(&server, "PUT", path, Some(draft), 400).await;
    }
    assert_eq!(get(&server, path).await, before);
    let mut escape = json!({"id":"Plain_1-pi", "files":{}});
    for file in ["../suite.json", "other.txt", "private.json", "sub/suite.json", "setup.toml", "setup.md"] {
        escape["files"] = json!({(file):{"text":"{}","hash":null}});
        api(&server, "PUT", path, Some(escape.clone()), 400).await;
    }
    assert!(!config.suites.directory.join("suite.json").exists());
    assert_eq!(get(&server, path).await, before);
}

#[tokio::test]
async fn suite_rejects_wrong_harness_fields_and_legacy_wire_shape() {
    let root = TempDir::new("strict portable definitions");
    let config = config(&root);
    let server = TestServer::start(&config).await;
    let omp = json!({"name":"Tools","harness":"omp", "skills":["individual skill", "set"]});
    let pi = json!({"name":"Tools","harness":"pi","codemode":"only", "skills":["a/b"], "prompts":["template.md"]});
    for (id, value) in [("omp", &omp), ("pi", &pi)] {
        let list = api(&server, "POST", "/api/suites", Some(definition(id, value.clone(), &Value::Null)), 200).await;
        let saved = list["suites"].as_array().unwrap().iter().find(|s| s["id"] == id).unwrap();
        assert_eq!(saved["skills"], value["skills"]);
        assert_eq!(saved["prompts"], value["prompts"]);
    }
    let mut missing = pi.clone();
    missing.as_object_mut().unwrap().remove("codemode");
    let mut invalid = vec![("pi", missing)];
    for (id, key, value) in [
        ("omp", "name", json!(" \t")), ("omp", "id", json!("omp")), ("omp", "harness", json!("other")),
        ("omp", "skills", json!([{"kind":"skill", "path":"file"}])), ("pi", "skills", json!([""])),
        ("pi", "skills", json!({"pi":[]})), ("omp", "extensions", json!([42])),
        ("omp", "prompts", json!([])), ("omp", "codemode", json!("on")),
        ("pi", "codemode", json!(null)), ("pi", "codemode", json!("off")), ("pi", "codemode", json!(false)),
        ("pi", "prompts", json!([{}])), ("pi", "lsp", json!([])), ("omp", "dap", json!([])),
        ("omp", "mcp", json!(["central"])), ("omp", "harnesses", json!(["omp"])),
    ] {
        let mut draft = if id == "omp" { omp.clone() } else { pi.clone() };
        draft[key] = value;
        invalid.push((id, draft));
    }
    for (id, draft) in invalid {
        let path = format!("/api/suites/{id}");
        let before = get(&server, &path).await;
        let update = definition(id, draft.clone(), &before["files"]["suite.json"]["hash"]);
        let create = definition("invalid", draft, &Value::Null);
        for (method, url, payload) in [("POST", "/api/suites", create), ("PUT", path.as_str(), update)] {
            let error = api(&server, method, url, Some(payload), 400).await;
            assert_eq!(error["code"], "invalid-suite");
        }
        assert_eq!(get(&server, &path).await, before);
    }
    assert!(!config.suites.directory.join("invalid/suite.json").exists());
    let before = get(&server, "/api/suites/pi").await;
    let mut on = pi;
    on["codemode"] = json!("on");
    let update = definition("pi", on, &before["files"]["suite.json"]["hash"]);
    let list = api(&server, "PUT", "/api/suites/pi", Some(update), 200).await;
    assert!(list["suites"].as_array().unwrap().iter().any(|s| s["id"] == "pi" && s["codemode"] == "on"));
}

#[tokio::test]
async fn invalid_native_documents_do_not_publish_a_partial_package() {
    let root = TempDir::new("native document types");
    let config = config(&root);
    let server = TestServer::start(&config).await;
    for (harness, file, text) in [
        ("omp", "mcp.json", "{"), ("pi", "mcp.json", "{}"),
        ("omp", "mcp.json", r#"{"mcpServers":{"tool":null}}"#),
        ("omp", "lsp.json", r#"{"servers":[{}]}"#), ("omp", "dap.json", r#"{"adapters":{"a":false}}"#),
        ("pi", "lsp.json", r#"{"servers":{}}"#), ("pi", "dap.json", r#"{"adapters":{}}"#),
    ] {
        let mut suite = json!({"name":"Tools","harness":harness});
        if harness == "pi" { suite["codemode"] = json!("on"); }
        let mut payload = definition("invalid", suite, &Value::Null);
        payload["files"][file] = json!({"text":text, "hash":null});
        api(&server, "POST", "/api/suites", Some(payload), 400).await;
        let package = config.suites.directory.join("invalid");
        assert!(!package.join(file).exists());
        assert!(!package.join("suite.json").exists());
    }
    let package = write_suite(&config.suites.directory, "tools", json!({"name":"Keep","harness":"omp"}));
    let before = get(&server, "/api/suites/tools").await;
    let mut draft = definition("tools", json!({"name":"Discard","harness":"omp"}), &before["files"]["suite.json"]["hash"]);
    draft["files"]["mcp.json"] = json!({"text":"not JSON", "hash":null});
    api(&server, "PUT", "/api/suites/tools", Some(draft), 400).await;
    assert_eq!(get(&server, "/api/suites/tools").await, before);
    assert!(!package.join("mcp.json").exists());
    let remove = json!({"id":"tools", "files":{"suite.json":{"text":"", "hash":before["files"]["suite.json"]["hash"]}}});
    api(&server, "PUT", "/api/suites/tools", Some(remove), 400).await;
    assert_eq!(get(&server, "/api/suites/tools").await, before);
}

#[tokio::test]
async fn native_file_edits_require_same_host() {
    let root = TempDir::new("Suite mutation origin");
    let config = config(&root);
    let server = TestServer::start(&config).await;
    let create = definition("tools", json!({"name":"Tools","harness":"omp"}), &Value::Null).to_string();
    let edit = json!({"id":"tools","files":{"mcp.json":{"text":"{\"mcpServers\":{}}","hash":null}}}).to_string();
    let origin = format!("http://{}", server.addr());
    for (method, path, body, file) in [("POST", "/api/suites", create, "suite.json"), ("PUT", "/api/suites/tools", edit, "mcp.json")] {
        let request = |host| common::request_json_with_origin(server.addr(), method, path, Some(&body), Some(host));
        let rejected = request("http://foreign.example").await;
        assert_eq!(rejected.status, 403, "{}", rejected.body);
        let file = config.suites.directory.join("tools").join(file);
        assert!(!file.exists());
        let accepted = request(&origin).await;
        assert_eq!(accepted.status, 200, "{}", accepted.body);
        assert!(file.is_file());
    }
}

#[tokio::test]
async fn check_reports_only_saved_declared_paths_and_never_generates_or_rewrites_files() {
    let root = TempDir::new("Suite path checks");
    let config = config(&root);
    let package = write_suite(&config.suites.directory, "checked", json!({
        "name":"Checks", "harness":"pi", "codemode":"on", "skills":["existing", "missing-skills"],
        "extensions":["missing-extension.ts"], "prompts":["missing-template.md"]
    }));
    fs::create_dir_all(package.join("existing/broken/SKILL.md")).unwrap();
    write_suite(&config.suites.directory, "unrelated", json!({"name":"Other","harness":"omp","skills":["other-missing"]}));
    let server = TestServer::start(&config).await;
    let path = "/api/suites/checked/check";
    let before = get(&server, "/api/suites/checked").await;
    api(&server, "POST", path, Some(json!({"files":{}})), 400).await;
    let result = api(&server, "POST", path, None, 200).await;
    let warnings = result["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 3, "{result}");
    for missing in ["missing-skills", "missing-extension.ts", "missing-template.md"] {
        assert!(warnings.iter().any(|warning| warning.as_str().unwrap().contains(missing)), "{result}");
    }
    assert_eq!(get(&server, "/api/suites/checked").await, before);
    fs::create_dir(package.join("missing-skills")).unwrap();
    fs::write(package.join("missing-extension.ts"), "").unwrap();
    fs::write(package.join("missing-template.md"), "").unwrap();
    assert_eq!(api(&server, "POST", path, None, 200).await, json!({"warnings":[]}));
    assert!(!config.suites.generated_directory.exists());
    assert_eq!(get(&server, "/api/suites/checked").await, before);
}

#[tokio::test]
async fn cwd_skills_are_unbound_during_checks_and_do_not_define_a_machine_root() {
    let root = TempDir::new("Suite cwd scope");
    let config = config(&root);
    let entry = "${cwd}/project";
    let package = write_suite(&config.suites.directory, "checked", json!({
        "name":"Checks", "harness":"pi", "codemode":"on", "skills":[entry, "${cwd}", "${cwd}bad"],
        "extensions":[entry], "prompts":[entry]
    }));
    fs::write(package.join("mcp.json"), json!({"mcpServers":{"tool":{"cwd":entry,"args":[entry]}}}).to_string()).unwrap();
    let roots = root.path().join("roots.toml");
    fs::write(&roots, format!("[core.roots]\nproject = '{entry}'\n")).unwrap();
    let roots = pi_argonauts::paths::Roots::load(&roots).unwrap();
    let error = roots.resolve(std::path::Path::new("${core.roots.project}"), root.path()).unwrap_err();
    assert!(error.to_string().contains("core.roots.project → cwd"), "{error}");
    let server = TestServer::start(&config).await;
    let result = api(&server, "POST", "/api/suites/checked/check", None, 200).await;
    let warnings = result["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 4, "{result}");
    for field in ["skills「${cwd}bad」", "extensions", "prompts", "tool.cwd"] {
        assert!(warnings.iter().any(|warning| warning.as_str().unwrap().contains(field)), "{result}");
    }
}

#[tokio::test]
async fn check_reports_native_commands_unresolved_roots_and_malformed_files_without_executing() {
    let root = TempDir::new("native configuration diagnostics");
    let config = config(&root);
    let package = write_suite(&config.suites.directory, "tools", json!({"name":"Tools", "harness":"omp"}));
    fs::write(package.join("mcp.json"), r#"{"mcpServers":{"tool":{"cwd":"missing-work", "args":["./literal"]}}}"#).unwrap();
    fs::write(package.join("lsp.json"), r#"{"servers":{"rust":{"command":"./missing-lsp.exe"}}}"#).unwrap();
    fs::write(package.join("dap.json"), r#"{"adapters":{"debug":{"command":"${core.roots.unbound}/adapter.exe"}}}"#).unwrap();
    let server = TestServer::start(&config).await;
    let path = "/api/suites/tools/check";
    let result = api(&server, "POST", path, None, 200).await;
    let warnings = result["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 3, "{result}");
    for text in ["missing-work", "missing-lsp.exe", "core.roots.unbound"] {
        assert!(warnings.iter().any(|warning| warning.as_str().unwrap().contains(text)), "{result}");
    }
    fs::write(package.join("dap.json"), "{broken").unwrap();
    let result = api(&server, "POST", path, None, 200).await;
    assert!(result["warnings"].as_array().unwrap().iter().any(|warning| warning.as_str().unwrap().contains("dap.json")));
    assert_eq!(fs::read_to_string(package.join("dap.json")).unwrap(), "{broken");
    assert!(!config.suites.generated_directory.exists());
}

fn shared_metadata(root: &TempDir, config: &mut pi_argonauts::Config) -> String {
    let directory = root.path().join("metadata elsewhere");
    fs::create_dir_all(&directory).unwrap();
    config.tasks.metadata_file = directory.join("options.toml");
    let roots_file = root.path().join("isolated-core.roots.toml");
    fs::write(&roots_file, "[features.suite.extensions]\npi_extensions = 'unavailable dependencies'\n").unwrap();
    config.roots = pi_argonauts::paths::Roots::load(&roots_file).unwrap();
    let mut metadata: toml::Value = toml::from_str(&fs::read_to_string(common::test_metadata_file()).unwrap()).unwrap();
    let extensions = metadata["extensions"].as_array_mut().unwrap();
    extensions.retain(|extension| extension["kind"].as_str() == Some("fixed"));
    let connect = extensions.iter_mut().find(|extension| extension["id"].as_str() == Some("pi-connect-argo")).unwrap();
    connect["entrypoint"] = toml::Value::String("${features.suite.extensions.pi_extensions}/connect-argo.ts".into());
    let raw = toml::to_string(&metadata).unwrap();
    fs::write(&config.tasks.metadata_file, &raw).unwrap();
    raw
}

#[tokio::test]
async fn suite_paths_save_without_resources_and_fixed_catalog_preserves_roles() {
    let root = TempDir::new("Suite shared extension declarations");
    let mut config = config(&root);
    let metadata = shared_metadata(&root, &mut config);
    let server = TestServer::start(&config).await;
    let listing = get(&server, "/api/suites").await;
    let fixed = listing["fixedExtensions"].as_array().unwrap();
    for host in ["omp", "pi"] {
        for (suffix, roles) in [("connect-argo", json!(["standalone","node","chief-delegated"])), ("node-agent", json!(["node"])), ("chief-report", json!(["chief-delegated"]))] {
            let id = format!("{host}-{suffix}");
            let option = fixed.iter().find(|option| option["id"] == id).unwrap();
            assert_eq!(option["harness"], host);
            assert_eq!(option["kind"], "fixed");
            assert_eq!(option["roles"], roles);
        }
    }
    let connect = fixed.iter().find(|option| option["id"] == "pi-connect-argo").unwrap();
    assert_eq!(Path::new(connect["entrypoint"].as_str().unwrap()), root.path().join("unavailable dependencies/connect-argo.ts"));
    let pi = json!({"name":"Tools", "harness":"pi","codemode":"on", "extensions":[
        "${features.suite.extensions.pi_extensions}/pi-web-access/index.ts","packages with spaces/entry.ts"
    ]});
    let saved = api(&server, "POST", "/api/suites", Some(definition("tools", pi.clone(), &Value::Null)), 200).await;
    assert_eq!(saved["fixedExtensions"], listing["fixedExtensions"]);
    assert_eq!(saved["suites"][0]["extensions"], pi["extensions"]);
    let raw = get(&server, "/api/suites/tools").await;
    fs::write(&config.tasks.metadata_file, metadata.replace("connect-argo.ts", "replacement.ts")).unwrap();
    let current = get(&server, "/api/suites").await;
    assert_eq!(current["suites"], saved["suites"]);
    assert_eq!(get(&server, "/api/suites/tools").await, raw);
    assert!(current["fixedExtensions"].as_array().unwrap().iter().any(|entry| entry["id"] == "pi-connect-argo" && Path::new(entry["entrypoint"].as_str().unwrap()) == root.path().join("unavailable dependencies/replacement.ts")));
    let tasks = get(&server, "/api/tasks").await;
    let fixed = tasks["options"]["extensions"].as_array().unwrap();
    assert!(!fixed.is_empty());
    assert!(fixed.iter().all(|extension| extension["kind"] == "fixed"));
    assert!(!root.path().join("unavailable dependencies").exists());
}

#[tokio::test]
async fn invalid_response_catalogs_reject_all_suite_writes_before_persistence() {
    let root = TempDir::new("Suite metadata fails before writes");
    let mut config = config(&root);
    let metadata = shared_metadata(&root, &mut config);
    write_suite(&config.suites.directory, "existing", json!({"name":"Preserved","harness":"omp"}));
    let server = TestServer::start(&config).await;
    let path = "/api/suites/existing";
    let before = get(&server, path).await;
    let preview = get(&server, "/api/suites/existing/removal").await;
    let deletion = json!({"revision":preview["revision"].as_str().unwrap()});
    let new = definition("new", json!({"name":"Never saved","harness":"omp"}), &Value::Null);
    let edited = definition("existing", json!({"name":"Never updated","harness":"omp"}), &before["files"]["suite.json"]["hash"]);
    for damage in [
        "invalid TOML [".to_owned(),
        metadata.replace("${features.suite.extensions.pi_extensions}", "${}"),
        metadata.replace("${features.suite.extensions.pi_extensions}/connect-argo.ts", ""),
    ] {
        fs::write(&config.tasks.metadata_file, damage).unwrap();
        for (method, url, body) in [
            ("GET", "/api/suites", None), ("POST", "/api/suites", Some(new.clone())),
            ("PUT", path, Some(edited.clone())), ("DELETE", path, Some(deletion.clone())),
        ] {
            assert_eq!(api(&server, method, url, body, 500).await["code"], "metadata-invalid");
            assert_eq!(get(&server, path).await, before);
            assert!(!config.suites.directory.join("new/suite.json").exists());
        }
    }
}
