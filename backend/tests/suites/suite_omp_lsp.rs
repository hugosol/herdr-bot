//! Public Chat launch publishes an incremental LSP plugin, never a project override.
#[path = "../common/mod.rs"]
mod common;
mod launch;
use common::{HerdrFixture, TempDir, get_over_tcp, request_json_over_tcp, write_suite};
use launch::{config, launch, launch_body, save_task, start};
use serde_json::{Value, json};
use std::{fs, path::Path};

#[tokio::test]
async fn omp_chat_delivers_lsp_declarations_as_incremental_native_plugin() {
    let root = TempDir::new("native LSP plugin");
    let herdr = HerdrFixture::new("native LSP Herdr");
    let mut config = config(&root, &herdr);
    config.suites.generated_directory = root.path().join("generated resources with spaces");
    let package = write_suite(&config.suites.directory, "native-lsp", json!({"name":"Native LSP","harness":"omp"}));
    fs::write(package.join("lsp.json"), r#"{"servers":{"rust-analyzer":{"command":"rust-analyzer"}}}"#).unwrap();
    let server = start(&config, &root).await;
    let task = save_task(&server, "native-lsp", "Native LSP").await;
    let body = launch_body(&server, &task).await;
    let path = "/api/suites/native-lsp";
    let raw: Value = serde_json::from_str(&get_over_tcp(server.addr(), path).await.body).unwrap();
    let changed = json!({"servers":{"rust-analyzer":{
        "command":"./rust-service.exe", "args":["./literal"], "fileTypes":[".rs"],
        "rootMarkers":["Cargo.toml","rust-analyzer.toml"], "futureNativeOption":{"preserve":true}
    }}, "extra":{"enabled":true}}).to_string();
    let update = json!({"id":"native-lsp", "files":{"lsp.json":{"hash":raw["files"]["lsp.json"]["hash"],"text":changed}}});
    let response = request_json_over_tcp(server.addr(), "PUT", path, Some(&update.to_string())).await;
    assert_eq!(response.status, 200, "{}", response.body);
    let call = launch(&server, &herdr, body).await;
    let args = call["argv"].as_array().unwrap();
    let plugin = args.windows(2).find(|pair| pair[0] == "--plugin-dir").unwrap();
    let directory = Path::new(plugin[1].as_str().unwrap());
    assert!(directory.starts_with(config.suites.generated_directory.join("native-lsp")));
    let delivered: Value = serde_json::from_slice(&fs::read(directory.join("lsp.json")).unwrap()).unwrap();
    assert_eq!(delivered, json!({"servers":{"rust-analyzer":{
        "command":package.join("rust-service.exe"), "args":["./literal"], "fileTypes":[".rs"],
        "rootMarkers":["Cargo.toml","rust-analyzer.toml"], "futureNativeOption":{"preserve":true}
    }}, "extra":{"enabled":true}}));
    assert!(!directory.join("dap.json").exists());
    assert!(!root.path().join("lsp.json").exists());
    assert_eq!(fs::read_to_string(package.join("lsp.json")).unwrap(), changed);
}
