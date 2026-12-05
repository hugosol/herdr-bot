//! Public Map dispatch and actual Bun files: no built-in capability registration.
use super::*;

#[tokio::test]
async fn typescript_collect_observes_live_output_without_consuming_or_owning_execution() {
    use tokio::io::AsyncReadExt;

    const MANAGER: &str = "typescript-output-manager";
    const LOGS: &str = "/api/workflow/manager/script-output";
    const COLLECT: &str = "/api/workflow/manager/collect";
    let s = Scenario::new().await;
    bind(&s, r#"import {join} from 'node:path';
export default async function(context) {
    const gate = async (name) => {
        const deadline = Date.now() + 15000;
        while (!(await Bun.file(join(context.zone, name)).exists()) && !(await Bun.file(join(context.zone, 'release-all')).exists())) {
            if (Date.now() >= deadline) throw Error('fixture gate expired: ' + name);
            await Bun.sleep(10);
        }
    };
    const stdout = data => new Promise((resolve, reject) => process.stdout.write(data, error => error ? reject(error) : resolve()));
    await stdout('gone\r\none\r\ntwo\nthree\nfour\n\x1b[31mpartial\x1b[0m\x07 ');
    await stdout(Buffer.from([0xe7, 0x95]));
    await gate('next');
    await stdout(Buffer.from([0x8c]));
    await stdout(' end\r\n' + 'X'.repeat(2048) + '\nstdout-inflight');
    const host = await context.host('parse_json', {text:'{"privateProtocol":"not a log"}'});
    if (host.privateProtocol !== 'not a log') throw Error('host call did not complete');
    console.log('console visible');
    process.stderr.write('stderr-inflight');
    await gate('finish');
    await new Promise((resolve, reject) => process.stderr.write(' continued\r\n', error => error ? reject(error) : resolve()));
    return {status:'success'};
}"#, json!([])).await;
    let zone = s.data.path().join("node-zone");
    struct Release(std::path::PathBuf);
    impl Drop for Release { fn drop(&mut self) { let _ = fs::write(&self.0, "release owned Bun"); } }
    let _release = Release(zone.join("release-all"));
    let run = s.start(MANAGER).await;
    let other = s.start("different-output-manager").await;
    let dispatch = s.dispatch(MANAGER, &["custom"]).await;
    let id = &dispatch["snapshot"]["nodes"]["custom"]["execution"]["id"];
    let manager = s.chat(MANAGER);
    let snapshot = async |await_line: &str| {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            let response = agent_post(s.server.addr(), &manager, LOGS, json!({})).await;
            assert_eq!(response.status, 200, "{}", response.body);
            let output: Value = serde_json::from_str(&response.body).unwrap();
            if output["nodes"][0]["lines"].as_array().is_some_and(|lines| lines.iter().any(|line| line == await_line)) {
                break output;
            }
            assert!(tokio::time::Instant::now() < deadline, "did not observe {await_line:?}: {output}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let first = snapshot("partial ").await;
    assert_eq!(first["runId"], run["id"]);
    let node = &first["nodes"][0];
    assert_eq!(node["nodeId"], "custom");
    assert_eq!(node["nodeName"], "Run user code");
    assert_eq!(node["executionId"], *id);
    assert_eq!(node["status"], "running");
    assert_eq!(node["lines"], json!(["one", "two", "three", "four", "partial "]));
    assert!(node["lastOutputAt"].as_u64().unwrap() <= first["observedAt"].as_u64().unwrap());
    let unrelated = ChatCredentials::register(s.server.addr(), "unassociated", json!({"cwd":s.data.path(),"business":true,"agentType":"omp"})).await;
    let denied = agent_post(s.server.addr(), &unrelated, LOGS, json!({})).await;
    assert_eq!(denied.status, 403, "{}", denied.body);
    assert_eq!(serde_json::from_str::<Value>(&denied.body).unwrap()["code"], "manager-unassociated");
    let selector = agent_post(s.server.addr(), &manager, LOGS, json!({"runId":other["id"]})).await;
    assert_eq!(selector.status, 400, "{}", selector.body);
    let other_output = s.agent("different-output-manager", LOGS, json!({})).await;
    assert_eq!(other_output.status, 200, "{}", other_output.body);
    let other_output: Value = serde_json::from_str(&other_output.body).unwrap();
    assert_eq!(other_output["runId"], other["id"]);
    assert_eq!(other_output["nodes"], json!([]));

    // Wait for the real collect response headers before dropping its TCP caller.
    let mut caller = open_collect(s.server.addr(), &manager).await;
    let mut headers = Vec::new();
    tokio::time::timeout(Duration::from_secs(2), async {
        while !headers.ends_with(b"\r\n\r\n") { headers.push(caller.read_u8().await.unwrap()); }
    }).await.unwrap();
    assert!(headers.starts_with(b"HTTP/1.1 200"));
    fs::write(zone.join("next"), "release next chunk").unwrap();
    let live = snapshot("stderr-inflight").await;
    let lines = live["nodes"][0]["lines"].as_array().unwrap();
    assert_eq!(live["nodes"][0]["status"], "running");
    assert_eq!(lines.len(), 5);
    assert_eq!(lines[0], "partial 界 end");
    let long = lines[1].as_str().unwrap();
    assert!(long.starts_with("XXXX") && long.len() <= 512, "unbounded or missing line: {long}");
    assert_eq!(lines[2..], [json!("stdout-inflight"), json!("console visible"), json!("stderr-inflight")]);
    drop(caller);
    fs::write(zone.join("finish"), "release first execution").unwrap();
    let done = ended(&s, &run).await;
    assert_eq!(done["run"]["nodes"]["custom"]["execution"]["lifecycle"]["status"], "succeeded");
    let retained = snapshot("stderr-inflight continued").await;
    assert_eq!(retained["nodes"][0]["status"], "succeeded");
    assert_eq!(retained["nodes"][0]["lines"][2], "stdout-inflight");
    let collected = agent_post(s.server.addr(), &manager, COLLECT, json!({})).await;
    assert_eq!(collected.status, 200, "{}", collected.body);
    let collected: Value = serde_json::from_str(&collected.body).unwrap();
    assert_eq!(collected["reason"], "notification");
    assert!(!collected.to_string().contains("stderr-inflight"));

    let path = s.config.scheduler.bot_directory.parent().unwrap().join("scripts/user/custom.ts");
    fs::write(path, r#"export default async ({zone}) => {
        process.stdout.write('retry only');
        const deadline = Date.now() + 15000;
        while (!(await Bun.file(zone + '/retry-finish').exists()) && !(await Bun.file(zone + '/release-all').exists())) {
            if (Date.now() >= deadline) throw Error('fixture retry gate expired');
            await Bun.sleep(10);
        }
        return {status:'success'};
    };"#).unwrap();
    let fail = s.agent(&MANAGER, "/api/workflow/manager/fail", json!({"nodeId":"custom","reason":"Inspect and repeat"})).await;
    assert_eq!(fail.status, 200, "{}", fail.body);
    let retry = s.agent(&MANAGER, "/api/workflow/manager/retry", json!({"nodeId":"custom","reason":"Old effects inspected","confirmed":true})).await;
    assert_eq!(retry.status, 200, "{}", retry.body);
    let current = snapshot("retry only").await;
    assert_eq!(current["nodes"].as_array().unwrap().len(), 1);
    assert_ne!(current["nodes"][0]["executionId"], *id);
    assert_eq!(current["nodes"][0]["status"], "running");
    assert_eq!(current["nodes"][0]["lines"], json!(["retry only"]));
    fs::write(zone.join("retry-finish"), "release retry").unwrap();
    ended_count(&s, &run, 2).await;
    let complete = s.agent(&MANAGER, "/api/workflow/manager/complete", json!({"nodeId":"custom","reason":"Read actual result"})).await;
    assert_eq!(complete.status, 200, "{}", complete.body);
    let finish = agent_post(s.server.addr(), &manager, "/api/workflow/manager/finish", json!({})).await;
    assert_eq!(finish.status, 200, "{}", finish.body);
    let gone = agent_post(s.server.addr(), &manager, LOGS, json!({})).await;
    assert_eq!(gone.status, 200, "{}", gone.body);
    assert_eq!(serde_json::from_str::<Value>(&gone.body).unwrap()["nodes"], json!([]));
}

// P15: keep an approved execution and its real output, then hold a new Bun
// execution before success. Inheriting either approval or old outputs would
// incorrectly allow complete while this execution is still at the file gate.
#[tokio::test]
async fn typescript_retry_starts_unapproved_until_this_execution_succeeds() {
    let s = Scenario::new().await;
    bind(&s, r#"import {join} from 'node:path';
export default async function(context) {
    await Bun.write(join(context.zone, 'entered-'+context.executionId), 'entered');
    while (!(await Bun.file(join(context.zone, 'release')).exists())) await Bun.sleep(10);
    const path = join(context.zone, 'result-'+context.executionId+'.txt');
    await Bun.write(path, context.executionId);
    return {status:'success',outputs:[{id:'result',path}]};
}"#, json!([{"id":"result"}])).await;
    let release = s.data.path().join("node-zone/release");
    fs::write(&release, "first execution may finish").unwrap();
    let run = s.start("typescript-retry-manager").await;
    s.dispatch("typescript-retry-manager", &["custom"]).await;
    let first = ended(&s, &run).await;
    let old = &first["run"]["nodes"]["custom"]["execution"];
    assert_eq!(old["approved"], true);
    let old_path = first["reports"][0]["outputs"][0]["path"].as_str().unwrap();
    let old_bytes = fs::read(old_path).unwrap();
    fs::remove_file(&release).unwrap();
    struct Release(std::path::PathBuf);
    impl Drop for Release { fn drop(&mut self) { let _ = fs::write(&self.0, "release owned Bun"); } }
    let _release = Release(release.clone());
    let failed = s.agent("typescript-retry-manager", "/api/workflow/manager/fail", json!({"nodeId":"custom","reason":"Inspect and repeat independent work"})).await;
    assert_eq!(failed.status, 200, "{}", failed.body);
    let retried = s.agent("typescript-retry-manager", "/api/workflow/manager/retry", json!({"nodeId":"custom","reason":"Old effects inspected","confirmed":true})).await;
    assert_eq!(retried.status, 200, "{}", retried.body);
    let retry: Value = serde_json::from_str(&retried.body).unwrap();
    let current = &retry["snapshot"]["nodes"]["custom"]["execution"];
    assert_ne!(current["id"], old["id"]);
    assert_eq!(current["approved"], false);
    assert!(current["approvalSource"].is_null());
    assert_eq!(retry["snapshot"]["nodes"]["custom"]["previousExecutions"][0]["execution"], *old);
    let entered = s.data.path().join("node-zone").join(format!("entered-{}", current["id"].as_str().unwrap()));
    assert!(common::wait_until(Duration::from_secs(5), || entered.is_file()).await, "real Bun must reach the new execution gate");
    let status = get_over_tcp(s.server.addr(), &format!("/api/workflow/runs/{}", run["id"].as_str().unwrap())).await;
    let status: Value = serde_json::from_str(&status.body).unwrap();
    assert_eq!(status["run"]["nodes"]["custom"]["execution"]["approved"], false);
    assert_eq!(status["reports"], first["reports"]);
    let denied = s.agent("typescript-retry-manager", "/api/workflow/manager/complete", json!({"nodeId":"custom","reason":"Old success must not authorize this execution"})).await;
    // Always release owned Bun before assertions can unwind the fixture.
    fs::write(&release, "new execution may finish").unwrap();
    let done = ended_count(&s, &run, 2).await;
    assert_eq!(denied.status, 409, "{}", denied.body);
    let current_done = &done["run"]["nodes"]["custom"]["execution"];
    assert_eq!(current_done["id"], current["id"]);
    assert_eq!(current_done["approved"], true);
    assert_eq!(current_done["approvalSource"], "auto");
    assert_eq!(done["reports"][0], first["reports"][0]);
    assert_eq!(done["reports"][1]["executionId"], current["id"]);
    assert_ne!(done["reports"][1]["outputs"][0]["path"], old_path);
    assert_eq!(fs::read_to_string(done["reports"][1]["outputs"][0]["path"].as_str().unwrap()).unwrap(), current["id"].as_str().unwrap());
    assert_eq!(fs::read(old_path).unwrap(), old_bytes);
    println!("P15 run={} old={} new={} reports={}", run["id"], old, current_done, done["reports"]);
}

// P25: public save must reject false, not normalize it. A direct-file false
// configuration must also fail preflight before any external launch.
#[tokio::test]
async fn typescript_definition_rejects_manual_approval_and_round_trips_auto() {
    let s = Scenario::new().await;
    bind(&s, "export default async () => ({status:'success'});", json!([])).await;
    let route = "/api/scheduler/maps/work.json/nodes";
    let edited = post_json_over_tcp(s.server.addr(), &format!("{route}/edit"), &json!({"id":"custom"}).to_string()).await;
    assert_eq!(edited.status, 200, "{}", edited.body);
    let draft: Value = serde_json::from_str(&edited.body).unwrap();
    let original = get_over_tcp(s.server.addr(), "/api/scheduler/maps/work.json").await;
    let mut node = draft["content"].clone();
    node["auto_approved"] = json!(false);
    let rejected = post_json_over_tcp(s.server.addr(), &format!("{route}/save"), &json!({"id":"custom","revision":draft["revision"],"content":node.to_string(),"create":false}).to_string()).await;
    // A valid boolean that conflicts with the script target is a 409,
    // unlike malformed node JSON. Either way the original must stay intact.
    assert_eq!(rejected.status, 409, "{}", rejected.body);
    assert_eq!(serde_json::from_str::<Value>(&rejected.body).unwrap()["code"], "script-policy-invalid");
    assert_eq!(get_over_tcp(s.server.addr(), "/api/scheduler/maps/work.json").await.body, original.body);
    node["auto_approved"] = json!(true);
    let saved = post_json_over_tcp(s.server.addr(), &format!("{route}/save"), &json!({"id":"custom","revision":draft["revision"],"content":node.to_string(),"create":false}).to_string()).await;
    assert_eq!(saved.status, 200, "{}", saved.body);
    let read = get_over_tcp(s.server.addr(), "/api/scheduler/maps/work.json").await;
    let mut map: Value = serde_json::from_str(&read.body).unwrap();
    assert_eq!(map["nodes"]["custom"]["auto_approved"], true);
    map["nodes"]["custom"]["auto_approved"] = json!(false);
    fs::write(s.config.scheduler.map_directory.join("work.json"), map.to_string()).unwrap();
    let calls = s.herdr.calls();
    for suffix in ["preflight", "launch-preview"] {
        let response = post_json_over_tcp(s.server.addr(), &format!("/api/scheduler/maps/work.json/{suffix}"), &json!({"managerTaskId":s.manager_task,"zone":s.zone,"userInput":""}).to_string()).await;
        assert_eq!(response.status, 400, "{}", response.body);
        assert!(serde_json::from_str::<Value>(&response.body).unwrap()["issues"].as_array().unwrap().iter().any(|issue| issue["code"] == "script-policy-invalid"));
    }
    assert_eq!(s.herdr.calls(), calls);
}

async fn bind(s: &Scenario, source: &str, outputs: Value) {
    let directory = s.config.scheduler.bot_directory.parent().unwrap().join("scripts").join("user");
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join("helper.ts"), "export const suffix: string = ' / imported';\n").unwrap();
    fs::write(directory.join("custom.ts"), source).unwrap();
    let saved = post_json_over_tcp(s.server.addr(), "/api/scheduler/bots/save", &json!({"id":"user-script","revision":null,"content":json!({"name":"User script","when":"","description":"","input_rule":"","output_rule":"","script":"user/custom.ts"}).to_string()}).to_string()).await;
    assert_eq!(saved.status, 200, "{}", saved.body);
    fs::write(s.config.scheduler.map_directory.join("work.json"), json!({"title":"User TS","description":"","nodes":{
        "custom":{"title":"Run user code","bot_id":"user-script","input":"literal input 第二行","zone":"node","blocked_by":[],"output_rule":outputs}
    }}).to_string()).unwrap();
}

async fn ended(s: &Scenario, run: &Value) -> Value { ended_count(s, run, 1).await }

async fn ended_count(s: &Scenario, run: &Value, count: usize) -> Value {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    loop {
        let response = get_over_tcp(s.server.addr(), &format!("/api/workflow/runs/{}", run["id"].as_str().unwrap())).await;
        assert_eq!(response.status, 200, "{}", response.body);
        let detail: Value = serde_json::from_str(&response.body).unwrap();
        if detail["reports"].as_array().unwrap().len() == count {
            assert!(common::wait_until(Duration::from_secs(5), || {
                use std::os::windows::fs::OpenOptionsExt;
                s.herdr.calls().iter().any(|call| call["kind"] == "agent_prompt" && call["text"].as_str().is_some_and(|text| text.contains(detail["reports"][count - 1]["id"].as_str().unwrap())))
                    && fs::OpenOptions::new().read(true).write(true).share_mode(0).open(s.herdr.executable()).is_ok()
            }).await, "notification process must exit before fixture cleanup");
            return detail;
        }
        assert!(tokio::time::Instant::now() < deadline, "Bun result did not arrive: {detail}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn typescript_configured_proxy_delivers_real_workflow_artifact() {
    const PATH: &str = "/api/workflow/proxy-fixture/artifact";
    const ARTIFACT: &str = "workflow material from the owned proxy\n";
    let proxy = TestServer::start_app(axum::Router::new().route(
        PATH,
        axum::routing::get(|| async { ARTIFACT }),
    )).await;
    let proxy_url = format!("http://{}", proxy.addr());
    let s = Scenario::with_settings(5400, Some(proxy_url.clone())).await;
    let target = format!("http://{}{PATH}", s.server.addr());
    let direct = get_over_tcp(s.server.addr(), PATH).await;
    assert_eq!(direct.status, 404, "{}", direct.body);

    let source = format!(r#"import {{join}} from 'node:path';
export default async function(context) {{
    const proxy = context.proxy == null ? false : {{url: context.proxy, respectNoProxy: false}};
    if (proxy && proxy.url !== {proxy}) throw new Error('refusing an unexpected proxy destination');
    const response = await fetch({target}, {{proxy, redirect: 'error', signal: AbortSignal.timeout(2000)}});
    if (!response.ok) throw new Error('artifact unavailable: ' + response.status);
    const path = join(context.zone, 'downloaded-artifact.txt');
    await Bun.write(path, await response.arrayBuffer());
    return {{status:'success', outputs:[{{id:'result',path}}]}};
}}"#, proxy = json!(proxy_url), target = json!(target));
    bind(&s, &source, json!([{"id":"result"}])).await;
    let run = s.start("typescript-proxy-manager").await;
    s.dispatch("typescript-proxy-manager", &["custom"]).await;
    let result = ended(&s, &run).await;
    assert_eq!(result["run"]["nodes"]["custom"]["execution"]["lifecycle"]["status"], "succeeded", "{result}");
    let output = &result["reports"][0]["outputs"][0];
    assert_eq!(output["id"], "result");
    assert_eq!(fs::read(output["path"].as_str().unwrap()).unwrap(), ARTIFACT.as_bytes());
}

#[tokio::test]
async fn typescript_dynamic_zone_uses_selected_root_without_chat_or_binding_mutation() {
    let s = Scenario::new().await;
    bind(&s, r#"import {join, resolve} from 'node:path';
export default async function(context) {
    if (process.cwd() !== resolve(context.zone)) throw new Error('wrong dynamic cwd');
    const path = join(context.zone, 'dynamic.txt');
    await Bun.write(path, 'dynamic execution');
    return {status:'success', outputs:[{id:'result',path}]};
}"#, json!([{"id":"result"}])).await;
    let path = s.config.scheduler.map_directory.join("work.json");
    let mut map: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    map["nodes"]["custom"]["zone"] = json!({"type":"dynamic"});
    fs::write(path, map.to_string()).unwrap();
    let run = s.start("typescript-dynamic-manager").await;
    let root = s.data.path().join("dynamic-script-root");
    fs::create_dir(&root).unwrap();
    let registration = post_json_over_tcp(s.server.addr(), "/api/zones", &json!({"id":"script-root","path":root}).to_string()).await;
    assert_eq!(registration.status, 200, "{}", registration.body);
    let response = s.agent("typescript-dynamic-manager", "/api/workflow/manager/dispatch", json!({"nodes":["custom"],"zoneIds":{"custom":"script-root"}})).await;
    assert_eq!(response.status, 200, "{}", response.body);
    let result = ended(&s, &run).await;
    let execution = &result["run"]["nodes"]["custom"]["execution"];
    assert_eq!(execution["zoneId"], "script-root");
    assert_eq!(execution["zone"], json!(root));
    assert_eq!(execution["lifecycle"]["status"], "succeeded");
    assert!(execution.get("chat").is_none());
    assert!(result["run"]["zoneBindings"].get("script-root").is_none());
    assert_eq!(fs::read_to_string(root.join("dynamic.txt")).unwrap(), "dynamic execution");
    assert!(!s.data.path().join("node-zone/dynamic.txt").exists());
}

fn registration_fixture_git(root: &std::path::Path, args: &[&str]) -> String {
    let mut command = std::process::Command::new("git");
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().to_ascii_uppercase().starts_with("GIT_") {
            command.env_remove(name);
        }
    }
    let output = command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", root.join(".fixture-gitconfig"))
        .env("GIT_ALLOW_PROTOCOL", "file")
        .env("GIT_TERMINAL_PROMPT", "0")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .expect("run fixture Git");
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

#[tokio::test]
async fn typescript_register_zone_uses_bound_service_origin() {
    let s = Scenario::new().await;
    let addr = s.server.addr();
    assert_ne!(addr, s.config.listen_addr.parse::<std::net::SocketAddr>().unwrap());
    assert_ne!(addr.port(), 18787);
    let origin = format!("http://{addr}");

    let source = s.data.path().join("shallow-source");
    let parent = s.data.path().join("local-checkouts");
    fs::create_dir(&source).unwrap();
    fs::create_dir(&parent).unwrap();
    registration_fixture_git(&source, &["init", "--quiet", "--template="]);
    for message in ["base", "shallow tip"] {
        registration_fixture_git(&source, &[
            "-c", "user.name=register-zone test", "-c", "user.email=zone@example.test",
            "-c", "commit.gpgSign=false", "commit", "--quiet", "--allow-empty", "-m", message,
        ]);
    }
    let source_url = format!("file:///{}", source.to_str().unwrap().replace('\\', "/")
        .replace('%', "%25").replace(' ', "%20").replace('#', "%23").replace('?', "%3F"));
    let repo = "local-shallow";
    let checkout = parent.join(repo);
    registration_fixture_git(&parent, &["clone", "--quiet", "--template=", "--depth=1", "--", &source_url, repo]);
    let zone_id = "fixture-owner/local-shallow";
    // Set inert identity metadata after the file-only clone; no GitHub operation is run.
    let ssh_url = "git@github.com:fixture-owner/local-shallow.git";
    registration_fixture_git(&checkout, &["remote", "set-url", "origin", ssh_url]);
    let head = registration_fixture_git(&source, &["rev-parse", "HEAD"]);
    fs::write(s.data.path().join("cloned_repository.json"), json!({
        "owner": "fixture-owner", "repo": repo, "repository_id": zone_id, "ssh_url": ssh_url,
        "parent_directory": parent, "repository_directory": checkout, "head_commit": head,
        "checks": {"git_exit_code": 0, "origin_matches": true, "path_matches": true, "is_shallow": true}
    }).to_string()).unwrap();

    // Leave the shipped module untouched. Forward real requests only to the
    // owned server so a regression cannot write to a different local service.
    let probe = format!(r#"
const origin = {};
export default async function(context) {{
    if (context.serviceUrl !== origin) throw new Error('wrong service origin: ' + context.serviceUrl);
    const methods = [];
    const fetch = globalThis.fetch;
    globalThis.fetch = (url, options) => {{
        if (url !== origin + '/api/zones') throw new Error('unexpected zone destination: ' + url);
        methods.push(options.method);
        return fetch(url, options);
    }};
    try {{
        const {{default: registerZone}} = await import('./register-zone.ts');
        const result = await registerZone(context);
        if (result.status === 'success' && methods.join(',') !== 'GET,POST,GET') {{
            throw new Error('unexpected zone requests: ' + methods.join(','));
        }}
        return result;
    }} finally {{
        globalThis.fetch = fetch;
    }}
}}
"#, json!(origin));
    fs::write(s.data.path().join("scripts/register-zone-probe.ts"), probe).unwrap();
    let saved = post_json_over_tcp(addr, "/api/scheduler/bots/save", &json!({
        "id": "register-zone", "revision": null,
        "content": json!({"name":"Register zone","when":"","description":"","input_rule":"","output_rule":"","script":"register-zone-probe.ts"}).to_string()
    }).to_string()).await;
    assert_eq!(saved.status, 200, "{}", saved.body);
    fs::write(s.config.scheduler.map_directory.join("work.json"), json!({
        "title":"Register a local checkout", "description":"", "nodes":{
            "register": {"title":"Register", "bot_id":"register-zone", "input":"", "zone":"node", "blocked_by":[],
                "input_rule":[{"id":"cloned_repository","type":"file","zone_id":"manager","path":"cloned_repository.json"}],
                "output_rule":[{"id":"registered_zone"}]}
        }
    }).to_string()).unwrap();

    let before = get_over_tcp(addr, "/api/zones").await;
    assert_eq!(before.status, 200, "{}", before.body);
    let before: Value = serde_json::from_str(&before.body).unwrap();
    assert!(!before["zones"].as_array().unwrap().iter().any(|zone| zone["id"] == zone_id));
    let run = s.start("typescript-register-manager").await;
    s.dispatch("typescript-register-manager", &["register"]).await;
    let result = ended(&s, &run).await;
    assert_eq!(result["run"]["nodes"]["register"]["execution"]["lifecycle"]["status"], "succeeded", "{result}");
    let report = &result["reports"][0];
    assert_eq!(report["source"], json!({"kind":"typescript","script":"register-zone-probe.ts"}));
    assert_eq!(report["outputs"][0]["id"], "registered_zone");
    let material: Value = serde_json::from_slice(&fs::read(report["outputs"][0]["path"].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(material["service_url"], origin);
    assert_eq!(material["zone_id"], zone_id);
    assert_eq!(material["head_commit"], head);
    assert_eq!(material["checks"], json!({"repository_verified":true,"post_status":200,"read_back_matches":true}));
    let response = get_over_tcp(addr, "/api/zones").await;
    assert_eq!(response.status, 200, "{}", response.body);
    let registry: Value = serde_json::from_str(&response.body).unwrap();
    let binding = registry["zones"].as_array().unwrap().iter().find(|zone| zone["id"] == zone_id).unwrap();
    assert!(common::same_path(std::path::Path::new(binding["path"].as_str().unwrap()), &checkout), "{binding}");
    assert_eq!(&material["binding"], binding);
}

#[tokio::test]
async fn typescript_user_file_imports_writes_and_hands_off_without_rebuilding_backend() {
    let s = Scenario::new().await;
    bind(&s, r#"import { join, resolve } from 'node:path';
import { suffix } from './helper.ts';
export default async function(context: {zone: string, input: string}) {
    if (process.cwd() !== resolve(context.zone)) throw new Error('wrong execution working directory');
    if (JSON.stringify(context).includes('MANAGER-USER-SECRET') || ['userInput', 'mapInput', 'runInput'].some(key => Object.hasOwn(context, key))) throw new Error('Run background must not enter the script context');
    console.log('ordinary script log, not a result');
    process.stdout.write('another ordinary log\n');
    const path = join(context.zone, 'custom output.txt');
    await Bun.write(path, context.input + suffix);
    return {status:'success',outputs:[{id:'result',path}]};
}"#, json!([{"id":"result"}])).await;
    let map_path = s.config.scheduler.map_directory.join("work.json");
    let mut map: Value = serde_json::from_slice(&fs::read(&map_path).unwrap()).unwrap();
    map["nodes"]["consume"] = json!({"title":"Read result","bot_id":"worker","input":"Read the delivered file","zone":"node","blocked_by":["custom"],"input_rule":[{"id":"result","type":"node","source_node_ref":"custom","node_output_ref":"result"}],"output_rule":[]});
    fs::write(&map_path, map.to_string()).unwrap();
    let run = s.start("typescript-manager").await;
    let calls = s.herdr.calls();
    s.dispatch("typescript-manager", &["custom"]).await;
    let result = ended(&s, &run).await;
    assert!(result["run"]["finished"].is_null());
    assert_eq!(result["run"]["nodes"]["consume"]["status"], "pending");
    let later = s.herdr.calls();
    let later = &later[calls.len()..];
    assert_eq!(later.iter().filter(|call| call["kind"] == "agent_prompt").count(), 1, "the result notifies its manager once");
    assert!(!later.iter().any(|call| matches!(call["kind"].as_str(), Some("tab_create" | "agent_start" | "tab_close"))), "script execution must not create or close a Chat");
    let node = &result["run"]["nodes"]["custom"];
    assert_eq!(node["execution"]["kind"], "typescript");
    assert_eq!(node["execution"]["script"], "user/custom.ts");
    assert!(node["execution"].get("chat").is_none());
    assert_eq!(node["execution"]["lifecycle"]["status"], "succeeded");
    assert_eq!(node["status"], "running");
    // P26/P27: success is the independent criterion, not dispatch or report
    // presence. A host that only reports success must fail this assertion.
    assert_eq!(node["execution"]["autoApproved"], true);
    assert_eq!(node["execution"]["approved"], true);
    assert_eq!(node["execution"]["approvalSource"], "auto");
    for key in ["taskId", "agent", "chat"] { assert!(node["execution"].get(key).is_none(), "{key}"); }
    let report = &result["reports"][0];
    assert_eq!(report["canComplete"], true);
    assert_eq!(report["source"], json!({"kind":"typescript","script":"user/custom.ts"}));
    assert_eq!(fs::read_to_string(report["outputs"][0]["path"].as_str().unwrap()).unwrap(), "literal input 第二行 / imported");
    let completed = s.agent("typescript-manager", "/api/workflow/manager/complete", json!({"nodeId":"custom","reason":"Read actual delivered file"})).await;
    assert_eq!(completed.status, 200, "{}", completed.body);
    let completed: Value = serde_json::from_str(&completed.body).unwrap();
    assert_eq!(completed["snapshot"]["nodes"]["custom"]["status"], "completed");
    assert_eq!(completed["snapshot"]["nodes"]["consume"]["status"], "pending");
    s.herdr.set_behavior(json!({"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":"script-consumer"},"native_cwd":s.data.path().join("node-zone")}));
    let downstream = s.dispatch("typescript-manager", &["consume"]).await;
    assert_eq!(downstream["snapshot"]["nodes"]["consume"]["status"], "running");
    assert_eq!(downstream["snapshot"]["nodes"]["consume"]["execution"]["inputs"], report["outputs"]);
    println!("P26/P27 run={} execution={} report={} explicitComplete={}", run["id"], node["execution"], report, completed["snapshot"]["nodes"]["custom"]["status"]);
}

#[tokio::test]
async fn typescript_status_and_actual_declared_files_control_success() {
    let cases = [
        ("minimal", "return {status:'success'}", false, true),
        ("failure", "return {status:'failure'}", false, false),
        ("missing-status", "return {}", false, false),
        ("wrong-status", "return {status:true}", false, false),
        ("no-result", "process.exit(0)", false, false),
        ("nonzero", "process.exit(7)", false, false),
        ("success-nonzero", "const exit=process.exit; process.exit=()=>exit(7); return {status:'success'}", false, false),
        ("null-result", "return null", false, false),
        ("invalid-outputs", "return {status:'success',outputs:{}}", false, false),
        ("unknown-result-field", "return {status:'success',invented:true}", false, false),
        ("invalid-file-shape", "return {status:'success',outputs:[{id:'result'}]}", true, false),
        ("unreadable", "return {status:'success',outputs:[{id:'result',path:context.zone+'/locked.txt'}]}", true, false),
        ("exception", "console.error('failure stderr'); throw new Error('user failure')", false, false),
        ("missing-binding", "return {status:'success'}", true, false),
        ("missing-file", "return {status:'success',outputs:[{id:'result',path:context.zone+'/absent.txt'}]}", true, false),
        ("directory", "return {status:'success',outputs:[{id:'result',path:context.zone}]}", true, false),
        ("relative", "return {status:'success',outputs:[{id:'result',path:'actual.txt'}]}", true, false),
        ("undeclared", "return {status:'success',outputs:[{id:'other',path}]}", true, false),
        ("duplicate", "return {status:'success',outputs:[{id:'result',path},{id:'result',path}]}", true, false),
        ("partial", "return {status:'failure',outputs:[{id:'result',path}]}", true, false),
    ];
    for (name, body, needs_output, success) in cases {
        let s = Scenario::new().await;
        let source = format!("import {{join}} from 'node:path'; export default async function(context) {{ const path=join(context.zone,'actual.txt'); await Bun.write(path,'real partial effect'); {body}; }}");
        bind(&s, &source, if needs_output { json!([{"id":"result"}]) } else { json!([]) }).await;
        let run = s.start("typescript-manager").await;
        // Real Windows sharing denial leaves validation itself in the path.
        use std::os::windows::fs::OpenOptionsExt;
        let locked = (name == "unreadable").then(|| fs::OpenOptions::new().create(true).write(true).share_mode(0).open(s.data.path().join("node-zone/locked.txt")).unwrap());
        s.dispatch("typescript-manager", &["custom"]).await;
        let result = ended(&s, &run).await;
        drop(locked);
        let node = &result["run"]["nodes"]["custom"];
        assert_eq!(node["execution"]["approved"], success, "{name}: {result}");
        assert_eq!(node["execution"]["approvalSource"], if success { json!("auto") } else { Value::Null }, "{name}: {result}");
        assert_eq!(node["status"], "running", "{name}: {result}");
        assert!(node["execution"].get("chat").is_none());
        assert_eq!(node["execution"]["lifecycle"]["status"], if success { "succeeded" } else { "failed" }, "{name}: {result}");
        assert_eq!(result["reports"][0]["canComplete"], success, "{name}: {result}");
        assert_eq!(fs::read_to_string(s.data.path().join("node-zone/actual.txt")).unwrap(), "real partial effect", "failure must not roll back: {name}");
        println!("P26 case={name} run={} execution={} report={}", run["id"], node["execution"], result["reports"][0]);
        if name == "exception" {
            let failure = &node["execution"]["lifecycle"]["failure"];
            assert_eq!(failure["code"], "script-process-failed");
            assert!(failure["logs"].as_str().unwrap().contains("failure stderr\n"));
            let response = s.agent("typescript-manager", "/api/workflow/manager/script-output", json!({})).await;
            assert_eq!(response.status, 200, "{}", response.body);
            let snapshot: Value = serde_json::from_str(&response.body).unwrap();
            assert_eq!(snapshot["nodes"][0]["status"], "failed");
            assert!(snapshot["nodes"][0]["lastOutputAt"].is_u64());
        }
        if name == "partial" {
            let outputs = result["reports"][0]["outputs"].as_array().unwrap();
            assert_eq!(outputs[0]["id"], "result");
            assert_eq!(fs::read_to_string(outputs[0]["path"].as_str().unwrap()).unwrap(), "real partial effect");
        }
    }
}
