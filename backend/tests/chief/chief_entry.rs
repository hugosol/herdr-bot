//! P7 assembly guard: pi/omp chief and manager entries are retired.
//! The public task catalog must reject their definition, and the generic Chat
//! entry must reject a pre-existing stored task before any Herdr call.
#[path = "../common/mod.rs"]
mod common;
use common::{HerdrFixture, TempDir, TestServer, get_over_tcp, post_json_over_tcp};
use serde_json::{Value, json};
use std::{fs, path::Path};

fn tasks(host: &str) -> Value {
    let task = |id: &str, task_type: &str| json!({
        "id": id, "name": id, "chatName": "{chat.no}", "agent": host,
        "taskType": task_type, "model": "default", "thinking": "default",
        "skill": null, "prompt": ""
    });
    json!({"tasks": [
        task(&format!("{host}-normal"), "normal"),
        task(&format!("{host}-manager"), "manager"),
        task(&format!("{host}-chief"), "chief"),
    ]})
}

#[tokio::test]
async fn retired_pi_omp_chief_and_manager_entries_create_no_chat() {
    let root = TempDir::new("retired role entries");
    let herdr = HerdrFixture::new("retired role entries external CLI");
    let mut config = common::config(Path::new("unused.bat"), root.path());
    config.tasks.storage_file = root.path().join("tasks.json");
    config.sessions.history_file = root.path().join("history.json");
    config.zones.registry_file = root.path().join("zones.json");
    config.agent_host = crate::common::tui(herdr.executable());
    for host in ["omp", "pi"] {
        fs::write(&config.tasks.storage_file, tasks(host).to_string()).unwrap();
        let server = TestServer::start(&config).await;
        let zone = root.path().join(format!("zone-{host}"));
        fs::create_dir_all(&zone).unwrap();
        let zone_id = format!("entry/{host}");
        assert_eq!(post_json_over_tcp(server.addr(), "/api/zones", &json!({"id":zone_id,"path":zone}).to_string()).await.status, 200);

        // The shared Task catalog refuses to create a retired role.
        for role in ["manager", "chief"] {
            let created = post_json_over_tcp(server.addr(), "/api/tasks", &json!({
                "name": format!("new-{host}-{role}"), "chatName": "{chat.no}", "agent": host,
                "taskType": role, "model": "default", "thinking": "default",
                "skill": null, "prompt": ""
            }).to_string()).await;
            assert_eq!(created.status, 400, "{}", created.body);
            assert_eq!(serde_json::from_str::<Value>(&created.body).unwrap()["code"], "task-role-retired");
        }

        // A stored pre-retirement task may still be read, but the generic Chat
        // entry refuses it before creating a Tab or starting an agent.
        for role in ["manager", "chief"] {
            let preview = post_json_over_tcp(server.addr(), "/api/chats/preview", &json!({
                "taskId": format!("{host}-{role}"), "zone": zone_id
            }).to_string()).await;
            assert_eq!(preview.status, 200, "{}", preview.body);
            let preview: Value = serde_json::from_str(&preview.body).unwrap();
            let calls = herdr.calls().len();
            let launched = post_json_over_tcp(server.addr(), "/api/chats", &json!({
                "taskId": format!("{host}-{role}"), "zone": zone_id,
                "chatNo": preview["chatNo"], "input": "must be refused"
            }).to_string()).await;
            assert_eq!(launched.status, 400, "{}", launched.body);
            assert_eq!(serde_json::from_str::<Value>(&launched.body).unwrap()["code"], "task-role-retired");
            assert_eq!(herdr.calls().len(), calls, "retired role must not call Herdr");
        }
        assert_eq!(get_over_tcp(server.addr(), "/api/tasks").await.status, 200, "{host}");
    }
}
