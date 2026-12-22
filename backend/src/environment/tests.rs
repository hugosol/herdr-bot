use super::*;
use std::net::SocketAddr;
use axum::extract::ConnectInfo;
use crate::config::setup::Manifest;
use axum::{
    body::{Body, to_bytes},
    http::Request as HttpRequest,
};
use serde_json::{Value, json};
use tower::ServiceExt;

fn manifest(suite: Option<&str>, text: &str) -> Manifest {
    Manifest::parse(
        std::env::current_dir().unwrap().join(suite.unwrap_or("product")).join("setup.toml"),
        suite.map(str::to_string),
        toml::from_str(text).unwrap(),
    )
}

fn load(files: &[Manifest], overrides: &str) -> Roots {
    let mut roots = Roots::default();
    roots.1 = Catalog::build(
        files,
        &roots,
        Some(&toml::from_str(overrides).unwrap()),
        &std::env::current_dir().unwrap(),
    )
    .into();
    roots
}

#[test]
fn shared_keys_merge_but_conflicts_cycles_and_unauthorized_declarations_are_isolated() {
    let roots = load(
        &[
            manifest(
                None,
                r#"core.a.dependencies=['core.b']
core.a.executable={type='command',command='a'}
core.b.dependencies=['core.a']
core.b.executable={type='command',command='b'}
core.c.dependencies=['core.absent']
core.c.executable={type='command',command='c'}
core.node.executable={type='command',command='node'}"#,
            ),
            manifest(Some("a"), "features.tool.executable={type='command',command='tool',check_params=['--version']}\nfeatures.shared.executable={type='command',command='shared'}"),
            manifest(Some("b"), "features.tool.executable={type='command',command='tool',check_params=['status']}\nfeatures.shared.executable={type='command',command='shared'}\n[core.node]"),
            manifest(Some("c"), "features.broken.executable={type='command',command='broken',check_params=[],expect_pattern='['}"),
        ],
        "",
    );
    let report = Report::initial(&roots, None);
    assert!(report.errors.iter().any(|e| e.contains("core.node")));
    let dep = |key| report.dependencies.iter().find(|item| item.key == key).unwrap();
    for key in ["core.a", "core.b", "core.c", "features.tool", "features.broken"] {
        assert_eq!(dep(key).state, State::Invalid, "{key}");
    }
    assert_eq!(dep("core.node").state, State::Unchecked);
    assert_eq!(roots.environment_command("c", "features.broken").unwrap(), Path::new("broken"));
    assert_eq!(dep("features.shared").sources, ["a", "b"]);
    assert_eq!(roots.environment_command("a", "features.shared").unwrap(), Path::new("shared"));
    assert!(roots.environment_command("c", "features.shared").is_err());
}

#[test]
fn invalid_startup_markers_cannot_add_requirements_or_replace_core_declarations() {
    let roots = load(
        &[
            manifest(
                None,
                "core.node.executable={type='command',command='node'}\n[core.bad]\nrequired='true'\n[features.root]\nrequired=true",
            ),
            manifest(Some("owner"), "[core.node]\nrequired = true\n[features.tool]\nrequired = true"),
        ],
        "",
    );
    let report = Report::initial(&roots, None);
    assert!(report.errors.iter().any(|e| e.contains("core.node")));
    let node = report.dependencies.iter().find(|item| item.key == "core.node").unwrap();
    assert_eq!(node.state, State::Unchecked);
    for key in ["core.bad", "features.root", "features.tool"] {
        assert!(report.errors.iter().any(|e| e.contains(key) && e.contains("required")));
    }
    assert!(report.dependencies.iter().all(|d| !d.required));
}

#[tokio::test]
async fn required_is_display_only_and_dependencies_do_not_inherit_it() {
    let files = [
        manifest(
            None,
            "[core.git]\nrequired=true\nexecutable={type='file',entry='absent/git.exe',check_params=['--version']}\n[core.pi]\ndependencies=['core.git']\nexecutable={type='command',command='pi'}",
        ),
        manifest(Some("owner"), "dependencies=['core.git']"),
    ];
    let directory = std::env::temp_dir().join(format!("env-{}", crate::agents::new_launch_id()));
    let suite = directory.join("owner");
    std::fs::create_dir_all(&suite).unwrap();
    std::fs::write(suite.join("suite.json"), r#"{"name":"Owner","harness":"pi","codemode":"on"}"#).unwrap();
    let router = routes(load(&files, ""), Some(directory.clone()));
    std::fs::remove_dir_all(directory).unwrap();
    let report = request(&router, None, "127.0.0.1:3000").await.1;
    let git = &report["dependencies"][0];
    assert_eq!(git["required"], true);
    assert_eq!(git["state"], "unchecked");
    assert_eq!(git["thirdParty"], false);
    assert_eq!(git["sources"], json!(["builtin"]));
    let pi = &report["dependencies"][1];
    assert_eq!(pi["required"], false);
    assert_eq!(pi["dependencies"], json!(["core.git"]));
    assert_eq!(report["suites"][0]["dependencies"], json!(["core.git", "core.pi"]));
    assert_eq!(report["suites"][0]["state"], "unchecked");
    assert!(report["confirmation"].is_null());
}

#[tokio::test]
async fn suite_ids_matching_builtin_labels_still_require_confirmation_and_own_only_their_declarations() {
    for id in ["builtin", "产品"] {
        let files = [
            manifest(None, "features.private.executable={type='command',command='private'}\nfeatures.shared.executable={type='command',command='shared',check_params=['--version']}"),
            manifest(Some(id), "features.shared.executable={type='command',command='shared',check_params=['--version']}\nfeatures.adapter.executable={type='file',entry='bin/adapter'}"),
        ];
        let roots = load(&files, "");
        assert!(roots.environment_command(id, "features.private").is_err());
        assert_eq!(
            roots.environment_command(id, "features.adapter").unwrap(),
            files[1].path.parent().unwrap().join("bin/adapter")
        );
        let router = routes(roots, None);
        let local = "127.0.0.1:3000";
        let report = request(&router, None, local).await.1;
        let items = report["dependencies"].as_array().unwrap();
        let shared = items.iter().find(|d| d["key"] == "features.shared").unwrap();
        assert_eq!(shared["sources"], json!(["builtin", id]));
        assert_eq!(shared["thirdParty"], true);
        assert!(report["confirmation"].is_string());
        assert_eq!(request(&router, Some(json!({})), local).await.0, StatusCode::CONFLICT);
    }
}

#[tokio::test]
async fn explicit_missing_path_does_not_fall_back_and_parent_still_runs() {
    let files = [manifest(
        None,
        "[core.node]\nexecutable={type='command',command='node',check_params=['--version']}\ndependencies=['core.other.node']\n[core.other.node]\nrequired=true\nexecutable={type='command',command='node'}",
    )];
    let roots = load(&files, "core.other.node.executable={type='file',entry='absent-test-dir/node.exe'}");
    let report = Arc::new(Report::initial(&roots, None));
    let checks = Checks {
        roots,
        directory: None,
        latest: Mutex::new(Snapshot { running: false, report: report.clone() }),
    };
    let done = checks.run().await;
    assert_eq!(done.dependencies[1].state, State::Failed);
    assert!(done.dependencies[1].required);
    assert_eq!(done.dependencies[0].state, State::Blocked);
    assert!(!done.dependencies[0].required);
    assert!(done.dependencies[0].stdout.starts_with('v'));
    let custom = load(&files, "core.node.executable={type='file',entry='other/node24.exe'}");
    assert!(custom.environment_entry("core.node").unwrap().unwrap().ends_with("other/node24.exe"));
    assert_eq!(Report::initial(&custom, None).dependencies[0].check_params.as_deref().unwrap(), ["--version"]);
}

#[test]
fn malformed_entries_never_infer_a_command_or_use_a_default() {
    let default = [manifest(None, "core.node.executable={type='command',command='node'}")];
    for fields in [
        "type='file'", "type='command'", "entry='bin/tool'", "type='file',command='tool'",
        "type='command',command='tool',entry='tool.exe'", "type='command',command='./bin/tool'",
        "type='alias',command='tool'", "type='command',command=''", "type='file',entry=''",
    ] {
        let text = format!("core.node.executable={{{fields}}}");
        let declared = load(&[manifest(None, &text)], "");
        for roots in [declared, load(&default, &text)] {
            assert!(roots.environment_entry("core.node").is_err(), "{fields}");
            assert_eq!(Report::initial(&roots, None).dependencies[0].state, State::Invalid, "{fields}");
        }
    }
    for raw in [
        "core.node.path='legacy.exe'",
        "core.node.executable={type='command',command='node',check_params=[]}",
        "core.node.executable={type='file',entry='runtime.exe',required=true}",
    ] {
        assert!(load(&default, raw).environment_entry("core.node").is_err(), "{raw}");
    }
}

async fn request(router: &Router, body: Option<Value>, peer: &str) -> (StatusCode, Value) {
    let mut request = HttpRequest::builder().extension(ConnectInfo(peer.parse::<SocketAddr>().unwrap()));
    let req = if let Some(body) = body {
        request = request
            .method("POST")
            .uri("/api/config/environment/check")
            .header("content-type", "application/json");
        request.body(Body::from(body.to_string())).unwrap()
    } else {
        request.uri("/api/config/environment").body(Body::empty()).unwrap()
    };
    let response = router.clone().oneshot(req).await.unwrap();
    (
        response.status(),
        serde_json::from_slice(&to_bytes(response.into_body(), 1_000_000).await.unwrap()).unwrap(),
    )
}

#[tokio::test]
async fn repeated_reads_do_not_probe_and_one_confirmation_authorizes_only_one_run() {
    let files = [manifest(
        Some("a"),
        r#"
        [features.node.executable]
        type = 'command'
        command = 'node'
        check_params = ['-e', "process.stdout.write('full output');process.stderr.write(' Ready '); setTimeout(()=>{},120)"]
        expect_pattern = '^Ready$'
        [features.alt.node.executable]
        type = 'command'
        command = 'node'
        check_params = ['--version']
        expect_pattern = '^invalid$'
    "#,
    )];
    let router = routes(load(&files, ""), None);
    let local = "127.0.0.1:3000";
    let remote = "192.0.2.2:3000";
    let first = request(&router, None, local).await.1;
    assert!(first["confirmation"].is_string());
    assert!(first["checkedAt"].is_null());
    assert_eq!(first, request(&router, None, local).await.1);
    let body = Some(json!({"confirmation":first["confirmation"]}));
    assert_eq!(request(&router, None, remote).await.0, StatusCode::FORBIDDEN);
    assert_eq!(request(&router, body.clone(), remote).await.0, StatusCode::FORBIDDEN);
    assert_eq!(request(&router, Some(json!({})), local).await.0, StatusCode::CONFLICT);
    assert_eq!(request(&router, body.clone(), local).await.1["running"], true);
    assert_eq!(request(&router, body.clone(), local).await.0, StatusCode::CONFLICT);
    let done = tokio::time::timeout(std::time::Duration::from_secs(8), async {
        loop {
            let snapshot = request(&router, None, local).await.1;
            if snapshot["running"] == false {
                break snapshot;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert!(done["checkedAt"].is_number());
    let items = done["dependencies"].as_array().unwrap();
    let node = items.iter().find(|row| row["key"] == "features.node").unwrap();
    assert_eq!(node["state"], "passed", "{node}");
    assert_eq!(node["stdout"], "full output");
    assert_eq!(node["stderr"], " Ready ");
    let mismatch = items.iter().find(|row| row["key"] == "features.alt.node").unwrap();
    assert_eq!(mismatch["state"], "failed");
    assert!(mismatch["stdout"].as_str().unwrap().starts_with('v'));
    assert_eq!(request(&router, body, local).await.0, StatusCode::CONFLICT);
}
