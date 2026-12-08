//! The chief-rooted dispatch projection is written at bind and can be rebuilt
//! from the independent delegation journal.
use super::*;

#[tokio::test]
async fn topology_records_chief_dispatch_and_rebuilds_from_journal() {
    let f = Fixture::new().await;
    let preview = f.preview().await;
    let previews_file = f.config.sessions.history_file.with_extension("delegations.previews.json");
    let previews: Value = serde_json::from_slice(&fs::read(&previews_file).unwrap()).unwrap();
    assert_eq!(previews["version"], 1);
    assert!(
        previews["previews"]
            .as_object()
            .unwrap()
            .contains_key(preview["previewId"].as_str().unwrap()),
        "native Task preview must be persisted before commit: {previews}"
    );
    let accepted = body(
        f.agent("chief-a", "/api/chief/delegations", json!({"previewId": preview["previewId"]})).await,
        202,
    );
    let id = accepted["id"].as_str().unwrap();
    let creation = terminal(&f.server, id).await;
    assert_eq!(creation["stage"], "succeeded", "{creation}");
    let worker = f.chat("worker-a");
    let chief = f.chat("chief-a");
    let view = || async {
        body(
            get_over_tcp(
                f.server.addr(),
                &format!("/api/chief/topology?root={}", chief.chat_id),
            )
            .await,
            200,
        )
    };
    let recorded = view().await;
    assert_eq!(recorded["version"], 1);
    let document: Value = serde_json::from_slice(
        &fs::read(f.config.sessions.history_file.with_extension("topology.json")).unwrap(),
    ).unwrap();
    assert_eq!(document["backfilled"], true);
    let nodes = recorded["chats"].as_array().unwrap();
    assert_eq!(nodes.len(), 1, "{recorded}");
    assert_eq!(nodes[0]["chatId"], worker.chat_id);
    assert_eq!(nodes[0]["delegationId"], id);
    assert_eq!(nodes[0]["root"], chief.chat_id);
    assert_eq!(nodes[0]["parent"]["kind"], "chief");
    assert_eq!(nodes[0]["parent"]["chatId"], chief.chat_id);
    assert!(nodes[0].get("runId").is_none());

    fs::remove_file(f.config.sessions.history_file.with_extension("topology.json")).unwrap();
    let rebuilt = view().await;
    let nodes = rebuilt["chats"].as_array().unwrap();
    assert_eq!(nodes.len(), 1, "{rebuilt}");
    assert_eq!(nodes[0]["chatId"], worker.chat_id);
    assert_eq!(nodes[0]["delegationId"], id);
    assert_eq!(nodes[0]["parent"]["kind"], "chief");
}
