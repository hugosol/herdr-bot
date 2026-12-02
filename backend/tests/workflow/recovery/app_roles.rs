//! P42 S1: public Resume, workflow/history HTTP, and the selected App/core argv.
use super::*;
use std::{path::Path, time::Duration};

// The same normal Task really launches a worker, an end Chat, and an
// independent Chat. A Task-type-based recovery would give them the same role;
// the nested manager would also lose its parent node duties.
#[tokio::test]
async fn p42_app_resume_preserves_original_run_roles_and_ownership() {
    for agent in ["omp", "pi"] {
        let (data, herdr, config, server, zone, ids) = fixture_with_host(agent, true).await;
        let cwd = data.path().join("alpha");
        let addr = server.addr();
        fs::write(config.scheduler.bot_directory.join("nested.json"), json!({
            "id":"nested","name":"Nested","when":"","description":"","input_rule":"","output_rule":"","map_file":"inner.json"
        }).to_string()).unwrap();
        fs::write(config.scheduler.map_directory.join("work.json"), json!({"title":"Root","description":"","nodes":{
            "A":{"title":"Work","bot_id":"worker","input":"Ordinary node business input","zone":zone,"blocked_by":[]},
            "N":{"title":"Nested","bot_id":"nested","manager_task_id":ids[0],"input":"Nested manager business input","zone":zone,"blocked_by":[]}
        }}).to_string()).unwrap();
        fs::write(config.scheduler.map_directory.join("inner.json"), json!({"title":"Inner","description":"","nodes":{
            "E":{"title":"Handoff","bot_id":"worker","input":"User-only end Chat input","zone":zone,"blocked_by":[],"end_node":true}
        }}).to_string()).unwrap();

        let start = start_fixture_run(&server, ids[0].clone(), zone.clone());
        let (manager, manager_chat) = app_launch(&server, &herdr, 1, agent, "original-manager", &cwd).await;
        let run_id = run_reply(start.await.unwrap(), 201)["id"].as_str().unwrap().to_owned();
        prepare_run(&server, &manager_chat).await;
        let dispatch = dispatch_node(&server, &manager_chat, "A");
        let (worker, worker_chat) = app_launch(&server, &herdr, 2, agent, "original-node", &cwd).await;
        assert_eq!(run_reply(dispatch.await.unwrap(), 200)["results"][0]["status"], "running");
        let dispatch = dispatch_node(&server, &manager_chat, "N");
        let (nested, nested_chat) = app_launch(&server, &herdr, 3, agent, "original-nested", &cwd).await;
        assert_eq!(run_reply(dispatch.await.unwrap(), 200)["results"][0]["status"], "running");
        prepare_run(&server, &nested_chat).await;
        let dispatch = dispatch_node(&server, &nested_chat, "E");
        let (end, end_chat) = app_launch(&server, &herdr, 4, agent, "original-end", &cwd).await;
        assert_eq!(run_reply(dispatch.await.unwrap(), 200)["results"][0]["status"], "running");
        let finished = run_reply(agent_post(addr, &nested_chat, "/api/workflow/manager/finish", json!({"chatId":nested_chat.chat_id})).await, 200);
        assert_eq!(finished["snapshot"]["finished"]["reason"], "handed-to-user");

        let preview = run_reply(post_json_over_tcp(addr, "/api/chats/preview",
            &json!({"zone":zone,"taskId":ids[1]}).to_string()).await, 200);
        let started = run_reply(post_json_over_tcp(addr, "/api/chats",
            &json!({"zone":zone,"taskId":ids[1],"chatNo":preview["chatNo"],"input":"Unrelated independent input"}).to_string()).await, 202);
        let (standalone, standalone_chat) = app_launch(&server, &herdr, 5, agent, "original-standalone", &cwd).await;
        let status_path = format!("/api/chats/{}", started["id"].as_str().unwrap());
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let status = run_reply(get_over_tcp(addr, &status_path).await, 200);
                if status["stage"] == "succeeded" { break; }
                assert_ne!(status["stage"], "failed", "{status}");
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        }).await.unwrap();

        let list = || async { run_reply(get_over_tcp(addr, "/api/workflow/runs").await, 200) };
        let before = list().await;
        let runs = before["runs"].as_array().unwrap();
        assert_eq!(runs.len(), 2);
        let root = &runs.iter().find(|row| row["id"] == run_id).unwrap()["run"];
        assert_eq!(root["manager"]["chatId"], manager_chat.chat_id);
        let execution = &root["nodes"]["A"]["execution"];
        assert_eq!(execution["chat"]["chatId"], worker_chat.chat_id);
        assert_eq!(execution["taskId"], ids[1]);
        let nested_execution = &root["nodes"]["N"]["execution"];
        let child = &runs.iter().find(|row| row["id"] == nested_execution["childRunId"]).unwrap()["run"];
        assert_eq!(child["parent"], json!({"runId":run_id,"nodeId":"N","executionId":nested_execution["id"]}));
        assert_eq!(child["manager"]["chatId"], nested_chat.chat_id);
        assert_eq!(child["nodes"]["E"]["execution"]["chat"]["chatId"], end_chat.chat_id);
        assert_eq!(child["nodes"]["E"]["execution"]["taskId"], ids[1]);
        assert_eq!(child["nodes"]["E"]["execution"]["endNode"], true);
        let submissions = || common::read_json_lines(&herdr.path().join("submitted.jsonl"));
        let submitted = submissions();
        assert_eq!(submitted.len(), 5);

        let mut restored = std::collections::HashMap::new();
        for (index, (session, origin, previous, expected)) in [
            ("original-manager", manager, manager_chat, &["manager-chat"][..]),
            ("original-node", worker, worker_chat, &["node-chat"][..]),
            ("original-nested", nested, nested_chat, &["manager-chat", "node-chat"][..]),
            ("original-end", end, end_chat, &[][..]),
            ("original-standalone", standalone, standalone_chat, &[][..]),
        ].into_iter().enumerate() {
            let argv = origin["options"]["argv"].as_array().unwrap();
            assert_workflow_extensions(&argv[9..argv.len() - 1], agent, expected, session);
            let native = cwd.join(format!("{session}.jsonl"));
            let bytes = fs::read(&native).unwrap();
            assert_eq!(previous.event(addr, "unregister", None).await.status, 200);
            app_role_event(&server, &origin, session, &native, "launch_ended").await;
            let (tab, credentials) = restore_app_role(&server, &herdr, index + 6, session, agent, &native, expected, &previous).await;
            assert_eq!(tab["space"], origin["space"], "{agent}/{session}");
            assert_ne!(tab["pane"], origin["pane"]);
            assert_eq!(fs::read(&native).unwrap(), bytes);
            restored.insert(session, (tab, credentials));
        }

        for (session, expected_execution) in [("original-node", &execution["id"]), ("original-nested", &nested_execution["id"])] {
            let chat = &restored[session].1;
            let context = run_reply(agent_post(addr, chat, "/api/workflow/node/context", json!({"chatId":chat.chat_id})).await, 200);
            assert_eq!(context["runId"], run_id);
            assert_eq!(&context["executionId"], expected_execution);
        }
        for (session, expected) in [("original-manager", &root["id"]), ("original-nested", &child["id"])] {
            let chat = &restored[session].1;
            let status = run_reply(agent_post(addr, chat, "/api/workflow/manager/status", json!({"chatId":chat.chat_id})).await, 200);
            assert_eq!(&status["snapshot"]["id"], expected);
        }
        for session in ["original-end", "original-standalone"] {
            let chat = &restored[session].1;
            let response = agent_post(addr, chat, "/api/workflow/node/context", json!({"chatId":chat.chat_id})).await;
            assert_eq!(response.status, 403, "{agent}/{session}: {}", response.body);
        }

        let (tab, nested) = &restored["original-nested"];
        let native = cwd.join("original-nested.jsonl");
        assert_eq!(nested.event(addr, "unregister", None).await.status, 200);
        app_role_event(&server, tab, "original-nested", &native, "launch_ended").await;
        fs::write(&config.tasks.metadata_file, "this is not a valid catalog").unwrap();
        let before_failed_resume = herdr.calls();
        let result = run_reply(post_json_over_tcp(addr, "/api/chats/resume", &nested.selection("original-nested", agent).to_string()).await, 502);
        assert_eq!(result["outcome"], "failed", "{result}");
        assert_eq!(result["stage"], "settings");
        assert_eq!(result["code"], "connect-bot-unavailable");
        assert_eq!(herdr.calls(), before_failed_resume, "missing mandatory connect-bot prevents an unbound App launch");
        assert_eq!(list().await, before, "{agent}: Resume cannot create or rewrite a Run or execution");
        assert_eq!(submissions(), submitted, "{agent}: input cannot be replayed");
    }
}

pub(super) async fn restore_app_role(server: &TestServer, herdr: &HerdrFixture, n: usize, session: &str, agent: &str, file: &Path, expected: &[&str], previous: &ChatCredentials) -> (Value, ChatCredentials) {
    let addr = server.addr();
    let request = previous.selection(session, agent).to_string();
    let pending = tokio::spawn(async move { post_json_over_tcp(addr, "/api/chats/resume", &request).await });
    let tab = app_tab(herdr, n).await;
    let argv = tab["options"]["argv"].as_array().unwrap();
    assert_eq!(argv[8], agent);
    let argv = &argv[9..argv.len() - 1];
    assert_connect_bot(argv, agent);
    assert_eq!(argv[argv.len() - 2..], [json!(if agent == "omp" {"--resume"} else {"--session"}), json!(file)]);
    assert!(argv.contains(&json!("--no-extensions")));
    assert!(!argv.contains(&json!("--model")) && !argv.contains(&json!("--thinking")));
    assert_workflow_extensions(argv, agent, expected, session);
    app_role_event(server, &tab, session, file, "launch_identity").await;
    app_role_event(server, &tab, session, file, "launch_ready").await;
    let restored = admit_app_role(server, &tab, session, file).await;
    let result = run_reply(pending.await.unwrap(), 200);
    assert_eq!(result["outcome"], "restored", "{result}");
    assert_eq!(result["target"], json!({"workspaceId":tab["space"],"tabId":tab["tab"],"paneId":tab["pane"]}));
    assert_eq!(restored.chat_id, previous.chat_id);
    assert!(restored.token != previous.token);
    (tab, restored)
}

pub(super) fn assert_workflow_extensions(argv: &[Value], agent: &str, expected: &[&str], session: &str) {
    let mut extensions = argv.windows(2).filter(|pair| pair[0] == "--extension")
        .filter_map(|pair| Path::new(pair[1].as_str()?).file_name()?.to_str())
        .filter(|name| ["manager-chat.ts", "node-chat.ts", "chief-report.ts"].iter().any(|suffix| name.ends_with(suffix)))
        .collect::<Vec<_>>();
    extensions.sort_unstable();
    assert_eq!(extensions, expected.iter().map(|role| format!("{agent}-{role}.ts")).collect::<Vec<_>>(), "{agent}/{session}");
}

pub(super) async fn admit_app_role(server: &TestServer, tab: &Value, session: &str, file: &Path) -> ChatCredentials {
    let argv = &tab["options"]["argv"];
    let admitted = ChatCredentials::register(server.addr(), session, json!({
        "launch":{"launchId":argv[6],"targetId":argv[7]},"agentType":argv[8],
        "cwd":tab["options"]["folder"],"pid":43127,"sessionFile":file,"originalWorkspaceId":tab["space"]
    })).await;
    assert_eq!(admitted.event(server.addr(), "heartbeat", None).await.status, 200);
    admitted
}

pub(super) async fn app_role_event(server: &TestServer, tab: &Value, session: &str, file: &Path, kind: &str) {
    let argv = &tab["options"]["argv"];
    let response = post_json_over_tcp(server.addr(), "/api/sessions/events", &json!({
        "kind":kind,"sessionId":session,"data":{
            "launchId":argv[6],"targetId":argv[7],"agentType":argv[8],"cwd":tab["options"]["folder"],"pid":43127,"sessionFile":file,
        }
    }).to_string()).await;
    if kind == "launch_ended" {
        // These end reports belong to completed launches, not pending startup.
        // They cannot revoke an admitted Chat. The caller unregisters it explicitly.
        assert_eq!(run_reply(response, 409)["code"], "launch-mismatch");
    } else {
        run_reply(response, 200);
    }
}
