//! Only native configuration needs a generated directory. Source entries go straight to OMP.
#[path = "../common/mod.rs"]
mod common;
mod launch;
use common::{HerdrFixture, TempDir, write_suite};
use launch::{config, launch, launch_body, post, save_task, start};
use serde_json::{Value, json};
use std::{fs, path::Path};

#[tokio::test]
async fn missing_and_locked_extensions_pass_through_even_with_a_blocked_cache() {
    let root = TempDir::new("source extension paths");
    let herdr = HerdrFixture::new("source extension Herdr");
    let config = config(&root, &herdr);
    let package = write_suite(&config.suites.directory, "tools", json!({
        "name":"Tools", "harness":"omp", "extensions":["entry.ts", "absent package/index.ts"]
    }));
    let entry = package.join("entry.ts");
    fs::write(&entry, "export default function() {}\n").unwrap();
    fs::create_dir_all(&config.data_directory).unwrap();
    fs::write(&config.suites.generated_directory, "not a directory").unwrap();
    let server = start(&config, &root).await;
    let task = save_task(&server, "tools", "Direct extension").await;
    let body = launch_body(&server, &task).await;
    #[cfg(windows)]
    let _locked = {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new().read(true).share_mode(0).open(&entry).unwrap()
    };
    let call = launch(&server, &herdr, body).await;
    let args = call["argv"].as_array().unwrap();
    let extensions = args.windows(2).filter(|pair| pair[0] == "--extension")
        .map(|pair| Path::new(pair[1].as_str().unwrap())).filter(|path| path.starts_with(&package)).collect::<Vec<_>>();
    assert_eq!(extensions, [entry, package.join("absent package/index.ts")]);
    assert_eq!(fs::read_to_string(&config.suites.generated_directory).unwrap(), "not a directory");
}

#[tokio::test]
async fn blocked_native_mcp_publication_rejects_launch_without_touching_the_obstruction() {
    let root = TempDir::new("blocked native extension output");
    let herdr = HerdrFixture::new("extension output failure Herdr");
    let config = config(&root, &herdr);
    let package = write_suite(&config.suites.directory, "tools", json!({"name":"Tools", "harness":"omp"}));
    let mcp = r#"{"mcpServers":{"tool":{"command":"controlled-tool"}}}"#;
    fs::write(package.join("mcp.json"), mcp).unwrap();
    let server = start(&config, &root).await;
    let task = save_task(&server, "tools", "Blocked native extension").await;
    let body = launch_body(&server, &task).await;
    let blocked = config.suites.generated_directory.join("tools");
    fs::create_dir_all(blocked.parent().unwrap()).unwrap();
    fs::write(&blocked, "OWNED-OUTPUT-BLOCKER-492").unwrap();
    let rejected = post(&server, "/api/agents", body).await;
    assert_eq!(rejected.status, 400, "{}", rejected.body);
    let error: Value = serde_json::from_str(&rejected.body).unwrap();
    assert_eq!(error["code"], "task-suite-invalid");
    assert!(herdr.calls().is_empty());
    assert_eq!(fs::read_to_string(&blocked).unwrap(), "OWNED-OUTPUT-BLOCKER-492");
    assert_eq!(fs::read_to_string(package.join("mcp.json")).unwrap(), mcp);
}
