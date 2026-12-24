//! S2/S3: real process starts, public HTTP operations and independently prepared disk evidence.
#[path = "../common/mod.rs"]
mod common;
#[cfg(windows)]
#[path = "worker_launch.rs"]
mod worker_launch;

use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{HerdrFixture, HttpResponse, TempDir, get_over_tcp, post_json_over_tcp};
use serde_json::{Value, json};

struct Panel {
    child: Child,
    addr: SocketAddr,
    log: Arc<Mutex<Vec<u8>>>,
    readers: Vec<std::thread::JoinHandle<()>>,
}

fn command(root: &Path) -> Command {
    let mut command = backend_command(root, Path::new(env!("CARGO_BIN_EXE_pi-argonauts")));
    command.arg("--config").arg(root.join("pi-argonauts.toml"));
    command
}

fn backend_command(root: &Path, executable: &Path) -> Command {
    let metadata_dir = root.join("meta-data");
    fs::create_dir_all(&metadata_dir).unwrap();
    fs::write(
        metadata_dir.join("task-options.toml"),
        fs::read_to_string(common::test_metadata_file()).unwrap(),
    )
    .unwrap();
    let process_directory = root.join("unrelated process cwd");
    fs::create_dir_all(&process_directory).unwrap();
    let mut command = Command::new(executable);
    command
        .current_dir(process_directory)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

impl Panel {
    fn start(root: &Path, herdr: &HerdrFixture) -> Self {
        let panel = Self::start_backend(root);
        fs::write(herdr.path().join("launch_endpoint.txt"), panel.addr.to_string()).unwrap();
        panel
    }

    fn start_backend(root: &Path) -> Self {
        Self::spawn(&mut command(root))
    }

    fn spawn(command: &mut Command) -> Self {
        let mut child = command.spawn().expect("start real application");
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut readers = Vec::new();
        for source in [
            Box::new(child.stdout.take().unwrap()) as Box<dyn std::io::Read + Send>,
            Box::new(child.stderr.take().unwrap()) as Box<dyn std::io::Read + Send>,
        ] {
            let log = Arc::clone(&log);
            readers.push(std::thread::spawn(move || {
                let mut source = source;
                let mut buffer = [0; 4096];
                while let Ok(n) = source.read(&mut buffer) {
                    if n == 0 {
                        break;
                    }
                    log.lock().unwrap().extend_from_slice(&buffer[..n]);
                }
            }));
        }
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let text = String::from_utf8_lossy(&log.lock().unwrap()).into_owned();
            if let Some(addr) = text.lines().find_map(|line| {
                line.split("http://")
                    .nth(1)?
                    .trim_end_matches('/')
                    .parse()
                    .ok()
            }) {
                return Self { child, addr, log, readers };
            }
            if let Some(status) = child.try_wait().unwrap() {
                panic!("application exited {status}: {text}");
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("application did not start: {text}");
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    fn finish(mut self) -> String {
        self.child.kill().expect("stop owned backend");
        self.child.wait().expect("confirm owned backend exited");
        for reader in self.readers.drain(..) {
            reader.join().expect("drain owned backend output");
        }
        String::from_utf8_lossy(&self.log.lock().unwrap()).into_owned()
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        if !self.readers.is_empty() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn configure(root: &Path, herdr: &HerdrFixture, storage: Option<&str>) {
    let fixtures = common::repo_fixtures_dir();
    let script = fixtures.join("operations/success.bat");
    let operations = fixtures.join("operations");
    let mut config = format!(
        "core.server.listen_addr = '127.0.0.1:0'\n\n\
         [operations.start]\nscript = '{}'\nworking_directory = '{}'\n\n\
         [operations.stop]\nscript = '{}'\nworking_directory = '{}'\n\n\
         [mdns]\nenabled = false\n\n\
         [core.agent_host]\nactive = 'tui'\nimplementations.tui.entry = '{}'\nimplementations.tui.config = {{ workspace_name = 'bot-playground', executable = '{}' }}\n",
        script.display(),
        operations.display(),
        script.display(),
        operations.display(),
        fixtures.parent().unwrap().join("agent-host/herdr-tui/index.mts").display(),
        herdr.executable().display(),
    );
    if let Some(storage) = storage {
        config.push_str(&format!("\n[tasks]\nstorage_file = '{storage}'\n"));
    }
    fs::write(root.join("pi-argonauts.toml"), config).unwrap();
}

fn configure_delivery(root: &Path, herdr: &HerdrFixture) {
    fs::create_dir_all(root.join("backend/static")).unwrap();
    fs::write(root.join("backend/static/index.html"), "isolated deployment").unwrap();
    let roots = toml::Table::from_iter([
        ("project".into(), toml::Value::String(root.to_string_lossy().into_owned())),
        ("meta_data".into(), toml::Value::String("${core.roots.project}/meta-data".into())),
        ("data".into(), toml::Value::String("${core.roots.project}/.data".into())),
        ("dock_parent".into(), toml::Value::try_from(root).unwrap()),
    ]);
    let mut config: toml::Value = toml::from_str(include_str!("../../../pi-argonauts.toml")).unwrap();
    let local = json!({
        "core": {
            "server": {"listen_addr": "127.0.0.1:0"},
            "agent_host":common::tui(herdr.executable()),
            "roots": roots,
        },
        "mdns": {"enabled": false},
    });
    fs::write(root.join(config["local_file"].as_str().unwrap()), toml::to_string(&local).unwrap()).unwrap();
    let operations = common::repo_fixtures_dir().join("operations");
    for name in ["start", "stop"] {
        config["operations"][name]["script"] = toml::Value::String(
            operations
                .join("success.bat")
                .to_string_lossy()
                .into_owned(),
        );
        config["operations"][name]["working_directory"] =
            toml::Value::String(operations.to_string_lossy().into_owned());
    }
    fs::write(
        root.join("pi-argonauts.toml"),
        toml::to_string(&config).unwrap(),
    )
    .unwrap();
}

fn body(response: HttpResponse) -> Value {
    assert_eq!(response.status, 200, "{}", response.body);
    serde_json::from_str(&response.body).unwrap()
}

fn legacy_data(root: &Path, dock: &Path) -> Vec<u8> {
    let registry = serde_json::to_vec_pretty(&json!({"docks": [{"id":dock,"path": dock}]})).unwrap();
    fs::write(root.join("docks.json"), &registry).unwrap();
    fs::write(root.join("docks.json.tmp"), "old dock temporary").unwrap();
    fs::write(
        root.join("bot-templates.json"),
        r#"{"templates":[{"id":"legacy","name":"preserve me"}]}"#,
    )
    .unwrap();
    fs::write(
        root.join("bot-templates.json.tmp"),
        "old task temporary",
    )
    .unwrap();
    fs::create_dir(root.join("bot-sessions")).unwrap();
    fs::write(root.join("bot-sessions/old.jsonl"), "OLD CONTEXT").unwrap();
    fs::write(root.join("unrelated.txt"), "keep unrelated bytes\0\n").unwrap();
    registry
}

async fn save(panel: &Panel) -> Value {
    let input = json!({
        "name": "Fresh task", 
        "harness": "omp", "model": "default", "thinking": "default",
        "skill": null, "prompt": "fresh prompt\nsecond line"
    });
    body(post_json_over_tcp(panel.addr, "/api/tasks", &input.to_string()).await)["tasks"][0].clone()
}

async fn launch_agent(panel: &Panel, dock: &Path, task: &Value) -> Value {
    let preview = body(
        post_json_over_tcp(
            panel.addr,
            "/api/agents/preview",
            &json!({"dock": dock, "taskId": task["id"]}).to_string(),
        )
        .await,
    );
    let response = post_json_over_tcp(panel.addr, "/api/agents", &json!({
        "dock": dock, "taskId": task["id"], "agentNo": preview["agentNo"], "input": "new task"
    }).to_string()).await;
    assert_eq!(response.status, 202, "{}", response.body);
    let accepted: Value = serde_json::from_str(&response.body).unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let view = body(
            get_over_tcp(
                panel.addr,
                &format!("/api/agents/{}", accepted["launchId"].as_str().unwrap()),
            )
            .await,
        );
        if view["stage"] == "succeeded" {
            return view;
        }
        assert_ne!(view["stage"], "failed", "{view}");
        assert!(Instant::now() < deadline, "{view}");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

#[tokio::test]
async fn relocated_runtime_data_keeps_legacy_sources_beside_the_configuration() {
    let root = TempDir::new("relocated runtime markers");
    let herdr = HerdrFixture::new("relocated runtime calls");
    configure(root.path(), &herdr, None);
    let config = root.path().join("pi-argonauts.toml");
    let raw = fs::read_to_string(&config).unwrap();
    fs::write(&config, format!("core.roots.data = 'separate runtime'\n{raw}")).unwrap();
    fs::create_dir_all(root.path().join(".data")).unwrap();
    fs::write(root.path().join(".data/tasks.json"), b"{\"tasks\":[]}\n").unwrap();
    fs::write(root.path().join("docks.json"), b"{\"docks\":[]}\n").unwrap();
    let panel = Panel::start(root.path(), &herdr);
    assert_eq!(body(get_over_tcp(panel.addr, "/api/tasks").await)["tasks"], json!([]));
    assert!(root.path().join("separate runtime/.runtime-layout-v1").is_file());
    assert!(root.path().join("separate runtime/.definition-layout-v1-tasks").is_file());
    assert!(!root.path().join(".data/.runtime-layout-v1").exists());
    assert!(root.path().join("separate runtime/pi-argonauts.db").is_file());
    assert!(!root.path().join(".data/pi-argonauts.db").exists());
    assert_eq!(fs::read(root.path().join("separate runtime/docks.json")).unwrap(), b"{\"docks\":[]}\n");
    assert!(!root.path().join(".data/docks.json").exists());
    assert_eq!(fs::read(root.path().join("meta-data/tasks.json")).unwrap(), b"{\"tasks\":[]}\n");
    assert!(root.path().join("docks.json").is_file());
    assert!(root.path().join(".data/tasks.json").is_file());
}

fn native_snapshot(root: &Path) -> std::collections::BTreeMap<PathBuf, Option<Vec<u8>>> {
    fn visit(root: &Path, dir: &Path, entries: &mut std::collections::BTreeMap<PathBuf, Option<Vec<u8>>>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let relative = path.strip_prefix(root).unwrap().to_path_buf();
            if path.is_dir() {
                entries.insert(relative, None);
                visit(root, &path, entries);
            } else {
                entries.insert(relative, Some(fs::read(path).unwrap()));
            }
        }
    }
    let mut entries = std::collections::BTreeMap::new();
    visit(root, root, &mut entries);
    entries
}

// P23/P25, S4: public launches leave the complete old native tree unchanged;
// the actual delivered executable is stopped/restarted, not an in-process store double.
#[tokio::test]
async fn default_and_delivered_launches_leave_old_native_tree_unchanged() {
    for delivered in [false, true] {
        let root = TempDir::new("runtime fresh launches");
        let herdr = HerdrFixture::new("runtime fresh launch calls");
        if delivered {
            configure_delivery(root.path(), &herdr);
        } else {
            configure(root.path(), &herdr, None);
        }
        let dock = root.path().join("dock");
        fs::create_dir(&dock).unwrap();
        assert!(!root.path().join(".data").exists());
        let panel = Panel::start(root.path(), &herdr);
        body(
            post_json_over_tcp(panel.addr, "/api/docks", &json!({"id": dock, "path": dock}).to_string()).await,
        );
        let task = save(&panel).await;
        assert!(root.path().join("meta-data/tasks.json").is_file());
        assert!(root.path().join(".data/docks.json").is_file());
        // P25/S4: legacy main + nested sidecar bytes and directory inventory are
        // independent literals, not files produced by the implementation.
        let native = root.path().join(".data/bot-sessions");
        fs::create_dir_all(native.join("old-session/records/empty")).unwrap();
        fs::write(native.join("old-session/context.jsonl"), b"{\"type\":\"session\",\"id\":\"old-native\"}\n").unwrap();
        fs::write(native.join("old-session/records/tool.bin"), b"\0old-sidecar\xff\r\n").unwrap();
        let before = native_snapshot(&native);
        let first = launch_agent(&panel, &dock, &task).await;
        let second = launch_agent(&panel, &dock, &task).await;
        assert_ne!(first["launchId"], second["launchId"]);
        assert!(first["agentId"].is_string() && second["agentId"].is_string());
        assert_ne!(first["agentId"], second["agentId"]);
        let data = root.path().join(".data");
        assert!(!data.join("session-history.json").exists());
        let stored = common::history_snapshot(&data);
        for agent in [&first, &second] {
            let session = stored["sessions"].as_array().unwrap().iter()
                .find(|entry| entry["agentId"] == agent["agentId"]).unwrap();
            assert_eq!(session["sourceTaskId"], task["id"]);
            assert_eq!(session["launchOptions"]["input"], "new task");
        }
        let starts: Vec<Value> = herdr
            .calls()
            .into_iter()
            .filter(|call| call["kind"] == "agent_start")
            .collect();
        assert_eq!(starts.len(), 2);
        let connect_entry = common::test_metadata_file().with_file_name("omp-connect-argo.ts");
        for start in starts {
            let args = start["args"].as_array().unwrap();
            assert_eq!(args[0], "--no-extensions");
            let connect_count = args.windows(2).filter(|pair| {
                pair[0] == "--extension" && pair[1].as_str().map(Path::new) == Some(connect_entry.as_path())
            }).count();
            assert_eq!(connect_count, 1, "managed OMP startup must load connect-argo exactly once");
        }
        assert!(!root.path().join("bot-sessions").exists());
        assert_eq!(native_snapshot(&native), before, "P25: old main and sidecars unchanged");
        drop(panel);
        for _ in 0..2 {
            let restarted = Panel::start(root.path(), &herdr);
            assert_eq!(
                body(get_over_tcp(restarted.addr, "/api/tasks").await)["tasks"],
                json!([task.clone()])
            );
            assert_eq!(common::history_snapshot(&data), stored);
            assert_eq!(native_snapshot(&native), before, "P25: restart must not touch old native files");
        }
    }
}

// P41/P46. Save through HTTP only after the legacy cutover, then actually stop and
// start the executable twice. A repeated reset or old-location fallback loses the saved literal.
#[tokio::test]
async fn default_and_explicit_task_locations_survive_two_restarts_without_legacy_fallback() {
    for explicit in [None, Some("private/tasks.json")] {
        let root = TempDir::new("runtime persistence restart");
        let herdr = HerdrFixture::new("runtime restart calls");
        configure(root.path(), &herdr, explicit);
        let dock = root.path().join("dock");
        fs::create_dir(&dock).unwrap();
        legacy_data(root.path(), &dock);
        let storage = root
            .path()
            .join(explicit.unwrap_or("meta-data/tasks.json"));
        let session = storage
            .parent()
            .unwrap()
            .join("bot-sessions/new-session/context.jsonl");
        let saved = {
            let panel = Panel::start(root.path(), &herdr);
            assert_eq!(
                body(get_over_tcp(panel.addr, "/api/tasks").await)["tasks"],
                json!([])
            );
            let saved = save(&panel).await;
            assert_eq!(saved["prompt"], "fresh prompt\nsecond line");
            assert!(storage.is_file());
            fs::create_dir_all(session.parent().unwrap()).unwrap();
            fs::write(&session, b"NEW SESSION\0\n").unwrap();
            saved
        };
        // Reappearing legacy files must never become a fallback or trigger a second cleanup.
        fs::write(
            root.path().join("bot-templates.json"),
            "invalid old task source",
        )
        .unwrap();
        fs::write(root.path().join("docks.json"), "invalid old dock source").unwrap();
        for _ in 0..2 {
            let restarted = Panel::start(root.path(), &herdr);
            assert_eq!(
                body(get_over_tcp(restarted.addr, "/api/tasks").await)["tasks"],
                json!([saved.clone()])
            );
            assert_eq!(
                body(
                    get_over_tcp(
                        restarted.addr,
                        &format!("/api/tasks/{}", saved["id"].as_str().unwrap())
                    )
                    .await
                )["task"],
                saved
            );
            assert_eq!(
                body(get_over_tcp(restarted.addr, "/api/docks").await)["docks"],
                json!([{"id":dock,"path": dock}])
            );
            assert_eq!(fs::read(&session).unwrap(), b"NEW SESSION\0\n");
        }
        fs::remove_file(&storage).unwrap();
        fs::remove_file(root.path().join(".data/docks.json")).unwrap();
        let restarted = Panel::start(root.path(), &herdr);
        assert_eq!(
            body(get_over_tcp(restarted.addr, "/api/tasks").await)["tasks"],
            json!([])
        );
        assert_eq!(
            body(get_over_tcp(restarted.addr, "/api/docks").await)["docks"],
            json!([])
        );
        assert_eq!(
            fs::read(root.path().join("bot-templates.json")).unwrap(),
            b"invalid old task source"
        );
        assert_eq!(
            fs::read(root.path().join("docks.json")).unwrap(),
            b"invalid old dock source"
        );
        if explicit.is_some() {
            assert!(!root.path().join(".data/tasks.json").exists());
        }
    }
}

#[tokio::test]
async fn missing_database_starts_empty_without_importing_or_restoring_history() {
    let root = TempDir::new("empty database startup");
    let herdr = HerdrFixture::new("empty database calls");
    configure(root.path(), &herdr, None);
    let data = root.path().join(".data");
    let database = data.join("pi-argonauts.db");
    let source = data.join("session-history.json");
    let archive = data.join("archive/session-history.20261217-153000.json");
    let legacy = br#"{"version":1,"agents":[{"agentId":"old","firstRecordedAt":1}],"sessions":[{"harness":"pi","sessionId":"old-native","agentId":"old","firstRecordedAt":1}]}"#;
    fs::create_dir(&data).unwrap();
    fs::write(&source, legacy).unwrap();

    for path in [&source, &archive] {
        if path == &archive {
            fs::remove_file(&database).unwrap();
            fs::create_dir(archive.parent().unwrap()).unwrap();
            fs::rename(&source, &archive).unwrap();
        }
        let panel = Panel::start(root.path(), &herdr);
        let history = body(get_over_tcp(panel.addr, "/api/agents/history").await);
        assert_eq!(history["total"], 0);
        assert_eq!(history["sessions"], json!([]));
        assert_eq!(common::history_snapshot(&data), json!({"version":1,"agents":[],"sessions":[]}));
        let db = rusqlite::Connection::open_with_flags(&database, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let version: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0)).unwrap();
        assert_eq!(version, 4);
        drop(db);
        common::AgentCredentials::register(panel.addr, "new-native", json!({"harness":"pi", "cwd":root.path()})).await;
        panel.finish();
        let stored = common::history_snapshot(&data);
        assert_eq!(stored["sessions"][0]["sessionId"], "new-native");
        assert_eq!(fs::read(path).unwrap(), legacy);
        assert_eq!(source.exists(), path == &source, "startup must not write legacy history");
    }
}

#[test]
fn startup_refuses_unmigrated_history_even_when_the_new_database_exists() {
    let root = TempDir::new("project rename");
    let herdr = HerdrFixture::new("project rename calls");
    configure(root.path(), &herdr, None);
    let data = root.path().join(".data");
    fs::create_dir(&data).unwrap();
    let old = data.join("herdr-bot.db");
    let new = data.join("pi-argonauts.db");
    fs::write(&old, b"original history").unwrap();
    let diagnostic = startup_failure(root.path());
    assert!(diagnostic.contains("herdr-bot.db") && diagnostic.contains("core.roots.data"), "{diagnostic}");
    assert!(!new.exists());
    common::seed_history(&data, json!({"agents": [], "sessions": []}));
    let before = fs::read(&new).unwrap();
    assert!(startup_failure(root.path()).contains("herdr-bot.db"));
    assert_eq!(fs::read(&old).unwrap(), b"original history");
    assert_eq!(fs::read(&new).unwrap(), before);
}

#[test]
fn startup_rejects_damaged_or_incompatible_database_without_replacing_it() {
    let root = TempDir::new("invalid database startup");
    let herdr = HerdrFixture::new("invalid database calls");
    configure(root.path(), &herdr, None);
    let data = root.path().join(".data");
    fs::create_dir(&data).unwrap();
    let database = data.join("pi-argonauts.db");
    let rejected = || {
        let before = fs::read(&database).unwrap();
        let diagnostic = startup_failure(root.path());
        assert!(diagnostic.contains("pi-argonauts.db"), "{diagnostic}");
        assert_eq!(fs::read(&database).unwrap(), before);
        diagnostic
    };
    fs::write(&database, b"not a SQLite database\0").unwrap();
    rejected();
    fs::remove_file(&database).unwrap();
    let db = rusqlite::Connection::open(&database).unwrap();
    db.execute_batch("CREATE TABLE unrelated(value TEXT); INSERT INTO unrelated VALUES ('preserve me');").unwrap();
    drop(db);
    rejected();
    rusqlite::Connection::open(&database).unwrap().pragma_update(None, "user_version", 1).unwrap();
    let diagnostic = rejected();
    assert!(diagnostic.contains("数据库结构版本 1"), "{diagnostic}");
    fs::remove_file(&database).unwrap();
    common::seed_history(&data, json!({
        "agents":[{"agentId":"preserve","firstRecordedAt":123}], "sessions":[]
    }));
    rusqlite::Connection::open(&database).unwrap().pragma_update(None, "user_version", 2).unwrap();
    rejected();
    rusqlite::Connection::open(&database).unwrap().pragma_update(None, "user_version", 3).unwrap();
    rejected();
    rusqlite::Connection::open(&database).unwrap().pragma_update(None, "user_version", 5).unwrap();
    rejected();
}

// P47. Real files occupy directory/write targets. These errors must be observable at
// startup/save/create, and no controlled Herdr invocation may hide a failed session allocation.
#[tokio::test]
async fn runtime_directory_and_write_failures_are_not_reported_as_success() {
    let blocked = TempDir::new("runtime blocked directory");
    let herdr = HerdrFixture::new("runtime failure calls");
    configure(blocked.path(), &herdr, None);
    fs::write(blocked.path().join(".data"), "not a directory").unwrap();
    let output = command(blocked.path()).output().unwrap();
    assert!(!output.status.success());
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(diagnostic.contains(".data"), "{diagnostic}");
    assert_eq!(
        fs::read(blocked.path().join(".data")).unwrap(),
        b"not a directory"
    );

    let root = TempDir::new("runtime blocked writes");
    configure(root.path(), &herdr, None);
    let panel = Panel::start(root.path(), &herdr);
    let dock = root.path().join("dock");
    fs::create_dir(&dock).unwrap();
    body(post_json_over_tcp(panel.addr, "/api/docks", &json!({"id": dock, "path": dock}).to_string()).await);
    let saved = save(&panel).await;
    fs::write(
        root.path().join(".data/bot-sessions"),
        "not a session directory",
    )
    .unwrap();
    let preview = body(
        post_json_over_tcp(
            panel.addr,
            "/api/agents/preview",
            &json!({"dock": dock, "taskId": saved["id"]}).to_string(),
        )
        .await,
    );
    let response = post_json_over_tcp(
        panel.addr,
        "/api/agents",
        &json!({
            "dock": dock, "taskId": saved["id"], "agentNo": preview["agentNo"], "input": "task"
        })
        .to_string(),
    )
    .await;
    assert_eq!(response.status, 202, "legacy native path is not a prerequisite: {}", response.body);
    let accepted: Value = serde_json::from_str(&response.body).unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let view = body(get_over_tcp(panel.addr, &format!("/api/agents/{}", accepted["launchId"].as_str().unwrap())).await);
        if view["stage"] == "succeeded" { break; }
        assert_ne!(view["stage"], "failed", "{view}");
        assert!(Instant::now() < deadline, "{view}");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(fs::read(root.path().join(".data/bot-sessions")).unwrap(), b"not a session directory");

    let storage = root.path().join("meta-data/tasks.json");
    let original = fs::read(&storage).unwrap();
    let permissions = fs::metadata(&storage).unwrap().permissions();
    let mut readonly = permissions.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&storage, readonly).unwrap();
    let response = post_json_over_tcp(panel.addr, "/api/tasks", &json!({
        "name": "must fail", "harness": "omp", "model": "default", "thinking": "default", "prompt": "new"
    }).to_string()).await;
    fs::set_permissions(&storage, permissions).unwrap();
    assert_eq!(response.status, 500, "{}", response.body);
    assert_eq!(fs::read(&storage).unwrap(), original);
    assert_eq!(
        body(get_over_tcp(panel.addr, "/api/tasks").await)["tasks"],
        json!([saved])
    );
}

// P42. Git itself determines candidates using the delivered ignore file, with no add
// or commit of runtime data. A missing .data rule exposes every seeded runtime/temporary file.
#[test]
fn delivered_ignore_rules_exclude_runtime_and_temporary_files_but_not_metadata() {
    let root = TempDir::new("runtime git candidates");
    fs::write(
        root.path().join(".gitignore"),
        include_bytes!("../../../.gitignore"),
    )
    .unwrap();
    let initialized = Command::new("git")
        .current_dir(root.path())
        .arg("init")
        .output()
        .unwrap();
    assert!(initialized.status.success());
    for file in [
        ".data/pi-argonauts.db",
        ".data/pi-argonauts.db-journal",
        ".data/pi-argonauts.db-wal",
        ".data/pi-argonauts.db-shm",
        ".data/docks.json",
        ".data/docks.json.tmp",
        ".data/tasks.json",
        ".data/tasks.json.tmp",
        ".data/bot-sessions/new/context.jsonl",
        ".data/.runtime-layout-v1",
        "docks.json",
        "docks.json.tmp",
        "bot-templates.json",
        "bot-templates.json.tmp",
        "bot-sessions/old/context.jsonl",
        "meta-data/task-options.toml",
        "config.local.toml",
        "config.toml",
    ] {
        let path = root.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "isolated literal").unwrap();
    }
    let candidates = Command::new("git")
        .current_dir(root.path())
        .args([
            "-c",
            "core.excludesFile=",
            "ls-files",
            "--others",
            "--exclude-standard",
        ])
        .output()
        .unwrap();
    assert!(candidates.status.success());
    let text = String::from_utf8(candidates.stdout).unwrap();
    let paths: Vec<&str> = text.lines().collect();
    assert_eq!(paths, vec![".gitignore", "meta-data/task-options.toml"]);
}

async fn snapshot(panel: &Panel) -> Value {
    let mut connection =
        common::sse::SseConnection::open(panel.addr, "/api/sessions/events", &[]).await;
    let frame = connection.next_frame().await;
    frame.named("snapshot");
    frame.json()
}

#[tokio::test]
async fn session_identity_fork_groups_restart_revokes_admission_and_preserves_history() {
    let root = TempDir::new("isolated admission restart");
    let herdr = HerdrFixture::new("isolated admission restart");
    configure(root.path(), &herdr, None);
    let native_file = root.path().join("chief.jsonl");
    fs::write(&native_file, format!("{}\n", json!({"type":"session","id":"chief-native","cwd":root.path()}))).unwrap();
    herdr.set_behavior(json!({"native_session":{"source":"herdr:pi","agent":"pi","kind":"path","value":native_file}}));
    let panel = Panel::start(root.path(), &herdr);
    let dock = root.path();
    body(post_json_over_tcp(panel.addr, "/api/docks", &json!({"id":dock,"path":dock}).to_string()).await);
    let saved = body(post_json_over_tcp(panel.addr, "/api/tasks", &json!({
        "name":"Restart agent","taskType":"normal","harness":"pi","model":"default"
    }).to_string()).await);
    let created = launch_agent(&panel, dock, &saved["tasks"][0]).await;
    let old = herdr.agent_registration("chief-native");
    assert_eq!(created["agentId"], old.agent_id);
    let history = body(get_over_tcp(panel.addr, "/api/agents/history").await);
    assert_eq!(history["sessions"][0]["records"][0]["sessionId"], "chief-native");
    assert_eq!(snapshot(&panel).await["sessions"][0]["agentId"], old.agent_id);
    let calls = herdr.calls().len();
    let before_restart_log = panel.finish();

    let restarted = Panel::start(root.path(), &herdr);
    assert_eq!(snapshot(&restarted).await["sessions"], json!([]));
    assert_eq!(old.event(restarted.addr, "heartbeat", None).await.status, 401);
    assert_eq!(body(get_over_tcp(restarted.addr, "/api/agents/history").await), history);

    let fresh = common::AgentCredentials::register(restarted.addr, "chief-native", json!({
        "harness":"pi","cwd":dock,"sessionFile":native_file,"business":true
    })).await;
    assert_eq!(fresh.agent_id, old.agent_id);
    assert!(fresh.token != old.token, "restart must issue fresh credentials");
    assert_eq!(fresh.event(restarted.addr, "heartbeat", None).await.status, 200);
    // The ordinary startup workspace lookup is not a scan of harness processes.
    assert!(herdr.calls()[calls..].iter().all(|call| call["kind"] == "workspace_list"));
    let after_restart_log = restarted.finish();
    assert!(after_restart_log.contains("invalid-agent-credentials"), "rejected requests must reach the real backend log");
    for log in [&before_restart_log, &after_restart_log] {
        assert!(!log.contains(&old.token) && !log.contains(&fresh.token), "backend output leaked admission credentials");
    }
}

// P48. Establish real session/monitor/countdown intent and an externally blocked launch
// before stopping the process. Restart must not recover or replay any of these transient states.
#[tokio::test]
async fn real_restart_does_not_restore_registry_shutdown_intent_or_inflight_launch() {
    let root = TempDir::new("runtime transient lifecycle");
    let herdr = HerdrFixture::new("runtime transient calls");
    configure(root.path(), &herdr, None);
    let config_path = root.path().join("pi-argonauts.toml");
    let mut config = fs::read_to_string(&config_path).unwrap();
    // Never risk an actual machine shutdown during acceptance.
    config.push_str("\n[shutdown]\ncountdown_seconds = 4294967295\n");
    fs::write(&config_path, config).unwrap();
    let dock = root.path().join("dock");
    fs::create_dir(&dock).unwrap();
    let release = root.path().join("release-agent-start");
    herdr
        .set_behavior(json!({"agent_start_gate": {"wait_for_file": release, "timeout_ms": 30000}}));
    let panel = Panel::start(root.path(), &herdr);
    body(post_json_over_tcp(panel.addr, "/api/docks", &json!({"id": dock, "path": dock}).to_string()).await);
    let saved = save(&panel).await;
    let agent = common::AgentCredentials::register(
        panel.addr, "transient", json!({"cwd": dock, "harness": "pi"}),
    ).await;
    body(agent.event(panel.addr, "state", Some(json!({"value": "working"}))).await);
    let monitored = body(
        post_json_over_tcp(
            panel.addr,
            "/api/shutdown/monitor",
            &json!({
                "agentId": agent.agent_id, "selected": true
            })
            .to_string(),
        )
        .await,
    );
    assert_eq!(
        monitored["shutdown"]["monitoredAgentIds"],
        json!([agent.agent_id])
    );
    let first = snapshot(&panel).await;
    assert_eq!(first["sessions"][0]["agentId"], agent.agent_id);
    assert_eq!(first["sessions"][0]["sessionId"], "transient");
    let started = common::post_over_tcp(panel.addr, "/api/shutdown/start").await;
    assert_eq!(started.status, 200, "{}", started.body);
    assert_eq!(snapshot(&panel).await["shutdown"]["phase"], "counting-down");
    let preview = body(
        post_json_over_tcp(
            panel.addr,
            "/api/agents/preview",
            &json!({"dock": dock, "taskId": saved["id"]}).to_string(),
        )
        .await,
    );
    let response = post_json_over_tcp(
        panel.addr,
        "/api/agents",
        &json!({
            "dock": dock, "taskId": saved["id"], "agentNo": preview["agentNo"], "input": "task"
        })
        .to_string(),
    )
    .await;
    assert_eq!(response.status, 202, "{}", response.body);
    let accepted: Value = serde_json::from_str(&response.body).unwrap();
    assert!(
        common::wait_until(Duration::from_secs(10), || herdr
            .calls()
            .iter()
            .any(|call| call["kind"] == "agent_start"))
        .await
    );
    let launch_path = format!("/api/agents/{}", accepted["launchId"].as_str().unwrap());
    assert_eq!(
        body(get_over_tcp(panel.addr, &launch_path).await)["stage"],
        "starting"
    );
    drop(panel);
    fs::write(release, "release external fixture").unwrap();
    let calls = herdr.calls().len();
    let restarted = Panel::start(root.path(), &herdr);
    let current = snapshot(&restarted).await;
    // Accepted registration metadata persists independently of transient runtime state.
    let history = body(get_over_tcp(restarted.addr, "/api/agents/history").await);
    assert_eq!(history["sessions"].as_array().unwrap().len(), 1);
    let saved_agent = &history["sessions"][0];
    assert_eq!(saved_agent["agentId"], agent.agent_id);
    assert_eq!(saved_agent["records"].as_array().unwrap().len(), 1);
    assert_eq!(saved_agent["records"][0]["sessionId"], "transient");
    assert_eq!(saved_agent["records"][0]["cwd"], json!(dock));
    assert_eq!(current["sessions"], json!([]));
    assert_eq!(current["shutdown"]["phase"], "none");
    assert_eq!(current["shutdown"]["monitoredAgentIds"], json!([]));
    assert_eq!(
        get_over_tcp(restarted.addr, &launch_path).await.status,
        404
    );
    assert_eq!(
        herdr.calls().len(),
        calls,
        "restart replayed external launch"
    );

}

// P43/P47. A directory is not a new registry. A failed migration must not destroy
// the only registration, nor report a successfully started application.
#[test]
fn invalid_dock_migration_target_fails_without_removing_the_old_registration() {
    let root = TempDir::new("runtime invalid migration target");
    let herdr = HerdrFixture::new("runtime invalid target calls");
    configure(root.path(), &herdr, None);
    let dock = root.path().join("dock");
    fs::create_dir(&dock).unwrap();
    let registry = legacy_data(root.path(), &dock);
    fs::create_dir_all(root.path().join(".data/docks.json")).unwrap();
    let mut child = command(root.path()).spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let output = child.wait_with_output().unwrap();
            panic!(
                "invalid target was accepted as successful startup: {}",
                String::from_utf8_lossy(&output.stdout)
            );
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let output = child.wait_with_output().unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("docks.json"));
    assert_eq!(fs::read(root.path().join("docks.json")).unwrap(), registry);
    assert!(!root.path().join(".data/.runtime-layout-v1").exists());
}

// P44. New and old registrations deliberately differ. A merge or overwrite must fail
// either the byte comparison or the public list, even if startup otherwise succeeds.
#[tokio::test]
async fn existing_dock_target_wins_without_merging_or_stopping_startup() {
    let root = TempDir::new("runtime existing dock target");
    let herdr = HerdrFixture::new("runtime existing target calls");
    configure(root.path(), &herdr, None);
    let old_dock = root.path().join("old dock");
    let new_dock = root.path().join("new dock");
    fs::create_dir(&old_dock).unwrap();
    fs::create_dir(&new_dock).unwrap();
    fs::write(old_dock.join("keep"), "old dock content").unwrap();
    fs::write(new_dock.join("keep"), "new dock content").unwrap();
    legacy_data(root.path(), &old_dock);
    fs::create_dir(root.path().join(".data")).unwrap();
    let target = format!(
        "{{\n  \"docks\": [{{\"id\": \"target-dock\", \"path\": {}}}]\n}}\n",
        serde_json::to_string(&new_dock).unwrap()
    );
    fs::write(root.path().join(".data/docks.json"), &target).unwrap();
    let panel = Panel::start(root.path(), &herdr);
    assert_eq!(
        body(get_over_tcp(panel.addr, "/api/docks").await)["docks"],
        json!([{"id":"target-dock","path": new_dock}])
    );
    assert!(root.path().join("docks.json").is_file(), "the old registration is user data, even when the target differs");
    assert_eq!(
        fs::read(root.path().join(".data/docks.json")).unwrap(),
        target.as_bytes()
    );
    assert_eq!(
        fs::read(old_dock.join("keep")).unwrap(),
        b"old dock content"
    );
    assert_eq!(
        fs::read(new_dock.join("keep")).unwrap(),
        b"new dock content"
    );
}

// P25 + existing dock cutover: literal registry, binary dock content, and old native
// main/sidecars are independent expectations. Violation: legacy cleanup deletes native
// files on first startup. Observe directory/byte inventory plus public dock registration.
#[tokio::test]
async fn cutover_preserves_old_native_main_and_sidecars_while_moving_dock_registration() {
    let root = TempDir::new("runtime cutover");
    let herdr = HerdrFixture::new("runtime cutover external calls");
    configure(root.path(), &herdr, None);
    let dock = root.path().join("actual dock");
    fs::create_dir(&dock).unwrap();
    let content = b"dock content\0\xff\n";
    fs::write(dock.join("payload.bin"), content).unwrap();
    let registry = legacy_data(root.path(), &dock);
    let old_native = root.path().join("bot-sessions");
    fs::create_dir_all(old_native.join("old.records/empty")).unwrap();
    fs::write(old_native.join("old.records/tool.bin"), b"\0old-record\xff").unwrap();
    let old_before = native_snapshot(&old_native);

    let panel = Panel::start(root.path(), &herdr);
    assert!(old_native.is_dir(), "P25: first startup must preserve old native files");
    assert_eq!(native_snapshot(&old_native), old_before);
    let docks = body(get_over_tcp(panel.addr, "/api/docks").await);
    assert_eq!(docks["docks"], json!([{"id":dock,"path": dock}]));
    assert_eq!(
        fs::read(root.path().join(".data/docks.json")).unwrap(),
        registry
    );
    for old in [
        "docks.json",
        "docks.json.tmp",
        "bot-templates.json",
        "bot-templates.json.tmp",
    ] {
        assert!(
            root.path().join(old).is_file(),
            "startup discarded user data: {old}"
        );
    }
    assert_eq!(
        body(get_over_tcp(panel.addr, "/api/tasks").await)["tasks"],
        json!([])
    );
    assert_eq!(fs::read(dock.join("payload.bin")).unwrap(), content);
    assert_eq!(
        fs::read(root.path().join("unrelated.txt")).unwrap(),
        b"keep unrelated bytes\0\n"
    );
    assert!(
        herdr.calls().is_empty(),
        "cutover must not control running agents"
    );
}

fn startup_failure(root: &Path) -> String {
    let mut child = command(root).spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if child.try_wait().unwrap().is_some() { break; }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let output = child.wait_with_output().unwrap();
            panic!("startup unexpectedly accepted migration: {}", String::from_utf8_lossy(&output.stderr));
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let output = child.wait_with_output().unwrap();
    assert!(!output.status.success());
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn definition_migration_rejects_wrong_types_before_any_cutover_and_allows_retry() {
    for path in [".data/tasks.json", ".data/bots", ".data/workflow-maps", "meta-data/tasks.json", "meta-data/bots", "meta-data/workflow-maps"] {
        let root = TempDir::new("definition wrong path type");
        let herdr = HerdrFixture::new("definition wrong type calls");
        configure(root.path(), &herdr, None);
        let invalid = root.path().join(path);
        fs::create_dir_all(invalid.parent().unwrap()).unwrap();
        if path.ends_with("tasks.json") { fs::create_dir(&invalid).unwrap(); }
        else { fs::write(&invalid, b"not a directory").unwrap(); }
        let diagnostic = startup_failure(root.path());
        assert!(diagnostic.contains("类型错误") && diagnostic.contains(path.split('/').next_back().unwrap()), "{diagnostic}");
        assert_no_definition_markers(root.path());
        if invalid.is_dir() { fs::remove_dir(&invalid).unwrap(); }
        else { assert_eq!(fs::read(&invalid).unwrap(), b"not a directory"); fs::remove_file(&invalid).unwrap(); }
        let _panel = Panel::start(root.path(), &herdr);
    }
}

#[test]
fn definition_migration_rejects_nested_directory_links_without_reading_external_content() {
    #[cfg(not(windows))]
    if std::env::var("PI_ARGONAUTS_MANUAL_SYMLINKS").as_deref() != Ok("1") {
        eprintln!("manual-only: definition symbolic link migration check skipped");
        return;
    }
    let root = TempDir::new("definition linked directory");
    let outside = TempDir::new("definition link outside");
    let herdr = HerdrFixture::new("definition linked calls");
    configure(root.path(), &herdr, None);
    fs::create_dir_all(root.path().join(".data/bots")).unwrap();
    fs::write(outside.path().join("secret.bin"), b"outside bytes").unwrap();
    let link = root.path().join(".data/bots/linked");
    #[cfg(windows)]
    {
        let status = Command::new("cmd").args(["/C", "mklink", "/J"])
            .arg(&link).arg(outside.path()).status().unwrap();
        assert!(status.success(), "create test-owned junction");
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.path(), &link).unwrap();
    let diagnostic = startup_failure(root.path());
    assert!(diagnostic.contains("链接") || diagnostic.contains("junction"), "{diagnostic}");
    assert_no_definition_markers(root.path());
    assert!(!root.path().join("meta-data/bots").exists());
    assert_eq!(fs::read(outside.path().join("secret.bin")).unwrap(), b"outside bytes");
    #[cfg(windows)]
    fs::remove_dir(&link).unwrap();
    #[cfg(unix)]
    fs::remove_file(&link).unwrap();
    let _panel = Panel::start(root.path(), &herdr);
}

fn assert_no_definition_markers(root: &Path) {
    for name in ["tasks", "bots", "maps"] {
        assert!(!root.join(format!(".data/.definition-layout-v1-{name}")).exists());
    }
}

// P53 (S1 + S4): seed offline files *before* starting the real process.
// Recursive collection, automatic import or a read fallback would disclose
// an archived identity or satisfy an otherwise missing execution reference.
#[tokio::test]
async fn bot_and_map_backup_stays_offline_after_real_startup() {
    let root = TempDir::new("definition backup segregation");
    let herdr = HerdrFixture::new("definition backup calls");
    let root = root.path();
    configure(root, &herdr, None);
    let bots = root.join("meta-data/bots");
    let maps = root.join("meta-data/workflow-maps");
    let archive = root.join("offline backup");
    for path in [&bots, &maps, &archive.join("bots"), &archive.join("maps")] { fs::create_dir_all(path).unwrap(); }
    let live = json!({"id":"online","name":"Online draft","group":"published","when":"","description":"Just a draft","input_rule":"","output_rule":""});
    fs::write(bots.join("online.json"), live.to_string()).unwrap();
    fs::write(maps.join("online.json"), r#"{"title":"Online caller","description":"","variables":[],"nodes":{"check":{"title":"Check","bot_id":"worker","input_message":"","dock":"node","blocked_by":[]}}}"#).unwrap();
    let worker = br#"{"id":"worker","name":"Archived worker","when":"","description":"","input_rule":"","output_rule":"","script":"archive-only.ts"}"#;
    let old_bot = br#"{"id":"old-only","name":"Archived legacy","when":"","plan_guide":"old","node_guide":"old"}"#;
    let old_map = br#"{"title":"Archived definition","description":"","nodes":{}}"#;
    fs::write(archive.join("bots/worker.json"), worker).unwrap();
    fs::write(archive.join("bots/old-only.json"), old_bot).unwrap();
    fs::write(archive.join("maps/archived.json"), old_map).unwrap();
    let before = native_snapshot(&archive);
    let panel = Panel::start(root, &herdr);
    let mut listed = live;
    listed["visible"] = json!(true);
    assert_eq!(body(get_over_tcp(panel.addr, "/api/scheduler/bots").await), json!({"bots":[listed]}));
    assert_eq!(body(get_over_tcp(panel.addr, "/api/scheduler/maps").await)["files"], json!(["online.json"]));
    for id in ["worker", "old-only"] {
        let read = post_json_over_tcp(panel.addr, "/api/scheduler/bots/edit", &json!({"id":id}).to_string()).await;
        assert_eq!(read.status, 409, "{}", read.body);
    }
    let read = get_over_tcp(panel.addr, "/api/scheduler/maps/archived.json").await;
    assert!(read.status >= 400, "{}", read.body);
    let dock = json!({"id":"node","path":root});
    body(post_json_over_tcp(panel.addr, "/api/docks", &dock.to_string()).await);
    let task = json!({"name":"Manager","taskType":"manager","harness":"pi-durable","model":"default","thinking":"default","skill":null,"prompt":""});
    let task = body(post_json_over_tcp(panel.addr, "/api/tasks", &task.to_string()).await);
    let start = json!({"managerTaskId":task["tasks"][0]["id"],"dock":"node","userInput":"Do not launch"});
    let preflight = post_json_over_tcp(panel.addr, "/api/scheduler/maps/online.json/preflight", &start.to_string()).await;
    assert_eq!(preflight.status, 400, "{}", preflight.body);
    let problem: Value = serde_json::from_str(&preflight.body).unwrap();
    assert!(problem["issues"].as_array().unwrap().iter().any(|issue| issue["code"] == "node-target-invalid" && issue["botId"] == "worker" && issue["nodeId"] == "check"), "{problem}");
    assert!(herdr.calls().is_empty());
    assert_eq!(native_snapshot(&archive), before);
    assert_eq!(fs::read_dir(bots).unwrap().count(), 1);
    assert_eq!(fs::read_dir(maps).unwrap().count(), 1);
}

#[tokio::test]
async fn definition_migration_preserves_bytes_and_never_reimports_retained_backups() {
    let root = TempDir::new("definition cutover bytes and restart");
    let herdr = HerdrFixture::new("definition cutover calls");
    configure(root.path(), &herdr, Some(".data/tasks.json"));
    let task = {
        let panel = Panel::start(root.path(), &herdr);
        save(&panel).await
    };
    // Custom Task storage did not consume its later default migration.
    assert!(!root.path().join(".data/.definition-layout-v1-tasks").exists());
    let task_bytes = fs::read(root.path().join(".data/tasks.json")).unwrap();
    // Earlier default Bot/Map startup is already complete; use fresh markers to
    // model the first upgrade from an old executable, retaining its dock marker.
    for name in ["bots", "maps"] {
        fs::remove_file(root.path().join(format!(".data/.definition-layout-v1-{name}"))).unwrap();
    }
    for directory in ["bots", "workflow-maps"] {
        fs::create_dir_all(root.path().join(format!(".data/{directory}/nested/empty"))).unwrap();
        fs::write(root.path().join(format!(".data/{directory}/nested/backup.bin")), b"\0original\xff\r\n").unwrap();
    }
    configure(root.path(), &herdr, None);
    {
        let panel = Panel::start(root.path(), &herdr);
        assert_eq!(body(get_over_tcp(panel.addr, "/api/tasks").await)["tasks"], json!([task.clone()]));
        assert_eq!(fs::read(root.path().join("meta-data/tasks.json")).unwrap(), task_bytes);
        for directory in ["bots", "workflow-maps"] {
            assert_eq!(native_snapshot(&root.path().join(format!("meta-data/{directory}"))), native_snapshot(&root.path().join(format!(".data/{directory}"))));
        }
    }
    assert_eq!(fs::read(root.path().join(".data/tasks.json")).unwrap(), task_bytes);
    fs::write(root.path().join("meta-data/bots/nested/backup.bin"), b"edited target").unwrap();
    fs::remove_dir_all(root.path().join("meta-data/workflow-maps")).unwrap();
    fs::remove_file(root.path().join("meta-data/tasks.json")).unwrap();
    for _ in 0..2 {
        let panel = Panel::start(root.path(), &herdr);
        assert_eq!(body(get_over_tcp(panel.addr, "/api/tasks").await)["tasks"], json!([]));
        assert_eq!(fs::read(root.path().join("meta-data/bots/nested/backup.bin")).unwrap(), b"edited target");
        assert!(!root.path().join("meta-data/workflow-maps/nested/backup.bin").exists());
        assert_eq!(fs::read(root.path().join(".data/tasks.json")).unwrap(), task_bytes);
    }
}

#[tokio::test]
async fn definition_conflicts_preflight_every_item_and_can_be_retried_after_resolution() {
    // Include an extra empty directory: equal common files are not equal complete trees.
    for conflict in ["tasks.json", "bots", "workflow-maps"] {
        let root = TempDir::new("definition preflight conflict");
        let herdr = HerdrFixture::new("definition preflight calls");
        configure(root.path(), &herdr, None);
        fs::create_dir_all(root.path().join(".data/bots")).unwrap();
        fs::create_dir_all(root.path().join(".data/workflow-maps")).unwrap();
        fs::create_dir_all(root.path().join("meta-data")).unwrap();
        fs::write(root.path().join(".data/tasks.json"), b"{\"tasks\":[]}\n").unwrap();
        fs::write(root.path().join(".data/bots/backup.bin"), b"old bot\0\xff").unwrap();
        fs::write(root.path().join(".data/workflow-maps/backup.bin"), b"old map\r\n").unwrap();
        if conflict == "tasks.json" {
            fs::write(root.path().join("meta-data/tasks.json"), b"{\"tasks\":[]}").unwrap();
        } else {
            fs::create_dir_all(root.path().join(format!("meta-data/{conflict}/extra-empty"))).unwrap();
            fs::copy(root.path().join(format!(".data/{conflict}/backup.bin")), root.path().join(format!("meta-data/{conflict}/backup.bin"))).unwrap();
        }
        let before = native_snapshot(&root.path().join(".data"));
        let diagnostic = startup_failure(root.path());
        assert!(diagnostic.contains("冲突") && diagnostic.contains(conflict), "{diagnostic}");
        assert_no_definition_markers(root.path());
        assert_eq!(native_snapshot(&root.path().join(".data")), before);
        for untouched in ["tasks.json", "bots", "workflow-maps"] {
            if untouched != conflict { assert!(!root.path().join(format!("meta-data/{untouched}")).exists()); }
        }
        if conflict == "tasks.json" {
            fs::copy(root.path().join(".data/tasks.json"), root.path().join("meta-data/tasks.json")).unwrap();
        } else {
            fs::remove_dir(root.path().join(format!("meta-data/{conflict}/extra-empty"))).unwrap();
        }
        let panel = Panel::start(root.path(), &herdr);
        assert_eq!(body(get_over_tcp(panel.addr, "/api/tasks").await)["tasks"], json!([]));
        assert_eq!(fs::read(root.path().join("meta-data/tasks.json")).unwrap(), b"{\"tasks\":[]}\n");
        for directory in ["bots", "workflow-maps"] {
            assert_eq!(native_snapshot(&root.path().join(format!("meta-data/{directory}"))), native_snapshot(&root.path().join(format!(".data/{directory}"))));
        }
    }
}

#[tokio::test]
async fn custom_definition_targets_remain_authoritative_until_individually_changed_to_defaults() {
    let root = TempDir::new("definition custom targets");
    let herdr = HerdrFixture::new("definition custom calls");
    configure(root.path(), &herdr, Some("private/tasks.json"));
    let config = root.path().join("pi-argonauts.toml");
    let text = fs::read_to_string(&config).unwrap();
    fs::write(&config, format!("{text}\n[scheduler]\nbot_directory = 'private/bots'\nmap_directory = 'private/maps'\n")).unwrap();
    fs::create_dir_all(root.path().join(".data/bots")).unwrap();
    fs::create_dir_all(root.path().join(".data/workflow-maps")).unwrap();
    fs::write(root.path().join(".data/tasks.json"), b"{\"tasks\":[]}\n").unwrap();
    fs::write(root.path().join(".data/bots/backup.bin"), b"legacy bot").unwrap();
    fs::write(root.path().join(".data/workflow-maps/backup.bin"), b"legacy map").unwrap();
    let task = {
        let panel = Panel::start(root.path(), &herdr);
        let task = save(&panel).await;
        assert_no_definition_markers(root.path());
        assert!(!root.path().join("private/bots/backup.bin").exists());
        assert!(!root.path().join("private/maps/backup.bin").exists());
        task
    };
    // Only Task switches now. Bot/Map remain custom and eligible for a later switch.
    fs::write(&config, fs::read_to_string(&config).unwrap().replace("private/tasks.json", "meta-data/tasks.json")).unwrap();
    {
        let panel = Panel::start(root.path(), &herdr);
        assert_eq!(body(get_over_tcp(panel.addr, "/api/tasks").await)["tasks"], json!([]));
        assert!(root.path().join(".data/.definition-layout-v1-tasks").is_file());
        assert!(!root.path().join(".data/.definition-layout-v1-bots").exists());
        assert!(!root.path().join(".data/.definition-layout-v1-maps").exists());
    }
    let custom: Value = serde_json::from_slice(&fs::read(root.path().join("private/tasks.json")).unwrap()).unwrap();
    assert_eq!(custom["tasks"], json!([task]));
    configure(root.path(), &herdr, None);
    let _panel = Panel::start(root.path(), &herdr);
    assert_eq!(fs::read(root.path().join("meta-data/bots/backup.bin")).unwrap(), b"legacy bot");
    assert_eq!(fs::read(root.path().join("meta-data/workflow-maps/backup.bin")).unwrap(), b"legacy map");
}
