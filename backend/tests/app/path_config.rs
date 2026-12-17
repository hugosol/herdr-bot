use herdr_bot::config::Config;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let path = std::env::temp_dir().join(format!("herdr-path-config-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
            match std::fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("创建测试目录失败：{error}"),
            }
        }
    }
    fn write(&self, relative: &str, text: &str) -> PathBuf {
        let path = self.0.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }
}
impl Drop for Fixture {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

fn config(extra: &str) -> String {
    format!(r#"core.server.listen_addr = '127.0.0.1:0'
{extra}
[operations.start]
script = '${{core.chat.toolkit}}/start.cmd'
working_directory = 'work'
[operations.stop]
script = 'stop.cmd'
working_directory = '${{core.roots.checkout}}'
[core.herdr]
workspace_name = 'isolated'
"#)
}

#[test]
fn config_load_resolves_each_source_and_keeps_a_root_snapshot() {
    let fixture = Fixture::new();
    let roots_path = fixture.write("machine/paths.toml", "[core.roots]\ncheckout = '../source'\n[core.chat]\ntoolkit = '${core.roots.checkout}/tools'\n");
    let file = fixture.write("deployment/config.toml", &config("local_file = '../machine/paths.toml'\nstatic_directory = '${core.roots.checkout}/public'\ncore.roots.data = 'state'"));
    let loaded = Config::load(&file).unwrap();
    assert_eq!(loaded.operations.start.script, fixture.0.join("source/tools/start.cmd"));
    assert_eq!(loaded.operations.start.working_directory, fixture.0.join("deployment/work"));
    assert_eq!(loaded.operations.stop.script, fixture.0.join("deployment/stop.cmd"));
    assert_eq!(loaded.static_directory, fixture.0.join("source/public"));
    assert_eq!(loaded.data_directory, fixture.0.join("deployment/state"));
    assert_eq!(loaded.suites.directory, fixture.0.join("deployment/meta-data/suites"));
    assert_eq!(loaded.suites.generated_directory, fixture.0.join("deployment/state/suites"));
    assert_eq!(loaded.zones.registry_file, fixture.0.join("deployment/state/zones.json"));
    assert_eq!(loaded.scheduler.run_directory, fixture.0.join("deployment/state/workflow-runs"));
    assert_eq!(loaded.local_file.as_deref(), Some(roots_path.as_path()));
    assert_eq!(Path::new(loaded.agent_host.implementations["tui"].config["executable"].as_str().unwrap()), Path::new("herdr"));
    for path in [&loaded.tasks.storage_file, &loaded.tasks.metadata_file,
        &loaded.scheduler.map_directory, &loaded.scheduler.bot_directory, &loaded.scheduler.run_instructions] {
        assert!(path.starts_with(&loaded.base_directory), "{}", path.display());
    }
    std::fs::write(&roots_path, "[core.roots]\ncheckout = '../replacement'\n[core.chat]\ntoolkit = '${core.roots.checkout}/new-tools'\n").unwrap();
    assert_eq!(loaded.roots.resolve(Path::new("${core.chat.toolkit}/later.cmd"), &loaded.base_directory).unwrap(), fixture.0.join("source/tools/later.cmd"));
    assert_eq!(Config::load(&file).unwrap().operations.start.script, fixture.0.join("replacement/new-tools/start.cmd"));
}

#[test]
fn local_layer_overrides_leaves_and_arrays_without_replacing_other_table_entries() {
    use herdr_bot::prompts::Field::TaskPrompt;

    let fixture = Fixture::new();
    let main = config("local_file = '../machine/local.toml'") + &format!(r#"
[core.roots]
project = '{}'
checkout = 'project'
data = 'main-state'
[core.values]
replace = [1, 2]
retained = 'retained'
"#, Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().display());
    let file = fixture.write("deployment/config.toml", &main);
    fixture.write("machine/local.toml", r#"
core.server.listen_addr = '127.0.0.1:4321'
core.roots.data = 'local-state'
[operations.start]
working_directory = 'local-work'
[core.chat]
toolkit = '${core.roots.checkout}/tools'
[core.values]
replace = []
parameters = [42]
message = 'literal ${not-expanded}'
api_token = 'private'
credential_url = 'https://user:private@example.test/'
"#);
    let loaded = Config::load(&file).unwrap();
    assert_eq!(loaded.operations.start.script, fixture.0.join("deployment/project/tools/start.cmd"));
    assert_eq!(loaded.operations.start.working_directory, fixture.0.join("machine/local-work"));
    assert_eq!(loaded.static_directory, fixture.0.join("deployment/backend/static"));
    assert_eq!(loaded.data_directory, fixture.0.join("machine/local-state"));
    assert_eq!(loaded.zones.registry_file, fixture.0.join("machine/local-state/zones.json"));
    let (_, state) = herdr_bot::app_with_state(
        &loaded,
        std::sync::Arc::new(herdr_bot::SystemPowerOff),
        std::sync::Arc::new(herdr_bot::sessions::SessionsState::with_policy(loaded.sessions.policy())),
    );
    let dictionary = &state.prompts;
    fixture.write("machine/local.toml", "invalid after loading");
    let script = dictionary.render(TaskPrompt, "${operations.start.script}").unwrap();
    assert_eq!(Path::new(script.as_ref()), fixture.0.join("deployment/project/tools/start.cmd"));
    assert_eq!(dictionary.render(TaskPrompt, "${core.server.listen_addr} ${mdns.enabled} ${shutdown.countdown_seconds} ${core.values.retained} ${core.values.message} ${core.values.parameters[0]} $${unknown}").unwrap(),
        "127.0.0.1:4321 true 10 retained literal ${not-expanded} 42 ${unknown}");
    for key in ["core.values.replace", "core.values.replace[0]", "core.values.parameters", "roots", "unknown", "core.values.api_token", "core.values.credential_url"] {
        assert!(dictionary.render(TaskPrompt, &format!("${{{key}}}")).unwrap_err().to_string().contains(key));
    }
}

#[test]
fn runtime_root_survives_document_reload_without_individual_path_settings() {
    let fixture = Fixture::new();
    let raw = config("core.roots.checkout = '.'\ncore.chat.toolkit = '${core.roots.data}/tools'\ncore.chat.pi-durable.auth_file = 'auth.json'");
    let mut loaded = Config::load(&fixture.write("deployment/main.toml", &raw)).unwrap();
    assert_eq!(loaded.data_directory, fixture.0.join("deployment/.data"));
    assert_eq!(loaded.operations.start.script, fixture.0.join("deployment/.data/tools/start.cmd"));
    let data = fixture.0.join("isolated runtime");
    loaded.data_directory = data.clone();
    let document = toml::to_string(&loaded.to_document().unwrap()).unwrap();
    let reloaded = Config::load(&fixture.write("other/main.toml", &document)).unwrap();
    assert_eq!(reloaded.data_directory, data);
    assert_eq!(reloaded.zones.registry_file, data.join("zones.json"));
    assert_eq!(reloaded.scheduler.run_directory, data.join("workflow-runs"));
    assert_eq!(reloaded.suites.generated_directory, data.join("suites"));
    let durable = reloaded.pi_durable.unwrap();
    assert_eq!(durable.data_directory, data.join("pi-durable-native"));
    assert_eq!(durable.auth_file, fixture.0.join("deployment/auth.json"));
}

#[test]
fn startup_names_retired_runtime_keys_in_both_configuration_layers() {
    let fixture = Fixture::new();
    for key in [
        "data_directory", "sessions.history_file", "zones.registry_file", "scheduler.run_directory",
        "core.roots.suite_resources", "suites.generated_directory", "core.chat.pi-durable.data_directory",
    ] {
        let retired = format!("{key} = 'old'");
        for (main, local) in [(config(&retired), ""), (config("local_file = 'local.toml'"), retired.as_str())] {
            let file = fixture.write("main.toml", &main);
            fixture.write("local.toml", local);
            let error = format!("{:#}", Config::load_for_startup(&file).unwrap_err());
            assert!(error.contains(key) && error.contains("core.roots.data"), "{error}");
        }
    }
}

#[test]
fn merged_config_rejects_unknown_fields_and_nested_local_file() {
    let fixture = Fixture::new();
    let main = fixture.write("config.toml", &config("local_file = 'local.toml'"));
    for (raw, field) in [
        ("local_file = 'other.toml'", "local_file"),
        ("typo = 1", "typo"),
        ("[operations.start]\nworking_dir = 'bad'", "working_dir"),
        ("[shutdown]\ncountdown_seconds = 0", "countdown_seconds"),
        ("core.values = 'not a table'", "values"),
        ("listen_addr = '127.0.0.1:0'", "listen_addr"),
        ("proxy = 'http://127.0.0.1:10808'", "proxy"),
        ("[herdr]\nworkspace_name = 'old'", "herdr"),
        ("[values]\ntext = 'old'", "values"),
        ("[roots]\nproject = '.'", "roots"),
        ("[core.unknown]\nfield = 'invalid'", "core"),
        ("[features.unknown]\nfield = 'invalid'", "features"),
    ] {
        fixture.write("local.toml", raw);
        let error = format!("{:#}", Config::load(&main).unwrap_err());
        assert!(error.contains(field), "{error}");
    }
}

#[tokio::test]
async fn config_readback_is_frozen_except_for_the_validated_task_options_file() {
    use axum::{body::{Body, to_bytes}, http::Request};
    use serde_json::Value;
    use tower::ServiceExt;

    const EFFECTIVE: &str = "/api/config";
    const SOURCE: &str = "/api/config/source";

    async fn read(app: &axum::Router, endpoint: &str) -> Value {
        let response = app.clone().oneshot(Request::get(endpoint).body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers()[axum::http::header::CACHE_CONTROL], "no-store");
        serde_json::from_slice(&to_bytes(response.into_body(), 64 * 1024).await.unwrap()).unwrap()
    }
    fn find<'a>(file: &'a Value, key: &str) -> Option<&'a Value> {
        file["entries"].as_array().unwrap().iter().find(|entry| entry["key"] == key)
            .and_then(|entry| entry.get("value"))
    }
    fn value<'a>(file: &'a Value, key: &str) -> &'a Value {
        find(file, key).unwrap_or_else(|| panic!("{key} absent from {file}"))
    }

    let fixture = Fixture::new();
    let main = fixture.write("deployment/config.toml", &(config("local_file = '../machine/local.toml'") + &format!(r#"
[core.roots]
project = '{}'
checkout = 'main-source'
[core.values]
label = 'main label'
apiToken = 'hide-overridden-secret'
"#, Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().display())));
    let local = fixture.write("machine/local.toml", r#"
[core.roots]
checkout = '../source'
[core.chat]
toolkit = '${core.roots.checkout}/tools'
[features.suite.mcp]
codebase_memory_mcp = '${core.chat.toolkit}/mcp'
[tasks]
metadata_file = 'catalog.toml'
[core.values]
label = 'local label'
apiToken = 'hide-local-secret'
empty = []
items = ['from local']
"group.label" = 'literal dot'
api_url = 'https://user:hide-url@example.test/'
[core.values.group]
label = 'nested'
apiToken = 'hide-valid-secret'
"#);
    let original = r#"skills = []
[[agents]]
id = 'omp'
label = 'Original agent'
[[models]]
id = 'default'
label = 'Default'
[[extensions]]
id = 'fixed'
label = 'https://user:hide-catalog-secret@example.test/'
agent = 'omp'
kind = 'fixed'
entrypoint = '${core.chat.toolkit}/fixed.ts'
"#;
    let catalog = fixture.write("machine/catalog.toml", original);
    let loaded = Config::load(&main).unwrap();
    std::fs::write(&main, "edited main").unwrap();
    std::fs::write(&local, "edited local").unwrap();
    let app = herdr_bot::app(&loaded);
    let effective = read(&app, EFFECTIVE).await;
    let source = read(&app, SOURCE).await;
    let files = effective["files"].as_array().unwrap();
    let source_files = source["files"].as_array().unwrap();
    for readback in [&effective, &source] {
        let files = readback["files"].as_array().unwrap();
        assert_eq!(files.len(), 3);
        for (entry, path) in files.iter().zip([&main, &local, &catalog]) {
            assert_eq!(Path::new(entry["path"].as_str().unwrap()), path);
            assert_eq!(entry["error"], Value::Null);
        }
        assert_eq!(value(&files[1], "core.values.empty"), &serde_json::json!([]));
        assert_eq!(value(&files[1], "core.values.items[0]"), "from local");
        assert_eq!(value(&files[1], r#"core.values["group.label"]"#), "literal dot");
        assert_eq!(value(&files[1], "core.values.group.label"), "nested");
        assert_eq!(value(&files[1], "core.values.group.apiToken"), "[redacted]");
        assert_eq!(value(&files[1], "core.values.api_url"), "[redacted]");
        assert_eq!(value(&files[2], "skills"), &serde_json::json!([]));
        assert_eq!(value(&files[2], "agents[0].id"), "omp");
        assert_eq!(value(&files[2], "extensions[0].label"), "[redacted]");
        assert!(!readback.to_string().contains("hide-"));
    }
    assert_eq!(value(&files[0], "shutdown.countdown_seconds"), &serde_json::json!(10));
    assert_eq!(Path::new(value(&files[0], "core.roots.data").as_str().unwrap()), fixture.0.join("deployment/.data"));
    assert!(find(&source_files[0], "core.roots.data").is_none());
    assert_eq!(Path::new(value(&files[0], "operations.start.script").as_str().unwrap()), fixture.0.join("source/tools/start.cmd"));
    assert!(find(&files[0], "tasks.metadata_file").is_none());
    assert_eq!(Path::new(value(&files[1], "tasks.metadata_file").as_str().unwrap()), catalog);
    assert_eq!(Path::new(value(&files[2], "extensions[0].entrypoint").as_str().unwrap()), fixture.0.join("source/tools/fixed.ts"));

    assert_eq!(value(&source_files[0], "local_file"), "../machine/local.toml");
    assert_eq!(value(&source_files[0], "operations.start.script"), "${core.chat.toolkit}/start.cmd");
    assert_eq!(value(&source_files[0], "operations.start.working_directory"), "work");
    assert_eq!(value(&source_files[0], "core.roots.checkout"), "main-source");
    assert_eq!(value(&source_files[0], "core.values.label"), "main label");
    assert_eq!(value(&source_files[0], "core.values.apiToken"), "[redacted]");
    assert!(find(&source_files[0], "shutdown.countdown_seconds").is_none());
    assert!(find(&source_files[0], "tasks.metadata_file").is_none());
    assert_eq!(value(&source_files[1], "core.roots.checkout"), "../source");
    assert_eq!(value(&source_files[1], "core.chat.toolkit"), "${core.roots.checkout}/tools");
    assert_eq!(value(&source_files[1], "features.suite.mcp.codebase_memory_mcp"), "${core.chat.toolkit}/mcp");
    assert_eq!(Path::new(value(&files[1], "features.suite.mcp.codebase_memory_mcp").as_str().unwrap()), fixture.0.join("source/tools/mcp"));
    assert_eq!(value(&source_files[1], "core.values.label"), "local label");
    assert_eq!(value(&source_files[1], "tasks.metadata_file"), "catalog.toml");
    assert!(find(&source_files[1], "operations.start.script").is_none());
    assert_eq!(value(&source_files[2], "extensions[0].entrypoint"), "${core.chat.toolkit}/fixed.ts");
    assert!(find(&source_files[2], "models[0].thinking").is_none());

    let updated = original.replace("Original agent", "Updated agent").replace("${core.chat.toolkit}/fixed.ts", "changed.ts");
    std::fs::write(&catalog, updated).unwrap();
    let after = read(&app, EFFECTIVE).await;
    let source_after = read(&app, SOURCE).await;
    assert_eq!(&after["files"].as_array().unwrap()[..2], &files[..2]);
    assert_eq!(&source_after["files"].as_array().unwrap()[..2], &source_files[..2]);
    assert_eq!(value(&after["files"][2], "agents[0].label"), "Updated agent");
    assert_eq!(value(&source_after["files"][2], "agents[0].label"), "Updated agent");
    assert_eq!(value(&source_after["files"][2], "extensions[0].entrypoint"), "changed.ts");
    assert_eq!(Path::new(value(&after["files"][2], "extensions[0].entrypoint").as_str().unwrap()), fixture.0.join("machine/changed.ts"));

    for invalid in [
        "api_key = 'hide-invalid-secret'".to_owned(),
        original.replace("${core.chat.toolkit}/fixed.ts", "${core.roots.hide-invalid-root}/fixed.ts"),
    ] {
        std::fs::write(&catalog, invalid).unwrap();
        let broken = read(&app, EFFECTIVE).await;
        let broken_source = read(&app, SOURCE).await;
        assert!(!broken["files"][2]["error"].is_null());
        assert_eq!(broken["files"][2]["entries"], serde_json::json!([]));
        assert_eq!(broken_source["files"][2], broken["files"][2]);
        assert!(!broken_source.to_string().contains("hide-"));
    }
    std::fs::remove_file(&catalog).unwrap();
    for endpoint in [EFFECTIVE, SOURCE] {
        assert!(!read(&app, endpoint).await["files"][2]["error"].is_null());
        let response = app.clone().oneshot(Request::post(endpoint).body(Body::from("malicious write")).unwrap()).await.unwrap();
        assert_eq!(response.status(), 405);
    }
    assert!(!catalog.exists());
    assert_eq!(std::fs::read_to_string(local).unwrap(), "edited local");
}

#[test]
fn config_load_reports_invalid_roots_instead_of_falling_back() {
    for (roots, diagnostic) in [
        ("[core.chat]\ntoolkit = '${core.roots.checkout}'\n[core.roots]\ncheckout = '${core.chat.toolkit}'\n", "循环"),
        ("[core.chat]\ntoolkit = '${core.roots.missing}'\n", "missing"),
        ("[core.chat]\ntoolkit = ''\n", "不能为空"),
        ("[core.chat]\ntoolkit = 'before/${core.roots.checkout}'\n[core.roots]\ncheckout = '.'\n", "前缀"),
        ("[core.chat]\ntoolkit = '${core.roots.checkout}/x/${core.roots.checkout}'\n[core.roots]\ncheckout = '.'\n", "前缀"),
        ("[core.chat]\ntoolkit = '${}'\n", "名称"),
    ] {
        let fixture = Fixture::new();
        fixture.write("paths.toml", roots);
        let file = fixture.write("config.toml", &config("local_file = 'paths.toml'"));
        let error = format!("{:#}", Config::load(&file).unwrap_err());
        assert!(error.contains(diagnostic), "{error}");
    }
}

#[test]
fn config_load_rejects_missing_root_files_and_unconfigured_references() {
    let fixture = Fixture::new();
    let file = fixture.write("config.toml", &config("local_file = 'missing.toml'"));
    let error = format!("{:#}", Config::load(&file).unwrap_err());
    assert!(error.contains("missing.toml"), "{error}");
    fixture.write("config.toml", &config(""));
    let error = format!("{:#}", Config::load(&file).unwrap_err());
    assert!(error.contains("toolkit"), "{error}");
}

#[cfg(windows)]
#[test]
fn config_load_rejects_drive_relative_paths_but_keeps_absolute_windows_paths() {
    let fixture = Fixture::new();
    let plain = config("")
        .replace("${core.chat.toolkit}/start.cmd", "start.cmd")
        .replace("${core.roots.checkout}", "work");
    for raw in [
        plain.replace("script = 'start.cmd'", "script = 'C:relative.cmd'"),
        plain.replace("workspace_name = 'isolated'", "workspace_name = 'isolated'\nexecutable = 'C:herdr.exe'"),
        config("local_file = 'C:paths.toml'"),
    ] {
        let file = fixture.write("config.toml", &raw);
        let error = format!("{:#}", Config::load(&file).unwrap_err());
        assert!(error.contains("驱动器相对路径"), "{error}");
    }
    fixture.write("paths.toml", "[core.roots]\ncheckout = 'C:relative'\n[core.chat]\ntoolkit = '${core.roots.checkout}/tools'\n");
    let file = fixture.write("config.toml", &config("local_file = 'paths.toml'"));
    let error = format!("{:#}", Config::load(&file).unwrap_err());
    assert!(error.contains("驱动器相对路径"), "{error}");

    for absolute in ["C:/portable-test/start.cmd", r"\\server\share\portable-test\start.cmd"] {
        fixture.write("config.toml", &plain.replace("script = 'start.cmd'", &format!("script = '{absolute}'")));
        let loaded = Config::load(&file).unwrap();
        assert_eq!(loaded.operations.start.script, Path::new(absolute));
        assert_eq!(Path::new(loaded.agent_host.implementations["tui"].config["executable"].as_str().unwrap()), Path::new("herdr"));
    }
}

#[test]
fn isolated_config_needs_no_local_file_and_resolves_file_not_command_names() {
    let fixture = Fixture::new();
    let raw = config("[zones]\ncreate_parent_directory = 'new-zones'")
        .replace("${core.chat.toolkit}/start.cmd", "start.cmd")
        .replace("${core.roots.checkout}", "work")
        .replace("workspace_name = 'isolated'", "workspace_name = 'isolated'\nexecutable = './bin/herdr'");
    let file = fixture.write("config.toml", &raw);
    let loaded = Config::load(&file).unwrap();
    assert_eq!(loaded.operations.start.script, fixture.0.join("start.cmd"));
    assert_eq!(Path::new(loaded.agent_host.implementations["tui"].config["executable"].as_str().unwrap()), fixture.0.join("bin/herdr"));
    assert_eq!(loaded.zones.create_parent_directory, Some(fixture.0.join("new-zones")));
    let invalid = raw.replace("script = 'start.cmd'", "script = 'prefix/${core.chat.toolkit}'");
    fixture.write("config.toml", &invalid);
    assert!(Config::load(&file).is_err());
}
