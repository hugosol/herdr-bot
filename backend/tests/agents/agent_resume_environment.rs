//! Public HTTP, isolated runtime data across server restarts, and the production Herdr
//! CLI adapter. The fixture proves submitted argv and managed admission, not
//! native extension loading by an installed harness.
#[path = "../common/mod.rs"]
mod common;
use common::{AgentCredentials, HerdrFixture, TempDir, agent_selection, get_over_tcp, post_json_over_tcp, request_json_over_tcp};
use serde_json::{Value, json};
use std::{fs, io::{BufRead, BufReader}, net::SocketAddr, path::{Path, PathBuf}, process::{Child, Command, Stdio}, sync::mpsc, time::Duration};

struct Panel { child: Child, addr: SocketAddr }
impl Panel {
    fn start(root: &Path, herdr: &HerdrFixture) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_pi-argonauts"))
            .args(["--config", "panel.toml"]).current_dir(root)
            .stdin(Stdio::null()).stdout(Stdio::piped())
            .stderr(Stdio::from(fs::File::create(root.join("server-stderr.log")).unwrap()))
            .spawn().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if let Some(address) = line.strip_prefix("[pi-argonauts] 监听：http://") {
                    let _ = tx.send(address.trim_end_matches('/').parse::<SocketAddr>().unwrap().port());
                }
            }
        });
        let mut panel = Self { child, addr: ([127,0,0,1],0).into() };
        panel.addr.set_port(rx.recv_timeout(Duration::from_secs(20)).unwrap_or_else(|error| {
            panic!("server did not start: {error}: {}", fs::read_to_string(root.join("server-stderr.log")).unwrap())
        }));
        fs::write(herdr.path().join("launch_endpoint.txt"), panel.addr.to_string()).unwrap();
        panel
    }
}
impl Drop for Panel {
    fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); }
}
fn configure(root: &Path, herdr: &HerdrFixture) -> PathBuf {
    let data_directory = root.join("runtime");
    herdr.set_workspaces(json!([{"workspace_id":"w-target","label":root.file_name().unwrap().to_str().unwrap()}]));
    fs::write(root.join("panel.toml"), format!(r#"core.server.listen_addr = '127.0.0.1:0'
core.roots.data = '{}'
[operations.start]
script = 'unused.bat'
working_directory = '.'
[operations.stop]
script = 'unused.bat'
working_directory = '.'
[mdns]
enabled = false
[core.agent_host]
active = 'tui'
implementations.tui.entry = '{}'
implementations.tui.config = {{ workspace_name = 'bot-playground', executable = '{}' }}
[tasks]
storage_file = 'tasks.json'
metadata_file = 'options.toml'
[suites]
directory = 'suites'
"#, data_directory.display(), std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("agent-host/herdr-tui/index.mts").display(), herdr.executable().display())).unwrap();
    data_directory
}
fn catalog(root: &Path, harness: &str, revision: &str, trigger: bool) {
    let mut text = format!("{}[[harnesses]]\nid = '{harness}'\nlabel = 'Harness'\n[[models]]\nid = 'default'\nlabel = 'Default'\n", if trigger { "" } else { "skills = []\n" });
    if trigger {
        text.push_str(&format!("[[models]]\nid = 'launch-model'\nlabel = 'Launch model'\nprovider_model = 'provider/launch-model'\nthinking = {{ {harness} = ['high'] }}\n[[skills]]\nid = 'launch-skill'\nlabel = 'Launch skill'\nnative_name = 'start-only'\n"));
    }
    for id in ["fixed", "b", "connect-argo"] {
        let entry = root.join(format!("{harness}-{id}-{revision}.ts"));
        let catalog_id = if id == "connect-argo" { format!("{harness}-connect-argo") } else { id.to_owned() };
        fs::write(&entry, "// Independent valid extension fixture; never execute at validation.\nexport default function () {}\n").unwrap();
        text.push_str(&format!("[[extensions]]\nid = '{catalog_id}'\nlabel = '{id}'\nharness = '{harness}'\nkind = 'fixed'\nentrypoint = '{}'\n",entry.display()));
    }
    fs::write(root.join("options.toml"), text).unwrap();
}
// Independent native Pi builtin selection required when extension discovery is
// disabled. Keep exact argv assertions for the rest of each launch snapshot.
fn expected_args(harness: &str, mut expected: Value) -> Value {
    if harness == "pi" {
        let args = expected.as_array_mut().unwrap();
        let position = args.iter().position(|value| value == "--no-extensions").unwrap() + 1;
        args.splice(position..position, [json!("--extension"), json!("builtin:mcp"),
            json!("--extension"), json!("builtin:tool-search"),
            json!("--extension"), json!("builtin:codemode")]);
    }
    expected
}
fn task(harness: &str, name: &str) -> Value {
    json!({"name":name,"harness":harness,"model":"launch-model","thinking":"high","skill":"launch-skill","prompt":"INITIAL ONLY"})
}
async fn post(panel: &Panel, path: &str, body: Value) -> Value {
    let response = post_json_over_tcp(panel.addr, path, &body.to_string()).await;
    assert!([200,202].contains(&response.status), "{path}: {} {}", response.status, response.body);
    serde_json::from_str(&response.body).unwrap()
}
async fn read(panel: &Panel, path: &str) -> Value {
    let response = get_over_tcp(panel.addr, path).await;
    assert_eq!(response.status,200,"{path}: {}",response.body);
    serde_json::from_str(&response.body).unwrap()
}
async fn launch_agent(panel: &Panel, dock: &str, task_id: &str) -> Value {
    let id = accept_launch(panel, dock, task_id).await;
    finish_launch(panel, &id).await
}
async fn accept_launch(panel: &Panel, dock: &str, task_id: &str) -> String {
    let preview = post(panel,"/api/agents/preview",json!({"dock":dock,"taskId":task_id})).await;
    let created = post(panel,"/api/agents",json!({"dock":dock,"taskId":task_id,"agentNo":preview["agentNo"],"input":"USER INPUT"})).await;
    created["launchId"].as_str().unwrap().to_owned()
}
async fn finish_launch(panel: &Panel, id: &str) -> Value {
    let path = format!("/api/agents/{id}");
    tokio::time::timeout(Duration::from_secs(10),async {
        loop {
            let done = read(panel, &path).await;
            assert_ne!(done["stage"],"failed","{done}");
            if done["stage"] == "succeeded" { return done; }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.unwrap()
}
async fn history(panel: &Panel, count: usize) -> Value {
    tokio::time::timeout(Duration::from_secs(8),async {
        loop {
            let rows = read(panel,"/api/agents/history").await;
            if rows["total"] == count { return rows; }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.expect("confirmed native identity is collected through normal launch")
}
async fn unregister(panel: &Panel, credentials: &AgentCredentials) {
    let reply = credentials.event(panel.addr, "unregister", None).await;
    assert_eq!(reply.status, 200, "{}", reply.body);
}
async fn memo(panel: &Panel, agent_id: &str, text: &str) {
    let reply = request_json_over_tcp(panel.addr,"PUT","/api/agents/history/memo",Some(&json!({"agentId":agent_id,"memo":text}).to_string())).await;
    assert_eq!(reply.status,200,"{}",reply.body);
}
fn native(root: &Path, herdr: &HerdrFixture, harness: &str, id: &str) -> PathBuf {
    let file = root.join(format!("{id}.jsonl"));
    fs::write(&file,format!("{}\n",json!({"type":"session","version":3,"id":id,"cwd":root}))).unwrap();
    herdr.set_behavior(json!({"native_session":{"source":format!("herdr:{harness}"),"agent":harness,"kind":"path","value":file}}));
    file
}
fn assert_suite_args(harness: &str, args: &[Value], suite: &Path, root: &Path, revision: &str) {
    let mut expected = vec![json!("--no-extensions"), json!("--no-skills"),
        json!("--skill"), json!(suite.parent().unwrap().join("native skill")), json!("--skill"), json!(root)];
    if harness == "pi" {
        let config = args.windows(2).find(|pair| pair[0] == "--pi-suite-config").unwrap()[1].as_str().unwrap();
        let manifest: Value = serde_json::from_slice(&fs::read(config).unwrap()).unwrap();
        assert_eq!(manifest, json!({"version":1,"codemode":"on","mcpServers":{}}));
        expected.extend([json!("--extension"), json!(suite),
            json!("--extension"), json!("builtin:mcp"), json!("--extension"), json!("builtin:tool-search"),
            json!("--no-prompt-templates"), json!("--pi-suite-config"), json!(config)]);
    } else {
        let plugin = args.windows(2).find(|pair| pair[0] == "--plugin-dir").unwrap()[1].as_str().unwrap();
        let dap: Value = serde_json::from_slice(&fs::read(Path::new(plugin).join("dap.json")).unwrap()).unwrap();
        assert_eq!(dap, json!({"adapters":{"resume-adapter":{"command":format!("adapter-{revision}"), "languages":["rust"]}}}));
        expected.extend([json!("--plugin-dir"), json!(plugin), json!("--extension"), json!(suite)]);
    }
    expected.extend([json!("--extension"), json!(root.join(format!("{harness}-fixed-{revision}.ts"))),
        json!("--extension"), json!(root.join(format!("{harness}-b-{revision}.ts"))),
        json!("--extension"), json!(root.join(format!("{harness}-connect-argo-{revision}.ts")))]);
    assert_eq!(args, expected);
}

#[tokio::test]
// AH20: the original Suite ID uses its current resources, without initial actions.
async fn restore_uses_frozen_model_and_suite_id_with_current_resources() {
    for harness in ["pi","omp"] {
        let root = TempDir::new("source latest environment");
        let herdr = HerdrFixture::new("source latest environment herdr");
        let data_directory = configure(root.path(),&herdr);
        catalog(root.path(),harness,"old",true);
        let write_entry = |id: &str, entry: &str| {
            let mut definition = json!({"name":id,"harness":harness,"skills":["native skill", "${cwd}/absent", "${cwd}"],"extensions":[entry]});
            if harness == "pi" { definition["codemode"] = json!("on"); }
            let package = common::write_suite(&root.path().join("suites"), &format!("{id}-{harness}"), definition);
            let path = package.join(entry);
            fs::write(&path, "export default function () {}\n").unwrap();
            path
        };
        let write_dap = |entry: &Path, command: &str| {
            fs::write(entry.with_file_name("dap.json"), json!({"adapters":{
                "resume-adapter":{"command":command,"languages":["rust"]}
            }}).to_string()).unwrap();
        };
        let old_suite_entry = write_entry("first-suite", "first-suite.ts");
        let current_suite_entry = write_entry("current-suite", "current-suite.ts");
        if harness == "omp" {
            write_dap(&old_suite_entry, "adapter-old");
            write_dap(&current_suite_entry, "adapter-current");
        }
        let file = native(root.path(),&herdr,harness,"native-full-identity-001");
        let panel = Panel::start(root.path(), &herdr);
        let docks = post(&panel,"/api/docks",json!({"id": root.path(), "path":root.path()})).await;
        let dock = docks["docks"][0]["id"].as_str().unwrap();
        let mut preset = task(harness, "Source A");
        preset["suite"] = json!(format!("first-suite-{harness}"));
        let saved = post(&panel,"/api/tasks",preset.clone()).await;
        let id = saved["tasks"][0]["id"].as_str().unwrap();
        launch_agent(&panel,dock,id).await;
        history(&panel,1).await;
        let initial = herdr.calls();
        let initial_args = initial.iter().find(|c| c["kind"] == "agent_start").unwrap()["args"].as_array().unwrap();
        assert_eq!(initial_args[..4], ["--model","provider/launch-model","--thinking","high"]);
        assert_suite_args(harness, &initial_args[4..], &old_suite_entry, root.path(), "old");
        assert_eq!(initial.iter().find(|c| c["kind"] == "connect_input").unwrap()["input"],json!({"name":"start-only","args":"","instructions":"INITIAL ONLY\n\nUSER INPUT"}));
        preset["name"] = json!("Source A renamed");
        preset["suite"] = json!(format!("current-suite-{harness}"));
        preset["model"] = json!("default");
        preset["thinking"] = json!("default");
        preset["skill"] = Value::Null;
        preset["prompt"] = json!("CURRENT SOURCE PROMPT MUST NOT REPLAY");
        let edited = request_json_over_tcp(panel.addr,"PUT",&format!("/api/tasks/{id}"),Some(&preset.to_string())).await;
        assert_eq!(edited.status,200,"{}",edited.body);
        drop(panel);
        let updated_suite_entry = write_entry("first-suite", "updated-first-suite.ts");
        catalog(root.path(),harness,"current",true);
        let panel = Panel::start(root.path(), &herdr);
        if harness == "omp" { write_dap(&updated_suite_entry, "adapter-current"); }
        let offset = herdr.calls().len();
        let agent = herdr.agent_registration("native-full-identity-001");
        let result = post(&panel,"/api/agents/resume",agent.selection("native-full-identity-001", harness)).await;
        let resumed_agent = herdr.agent_registration("native-full-identity-001");
        assert_eq!(resumed_agent.agent_id, agent.agent_id);
        assert!(resumed_agent.token != agent.token);
        assert_eq!(result["outcome"],"restored");
        let calls = herdr.calls();
        let resumed = &calls[offset..];
        assert!(!resumed.iter().any(|c| c["kind"] == "connect_input" || c["kind"] == "agent_input"));
        let starts: Vec<_> = resumed.iter().filter(|c| c["kind"] == "agent_start").collect();
        assert_eq!(starts.len(), 1);
        let args = starts[0]["args"].as_array().unwrap();
        let (environment, resume_args) = args.split_at(args.len() - 2);
        assert_eq!(resume_args, [json!(if harness == "omp" {"--resume"} else {"--session"}), json!(file)]);
        assert_eq!(environment[..4], ["--model","provider/launch-model","--thinking","high"]);
        assert_suite_args(harness, &environment[4..], &updated_suite_entry, root.path(), "current");

        let legacy_id = "native-legacy-current-task";
        let legacy_file = native(root.path(), &herdr, harness, legacy_id);
        let mut rows = common::history_snapshot(&data_directory);
        rows["agents"].as_array_mut().unwrap().push(json!({"agentId":"legacy-with-source","firstRecordedAt":123}));
        rows["sessions"].as_array_mut().unwrap().push(json!({"agentId":"legacy-with-source","sessionId":legacy_id,
            "sessionName":"Legacy","harness":harness,"cwd":root.path(),"sessionFile":legacy_file,"firstRecordedAt":123,
            "sourceTaskId":id}));
        common::seed_history(&data_directory, rows);
        let offset = herdr.calls().len();
        let legacy = post(&panel, "/api/agents/resume", agent_selection("legacy-with-source", legacy_id, harness)).await;
        assert_eq!(legacy["outcome"], "restored");
        let calls = herdr.calls();
        let args = calls[offset..].iter().find(|call| call["kind"] == "agent_start").unwrap()["args"].as_array().unwrap();
        assert_suite_args(harness, &args[..args.len() - 2], &current_suite_entry, root.path(), "current");
        assert!(!calls[offset..].iter().any(|call| call["kind"] == "connect_input" || call["kind"] == "agent_input"));
    }
}

#[tokio::test]
async fn manual_harness_and_suite_overrides_survive_switch_and_restart() {
    let root = TempDir::new("manual launch options restart");
    let herdr = HerdrFixture::new("manual launch options herdr");
    let data_directory = configure(root.path(), &herdr);
    catalog(root.path(), "omp", "saved", true);
    let suites = root.path().join("suites");
    common::write_suite(&suites, "saved-omp", json!({"name":"Saved","harness":"omp"}));
    let pi = common::write_suite(&suites, "chosen-pi", json!({
        "name":"Chosen","harness":"pi","codemode":"on","extensions":["chosen-pi-suite.ts"]
    }));
    let pi_extension = pi.join("chosen-pi-suite.ts");
    fs::write(&pi_extension, "export default function () {}\n").unwrap();
    let panel = Panel::start(root.path(), &herdr);
    post(&panel, "/api/docks", json!({"id":"agent-dock","path":root.path()})).await;
    let mut preset = task("omp", "Source");
    preset["suite"] = json!("saved-omp");
    let saved = post(&panel, "/api/tasks", preset).await;
    let source = saved["tasks"][0]["id"].as_str().unwrap();
    let task_path = root.path().join("tasks.json");
    let untouched = fs::read(&task_path).unwrap();

    catalog(root.path(), "pi", "effective", true);
    let options_file = root.path().join("options.toml");
    let options = fs::read_to_string(&options_file).unwrap().replace("id = 'launch-model'", "id = 'pi-model'");
    fs::write(&options_file, options).unwrap();
    let preview_url = "/api/agents/preview";
    let rejected = post_json_over_tcp(panel.addr, preview_url,
        &json!({"dock":"agent-dock","taskId":source,"harness":"pi"}).to_string()).await;
    assert_eq!(rejected.status, 400, "{}", rejected.body);
    assert_eq!(serde_json::from_str::<Value>(&rejected.body).unwrap()["code"], "task-suite-invalid");
    let preview = post(&panel, preview_url, json!({"dock":"agent-dock","taskId":source,"harness":"pi","suite":null})).await;
    assert_eq!(preview["harness"], "pi");
    assert_eq!(preview["name"], format!("[Source] agent-dock · {}", preview["agentNo"].as_str().unwrap()));
    let stale = post_json_over_tcp(panel.addr, "/api/agents", &json!({"dock":"agent-dock","taskId":source,
        "agentNo":preview["agentNo"],"expectedName":preview["name"],"quickTitle":"changed","harness":"pi","suite":null,"model":"pi-model","thinking":"high","skill":null}).to_string()).await;
    assert_eq!(stale.status, 409, "{}", stale.body);
    assert_eq!(serde_json::from_str::<Value>(&stale.body).unwrap()["code"], "name-preview-stale");
    let invalid = post_json_over_tcp(panel.addr, "/api/agents", &json!({"dock":"agent-dock","taskId":source,
        "agentNo":preview["agentNo"],"expectedName":preview["name"],"harness":"pi","model":"pi-model","thinking":"high"}).to_string()).await;
    assert_eq!(invalid.status, 400, "{}", invalid.body);
    assert_eq!(serde_json::from_str::<Value>(&invalid.body).unwrap()["code"], "task-suite-invalid");
    assert!(herdr.calls().is_empty());

    let raw = "  \t保留\r\n\n  ";
    let mut primary = None;
    for (index, (session, input, suite, send)) in [
        ("native-raw-options", Some(raw), None, true),
        ("native-empty-options", Some(""), Some("chosen-pi"), true),
        ("native-no-input", None, None, true),
        ("native-start-only", None, Some("chosen-pi"), false),
    ].into_iter().enumerate() {
        let file = native(root.path(), &herdr, "pi", session);
        let preview = post(&panel, preview_url, json!({"dock":"agent-dock","taskId":source,"harness":"pi","suite":suite})).await;
        let mut request = json!({"dock":"agent-dock","taskId":source,"harness":"pi","suite":suite,
            "model":"pi-model","thinking":"high","skill":null,"agentNo":preview["agentNo"],
            "quickTitle":"  再次检查  ","expectedName":"[Source] agent-dock · 再次检查"});
        if let Some(input) = input { request["input"] = json!(input); }
        if !send { request["sendInitialMessage"] = json!(false); }
        let offset = herdr.calls().len();
        let created = post(&panel, "/api/agents", request).await;
        let done = finish_launch(&panel, created["launchId"].as_str().unwrap()).await;
        let calls = herdr.calls();
        let start = calls[offset..].iter().find(|call| call["kind"] == "agent_start").unwrap();
        assert_eq!(start["agent_kind"], "pi");
        let args = start["args"].as_array().unwrap();
        assert_eq!(args[..4], ["--model","provider/launch-model","--thinking","high"]);
        assert_eq!(args.contains(&json!("--pi-suite-config")), suite.is_some());
        assert_eq!(args.contains(&json!(pi_extension)), suite.is_some());
        let agent = herdr.agent_registration(session);
        assert_eq!(done["agentId"], agent.agent_id);
        let rows = common::history_snapshot(&data_directory);
        let row = rows["sessions"].as_array().unwrap().iter().find(|row| row["agentId"] == agent.agent_id).unwrap();
        assert_eq!(row["sourceTaskId"], source);
        assert_eq!(done["inputSubmitted"], send);
        assert_eq!(calls[offset..].iter().any(|call| call["kind"] == "connect_input"), send);
        let mut expected = json!({"harness":"pi","taskType":"normal","role":"standalone","sendInitialMessage":send,
            "trigger":{"model":"pi-model","thinking":"high","skill":null,"prompt":"INITIAL ONLY"},
            "providerModel":"provider/launch-model","suite":suite,"dockId":"agent-dock",
            "quickTitle":"再次检查","origin":{"kind":"task"}});
        if let Some(input) = input { expected["input"] = json!(input); }
        assert_eq!(row["launchOptions"], expected);
        let listed = history(&panel, index + 1).await;
        let listed_agent = listed["sessions"].as_array().unwrap().iter().find(|row| row["agentId"] == agent.agent_id).unwrap();
        assert_eq!(listed_agent["records"][0]["launchOptions"], expected);
        if session == "native-raw-options" { primary = Some((agent, file, expected)); }
    }
    assert_eq!(fs::read(&task_path).unwrap(), untouched);
    assert_eq!(read(&panel, &format!("/api/tasks/{source}")).await["task"], saved["tasks"][0]);
    let (agent, file, expected) = primary.unwrap();
    assert_eq!(agent.event(panel.addr, "unregister", None).await.status, 200);
    let fork = AgentCredentials::register(panel.addr, "native-options-next", json!({"harness":"pi","cwd":root.path(),
        "forkSources":[{"kind":"fork","sessionId":"native-options-next","parentSessionId":"native-raw-options"}]
    })).await;
    assert_eq!(fork.agent_id, agent.agent_id);
    let removed = request_json_over_tcp(panel.addr, "DELETE", &format!("/api/tasks/{source}"), None).await;
    assert_eq!(removed.status, 200, "{}", removed.body);
    drop(panel);
    let before = common::history_snapshot(&data_directory);
    let rows: Vec<_> = before["sessions"].as_array().unwrap().iter().filter(|row| row["agentId"] == agent.agent_id).collect();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows.iter().find(|row| row["sessionId"] == "native-raw-options").unwrap()["launchOptions"], expected);
    assert!(rows.iter().find(|row| row["sessionId"] == "native-options-next").unwrap().get("launchOptions").is_none());

    herdr.set_behavior(json!({"native_session":{"source":"herdr:pi","agent":"pi","kind":"path","value":file}}));
    let panel = Panel::start(root.path(), &herdr);
    let offset = herdr.calls().len();
    let result = post(&panel, "/api/agents/resume", agent.selection("native-raw-options", "pi")).await;
    assert_eq!(result["outcome"], "restored");
    assert_eq!(result["degradations"], json!([]));
    assert_eq!(result["message"], "已恢复会话。");
    assert_eq!(herdr.agent_registration("native-raw-options").agent_id, agent.agent_id);
    let calls = herdr.calls();
    let started = calls[offset..].iter().find(|call| call["kind"] == "agent_start").unwrap();
    assert_eq!(started["agent_kind"], "pi");
    assert_eq!(started["args"], expected_args("pi", json!(["--model","provider/launch-model","--thinking","high",
        "--no-extensions","--extension",root.path().join("pi-fixed-effective.ts"),"--extension",root.path().join("pi-b-effective.ts"),
        "--extension",root.path().join("pi-connect-argo-effective.ts"),"--session",file])));
    assert!(!calls[offset..].iter().any(|call| call["kind"] == "connect_input" || call["kind"] == "agent_input"));
    assert_eq!(common::history_snapshot(&data_directory), before);
}

// Task optional selection was removed at the Suite cutover; invalid legacy
// request fields are covered by initial_suite_migration.rs.

// P5/P18: the missing file is real, not a replacement mapping or adapter error.
// Both fixed and second fixed entries must be independently removable while
// the other literal entry remains; strict launch must not submit an harness.
#[tokio::test]
async fn missing_entrypoints_preserve_other_extensions_on_resume_only() {
    for harness in ["pi", "omp"] {
        for broken in ["fixed", "b"] {
            entrypoint_case(harness, broken, "missing").await;
        }
    }
}

// P5: fixed identity/kind survives in the current catalog, but its entrypoint
// mapping is absent. Deleting a whole fixed declaration instead means it is no
// longer part of the latest fixed set, not a recoverable historical snapshot.
#[tokio::test]
async fn missing_fixed_entry_mappings_are_item_local() {
    for harness in ["pi", "omp"] {
        for broken in ["fixed", "b"] {
            entrypoint_case(harness, broken, "mapping").await;
        }
    }
}

// P5: exclusive Windows handles produce an actual PermissionDenied/sharing
// failure at File::open, not NotFound. The production file check stays real.
#[cfg(windows)]
#[tokio::test]
async fn unreadable_fixed_entries_keep_the_other_valid_item() {
    for harness in ["pi", "omp"] {
        for broken in ["fixed", "b"] {
            entrypoint_case(harness, broken, "unreadable").await;
        }
    }
}

async fn entrypoint_case(harness: &str, broken: &str, failure: &str) {
    let root = TempDir::new("filter unavailable entry");
    let herdr = HerdrFixture::new("filter unavailable entry herdr");
    configure(root.path(), &herdr);
    catalog(root.path(), harness, "valid", true);
    let file = native(root.path(), &herdr, harness, "native-filter-entry");
    let panel = Panel::start(root.path(), &herdr);
    let docks = post(&panel, "/api/docks", json!({"id": root.path(), "path":root.path()})).await;
    let dock = docks["docks"][0]["id"].as_str().unwrap();
    let saved = post(&panel, "/api/tasks", task(harness, "Entry source")).await;
    let id = saved["tasks"][0]["id"].as_str().unwrap();
    launch_agent(&panel, dock, id).await;
    history(&panel, 1).await;
    let preview = post(&panel, "/api/agents/preview", json!({"dock":dock,"taskId":id})).await;
    let broken_file = root.path().join(format!("{harness}-{broken}-valid.ts"));
    if failure == "mapping" {
        let options = root.path().join("options.toml");
        fs::write(&options, fs::read_to_string(&options).unwrap().replace(&format!("entrypoint = '{}'\n", broken_file.display()), "")).unwrap();
    }
    #[cfg(windows)]
    let _exclusive = if failure == "unreadable" {
        use std::os::windows::fs::OpenOptionsExt;
        let held = fs::OpenOptions::new().read(true).share_mode(0).open(&broken_file).unwrap();
        let error = fs::read(&broken_file).expect_err("fixture must genuinely fail to read an existing entry");
        assert_ne!(error.kind(), std::io::ErrorKind::NotFound);
        Some(held)
    } else { None };
    if failure == "missing" { fs::remove_file(&broken_file).unwrap(); }
    let before = herdr.calls().len();
    let agent = herdr.agent_registration("native-filter-entry");
    unregister(&panel, &agent).await;
    let result = post(&panel, "/api/agents/resume", agent.selection("native-filter-entry", harness)).await;
    let after_resume = herdr.calls().len();
    let rejected = post_json_over_tcp(panel.addr, "/api/agents", &json!({"dock":dock,"taskId":id,"agentNo":preview["agentNo"],"input":"must not start"}).to_string()).await;
    assert_eq!(rejected.status, 500, "{}", rejected.body);
    assert_eq!(serde_json::from_str::<Value>(&rejected.body).unwrap()["code"], "extension-entrypoint-invalid");
    assert_eq!(herdr.calls().len(), after_resume);
    assert_eq!(result["outcome"], "restored");
    assert_eq!(result["message"], format!("已恢复，以下扩展未加载：{broken}。"));
    let items = result["degradations"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["element"], "extension");
    assert!(items[0]["reason"].as_str().unwrap().contains(broken));
    if failure != "mapping" { assert!(items[0]["reason"].as_str().unwrap().contains(broken_file.to_str().unwrap())); }
    assert!(items[0]["reason"].as_str().unwrap().contains(match failure { "missing" => "入口不存在", "mapping" => "映射缺失", _ => "入口无法读取" }));
    assert!(items[0]["strategy"].as_str().unwrap().contains("跳过"));
    let valid = if broken == "fixed" { "b" } else { "fixed" };
    let calls = herdr.calls();
    let resumed = &calls[before..];
    assert_eq!(resumed.iter().find(|c| c["kind"] == "agent_start").unwrap()["args"], expected_args(harness, json!(["--model","provider/launch-model","--thinking","high","--no-extensions","--extension",root.path().join(format!("{harness}-{valid}-valid.ts")),"--extension",root.path().join(format!("{harness}-connect-argo-valid.ts")),if harness == "omp" {"--resume"} else {"--session"},file])));
    assert!(!resumed.iter().any(|c| c["kind"] == "connect_input" || c["kind"] == "agent_input"));
}

// Both optional files disappear, but connect-argo stays in the launch command.
// Native readiness without its registration cannot confirm Resume.
#[tokio::test]
async fn connect_only_explicit_environment_still_requires_admission() {
    for harness in ["pi", "omp"] {
        let root = TempDir::new("empty explicit environment");
        let herdr = HerdrFixture::new("empty explicit environment herdr");
        configure(root.path(), &herdr);
        catalog(root.path(), harness, "valid", true);
        let file = native(root.path(), &herdr, harness, "native-empty-explicit");
        let panel = Panel::start(root.path(), &herdr);
        let docks = post(&panel, "/api/docks", json!({"id": root.path(), "path":root.path()})).await;
        let dock = docks["docks"][0]["id"].as_str().unwrap();
        let saved = post(&panel, "/api/tasks", task(harness, "Empty source")).await;
        launch_agent(&panel, dock, saved["tasks"][0]["id"].as_str().unwrap()).await;
        history(&panel, 1).await;
        for id in ["fixed", "b"] { fs::remove_file(root.path().join(format!("{harness}-{id}-valid.ts"))).unwrap(); }
        let agent = herdr.agent_registration("native-empty-explicit");
        unregister(&panel, &agent).await;
        herdr.set_behavior(json!({"manual_launch_events":true,"native_session":{"source":format!("herdr:{harness}"),"agent":harness,"kind":"path","value":file}}));
        let before = herdr.calls().len();
        drop(panel);
        let config = pi_argonauts::Config::load(&root.path().join("panel.toml")).unwrap();
        let server = common::TestServer::start_app(pi_argonauts::app(&config)).await;
        let addr = server.addr();
        let selection = agent.selection("native-empty-explicit", harness).to_string();
        let pending = tokio::spawn(async move { post_json_over_tcp(addr, "/api/agents/resume", &selection).await });
        assert!(common::wait_until(Duration::from_secs(5), || common::read_json_lines(&herdr.path().join("started.jsonl")).len() == 2).await);
        let launch_records = common::read_json_lines(&herdr.path().join("tab-launches.jsonl"));
        let launch = launch_records.last().unwrap();
        let report = json!({"kind":"launch_identity","sessionId":"native-empty-explicit","data":{
            "launchId":launch["launch"],"harness":harness,"cwd":root.path(),"pid":common::read_json_lines(&herdr.path().join("started.jsonl"))[1]["pid"],"sessionFile":file
        }});
        let reply = post_json_over_tcp(addr, "/api/sessions/events", &report.to_string()).await;
        assert_eq!(reply.status, 200, "{}", reply.body);
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(31)).await;
        let response = pending.await.unwrap();
        tokio::time::resume();
        assert_eq!(response.status, 502, "{}", response.body);
        let result: Value = serde_json::from_str(&response.body).unwrap();
        assert_eq!(result["outcome"], "unconfirmed");
        assert_eq!(result["stage"], "confirm");
        assert_eq!(result["message"], "恢复结果未确认，请先检查 Herdr，避免重复启动。");
        assert_eq!(result["progress"]["conversationConfirmed"], false);
        let items = result["degradations"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        for (item, id) in items.iter().zip(["fixed", "b"]) {
            assert_eq!(item["element"], "extension");
            assert!(item["reason"].as_str().unwrap().contains(id));
            assert!(item["reason"].as_str().unwrap().contains("入口不存在"));
            assert!(item["strategy"].as_str().unwrap().contains("仍关闭扩展自动发现"));
        }
        let calls = herdr.calls();
        let resumed = &calls[before..];
        assert_eq!(resumed.iter().find(|c| c["kind"] == "agent_start").unwrap()["args"], expected_args(harness, json!(["--model","provider/launch-model","--thinking","high","--no-extensions","--extension",root.path().join(format!("{harness}-connect-argo-valid.ts")),if harness == "omp" {"--resume"} else {"--session"},file])));
        assert!(!resumed.iter().any(|c| ["agent_prompt","agent_input","agent_focus"].contains(&c["kind"].as_str().unwrap())));
    }
}

// P10: save valid trigger choices before removing either the model or the Skill
// from the current catalog. Resolving the whole preset would wrongly block
// restoration. The external start must still receive the selected environment;
// the same stale Task must remain invalid for ordinary launch.
#[tokio::test]
async fn invalid_model_or_initial_skill_does_not_block_environment_restoration() {
    for harness in ["pi", "omp"] {
        for missing in ["model", "skill"] {
            let root = TempDir::new("invalid trigger restore");
            let herdr = HerdrFixture::new("invalid trigger restore herdr");
            configure(root.path(), &herdr);
            catalog(root.path(), harness, "valid", true);
            let file = native(root.path(), &herdr, harness, "native-trigger-independent");
            let panel = Panel::start(root.path(), &herdr);
            let docks = post(&panel,"/api/docks",json!({"id": root.path(), "path":root.path()})).await;
            let dock = docks["docks"][0]["id"].as_str().unwrap().to_owned();
            let saved = post(&panel,"/api/tasks",task(harness, "Source")).await;
            let id = saved["tasks"][0]["id"].as_str().unwrap();
            launch_agent(&panel,&dock,id).await;
            history(&panel,1).await;
            drop(panel);
            let options = fs::read_to_string(root.path().join("options.toml")).unwrap();
            // Change only the catalog ID, leaving the saved Task untouched.
            fs::write(root.path().join("options.toml"), options.replace(
                if missing == "model" { "id = 'launch-model'" } else { "id = 'launch-skill'" },
                "id = 'replacement-not-selected'",
            )).unwrap();
            let panel = Panel::start(root.path(), &herdr);
            let offset = herdr.calls().len();
            let agent = herdr.agent_registration("native-trigger-independent");
            let result = post(&panel,"/api/agents/resume",agent.selection("native-trigger-independent", harness)).await;
            assert_eq!(result["outcome"],"restored");
            let calls = herdr.calls();
            let calls = &calls[offset..];
            assert!(!calls.iter().any(|c| c["kind"] == "connect_input"));
            assert_eq!(calls.iter().find(|c| c["kind"] == "agent_start").unwrap()["args"],expected_args(harness, json!(["--model","provider/launch-model","--thinking","high","--no-extensions","--extension",root.path().join(format!("{harness}-fixed-valid.ts")),"--extension",root.path().join(format!("{harness}-b-valid.ts")),"--extension",root.path().join(format!("{harness}-connect-argo-valid.ts")),if harness == "omp" {"--resume"} else {"--session"},file])));
            let preview = post(&panel,"/api/agents/preview",json!({"dock":dock,"taskId":id})).await;
            let before = herdr.calls().len();
            let rejected = post_json_over_tcp(panel.addr,"/api/agents",&json!({"dock":dock,"taskId":id,"agentNo":preview["agentNo"],"input":"must not start"}).to_string()).await;
            assert_eq!(rejected.status,400,"{}",rejected.body);
            assert_eq!(serde_json::from_str::<Value>(&rejected.body).unwrap()["code"],if missing == "model" { "task-model-invalid" } else { "task-skill-invalid" });
            assert_eq!(herdr.calls().len(),before);
        }
    }
}

// Sharing a name, cwd, and native ID prefix does not share source or memo.
// Exercise both registration orders and a write while launch awaits evidence.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn intake_orders_and_concurrent_writes_preserve_each_agents_source_time_and_memo() {
    for order in ["register-first", "launch-first", "concurrent"] {
        let root = TempDir::new(order);
        let herdr = HerdrFixture::new("source isolation herdr");
        configure(root.path(), &herdr);
        catalog(root.path(), "omp", "merge", true);
        let id = "native-shared-full-prefix-001";
        let file = native(root.path(), &herdr, "omp", id);
        let original_native = fs::read(&file).unwrap();
        let manual_id = "native-shared-full-prefix-002";
        let manual_file = root.path().join("manual.jsonl");
        let manual_bytes = format!("{}\n", json!({"type":"session","id":manual_id,"cwd":root.path()}));
        fs::write(&manual_file, &manual_bytes).unwrap();
        let panel = Panel::start(root.path(), &herdr);
        let docks = post(&panel, "/api/docks", json!({"id":root.path(),"path":root.path()})).await;
        let dock = docks["docks"][0]["id"].as_str().unwrap();
        let saved = post(&panel, "/api/tasks", task("omp", "Same display name")).await;
        let source_a = saved["tasks"][0]["id"].as_str().unwrap();
        let saved = post(&panel, "/api/tasks", task("omp", "Same display name")).await;
        let source_b = saved["tasks"][1]["id"].as_str().unwrap();
        let external_data = json!({"cwd":root.path(),"sessionName":"Same name","harness":"omp","sessionFile":manual_file});
        let mut forged = external_data.clone();
        forged["sourceTaskId"] = json!(source_b);
        let reply = post_json_over_tcp(panel.addr, "/api/sessions/events", &json!({"kind":"register","sessionId":id,"data":forged}).to_string()).await;
        assert_eq!(reply.status, 400, "{}", reply.body);
        assert_eq!(serde_json::from_str::<Value>(&reply.body).unwrap()["code"], "invalid-native-session");
        let (managed, manual) = match order {
            "register-first" => {
                let manual = AgentCredentials::register(panel.addr, manual_id, external_data).await;
                launch_agent(&panel, dock, source_a).await;
                (herdr.agent_registration(id), manual)
            }
            "launch-first" => {
                launch_agent(&panel, dock, source_a).await;
                (herdr.agent_registration(id), AgentCredentials::register(panel.addr, manual_id, external_data).await)
            }
            _ => {
                let release = root.path().join("release-native");
                herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"path","value":file},
                    "native_session_gate":{"wait_for_file":release,"timeout_ms":10000}}));
                let pending = accept_launch(&panel, dock, source_a).await;
                assert!(common::wait_until(Duration::from_secs(5), || herdr.calls().iter().any(|c| c["kind"] == "agent_get")).await);
                assert!(!herdr.calls().iter().any(|c| c["kind"] == "connect_input"));
                let manual = AgentCredentials::register(panel.addr, manual_id, external_data).await;
                fs::write(&release, b"release").unwrap();
                finish_launch(&panel, &pending).await;
                (herdr.agent_registration(id), manual)
            }
        };
        assert_ne!(managed.agent_id, manual.agent_id);
        let before = history(&panel, 2).await;
        let first_times: Vec<_> = before["sessions"].as_array().unwrap().iter()
            .map(|row| (row["agentId"].clone(), row["firstRecordedAt"].clone())).collect();
        memo(&panel, &managed.agent_id, "first memo\n保留").await;
        memo(&panel, &manual.agent_id, "independent memo").await;
        let other_id = "native-shared-full-prefix-003";
        native(root.path(), &herdr, "omp", other_id);
        launch_agent(&panel, dock, source_b).await;
        let other_managed = herdr.agent_registration(other_id);
        assert_ne!(other_managed.agent_id, managed.agent_id);
        assert_ne!(other_managed.agent_id, manual.agent_id);
        let before = history(&panel, 3).await;
        drop(panel);

        let panel = Panel::start(root.path(), &herdr);
        assert_eq!(read(&panel, "/api/agents/history").await, before);
        for (agent, id, file, memo_text) in [(&managed, id, &file, "first memo\n保留"),
            (&manual, manual_id, &manual_file, "independent memo")] {
            herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"path","value":file}}));
            let row = before["sessions"].as_array().unwrap().iter().find(|row| row["agentId"] == agent.agent_id).unwrap();
            assert_eq!(row["memo"], memo_text);
            assert_eq!(row["firstRecordedAt"], first_times.iter().find(|(agent_id, _)| agent_id == &row["agentId"]).unwrap().1);
            assert_eq!(row["records"].as_array().unwrap().len(), 1);
            assert_eq!(row["records"][0]["sessionId"], id);
            let offset = herdr.calls().len();
            let result = post(&panel, "/api/agents/resume", agent.selection(id, "omp")).await;
            assert_eq!(result["outcome"], "restored");
            let calls = herdr.calls();
            let start = calls[offset..].iter().find(|c| c["kind"] == "agent_start").unwrap();
            let mut expected = Vec::new();
            if agent.agent_id == managed.agent_id {
                expected.extend(["--model","provider/launch-model","--thinking","high","--no-extensions"].map(Value::from));
                for item in ["omp-fixed-merge.ts", "omp-b-merge.ts"] {
                    expected.extend([json!("--extension"), json!(root.path().join(item))]);
                }
            }
            expected.extend([json!("--extension"), json!(root.path().join("omp-connect-argo-merge.ts")), json!("--resume"), json!(file)]);
            assert_eq!(start["args"], json!(expected));
            assert_eq!(herdr.agent_registration(id).agent_id, agent.agent_id);
            assert!(!calls[offset..].iter().any(|call| call["kind"] == "connect_input"));
        }
        assert_eq!(read(&panel, "/api/agents/history").await, before);
        assert_eq!(fs::read(&file).unwrap(), original_native);
        assert_eq!(fs::read_to_string(&manual_file).unwrap(), manual_bytes);
    }
}

// Migrated history, external admission, and a deleted Task all require the
// mandatory connection without guessing a source from the title or cwd.
#[tokio::test]
// AH20: missing launch options preserve mandatory admission on legacy fallback.
async fn missing_source_and_deleted_task_load_only_connect_argo_without_guessing() {
    for harness in ["pi", "omp"] {
        for scenario in ["migrated", "external", "deleted"] {
            let root = TempDir::new("native discovery");
            let herdr = HerdrFixture::new("native discovery herdr");
            let data_directory = configure(root.path(), &herdr);
            catalog(root.path(), harness, "discovery", true);
            let file = native(root.path(), &herdr, harness, "native-discovery-full-001");
            let panel = Panel::start(root.path(), &herdr);
            let saved = post(&panel, "/api/tasks", task(harness, "Same name")).await;
            let source = saved["tasks"][0]["id"].as_str().unwrap();
            let id = "native-discovery-full-001";
            let agent_id = if scenario == "external" {
                AgentCredentials::register(panel.addr, id, json!({
                    "sessionName":"Same name","harness":harness,"cwd":root.path(),"sessionFile":file,
                })).await.agent_id
            } else {
                let mut record = json!({"agentId":"migrated-agent","sessionId":id,"sessionName":"Same name","harness":harness,
                    "cwd":root.path(),"firstRecordedAt":123,"sessionFile":file});
                if scenario == "deleted" {
                    record["sourceTaskId"] = json!(source);
                    let reply = request_json_over_tcp(panel.addr, "DELETE", &format!("/api/tasks/{source}"), None).await;
                    assert_eq!(reply.status, 200, "{}", reply.body);
                    post(&panel, "/api/tasks", task(harness, "Same name")).await;
                }
                common::seed_history(&data_directory, json!({"version":1,
                    "agents":[{"agentId":"migrated-agent","firstRecordedAt":123}],"sessions":[record]
                }));
                "migrated-agent".to_owned()
            };
            drop(panel);
            let before = common::history_snapshot(&data_directory);
            let panel = Panel::start(root.path(), &herdr);
            let offset = herdr.calls().len();
            let result = post(&panel, "/api/agents/resume", agent_selection(&agent_id, id, harness)).await;
            assert_eq!(herdr.agent_registration(id).agent_id, agent_id);
            assert_eq!(result["outcome"], "restored", "{harness}/{scenario}: {result}");
            assert_eq!(result["message"], if scenario == "deleted" {
                "来源 Task 已删除，已使用默认环境恢复。"
            } else {
                "未记录会话环境配置，已使用默认环境恢复。"
            });
            assert_eq!(result["degradations"].as_array().unwrap().len(), 1, "{result}");
            let degradation = &result["degradations"][0];
            assert_eq!(degradation["element"], "extensions");
            assert!(degradation["reason"].as_str().unwrap().contains(if scenario == "deleted" { "已删除" } else { "缺少来源 Task" }), "{result}");
            assert!(degradation["strategy"].as_str().unwrap().contains("connect-argo"), "{result}");
            let calls = herdr.calls();
            assert_eq!(calls[offset..].iter().find(|c| c["kind"] == "agent_start").unwrap()["args"],
                json!(["--extension",root.path().join(format!("{harness}-connect-argo-discovery.ts")),
                    if harness == "omp" { "--resume" } else { "--session" }, file]), "{harness}/{scenario}");
            assert!(!calls[offset..].iter().any(|c| c["kind"] == "connect_input"));
            assert_eq!(common::history_snapshot(&data_directory), before);
        }
    }
}

// Restart and read history without inferring a source or refreshing names from Herdr.
// SQLite's data_version also detects writes that leave the projected rows unchanged.
#[tokio::test]
async fn history_reads_are_independent_of_herdr_without_persistent_enrichment() {
    let root = TempDir::new("history read integrity");
    let herdr = HerdrFixture::new("history read integrity herdr");
    let data_directory = configure(root.path(), &herdr);
    catalog(root.path(), "pi", "read-only", true);
    let catalog_bytes = fs::read(root.path().join("options.toml")).unwrap();
    common::seed_history(&data_directory, json!({"version":1,
        "agents":[{"agentId":"migrated-independent-agent","firstRecordedAt":123,"memo":"  unchanged\n备注  "}],
        "sessions":[{"agentId":"migrated-independent-agent","sessionId":"native-independent-001","sessionName":"Same name",
            "harness":"pi","cwd":root.path(),"firstRecordedAt":123}]
    }));
    let before = common::history_snapshot(&data_directory);
    for label in [Some("Original name"), Some("Renamed live name"), None] {
        herdr.set_workspaces(json!([
            {"workspace_id":"w-stable", "label":label.unwrap_or("Name lookup unavailable")},
            {"workspace_id":"w-decoy", "label":"Original name", "focused":true}
        ]));
        herdr.set_behavior(json!({"fail_workspace_list":label.is_none()}));
        let panel = Panel::start(root.path(), &herdr);
        let db = rusqlite::Connection::open(data_directory.join("pi-argonauts.db")).unwrap();
        let data_version = || db.query_row("PRAGMA data_version", [], |row| row.get::<_, i64>(0)).unwrap();
        let version = data_version();
        for _ in 0..3 {
            let view = read(&panel, "/api/agents/history").await;
            let row = &view["sessions"][0];
            assert_eq!(row["agentId"], "migrated-independent-agent");
            assert_eq!(row["records"][0]["sessionId"], "native-independent-001");
            assert!(row["records"][0].get("originalWorkspaceId").is_none());
            assert!(row["records"][0].get("originalWorkspaceName").is_none());
            assert_eq!(row["memo"], "  unchanged\n备注  ");
            assert!(row["records"][0].get("sourceTaskId").is_none());
            assert_eq!(common::history_snapshot(&data_directory), before);
            assert_eq!(data_version(), version);
            assert_eq!(fs::read(root.path().join("options.toml")).unwrap(), catalog_bytes);
            assert!(!root.path().join("tasks.json").exists());
            assert!(!data_directory.join("docks.json").exists());
        }
        drop(panel);
    }
    let empty_root = TempDir::new("empty history read");
    let empty_data = configure(empty_root.path(), &herdr);
    catalog(empty_root.path(), "pi", "empty", true);
    let panel = Panel::start(empty_root.path(), &herdr);
    assert!(empty_data.join("pi-argonauts.db").is_file());
    assert_eq!(read(&panel, "/api/agents/history").await["total"], 0);
    let empty = common::history_snapshot(&empty_data);
    assert_eq!(empty["agents"], json!([]));
    assert_eq!(empty["sessions"], json!([]));
}

#[tokio::test]
async fn cwd_skills_use_the_selected_resume_directory_even_when_the_header_differs() {
    for harness in ["pi", "omp"] {
        let root = TempDir::new("resume project skills");
        let herdr = HerdrFixture::new("resume project skill arguments");
        let data_directory = configure(root.path(), &herdr);
        herdr.set_workspaces(json!([{"workspace_id":"w-target", "label":"bot-playground"}]));
        catalog(root.path(), harness, "current", true);
        let member = root.path().join("member");
        fs::create_dir_all(member.join(".skills")).unwrap();
        fs::create_dir(root.path().join(".skills")).unwrap();
        let mut definition = json!({"name":"Project", "harness":harness,
            "skills":["fixed", "${cwd}/absent", "${cwd}/.skills"]});
        if harness == "pi" { definition["codemode"] = json!("on"); }
        let package = common::write_suite(&root.path().join("suites"), "project", definition);
        fs::create_dir(package.join("fixed")).unwrap();
        let session = "native-project-skills";
        let file = native(root.path(), &herdr, harness, session);
        let panel = Panel::start(root.path(), &herdr);
        let mut preset = task(harness, "Project");
        preset["suite"] = json!("project");
        let saved = post(&panel, "/api/tasks", preset).await;
        let id = saved["tasks"][0]["id"].as_str().unwrap();
        common::seed_history(&data_directory, json!({"version":1,
            "agents":[{"agentId":"project-agent","firstRecordedAt":1}],
            "sessions":[{"agentId":"project-agent","sessionId":session,"harness":harness,"cwd":member,
                "sessionFile":file,"firstRecordedAt":1,"sourceTaskId":id}]
        }));
        for cwd in [&member, root.path()] {
            let offset = herdr.calls().len();
            let result = post(&panel, "/api/agents/resume", agent_selection("project-agent", session, harness)).await;
            assert_eq!(result["actualCwd"], json!(cwd), "{result}");
            assert_eq!(result["fallback"], cwd != member);
            assert_eq!(result["degradations"].as_array().unwrap().len(), usize::from(cwd != member), "{result}");
            let calls = herdr.calls();
            let start = calls[offset..].iter().find(|call| call["kind"] == "agent_start").unwrap();
            let skills = start["args"].as_array().unwrap().windows(2).filter(|pair| pair[0] == "--skill")
                .map(|pair| PathBuf::from(pair[1].as_str().unwrap())).collect::<Vec<_>>();
            assert_eq!(skills, [package.join("fixed"), cwd.join(".skills")]);
            assert!(!cwd.join("absent").exists());
            unregister(&panel, &herdr.agent_registration(session)).await;
            if cwd == member { fs::rename(&member, root.path().join("moved")).unwrap(); }
        }
    }
}

// Resume must reject a broken native document but leave extension discovery to the harness.
#[tokio::test]
async fn resume_rejects_unavailable_declared_suite_resources_before_starting() {
    let root = TempDir::new("unavailable declared suite resource");
    let herdr = HerdrFixture::new("unavailable suite herdr");
    let data_directory = configure(root.path(), &herdr);
    catalog(root.path(), "omp", "valid", true);
    let package = common::write_suite(&root.path().join("suites"), "selected-omp", json!({
        "name":"Selected", "harness":"omp", "extensions":["declared-available.ts"]
    }));
    let entry = package.join("declared-available.ts");
    fs::write(&entry, "export default function () {}\n").unwrap();
    let session = "native-declared-resource-001";
    native(root.path(), &herdr, "omp", session);
    let panel = Panel::start(root.path(), &herdr);
    let docks = post(&panel, "/api/docks", json!({"id":"owned-pstack-dock", "path":root.path()})).await;
    let dock = docks["docks"][0]["id"].as_str().unwrap();
    let mut preset = task("omp", "Known source");
    preset["suite"] = json!("selected-omp");
    let saved = post(&panel, "/api/tasks", preset).await;
    launch_agent(&panel, dock, saved["tasks"][0]["id"].as_str().unwrap()).await;
    history(&panel, 1).await;
    let agent = herdr.agent_registration(session);
    unregister(&panel, &agent).await;
    let before = common::history_snapshot(&data_directory);
    fs::remove_file(&entry).unwrap();
    let dap = package.join("dap.json");
    fs::write(&dap, r#"{"adapters":false}"#).unwrap();
    let offset = herdr.calls().len();
    let reply = post_json_over_tcp(panel.addr, "/api/agents/resume", &agent.selection(session, "omp").to_string()).await;
    let response: Value = serde_json::from_str(&reply.body).unwrap();
    let calls = herdr.calls();
    assert!(reply.status >= 400 && response["outcome"] == "failed" && response["stage"] == "settings",
        "{response}; observed host calls: {:?}", &calls[offset..]);
    assert_eq!(response["code"], "task-suite-invalid", "{response}");
    assert!(response["target"].is_null(), "{response}");
    assert!(!calls[offset..].iter().any(|c| matches!(c["kind"].as_str(), Some("tab_create" | "agent_start" | "agent_prompt"))), "{calls:?}");
    assert_eq!(common::history_snapshot(&data_directory), before);

    fs::remove_file(dap).unwrap();
    let restored = post(&panel, "/api/agents/resume", agent.selection(session, "omp")).await;
    assert_eq!(restored["outcome"], "restored");
    assert_eq!(restored["degradations"], json!([]));
    let calls = herdr.calls();
    let start = calls[offset..].iter().find(|call| call["kind"] == "agent_start").unwrap();
    let args = start["args"].as_array().unwrap();
    assert!(args.windows(2).any(|pair| pair == [json!("--extension"), json!(entry)]), "{args:?}");
    assert_eq!(common::history_snapshot(&data_directory), before);
}

// New Agents ignore broken source Task storage but require a valid selected
// package. Legacy history retains its native discovery fallback.
#[tokio::test]
async fn resume_distinguishes_snapshot_failures_from_legacy_degradation() {
    for harness in ["pi", "omp"] {
        for mechanism in ["tasks-corrupt", "tasks-corrupt-legacy", "tasks-unreadable", "catalog-parse", "catalog-unreadable", "suite-invalid", "suite-invalid-legacy", "connect-missing-entry", "connect-missing-file"] {
            let legacy = mechanism.ends_with("-legacy");
            let root = TempDir::new("resume storage failures");
            let herdr = HerdrFixture::new("resume storage failure herdr");
            let data_directory = configure(root.path(), &herdr);
            catalog(root.path(), harness, "failures", true);
            let id = "native-error-full-001";
            let file = native(root.path(), &herdr, harness, id);
            let panel = Panel::start(root.path(), &herdr);
            let docks = post(&panel, "/api/docks", json!({"id": root.path(), "path":root.path()})).await;
            let dock = docks["docks"][0]["id"].as_str().unwrap();
            let mut preset = task(harness, "Source");
            let suite_id = format!("chosen-{harness}");
            let suites = root.path().join("suites");
            if mechanism.starts_with("suite-invalid") {
                let mut suite = json!({"name":"Chosen Suite","harness":harness});
                if harness == "pi" { suite["codemode"] = json!("on"); }
                common::write_suite(&suites, &suite_id, suite);
                preset["suite"] = json!(suite_id);
            }
            let saved = post(&panel, "/api/tasks", preset).await;
            let source = saved["tasks"][0]["id"].as_str().unwrap();
            launch_agent(&panel, dock, source).await;
            history(&panel, 1).await;
            let preview = post(&panel,"/api/agents/preview",json!({"dock":dock,"taskId":source})).await;
            let mut before = common::history_snapshot(&data_directory);
            assert_eq!(before["sessions"][0]["sourceTaskId"], source);
            if legacy {
                before["sessions"][0].as_object_mut().unwrap().remove("launchOptions").unwrap();
                common::seed_history(&data_directory, before.clone());
            }
            let agent = herdr.agent_registration(id);
            unregister(&panel, &agent).await;
            let connect = root.path().join(format!("{harness}-connect-argo-failures.ts"));
            let affected = match mechanism {
                "connect-missing-file" => connect.clone(),
                "suite-invalid" | "suite-invalid-legacy" => suites.join(&suite_id).join("suite.json"),
                mechanism if mechanism.starts_with("tasks") => root.path().join("tasks.json"),
                _ => root.path().join("options.toml"),
            };
            let damaged = match mechanism {
                "connect-missing-file" => {
                    fs::remove_file(&affected).unwrap();
                    None
                }
                "connect-missing-entry" => {
                    let raw = fs::read_to_string(&affected).unwrap();
                    Some(raw.replace(&format!("id = '{harness}-connect-argo'"), "id = 'not-the-required-connection'"))
                }
                mechanism if mechanism.ends_with("unreadable") => {
                    fs::remove_file(&affected).unwrap();
                    fs::create_dir(&affected).unwrap();
                    fs::write(affected.join("preserve.txt"), "do not repair this directory").unwrap();
                    None
                }
                _ => Some("{ independently invalid document !!!".to_owned()),
            };
            if let Some(damaged) = &damaged { fs::write(&affected, damaged).unwrap(); }
            let offset = herdr.calls().len();
            let response = post_json_over_tcp(panel.addr, "/api/agents/resume", &agent.selection(id, harness).to_string()).await;
            let result: Value = serde_json::from_str(&response.body).unwrap();
            let calls = herdr.calls();
            let resume_calls = &calls[offset..];
            if !mechanism.starts_with("tasks") && !legacy {
                assert_eq!(response.status, 502, "{harness}/{mechanism}: {result}");
                assert_eq!(result["outcome"], "failed");
                assert_eq!(result["stage"], "settings");
                let (code, message) = if mechanism == "suite-invalid" {
                    ("task-suite-invalid", "恢复失败，Suite 不可用。")
                } else {
                    ("connect-argo-unavailable", "恢复失败，connect-argo 不可用。")
                };
                assert_eq!(result["code"], code);
                assert!(result["message"].as_str().unwrap().starts_with(message), "{result}");
                assert!(resume_calls.is_empty());
            } else {
                assert_eq!(response.status, 200, "{harness}/{mechanism}: {result}");
                assert_eq!(result["outcome"], "restored");
                assert_eq!(herdr.agent_registration(id).agent_id, agent.agent_id);
                let flag = if harness == "omp" { "--resume" } else { "--session" };
                let expected = if legacy {
                    let (expected_reason, message) = if mechanism == "suite-invalid-legacy" {
                        ("Suite 配置", "原 Suite 不可用，已使用默认环境恢复。")
                    } else {
                        ("无法读取来源 Task", "无法读取来源 Task，已使用默认环境恢复。")
                    };
                    assert_eq!(result["message"], message, "{result}");
                    assert_eq!(result["degradations"].as_array().unwrap().len(), 1, "{result}");
                    let warning = &result["degradations"][0];
                    assert_eq!(warning["element"], "extensions");
                    let reason = warning["reason"].as_str().unwrap();
                    assert!(reason.contains(source) && reason.contains(expected_reason), "{result}");
                    assert!(warning["strategy"].as_str().unwrap().contains("connect-argo"), "{result}");
                    json!(["--extension",connect,flag,file])
                } else {
                    assert_eq!(result["degradations"], json!([]));
                    expected_args(harness, json!(["--model","provider/launch-model","--thinking","high","--no-extensions",
                        "--extension",root.path().join(format!("{harness}-fixed-failures.ts")),
                        "--extension",root.path().join(format!("{harness}-b-failures.ts")),"--extension",connect,flag,file]))
                };
                let starts: Vec<_> = resume_calls.iter().filter(|call| call["kind"] == "agent_start").collect();
                assert_eq!(starts.len(), 1);
                assert_eq!(starts[0]["args"], expected);
                assert_eq!(resume_calls.iter().filter(|call| call["kind"] == "tab_create").count(), 1);
                assert!(!resume_calls.iter().any(|call| call["kind"] == "connect_input" || call["kind"] == "agent_input"));
            }
            let offset = herdr.calls().len();
            let rejected = post_json_over_tcp(panel.addr, "/api/agents", &json!({"dock":dock,"taskId":source,"agentNo":preview["agentNo"],"input":"do not start"}).to_string()).await;
            assert!(rejected.status >= 400, "new Agent must not use Resume fallback: {}", rejected.body);
            assert_eq!(herdr.calls().len(), offset);
            assert_eq!(common::history_snapshot(&data_directory), before);
            if mechanism.ends_with("unreadable") {
                assert!(affected.is_dir());
                assert_eq!(fs::read_to_string(affected.join("preserve.txt")).unwrap(), "do not repair this directory");
            } else if let Some(damaged) = damaged {
                assert_eq!(fs::read_to_string(affected).unwrap(), damaged);
            } else {
                assert!(!affected.exists());
            }
        }
    }
}
