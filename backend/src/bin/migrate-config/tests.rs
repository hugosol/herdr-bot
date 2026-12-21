use super::*;
use std::fs;

struct Deployment(PathBuf);

impl Deployment {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("migrate-config-{}", herdr_bot::chats::new_creation_id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn write(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap()
    }

    fn migrate(&self, args: &[&str]) -> Result<usize> {
        run(args.iter().map(|arg| {
            if arg.starts_with("--") { OsString::from(*arg) } else { self.0.join(arg).into_os_string() }
        }))
    }
}

impl Drop for Deployment {
    fn drop(&mut self) { fs::remove_dir_all(&self.0).unwrap(); }
}

#[test]
fn plan_and_apply_move_only_the_four_keys_and_leave_other_settings_intact() {
    let dir = Deployment::new();
    let local = "\u{feff}# local\r\nfeatures.operations.streaming = '' # explicitly empty\r\n\
        features.operations.command = 'stay'\r\n\
        [features.roots]\r\nzone_parent = 'D:/zones'\r\nother = false\r\n\
        [features.server]\r\nproxy = 'http://localhost' # proxy\r\nproxy_port = 8080\r\n\
        [features.chat.pi-durable.native_workflow]\r\nmodule = 'workflow.mjs'\r\n\
        [core.server]\r\nproxy = '/*unset*/'\r\nport = 80\r\n\
        [environment.core.pi]\r\nrequires = ['ignored']\r\n";
    dir.write("local", local);
    dir.write("server", "# ${features.server.proxy}\nscript = '${features.operations.streaming}/run'\n");
    let mut args = vec!["--config", "local", "--config", "server"];
    assert_eq!(dir.migrate(&args).unwrap(), 2);
    assert_eq!(dir.read("local"), local);
    args.push("--apply");
    assert_eq!(dir.migrate(&args).unwrap(), 2);
    let text = dir.read("local");
    assert!(text.starts_with("\u{feff}") && text.contains("# local\r\n"));
    assert!(text.contains("# explicitly empty") && text.contains("# proxy"));
    let table = toml::from_str::<toml::Table>(&text).unwrap();
    assert_eq!(table["core"]["operations"]["streaming"].as_str(), Some(""));
    assert_eq!(table["core"]["roots"]["zone_parent"].as_str(), Some("D:/zones"));
    assert_eq!(table["core"]["chat"]["pi-durable"]["native_workflow"]["module"].as_str(), Some("workflow.mjs"));
    assert_eq!(table["core"]["server"]["proxy"].as_str(), Some("http://localhost"));
    assert_eq!(table["core"]["server"]["port"].as_integer(), Some(80));
    assert_eq!(table["features"]["operations"]["command"].as_str(), Some("stay"));
    assert_eq!(table["features"]["roots"]["other"].as_bool(), Some(false));
    assert_eq!(table["features"]["server"]["proxy_port"].as_integer(), Some(8080));
    assert!(table["features"]["server"].get("proxy").is_none());
    assert_eq!(table["environment"]["core"]["pi"]["requires"][0].as_str(), Some("ignored"));
    let server = dir.read("server");
    assert!(server.contains("# ${features.server.proxy}") && server.contains("${core.operations.streaming}/run"));
    assert_eq!(dir.migrate(&args).unwrap(), 0);
    assert_eq!(dir.read("local"), text);
}

#[test]
fn suite_drops_the_duplicate_declaration_and_only_environment_relations_are_renamed() {
    let dir = Deployment::new();
    dir.write("root", "[config.features.server]\nproxy = '/*unset*/'\n[environment.core.pi]\nrequires = ['core.node'] # pi\n");
    dir.write("suite", "[config.features.server]\nproxy = '/*unset*/' # shared\n\
        requires = 'literal'\n[environment]\nrequires = ['core.git']\n\
        [environment.features.group.tool]\npath = '${features.roots.zone_parent}/tool'\n");
    let args = ["--apply", "--root-setup", "root", "--suite-setup", "suite"];
    assert_eq!(dir.migrate(&args).unwrap(), 2);
    let root = dir.read("root");
    assert!(root.contains("# pi"));
    let root: toml::Table = toml::from_str(&root).unwrap();
    assert_eq!(root["core"]["proxy"]["config"]["core"]["server"]["proxy"].as_str(), Some(UNSET));
    assert_eq!(root["core"]["pi"]["dependencies"][0].as_str(), Some("core.node"));
    let suite = dir.read("suite");
    assert!(suite.contains("# shared"));
    let suite: toml::Table = toml::from_str(&suite).unwrap();
    assert!(suite.get("config").is_none() && suite.get("environment").is_none() && suite.get("core").is_none());
    assert!(suite["features"]["server"].get("proxy").is_none());
    let settings = &suite["features"]["server"]["requires"]["config"];
    assert_eq!(settings["features"]["server"]["requires"].as_str(), Some("literal"));
    assert_eq!(suite["dependencies"][0].as_str(), Some("core.git"));
    let executable = &suite["features"]["group"]["tool"]["executable"];
    assert_eq!(executable["type"].as_str(), Some("file"));
    assert_eq!(executable["entry"].as_str(), Some("${core.roots.zone_parent}/tool"));
    assert_eq!(dir.migrate(&args).unwrap(), 0);
}

#[test]
fn a_conflict_or_malformed_definition_prevents_all_writes() {
    let dir = Deployment::new();
    let local = "features.server.proxy = 'localhost'\n";
    dir.write("local", local);
    for (flag, problem) in [
        ("--config", "features.server.proxy = ''\ncore.server.proxy = 'private'"),
        ("--config", "features.server.proxy = 'private'\ncore.server = 1"),
        ("--config", "[broken"),
        ("--config", "[environment.core.node]\npath = 'private'\nexecutable = { type='command', command='node' }"),
        ("--config", "[environment.features.ok-use.python]\npath = 'private'\nexecutable.type='file'\nexecutable.entry='other'"),
        ("--root-setup", "[environment.core.node]\nprobe=['private']\ncheck_params=[]"),
        ("--root-setup", "[config.core.chat]\ntoolkit={ value='private', required=1 }"),
        ("--suite-setup", "config.features.shared='private'\n[environment.features.a]\npath='${features.shared}/a'\n[environment.features.b]\npath='${features.shared}/b'"),
        ("--suite-setup", "config.features.server.proxy = 'private'"),
        ("--suite-setup", "environment.requires = ['core.git']\nenvironment.dependencies = []"),
        ("--json", r#"{"prompt":"${features.server.proxy}""#),
    ] {
        dir.write("problem", problem);
        let err = dir.migrate(&["--config", "local", "--apply", flag, "problem"]).unwrap_err();
        assert!(!format!("{err:#}").contains("private"));
        assert_eq!(dir.read("local"), local);
        assert_eq!(dir.read("problem"), problem);
    }
}

#[test]
fn inline_tables_merge_equal_values_and_keep_a_configured_destination() {
    let dir = Deployment::new();
    dir.write("local", "features = { server.proxy = '/*unset*/', roots.zone_parent = 'dir', operations.streaming = 'run' }\n\
        core = { server.proxy = 'local', roots.zone_parent = \"dir\" }\n");
    let args = ["--config", "local", "--apply"];
    assert_eq!(dir.migrate(&args).unwrap(), 1);
    let table: toml::Table = toml::from_str(&dir.read("local")).unwrap();
    assert_eq!(table["core"]["server"]["proxy"].as_str(), Some("local"));
    assert_eq!(table["core"]["roots"]["zone_parent"].as_str(), Some("dir"));
    assert_eq!(table["core"]["operations"]["streaming"].as_str(), Some("run"));
    assert_eq!(dir.migrate(&args).unwrap(), 0);
}

#[test]
fn root_unifies_wrappers_probes_and_legacy_core_keys_without_inheriting_requirements() {
    let dir = Deployment::new();
    dir.write("root", r#"# installation requirements
[config.core.chat]
toolkit = { value = 'toolkit' , required = true } # configured
[config.core.chat.agents]
pi = '/*unset*/'
omp = { value = 'omp-data', required = true }
[config.core.chat.pi-durable]
auth_file = '${core.chat.agents.pi}/auth.json'
[config.features.chat.pi-durable.native_workflow]
module = 'workflow'
[config.features.operations]
streaming = 'run'
[config.core.roots]
zone_parent = { value = 'zones', required = false }
[environment.core.node]
probe = ['--version'] # node version
expect_pattern = '^v\d+'
[environment.core.pi]
dependencies = ['core.node']
probe = []
[environment.core.omp]
requires = ['core.bun']
[environment.core.herdr-app]
"#);
    let args = ["--root-setup", "root", "--apply"];
    assert_eq!(dir.migrate(&args).unwrap(), 1);
    let text = dir.read("root");
    for comment in ["# installation requirements", "# configured", "# node version"] {
        assert!(text.contains(comment));
    }
    let table: toml::Table = toml::from_str(&text).unwrap();
    let core = &table["core"];
    for name in ["node", "toolkit", "pi"] {
        assert_eq!(core[name]["required"].as_bool(), Some(true));
    }
    assert_eq!(core["toolkit"]["config"]["core"]["chat"]["toolkit"].as_str(), Some("toolkit"));
    assert_eq!(core["pi"]["config"]["core"]["chat"]["agents"]["pi"].as_str(), Some(UNSET));
    assert_eq!(core["pi"]["executable"]["check_params"].as_array().unwrap().len(), 0);
    assert_eq!(core["pi"]["dependencies"][0].as_str(), Some("core.node"));
    assert_eq!(core["omp"]["config"]["core"]["chat"]["agents"]["omp"].as_str(), Some("omp-data"));
    assert_eq!(core["omp"]["dependencies"][0].as_str(), Some("core.bun"));
    assert!(core["omp"].get("required").is_none());
    let node = &core["node"]["executable"];
    assert_eq!(node["type"].as_str(), Some("command"));
    assert_eq!(node["command"].as_str(), Some("node"));
    assert_eq!(node["check_params"][0].as_str(), Some("--version"));
    assert_eq!(node["expect_pattern"].as_str(), Some(r"^v\d+"));
    assert_eq!(core["herdr-app"]["executable"]["command"].as_str(), Some("herdr-app"));
    assert!(core["herdr-app"]["executable"].get("check_params").is_none());
    let durable = &core["pi-durable"];
    assert!(durable.get("dependencies").is_none() && durable.get("required").is_none());
    let settings = &durable["config"]["core"]["chat"]["pi-durable"];
    assert_eq!(settings["auth_file"].as_str(), Some("${core.chat.agents.pi}/auth.json"));
    assert_eq!(settings["native_workflow"]["module"].as_str(), Some("workflow"));
    assert_eq!(core["streaming"]["config"]["core"]["operations"]["streaming"].as_str(), Some("run"));
    assert_eq!(core["zone_parent"]["config"]["core"]["roots"]["zone_parent"].as_str(), Some("zones"));
    assert_eq!(dir.migrate(&args).unwrap(), 0);
}

#[test]
fn local_overrides_keep_dotted_inline_and_section_formatting_and_custom_filenames() {
    let dir = Deployment::new();
    let before = "\u{feff}# local\r\nenvironment.core.node.path  = 'D:\\bin\\runtime.exe' # mine\r\n\
        other = 'no change'\r\nenvironment.features.ok-use.python.path='venv/py'\r\n\
        environment.core.git = { path = 'bin/git' }\r\n\
        [environment.core.pi]\r\npath = '${core.roots.pi}/alternate.cmd'\r\n\
        [environment.core.omp.executable]\r\ntype='command'\r\ncommand='omp-dev'";
    dir.write("local", before);
    let args = ["--config", "local", "--apply"];
    assert_eq!(dir.migrate(&args).unwrap(), 1);
    let text = dir.read("local");
    assert!(text.starts_with("\u{feff}# local\r\n"));
    assert!(text.contains("'D:\\bin\\runtime.exe' } # mine\r\nother = 'no change'\r\n"));
    assert!(text.ends_with("[environment.core.omp.executable]\r\ntype='command'\r\ncommand='omp-dev'"));
    let table: toml::Table = toml::from_str(&text).unwrap();
    let env = &table["environment"];
    for (dep, expected) in [
        (&env["core"]["node"], r"D:\bin\runtime.exe"),
        (&env["features"]["ok-use"]["python"], "venv/py"),
        (&env["core"]["git"], "bin/git"),
        (&env["core"]["pi"], "${core.roots.pi}/alternate.cmd"),
    ] {
        assert!(dep.get("path").is_none());
        let executable = &dep["executable"];
        assert_eq!(executable.as_table().unwrap().len(), 2);
        assert_eq!(executable["type"].as_str(), Some("file"));
        assert_eq!(executable["entry"].as_str(), Some(expected));
    }
    assert_eq!(dir.migrate(&args).unwrap(), 0);
    assert_eq!(dir.read("local"), text);
}

#[test]
fn matching_local_overrides_coalesce_and_plain_suite_settings_keep_their_types() {
    let dir = Deployment::new();
    dir.write("local", "[environment.core.node]\npath = 'local.exe' # old path\n\
        [environment.core.node.executable]\ntype = 'file'\nentry = 'local.exe' # explicit\n");
    dir.write("plain", "[features.repo]\nvalue = false\nflags = ['a', 'b']\n");
    let args = ["--config", "local", "--suite-setup", "plain", "--apply"];
    assert_eq!(dir.migrate(&args).unwrap(), 2);
    let text = dir.read("local");
    assert!(text.contains("# old path") && text.contains("# explicit"));
    let local: toml::Table = toml::from_str(&text).unwrap();
    let node = &local["environment"]["core"]["node"];
    assert!(node.get("path").is_none());
    assert_eq!(node["executable"]["entry"].as_str(), Some("local.exe"));
    let suite: toml::Table = toml::from_str(&dir.read("plain")).unwrap();
    let repo = &suite["features"]["repo"];
    assert_eq!(repo["value"]["config"]["features"]["repo"]["value"].as_bool(), Some(false));
    assert_eq!(repo["flags"]["config"]["features"]["repo"]["flags"][1].as_str(), Some("b"));
    assert_eq!(dir.migrate(&args).unwrap(), 0);
}

#[test]
fn repeated_suites_share_owners_without_conflating_values_or_claiming_derived_settings() {
    let dir = Deployment::new();
    dir.write("old", r#"[environment]
dependencies = ['core.git']
[config.features.suite.repositories]
ok_use = 'old'
extra = '${features.suite.repositories.ok_use}/other'
[environment.features.ok-use.python]
path = '${features.suite.repositories.ok_use}/bin/run.exe'
probe = ['--version']
"#);
    let new = r#"[features.ok-use.python.executable]
type = 'file'
entry = '${features.suite.repositories.ok_use}/bin/run.exe'
check_params = ['--version']
[features.ok-use.python.config]
features.suite.repositories.ok_use = 'new'
[features.distinct.config]
features.suite.repositories.sibling = 123
"#;
    dir.write("new", new);
    let args = ["--apply", "--suite-setup", "old", "--suite-setup", "new"];
    for collision in [new.replace("python.config", "other.config"), new.replace("run.exe", "other.exe")] {
        dir.write("new", &collision);
        assert!(dir.migrate(&args).is_err());
        assert!(dir.read("old").contains("[environment]"));
    }
    dir.write("new", new);
    assert_eq!(dir.migrate(&args).unwrap(), 1);
    assert_eq!(dir.read("new"), new);
    let table: toml::Table = toml::from_str(&dir.read("old")).unwrap();
    assert_eq!(table["dependencies"][0].as_str(), Some("core.git"));
    let python = &table["features"]["ok-use"]["python"];
    assert_eq!(python["config"]["features"]["suite"]["repositories"]["ok_use"].as_str(), Some("old"));
    let extra = &table["features"]["suite"]["repositories"]["extra"];
    assert_eq!(extra["config"]["features"]["suite"]["repositories"]["extra"].as_str(), Some("${features.suite.repositories.ok_use}/other"));
    assert_eq!(dir.migrate(&args).unwrap(), 0);
}

#[test]
fn json_keeps_literal_placeholders_object_keys_and_unrelated_bytes() {
    let dir = Deployment::new();
    let before = r#"{"tasks":[{"prompt":"proxy ${features.server.proxy}, $${features.server.proxy}, ${features.server.proxy_port}","id":92233720368547758089}], "${features.roots.zone_parent}": ["\u0024{features.chat.pi-durable.native_workflow.module}", "features.server.proxy"]}"#;
    let expected = r#"{"tasks":[{"prompt":"proxy ${core.server.proxy}, $${features.server.proxy}, ${features.server.proxy_port}","id":92233720368547758089}], "${features.roots.zone_parent}": ["${core.chat.pi-durable.native_workflow.module}", "features.server.proxy"]}"#;
    dir.write("tasks", before);
    let args = ["--apply", "--json", "tasks"];
    assert_eq!(dir.migrate(&args).unwrap(), 1);
    assert_eq!(dir.read("tasks"), expected);
    assert_eq!(dir.migrate(&args).unwrap(), 0);
}
