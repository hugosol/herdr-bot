use super::*;
use crate::config::setup::Manifest;
use axum::{
    body::{Body, to_bytes},
    http::Request as HttpRequest,
};
use serde_json::{Value, json};
use tower::ServiceExt;

fn manifest(suite: Option<&str>, text: &str) -> Manifest {
    Manifest {
        path: std::env::current_dir().unwrap().join(suite.unwrap_or("product")).join("setup.toml"),
        suite: suite.map(str::to_string),
        config: Default::default(),
        environment: toml::from_str(text).unwrap(),
    }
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
                "core.a.requires=['core.b']\ncore.b.requires=['core.a']\ncore.c.requires=['core.absent']\n[core.node]",
            ),
            manifest(Some("a"), "features.tool.probe=['--version']\n[features.shared]"),
            manifest(Some("b"), "features.tool.probe=['status']\n[features.shared]\n[core.node]"),
            manifest(Some("c"), "features.broken.probe=[]\nfeatures.broken.expect_pattern='['"),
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
    assert_eq!(dep("features.shared").sources, BTreeSet::from(["a".into(), "b".into()]));
    assert_eq!(roots.environment_command("a", "features.shared").unwrap(), Path::new("shared"));
    assert!(roots.environment_command("c", "features.shared").is_err());
}

#[tokio::test]
async fn explicit_missing_path_does_not_fall_back_and_parent_still_runs() {
    let files =
        [manifest(None, "[core.node]\nprobe=['--version']\nrequires=['core.other.node']\n[core.other.node]")];
    let roots = load(&files, "core.other.node.path='absent-test-dir/node.exe'");
    let report = Arc::new(Report::initial(&roots, None));
    let checks = Checks {
        roots,
        directory: None,
        latest: Mutex::new(Snapshot { running: false, report: report.clone() }),
    };
    let done = checks.run().await;
    assert_eq!(done.dependencies[1].state, State::Failed);
    assert_eq!(done.dependencies[0].state, State::Blocked);
    assert!(done.dependencies[0].stdout.starts_with('v'));
    let invalid = load(&files, "core.node.path='other/bun.exe'");
    assert!(invalid.environment_entry("core.node").is_err());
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
        [features.node]
        probe = ['-e', "process.stdout.write('full output');process.stderr.write(' Ready '); setTimeout(()=>{},120)"]
        expect_pattern = '^Ready$'
        [features.alt.node]
        probe = ['--version']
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
