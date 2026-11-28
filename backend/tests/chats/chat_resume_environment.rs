//! Public HTTP, isolated files across server restarts, and the production Herdr
//! CLI adapter. The fixture proves submitted argv and managed admission, not
//! native extension loading by an installed agent.
#[path = "../common/mod.rs"]
mod common;
use common::{ChatCredentials, HerdrFixture, TempDir, chat_selection, get_over_tcp, post_json_over_tcp, request_json_over_tcp};
use serde_json::{Value, json};
use std::{fs, io::{BufRead, BufReader}, net::SocketAddr, path::{Path, PathBuf}, process::{Child, Command, Stdio}, sync::mpsc, time::Duration};

struct Panel { child: Child, addr: SocketAddr }
impl Panel {
    fn start(root: &Path, herdr: &HerdrFixture) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_herdr-bot"))
            .args(["--config", "panel.toml"]).current_dir(root)
            .stdin(Stdio::null()).stdout(Stdio::piped())
            .stderr(Stdio::from(fs::File::create(root.join("server-stderr.log")).unwrap()))
            .spawn().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if let Some(address) = line.strip_prefix("[herdr-bot] 监听：http://") {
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
fn configure(root: &Path, herdr: &HerdrFixture) {
    fs::write(root.join("panel.toml"), format!(r#"listen_addr = '127.0.0.1:0'
[operations.start]
script = 'unused.bat'
working_directory = '.'
[operations.stop]
script = 'unused.bat'
working_directory = '.'
[mdns]
enabled = false
[herdr]
workspace_name = 'bot-playground'
executable = '{}'
[zones]
registry_file = 'zones.json'
[tasks]
storage_file = 'tasks.json'
metadata_file = 'options.toml'
[suites]
definition_file = 'suites.json'
dap_directory = 'native catalog/dap'
[sessions]
history_file = 'history.json'
"#, herdr.executable().display())).unwrap();
}
fn catalog(root: &Path, agent: &str, revision: &str, trigger: bool) {
    let mut text = format!("{}[[agents]]\nid = '{agent}'\nlabel = 'Agent'\n[[models]]\nid = 'default'\nlabel = 'Default'\n", if trigger { "" } else { "skills = []\n" });
    if trigger {
        text.push_str(&format!("[[models]]\nid = 'launch-model'\nlabel = 'Launch model'\nprovider_model = 'provider/launch-model'\nthinking = {{ {agent} = ['high'] }}\n[[skills]]\nid = 'launch-skill'\nlabel = 'Launch skill'\nnative_name = 'start-only'\n"));
    }
    for id in ["fixed", "b", "connect-bot"] {
        let entry = root.join(format!("{agent}-{id}-{revision}.ts"));
        let catalog_id = if id == "connect-bot" { format!("{agent}-connect-bot") } else { id.to_owned() };
        fs::write(&entry, "// Independent valid extension fixture; never execute at validation.\nexport default function () {}\n").unwrap();
        text.push_str(&format!("[[extensions]]\nid = '{catalog_id}'\nlabel = '{id}'\nagent = '{agent}'\nkind = 'fixed'\nentrypoint = '{}'\n",entry.display()));
    }
    fs::write(root.join("options.toml"), text).unwrap();
}
// Independent native Pi builtin selection required when extension discovery is
// disabled. Keep exact argv assertions for the rest of each launch snapshot.
fn expected_args(agent: &str, mut expected: Value) -> Value {
    if agent == "pi" {
        let args = expected.as_array_mut().unwrap();
        let position = args.iter().position(|value| value == "--no-extensions").unwrap() + 1;
        args.splice(position..position, [json!("--extension"), json!("builtin:mcp"),
            json!("--extension"), json!("builtin:tool-search"),
            json!("--extension"), json!("builtin:codemode")]);
    }
    expected
}
fn task(agent: &str, name: &str) -> Value {
    json!({"name":name,"chatName":"Same name {chat.id}","agent":agent,"model":"launch-model","thinking":"high","skill":"launch-skill","prompt":"INITIAL ONLY"})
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
async fn create(panel: &Panel, zone: &str, task_id: &str) -> Value {
    let id = accept_creation(panel, zone, task_id).await;
    finish_creation(panel, &id).await
}
async fn accept_creation(panel: &Panel, zone: &str, task_id: &str) -> String {
    let preview = post(panel,"/api/chats/preview",json!({"zone":zone,"taskId":task_id})).await;
    let created = post(panel,"/api/chats",json!({"zone":zone,"taskId":task_id,"chatId":preview["chatId"],"input":"USER INPUT"})).await;
    created["id"].as_str().unwrap().to_owned()
}
async fn finish_creation(panel: &Panel, id: &str) -> Value {
    let path = format!("/api/chats/{id}");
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
            let rows = read(panel,"/api/chats/history").await;
            if rows["total"] == count { return rows; }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.expect("confirmed native identity is collected through normal launch")
}
async fn unregister(panel: &Panel, credentials: &ChatCredentials) {
    let reply = credentials.event(panel.addr, "unregister", None).await;
    assert_eq!(reply.status, 200, "{}", reply.body);
}
async fn memo(panel: &Panel, chat_id: &str, text: &str) {
    let reply = request_json_over_tcp(panel.addr,"PUT","/api/chats/history/memo",Some(&json!({"chatId":chat_id,"memo":text}).to_string())).await;
    assert_eq!(reply.status,200,"{}",reply.body);
}
fn native(root: &Path, herdr: &HerdrFixture, agent: &str, id: &str) -> PathBuf {
    let file = root.join(format!("{id}.jsonl"));
    fs::write(&file,format!("{}\n",json!({"type":"session","version":3,"id":id,"cwd":root}))).unwrap();
    herdr.set_behavior(json!({"native_session":{"source":format!("herdr:{agent}"),"agent":agent,"kind":"path","value":file}}));
    file
}
fn assert_suite_args(agent: &str, args: &[Value], suite: &Path, root: &Path, revision: &str) {
    let config_flag = if agent == "pi" { "--pi-suite-config" } else { "--config" };
    let config = args.windows(2).find(|pair| pair[0] == config_flag).unwrap()[1].as_str().unwrap();
    let manifest: Value = serde_json::from_slice(&fs::read(config).unwrap()).unwrap();
    let mut expected = if agent == "pi" {
        assert_eq!(manifest, json!({"version":1,"codemode":"on","mcpServers":{}}));
        vec![json!("--no-extensions"), json!("--no-skills"), json!("--extension"), json!(suite),
            json!("--extension"), json!("builtin:mcp"), json!("--extension"), json!("builtin:tool-search"),
            json!("--no-prompt-templates"), json!(config_flag), json!(config)]
    } else {
        assert_eq!(manifest["skills"]["enabled"], false);
        assert!(manifest.get("debug").is_none());
        let plugin = Path::new(config).parent().unwrap();
        let dap: Value = serde_json::from_slice(&fs::read(plugin.join("dap.json")).unwrap()).unwrap();
        assert_eq!(dap, json!({"adapters":{"resume-adapter":{"command":format!("adapter-{revision}"), "languages":["rust"]}}}));
        vec![json!("--no-extensions"), json!(config_flag), json!(config), json!("--plugin-dir"), json!(plugin), json!("--extension"), json!(suite)]
    };
    expected.extend([json!("--extension"), json!(root.join(format!("{agent}-fixed-{revision}.ts"))),
        json!("--extension"), json!(root.join(format!("{agent}-b-{revision}.ts"))),
        json!("--extension"), json!(root.join(format!("{agent}-connect-bot-{revision}.ts")))]);
    assert_eq!(args, expected);
}

fn add_manager_fixed_extension(root: &Path, agent: &str) {
    use std::io::Write;
    let entry = root.join("manager-only.ts");
    fs::write(&entry, "export default function () {}\n").unwrap();
    writeln!(fs::OpenOptions::new().append(true).open(root.join("options.toml")).unwrap(),
        "[[extensions]]\nid = '{agent}-manager-chat'\nlabel = 'Manager only'\nagent = '{agent}'\nkind = 'fixed'\nentrypoint = '{}'", entry.display()).unwrap();
}

// S1 (P31/P32): real creation, public edit and restart must use a different
// Suite and new standalone fixed extensions, without replaying any trigger.
// Stale environment, wrong-role fixed extensions and replay are visible in argv
// or in the exact records from the external terminal fixture.
#[tokio::test]
async fn source_survives_restart_and_resume_uses_latest_environment_without_trigger_replay() {
    for agent in ["pi","omp"] {
        let root = TempDir::new("source latest environment");
        let herdr = HerdrFixture::new("source latest environment herdr");
        configure(root.path(),&herdr);
        catalog(root.path(),agent,"old",true);
        let old_suite_entry = root.path().join("first-suite.ts");
        let current_suite_entry = root.path().join("current-suite.ts");
        let mut suites = Vec::new();
        for (id, entry) in [("first-suite", &old_suite_entry), ("current-suite", &current_suite_entry)] {
            fs::write(entry, "export default function () {}\n").unwrap();
            let label = if agent == "pi" { "Pi" } else { "OMP" };
            let mut declaration = json!({"id":format!("{id}-{agent}"),"name":format!("{id} · {label}"),"harness":agent,"extensions":[entry]});
            if agent == "pi" {
                declaration["codemode"] = json!("on");
            } else {
                declaration["dap"] = json!(["resume-adapter"]);
            }
            suites.push(declaration);
        }
        let dap_directory = root.path().join("native catalog/dap");
        let write_dap = |command: &str| {
            common::write_suite_resource(&dap_directory, "resume-adapter", json!({"command":command, "languages":["rust"]}));
        };
        if agent == "omp" { write_dap("adapter-old"); }
        fs::write(root.path().join("suites.json"), json!({"suites":suites}).to_string()).unwrap();
        let file = native(root.path(),&herdr,agent,"native-full-identity-001");
        let panel = Panel::start(root.path(), &herdr);
        let zones = post(&panel,"/api/zones",json!({"id": root.path(), "path":root.path()})).await;
        let zone = zones["zones"][0]["id"].as_str().unwrap();
        let mut preset = task(agent, "Source A");
        preset["suite"] = json!(format!("first-suite-{agent}"));
        let saved = post(&panel,"/api/tasks",preset.clone()).await;
        let id = saved["tasks"][0]["id"].as_str().unwrap();
        create(&panel,zone,id).await;
        history(&panel,1).await;
        let initial = herdr.calls();
        let initial_args = initial.iter().find(|c| c["kind"] == "agent_start").unwrap()["args"].as_array().unwrap();
        assert_eq!(initial_args[..4], ["--model","provider/launch-model","--thinking","high"]);
        assert_suite_args(agent, &initial_args[4..], &old_suite_entry, root.path(), "old");
        assert_eq!(common::prompt_body(initial.iter().find(|c| c["kind"] == "agent_prompt").unwrap()),"/skill:start-only INITIAL ONLY\n\nUSER INPUT");
        preset["name"] = json!("Source A renamed");
        preset["suite"] = json!(format!("current-suite-{agent}"));
        let edited = request_json_over_tcp(panel.addr,"PUT",&format!("/api/tasks/{id}"),Some(&preset.to_string())).await;
        assert_eq!(edited.status,200,"{}",edited.body);
        drop(panel);
        catalog(root.path(),agent,"current",true);
        add_manager_fixed_extension(root.path(), agent);
        let panel = Panel::start(root.path(), &herdr);
        if agent == "omp" { write_dap("adapter-current"); }
        let offset = herdr.calls().len();
        let chat = herdr.chat_registration("native-full-identity-001");
        let result = post(&panel,"/api/chats/resume",chat.selection("native-full-identity-001", agent)).await;
        let resumed_chat = herdr.chat_registration("native-full-identity-001");
        assert_eq!(resumed_chat.chat_id, chat.chat_id);
        assert!(resumed_chat.token != chat.token);
        assert_eq!(result["outcome"],"restored");
        let calls = herdr.calls();
        let resumed = &calls[offset..];
        assert!(!resumed.iter().any(|c| c["kind"] == "agent_prompt" || c["kind"] == "agent_input"));
        let starts: Vec<_> = resumed.iter().filter(|c| c["kind"] == "agent_start").collect();
        assert_eq!(starts.len(), 1);
        let args = starts[0]["args"].as_array().unwrap();
        let (environment, native) = args.split_at(args.len() - 2);
        assert_eq!(native, [json!(if agent == "omp" {"--resume"} else {"--session"}), json!(file)]);
        assert_suite_args(agent, environment, &current_suite_entry, root.path(), "current");
    }
}

// Task optional selection was removed at the Suite cutover; invalid legacy
// request fields are covered by initial_suite_migration.rs.

// P5/P18: the missing file is real, not a replacement mapping or adapter error.
// Both fixed and second fixed entries must be independently removable while
// the other literal entry remains; strict creation must not submit an agent.
#[tokio::test]
async fn missing_entrypoints_preserve_other_extensions_on_resume_only() {
    for agent in ["pi", "omp"] {
        for broken in ["fixed", "b"] {
            entrypoint_case(agent, broken, "missing").await;
        }
    }
}

// P5: fixed identity/kind survives in the current catalog, but its entrypoint
// mapping is absent. Deleting a whole fixed declaration instead means it is no
// longer part of the latest fixed set, not a recoverable historical snapshot.
#[tokio::test]
async fn missing_fixed_entry_mappings_are_item_local() {
    for agent in ["pi", "omp"] {
        for broken in ["fixed", "b"] {
            entrypoint_case(agent, broken, "mapping").await;
        }
    }
}

// P5: exclusive Windows handles produce an actual PermissionDenied/sharing
// failure at File::open, not NotFound. The production file check stays real.
#[cfg(windows)]
#[tokio::test]
async fn unreadable_fixed_entries_keep_the_other_valid_item() {
    for agent in ["pi", "omp"] {
        for broken in ["fixed", "b"] {
            entrypoint_case(agent, broken, "unreadable").await;
        }
    }
}

async fn entrypoint_case(agent: &str, broken: &str, failure: &str) {
    let root = TempDir::new("filter unavailable entry");
    let herdr = HerdrFixture::new("filter unavailable entry herdr");
    configure(root.path(), &herdr);
    catalog(root.path(), agent, "valid", true);
    let file = native(root.path(), &herdr, agent, "native-filter-entry");
    let panel = Panel::start(root.path(), &herdr);
    let zones = post(&panel, "/api/zones", json!({"id": root.path(), "path":root.path()})).await;
    let zone = zones["zones"][0]["id"].as_str().unwrap();
    let saved = post(&panel, "/api/tasks", task(agent, "Entry source")).await;
    let id = saved["tasks"][0]["id"].as_str().unwrap();
    create(&panel, zone, id).await;
    history(&panel, 1).await;
    let preview = post(&panel, "/api/chats/preview", json!({"zone":zone,"taskId":id})).await;
    let broken_file = root.path().join(format!("{agent}-{broken}-valid.ts"));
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
    let chat = herdr.chat_registration("native-filter-entry");
    unregister(&panel, &chat).await;
    let result = post(&panel, "/api/chats/resume", chat.selection("native-filter-entry", agent)).await;
    let after_resume = herdr.calls().len();
    let rejected = post_json_over_tcp(panel.addr, "/api/chats", &json!({"zone":zone,"taskId":id,"chatId":preview["chatId"],"input":"must not start"}).to_string()).await;
    assert_eq!(rejected.status, 500, "{}", rejected.body);
    assert_eq!(serde_json::from_str::<Value>(&rejected.body).unwrap()["code"], "extension-entrypoint-invalid");
    assert_eq!(herdr.calls().len(), after_resume);
    assert_eq!(result["outcome"], "restored");
    assert!(result["message"].as_str().unwrap().contains("恢复存在降级"));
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
    assert_eq!(resumed.iter().find(|c| c["kind"] == "agent_start").unwrap()["args"], expected_args(agent, json!(["--no-extensions","--extension",root.path().join(format!("{agent}-{valid}-valid.ts")),"--extension",root.path().join(format!("{agent}-connect-bot-valid.ts")),if agent == "omp" {"--resume"} else {"--session"},file])));
    assert!(!resumed.iter().any(|c| c["kind"] == "agent_prompt" || c["kind"] == "agent_input"));
}

// Both optional files disappear, but connect-bot stays in the launch command.
// Native readiness without its registration cannot confirm Resume.
#[tokio::test]
async fn connect_only_explicit_environment_still_requires_admission() {
    for agent in ["pi", "omp"] {
        let root = TempDir::new("empty explicit environment");
        let herdr = HerdrFixture::new("empty explicit environment herdr");
        configure(root.path(), &herdr);
        catalog(root.path(), agent, "valid", true);
        let file = native(root.path(), &herdr, agent, "native-empty-explicit");
        let panel = Panel::start(root.path(), &herdr);
        let zones = post(&panel, "/api/zones", json!({"id": root.path(), "path":root.path()})).await;
        let zone = zones["zones"][0]["id"].as_str().unwrap();
        let saved = post(&panel, "/api/tasks", task(agent, "Empty source")).await;
        create(&panel, zone, saved["tasks"][0]["id"].as_str().unwrap()).await;
        history(&panel, 1).await;
        for id in ["fixed", "b"] { fs::remove_file(root.path().join(format!("{agent}-{id}-valid.ts"))).unwrap(); }
        let chat = herdr.chat_registration("native-empty-explicit");
        unregister(&panel, &chat).await;
        herdr.set_behavior(json!({"manual_launch_events":true,"native_session":{"source":format!("herdr:{agent}"),"agent":agent,"kind":"path","value":file}}));
        let before = herdr.calls().len();
        drop(panel);
        let config = herdr_bot::Config::load(&root.path().join("panel.toml")).unwrap();
        let server = common::TestServer::start_app(herdr_bot::app(&config)).await;
        let addr = server.addr();
        let selection = chat.selection("native-empty-explicit", agent).to_string();
        let pending = tokio::spawn(async move { post_json_over_tcp(addr, "/api/chats/resume", &selection).await });
        assert!(common::wait_until(Duration::from_secs(5), || common::read_json_lines(&herdr.path().join("started.jsonl")).len() == 2).await);
        let launch_records = common::read_json_lines(&herdr.path().join("tab-launches.jsonl"));
        let launch = launch_records.last().unwrap();
        let report = json!({"kind":"launch_identity","sessionId":"native-empty-explicit","data":{
            "launchId":launch["launch"],"targetId":launch["target"],"agentType":agent,"cwd":root.path(),"pid":43127,"sessionFile":file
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
        assert_eq!(resumed.iter().find(|c| c["kind"] == "agent_start").unwrap()["args"], expected_args(agent, json!(["--no-extensions","--extension",root.path().join(format!("{agent}-connect-bot-valid.ts")),if agent == "omp" {"--resume"} else {"--session"},file])));
        assert!(!resumed.iter().any(|c| ["agent_prompt","agent_input","agent_focus"].contains(&c["kind"].as_str().unwrap())));
    }
}

// P10: save valid trigger choices before removing either the model or the Skill
// from the current catalog. Resolving the whole preset would wrongly block
// restoration. The external start must still receive the selected environment;
// the same stale Task must remain invalid for ordinary creation.
#[tokio::test]
async fn invalid_model_or_initial_skill_does_not_block_environment_restoration() {
    for agent in ["pi", "omp"] {
        for missing in ["model", "skill"] {
            let root = TempDir::new("invalid trigger restore");
            let herdr = HerdrFixture::new("invalid trigger restore herdr");
            configure(root.path(), &herdr);
            catalog(root.path(), agent, "valid", true);
            let file = native(root.path(), &herdr, agent, "native-trigger-independent");
            let panel = Panel::start(root.path(), &herdr);
            let zones = post(&panel,"/api/zones",json!({"id": root.path(), "path":root.path()})).await;
            let zone = zones["zones"][0]["id"].as_str().unwrap().to_owned();
            let saved = post(&panel,"/api/tasks",task(agent, "Source")).await;
            let id = saved["tasks"][0]["id"].as_str().unwrap();
            create(&panel,&zone,id).await;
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
            let chat = herdr.chat_registration("native-trigger-independent");
            let result = post(&panel,"/api/chats/resume",chat.selection("native-trigger-independent", agent)).await;
            assert_eq!(result["outcome"],"restored");
            let calls = herdr.calls();
            let calls = &calls[offset..];
            assert!(!calls.iter().any(|c| c["kind"] == "agent_prompt"));
            assert_eq!(calls.iter().find(|c| c["kind"] == "agent_start").unwrap()["args"],expected_args(agent, json!(["--no-extensions","--extension",root.path().join(format!("{agent}-fixed-valid.ts")),"--extension",root.path().join(format!("{agent}-b-valid.ts")),"--extension",root.path().join(format!("{agent}-connect-bot-valid.ts")),if agent == "omp" {"--resume"} else {"--session"},file])));
            let preview = post(&panel,"/api/chats/preview",json!({"zone":zone,"taskId":id})).await;
            let before = herdr.calls().len();
            let rejected = post_json_over_tcp(panel.addr,"/api/chats",&json!({"zone":zone,"taskId":id,"chatId":preview["chatId"],"input":"must not start"}).to_string()).await;
            assert_eq!(rejected.status,400,"{}",rejected.body);
            assert_eq!(serde_json::from_str::<Value>(&rejected.body).unwrap()["code"],if missing == "model" { "task-model-invalid" } else { "task-skill-invalid" });
            assert_eq!(herdr.calls().len(),before);
        }
    }
}

// Sharing a native ID grants no authority over another Chat's source or memo.
// Exercise both registration orders and a write while creation awaits evidence.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn intake_orders_and_concurrent_writes_preserve_each_chats_source_time_and_memo() {
    for order in ["register-first", "creation-first", "concurrent"] {
        let root = TempDir::new(order);
        let herdr = HerdrFixture::new("source isolation herdr");
        configure(root.path(), &herdr);
        catalog(root.path(), "omp", "merge", true);
        let id = "native-shared-full-prefix-001";
        let file = native(root.path(), &herdr, "omp", id);
        let original_native = fs::read(&file).unwrap();
        let panel = Panel::start(root.path(), &herdr);
        let zones = post(&panel, "/api/zones", json!({"id":root.path(),"path":root.path()})).await;
        let zone = zones["zones"][0]["id"].as_str().unwrap();
        let saved = post(&panel, "/api/tasks", task("omp", "Same display name")).await;
        let source_a = saved["tasks"][0]["id"].as_str().unwrap();
        let saved = post(&panel, "/api/tasks", task("omp", "Same display name")).await;
        let source_b = saved["tasks"][1]["id"].as_str().unwrap();
        let external_data = json!({"cwd":root.path(),"sessionName":"Same name","agentType":"omp","sessionFile":file,
            "originalWorkspaceId":"w-target"});
        let mut forged = external_data.clone();
        forged["sourceTaskId"] = json!(source_b);
        let reply = post_json_over_tcp(panel.addr, "/api/sessions/events", &json!({"kind":"register","sessionId":id,"data":forged}).to_string()).await;
        assert_eq!(reply.status, 400, "{}", reply.body);
        assert_eq!(serde_json::from_str::<Value>(&reply.body).unwrap()["code"], "invalid-native-session");
        let (managed, manual) = match order {
            "register-first" => {
                let manual = ChatCredentials::register(panel.addr, id, external_data).await;
                create(&panel, zone, source_a).await;
                (herdr.chat_registration(id), manual)
            }
            "creation-first" => {
                create(&panel, zone, source_a).await;
                (herdr.chat_registration(id), ChatCredentials::register(panel.addr, id, external_data).await)
            }
            _ => {
                let release = root.path().join("release-native");
                herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"path","value":file},
                    "native_session_gate":{"wait_for_file":release,"timeout_ms":10000}}));
                let pending = accept_creation(&panel, zone, source_a).await;
                assert!(common::wait_until(Duration::from_secs(5), || herdr.calls().iter().any(|c| c["kind"] == "agent_get")).await);
                assert!(!herdr.calls().iter().any(|c| c["kind"] == "agent_prompt"));
                let manual = ChatCredentials::register(panel.addr, id, external_data).await;
                fs::write(&release, b"release").unwrap();
                finish_creation(&panel, &pending).await;
                (herdr.chat_registration(id), manual)
            }
        };
        assert_ne!(managed.chat_id, manual.chat_id);
        let before = history(&panel, 2).await;
        let first_times: Vec<_> = before["sessions"].as_array().unwrap().iter()
            .map(|row| (row["chatId"].clone(), row["firstRecordedAt"].clone())).collect();
        memo(&panel, &managed.chat_id, "first memo\n保留").await;
        memo(&panel, &manual.chat_id, "independent memo").await;
        create(&panel, zone, source_b).await;
        let other_managed = herdr.chat_registration(id);
        assert_ne!(other_managed.chat_id, managed.chat_id);
        assert_ne!(other_managed.chat_id, manual.chat_id);
        let before = history(&panel, 3).await;
        drop(panel);

        let panel = Panel::start(root.path(), &herdr);
        assert_eq!(read(&panel, "/api/chats/history").await, before);
        for (chat, memo_text) in [(&managed, "first memo\n保留"), (&manual, "independent memo")] {
            let row = before["sessions"].as_array().unwrap().iter().find(|row| row["chatId"] == chat.chat_id).unwrap();
            assert_eq!(row["memo"], memo_text);
            assert_eq!(row["firstRecordedAt"], first_times.iter().find(|(chat_id, _)| chat_id == &row["chatId"]).unwrap().1);
            assert_eq!(row["records"].as_array().unwrap().len(), 1);
            assert_eq!(row["records"][0]["sessionId"], id);
            let offset = herdr.calls().len();
            let result = post(&panel, "/api/chats/resume", chat.selection(id, "omp")).await;
            assert_eq!(result["outcome"], "restored");
            let calls = herdr.calls();
            let start = calls[offset..].iter().find(|c| c["kind"] == "agent_start").unwrap();
            let mut expected = Vec::new();
            if chat.chat_id == managed.chat_id {
                expected.push(json!("--no-extensions"));
                for item in ["omp-fixed-merge.ts", "omp-b-merge.ts"] {
                    expected.extend([json!("--extension"), json!(root.path().join(item))]);
                }
            }
            expected.extend([json!("--extension"), json!(root.path().join("omp-connect-bot-merge.ts")), json!("--resume"), json!(file)]);
            assert_eq!(start["args"], json!(expected));
            assert_eq!(herdr.chat_registration(id).chat_id, chat.chat_id);
            assert!(!calls[offset..].iter().any(|call| call["kind"] == "agent_prompt"));
        }
        assert_eq!(read(&panel, "/api/chats/history").await, before);
        assert_eq!(fs::read(&file).unwrap(), original_native);
    }
}

// Migrated history, external admission, and a deleted Task all require the
// mandatory connection without guessing a source from the title or cwd.
#[tokio::test]
async fn missing_source_and_deleted_task_load_only_connect_bot_without_guessing() {
    for agent in ["pi", "omp"] {
        for scenario in ["migrated", "external", "deleted"] {
            let root = TempDir::new("native discovery");
            let herdr = HerdrFixture::new("native discovery herdr");
            configure(root.path(), &herdr);
            catalog(root.path(), agent, "discovery", true);
            let file = native(root.path(), &herdr, agent, "native-discovery-full-001");
            let panel = Panel::start(root.path(), &herdr);
            let zones = post(&panel, "/api/zones", json!({"id": root.path(), "path":root.path()})).await;
            let saved = post(&panel, "/api/tasks", task(agent, "Same name")).await;
            let source = saved["tasks"][0]["id"].as_str().unwrap();
            let id = "native-discovery-full-001";
            let chat_id = match scenario {
                "migrated" => {
                    fs::write(root.path().join("history.json"), serde_json::to_vec(&json!([{
                        "chatId":"migrated-chat","sessionName":"Same name","agentType":agent,"cwd":root.path(),
                        "firstRecordedAt":123,"originalWorkspaceId":"w-target",
                        "records":[{"sessionId":id,"agentType":agent,"cwd":root.path(),"firstRecordedAt":123,"sessionFile":file}]
                    }])).unwrap()).unwrap();
                    "migrated-chat".to_owned()
                }
                "external" => ChatCredentials::register(panel.addr, id, json!({
                    "sessionName":"Same name","agentType":agent,"cwd":root.path(),"sessionFile":file,
                    "originalWorkspaceId":"w-target"
                })).await.chat_id,
                "deleted" => {
                    create(&panel, zones["zones"][0]["id"].as_str().unwrap(), source).await;
                    history(&panel, 1).await;
                    let reply = request_json_over_tcp(panel.addr, "DELETE", &format!("/api/tasks/{source}"), None).await;
                    assert_eq!(reply.status, 200, "{}", reply.body);
                    post(&panel, "/api/tasks", task(agent, "Same name")).await;
                    herdr.chat_registration(id).chat_id
                }
                _ => unreachable!(),
            };
            drop(panel);
            let before = fs::read(root.path().join("history.json")).unwrap();
            let panel = Panel::start(root.path(), &herdr);
            let offset = herdr.calls().len();
            let result = post(&panel, "/api/chats/resume", chat_selection(&chat_id, id, agent)).await;
            assert_eq!(herdr.chat_registration(id).chat_id, chat_id);
            assert_eq!(result["outcome"], "restored", "{agent}/{scenario}: {result}");
            assert_eq!(result["degradations"].as_array().unwrap().len(), 1, "{result}");
            let degradation = &result["degradations"][0];
            assert_eq!(degradation["element"], "extensions");
            assert!(degradation["reason"].as_str().unwrap().contains(if scenario == "deleted" { "已删除" } else { "缺少来源 Task" }), "{result}");
            assert!(degradation["strategy"].as_str().unwrap().contains("connect-bot"), "{result}");
            let calls = herdr.calls();
            assert_eq!(calls[offset..].iter().find(|c| c["kind"] == "agent_start").unwrap()["args"],
                json!(["--extension",root.path().join(format!("{agent}-connect-bot-discovery.ts")),
                    if agent == "omp" { "--resume" } else { "--session" }, file]), "{agent}/{scenario}");
            assert!(!calls[offset..].iter().any(|c| c["kind"] == "agent_prompt"));
            assert_eq!(fs::read(root.path().join("history.json")).unwrap(), before);
        }
    }
}

// Public reads must not initialize or enrich storage. The migrated fixture
// has no source, no name_from_zone, and no Task or zone files.
// Compare bytes AND modification time across requests and actual process restarts;
// transient Workspace labels may change, but the persisted stable ID must not.
#[tokio::test]
async fn history_reads_only_resolve_workspace_names_without_any_persistent_enrichment() {
    let root = TempDir::new("history read integrity");
    let herdr = HerdrFixture::new("history read integrity herdr");
    configure(root.path(), &herdr);
    catalog(root.path(), "pi", "read-only", true);
    let catalog_bytes = fs::read(root.path().join("options.toml")).unwrap();
    let history_file = root.path().join("history.json");
    let bytes = serde_json::to_vec_pretty(&json!([{
        "chatId":"migrated-independent-chat","sessionName":"Same name","agentType":"pi",
        "cwd":root.path(),"firstRecordedAt":123,"originalWorkspaceId":"w-stable","memo":"  unchanged\n备注  ",
        "records":[{"sessionId":"native-independent-001","agentType":"pi","cwd":root.path(),"firstRecordedAt":123}],
        "futureMetadata":{"opaque":"preserved unknown extension"}
    }])).unwrap();
    fs::write(&history_file, &bytes).unwrap();
    let modified = fs::metadata(&history_file).unwrap().modified().unwrap();
    for label in [Some("Original name"), Some("Renamed live name"), None] {
        herdr.set_workspaces(json!([
            {"workspace_id":"w-stable", "label":label.unwrap_or("Name lookup unavailable")},
            {"workspace_id":"w-decoy", "label":"Original name", "focused":true}
        ]));
        herdr.set_behavior(json!({"fail_workspace_list":label.is_none()}));
        let panel = Panel::start(root.path(), &herdr);
        for _ in 0..3 {
            let view = read(&panel, "/api/chats/history").await;
            let row = &view["sessions"][0];
            assert_eq!(row["chatId"], "migrated-independent-chat");
            assert_eq!(row["records"][0]["sessionId"], "native-independent-001");
            assert_eq!(row["originalWorkspaceId"], "w-stable");
            assert_eq!(row["originalWorkspaceName"], json!(label));
            assert_eq!(row["memo"], "  unchanged\n备注  ");
            assert!(row.get("sourceTaskId").is_none());
            assert_eq!(fs::read(&history_file).unwrap(), bytes);
            assert_eq!(fs::metadata(&history_file).unwrap().modified().unwrap(), modified);
            assert_eq!(fs::read(root.path().join("options.toml")).unwrap(), catalog_bytes);
            for absent in ["tasks.json", "zones.json"] {
                assert!(!root.path().join(absent).exists(), "read initialized {absent}");
            }
        }
        drop(panel);
    }
    fs::remove_file(&history_file).unwrap();
    let panel = Panel::start(root.path(), &herdr);
    assert_eq!(read(&panel, "/api/chats/history").await["total"], 0);
    assert!(!history_file.exists(), "empty history read initialized persistence");
}

// P46/S2: a readable, selected Suite is not a broken authority document.
// Removing its declared extension after actual launch must not admit Resume to
// the default-discovery path. The native cross-repo runner separately verifies
// both faults against the installed host.
#[tokio::test]
async fn resume_rejects_unavailable_declared_suite_resources_before_starting() {
    let root = TempDir::new("unavailable declared suite resource");
    let herdr = HerdrFixture::new("unavailable suite herdr");
    configure(root.path(), &herdr);
    catalog(root.path(), "omp", "valid", true);
    let entry = root.path().join("declared-available.ts");
    fs::write(&entry, "export default function () {}\n").unwrap();
    fs::write(root.path().join("suites.json"), json!({"suites":[{
        "id":"selected-omp", "name":"Selected · OMP", "harness":"omp", "extensions":[entry]
    }]}).to_string()).unwrap();
    let session = "native-declared-resource-001";
    native(root.path(), &herdr, "omp", session);
    let panel = Panel::start(root.path(), &herdr);
    let zones = post(&panel, "/api/zones", json!({"id":"owned-pstack-zone", "path":root.path()})).await;
    let zone = zones["zones"][0]["id"].as_str().unwrap();
    let mut preset = task("omp", "Known source");
    preset["suite"] = json!("selected-omp");
    let saved = post(&panel, "/api/tasks", preset).await;
    create(&panel, zone, saved["tasks"][0]["id"].as_str().unwrap()).await;
    history(&panel, 1).await;
    let chat = herdr.chat_registration(session);
    unregister(&panel, &chat).await;
    let history_path = root.path().join("history.json");
    let before = fs::read(&history_path).unwrap();
    fs::remove_file(entry).unwrap();
    let offset = herdr.calls().len();
    let reply = post_json_over_tcp(panel.addr, "/api/chats/resume", &chat.selection(session, "omp").to_string()).await;
    let response: Value = serde_json::from_str(&reply.body).unwrap();
    let calls = herdr.calls();
    assert!(reply.status >= 400 && response["outcome"] == "failed" && response["stage"] == "settings",
        "{response}; observed host calls: {:?}", &calls[offset..]);
    assert!(response["message"].as_str().unwrap().contains("declared-available.ts"), "{response}");
    assert!(response["target"].is_null(), "{response}");
    assert!(!calls[offset..].iter().any(|c| matches!(c["kind"].as_str(), Some("tab_create" | "agent_start" | "agent_prompt"))), "{calls:?}");
    assert_eq!(fs::read(history_path).unwrap(), before);
}

// Broken Task storage or Suite may fall back to connect-bot alone. If the
// catalog or its mandatory entry is unusable, Resume must fail before launch.
#[tokio::test]
async fn resume_degrades_optional_environment_but_never_the_mandatory_connection() {
    for agent in ["pi", "omp"] {
        for mechanism in ["tasks-corrupt", "tasks-unreadable", "catalog-parse", "catalog-unreadable", "suite-invalid", "connect-missing-entry", "connect-missing-file"] {
            let root = TempDir::new("resume storage failures");
            let herdr = HerdrFixture::new("resume storage failure herdr");
            configure(root.path(), &herdr);
            catalog(root.path(), agent, "failures", true);
            let id = "native-error-full-001";
            let file = native(root.path(), &herdr, agent, id);
            let panel = Panel::start(root.path(), &herdr);
            let zones = post(&panel, "/api/zones", json!({"id": root.path(), "path":root.path()})).await;
            let zone = zones["zones"][0]["id"].as_str().unwrap();
            let mut preset = task(agent, "Source");
            let label = if agent == "pi" { "Pi" } else { "OMP" };
            let mut suite = json!({"id":format!("chosen-{agent}"),"name":format!("Chosen Suite · {label}"),"harness":agent});
            if agent == "pi" { suite["codemode"] = json!("on"); }
            if mechanism == "suite-invalid" {
                fs::write(root.path().join("suites.json"), json!({"suites":[suite]}).to_string()).unwrap();
                preset["suite"] = json!(format!("chosen-{agent}"));
            }
            let saved = post(&panel, "/api/tasks", preset).await;
            let source = saved["tasks"][0]["id"].as_str().unwrap();
            create(&panel, zone, source).await;
            history(&panel, 1).await;
            let preview = post(&panel,"/api/chats/preview",json!({"zone":zone,"taskId":source})).await;
            let history_bytes = fs::read(root.path().join("history.json")).unwrap();
            assert_eq!(serde_json::from_slice::<Value>(&history_bytes).unwrap()[0]["sourceTaskId"], source);
            let chat = herdr.chat_registration(id);
            unregister(&panel, &chat).await;
            let connect = root.path().join(format!("{agent}-connect-bot-failures.ts"));
            let affected = match mechanism {
                "connect-missing-file" => connect.clone(),
                "suite-invalid" => root.path().join("suites.json"),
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
                    Some(raw.replace(&format!("id = '{agent}-connect-bot'"), "id = 'not-the-required-connection'"))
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
            let response = post_json_over_tcp(panel.addr, "/api/chats/resume", &chat.selection(id, agent).to_string()).await;
            let result: Value = serde_json::from_str(&response.body).unwrap();
            let calls = herdr.calls();
            let resume_calls = &calls[offset..];
            if mechanism.starts_with("catalog") || mechanism.starts_with("connect") {
                assert_eq!(response.status, 502, "{agent}/{mechanism}: {result}");
                assert_eq!(result["outcome"], "failed");
                assert_eq!(result["stage"], "settings");
                assert_eq!(result["code"], "connect-bot-unavailable");
                assert!(resume_calls.is_empty());
            } else {
                assert_eq!(response.status, 200, "{agent}/{mechanism}: {result}");
                assert_eq!(result["outcome"], "restored");
                assert_eq!(herdr.chat_registration(id).chat_id, chat.chat_id);
                assert_eq!(result["degradations"].as_array().unwrap().len(), 1, "{result}");
                let warning = &result["degradations"][0];
                assert_eq!(warning["element"], "extensions");
                let reason = warning["reason"].as_str().unwrap();
                assert!(reason.contains(source) && reason.contains(if mechanism == "suite-invalid" { "Suite 配置" } else { "env config" }), "{result}");
                assert!(warning["strategy"].as_str().unwrap().contains("connect-bot"), "{result}");
                let starts: Vec<_> = resume_calls.iter().filter(|call| call["kind"] == "agent_start").collect();
                assert_eq!(starts.len(), 1);
                assert_eq!(starts[0]["args"], json!(["--extension",connect,if agent == "omp" { "--resume" } else { "--session" }, file]));
                assert_eq!(resume_calls.iter().filter(|call| call["kind"] == "tab_create").count(), 1);
                assert!(!resume_calls.iter().any(|call| call["kind"] == "agent_prompt" || call["kind"] == "agent_input"));
            }
            let offset = herdr.calls().len();
            let rejected = post_json_over_tcp(panel.addr, "/api/chats", &json!({"zone":zone,"taskId":source,"chatId":preview["chatId"],"input":"do not start"}).to_string()).await;
            assert!(rejected.status >= 400, "new Chat must not use Resume fallback: {}", rejected.body);
            assert_eq!(herdr.calls().len(), offset);
            assert_eq!(fs::read(root.path().join("history.json")).unwrap(), history_bytes);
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
