#[cfg(windows)]
#[path = "../common/mod.rs"]
mod common;

use pi_argonauts::config::Config;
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
script = '${{core.agent.toolkit}}/start.cmd'
working_directory = 'work'
[operations.stop]
script = 'stop.cmd'
working_directory = '${{core.roots.checkout}}'
[core.herdr]
workspace_name = 'isolated'
"#)
}

#[tokio::test]
async fn declaration_comparisons_keep_typed_local_choices_and_redact_resolved_aliases() {
    use axum::{body::{Body, to_bytes}, http::Request};
    use pi_argonauts::config::Startup;
    use tower::ServiceExt;

    let fixture = Fixture::new();
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let main = fixture.write("config.toml", &format!(r#"local_file = 'machine/settings.toml'
core.server.listen_addr = '127.0.0.1:0'
core.roots.project = '{}'
core.roots.data = 'data'
suites.directory = 'meta-data/suites'
[operations.start]
script = 'unused.cmd'
working_directory = '.'
[operations.stop]
script = 'unused.cmd'
working_directory = '.'
"#, project.display()));
    fixture.write("setup.toml", r#"[core.node.executable]
type = 'command'
command = 'node'
[features.demo.config]
features."a.b" = 10
features.a.b = 20
features.flag = true
features.empty = 'default'
features.list = []
features.secret = 'hide-declaration'
features.alias = '${features.secret}'
features.chain = ['${features.alias}']
features.choice = 'first'
"#);
    fixture.write("meta-data/suites/demo/setup.toml", "[features.demo.config]\nfeatures.choice = 'second'");
    let local = fixture.write("machine/settings.toml", r#"[features]
"a.b" = 0
flag = false
empty = ''
list = ['${features.flag}', '${features.a.b}']
secret = 'hide-local'
choice = 'my choice'
"#);
    let Startup::Normal(config) = Config::load_for_startup(&main).unwrap() else { panic!("unexpected config-only") };
    std::fs::write(&local, "features.choice = 'edited later'").unwrap();
    let response = pi_argonauts::app(&config).oneshot(Request::get("/api/config/source").body(Body::empty()).unwrap()).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&to_bytes(response.into_body(), 65536).await.unwrap()).unwrap();
    assert!(!json.to_string().contains("hide-"));
    let sources = json["diagnostics"].as_array().unwrap();
    let source = |key: &str| sources.iter().find(|d| d["kind"] == "source" && d["key"] == key).unwrap();
    let pair = |key: &str| &source(key)["comparison"];
    assert_eq!(pair(r#"features["a.b"]"#)["effective"], "0");
    assert_eq!(pair("features.a.b")["effective"], "20");
    assert_eq!(pair("features.flag")["overridden"], true);
    assert_eq!(pair("features.flag")["local"], "false");
    assert_eq!(pair("features.empty")["effective"], "\"\"");
    assert_eq!(pair("features.list")["effective"], "[false, 20]");
    assert_eq!(source("features.choice")["sources"].as_array().unwrap().len(), 2);
    assert_eq!(pair("features.choice")["conflict"], true);
    assert_eq!(pair("features.choice")["effective"], "\"my choice\"");
    for key in ["features.secret", "features.alias", "features.chain"] {
        assert_eq!(pair(key)["effective"], "[redacted]", "{key}");
    }
}

#[test]
fn config_load_resolves_each_source_and_keeps_a_root_snapshot() {
    let fixture = Fixture::new();
    let roots_path = fixture.write("machine/paths.toml", "[core.roots]\ncheckout = '../source'\n[core.agent]\ntoolkit = '${core.roots.checkout}/tools'\n");
    let file = fixture.write("deployment/config.toml", &config("local_file = '../machine/paths.toml'\nstatic_directory = '${core.roots.checkout}/public'\ncore.roots.data = 'state'"));
    let loaded = Config::load(&file).unwrap();
    assert_eq!(loaded.operations.start.script, fixture.0.join("source/tools/start.cmd"));
    assert_eq!(loaded.operations.start.working_directory, fixture.0.join("deployment/work"));
    assert_eq!(loaded.operations.stop.script, fixture.0.join("deployment/stop.cmd"));
    assert_eq!(loaded.static_directory, fixture.0.join("source/public"));
    assert_eq!(loaded.data_directory, fixture.0.join("deployment/state"));
    assert_eq!(loaded.suites.directory, fixture.0.join("deployment/meta-data/suites"));
    assert_eq!(loaded.suites.generated_directory, fixture.0.join("deployment/state/suites"));
    assert_eq!(loaded.docks.registry_file, fixture.0.join("deployment/state/docks.json"));
    assert_eq!(loaded.scheduler.run_directory, fixture.0.join("deployment/state/workflow-runs"));
    assert_eq!(loaded.local_file.as_deref(), Some(roots_path.as_path()));
    assert_eq!(Path::new(loaded.agent_host.implementations["tui"].config["executable"].as_str().unwrap()), Path::new("herdr"));
    for path in [&loaded.tasks.storage_file, &loaded.tasks.metadata_file,
        &loaded.scheduler.map_directory, &loaded.scheduler.bot_directory, &loaded.scheduler.run_instructions] {
        assert!(path.starts_with(&loaded.base_directory), "{}", path.display());
    }
    std::fs::write(&roots_path, "[core.roots]\ncheckout = '../replacement'\n[core.agent]\ntoolkit = '${core.roots.checkout}/new-tools'\n").unwrap();
    assert_eq!(loaded.roots.resolve(Path::new("${core.agent.toolkit}/later.cmd"), &loaded.base_directory).unwrap(), fixture.0.join("source/tools/later.cmd"));
    assert_eq!(Config::load(&file).unwrap().operations.start.script, fixture.0.join("replacement/new-tools/start.cmd"));
}

#[test]
fn local_layer_overrides_leaves_and_arrays_without_replacing_other_table_entries() {
    use pi_argonauts::prompts::Field::TaskPrompt;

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
[core.agent]
toolkit = '${core.roots.checkout}/tools'
[core.values]
replace = []
parameters = [42]
message = 'literal $HOME'
api_token = 'private'
credential_url = 'https://user:private@example.test/'
[features.translate]
token_alias = '${core.values.api_token}'
exposed = '${features.translate.token_alias}'
url_alias = '${core.values.credential_url}'
root = '/*unset*/'
child = '${features.translate.root}/resource'
number = '${core.values.parameters[0]}'
label = '${core.values.retained}'
"#);
    let loaded = Config::load(&file).unwrap();
    assert_eq!(loaded.operations.start.script, fixture.0.join("deployment/project/tools/start.cmd"));
    assert_eq!(loaded.operations.start.working_directory, fixture.0.join("machine/local-work"));
    assert_eq!(loaded.static_directory, fixture.0.join("deployment/backend/static"));
    assert_eq!(loaded.data_directory, fixture.0.join("machine/local-state"));
    assert_eq!(loaded.docks.registry_file, fixture.0.join("machine/local-state/docks.json"));
    let (_, state) = pi_argonauts::app_with_state(
        &loaded,
        std::sync::Arc::new(pi_argonauts::SystemPowerOff),
        std::sync::Arc::new(pi_argonauts::sessions::SessionsState::with_policy(loaded.sessions.policy())),
    );
    let dictionary = &state.prompts;
    fixture.write("machine/local.toml", "invalid after loading");
    let script = dictionary.render(TaskPrompt, "${operations.start.script}").unwrap();
    assert_eq!(Path::new(script.as_ref()), fixture.0.join("deployment/project/tools/start.cmd"));
    assert_eq!(dictionary.render(TaskPrompt, "${core.server.listen_addr} ${mdns.enabled} ${shutdown.countdown_seconds} ${core.values.retained} ${core.values.message} ${core.values.parameters[0]} $${unknown}").unwrap(),
        "127.0.0.1:4321 true 10 retained literal $HOME 42 ${unknown}");
    assert_eq!(dictionary.render(TaskPrompt, "${features.translate.label} ${features.translate.number}").unwrap(), "retained 42");
    let error = dictionary.render(TaskPrompt, "${features.translate.child}").unwrap_err().to_string();
    assert!(error.contains("features.translate.root") && error.contains("未设置"), "{error}");
    for key in ["core.values.replace", "core.values.replace[0]", "core.values.parameters", "roots", "unknown", "core.values.api_token", "core.values.credential_url", "features.translate.exposed", "features.translate.url_alias"] {
        assert!(dictionary.render(TaskPrompt, &format!("${{{key}}}")).unwrap_err().to_string().contains(key));
    }
}

#[test]
fn feature_aliases_keep_their_literal_source_and_consumer_type() {
    let fixture = Fixture::new();
    let file = fixture.write("deployment/main.toml", &config(r#"local_file = '../machine/local.toml'
core.roots.checkout = '.'
core.agent.toolkit = 'tools'
core.values.enabled = false
mdns.enabled = '${core.values.enabled}'
features.translate.skills = '${features.translate.alias}/skills'
features.translate.command = '${features.translate.binary}'
features.translate.script = '${features.translate.scripts[0]}'
features.translate.active = '${core.values.enabled}'
features.translate.args = '${features.translate.defaults}'
features.translate.invalid = '${features.translate.active}/bad'
core.server.proxy = '/*unset*/'"#));
    let local = fixture.write("machine/local.toml", r#"[features.translate]
root = 'packages'
alias = '${features.translate.root}'
binary = 'translate'
scripts = ['./commands/translate']
defaults = [1, '${features.translate.count}']
count = 2"#);
    let loaded = Config::load(&file).unwrap();
    assert!(!loaded.mdns.enabled);
    assert!(loaded.proxy.is_none());
    let args = loaded.to_document().unwrap();
    assert_eq!(args["features"]["translate"]["args"][1].as_integer(), Some(2));
    assert_eq!(args["features"]["translate"]["active"].as_bool(), Some(false));
    let command = Path::new("${features.translate.command}");
    assert_eq!(loaded.roots.command(Path::new("${features.translate.script}"), &fixture.0).unwrap(),
        fixture.0.join("machine/commands/translate"));
    assert_eq!(loaded.roots.command(command, fixture.0.as_path()).unwrap(), Path::new("translate"));
    assert_eq!(loaded.roots.resolve(command, &fixture.0).unwrap(), fixture.0.join("machine/translate"));
    assert_eq!(loaded.roots.resolve(Path::new("${features.translate.skills}/main"), &fixture.0).unwrap(),
        fixture.0.join("machine/packages/skills/main"));
    let reason = loaded.roots.resolve(Path::new("${features.translate.invalid}"), &fixture.0).unwrap_err().to_string();
    assert!(reason.contains("features.translate.active") && reason.contains("类型"), "{reason}");
    std::fs::write(local, "features.translate.binary = './bin/translate'\n").unwrap();
    let updated = Config::load(&file).unwrap();
    assert_eq!(updated.roots.command(command, &fixture.0).unwrap(), fixture.0.join("machine/bin/translate"));
    assert_eq!(loaded.roots.command(command, &fixture.0).unwrap(), Path::new("translate"));
}

#[test]
fn missing_feature_entrypoint_only_disables_the_affected_fixed_extension() {
    use pi_argonauts::tasks::catalog::Catalog;

    let fixture = Fixture::new();
    let settings = fixture.write("machine/paths.toml", "features.translate.root = '/*unset*/'");
    let roots = pi_argonauts::paths::Roots::load(&settings).unwrap();
    let catalog = fixture.write("options.toml", r#"skills = []
[[harnesses]]
id = 'omp'
label = 'OMP'
[[models]]
id = 'default'
label = 'Default'
[[extensions]]
id = 'available'
label = 'Installed'
harness = 'omp'
kind = 'fixed'
entrypoint = 'installed.ts'
[[extensions]]
id = 'unavailable'
label = 'Translate'
harness = 'omp'
kind = 'fixed'
entrypoint = '${features.translate.root}/extension.ts'
"#);
    fixture.write("installed.ts", "export default {};");
    let options = Catalog::load(&catalog, &roots).unwrap();
    options.extensions[0].check_entrypoint().unwrap();
    let message = options.extensions[1].check_entrypoint().unwrap_err();
    assert!(message.contains("features.translate.root") && message.contains("未设置"), "{message}");
    let options = Catalog::load(&catalog, &pi_argonauts::paths::Roots::default()).unwrap();
    let message = options.extensions[1].check_entrypoint().unwrap_err();
    assert!(message.contains("features.translate.root") && message.contains("缺少配置键"), "{message}");
}

#[test]
fn custom_host_settings_are_opaque_and_invalid_optional_proxy_stays_unavailable() {
    let fixture = Fixture::new();
    let raw = config(r#"core.roots.checkout = '.'
core.agent.toolkit = 'tools'
core.agent_host.active = 'custom'
core.agent_host.implementations.custom.entry = 'custom.mjs'
core.agent_host.implementations.custom.config.executable = 'host/${PRIVATE}'
core.server.proxy = 'http://user:hide-proxy@example.test:1080'
features.translate.public = '${core.agent_host.implementations.custom.config.executable}'"#);
    let file = fixture.write("main.toml", &raw);
    let loaded = Config::load(&file).unwrap();
    assert_eq!(loaded.agent_host.implementations["custom"].config["executable"].as_str(), Some("host/${PRIVATE}"));
    assert!(loaded.proxy.is_none());
    let error = loaded.roots.resolve(Path::new("${core.server.proxy}"), &fixture.0).unwrap_err().to_string();
    assert!(error.contains("core.server.proxy") && !error.contains("hide-proxy"), "{error}");
    assert!(loaded.roots.resolve(Path::new("${features.translate.public}"), &fixture.0).is_err());
    let valid = raw.replace("http://user:hide-proxy@example.test:1080", "${core.values.proxy}")
        .replace("features.translate.public =", "core.values.proxy = 'http://localhost:1080'\nfeatures.translate.public =");
    assert_eq!(Config::from_toml_at(&valid, &file).unwrap().proxy.as_deref(), Some("http://localhost:1080"));
}

#[test]
fn unavailable_feature_chains_are_local_and_core_cannot_depend_on_them() {
    let fixture = Fixture::new();
    let file = fixture.write("main.toml", &config(r#"core.roots.checkout = '.'
core.agent.toolkit = 'tools'
features.translate.root = '/*unset*/'
features.translate.alias = '${features.translate.root}'
features.translate.skills = '${features.translate.alias}/skills'
features.translate.bad = 'before/${features.translate.root}'
features.translate.pair = '${core.agent.toolkit}/${core.agent.toolkit}'
features.translate.a = '${features.translate.b}'
features.translate.b = '${features.translate.a}'
features.translate.missing = '${features.absent}'
features.translate.healthy = 'ok'"#));
    let loaded = Config::load(&file).unwrap();
    for (key, reason) in [("skills", "未设置"), ("a", "循环"), ("missing", "features.absent"), ("bad", "前缀"), ("pair", "前缀")] {
        let expr = format!("${{features.translate.{key}}}");
        let message = loaded.roots.resolve(Path::new(&expr), &fixture.0).unwrap_err().to_string();
        assert!(message.contains(key) && message.contains(reason), "{message}");
        if key == "skills" { assert!(message.contains("features.translate.alias") && message.contains("features.translate.root")); }
    }
    assert_eq!(loaded.roots.resolve(Path::new("${features.translate.healthy}"), &fixture.0).unwrap(), fixture.0.join("ok"));
    for target in ["${features.translate.healthy}", "${static_directory}", "/*unset*/"] {
        let raw = config(&format!("core.roots.checkout = '.'\ncore.agent.toolkit = '{target}'\nstatic_directory = '${{features.translate.healthy}}'\nfeatures.translate.healthy = 'ok'"));
        let config = Config::from_toml_at(&raw, &file).unwrap();
        let message = config.feature_error("operations.start.script").unwrap();
        assert!(message.contains("core.agent.toolkit"), "{message}");
    }
}

#[test]
fn runtime_root_survives_document_reload_without_individual_path_settings() {
    let fixture = Fixture::new();
    let raw = config("core.roots.checkout = '.'\ncore.agent.toolkit = '${core.roots.data}/tools'\ncore.agent.pi-durable.auth_file = 'auth.json'");
    let mut loaded = Config::load(&fixture.write("deployment/main.toml", &raw)).unwrap();
    assert_eq!(loaded.data_directory, fixture.0.join("deployment/.data"));
    assert_eq!(loaded.operations.start.script, fixture.0.join("deployment/.data/tools/start.cmd"));
    let data = fixture.0.join("isolated runtime");
    loaded.data_directory = data.clone();
    let document = toml::to_string(&loaded.to_document().unwrap()).unwrap();
    let reloaded = Config::load(&fixture.write("other/main.toml", &document)).unwrap();
    assert_eq!(reloaded.data_directory, data);
    assert_eq!(reloaded.docks.registry_file, data.join("docks.json"));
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
        "data_directory", "sessions.history_file", "docks.registry_file", "scheduler.run_directory",
        "core.roots.suite_resources", "suites.generated_directory", "core.agent.pi-durable.data_directory",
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
fn retired_node_keys_require_an_environment_entry_in_either_layer() {
    let fixture = Fixture::new();
    for key in ["core.node", "core.agent.pi-durable.node"] {
        let retired = format!("{key} = 'node'");
        for (main, local) in [(config(&retired), ""), (config("local_file = 'local.toml'"), retired.as_str())] {
            let file = fixture.write("main.toml", &main);
            fixture.write("local.toml", local);
            for error in [Config::load(&file).unwrap_err(), Config::load_for_startup(&file).unwrap_err()] {
                let message = format!("{error:#}");
                assert!(message.contains(key) && message.contains("environment.core.node.executable"), "{message}");
            }
        }
    }
}

#[test]
fn isolated_node_override_replaces_the_whole_executable_without_falling_back() {
    let fixture = Fixture::new();
    let main = fixture.write("main.toml", &config(r#"local_file = 'local.toml'
core.roots.checkout = '.'
core.agent.toolkit = 'tools'
environment.core.node.executable = { type = 'command', command = 'node' }"#));
    fixture.write("local.toml", r#"[environment.core.node.executable]
type = 'file'
entry = '${core.roots.checkout}/bin/custom-runtime.exe'"#);
    assert_eq!(Config::load(&main).unwrap().node.unwrap(), fixture.0.join("bin/custom-runtime.exe"));
    fixture.write("local.toml", "[environment.core.node.executable]\ntype = 'command'\ncommand = 'node-dev'");
    assert_eq!(Config::load(&main).unwrap().node.unwrap(), Path::new("node-dev"));
    for invalid in [
        "type = 'command'",
        "command = 'node-dev'",
        "type = 'file'\ncommand = 'node-dev'",
        "type = 'command'\ncommand = 'node-dev'\nentry = 'bin/runtime.exe'",
        "type = 'command'\ncommand = 'node-dev'\ncheck_params = []",
    ] {
        fixture.write("local.toml", &format!("[environment.core.node.executable]\n{invalid}"));
        let error = format!("{:#}", Config::load(&main).unwrap_err());
        assert!(error.contains("environment.core.node") && error.contains("executable"), "{invalid}: {error}");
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
    ] {
        fixture.write("local.toml", raw);
        let error = format!("{:#}", Config::load(&main).unwrap_err());
        assert!(error.contains(field), "{error}");
    }
}

#[cfg(windows)]
#[tokio::test]
async fn bound_api_url_reaches_each_service_without_changing_local_settings() {
    use pi_argonauts::prompts::Field::TaskPrompt;
    use serde_json::Value;
    use std::{net::SocketAddr, sync::Arc};

    // Run this test alone to attribute process-wide counters to the render interval.
    fn io_counts() -> (u64, u64) {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessIoCounters, IO_COUNTERS};
        let mut counters = IO_COUNTERS::default();
        // SAFETY: the current process handle is valid and the output lives through the call.
        assert_ne!(unsafe { GetProcessIoCounters(GetCurrentProcess(), &mut counters) }, 0);
        (counters.ReadOperationCount, counters.OtherOperationCount)
    }

    fn urls(body: &Value) -> Vec<&str> {
        body["files"].as_array().unwrap().iter()
            .flat_map(|file| file["entries"].as_array().unwrap())
            .filter(|entry| entry["key"] == "core.values.api_url")
            .map(|entry| entry["value"].as_str().unwrap())
            .collect()
    }

    let fixture = Fixture::new();
    let original = "core.values.api_url = 'http://127.0.0.1:1'\ncore.values.label = 'local'\n";
    let local = fixture.write("local.toml", original);
    fixture.write("host.mjs", "export default { launch() { throw Error('unexpected launch'); } };");
    // Keep the first port occupied while starting the second instance. Even with a
    // wildcard in the configuration, TestServer only binds numeric loopback.
    let mut servers = Vec::new();
    for (index, configured) in ["0.0.0.0:0", "127.0.0.1:0"].into_iter().enumerate() {
        let main = fixture.write(&format!("instance-{index}.toml"), &format!(r#"
local_file = 'local.toml'
core.server.listen_addr = '{configured}'
core.roots.data = 'instance-{index}'
core.agent_host.active = 'isolated'
core.agent_host.implementations.isolated.entry = 'host.mjs'
mdns.enabled = false
operations.start = {{script = 'unused.cmd', working_directory = '.'}}
operations.stop = {{script = 'unused.cmd', working_directory = '.'}}
"#));
        let config = Config::load(&main).unwrap();
        assert_eq!(config.listen_addr, configured);
        assert!(!config.values.contains_key("api_url"));
        assert!(config.roots.resolve(Path::new("${core.values.api_url}"), &fixture.0).is_err());
        let (app, state) = pi_argonauts::app_with_state(
            &config, Arc::new(pi_argonauts::SystemPowerOff),
            Arc::new(pi_argonauts::sessions::SessionsState::with_policy(config.sessions.policy())),
        );
        let prompts = state.prompts.clone();
        let template = "${core.values.api_url}/api/config";
        assert!(prompts.render(TaskPrompt, template).unwrap_err().to_string().contains("core.values.api_url"));
        let before_bind = io_counts();
        let server = common::TestServer::start_with_state(app, &state).await;
        let after_bind = io_counts();
        let addr = server.addr();
        assert_ne!(addr.port(), 0);
        let expected = format!("http://{addr}/api/config");
        let before = io_counts();
        let url = prompts.render(TaskPrompt, template).unwrap();
        assert_eq!(url, expected);
        for _ in 1..20 {
            assert_eq!(prompts.render(TaskPrompt, template).unwrap(), expected);
        }
        let after = io_counts();
        assert_eq!(std::fs::read_to_string(&local).unwrap(), original);
        let after_read = io_counts();
        eprintln!("port={} 20 renders: reads={} other_io={}; controls: start_server_other_io={} local_reads={}",
            addr.port(), after.0 - before.0, after.1 - before.1, after_bind.1 - before_bind.1, after_read.0 - after.0);

        let (origin, path) = url.split_at(url.find("/api/config").unwrap());
        let target: SocketAddr = origin.strip_prefix("http://").unwrap().parse().unwrap();
        assert_eq!(target, addr);
        assert!(target.ip().is_loopback());
        let response = common::get_over_tcp(target, path).await;
        assert_eq!(response.status, 200);
        let effective: Value = serde_json::from_str(&response.body).unwrap();
        assert_eq!(urls(&effective), [origin]);
        assert_eq!(effective["files"].as_array().unwrap().len(), 3);
        let response = common::get_over_tcp(target, "/api/config/source").await;
        assert_eq!(response.status, 200);
        let source: Value = serde_json::from_str(&response.body).unwrap();
        assert_eq!(urls(&source), ["http://127.0.0.1:1"]);
        assert_eq!(std::fs::read_to_string(&local).unwrap(), original);
        servers.push(server);
    }
    assert_ne!(servers[0].addr().port(), servers[1].addr().port());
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
[core.agent]
toolkit = '${core.roots.checkout}/tools'
[features.suite.mcp]
codebase_memory_mcp = '${core.agent.toolkit}/mcp'
[tasks]
metadata_file = 'catalog.toml'
storage_file = 'entries.json'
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
[features.translate]
first = '${core.values.group.apiToken}'
second = '${features.translate.first}'
root = '/*unset*/'
skills = '${features.translate.root}/skills'
"#);
    let original = r#"skills = []
[[harnesses]]
id = 'omp'
label = 'Original agent'
[[models]]
id = 'default'
label = 'Default'
[[extensions]]
id = 'fixed'
label = 'https://user:hide-catalog-secret@example.test/'
harness = 'omp'
kind = 'fixed'
entrypoint = '${core.agent.toolkit}/fixed.ts'
"#;
    let catalog = fixture.write("machine/catalog.toml", original);
    let loaded = Config::load(&main).unwrap();
    std::fs::write(&main, "edited main").unwrap();
    std::fs::write(&local, "edited local").unwrap();
    let app = pi_argonauts::app(&loaded);
    let definitions = fixture.write("machine/entries.json", "hide-broken-task");
    let effective = read(&app, EFFECTIVE).await;
    let source = read(&app, SOURCE).await;
    let files = effective["files"].as_array().unwrap();
    let source_files = source["files"].as_array().unwrap();
    for readback in [&effective, &source] {
        assert_eq!(readback["taskIssues"][0]["code"], "tasks-corrupt");
        assert_eq!(Path::new(readback["taskIssues"][0]["path"].as_str().unwrap()), definitions);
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
        assert_eq!(value(&files[2], "skills"), &serde_json::json!([]));
        assert_eq!(value(&files[2], "harnesses[0].id"), "omp");
        assert_eq!(value(&files[2], "extensions[0].label"), "[redacted]");
        assert!(!readback.to_string().contains("hide-"));
    }
    assert!(files.iter().all(|file| find(file, "core.values.api_url").is_none()));
    assert_eq!(value(&source_files[1], "core.values.api_url"), "[redacted]");
    assert_eq!(value(&files[1], "features.translate.second"), "[redacted]");
    assert_eq!(value(&source_files[1], "features.translate.second"), "${features.translate.first}");
    assert_eq!(value(&source_files[1], "features.translate.root"), "/*unset*/");
    assert!(find(&files[1], "features.translate.skills").is_none());
    assert_eq!(value(&files[0], "shutdown.countdown_seconds"), &serde_json::json!(10));
    assert_eq!(Path::new(value(&files[0], "core.roots.data").as_str().unwrap()), fixture.0.join("deployment/.data"));
    assert!(find(&source_files[0], "core.roots.data").is_none());
    assert_eq!(Path::new(value(&files[0], "operations.start.script").as_str().unwrap()), fixture.0.join("source/tools/start.cmd"));
    assert!(find(&files[0], "tasks.metadata_file").is_none());
    assert_eq!(Path::new(value(&files[1], "tasks.metadata_file").as_str().unwrap()), catalog);
    assert_eq!(Path::new(value(&files[2], "extensions[0].entrypoint").as_str().unwrap()), fixture.0.join("source/tools/fixed.ts"));

    assert_eq!(value(&source_files[0], "local_file"), "../machine/local.toml");
    assert_eq!(value(&source_files[0], "operations.start.script"), "${core.agent.toolkit}/start.cmd");
    assert_eq!(value(&source_files[0], "operations.start.working_directory"), "work");
    assert_eq!(value(&source_files[0], "core.roots.checkout"), "main-source");
    assert_eq!(value(&source_files[0], "core.values.label"), "main label");
    assert_eq!(value(&source_files[0], "core.values.apiToken"), "[redacted]");
    assert!(find(&source_files[0], "shutdown.countdown_seconds").is_none());
    assert!(find(&source_files[0], "tasks.metadata_file").is_none());
    assert_eq!(value(&source_files[1], "core.roots.checkout"), "../source");
    assert_eq!(value(&source_files[1], "core.agent.toolkit"), "${core.roots.checkout}/tools");
    assert_eq!(value(&source_files[1], "features.suite.mcp.codebase_memory_mcp"), "${core.agent.toolkit}/mcp");
    assert_eq!(Path::new(value(&files[1], "features.suite.mcp.codebase_memory_mcp").as_str().unwrap()), fixture.0.join("source/tools/mcp"));
    assert_eq!(value(&source_files[1], "core.values.label"), "local label");
    assert_eq!(value(&source_files[1], "tasks.metadata_file"), "catalog.toml");
    assert!(find(&source_files[1], "operations.start.script").is_none());
    assert_eq!(value(&source_files[2], "extensions[0].entrypoint"), "${core.agent.toolkit}/fixed.ts");
    assert!(find(&source_files[2], "models[0].thinking").is_none());

    let updated = original.replace("Original agent", "Updated agent").replace("${core.agent.toolkit}/fixed.ts", "changed.ts");
    std::fs::write(&catalog, updated).unwrap();
    std::fs::write(&definitions, r#"{"tasks":[]}"#).unwrap();
    let after = read(&app, EFFECTIVE).await;
    let source_after = read(&app, SOURCE).await;
    assert_eq!(after["taskIssues"], serde_json::json!([]));
    assert_eq!(source_after["taskIssues"], serde_json::json!([]));
    assert_eq!(source_after["diagnostics"], source["diagnostics"]);
    assert_eq!(&after["files"].as_array().unwrap()[..2], &files[..2]);
    assert_eq!(&source_after["files"].as_array().unwrap()[..2], &source_files[..2]);
    assert_eq!(value(&after["files"][2], "harnesses[0].label"), "Updated agent");
    assert_eq!(value(&source_after["files"][2], "harnesses[0].label"), "Updated agent");
    assert_eq!(value(&source_after["files"][2], "extensions[0].entrypoint"), "changed.ts");
    assert_eq!(Path::new(value(&after["files"][2], "extensions[0].entrypoint").as_str().unwrap()), fixture.0.join("machine/changed.ts"));

    for invalid in [
        "api_key = 'hide-invalid-secret'".to_owned(),
        original.replace("${core.agent.toolkit}/fixed.ts", "prefix/${core.roots.hide-invalid-root}/fixed.ts"),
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
        ("[core.agent]\ntoolkit = '${core.roots.checkout}'\n[core.roots]\ncheckout = '${core.agent.toolkit}'\n", "循环"),
        ("[core.agent]\ntoolkit = '${core.roots.missing}'\n", "missing"),
        ("[core.agent]\ntoolkit = ''\n", "不能为空"),
        ("[core.agent]\ntoolkit = 'before/${core.roots.checkout}'\n[core.roots]\ncheckout = '.'\n", "前缀"),
        ("[core.agent]\ntoolkit = '${core.roots.checkout}/x/${core.roots.checkout}'\n[core.roots]\ncheckout = '.'\n", "前缀"),
        ("[core.agent]\ntoolkit = '${}'\n", "名称"),
    ] {
        let fixture = Fixture::new();
        fixture.write("paths.toml", roots);
        let file = fixture.write("config.toml", &config("local_file = 'paths.toml'"));
        let loaded = Config::load(&file).unwrap();
        let error = loaded.feature_error("operations.start.script").unwrap();
        assert!(error.contains(diagnostic), "{error}");
    }
}

#[test]
fn config_load_rejects_missing_local_files_and_defers_unconfigured_operations() {
    let fixture = Fixture::new();
    let file = fixture.write("config.toml", &config("local_file = 'missing.toml'"));
    let error = format!("{:#}", Config::load(&file).unwrap_err());
    assert!(error.contains("missing.toml"), "{error}");
    fixture.write("config.toml", &config(""));
    let loaded = Config::load(&file).unwrap();
    assert!(loaded.feature_error("operations.start.script").unwrap().contains("core.agent.toolkit"));
}

#[cfg(windows)]
#[test]
fn config_load_rejects_drive_relative_paths_but_keeps_absolute_windows_paths() {
    let fixture = Fixture::new();
    let plain = config("")
        .replace("${core.agent.toolkit}/start.cmd", "start.cmd")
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
    fixture.write("paths.toml", "[core.roots]\ncheckout = 'C:relative'\n[core.agent]\ntoolkit = '${core.roots.checkout}/tools'\n");
    let file = fixture.write("config.toml", &config("local_file = 'paths.toml'"));
    let loaded = Config::load(&file).unwrap();
    let error = loaded.feature_error("operations.start.script").unwrap();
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
    let raw = config("[docks]\ncreate_parent_directory = 'new-docks'")
        .replace("${core.agent.toolkit}/start.cmd", "start.cmd")
        .replace("${core.roots.checkout}", "work")
        .replace("workspace_name = 'isolated'", "workspace_name = 'isolated'\nexecutable = './bin/herdr'");
    let file = fixture.write("config.toml", &raw);
    let loaded = Config::load(&file).unwrap();
    assert_eq!(loaded.operations.start.script, fixture.0.join("start.cmd"));
    assert_eq!(Path::new(loaded.agent_host.implementations["tui"].config["executable"].as_str().unwrap()), fixture.0.join("bin/herdr"));
    assert_eq!(loaded.docks.create_parent_directory, Some(fixture.0.join("new-docks")));
    let invalid = raw.replace("script = 'start.cmd'", "script = 'prefix/${core.agent.toolkit}'");
    fixture.write("config.toml", &invalid);
    assert!(Config::load(&file).is_err());
}
