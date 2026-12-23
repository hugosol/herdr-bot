//! Task environment arguments are re-read for every launch and survive runtime recreation.
#[path = "../common/mod.rs"]
mod common;
use common::{TempDir, write_suite};
use pi_argonauts::{suites::Suites, tasks::{Task, Tasks}};
use serde_json::{Value, json};
use std::{fs, path::Path, sync::Arc};

fn task() -> Task {
    serde_json::from_value(json!({"id":"task-1","name":"Web","harness":"pi","taskType":"normal","model":"default","thinking":"default","skill":null,"prompt":"","suite":"web-pi"})).unwrap()
}

fn runtime(root: &TempDir) -> Tasks {
    Tasks::new(root.path().join("tasks.json"), common::test_metadata_file(), Default::default(),
        Arc::new(Suites::new(root.path().join("packages"), root.path().join("generated"))))
}

fn values<'a>(args: &'a [String], flag: &'a str) -> impl Iterator<Item = &'a str> {
    args.windows(2).filter(move |pair| pair[0] == flag).map(|pair| pair[1].as_str())
}

#[test]
fn next_launch_and_recreated_runtime_use_latest_suite_paths_and_deduplicate_sources() {
    let root = TempDir::new("latest Suite extension source");
    let directory = root.path().join("packages");
    let package = write_suite(&directory, "web-pi", json!({
        "name":"Web", "harness":"pi", "codemode":"on", "extensions":["first.ts", "./first.ts"]
    }));
    let current = runtime(&root);
    let sources = |tasks: &Tasks| {
        let args = tasks.prepare_environment(&task(), root.path()).unwrap();
        values(&args, "--extension").filter(|entry| entry.ends_with(".ts")).map(std::path::PathBuf::from).collect::<Vec<_>>()
    };
    assert_eq!(sources(&current), [package.join("first.ts")]);
    write_suite(&directory, "web-pi", json!({"name":"Renamed", "harness":"pi", "codemode":"on",
        "extensions":["source entries/second.ts"]}));
    let expected = [package.join("source entries/second.ts")];
    assert_eq!(sources(&current), expected);
    assert_eq!(sources(&runtime(&root)), expected);
}

#[test]
fn pi_native_sources_and_mcp_use_the_package_base_without_touching_user_configuration() {
    let root = TempDir::new("Pi package arguments");
    let directory = root.path().join("packages");
    let package = write_suite(&directory, "web-pi", json!({
        "name":"Web", "harness":"pi", "codemode":"only", "skills":["skills", "single/SKILL.md"],
        "prompts":["templates", "standalone.md"], "extensions":["source entries/web.ts"]
    }));
    let native = json!({"mcpServers":{
        "tool":{"command":"./bin/server", "args":["../literal", "${cwd}/project"], "cwd":"work", "env":{"TOKEN":"./literal"}},
        "bare":{"command":"native-on-path"}, "remote":{"url":"https://example.invalid/mcp"}
    }}).to_string();
    fs::write(package.join("mcp.json"), &native).unwrap();
    let auth = package.join("auth.json");
    fs::write(&auth, "not Suite configuration").unwrap();
    let tasks = runtime(&root);
    let args = tasks.prepare_environment(&task(), root.path()).unwrap();
    for flag in ["--no-skills", "--no-prompt-templates"] {
        assert_eq!(args.iter().filter(|arg| *arg == flag).count(), 1, "{args:?}");
    }
    assert_eq!(values(&args, "--skill").map(Path::new).collect::<Vec<_>>(), [package.join("skills"), package.join("single/SKILL.md")]);
    assert_eq!(values(&args, "--prompt-template").map(Path::new).collect::<Vec<_>>(), [package.join("templates"), package.join("standalone.md")]);
    let extensions = values(&args, "--extension").collect::<Vec<_>>();
    assert!(extensions.contains(&"builtin:mcp"));
    assert!(extensions.contains(&"builtin:tool-search"));
    assert!(!extensions.contains(&"builtin:codemode"));
    assert!(extensions.iter().any(|entry| Path::new(entry) == package.join("source entries/web.ts")));
    let config = Path::new(values(&args, "--pi-suite-config").next().unwrap());
    assert!(config.starts_with(root.path().join("generated/web-pi")));
    assert!(config.ends_with("pi-suite.json"));
    let original = fs::read(config).unwrap();
    let delivered: Value = serde_json::from_slice(&original).unwrap();
    assert_eq!(delivered, json!({"version":1, "codemode":"only", "mcpServers":{
        "tool":{"command":package.join("bin").join("server"), "args":["../literal", "${cwd}/project"], "cwd":package.join("work"), "env":{"TOKEN":"./literal"}},
        "bare":{"command":"native-on-path"}, "remote":{"url":"https://example.invalid/mcp"}
    }}));
    assert_eq!(tasks.prepare_environment(&task(), root.path()).unwrap(), args);
    assert_eq!(fs::read_to_string(package.join("mcp.json")).unwrap(), native);
    fs::remove_file(package.join("mcp.json")).unwrap();
    write_suite(&directory, "web-pi", json!({"name":"Web", "harness":"pi", "codemode":"on"}));
    let updated = tasks.prepare_environment(&task(), root.path()).unwrap();
    let next = Path::new(values(&updated, "--pi-suite-config").next().unwrap());
    assert_ne!(next, config);
    assert_eq!(serde_json::from_slice::<Value>(&fs::read(next).unwrap()).unwrap(), json!({"version":1,"codemode":"on","mcpServers":{}}));
    assert_eq!(fs::read(config).unwrap(), original);
    assert!(!package.join("pi-suite.json").exists());
    assert_eq!(fs::read_to_string(auth).unwrap(), "not Suite configuration");
    for file in [config, next] {
        assert!(!file.parent().unwrap().join("auth.json").exists());
    }
}

#[test]
fn no_selection_does_not_need_package_storage_or_output_directories() {
    use pi_argonauts::tasks::Harness;
    let root = TempDir::new("no Suite selection");
    fs::write(root.path().join("packages"), "not a directory").unwrap();
    fs::write(root.path().join("generated"), "not a directory").unwrap();
    let tasks = runtime(&root);
    let mut selected = task();
    selected.env.suite = None;
    let pi = tasks.prepare_environment(&selected, root.path()).unwrap();
    assert_eq!(values(&pi, "--extension").collect::<Vec<_>>(), ["builtin:mcp", "builtin:tool-search", "builtin:codemode"]);
    assert!(!pi.iter().any(|arg| arg == "--pi-suite-config" || arg == "--no-skills"));
    selected.harness = Harness::Omp;
    assert!(tasks.prepare_environment(&selected, root.path()).unwrap().is_empty());
    selected.env.suite = Some("selected".to_owned());
    assert!(tasks.prepare_environment(&selected, root.path()).is_err());
}

#[test]
fn connect_argo_loads_once_with_or_without_suite_for_each_host_and_execution_role() {
    use pi_argonauts::tasks::{Harness, catalog::ExecutionRole};
    let root = TempDir::new("fixed connect launch boundary");
    let directory = root.path().join("packages");
    write_suite(&directory, "web-omp", json!({"name":"Selected", "harness":"omp"}));
    write_suite(&directory, "web-pi", json!({"name":"Selected", "harness":"pi", "codemode":"on"}));
    let runtime = runtime(&root);
    for (harness, compatible) in [(Harness::Omp, "web-omp"), (Harness::Pi, "web-pi")] {
        for suite in [None, Some(compatible)] {
            let mut selected = task();
            selected.harness = harness;
            selected.env.suite = suite.map(str::to_owned);
            for role in [ExecutionRole::Standalone, ExecutionRole::Manager, ExecutionRole::Node] {
                let mut preset = runtime.catalog().unwrap().resolve_for_role(&selected, role).unwrap();
                preset.env.suite_args = runtime.prepare_environment(&selected, root.path()).unwrap();
                let connect = preset.env.extensions.iter().find(|extension| extension.id == format!("{}-connect-argo", harness.label())).unwrap();
                let expected = connect.entrypoint.to_string_lossy().into_owned();
                let args = pi_argonauts::agents::agent_launch_args(&preset.env, None);
                assert_eq!(args.windows(2).filter(|pair| pair[0] == "--extension" && pair[1] == expected).count(), 1,
                    "{harness:?} {suite:?} {role:?}: {args:?}");
                assert!(preset.env.extensions.iter().all(|extension| extension.harness == harness));
                for extension in &preset.env.extensions {
                    if extension.id.ends_with("-node-agent") { assert_eq!(role, ExecutionRole::Node); }
                    assert!(!extension.id.ends_with("-manager-agent"), "retired manager role must not be loaded");
                }
            }
        }
    }
}
