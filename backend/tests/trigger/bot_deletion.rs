use serde_json::{Value, json};

use super::startup::{Fixture, ok};
use crate::common::{get_over_tcp, post_json_over_tcp};

const CHECK: &str = "/api/scheduler/bots/check-delete";
const DELETE: &str = "/api/scheduler/bots/delete";
const WORKER: &str = r#"{"id":"worker"}"#;

#[tokio::test]
async fn disabled_trigger_blocks_preflight_and_invalidates_an_earlier_delete_confirmation() {
    let fixture = Fixture::new();
    let (worker, _) = fixture.configure_bots(json!({})).await;
    let backend = fixture.start().await;
    let addr = backend.addr;
    let target = ok(post_json_over_tcp(addr, CHECK, WORKER).await).to_string();
    let empty = ok(get_over_tcp(addr, "/api/triggers").await);
    let save = json!({
        "revision":empty["revision"],
        "definition":worker.rule("morning-check", false, "selected", "other-worker")
    });
    let saved = ok(post_json_over_tcp(addr, "/api/triggers/save", &save.to_string()).await);

    for (path, body) in [(CHECK, WORKER), (DELETE, target.as_str())] {
        let response = post_json_over_tcp(addr, path, body).await;
        assert_eq!(response.status, 409, "{}", response.body);
        let error: Value = serde_json::from_str(&response.body).unwrap();
        assert_eq!(error["code"], "bot-referenced");
        assert!(error["message"].as_str().unwrap().contains("morning-check"));
    }
    // A Bot mentioned in input text is not the referenced identity.
    ok(post_json_over_tcp(addr, CHECK, r#"{"id":"other-worker"}"#).await);
    let remove = json!({"revision":saved["revision"],"index":0});
    ok(post_json_over_tcp(addr, "/api/triggers/delete", &remove.to_string()).await);
    ok(post_json_over_tcp(addr, DELETE, &target).await);
    assert!(!fixture.path().join("meta-data/bots/worker.json").exists());
}

#[tokio::test]
async fn concurrent_trigger_save_and_bot_delete_cannot_both_commit() {
    let fixture = Fixture::new();
    let (worker, _) = fixture.configure_bots(json!({})).await;
    let backend = fixture.start().await;
    let addr = backend.addr;
    let target = ok(post_json_over_tcp(addr, CHECK, WORKER).await).to_string();
    let empty = ok(get_over_tcp(addr, "/api/triggers").await);
    let rule = worker.rule("daily-review", true, "selected", "review");
    let save = json!({"revision":empty["revision"],"definition":rule}).to_string();
    let (saved, deleted) = tokio::join!(
        post_json_over_tcp(addr, "/api/triggers/save", &save),
        post_json_over_tcp(addr, DELETE, &target),
    );
    let current = ok(get_over_tcp(addr, "/api/triggers").await);
    let present = fixture.path().join("meta-data/bots/worker.json").exists();
    match (saved.status, deleted.status) {
        (200, 409) => {
            assert_eq!(serde_json::from_str::<Value>(&deleted.body).unwrap()["code"], "bot-referenced");
            assert_eq!(current["items"][0]["definition"], rule);
            assert!(present);
        }
        (400, 200) => {
            assert_eq!(serde_json::from_str::<Value>(&saved.body).unwrap()["code"], "bot-not-found");
            assert_eq!(current, empty);
            assert!(!present);
        }
        _ => panic!("save: {} {}; delete: {} {}", saved.status, saved.body, deleted.status, deleted.body),
    }
}
