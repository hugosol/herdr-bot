//! P42 S1: saved delegation owns chief-report even when the source Task is unreadable.
use super::*;

#[tokio::test]
async fn p42_resume_keeps_chief_delegation_without_reading_its_task() {
    for app in [false, true] {
        for agent in ["omp", "pi"] {
            let f = Fixture::with_host(app, agent).await;
            let addr = f.server.addr();
            let preview = f.preview().await;
            let preview_file = f.config.sessions.history_file.with_extension("delegations.json").with_extension("previews.json");
            let staged: Value = serde_json::from_slice(&fs::read(&preview_file).unwrap()).unwrap();
            let receipt = &staged["previews"][preview["previewId"].as_str().unwrap()];
            assert_eq!(receipt["request"], preview["facts"]["request"], "{staged}");
            assert_eq!(receipt["digest"].as_str().unwrap().len(), 64);
            let offset = f.herdr.calls().len();
            let accepted = body(f.agent("chief-a", "/api/chief/delegations", json!({"previewId":preview["previewId"]})).await, 202);
            let id = accepted["id"].as_str().unwrap();
            let app_argv = if app {
                let tab = f.app_tab(id).await;
                f.app_event(&tab, "worker-a", "launch_identity").await;
                f.app_event(&tab, "worker-a", "launch_ready").await;
                Some(tab["options"]["argv"].clone())
            } else { None };
            let creation = terminal(&f.server, id).await;
            assert_eq!(creation["stage"], "succeeded", "{creation}");
            let committed: Value = serde_json::from_slice(&fs::read(&preview_file).unwrap()).unwrap();
            assert!(committed["previews"].get(preview["previewId"].as_str().unwrap()).is_none(), "{committed}");
            let argv = app_argv.unwrap_or_else(|| {
                f.herdr.calls()[offset..].iter().find(|call| call["kind"] == "agent_start").unwrap()["args"].clone()
            });
            assert_eq!(workflow_extensions(&argv), [format!("{agent}-chief-report.ts")]);
            let original = f.chat("worker-a");
            let history: Value = serde_json::from_slice(&fs::read(&f.config.sessions.history_file).unwrap()).unwrap();
            let options = &history["sessions"].as_array().unwrap().iter().find(|row| row["chatId"] == original.chat_id).unwrap()["launchOptions"];
            assert_eq!(options["agent"], agent);
            assert_eq!(options["role"], "standalone");
            assert_eq!(options["taskType"], "normal");
            assert!(options.get("input").is_none());
            let chief = f.chat("chief-a");
            let chief_options = &history["sessions"].as_array().unwrap().iter().find(|row| row["chatId"] == chief.chat_id).unwrap()["launchOptions"];
            assert_eq!(chief_options["taskType"], "chief");
            assert_eq!(chief_options["role"], "chief");
            let filter = format!("/api/chief/delegations?chatId={}", original.chat_id);
            let delegations = || async { body(get_over_tcp(addr, &filter).await, 200) };
            let record = delegations().await;
            assert_eq!(record["delegations"].as_array().unwrap().len(), 1);
            assert_eq!(record["delegations"][0]["id"], id);
            assert_eq!(record["delegations"][0]["chatId"], original.chat_id);
            assert!(record["delegations"][0].get("runId").is_none());
            let delegation_file = f.config.sessions.history_file.with_extension("delegations.json");
            let saved_delegations = fs::read(&delegation_file).unwrap();
            let saved: Value = serde_json::from_slice(&saved_delegations).unwrap();
            assert_eq!(saved["version"], 1);
            assert_eq!(saved["records"].as_array().unwrap().len(), 1);
            let submissions = || common::read_json_lines(&f.herdr.path().join("submitted.jsonl"));
            let before = submissions();
            assert_eq!(before.len(), 2);
            assert!(before[0]["text"].as_str().unwrap().contains("你负责理解用户需求、选择能力、委派工作并呈现结果；业务执行交给执行者，Run 编排交给管理者。"));
            assert_eq!(before[1]["text"], preview["facts"]["prompt"]);
            let submitted = before[1]["text"].as_str().unwrap();
            assert!(submitted.contains("本次工作由 chief 委派。按提供的业务要求完成工作，并向当前 chief 交接实际结果"));
            assert!(!submitted.contains("你负责本次 Run 的输入准备"));
            let app_log = f.herdr.path().join("app-tabs.jsonl");
            let role_id = format!("{agent}-chief-report");

            for scenario in ["readable", "damaged-task", "legacy-role", "legacy", "legacy-ledger"] {
                if scenario == "damaged-task" {
                    fs::write(&f.config.tasks.storage_file, "unreadable task environment").unwrap();
                }
                if matches!(scenario, "legacy-role" | "legacy") {
                    let mut legacy = history.clone();
                    let row = legacy["sessions"].as_array_mut().unwrap().iter_mut().find(|row| row["chatId"] == original.chat_id).unwrap();
                    if scenario == "legacy-role" {
                        row["launchOptions"]["role"] = json!("chiefDelegated");
                    } else {
                        row.as_object_mut().unwrap().remove("launchOptions").unwrap();
                    }
                    fs::write(&f.config.sessions.history_file, json!(legacy).to_string()).unwrap();
                }
                if scenario == "legacy-ledger" {
                    // Pre-origin history plus a pre-claimId ledger: the exact
                    // persisted shape that must still restore its report role.
                    let mut legacy = history.clone();
                    let row = legacy["sessions"].as_array_mut().unwrap().iter_mut().find(|row| row["chatId"] == original.chat_id).unwrap();
                    row["launchOptions"].as_object_mut().unwrap().remove("origin");
                    fs::write(&f.config.sessions.history_file, json!(legacy).to_string()).unwrap();
                    let mut records = serde_json::from_slice::<Value>(&saved_delegations).unwrap()["records"].as_array().unwrap().clone();
                    for record in &mut records { record.as_object_mut().unwrap().remove("claimId"); }
                    fs::write(&delegation_file, serde_json::to_vec_pretty(&records).unwrap()).unwrap();
                }
                let previous = f.chat("worker-a");
                assert_eq!(previous.event(addr, "unregister", None).await.status, 200);
                let offset = f.herdr.calls().len();
                let (argv, result) = if app {
                    let tabs = common::read_json_lines(&app_log);
                    f.app_event(tabs.last().unwrap(), "worker-a", "launch_ended").await;
                    let selection = previous.selection("worker-a", agent).to_string();
                    let resume = tokio::spawn(async move {
                        post_json_over_tcp(addr, "/api/chats/resume", &selection).await
                    });
                    let mut tab = None;
                    assert!(common::wait_until(Duration::from_secs(5), || {
                        tab = common::read_json_lines(&app_log).into_iter().nth(tabs.len());
                        tab.is_some()
                    }).await, "App did not create the resumed Chat");
                    let tab = tab.unwrap();
                    f.app_event(&tab, "worker-a", "launch_identity").await;
                    f.app_event(&tab, "worker-a", "launch_ready").await;
                    let result = body(resume.await.unwrap(), 200);
                    assert_eq!(result["target"]["paneId"], tab["pane"]);
                    (tab["options"]["argv"].clone(), result)
                } else {
                    let result = post(&f.server, "/api/chats/resume", previous.selection("worker-a", agent)).await;
                    let calls = f.herdr.calls();
                    let starts: Vec<_> = calls[offset..].iter().filter(|call| call["kind"] == "agent_start").collect();
                    assert_eq!(starts.len(), 1);
                    assert_eq!(starts[0]["agent_kind"], agent);
                    (starts[0]["args"].clone(), result)
                };
                assert_eq!(result["outcome"], "restored", "{result}");
                let restored = f.chat("worker-a");
                assert_eq!(restored.chat_id, previous.chat_id);
                assert!(restored.token != previous.token);
                let args = argv.as_array().unwrap();
                let args = if app { &args[9..args.len() - 1] } else { args.as_slice() };
                let connect = format!("{agent}-connect-bot.ts");
                assert_eq!(args.iter().filter(|arg| arg.as_str().is_some_and(|path| path.ends_with(&connect))).count(), 1);
                let flag = if agent == "omp" { "--resume" } else { "--session" };
                let load = if app { json!("worker-a") } else { json!(f.root.path().join("worker-a.jsonl")) };
                assert_eq!(args[args.len() - 2..], [json!(flag), load]);
                let roles = workflow_extensions(&argv);
                let role_warnings = result["degradations"].as_array().unwrap();
                if scenario == "legacy" {
                    assert!(roles.is_empty());
                    assert!(!args.contains(&json!("--no-extensions")));
                    assert!(role_warnings.iter().any(|item| {
                        let reason = item["reason"].as_str().unwrap();
                        item["element"] == "extension" && reason.contains(&role_id) && reason.contains("未装配")
                    }), "{result}");
                } else {
                    assert_eq!(roles, [format!("{role_id}.ts")]);
                    assert!(!role_warnings.iter().any(|item| item["reason"].as_str().unwrap().contains(&role_id)), "{result}");
                }
                if scenario != "legacy-ledger" {
                    assert_eq!(delegations().await, record);
                    assert_eq!(fs::read(&delegation_file).unwrap(), saved_delegations);
                }
                assert_eq!(body(get_over_tcp(addr, "/api/workflow/runs").await, 200)["runs"], json!([]));
                assert_eq!(submissions(), before, "Resume cannot replay approved delegated input");
            }
        }
    }
}
