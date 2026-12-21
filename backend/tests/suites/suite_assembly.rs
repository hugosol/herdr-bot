//! Native publication through public Chat launches and Task environments.
#[path = "../common/mod.rs"]
mod common;
mod launch;
use common::{HerdrFixture, TempDir, write_suite};
use futures_util::FutureExt;
use launch::{accept, config, launch, launch_body, post, save_task, start, wait_finished};
use serde_json::{Value, json};
use std::{fs, path::{Path, PathBuf}};

async fn starts(herdr: &common::HerdrFixture, count: usize) -> Vec<Value> {
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let calls: Vec<_> = herdr.calls().into_iter().filter(|call| call["kind"] == "agent_start").collect();
            if calls.len() >= count { return calls; }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }).await.expect("both launches must reach Herdr while its first effect remains held")
}

#[tokio::test]
async fn cwd_skills_follow_each_launch_without_changing_the_shared_suite() {
    for agent in ["pi", "omp"] {
        let root = TempDir::new("Suite member projects");
        let herdr = HerdrFixture::new("project skill launches");
        let mut config = config(&root, &herdr);
        let roots = root.path().join("paths.toml");
        fs::write(&roots, "[core.roots]\nteam = 'team'\n").unwrap();
        config.roots = herdr_bot::paths::Roots::load(&roots).unwrap();
        let absolute = root.path().join("absolute");
        let shared = root.path().join("shared");
        fs::create_dir(&shared).unwrap();
        fs::create_dir_all(root.path().join(".omp/skills")).unwrap();
        let mut definition = json!({"name":"Shared", "harness":agent, "skills":[absolute,
            "${cwd}/.omp/skills", "${cwd}/missing", "${core.roots.team}/tools", "${cwd}/../shared", "fixed-missing"]});
        if agent == "pi" { definition["codemode"] = json!("on"); }
        let package = write_suite(&config.suites.directory, "shared", definition);
        let manifest = package.join("suite.json");
        let original = fs::read(&manifest).unwrap();
        let server = start(&config, &root).await;
        let task = post(&server, "/api/tasks", json!({"name":"Project", "agent":agent, "suite":"shared",
            "model":"default", "thinking":"default", "chatName":"Project {chat.no}", "prompt":""})).await;
        assert_eq!(task.status, 200, "{}", task.body);
        let saved: Value = serde_json::from_str(&task.body).unwrap();
        let release = root.path().join("release");
        herdr.set_behavior(json!({"agent_start_gate":{"wait_for_file":release,"timeout_ms":15000}}));
        let mut accepted = Vec::new();
        let observation = std::panic::AssertUnwindSafe(async {
            for zone in ["first", "second"] {
                let member = root.path().join(zone);
                let skills = member.join(".omp/skills");
                fs::create_dir_all(&skills).unwrap();
                let reply = post(&server, "/api/zones", json!({"id":zone, "path":member})).await;
                assert_eq!(reply.status, 200, "{}", reply.body);
                let mut body = launch_body(&server, &saved["tasks"][0]["id"]).await;
                body["zone"] = json!(zone);
                body["sendInitialMessage"] = json!(false);
                accepted.push(accept(&server, body).await);
                let calls = starts(&herdr, accepted.len()).await;
                let args = calls.last().unwrap()["args"].as_array().unwrap();
                let paths = args.windows(2).filter(|pair| pair[0] == "--skill")
                    .map(|pair| PathBuf::from(pair[1].as_str().unwrap())).collect::<Vec<_>>();
                assert_eq!(paths, [absolute.clone(), skills, root.path().join("team/tools"), shared.clone(), package.join("fixed-missing")]);
                assert!(!member.join("missing").exists());
            }
        }).catch_unwind().await;
        fs::write(release, "release").unwrap();
        for id in accepted { wait_finished(&server, &id).await; }
        if let Err(error) = observation { std::panic::resume_unwind(error); }
        assert_eq!(fs::read(manifest).unwrap(), original);
    }
}

#[tokio::test]
async fn cwd_skills_skip_only_absent_entries_and_never_enable_default_discovery() {
    let root = TempDir::new("optional Suite sources");
    let herdr = HerdrFixture::new("optional skill launches");
    let config = config(&root, &herdr);
    let define = |skills: Value| write_suite(&config.suites.directory, "selected",
        json!({"name":"Selected", "harness":"omp", "skills":skills}));
    define(json!(["${cwd}/absent"]));
    let server = start(&config, &root).await;
    let task = save_task(&server, "selected", "Optional").await;
    let mut body = launch_body(&server, &task).await;
    let call = launch(&server, &herdr, body.clone()).await;
    let args = call["args"].as_array().unwrap();
    assert!(args.contains(&json!("--no-skills")));
    assert!(!args.contains(&json!("--skill")));
    assert!(!root.path().join("absent").exists());
    let offset = herdr.calls().len();
    for invalid in ["${core.roots.unknown}/skills", "${cwd}bad", "${cwd}/${unknown}", "${cwd}/invalid\0entry"] {
        define(json!(["${cwd}/absent", invalid]));
        let response = post(&server, "/api/chats", body.clone()).await;
        assert_eq!(response.status, 400, "{invalid}: {}", response.body);
        assert_eq!(serde_json::from_str::<Value>(&response.body).unwrap()["code"], "task-suite-invalid");
    }
    assert_eq!(herdr.calls().len(), offset);
    body["suite"] = Value::Null;
    let call = launch(&server, &herdr, body).await;
    assert!(!call["args"].as_array().unwrap().iter().any(|arg| arg == "--no-skills" || arg == "--skill"));
}

#[cfg(windows)]
#[tokio::test]
async fn cwd_skills_permission_denied_is_not_a_missing_source() {
    let root = TempDir::new("denied Suite entry");
    let herdr = HerdrFixture::new("denied skill launch");
    let config = config(&root, &herdr);
    let parent = root.path().join("private");
    let entry = parent.join("skills");
    fs::create_dir_all(&entry).unwrap();
    write_suite(&config.suites.directory, "restricted", json!({"name":"Restricted", "harness":"omp",
        "skills":["${cwd}/absent", "${cwd}/private/skills"]}));
    let server = start(&config, &root).await;
    let task = save_task(&server, "restricted", "Access").await;
    let body = launch_body(&server, &task).await;
    let acl = |args: [&str; 2]| {
        let result = std::process::Command::new("icacls").arg(&parent).args(args).output().unwrap();
        assert!(result.status.success(), "{result:?}");
    };
    acl(["/deny", "*S-1-1-0:(OI)(CI)(RD,RA,X)"]);
    let probe = entry.metadata();
    let response = std::panic::AssertUnwindSafe(post(&server, "/api/chats", body)).catch_unwind().await;
    acl(["/remove:d", "*S-1-1-0"]);
    assert_eq!(probe.unwrap_err().kind(), std::io::ErrorKind::PermissionDenied);
    let response = response.unwrap();
    assert_eq!(response.status, 400, "{}", response.body);
    assert!(response.body.contains("${cwd}/private/skills"), "{}", response.body);
    assert!(herdr.calls().is_empty());
}

fn native_argument(call: &Value, flag: &str) -> std::path::PathBuf {
    let args = call["argv"].as_array().unwrap();
    let index = args.iter().position(|arg| arg == flag).unwrap();
    args[index + 1].as_str().unwrap().into()
}

#[tokio::test]
async fn failed_resource_check_leaves_no_partial_assembly_or_deleted_unowned_files() {
    resource_check_failure(false).await;
}

#[cfg(windows)]
#[tokio::test]
async fn controlled_read_permission_failure_preserves_source_and_unowned_output_without_starting_herdr() {
    resource_check_failure(true).await;
}

async fn resource_check_failure(locked: bool) {
    let root = TempDir::new("Suite assembly ownership");
    let herdr = HerdrFixture::new("assembly failure Herdr");
    let config = config(&root, &herdr);
    let package = write_suite(&config.suites.directory, "selected", json!({"name":"Selected", "harness":"omp"}));
    let mcp = r#"{"mcpServers":{"tool":{"command":"controlled"}}}"#;
    fs::write(package.join("mcp.json"), mcp).unwrap();
    let entry = package.join("lsp.json");
    let native = r#"{"servers":{"fixture":{"command":"fixture-lsp"}}}"#;
    fs::write(&entry, native).unwrap();
    let unowned = config.suites.generated_directory.join("selected/user-note.txt");
    fs::create_dir_all(unowned.parent().unwrap()).unwrap();
    fs::write(&unowned, "UNOWNED-KEEP-746").unwrap();
    let server = start(&config, &root).await;
    let task = save_task(&server, "selected", "Assembly").await;
    let body = launch_body(&server, &task).await;
    #[cfg(windows)]
    let lock = if locked {
        use std::os::windows::fs::OpenOptionsExt;
        Some(fs::OpenOptions::new().read(true).share_mode(0).open(&entry).unwrap())
    } else { None };
    if !locked { fs::write(&entry, "{broken").unwrap(); }
    let response = post(&server, "/api/chats", body).await;
    #[cfg(windows)]
    drop(lock);
    assert_eq!(response.status, 400, "{}", response.body);
    assert!(response.body.contains("lsp.json"), "{}", response.body);
    assert!(herdr.calls().is_empty());
    assert_eq!(fs::read_to_string(&entry).unwrap(), if locked { native } else { "{broken" });
    assert_eq!(fs::read_to_string(package.join("mcp.json")).unwrap(), mcp);
    assert_eq!(fs::read_to_string(&unowned).unwrap(), "UNOWNED-KEEP-746");
    let names: Vec<_> = fs::read_dir(unowned.parent().unwrap()).unwrap()
        .map(|entry| entry.unwrap().file_name()).collect();
    assert_eq!(names, ["user-note.txt"], "failed launch published partial resources");
}

#[tokio::test]
async fn suite_feature_references_distinguish_skills_commands_and_native_arguments() {
    for command in ["translate", "./bin/translate"] {
        let root = TempDir::new("Suite feature bindings");
        let herdr = HerdrFixture::new("feature command");
        let mut config = config(&root, &herdr);
        let machine = root.path().join("machine");
        fs::create_dir(&machine).unwrap();
        let file = machine.join("settings.toml");
        fs::write(&file, format!(r#"[features.translate]
base = 'library'
skills = '${{features.translate.base}}/skills'
command = '{command}'
invalid = '/*unset*/'
"#)).unwrap();
        config.roots = herdr_bot::paths::Roots::load(&file).unwrap();
        let package = write_suite(&config.suites.directory, "translation", json!({
            "name":"Translate", "harness":"omp", "skills":["${features.translate.skills}"]
        }));
        let lsp = package.join("lsp.json");
        fs::write(&lsp, r#"{"servers":{"translator":{"command":"${features.translate.command}","args":["${features.translate.invalid}","${port}"]}}}"#).unwrap();
        let server = start(&config, &root).await;
        let task = save_task(&server, "translation", "Translation").await;
        let body = launch_body(&server, &task).await;
        let call = launch(&server, &herdr, body.clone()).await;
        assert_eq!(native_argument(&call, "--skill"), machine.join("library/skills"));
        let generated = native_argument(&call, "--plugin-dir").join("lsp.json");
        let delivered: Value = serde_json::from_slice(&fs::read(generated).unwrap()).unwrap();
        let expected = if command == "translate" { PathBuf::from(command) } else { machine.join("bin").join("translate") };
        assert_eq!(delivered["servers"]["translator"], json!({"command":expected,"args":["${features.translate.invalid}","${port}"]}));
        fs::write(lsp, r#"{"servers":{"translator":{"command":"${features.translate.invalid}"}}}"#).unwrap();
        let response = post(&server, "/api/chats", body).await;
        assert_eq!(response.status, 400, "{}", response.body);
        assert!(response.body.contains("features.translate.invalid") && response.body.contains("未设置"), "{}", response.body);
    }
}

#[tokio::test]
async fn dap_and_lsp_are_reloaded_per_launch_without_mutating_earlier_native_plugins() {
    let root = TempDir::new("native DAP publication");
    let herdr = HerdrFixture::new("native DAP Herdr");
    let config = config(&root, &herdr);
    let package = write_suite(&config.suites.directory, "debug", json!({"name":"Debug", "harness":"omp"}));
    fs::write(package.join("setup.toml"), r#"[features.codelldb.executable]
type = 'file'
entry = '${core.roots.adapters}/codelldb.exe'
"#).unwrap();
    let config = common::load_local_config(config, root.path(), r#"
        core.roots.adapters = 'owned programs'
        [environment.features.codelldb.executable]
        type = 'file'
        entry = '${core.roots.adapters}/selected/custom-debugger.exe'
    "#);
    let dap = json!({"adapters":{
        "selected":{"command":"${environment.features.codelldb}"},
        "rooted":{"command":"${core.roots.adapters}/codelldb.exe", "languages":["rust"],
            "connectMode":"tcp", "args":["--port", "${port}", "./literal"],
            "rootMarkers":["Cargo.toml"], "launchDefaults":{"program":"./target/debug/example.exe"}},
        "relative":{"command":"./relative.exe", "fileTypes":[".rs"]},
        "bare":{"command":"native-on-path"}
    }, "extra":{"enabled":true}}).to_string();
    fs::write(package.join("dap.json"), &dap).unwrap();
    let server = start(&config, &root).await;
    let task = save_task(&server, "debug", "Debug tools").await;
    let mut outputs = Vec::new();
    for index in 0..2 {
        let body = launch_body(&server, &task).await;
        if index == 1 {
            fs::write(package.join("dap.json"), dap.replace("codelldb.exe", "updated.exe")).unwrap();
            fs::write(package.join("lsp.json"), r#"{"servers":{"fixture-lsp":{"command":"fixture-lsp"}}}"#).unwrap();
        }
        let call = launch(&server, &herdr, body).await;
        let args = call["argv"].as_array().unwrap();
        assert_eq!(args.iter().filter(|arg| *arg == "--plugin-dir").count(), 1);
        assert!(!args.iter().any(|arg| arg == "--config"));
        let plugin = native_argument(&call, "--plugin-dir");
        assert_eq!(plugin.join("lsp.json").is_file(), index == 1);
        if index == 1 {
            let delivered: Value = serde_json::from_slice(&fs::read(plugin.join("lsp.json")).unwrap()).unwrap();
            assert_eq!(delivered, json!({"servers":{"fixture-lsp":{"command":"fixture-lsp"}}}));
        }
        outputs.push(plugin.join("dap.json"));
    }
    assert_ne!(outputs[0], outputs[1]);
    for (output, command) in outputs.iter().zip(["codelldb.exe", "updated.exe"]) {
        let delivered: Value = serde_json::from_slice(&fs::read(output).unwrap()).unwrap();
        assert_eq!(delivered, json!({"adapters":{
            "selected":{"command":root.path().join("owned programs").join("selected").join("custom-debugger.exe")},
            "rooted":{"command":root.path().join("owned programs").join(command), "languages":["rust"],
                "connectMode":"tcp", "args":["--port", "${port}", "./literal"],
                "rootMarkers":["Cargo.toml"], "launchDefaults":{"program":"./target/debug/example.exe"}},
            "relative":{"command":package.join("relative.exe"), "fileTypes":[".rs"]},
            "bare":{"command":"native-on-path"}
        }, "extra":{"enabled":true}}));
    }
    assert!(!root.path().join("dap.json").exists());
    let body = launch_body(&server, &task).await;
    fs::remove_file(package.join("lsp.json")).unwrap();
    fs::remove_file(package.join("dap.json")).unwrap();
    let call = launch(&server, &herdr, body).await;
    assert!(!call["argv"].as_array().unwrap().iter().any(|arg| arg == "--plugin-dir"));
    assert!(outputs.iter().all(|file| file.is_file()));
}

#[cfg(windows)]
fn file_hash(path: &Path) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    fs::read(path).unwrap().hash(&mut hash);
    hash.finish()
}

#[cfg(windows)]
struct OwnedVolumeDirectory(PathBuf);
#[cfg(windows)]
impl Drop for OwnedVolumeDirectory {
    fn drop(&mut self) { fs::remove_dir_all(&self.0).expect("remove only the second-volume directory created by this test"); }
}

// P34/P36 real evidence. Intentionally ignored in the ordinary suite, never
// treated as a pass: the explicit command must run it with both prerequisites.
// No privilege probes, junction, shell elevation, developer-mode edits or copy
// fallbacks. Sources live on a separately supplied existing volume; Suite
// consumption must preserve both the declared link and its target.
#[cfg(windows)]
#[tokio::test]
#[ignore = "requires HERDR_BOT_MANUAL_SYMLINKS=1 and HERDR_BOT_SYMLINK_SECOND_DRIVE (e.g. E:/)"]
async fn windows_true_file_directory_and_cross_volume_links_preserve_targets_on_failed_rebuild() {
    use std::os::windows::fs::{FileTypeExt, symlink_file};
    assert_eq!(std::env::var("HERDR_BOT_MANUAL_SYMLINKS").as_deref(), Ok("1"), "explicit real symlink opt-in is required");
    let second = PathBuf::from(std::env::var_os("HERDR_BOT_SYMLINK_SECOND_DRIVE")
        .expect("BLOCKED: supply an existing second disk root; do not install, mount or elevate"));
    let root = TempDir::new("true Suite symlinks");
    assert!(second.is_absolute() && second.is_dir(), "second volume must already exist");
    let local = fs::canonicalize(root.path()).unwrap();
    let other = fs::canonicalize(&second).unwrap();
    assert_ne!(local.components().next(), other.components().next(), "BLOCKED: cross-volume evidence requires a second disk");
    let volume = second.join(format!("herdr-owned-suite-{}", root.path().file_name().unwrap().to_string_lossy()));
    fs::create_dir(&volume).expect("exclusively create test-owned directory on second volume");
    let volume = OwnedVolumeDirectory(volume);
    let source = volume.0.join("source skill");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("SKILL.md"), "---\nname: selected\ndescription: Real link sentinel\n---\nSKILL-CROSS-VOLUME-618\n").unwrap();
    let real_file = root.path().join("real target.txt");
    fs::write(&real_file, "REAL-FILE-SENTINEL-902").unwrap();
    let alias = source.join("asset.txt");
    let directory_probe = root.path().join("cross-volume-directory-probe");
    let mut blockers = Vec::new();
    if let Err(error) = symlink_file(&real_file, &alias) {
        blockers.push(format!("true file symlink {} -> {}: {error}", alias.display(), real_file.display()));
    }
    if let Err(error) = std::os::windows::fs::symlink_dir(&source, &directory_probe) {
        blockers.push(format!("true directory symlink {} -> {}: {error}", directory_probe.display(), source.display()));
    }
    assert!(blockers.is_empty(), "BLOCKED: Windows true file/directory and cross-volume evidence; no junction/copy/elevation fallback: {}", blockers.join("; "));
    assert!(fs::symlink_metadata(&directory_probe).unwrap().file_type().is_symlink_dir());
    assert!(fs::symlink_metadata(&alias).unwrap().file_type().is_symlink_file());
    assert_eq!(fs::read_to_string(&alias).unwrap(), "REAL-FILE-SENTINEL-902");
    let file_before = file_hash(&real_file);
    let skill_before = file_hash(&source.join("SKILL.md"));
    let herdr = common::HerdrFixture::new("true link Herdr");
    let config = config(&root, &herdr);
    let package = write_suite(&config.suites.directory, "selected-omp", json!({
        "name":"Selected", "harness":"omp", "skills":[directory_probe]
    }));
    let native = r#"{"servers":{"example":{"command":"example-lsp"}}}"#;
    fs::write(package.join("lsp.json"), native).unwrap();
    let server = start(&config, &root).await;
    let id = save_task(&server, "selected-omp", "True links").await;
    let call = launch(&server, &herdr, launch_body(&server, &id).await).await;
    assert_eq!(native_argument(&call, "--skill"), directory_probe);
    let assembly = native_argument(&call, "--plugin-dir");
    assert!(!assembly.join("skills").exists());
    assert_eq!(fs::read_to_string(directory_probe.join("asset.txt")).unwrap(), "REAL-FILE-SENTINEL-902");
    let unowned = config.suites.generated_directory.join("selected-omp/keep.txt");
    fs::write(&unowned, "UNOWNED-KEEP-417").unwrap();
    let body = launch_body(&server, &id).await;
    fs::write(package.join("lsp.json"), "{broken").unwrap();
    let failed = post(&server, "/api/chats", body).await;
    assert_eq!(failed.status, 400, "{}", failed.body);
    assert_eq!(starts(&herdr, 1).await.len(), 1, "failed rebuild must not start another agent");
    let remaining: Vec<_> = fs::read_dir(unowned.parent().unwrap()).unwrap().map(|entry| entry.unwrap().path()).collect();
    assert_eq!(remaining.len(), 2, "only previous complete assembly and unowned file may remain: {remaining:?}");
    assert!(remaining.contains(&assembly.to_path_buf()) && remaining.contains(&unowned));
    assert!(fs::symlink_metadata(&directory_probe).unwrap().file_type().is_symlink_dir());
    assert!(fs::symlink_metadata(&alias).unwrap().file_type().is_symlink_file());
    assert_eq!(file_hash(&real_file), file_before);
    assert_eq!(file_hash(&source.join("SKILL.md")), skill_before);
    assert_eq!(fs::read_to_string(&unowned).unwrap(), "UNOWNED-KEEP-417");
}

fn write_launch_package(directory: &Path, id: &str, sentinel: &str, resources: bool) {
    let mut definition = json!({"name":"Portable", "harness":"omp"});
    if resources {
        definition["skills"] = json!([format!("{sentinel}/skill parents")]);
        definition["extensions"] = json!([format!("{sentinel}/extension/entry.ts")]);
    }
    let package = write_suite(directory, id, definition);
    if resources {
        let source = package.join(sentinel);
        fs::create_dir_all(source.join("skill parents/selected")).unwrap();
        fs::create_dir(source.join("extension")).unwrap();
        fs::write(source.join("skill parents/selected/SKILL.md"), format!("---\nname: selected\ndescription: Selected\n---\nSkill {sentinel}")).unwrap();
        fs::write(source.join("extension/entry.ts"), "export default function(pi) {}\n").unwrap();
        fs::write(source.join("extension/asset.txt"), format!("Asset {sentinel}")).unwrap();
    }
    fs::write(package.join("mcp.json"), json!({"mcpServers":{
        "tool":{"command":format!("MCP-{sentinel}"), "cwd":"./tools", "args":["./literal"], "env":{"PATH":"../literal"}}
    }, "extra":true}).to_string()).unwrap();
    fs::write(package.join("lsp.json"), json!({"servers":{
        "fixture":{"command":sentinel,"fileTypes":[".probe"]}
    }}).to_string()).unwrap();
}

fn observe(call: &Value, package: &Path, sentinel: &str, resources: bool) -> PathBuf {
    let directory = native_argument(call, "--plugin-dir");
    let args = call["argv"].as_array().unwrap();
    assert!(args.windows(2).any(|pair| pair[0] == "--extension" && pair[1] == json!(directory.join("mcp"))));
    let mcp: Value = serde_json::from_slice(&fs::read(directory.join("mcp/.mcp.json")).unwrap()).unwrap();
    assert_eq!(mcp, json!({"mcpServers":{
        "tool":{"command":format!("MCP-{sentinel}"), "cwd":package.join("tools"), "args":["./literal"], "env":{"PATH":"../literal"}}
    }, "extra":true}));
    assert!(args.iter().any(|arg| arg == "--no-skills"));
    assert_eq!(args.iter().filter(|arg| *arg == "--skill").count(), usize::from(resources));
    if resources {
        let source = package.join(sentinel);
        let skills = native_argument(call, "--skill");
        assert_eq!(skills, source.join("skill parents"));
        assert!(fs::read_to_string(skills.join("selected/SKILL.md")).unwrap().ends_with(&format!("Skill {sentinel}")));
        let entry = source.join("extension/entry.ts");
        assert!(args.windows(2).any(|pair| pair[0] == "--extension" && Path::new(pair[1].as_str().unwrap()) == entry));
        assert_eq!(fs::read_to_string(entry.parent().unwrap().join("asset.txt")).unwrap(), format!("Asset {sentinel}"));
        assert_eq!(fs::read_to_string(entry).unwrap(), "export default function(pi) {}\n");
    }
    assert!(!directory.join("extensions").exists());
    assert!(!directory.join("skills").exists());
    let lsp: Value = serde_json::from_slice(&fs::read(directory.join("lsp.json")).unwrap()).unwrap();
    assert_eq!(lsp, json!({"servers":{"fixture":{"command":sentinel,"fileTypes":[".probe"]}}}));
    directory
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn same_and_different_suites_publish_complete_independent_environments_without_holding_herdr() {
    publication_scenarios(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn same_and_different_suites_publish_complete_source_resource_sets() {
    publication_scenarios(true).await;
}

fn panic_message(error: &Box<dyn std::any::Any + Send>) -> &str {
    error.downcast_ref::<String>().map(String::as_str)
        .or_else(|| error.downcast_ref::<&str>().copied()).unwrap_or("non-string panic")
}

async fn publication_scenarios(resources: bool) {
    for same_suite in [true, false] {
        let root = TempDir::new("concurrent Suite publication");
        let herdr = HerdrFixture::new("publication Herdr gate");
        let config = config(&root, &herdr);
        let directory = &config.suites.directory;
        let second_suite = if same_suite { "first-omp" } else { "second-omp" };
        let first = directory.join("first-omp");
        let second = directory.join(second_suite);
        write_launch_package(directory, "first-omp", "PUBLICATION-A-193", resources);
        if !same_suite { write_launch_package(directory, second_suite, "PUBLICATION-B-827", resources); }
        let release = root.path().join("release-herdr");
        herdr.set_behavior(json!({"agent_start_gate":{"wait_for_file":release,"timeout_ms":15000}}));
        let server = start(&config, &root).await;
        let task_a = save_task(&server, "first-omp", "First observer").await;
        let task_b = save_task(&server, second_suite, "Second observer").await;
        let mut accepted = Vec::new();
        let observation = std::panic::AssertUnwindSafe(async {
            accepted.push(accept(&server, launch_body(&server, &task_a).await).await);
            let first_call = starts(&herdr, 1).await.remove(0);
            let first_directory = observe(&first_call, &first, "PUBLICATION-A-193", resources);
            if same_suite { write_launch_package(directory, second_suite, "PUBLICATION-B-827", resources); }
            accepted.push(accept(&server, launch_body(&server, &task_b).await).await);
            let calls = starts(&herdr, 2).await;
            let second_directory = observe(&calls[1], &second, "PUBLICATION-B-827", resources);
            assert_ne!(first_directory, second_directory);
            assert_eq!(observe(&calls[0], &first, "PUBLICATION-A-193", resources), first_directory);
            calls
        }).catch_unwind().await;
        let mut cleanup_errors = Vec::new();
        if let Err(error) = fs::write(&release, "release owned Herdr calls") {
            cleanup_errors.push(format!("release gate: {error}"));
        }
        // Always release and await even when a publication assertion failed.
        // Public completion follows reaping all owned adapter CLI commands.
        for id in accepted {
            if let Err(error) = std::panic::AssertUnwindSafe(wait_finished(&server, &id)).catch_unwind().await {
                cleanup_errors.push(format!("owned creation {id}: {}", panic_message(&error)));
            }
        }
        assert!(cleanup_errors.is_empty(), "original observation={:?}; separate cleanup failures={cleanup_errors:?}", observation.as_ref().err().map(panic_message));
        let calls = match observation { Ok(calls) => calls, Err(error) => std::panic::resume_unwind(error) };
        observe(&calls[0], &first, "PUBLICATION-A-193", resources);
        observe(&calls[1], &second, "PUBLICATION-B-827", resources);
    }
}

#[tokio::test]
async fn mcp_plugin_root_tokens_keep_per_launch_state_private() {
    let root = TempDir::new("private native MCP state");
    let herdr = HerdrFixture::new("private MCP Herdr");
    let config = config(&root, &herdr);
    let package = write_suite(&config.suites.directory, "tools", json!({"name":"Tools", "harness":"omp"}));
    let server = start(&config, &root).await;
    let task = save_task(&server, "tools", "Private extension").await;
    for token in ["${OMP_PLUGIN_ROOT}", "${CLAUDE_PLUGIN_ROOT}"] {
        let native = json!({"mcpServers":{"tool":{"command":"native-command", "args":[format!("{token}/state.json")]}}});
        fs::write(package.join("mcp.json"), native.to_string()).unwrap();
        let mut outputs = Vec::new();
        for _ in 0..2 {
            let call = launch(&server, &herdr, launch_body(&server, &task).await).await;
            let args = call["argv"].as_array().unwrap();
            let extension = args.windows(2).filter(|pair| pair[0] == "--extension")
                .map(|pair| Path::new(pair[1].as_str().unwrap())).find(|path| path.ends_with("mcp")).unwrap();
            let delivered: Value = serde_json::from_slice(&fs::read(extension.join(".mcp.json")).unwrap()).unwrap();
            assert_eq!(delivered, native);
            outputs.push(extension.to_owned());
        }
        assert_ne!(outputs[0], outputs[1], "{token}");
        assert!(outputs[0].join(".mcp.json").is_file());
    }
}

#[test]
fn concurrent_cold_launches_publish_one_complete_cache_and_warm_launches_do_not_rewrite_it() {
    use herdr_bot::{suites::Suites, tasks::{Task, Tasks}};
    use std::{sync::{Arc, Barrier}, thread, time::SystemTime};

    let root = TempDir::new("concurrent immutable cache");
    let directory = root.path().join("packages");
    let output = root.path().join("generated");
    let package = write_suite(&directory, "tools", json!({"name":"Tools", "harness":"omp"}));
    let mcp = json!({"mcpServers":{"tool":{"command":"native-command"}}});
    let lsp = json!({"servers":{"fixture":{"command":"server-command"}}});
    fs::write(package.join("mcp.json"), mcp.to_string()).unwrap();
    fs::write(package.join("lsp.json"), lsp.to_string()).unwrap();
    let task: Task = serde_json::from_value(json!({"id":"task-1","name":"Cache","chatName":"{task.name}",
        "agent":"omp","taskType":"normal","model":"default","thinking":"default","skill":null,"prompt":"","suite":"tools"})).unwrap();
    let prepare = || {
        let tasks = Tasks::new(root.path().join("tasks.json"), common::test_metadata_file(), Default::default(),
            Arc::new(Suites::new(directory.clone(), output.clone())));
        let args = tasks.prepare_environment(&task, root.path()).unwrap();
        let plugin = args.windows(2).find(|pair| pair[0] == "--plugin-dir").unwrap();
        let path = PathBuf::from(&plugin[1]);
        assert!(args.windows(2).any(|pair| pair[0] == "--extension" && Path::new(&pair[1]) == path.join("mcp")));
        assert_eq!(serde_json::from_slice::<Value>(&fs::read(path.join("lsp.json")).unwrap()).unwrap(), lsp);
        assert_eq!(serde_json::from_slice::<Value>(&fs::read(path.join("mcp/.mcp.json")).unwrap()).unwrap(), mcp);
        path
    };
    let barrier = Barrier::new(4);
    let path = thread::scope(|scope| {
        let handles = (0..4).map(|_| scope.spawn(|| {
            barrier.wait();
            prepare()
        })).collect::<Vec<_>>();
        let mut results = handles.into_iter().map(|handle| handle.join().unwrap());
        let first = results.next().unwrap();
        for result in results { assert_eq!(result, first); }
        first
    });
    assert_eq!(path.parent().unwrap(), output.join("tools"));
    let digest = path.file_name().unwrap().to_str().unwrap();
    assert!(digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()), "{digest}");
    let files = [path.join("lsp.json"), path.join("mcp/.mcp.json")];
    for file in &files {
        fs::OpenOptions::new().write(true).open(file).unwrap().set_modified(SystemTime::UNIX_EPOCH).unwrap();
    }
    write_suite(&directory, "tools", json!({"name":"Renamed", "harness":"omp", "skills":["not installed"]}));
    assert_eq!(prepare(), path);
    for file in &files {
        assert_eq!(fs::metadata(file).unwrap().modified().unwrap(), SystemTime::UNIX_EPOCH);
    }
    let tasks = Tasks::new(root.path().join("tasks.json"), common::test_metadata_file(), Default::default(),
        Arc::new(Suites::new(directory, output)));
    let injected = path.join("extra.ts");
    fs::write(&injected, "unmanaged").unwrap();
    assert!(tasks.prepare_environment(&task, root.path()).is_err());
    assert_eq!(fs::read_to_string(&injected).unwrap(), "unmanaged");
    fs::remove_file(&injected).unwrap();
    let altered = fs::read_to_string(&files[0]).unwrap().replace("server-command", "edited-command");
    fs::write(&files[0], &altered).unwrap();
    assert!(tasks.prepare_environment(&task, root.path()).is_err());
    assert_eq!(fs::read_to_string(&files[0]).unwrap(), altered);
}
