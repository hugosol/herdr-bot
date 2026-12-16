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
    let path = dir.path().join("herdr-bot.toml");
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
            Path::new(env!("CARGO_MANIFEST_DIR")).join("static").display(),
            common::test_metadata_file().display(),
        ),
    )
    .expect("写临时配置");
    path
}

/// 启动失败时进程不进入监听；stderr 必须说明问题出在 Herdr Workspace 配置上。
fn assert_startup_rejected(label: &str, section: &str) {
    let dir = TempDir::new(&format!("herdr config {label}"));
    let config_path = write_config(&dir, section);
    let output = Command::new(env!("CARGO_BIN_EXE_herdr-bot"))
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
    let error = herdr_bot::Config::load_for_startup(&main).unwrap_err();
    assert!(format!("{error:#}").contains("machine.toml.pre-agent-host"));
    assert_eq!(std::fs::read_to_string(&main).unwrap(), original);
    assert_eq!(std::fs::read_to_string(&local).unwrap(), machine);
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), "unrelated");
    std::fs::remove_file(&backup).unwrap();
    start(&main, "app");
    let host = herdr_bot::Config::load(&main).unwrap().agent_host;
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
        let original = format!("core.node = 'node'\n{}", std::fs::read_to_string(&path).unwrap());
        std::fs::write(&path, &original).unwrap();
        start(&path, active);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    }
}

fn start(config_path: &Path, active: &str) {
    let target = format!("AgentHost：{active}");
    let observed = config_path.with_extension("imports");
    std::fs::write(&observed, "").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_herdr-bot"))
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

    let stdout = child.stdout.take().expect("stdout");
    let (tx, rx) = mpsc::channel::<String>();
    thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if tx.send(line).is_err() {
                break;
            }
        }
    });

    let deadline = Instant::now() + STARTUP_DEADLINE;
    let mut log = Vec::new();
    let mut started = false;
    while Instant::now() < deadline {
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(line) => {
                log.push(line.clone());
                if line.contains("监听：http://127.0.0.1:") {
                    started = true;
                    break;
                }
            }
            Err(_) => break,
        }
    }

    let guard = KillOnDrop(&mut child);
    let joined = log.join("\n");
    if !started {
        let _ = guard.0.kill();
        let _ = guard.0.wait();
        let mut stderr = String::new();
        if let Some(mut stream) = guard.0.stderr.take() {
            std::io::Read::read_to_string(&mut stream, &mut stderr).ok();
        }
        panic!("合法显式配置必须真正开始监听：\n{joined}\n{stderr}");
    }
    let imports = std::fs::read_to_string(observed).unwrap();
    let loaded: Vec<_> = imports.lines().filter_map(|line| line.rsplit_once("/agent-host/"))
        .map(|(_, entry)| entry).filter(|entry| entry.ends_with("/index.mts")).collect();
    let directory = if active == "direct" { active.to_owned() } else { format!("herdr-{active}") };
    assert_eq!(loaded, [format!("{directory}/index.mts")], "{joined}");
    assert!(joined.contains(&target), "启动日志必须报告本次选择：\n{joined}");
}

// P49 / S6: an explicit selection must fail before listening, even if a
// perfectly loadable alternative (including one named direct) is registered.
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
