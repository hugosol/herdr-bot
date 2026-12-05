//! S2: real backend processes and production CLI adapter; controlled Herdr only.
//! P33 oracle: a definite start rejection frees the slot. An unknown start
//! reserves the slot until explicit release or backend restart.
#[path = "../common/mod.rs"]
mod common;
use common::{ChatCredentials, HerdrFixture, TempDir, get_over_tcp, post_json_over_tcp};
use serde_json::{Value, json};
use std::{fs, io::{BufRead, BufReader}, net::SocketAddr, path::Path, process::{Child, Command, Stdio}, sync::mpsc, time::Duration};

struct Panel { child: Child, addr: SocketAddr, root:std::path::PathBuf, log_reader:Option<std::thread::JoinHandle<()>> }
impl Panel {
    fn start(root: &Path, herdr: &HerdrFixture) -> Self {
        static NEXT_LOG:std::sync::atomic::AtomicU64=std::sync::atomic::AtomicU64::new(0);
        let log_id=NEXT_LOG.fetch_add(1,std::sync::atomic::Ordering::Relaxed);
        let stderr=root.join(format!("stderr-{log_id}.log"));
        let stdout_path=root.join(format!("stdout-{log_id}.log"));
        let mut command = Command::new(env!("CARGO_BIN_EXE_herdr-bot"));
        command.args(["--config", "panel.toml"]).current_dir(root)
            .env("HOME",root).env("USERPROFILE",root).env("APPDATA",root.join("appdata"))
            .env("LOCALAPPDATA",root.join("localappdata")).env("XDG_CONFIG_HOME",root.join("xdg-config"))
            .env("XDG_DATA_HOME",root.join("xdg-data")).env("XDG_STATE_HOME",root.join("xdg-state"))
            .stdin(Stdio::null()).stdout(Stdio::piped())
            .stderr(Stdio::from(fs::File::create(&stderr).unwrap()));
        let child = command.spawn().unwrap();
        let mut panel = Self { child, addr: ([127,0,0,1],0).into(),root:root.into(),log_reader:None };
        let stdout = panel.child.stdout.take().unwrap();
        let (tx,rx) = mpsc::channel();
        panel.log_reader=Some(std::thread::spawn(move || {
            use std::io::Write;
            let mut log=fs::File::create(stdout_path).unwrap();
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                writeln!(log,"{line}").unwrap();
                if let Some(addr) = line.strip_prefix("[herdr-bot] 监听：http://") {
                    let _ = tx.send(addr.trim_end_matches('/').parse::<SocketAddr>().unwrap());
                }
            }
        }));
        panel.addr = rx.recv_timeout(Duration::from_secs(30)).unwrap_or_else(|error| panic!("{error}: {}",fs::read_to_string(&stderr).unwrap()));
        fs::write(herdr.path().join("launch_endpoint.txt"), panel.addr.to_string()).unwrap();
        eprintln!("S2 backend started pid={} address={} logs={}",panel.child.id(),panel.addr,root.display());
        panel
    }
    fn stop(&mut self) {
        let mut cleanup=Vec::new();
        if self.child.try_wait().unwrap().is_none() {
            #[cfg(windows)] {
                match Command::new("taskkill").args(["/PID",&self.child.id().to_string(),"/T","/F"]).output() {
                    Ok(output) if output.status.success()=>{},
                    output=>{
                        cleanup.push(format!("owned tree termination: {output:?}"));
                        if let Err(error)=self.child.kill() { cleanup.push(format!("backend kill: {error}")); }
                    }
                }
            }
            #[cfg(not(windows))]
            if let Err(error)=self.child.kill() { cleanup.push(format!("backend kill: {error}")); }
        }
        if let Err(error)=self.child.wait() { cleanup.push(format!("backend wait: {error}")); }
        if let Some(reader)=self.log_reader.take() {
            if reader.join().is_err() { cleanup.push("stdout drain failed".into()); }
            eprintln!("S2 backend exited pid={} cleanup={cleanup:?}",self.child.id());
        }
        if std::thread::panicking() || !cleanup.is_empty() {
            for entry in fs::read_dir(&self.root).unwrap().filter_map(Result::ok) {
                if entry.path().extension().is_some_and(|extension|extension=="log") {
                    eprintln!("{}: {}",entry.path().display(),fs::read_to_string(entry.path()).unwrap_or_default());
                }
            }
            eprintln!("cleanup errors: {cleanup:?}");
        }
        if !std::thread::panicking() { assert!(cleanup.is_empty(),"{cleanup:?}"); }
    }
}
impl Drop for Panel { fn drop(&mut self) { self.stop(); } }
fn configure(root: &Path, herdr: &HerdrFixture) {
    fs::write(root.join("panel.toml"),format!(r#"core.server.listen_addr = '127.0.0.1:0'
[operations.start]
script = 'unused.bat'
working_directory = '.'
[operations.stop]
script = 'unused.bat'
working_directory = '.'
[mdns]
enabled = false
[core.herdr]
workspace_name = 'bot-playground'
executable = '{}'
[zones]
registry_file = 'zones.json'
[tasks]
storage_file = 'tasks.json'
metadata_file = 'options.toml'
[sessions]
history_file = 'history.json'
"#,herdr.executable().display())).unwrap();
    fs::write(root.join("fixed.ts"),"export default function () {}\n").unwrap();
    fs::write(root.join("pi-chief-chat.ts"),"export default function () {}\n").unwrap();
    fs::write(root.join("options.toml"),"skills = []\n[[agents]]\nid = 'pi'\nlabel = 'Pi'\n[[models]]\nid = 'default'\nlabel = 'Default'\n[[extensions]]\nid = 'pi-connect-bot'\nlabel = 'Connect Bot'\nagent = 'pi'\nkind = 'fixed'\nentrypoint = 'fixed.ts'\n[[extensions]]\nid = 'pi-chief-chat'\nlabel = 'Chief'\nagent = 'pi'\nkind = 'fixed'\nentrypoint = 'pi-chief-chat.ts'\n").unwrap();
}
fn value(response: common::HttpResponse) -> Value {
    assert!([200,202].contains(&response.status),"{} {}",response.status,response.body);
    serde_json::from_str(&response.body).unwrap()
}
async fn post(panel: &Panel, path: &str, body: Value) -> Value {
    value(post_json_over_tcp(panel.addr,path,&body.to_string()).await)
}
async fn qualify(addr: SocketAddr, chat: &ChatCredentials) -> common::HttpResponse {
    chat.request(addr, "POST", "/api/chief/qualify", Some(&json!({"chatId":chat.chat_id}).to_string())).await
}
async fn current(panel: &Panel) -> Value { value(get_over_tcp(panel.addr,"/api/chief").await)["current"].clone() }
async fn setup(panel: &Panel, root: &Path, name: &str) -> (String,String) {
    let zone = root.join(name); fs::create_dir(&zone).unwrap();
    post(panel,"/api/zones",json!({"id":name,"path":zone})).await;
    let task = post(panel,"/api/tasks",json!({"name":name,"taskType":"chief","chatName":"chief {chat.no}","agent":"pi","model":"default","prompt":"initial"})).await;
    let id = task["tasks"].as_array().unwrap().iter().find(|task|task["name"]==name).unwrap()["id"].as_str().unwrap().to_owned();
    (name.into(),id)
}
async fn launch(panel: &Panel, zone: &str, task: &str) -> common::HttpResponse {
    let preview = post(panel,"/api/chats/preview",json!({"zone":zone,"taskId":task})).await;
    post_json_over_tcp(panel.addr,"/api/chats",&json!({"zone":zone,"taskId":task,"chatNo":preview["chatNo"],"input":"hello"}).to_string()).await
}
async fn finished(panel: &Panel, id: &str) -> Value {
    tokio::time::timeout(Duration::from_secs(20),async { loop {
        let result = value(get_over_tcp(panel.addr,&format!("/api/chats/{id}")).await);
        if ["failed","succeeded"].contains(&result["stage"].as_str().unwrap()) { return result; }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }}).await.unwrap()
}

// P20: a fresh admission in the chief group can use the live claim, but
// neither a grouped session without credentials nor a revoked claim can.
#[tokio::test]
async fn session_identity_fork_groups_chief_requires_current_claim_and_admission() {
    let root = TempDir::new("chief claim across a fork");
    let herdr = HerdrFixture::new("chief claim HTTP CLI");
    configure(root.path(), &herdr);
    let panel = Panel::start(root.path(), &herdr);
    let (zone, task) = setup(&panel, root.path(), "chief-office").await;
    let cwd = root.path().join(&zone);
    let native_file = root.path().join("original-chief.jsonl");
    fs::write(&native_file, format!("{}\n", json!({"type":"session","version":3,"id":"original-chief","cwd":cwd}))).unwrap();
    herdr.set_behavior(json!({"native_session":{"source":"herdr:pi","agent":"pi","kind":"path","value":native_file}}));
    let created = value(launch(&panel, &zone, &task).await);
    assert_eq!(finished(&panel, created["id"].as_str().unwrap()).await["stage"], "succeeded");
    let old = herdr.chat_registration("original-chief");
    let claim = current(&panel).await;
    let ordinary = ChatCredentials::register(panel.addr, "ordinary-sibling", json!({"cwd":cwd,"agentType":"pi","sessionName":"chief-office",
        "forkSources":[{"kind":"fork","sessionId":"ordinary-sibling","parentSessionId":"original-chief"}]})).await;
    assert_eq!(ordinary.chat_id, old.chat_id);
    assert_ne!(ordinary.token, old.token);
    let caller = json!({"chatId":ordinary.chat_id}).to_string();
    for route in ["/api/chief/qualify", "/api/chief/delegations/preview", "/api/chief/reports", "/api/workflow/manager/status", "/api/workflow/node/context"] {
        let response = ordinary.request(panel.addr, "POST", route, Some(&caller)).await;
        assert_eq!(response.status, 401, "{route}: {}", response.body);
        assert_eq!(serde_json::from_str::<Value>(&response.body).unwrap()["code"], "invalid-chat-credentials");
    }
    assert_eq!(value(qualify(panel.addr, &old).await)["current"], claim);
    let history = value(get_over_tcp(panel.addr, "/api/chats/history").await);
    let records = history["sessions"][0]["records"].as_array().unwrap();
    assert!(records.iter().any(|row| row["sessionId"] == "original-chief" && row["business"] == true));
    assert!(records.iter().any(|row| row["sessionId"] == "ordinary-sibling" && row["business"] == false));
    let memo = json!({"chatId":old.chat_id,"memo":"preserve the shared chief memo"}).to_string();
    assert_eq!(common::request_json_over_tcp(panel.addr, "PUT", "/api/chats/history/memo", Some(&memo)).await.status, 200);
    assert_eq!(ordinary.event(panel.addr, "unregister", None).await.status, 200);
    herdr.set_behavior(json!({"native_session":{"source":"herdr:pi","agent":"pi","kind":"id","value":"ordinary-sibling"},"native_cwd":cwd}));
    let resumed = value(post_json_over_tcp(panel.addr, "/api/chats/resume", &ordinary.selection("ordinary-sibling", "pi").to_string()).await);
    assert_eq!(resumed["outcome"], "restored");
    let resumed_ordinary = herdr.chat_registration("ordinary-sibling");
    assert_eq!(resumed_ordinary.chat_id, old.chat_id);
    assert_ne!(resumed_ordinary.token, ordinary.token);
    assert_eq!(qualify(panel.addr, &resumed_ordinary).await.status, 401);
    assert_eq!(value(qualify(panel.addr, &old).await)["current"], claim);
    let after = value(get_over_tcp(panel.addr, "/api/chats/history").await);
    assert_eq!(after["sessions"][0]["memo"], "preserve the shared chief memo");
    assert_eq!(after["sessions"][0]["records"].as_array().unwrap(), records);
    assert_eq!(old.event(panel.addr, "unregister", None).await.status, 200);
    assert_eq!(resumed_ordinary.event(panel.addr, "heartbeat", None).await.status, 200);
    let locate = common::post_over_tcp(panel.addr, "/api/chief/locate").await;
    assert_eq!(locate.status, 404, "an ordinary target cannot substitute for the missing chief: {}", locate.body);
    let fork = ChatCredentials::register(panel.addr, "chief-fork", json!({"cwd":cwd,"agentType":"pi","business":true,
        "forkSources":[{"kind":"fork","sessionId":"chief-fork","parentSessionId":"original-chief"}]})).await;
    assert_eq!(fork.chat_id, old.chat_id);
    assert_eq!(value(qualify(panel.addr, &fork).await)["current"], claim);
    assert_eq!(qualify(panel.addr, &old).await.status, 401);
    assert_eq!(post_json_over_tcp(panel.addr, "/api/chief/qualify", &json!({"chatId":fork.chat_id}).to_string()).await.status, 401);
    let impostor = ChatCredentials::register(panel.addr, "pretend-chief", json!({"cwd":cwd,"agentType":"pi",
        "sessionName":"chief-office","model":"chief"})).await;
    assert_eq!(qualify(panel.addr, &impostor).await.status, 401);
    post(&panel, "/api/chief/release", json!({"claimId":claim["claimId"]})).await;
    assert_eq!(fork.event(panel.addr, "heartbeat", None).await.status, 200);
    assert_eq!(qualify(panel.addr, &fork).await.status, 409);
    assert!(current(&panel).await.is_null());
}

// P32: restart clears current authority, including for a legacy ledger, but
// retains chief history. A new Resume must reserve before calling the host.
#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn session_identity_fork_groups_p32_real_restart_clears_claim_and_serializes_resume() {
    let root = TempDir::new("chief P32"); let herdr = HerdrFixture::new("chief P32 CLI");
    configure(root.path(),&herdr); let mut panel = Panel::start(root.path(), &herdr);
    let (zone_a,task_a) = setup(&panel,root.path(),"alpha").await;
    let (zone_b,task_b) = setup(&panel,root.path(),"beta").await;
    let native = |id: &str| root.path().join(format!("{id}.jsonl"));
    let launch_behavior = |id: &str| json!({"native_session":{"source":"herdr:pi","agent":"pi","kind":"path","value":native(id)}});
    for (id, zone, task) in [("native-a", &zone_a, &task_a), ("native-b", &zone_b, &task_b)] {
        fs::write(native(id), format!("{}\n", json!({"type":"session","version":3,"id":id,"cwd":root.path().join(zone)}))).unwrap();
        herdr.set_behavior(launch_behavior(id));
        let created = value(launch(&panel, zone, task).await);
        assert_eq!(finished(&panel, created["id"].as_str().unwrap()).await["stage"], "succeeded");
        let chat = herdr.chat_registration(id);
        let active = current(&panel).await;
        assert_eq!(active["chatId"], chat.chat_id);
        assert_eq!(active["phase"], "registered");
        if id == "native-a" {
            assert_eq!(chat.event(panel.addr, "unregister", None).await.status, 200);
            assert_eq!(current(&panel).await, active, "unregister releases only admission");
            post(&panel, "/api/chief/release", json!({"claimId":active["claimId"]})).await;
        }
    }
    let first = herdr.chat_registration("native-a");
    let second = herdr.chat_registration("native-b");
    let previous = current(&panel).await;
    let history = value(get_over_tcp(panel.addr, "/api/chats/history").await);
    panel.stop();
    let config = herdr_bot::Config::load(&root.path().join("panel.toml")).unwrap();
    let ledger_file = config.sessions.history_file.with_extension("chief.json");
    let mut legacy: Value = serde_json::from_slice(&fs::read(&ledger_file).unwrap()).unwrap();
    legacy["current"] = previous.clone();
    fs::write(&ledger_file, legacy.to_string()).unwrap();
    let mut panel = Panel::start(root.path(), &herdr);
    assert!(current(&panel).await.is_null());
    assert_eq!(value(get_over_tcp(panel.addr, "/api/chats/history").await), history);
    assert_eq!(qualify(panel.addr, &second).await.status, 401);
    assert_eq!(second.event(panel.addr, "heartbeat", None).await.status, 401);

    let cwd_b = root.path().join("beta");
    let manual = ChatCredentials::register(panel.addr, "native-b", json!({
        "cwd":cwd_b,"agentType":"pi","business":true
    })).await;
    assert_eq!(manual.chat_id, second.chat_id);
    assert_ne!(manual.token, second.token);
    assert_eq!(manual.event(panel.addr, "heartbeat", None).await.status, 200);
    let rejected = qualify(panel.addr, &manual).await;
    assert_eq!(rejected.status, 409, "{}", rejected.body);
    assert_eq!(serde_json::from_str::<Value>(&rejected.body).unwrap()["code"], "chief-not-current");
    assert!(current(&panel).await.is_null());
    assert_eq!(manual.event(panel.addr, "unregister", None).await.status, 200);
    let unrelated = ChatCredentials::register(panel.addr, "ordinary-b", json!({
        "cwd":cwd_b,"agentType":"pi",
        "forkSources":[{"kind":"fork","sessionId":"ordinary-b","parentSessionId":"native-b"}]
    })).await;
    assert_eq!(unrelated.chat_id, second.chat_id);
    assert_eq!(unrelated.event(panel.addr, "heartbeat", None).await.status, 200);
    assert_eq!(qualify(panel.addr, &unrelated).await.status, 401);
    assert!(current(&panel).await.is_null());

    let gate = root.path().join("release-start");
    let mut behavior = launch_behavior("native-a");
    behavior["agent_start_gate"] = json!({"wait_for_file":gate,"timeout_ms":10000});
    herdr.set_behavior(behavior);
    let before = herdr.calls().len();
    let addr = panel.addr;
    let selection = first.selection("native-a", "pi").to_string();
    let resume = tokio::spawn(async move { post_json_over_tcp(addr, "/api/chats/resume", &selection).await });
    let entered = common::wait_until(Duration::from_secs(5), || herdr.calls()[before..].iter().any(|call| call["kind"] == "agent_start")).await;
    let competing = if entered {
        let state = current(&panel).await;
        let selection = second.selection("native-b", "pi").to_string();
        let restore = post_json_over_tcp(addr, "/api/chats/resume", &selection).await;
        Some((state, restore))
    } else { None };
    fs::write(&gate, "release").unwrap();
    let resumed = tokio::time::timeout(Duration::from_secs(15), resume).await.unwrap().unwrap();
    assert!(entered, "resume must reach external start");
    let (state, restore) = competing.unwrap();
    assert_eq!(state["chatId"], first.chat_id);
    assert_ne!(state["claimId"], previous["claimId"]);
    assert_eq!(restore.status, 409, "{}", restore.body);
    assert_eq!(serde_json::from_str::<Value>(&restore.body).unwrap()["code"], "chief-occupied");
    assert_eq!(value(resumed)["outcome"], "restored");
    let first_restored = herdr.chat_registration("native-a");
    assert_eq!(first_restored.chat_id, first.chat_id);
    assert_ne!(first_restored.token, first.token);
    let active = value(qualify(addr, &first_restored).await)["current"].clone();
    assert_eq!(active["claimId"], state["claimId"]);
    assert_eq!(active["chatId"], first.chat_id);
    assert_eq!(active["phase"], "registered");
    assert_eq!(qualify(addr, &unrelated).await.status, 401);
    assert_eq!(qualify(addr, &second).await.status, 401);
    panel.stop();

    let clock = std::sync::Arc::new(herdr_bot::clock::ManualClock::new());
    let sessions = std::sync::Arc::new(herdr_bot::sessions::SessionsState::with_policy_and_clock(config.sessions.policy(), clock.clone()));
    struct NeverPowerOff;
    impl herdr_bot::PowerOff for NeverPowerOff {
        fn power_off(&self) -> Result<(), herdr_bot::PowerOffFailure> { panic!("chief checks must not shut down"); }
    }
    let server = common::TestServer::start_app(herdr_bot::app_with_sessions(&config, std::sync::Arc::new(NeverPowerOff), sessions.clone())).await;
    let addr = server.addr();
    fs::write(herdr.path().join("launch_endpoint.txt"), addr.to_string()).unwrap();
    assert!(value(get_over_tcp(addr, "/api/chief").await)["current"].is_null());
    assert_eq!(qualify(addr, &first_restored).await.status, 401, "backend restart revokes the previous connection");
    herdr.set_behavior(launch_behavior("native-a"));
    let restored = value(post_json_over_tcp(addr, "/api/chats/resume", &first.selection("native-a", "pi").to_string()).await);
    assert_eq!(restored["outcome"], "restored");
    let online = herdr.chat_registration("native-a");
    clock.advance(Duration::from_secs(11)); sessions.scan_expired().await;
    let retained = value(get_over_tcp(addr, "/api/chief").await);
    assert_eq!(retained["current"]["chatId"], first.chat_id, "offline membership retains the claim");
    let offline = qualify(addr, &online).await;
    assert_eq!(serde_json::from_str::<Value>(&offline.body).unwrap()["code"], "chat-offline");
    for selection in [first.selection("native-a", "pi"), second.selection("native-b", "pi")] {
        let occupied = post_json_over_tcp(addr, "/api/chats/resume", &selection.to_string()).await;
        assert_eq!(occupied.status, 409, "{}", occupied.body);
    }
    clock.advance(Duration::from_secs(30)); sessions.scan_expired().await;
    assert_eq!(value(get_over_tcp(addr, "/api/chief").await), retained);
    assert_eq!(qualify(addr, &online).await.status, 401, "removed admission revokes subsequent consumer authorization");
    value(post_json_over_tcp(addr, "/api/chief/release", &json!({"claimId":retained["current"]["claimId"]}).to_string()).await);
    assert_eq!(unrelated.event(addr, "unregister", None).await.status, 401, "restart also retired the unrelated token");
    let prompts_before = herdr.calls().iter().filter(|call| call["kind"] == "agent_prompt").count();
    herdr.set_behavior(launch_behavior("native-b"));
    let restored = value(post_json_over_tcp(addr, "/api/chats/resume", &second.selection("native-b", "pi").to_string()).await);
    assert_eq!(restored["outcome"], "restored");
    let second_restored = herdr.chat_registration("native-b");
    assert_eq!(second_restored.chat_id, second.chat_id);
    assert!(second_restored.token != second.token);
    assert_eq!(value(qualify(addr, &second_restored).await)["current"]["chatId"], second.chat_id);
    assert_eq!(herdr.calls().iter().filter(|call| call["kind"] == "agent_prompt").count(), prompts_before, "restoration does not replay initial input");
}

#[tokio::test]
async fn p33_definite_start_failure_frees_slot_and_restart_clears_uncertain_claim() {
    let root = TempDir::new("chief P33"); let herdr = HerdrFixture::new("chief P33 CLI");
    configure(root.path(),&herdr); let mut panel = Panel::start(root.path(), &herdr);
    let (zone,task) = setup(&panel,root.path(),"first").await;
    herdr.set_behavior(json!({"fail_agent_start":true}));
    let created = value(launch(&panel,&zone,&task).await);
    let failed = finished(&panel,created["id"].as_str().unwrap()).await;
    assert_eq!(failed["failure"]["code"],"herdr-command-failed");
    assert_eq!(current(&panel).await,Value::Null,"definite rejection must release");
    herdr.set_behavior(json!({"timeout_agent_start":true}));
    let retried = value(launch(&panel,&zone,&task).await);
    let failed = finished(&panel,retried["id"].as_str().unwrap()).await;
    assert_eq!(failed["failure"]["code"],"herdr-timeout");
    let uncertain = current(&panel).await;
    assert_eq!(uncertain["phase"],"uncertain");
    let starts = herdr.calls().iter().filter(|call|call["kind"]=="agent_start").count();
    let rejected = launch(&panel,&zone,&task).await;
    assert_eq!(rejected.status,409,"{}",rejected.body);
    assert_eq!(serde_json::from_str::<Value>(&rejected.body).unwrap()["code"],"chief-occupied");
    assert_eq!(current(&panel).await,uncertain);
    assert_eq!(herdr.calls().iter().filter(|call|call["kind"]=="agent_start").count(),starts,"no second external start in this backend");

    panel.stop();
    let panel = Panel::start(root.path(), &herdr);
    assert!(current(&panel).await.is_null());
    let native_file = root.path().join("replacement.jsonl");
    let cwd = root.path().join(&zone);
    fs::write(&native_file, format!("{}\n", json!({"type":"session","version":3,"id":"replacement","cwd":cwd}))).unwrap();
    herdr.set_behavior(json!({"native_session":{"source":"herdr:pi","agent":"pi","kind":"path","value":native_file}}));
    let next = value(launch(&panel,&zone,&task).await);
    assert_eq!(finished(&panel,next["id"].as_str().unwrap()).await["stage"],"succeeded");
    let active = current(&panel).await;
    let replacement = herdr.chat_registration("replacement");
    assert_eq!(active["chatId"],replacement.chat_id);
    assert_ne!(active["claimId"],uncertain["claimId"]);
    let stale = post_json_over_tcp(panel.addr,"/api/chief/release",&json!({"claimId":uncertain["claimId"]}).to_string()).await;
    assert_eq!(stale.status,409,"stale browser must not revoke a replacement: {}",stale.body);
    assert_eq!(value(qualify(panel.addr, &replacement).await)["current"], active);
}

#[cfg(windows)]
#[tokio::test]
async fn p33_failed_ledger_write_cannot_publish_or_release_authority() {
    let root = TempDir::new("chief ledger write failure");
    let herdr = HerdrFixture::new("chief ledger write failure CLI");
    configure(root.path(), &herdr);
    let config = herdr_bot::Config::load(&root.path().join("panel.toml")).unwrap();
    let ledger_file = config.sessions.history_file.with_extension("chief.json");
    fs::write(&ledger_file, r#"{"known":[],"retired":[]}"#).unwrap();
    let blocked = common::HistoryWriteBlock::new(&ledger_file);
    let panel = Panel::start(root.path(), &herdr);
    let (zone, task) = setup(&panel, root.path(), "blocked-chief").await;
    let native_file = root.path().join("blocked.jsonl");
    let cwd = root.path().join(&zone);
    fs::write(&native_file, format!("{}\n", json!({"type":"session","version":3,"id":"blocked","cwd":cwd}))).unwrap();
    herdr.set_behavior(json!({"native_session":{"source":"herdr:pi","agent":"pi","kind":"path","value":native_file}}));
    let created = value(launch(&panel, &zone, &task).await);
    let failed = finished(&panel, created["id"].as_str().unwrap()).await;
    assert_eq!(failed["failure"]["code"], "chief-binding-failed");
    let uncertain = current(&panel).await;
    assert_eq!(uncertain["phase"], "uncertain");
    assert!(uncertain.get("chatId").is_none());
    let chat = herdr.chat_registration("blocked");
    let denied = qualify(panel.addr, &chat).await;
    assert_eq!(denied.status, 409, "{}", denied.body);
    assert_eq!(serde_json::from_str::<Value>(&denied.body).unwrap()["code"], "chief-not-current");

    let release = json!({"claimId":uncertain["claimId"]});
    let failed = post_json_over_tcp(panel.addr, "/api/chief/release", &release.to_string()).await;
    assert_eq!(failed.status, 500, "{}", failed.body);
    assert_eq!(serde_json::from_str::<Value>(&failed.body).unwrap()["code"], "chief-storage-failed");
    assert_eq!(current(&panel).await, uncertain);
    drop(blocked);
    assert_eq!(post(&panel, "/api/chief/release", release).await["released"], uncertain);
    assert!(current(&panel).await.is_null());
}
