//! S6：使用真实 TOML 启动交付二进制。无宿主配置时使用 Direct；
//! 已声明 Herdr 时仍需有效的目标 Workspace。

#[path = "../common/mod.rs"]
mod common;

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use common::TempDir;

const STARTUP_DEADLINE: Duration = Duration::from_secs(20);

/// 一份除 `[core.herdr]` 外可启动的配置；`herdr_section` 为空表示整段缺失。
fn write_config(dir: &TempDir, herdr_section: &str) -> PathBuf {
    let path = dir.path().join("pi-argonauts.toml");
    let page = dir.path().join("page");
    std::fs::create_dir_all(&page).unwrap();
    std::fs::write(page.join("index.html"), "owned page").unwrap();
    std::fs::write(
        &path,
        format!(
            "core.server.listen_addr = \"127.0.0.1:0\"\n\
             static_directory = '{}'\n\n\
             [tasks]\nmetadata_file = '{}'\n\n\
             [operations.start]\nscript = 'unused.bat'\nworking_directory = '.'\n\n\
             [operations.stop]\nscript = 'unused.bat'\nworking_directory = '.'\n\n\
             [mdns]\nenabled = false\n\n\
             {herdr_section}",
            page.display(),
            common::test_metadata_file().display(),
        ),
    )
    .expect("写临时配置");
    path
}

#[test]
fn shipped_setup_needs_only_machine_inputs_and_respects_overrides_across_restarts() {
    use pi_argonauts::{Config, config::Startup};
    use std::fs;
    let dir = TempDir::new("shipped configuration");
    let root = dir.path();
    let main = root.join("pi-argonauts.toml");
    let local = root.join("config.toml");
    fs::create_dir_all(root.join("backend/static")).unwrap();
    fs::write(root.join("backend/static/index.html"), "owned page").unwrap();
    fs::write(&main, include_str!("../../../pi-argonauts.toml")).unwrap();
    fs::write(root.join("setup.toml"), include_str!("../../../setup.toml")).unwrap();
    let Startup::Normal(initial) = Config::load_for_startup(&main).unwrap() else { panic!("optional paths blocked startup") };
    assert!(initial.pi_durable.is_none());
    let reason = initial.feature_error("core.agent.pi-durable.auth_file").unwrap();
    assert!(reason.contains("core.agent.harnesses.pi"), "{reason}");
    let options = Path::new(env!("CARGO_MANIFEST_DIR")).join("../meta-data/task-options.toml");
    let catalog = pi_argonauts::tasks::catalog::Catalog::load(&options, &initial.roots).unwrap();
    assert!(catalog.extensions.iter().any(|ext| ext.check_entrypoint().is_err_and(|error| error.contains("core.agent.toolkit"))));
    assert!(!root.join(".data").exists());
    let mut settings: toml::Table = toml::from_str(&fs::read_to_string(&local).unwrap()).unwrap();
    let core = settings["core"].as_table_mut().unwrap();
    assert_eq!(core["roots"]["dock_parent"].as_str(), Some("/*unset*/"));
    assert_eq!(core["agent"]["toolkit"].as_str(), Some("/*unset*/"));
    assert_eq!(core["operations"]["streaming"].as_str(), Some("/*unset*/"));
    assert_eq!(core["server"]["proxy"].as_str(), Some("/*unset*/"));
    for (toolkit, omp, pi) in [("/*unset*/", "omp", "pi"), ("tools", "/*unset*/", "pi"), ("tools", "omp", "/*unset*/")] {
        fs::write(&local, format!("[core.agent]\ntoolkit = '{toolkit}'\n[core.agent.harnesses]\nomp = '{omp}'\npi = '{pi}'")).unwrap();
        let Startup::Normal(config) = Config::load_for_startup(&main).unwrap() else { panic!("{toolkit} {omp} {pi}") };
        assert_eq!(config.pi_durable.is_some(), pi != "/*unset*/");
    }
    core["agent"]["toolkit"] = "toolkit".into();
    core["agent"]["harnesses"]["omp"] = "omp".into();
    core["agent"]["harnesses"]["pi"] = "pi".into();
    let filled = toml::to_string(&settings).unwrap();
    fs::write(&local, &filled).unwrap();
    let Startup::Normal(config) = Config::load_for_startup(&main).unwrap() else { panic!("optional paths blocked startup") };
    assert_eq!(config.pi_durable.unwrap().auth_file, root.join("pi/auth.json"));
    assert_eq!(config.tasks.storage_file, root.join("meta-data/tasks.json"));
    assert_eq!(config.data_directory, root.join(".data"));
    assert_eq!(fs::read_to_string(&local).unwrap(), filled);

    settings["core"]["server"].as_table_mut().unwrap().insert("listen_addr".into(), "127.0.0.1:0".into());
    let custom = format!("{}\n[core.agent_host]\nactive = 'direct'\n", toml::to_string(&settings).unwrap());
    fs::write(&local, &custom).unwrap();
    let Startup::Normal(config) = Config::load_for_startup(&main).unwrap() else { panic!("local overrides rejected") };
    assert_eq!(config.listen_addr, "127.0.0.1:0");
    assert_eq!(config.agent_host.active, "direct");
    assert_eq!(config.agent_host.implementations["direct"].entry, root.join("agent-host/direct/index.mts"));
    assert_eq!(fs::read_to_string(&local).unwrap(), custom);
}

#[tokio::test]
async fn startup_gates_business_routes_and_uses_only_published_configuration() {
    use axum::{body::{Body, to_bytes}, http::Request};
    use pi_argonauts::{Config, config::Startup};
    use std::fs;
    use tower::ServiceExt;

    let dir = TempDir::new("configuration-only deployment");
    let root = dir.path();
    let main = root.join("pi-argonauts.toml");
    let machine = root.join("local.toml");
    fs::create_dir(root.join("page")).unwrap();
    fs::write(root.join("page/index.html"), "config page").unwrap();
    fs::write(&main, r#"local_file = 'local.toml'
static_directory = 'page'
core.server.listen_addr = '${core.values.listen}'
core.values.listen = '0.0.0.0:0'
core.roots.data = 'state'
core.roots.packages = 'packages'
suites.directory = '${core.roots.packages}'
[operations.start]
script = 'unused.cmd'
working_directory = '.'
[operations.stop]
script = 'unused.cmd'
working_directory = '.'
"#).unwrap();
    fs::write(root.join("setup.toml"), r#"[core.toolkit]
required = true
[core.toolkit.config]
core.agent.toolkit = '/*unset*/'
[features.share.config]
features.share.temp = '/*unset*/'
[core.node]
required = true
[core.node.executable]
type = 'command'
command = 'node'
check_params = ['--version']
"#).unwrap();
    for (id, source) in [
        ("a", "[features.share.config]\nfeatures.share.token = 'hide-alpha'\nfeatures.share.temp = '/*unset*/'"),
        ("b", "[features.share.config]\nfeatures.share.token = 'hide-beta'\nfeatures.share.tool = '${features.share.temp}/tool'"),
        ("c", "[features.share.config]\nfeatures.share.password = 'hide-parser-error"),
        ("d", "[features.share.config]\ncore.agent.toolkit = 'unauthorized'\nfeatures.share.other = 'ignored'"),
    ] {
        let package = root.join("packages").join(id);
        fs::create_dir_all(&package).unwrap();
        fs::write(package.join("setup.toml"), source).unwrap();
    }
    fs::write(&machine, "core.server.listen_addr = 'bad-address'\n").unwrap();
    let Startup::ConfigOnly(page) = Config::load_for_startup(&main).unwrap() else { panic!("invalid listener") };
    assert!(page.listen_addr.ip().is_loopback());
    let app = page.into_router();
    for (method, route) in [("GET", "/api/tasks"), ("GET", "/api/sessions/events"), ("POST", "/api/operations/start")] {
        let request = Request::builder().method(method).uri(route).body(Body::empty()).unwrap();
        assert_eq!(app.clone().oneshot(request).await.unwrap().status(), 404);
    }
    let generated = fs::read_to_string(&machine).unwrap();
    let table: toml::Table = toml::from_str(&generated).unwrap();
    assert_eq!(table["core"]["agent"]["toolkit"].as_str(), Some("/*unset*/"));
    assert_eq!(table["features"]["share"]["tool"].as_str(), Some("${features.share.temp}/tool"));
    assert!(table["features"]["share"].get("token").is_none());
    assert!(table["features"]["share"].get("other").is_none());
    assert!(!root.join("state").exists());
    let read_config = |path: &'static str| {
        let router = app.clone();
        async move {
            let peer = "127.0.0.1:49152".parse::<std::net::SocketAddr>().unwrap();
            let request = Request::get(path).extension(axum::extract::ConnectInfo(peer)).body(Body::empty()).unwrap();
            let response = router.oneshot(request).await.unwrap();
            assert_eq!(response.status(), 200);
            serde_json::from_slice::<serde_json::Value>(&to_bytes(response.into_body(), 65536).await.unwrap()).unwrap()
        }
    };
    let environment = read_config("/api/config/environment").await;
    let dependencies = environment["dependencies"].as_array().unwrap();
    assert_eq!(dependencies.len(), 1, "{environment}");
    assert_eq!(dependencies[0]["key"], "core.node");
    assert_eq!(dependencies[0]["required"], true);
    assert_eq!(dependencies[0]["checkParams"], serde_json::json!(["--version"]));
    assert!(dependencies[0].get("probe").is_none());
    let task = |name: &str| serde_json::json!({"tasks":[{
        "id":"shared", "name":name, "harness":"omp", "taskType":"normal",
        "model":"default", "thinking":"default", "skill":null, "prompt":"hide-prompt"
    }]});
    for id in ["a", "b"] {
        let path = root.join("packages").join(id);
        fs::write(path.join("suite.json"), "{}").unwrap();
        fs::write(path.join("tasks.json"), task(id).to_string()).unwrap();
    }
    fs::create_dir(root.join("meta-data")).unwrap();
    let broken = root.join("meta-data").join("tasks.json");
    fs::write(&broken, r#"{"tasks":[{"harness":"hide-invalid-harness"}]}"#).unwrap();
    let data = read_config("/api/config/source").await;
    assert_eq!(data["taskIssues"][0]["code"], "tasks-corrupt");
    assert_eq!(data["taskIssues"][0]["path"], serde_json::json!(broken));
    assert_eq!(data["taskIssues"][1], serde_json::json!({
        "code":"task-id-conflict", "id":"shared", "sources":[
            {"name":"a", "path":root.join("packages").join("a").join("tasks.json"), "index":0},
            {"name":"b", "path":root.join("packages").join("b").join("tasks.json"), "index":0}
        ]
    }));
    assert_eq!(fs::read_to_string(&machine).unwrap(), generated);
    let edited = generated.replace("bad-address", "127.0.0.1:0");
    fs::write(&machine, &edited).unwrap();
    fs::write(&broken, r#"{"tasks":[]}"#).unwrap();
    fs::remove_file(root.join("packages").join("b").join("tasks.json")).unwrap();
    let repaired = read_config("/api/config/source").await;
    assert_eq!(repaired["taskIssues"], serde_json::json!([]));
    assert_eq!(repaired["diagnostics"], data["diagnostics"]);
    assert_eq!(repaired["files"], data["files"]);
    assert_eq!(fs::read_to_string(&machine).unwrap(), edited);
    assert!(!root.join("state").exists());
    assert!(!data.to_string().contains("hide-"));
    let issues = data["diagnostics"].as_array().unwrap();
    assert!(issues.iter().any(|d| d["kind"] == "required" && d["key"] == "core.server.listen_addr"));
    assert!(issues.iter().any(|d| d["kind"] == "unset" && d["key"] == "core.agent.toolkit"));
    assert_eq!(issues.iter().filter(|d| d["kind"] == "unset" && d["key"] == "features.share.temp").count(), 1);
    assert!(issues.iter().any(|d| d["kind"] == "conflict" && d["key"] == "features.share.token"));
    let comparison = |key: &str| {
        &issues.iter().find(|d| d["kind"] == "source" && d["key"] == key).unwrap()["comparison"]
    };
    assert_eq!(comparison("core.agent.toolkit")["state"], "unset");
    assert_eq!(comparison("core.agent.toolkit")["required"], true);
    assert_eq!(comparison("features.share.temp")["localFile"], serde_json::json!(machine));
    assert_eq!(comparison("features.share.temp")["state"], "unset");
    assert_eq!(comparison("features.share.tool")["state"], "dependency");
    assert_eq!(comparison("features.share.tool")["effective"], serde_json::Value::Null);
    assert_eq!(comparison("features.share.token")["conflict"], true);
    assert_eq!(comparison("features.share.token")["local"], serde_json::Value::Null);
    assert!(matches!(Config::load_for_startup(&main).unwrap(), Startup::Normal(_)));

    for invalid in [
        "core.agent.toolkit = '${core.roots.missing}'",
        "core.agent.toolkit = 3",
        "core.agent.toolkit = '${features.share.temp}'",
        "core.agent.toolkit = ''",
    ] {
        fs::write(&machine, invalid).unwrap();
        let Startup::Normal(config) = Config::load_for_startup(&main).unwrap() else { panic!("{invalid}") };
        assert!(config.feature_error("core.agent.toolkit").is_some(), "{invalid}");
    }
    for invalid in [
        "core.agent.toolkit = 'tools'\ncore.agent.teh_toolkit = 'typo'",
        "core.agent.toolkit = 'hide-parser-error",
    ] {
        fs::write(&machine, invalid).unwrap();
        assert!(matches!(Config::load_for_startup(&main).unwrap(), Startup::ConfigOnly(_)), "{invalid}");
        let actual = fs::read_to_string(&machine).unwrap();
        if toml::from_str::<toml::Table>(invalid).is_err() {
            assert_eq!(actual, invalid);
        } else {
            assert!(invalid.lines().all(|line| actual.lines().any(|item| item == line)), "{actual}");
        }
    }
    fs::remove_file(root.join("page/index.html")).unwrap();
    assert!(Config::load_for_startup(&main).unwrap_err().to_string().contains("index.html"));
}

/// 启动失败时进程不进入监听；stderr 必须说明问题出在 Herdr Workspace 配置上。
fn assert_startup_rejected(label: &str, section: &str) {
    let dir = TempDir::new(&format!("herdr config {label}"));
    let config_path = write_config(&dir, section);
    let output = Command::new(env!("CARGO_BIN_EXE_pi-argonauts"))
        .current_dir(common::repo_fixtures_dir().parent().unwrap())
        .arg("--config")
        .arg(&config_path)
        .stdin(Stdio::null())
        .output()
        .expect("启动真实二进制");
    assert!(
        !output.status.success(),
        "{label}：目标 Workspace 配置不合法时必须启动失败"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("herdr") || stderr.contains("workspace_name"),
        "{label}：启动错误必须指出 Herdr Workspace 配置，实际 stderr：{stderr}"
    );
    assert!(
        !String::from_utf8_lossy(&output.stdout).contains("监听："),
        "{label}：配置失败时不得进入监听"
    );
}

#[test]
fn missing_empty_or_whitespace_workspace_name_prevents_startup() {
    assert_startup_rejected("missing", "[core.herdr]\n");
    assert_startup_rejected("empty", "[core.herdr]\nworkspace_name = ''\n");
    assert_startup_rejected("blank", "[core.herdr]\nworkspace_name = '   '\n");
    assert_startup_rejected("tabs", "[core.herdr]\nworkspace_name = \"\\t\\n\"\n");
}

#[test]
fn invalid_backend_is_not_treated_as_tui() {
    for backend in ["native", "TUI", ""] {
        assert_startup_rejected("backend", &format!("[core.herdr]\nworkspace_name = 'explicit-target'\nbackend = '{backend}'\n"));
    }
}

// P47 / S6: a transient translation or a perpetual legacy override would
// start correctly once but fail the disk, restart or user-switch checks.
#[cfg(windows)]
#[test]
fn p47_legacy_hosts_keep_their_paths_and_selection_across_restarts() {
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    for (backend, active) in [("backend = 'app'", "app"), ("backend = 'tui'", "tui"), ("", "tui")] {
        let dir = TempDir::new("legacy deployment");
        let path = write_config(&dir, &format!("[core.roots]\nproject = '{}'\n[core.herdr]\nworkspace_name = ' explicit-target '\n{backend}\nexecutable = 'declared-tui'\napp_executable = 'declared-app'\ncore_executable = 'declared-core'\n", project.display()));
        let original = std::fs::read(&path).unwrap();
        start(&path, active);
        let migrated = std::fs::read_to_string(&path).unwrap();
        let mut document: toml::Value = toml::from_str(&migrated).unwrap();
        assert!(document["core"].get("herdr").is_none());
        let host = &mut document["core"]["agent_host"];
        assert_eq!(host["active"].as_str(), Some(active));
        let implementations = &host["implementations"];
        for name in ["app", "tui"] {
            assert_eq!(implementations[name]["config"]["workspace_name"].as_str(), Some("explicit-target"));
        }
        assert_eq!(implementations["app"]["config"]["app_executable"].as_str(), Some("declared-app"));
        assert_eq!(implementations["app"]["config"]["core_executable"].as_str(), Some("declared-core"));
        assert_eq!(implementations["tui"]["config"]["executable"].as_str(), Some("declared-tui"));
        start(&path, active);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), migrated);
        host["active"] = "direct".into();
        let changed = toml::to_string(&document).unwrap();
        std::fs::write(&path, &changed).unwrap();
        start(&path, "direct");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), changed);
        assert_eq!(std::fs::read(path.with_added_extension("pre-agent-host")).unwrap(), original);
    }
}

// S6 / ADR 0016: a pre-existing backup must not be overwritten or allow
// partial publication of a split deployment. Relative commands must keep
// the directory of their declaring file after consolidation.
#[cfg(windows)]
#[test]
fn p47_local_override_preserves_source_paths_and_rejects_backup_conflicts() {
    let dir = TempDir::new("split deployment");
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let main = write_config(&dir, &format!("[core.roots]\nproject = '{}'\n[core.herdr]\nworkspace_name = 'primary'\nexecutable = './bin/tui.exe'\n", project.display()));
    let original = format!("local_file = 'local/machine.toml'\n{}", std::fs::read_to_string(&main).unwrap());
    std::fs::write(&main, &original).unwrap();
    let local = dir.path().join("local/machine.toml");
    std::fs::create_dir(local.parent().unwrap()).unwrap();
    let machine = "[core.herdr]\nbackend = 'app'\nworkspace_name = 'Local Space'\napp_executable = './app.exe'\ncore_executable = 'hc'\n";
    std::fs::write(&local, machine).unwrap();
    let backup = local.with_added_extension("pre-agent-host");
    std::fs::write(&backup, "unrelated").unwrap();
    let error = pi_argonauts::Config::load_for_startup(&main).unwrap_err();
    assert!(format!("{error:#}").contains("machine.toml.pre-agent-host"));
    assert_eq!(std::fs::read_to_string(&main).unwrap(), original);
    assert_eq!(std::fs::read_to_string(&local).unwrap(), machine);
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), "unrelated");
    std::fs::remove_file(&backup).unwrap();
    start(&main, "app");
    let host = pi_argonauts::Config::load(&main).unwrap().agent_host;
    let app = &host.implementations["app"].config;
    assert_eq!(app["workspace_name"].as_str(), Some("Local Space"));
    assert_eq!(Path::new(app["app_executable"].as_str().unwrap()), dir.path().join("local/app.exe"));
    assert_eq!(Path::new(host.implementations["tui"].config["executable"].as_str().unwrap()), dir.path().join("bin/tui.exe"));
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), machine);
    assert_eq!(std::fs::read_to_string(main.with_added_extension("pre-agent-host")).unwrap(), original);
}

#[cfg(windows)]
#[test]
fn no_host_configuration_starts_direct_without_herdr() {
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let dir = TempDir::new("direct deployment");
    start(&write_config(&dir, &format!("[core.roots]\nproject = '{}'\n", project.display())), "direct");
}

#[cfg(windows)]
#[test]
fn portable_update_loads_new_entries_without_rewriting_user_settings() {
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let dir = TempDir::new("portable host upgrade");
    for active in ["direct", "app", "tui"] {
        let path = write_config(&dir, &format!(r#"
[core.roots]
project = '{}'
[core.agent_host]
active = '{active}'
implementations.direct.entry = '${{core.roots.project}}/agent-host/direct.mts'
implementations.app.entry = '${{core.roots.project}}/agent-host/app.mts'
implementations.app.config = {{ workspace_name = 'existing' }}
implementations.tui.entry = '${{core.roots.project}}/agent-host/tui.mts'
implementations.tui.config = {{ workspace_name = 'existing', executable = 'herdr' }}
"#, project.display()));
        let original = std::fs::read_to_string(&path).unwrap();
        start(&path, active);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    }
}

fn wait_for_listener(child: &mut Child) -> String {
    let stdout = child.stdout.take().expect("stdout");
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if tx.send(line).is_err() { break; }
        }
    });
    let deadline = Instant::now() + STARTUP_DEADLINE;
    let mut log = String::new();
    while let Ok(line) = rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        log.push_str(&line);
        if line.contains("监听：http://127.0.0.1:") { return log; }
        log.push('\n');
    }
    let _ = child.kill();
    let _ = child.wait();
    let mut stderr = String::new();
    std::io::Read::read_to_string(&mut child.stderr.take().unwrap(), &mut stderr).unwrap();
    panic!("服务未开始监听：\n{log}\n{stderr}");
}

fn start(config_path: &Path, active: &str) {
    let target = format!("AgentHost：{active}");
    let observed = config_path.with_extension("imports");
    std::fs::write(&observed, "").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_pi-argonauts"))
        .current_dir(common::repo_fixtures_dir().parent().unwrap())
        .arg("--config")
        .arg(&config_path)
        .stdin(Stdio::null())
        .env("OBSERVED_IMPORTS", &observed)
        .env("NODE_OPTIONS", "--import=data:text/javascript,import{registerHooks}from'node:module';import{appendFileSync}from'node:fs';registerHooks({load(u,c,next){const%20r=next(u,c);if(u.endsWith('.mts'))appendFileSync(process.env.OBSERVED_IMPORTS,u+'%5Cn');return%20r}})")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("启动真实二进制");

    let guard = KillOnDrop(&mut child);
    let joined = wait_for_listener(guard.0);
    let imports = std::fs::read_to_string(observed).unwrap();
    let loaded: Vec<_> = imports.lines().filter_map(|line| line.rsplit_once("/agent-host/"))
        .map(|(_, entry)| entry).filter(|entry| entry.ends_with("/index.mts")).collect();
    let directory = if active == "direct" { active.to_owned() } else { format!("herdr-{active}") };
    assert_eq!(loaded, [format!("{directory}/index.mts")], "{joined}");
    assert!(joined.contains(&target), "启动日志必须报告本次选择：\n{joined}");
}

// P49 / S6: an invalid selection must never activate an alternative host.
#[cfg(windows)]
#[path = "worker_config.rs"]
mod worker_config;

/// 测试失败或提前返回时也结束真实进程。
struct KillOnDrop<'a>(&'a mut Child);

impl Drop for KillOnDrop<'_> {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
