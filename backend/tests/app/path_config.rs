use herdr_bot::config::Config;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!("herdr-path-config-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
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
    format!(r#"listen_addr = '127.0.0.1:0'
{extra}
[operations.start]
script = '${{roots.toolkit}}/start.cmd'
working_directory = 'work'
[operations.stop]
script = 'stop.cmd'
working_directory = '${{roots.checkout}}'
[herdr]
workspace_name = 'isolated'
"#)
}

#[test]
fn config_load_resolves_each_source_and_keeps_a_root_snapshot() {
    let fixture = Fixture::new();
    let roots_path = fixture.write("machine/paths.toml", "[roots]\ncheckout = '../source'\ntoolkit = '${roots.checkout}/tools'\n");
    let file = fixture.write("deployment/config.toml", &config("local_file = '../machine/paths.toml'\nstatic_directory = '${roots.checkout}/public'\ndata_directory = 'state'"));
    let loaded = Config::load(&file).unwrap();
    assert_eq!(loaded.operations.start.script, fixture.0.join("source/tools/start.cmd"));
    assert_eq!(loaded.operations.start.working_directory, fixture.0.join("deployment/work"));
    assert_eq!(loaded.operations.stop.script, fixture.0.join("deployment/stop.cmd"));
    assert_eq!(loaded.static_directory, fixture.0.join("source/public"));
    assert_eq!(loaded.data_directory, fixture.0.join("deployment/state"));
    assert_eq!(loaded.suites.mcp_directory, fixture.0.join("deployment/meta-data/mcp"));
    assert_eq!(loaded.suites.lsp_directory, fixture.0.join("deployment/meta-data/lsp"));
    assert_eq!(loaded.suites.dap_directory, fixture.0.join("deployment/meta-data/dap"));
    assert_eq!(loaded.local_file.as_deref(), Some(roots_path.as_path()));
    assert_eq!(loaded.herdr.executable, Path::new("herdr"));
    for path in [&loaded.zones.registry_file, &loaded.tasks.storage_file, &loaded.tasks.metadata_file,
        &loaded.sessions.history_file, &loaded.scheduler.map_directory, &loaded.scheduler.bot_directory,
        &loaded.scheduler.run_directory, &loaded.scheduler.run_instructions] {
        assert!(path.starts_with(&loaded.base_directory), "{}", path.display());
    }
    std::fs::write(&roots_path, "[roots]\ncheckout = '../replacement'\ntoolkit = '${roots.checkout}/new-tools'\n").unwrap();
    assert_eq!(loaded.roots.resolve(Path::new("${roots.toolkit}/later.cmd"), &loaded.base_directory).unwrap(), fixture.0.join("source/tools/later.cmd"));
    assert_eq!(Config::load(&file).unwrap().operations.start.script, fixture.0.join("replacement/new-tools/start.cmd"));
}

#[test]
fn local_layer_overrides_leaves_and_arrays_without_replacing_other_table_entries() {
    use herdr_bot::prompts::Field::TaskPrompt;

    let fixture = Fixture::new();
    let main = config("local_file = '../machine/local.toml'") + r#"
[roots]
checkout = 'project'
[values]
replace = [1, 2]
retained = 'retained'
"#;
    let file = fixture.write("deployment/config.toml", &main);
    fixture.write("machine/local.toml", r#"
listen_addr = '127.0.0.1:4321'
[operations.start]
working_directory = 'local-work'
[roots]
toolkit = '${roots.checkout}/tools'
[values]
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
    let (_, state) = herdr_bot::app_with_state(
        &loaded,
        std::sync::Arc::new(herdr_bot::SystemPowerOff),
        std::sync::Arc::new(herdr_bot::sessions::SessionsState::with_policy(loaded.sessions.policy())),
    );
    let dictionary = &state.prompts;
    fixture.write("machine/local.toml", "invalid after loading");
    assert_eq!(dictionary.render(TaskPrompt, "${listen_addr} ${mdns.enabled} ${shutdown.countdown_seconds} ${values.retained} ${values.message} ${values.parameters[0]} $${unknown}").unwrap(),
        "127.0.0.1:4321 true 10 retained literal ${not-expanded} 42 ${unknown}");
    for key in ["values.replace", "values.replace[0]", "values.parameters", "roots", "unknown", "values.api_token", "values.credential_url"] {
        assert!(dictionary.render(TaskPrompt, &format!("${{{key}}}")).unwrap_err().to_string().contains(key));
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
        ("values = 'not a table'", "values"),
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

    async fn read(app: &axum::Router) -> Value {
        let response = app.clone().oneshot(Request::get("/api/config").body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(response.status(), 200);
        serde_json::from_slice(&to_bytes(response.into_body(), 64 * 1024).await.unwrap()).unwrap()
    }
    fn value(file: &Value, key: &str) -> Value {
        file["entries"].as_array().unwrap().iter().find(|entry| entry["key"] == key)
            .unwrap_or_else(|| panic!("{key} absent from {file}")).get("value").unwrap().clone()
    }

    let fixture = Fixture::new();
    let main = fixture.write("deployment/config.toml", &config("local_file = '../machine/local.toml'"));
    let local = fixture.write("machine/local.toml", r#"
[roots]
checkout = '../source'
toolkit = '${roots.checkout}/tools'
[tasks]
metadata_file = 'catalog.toml'
[values]
label = 'original'
empty = []
items = ['from local']
"group.label" = 'literal dot'
api_url = 'https://user:hide-url@example.test/'
[values.group]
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
label = 'Fixed'
agent = 'omp'
kind = 'fixed'
entrypoint = '${roots.toolkit}/fixed.ts'
"#;
    let catalog = fixture.write("machine/catalog.toml", original);
    let app = herdr_bot::app(&Config::load(&main).unwrap());
    let before = read(&app).await;
    let files = before["files"].as_array().unwrap();
    assert_eq!(files.len(), 3);
    for (entry, path) in files.iter().zip([&main, &local, &catalog]) {
        assert_eq!(Path::new(entry["path"].as_str().unwrap()), path);
        assert_eq!(entry["error"], Value::Null);
    }
    assert_eq!(value(&files[0], "shutdown.countdown_seconds"), 10);
    assert_eq!(Path::new(value(&files[0], "operations.start.script").as_str().unwrap()), fixture.0.join("source/tools/start.cmd"));
    assert!(!files[0]["entries"].as_array().unwrap().iter().any(|entry| entry["key"] == "tasks.metadata_file"));
    assert_eq!(Path::new(value(&files[1], "tasks.metadata_file").as_str().unwrap()), catalog);
    assert_eq!(value(&files[1], "values.empty"), serde_json::json!([]));
    assert_eq!(value(&files[1], "values.items[0]"), "from local");
    assert_eq!(value(&files[1], r#"values["group.label"]"#), "literal dot");
    assert_eq!(value(&files[1], "values.group.label"), "nested");
    assert_eq!(value(&files[1], "values.group.apiToken"), "[redacted]");
    assert_eq!(value(&files[1], "values.api_url"), "[redacted]");
    assert_eq!(value(&files[2], "skills"), serde_json::json!([]));
    assert_eq!(value(&files[2], "agents[0].id"), "omp");
    assert_eq!(Path::new(value(&files[2], "extensions[0].entrypoint").as_str().unwrap()), fixture.0.join("source/tools/fixed.ts"));
    assert!(!before.to_string().contains("hide-"));

    std::fs::write(&main, "edited main").unwrap();
    std::fs::write(&local, "edited local").unwrap();
    std::fs::write(&catalog, original.replace("Original agent", "Updated agent")).unwrap();
    let after = read(&app).await;
    assert_eq!(&after["files"].as_array().unwrap()[..2], &files[..2]);
    assert_eq!(value(&after["files"][2], "agents[0].label"), "Updated agent");
    std::fs::write(&catalog, "api_key = 'hide-invalid-secret'").unwrap();
    let broken = read(&app).await;
    assert!(!broken["files"][2]["error"].is_null());
    assert_eq!(broken["files"][2]["entries"], serde_json::json!([]));
    assert!(!broken.to_string().contains("hide-invalid-secret"));
    std::fs::remove_file(&catalog).unwrap();
    assert!(!read(&app).await["files"][2]["error"].is_null());
    let response = app.oneshot(Request::post("/api/config").body(Body::from("malicious write")).unwrap()).await.unwrap();
    assert_eq!(response.status(), 405);
    assert!(!catalog.exists());
    assert_eq!(std::fs::read_to_string(local).unwrap(), "edited local");
}

#[test]
fn config_load_reports_invalid_roots_instead_of_falling_back() {
    for (roots, diagnostic) in [
        ("[roots]\ntoolkit = '${roots.checkout}'\ncheckout = '${roots.toolkit}'\n", "循环"),
        ("[roots]\ntoolkit = '${roots.missing}'\n", "missing"),
        ("[roots]\ntoolkit = ''\n", "不能为空"),
        ("[roots]\ntoolkit = 'before/${roots.checkout}'\ncheckout = '.'\n", "前缀"),
        ("[roots]\ntoolkit = '${roots.checkout}/x/${roots.checkout}'\ncheckout = '.'\n", "前缀"),
        ("[roots]\ntoolkit = '${roots.}'\n", "名称"),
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
        .replace("${roots.toolkit}/start.cmd", "start.cmd")
        .replace("${roots.checkout}", "work");
    for raw in [
        plain.replace("script = 'start.cmd'", "script = 'C:relative.cmd'"),
        plain.replace("workspace_name = 'isolated'", "workspace_name = 'isolated'\nexecutable = 'C:herdr.exe'"),
        config("local_file = 'C:paths.toml'"),
    ] {
        let file = fixture.write("config.toml", &raw);
        let error = format!("{:#}", Config::load(&file).unwrap_err());
        assert!(error.contains("驱动器相对路径"), "{error}");
    }
    fixture.write("paths.toml", "[roots]\ncheckout = 'C:relative'\ntoolkit = '${roots.checkout}/tools'\n");
    let file = fixture.write("config.toml", &config("local_file = 'paths.toml'"));
    let error = format!("{:#}", Config::load(&file).unwrap_err());
    assert!(error.contains("驱动器相对路径"), "{error}");

    for absolute in ["C:/portable-test/start.cmd", r"\\server\share\portable-test\start.cmd"] {
        fixture.write("config.toml", &plain.replace("script = 'start.cmd'", &format!("script = '{absolute}'")));
        let loaded = Config::load(&file).unwrap();
        assert_eq!(loaded.operations.start.script, Path::new(absolute));
        assert_eq!(loaded.herdr.executable, Path::new("herdr"));
    }
}

#[test]
fn isolated_config_needs_no_local_file_and_resolves_file_not_command_names() {
    let fixture = Fixture::new();
    let raw = config("[zones]\ncreate_parent_directory = 'new-zones'")
        .replace("${roots.toolkit}/start.cmd", "start.cmd")
        .replace("${roots.checkout}", "work")
        .replace("workspace_name = 'isolated'", "workspace_name = 'isolated'\nexecutable = './bin/herdr'");
    let file = fixture.write("config.toml", &raw);
    let loaded = Config::load(&file).unwrap();
    assert_eq!(loaded.operations.start.script, fixture.0.join("start.cmd"));
    assert_eq!(loaded.herdr.executable, fixture.0.join("bin/herdr"));
    assert_eq!(loaded.zones.create_parent_directory, Some(fixture.0.join("new-zones")));
    let invalid = raw.replace("script = 'start.cmd'", "script = 'prefix/${roots.toolkit}'");
    fixture.write("config.toml", &invalid);
    assert!(Config::load(&file).is_err());
}
