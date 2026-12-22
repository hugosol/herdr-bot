use std::{fs, path::{Path, PathBuf}};
use serde_json::{Value, json};
use super::{Suites, environment_suites};
use crate::{paths::Roots, tasks::{Harness, TaskError}};

struct Deployment(PathBuf);

impl Deployment {
    fn new() -> Self {
        let directory = std::env::temp_dir().join(format!("suite-check-{}", crate::agents::new_launch_id()));
        fs::create_dir(&directory).unwrap();
        Self(directory)
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

impl Drop for Deployment {
    fn drop(&mut self) { fs::remove_dir_all(&self.0).unwrap(); }
}

#[test]
fn suite_commands_use_the_declaring_package_even_without_a_prior_check() {
    let d = Deployment::new();
    d.write("setup.toml", "[core.runner.executable]\ntype = 'command'\ncommand = 'run-tool'\n");
    d.write("settings.toml", "[features.tools]\nroot = 'tools'\n");
    d.write("suites/owner/setup.toml", r#"[features.adapter.executable]
type = 'file'
entry = '${features.tools.root}/custom-adapter'
"#);
    d.write("suites/owner/suite.json", r#"{"name":"Debug","harness":"omp","skills":["missing-skill","${cwd}/optional"]}"#);
    d.write("suites/other/suite.json", r#"{"name":"Other","harness":"pi","codemode":"on"}"#);
    d.write("suites/owner/dap.json", r#"{"adapters":{"debug":{"command":"${environment.features.adapter}"}}}"#);
    d.write("suites/owner/lsp.json", r#"{"servers":{"tool":{"command":"${environment.core.runner}","args":["${port}"]}}}"#);
    d.write("suites/other/mcp.json", r#"{"mcpServers":{"debug":{"command":"${environment.features.adapter}"}}}"#);
    let suites = Suites::new(d.0.join("suites"), d.0.join("generated"));
    let roots = Roots::load_with_suites(&d.0.join("settings.toml"), &suites.directory).unwrap();
    let list = suites.list().unwrap();
    let owner = list.iter().find(|s| s.id == "owner").unwrap();
    let other = list.iter().find(|s| s.id == "other").unwrap();
    for result in [
        suites.prepare_environment(Some(other), Harness::Pi, &roots, &d.0).map(drop),
        suites.validate_environment(Some(other), Harness::Pi, &roots),
    ] {
        assert!(matches!(result, Err(TaskError::InvalidSuite(message)) if message.contains("features.adapter")));
    }
    assert!(!suites.generated_directory.exists());
    let snapshot = environment_suites(&suites.directory, &roots, false);
    let status = snapshot.iter().find(|s| s.id == "owner").unwrap();
    assert_eq!(status.dependencies, ["core.omp", "core.runner", "features.adapter"]);
    assert!(status.issues.is_empty(), "{:?}", status.issues);
    let status = snapshot.iter().find(|s| s.id == "other").unwrap();
    assert_eq!(status.dependencies, ["core.pi", "features.adapter"]);
    assert!(status.issues.iter().any(|issue| issue.contains("features.adapter")));
    let checked = environment_suites(&suites.directory, &roots, true);
    let status = checked.iter().find(|s| s.id == "owner").unwrap();
    assert!(status.issues.iter().any(|issue| issue.contains("missing-skill")));
    assert!(!status.issues.iter().any(|issue| issue.contains("optional")));

    let args = suites.prepare_environment(Some(owner), Harness::Omp, &roots, &d.0).unwrap();
    let plugin = Path::new(&args.windows(2).find(|pair| pair[0] == "--plugin-dir").unwrap()[1]);
    let document = |name: &str| serde_json::from_slice::<Value>(&fs::read(plugin.join(name)).unwrap()).unwrap();
    assert_eq!(document("dap.json")["adapters"]["debug"]["command"], json!(d.0.join("tools").join("custom-adapter")));
    assert_eq!(document("lsp.json")["servers"]["tool"], json!({"command":"run-tool", "args":["${port}"]}));

    d.write("settings.toml", "[environment.features.adapter.executable]\ntype='command'\ncommand='custom-debugger'");
    let overridden = Roots::load_with_suites(&d.0.join("settings.toml"), &suites.directory).unwrap();
    assert_eq!(overridden.environment_command("owner", "features.adapter").unwrap(), Path::new("custom-debugger"));
}

#[test]
fn only_whole_native_commands_accept_environment_references() {
    let d = Deployment::new();
    let suites = Suites::new(d.0.join("suites"), d.0.join("generated"));
    d.write("suites/tools/suite.json", r#"{"name":"Tools","harness":"omp"}"#);
    for config in [
        json!({"command":"${environment.core.git}/suffix"}),
        json!({"command":"${environment.features..tool}"}),
        json!({"command":"${OMP_PLUGIN_ROOT}/${environment.core.git}"}),
        json!({"cwd":"${environment.core.git}"}),
        json!({"args":["${environment.core.git}"]}),
        json!({"env":{"TOOL":"${environment.core.git}"}}),
    ] {
        d.write("suites/tools/mcp.json", &json!({"mcpServers":{"tool":config}}).to_string());
        let warnings = suites.check("tools", &Roots::default()).unwrap();
        assert!(warnings.iter().any(|message| message.contains("mcp.json") && message.contains("command")), "{config}: {warnings:?}");
    }
    d.write("suites/tools/suite.json", r#"{"name":"Tools","harness":"omp","extensions":["${environment.core.git}"]}"#);
    d.write("suites/tools/mcp.json", r#"{"mcpServers":{}}"#);
    let warnings = suites.check("tools", &Roots::default()).unwrap();
    assert!(warnings.iter().any(|message| message.contains("extensions")));
}
