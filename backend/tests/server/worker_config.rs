//! S6 real service startup; S5 independently authored local host modules.
use super::*;
use std::fs;

fn config(dir: &TempDir, settings: &str) -> PathBuf {
    let path = write_config(dir, "");
    let base = fs::read_to_string(&path).unwrap();
    fs::write(&path, format!("{settings}\n{base}")).unwrap();
    path
}

fn command(dir: &TempDir, path: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_pi-argonauts"));
    command.current_dir(dir.path()).arg("--config").arg(path)
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    command
}

fn write_fallback(dir: &TempDir) {
    fs::write(dir.path().join("direct.mjs"), r#"
        import {writeFileSync} from 'node:fs';
        writeFileSync(new URL('./fallback', import.meta.url), 'loaded');
        export default {launch() { return {effect:'started'}; }};
    "#).unwrap();
}

fn reject_module(dir: &TempDir, settings: &str, reason: &str) {
    write_fallback(dir);
    let mut child = command(dir, &config(dir, settings)).env_remove("NODE_OPTIONS").spawn().unwrap();
    let deadline = Instant::now() + STARTUP_DEADLINE;
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            child.wait().unwrap();
            panic!("{reason}: invalid deployment stayed running");
        }
        thread::sleep(Duration::from_millis(20));
    }
    let output = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success() && !stdout.contains("监听："));
    assert!(!stdout.contains("PRIVATE-CANARY") && !stderr.contains("PRIVATE-CANARY"));
    assert!(stderr.contains(reason), "expected {reason}: {stderr}");
    assert!(!dir.path().join("fallback").exists());
}

async fn node_configuration_only(dir: &TempDir, settings: &str, options: &str, reason: &str) -> String {
    use std::io::Read;

    write_fallback(dir);
    let mut child = command(dir, &config(dir, settings)).env("NODE_OPTIONS", options).spawn().unwrap();
    let guard = KillOnDrop(&mut child);
    let stdout = wait_for_listener(guard.0);
    let (prefix, address) = stdout.rsplit_once("监听：http://").unwrap();
    assert!(prefix.contains("仅配置模式") && !prefix.contains("主界面已启动"), "{stdout}");
    let addr: std::net::SocketAddr = address.trim_end_matches('/').parse().unwrap();
    assert!(addr.ip().is_loopback());
    let page = common::get_over_tcp(addr, "/").await;
    assert_eq!(page.status, 200);
    assert_eq!(page.body, "owned page");
    let mode = common::get_over_tcp(addr, "/api/config/mode").await;
    assert_eq!(mode.status, 200);
    assert_eq!(serde_json::from_str::<serde_json::Value>(&mode.body).unwrap()["mode"], "config-only");
    assert_eq!(common::get_over_tcp(addr, "/api/tasks").await.status, 404);
    let source = common::get_over_tcp(addr, "/api/config/source").await;
    assert_eq!(source.status, 200);
    let data: serde_json::Value = serde_json::from_str(&source.body).unwrap();
    let problem = data["diagnostics"].as_array().unwrap().iter()
        .find(|item| item["kind"] == "required" && item["key"] == "environment.core.node")
        .unwrap_or_else(|| panic!("missing Node diagnostic: {data}"));
    assert!(problem["message"].as_str().unwrap().contains(reason), "{problem}");
    assert!(!dir.path().join("fallback").exists());
    assert!(!dir.path().join(".data").exists());
    let mut errors = guard.0.stderr.take().unwrap();
    drop(guard);
    let mut stderr = String::new();
    errors.read_to_string(&mut stderr).unwrap();
    assert!(!stdout.contains("PRIVATE-CANARY") && !stderr.contains("PRIVATE-CANARY"));
    assert!(stderr.contains("environment.core.node"), "{stderr}");
    stderr
}

const SELECTED: &str = "core.agent_host.active = 'chosen'\ncore.agent_host.implementations.direct.entry = 'direct.mjs'";

async fn configuration_only(settings: &str, expected: &str) {
    use axum::{body::{Body, to_bytes}, http::Request};
    use tower::ServiceExt;

    let dir = TempDir::new("invalid host");
    let path = config(&dir, settings);
    let pi_argonauts::config::Startup::ConfigOnly(page) = pi_argonauts::Config::load_for_startup(&path).unwrap() else {
        panic!("an invalid selection must not start a different host");
    };
    let response = page.into_router().oneshot(Request::get("/api/config/source").body(Body::empty()).unwrap()).await.unwrap();
    let data: serde_json::Value = serde_json::from_slice(&to_bytes(response.into_body(), 65536).await.unwrap()).unwrap();
    assert!(!data.to_string().contains("PRIVATE-CANARY"));
    assert!(data["diagnostics"].as_array().unwrap().iter().any(|item| item["kind"] == "required" && item["key"] == expected));
}

#[tokio::test]
async fn p49_missing_active_implementation_never_uses_direct() {
    configuration_only(SELECTED, "core.agent_host.active").await;
}

const HOST: &str = "core.agent_host.implementations.chosen.entry = 'host.mts'\ncore.agent_host.implementations.chosen.config.mode = 'PRIVATE-CANARY'";

#[tokio::test]
async fn missing_node_override_uses_only_the_configuration_page() {
    let dir = TempDir::new("missing Node");
    fs::write(dir.path().join("host.mts"), "import './direct.mjs'; export default {launch(){}};").unwrap();
    let settings = format!("local_file = 'config.toml'\n{SELECTED}\n{HOST}");
    let node = dir.path().join("missing/custom-runtime.exe");
    fs::write(dir.path().join("config.toml"), format!("[environment.core.node.executable]\ntype = 'file'\nentry = '{}'\n", node.display())).unwrap();
    node_configuration_only(&dir, &settings, "", "environment.core.node").await;
}

// P49: even a launchable JS module must not conceal a Node installation
// without native TypeScript loading.
#[tokio::test]
async fn p49_incompatible_node_never_evaluates_the_host() {
    let dir = TempDir::new("incompatible Node");
    fs::write(dir.path().join("host.mjs"), "import './direct.mjs'; export default {launch(){}};").unwrap();
    let settings = format!("{SELECTED}\n{HOST}").replace("host.mts", "host.mjs");
    let stderr = node_configuration_only(&dir, &settings, "--no-experimental-strip-types", "TypeScript").await;
    assert!(stderr.contains("environment.core.node: TypeScript"), "{stderr}");
}

#[tokio::test]
async fn p54_old_node_warns_before_reporting_unavailable_typescript() {
    let dir = TempDir::new("old Node");
    fs::write(dir.path().join("host.mts"), "import './direct.mjs'; export default {launch(){}};").unwrap();
    let settings = format!("{SELECTED}\n{HOST}\ncore.agent.pi-durable.auth_file = 'auth.json'\n\
        toolchain.node.minimum_version = '30.0.1'");
    let stderr = node_configuration_only(&dir, &settings,
        "--no-experimental-strip-types --import=data:text/javascript,Object.defineProperty(process.versions,%22node%22,%7Bvalue:%2230.0.0%22%7D)",
        "TypeScript",
    ).await;
    let warning = stderr.find("30.0.0 低于 30.0.1").expect("warn about the configured minimum");
    assert!(warning < stderr.find("environment.core.node: TypeScript").unwrap(), "{stderr}");
}

#[tokio::test]
async fn p49_malformed_private_config_is_not_echoed_or_treated_as_absent() {
    let settings = format!("{SELECTED}\ncore.herdr.workspace_name = 'legacy'\n{}",
        HOST.replace("config.mode", "config"));
    configuration_only(&settings, "core.agent_host.implementations.chosen.config").await;
}

// P49: reject at the failing phase, not at the first launch. Neither user
// module logs nor thrown messages are safe diagnostics for the parent.
#[test]
fn p49_bad_selected_module_stops_startup_with_redacted_phase() {
    for (source, reason) in [
        ("import './missing-PRIVATE-CANARY.mjs';", "chosen: entry"),
        ("export default 42;", "chosen: default export"),
        ("export default { launch: 'not callable' };", "chosen: launch"),
        ("export default {launch() {}, async validateConfig(c) {console.log(c.mode); console.error(c.mode); throw Error(c.mode);}}", "chosen: config"),
    ] {
        let dir = TempDir::new("bad host");
        fs::write(dir.path().join("host.mts"), source).unwrap();
        reject_module(&dir, &format!("{SELECTED}\n{HOST}"), reason);
    }
}
