//! P54 / S5 + S6: observe module evaluation before any HTTP request, then
//! actual child processes launched by the independently authored host.
use super::*;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows_sys::Win32::{Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT}, System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject}};

const HOST: &str = r#"
import {appendFileSync} from 'node:fs';
import {execFileSync} from 'node:child_process';
import {basename} from 'node:path';
const name = basename(import.meta.filename);
let calls: number = 0;
appendFileSync('loads', `${name} ${process.pid}\n`);
export default {
    launch({harness, cwd}, config) {
        execFileSync(process.execPath, ['-e', `require('node:fs').appendFileSync('effects', process.argv[1] + '\\n')`,
            `${name} ${process.pid} ${++calls} ${config.mode} ${harness}`], {cwd});
        return {effect: 'started'};
    }
};
"#;

fn configure_host(root: &Path, selection: &str) {
    fs::write(root.join("pi-argonauts.toml"), format!(r#"
        core.server.listen_addr = '127.0.0.1:0'
        mdns.enabled = false
        operations.start = {{script='unused.bat', working_directory='.'}}
        operations.stop = {{script='unused.bat', working_directory='.'}}
        [core.agent_host]
        {selection}
    "#)).unwrap();
}

fn loaded(root: &Path, name: &str) -> (u32, OwnedHandle) {
    let log = fs::read_to_string(root.join("loads")).expect("host loaded before listening");
    let pid = log.lines().last().unwrap().strip_prefix(name).unwrap().trim().parse().unwrap();
    let raw = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    assert!(!raw.is_null());
    let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
    assert_eq!(unsafe { WaitForSingleObject(handle.as_raw_handle(), 0) }, WAIT_TIMEOUT);
    (pid, handle)
}

fn stop(panel: Panel, worker: OwnedHandle) -> String {
    let log = panel.finish();
    assert_eq!(unsafe { WaitForSingleObject(worker.as_raw_handle(), 8000) }, WAIT_OBJECT_0);
    log
}

async fn prepare(panel: &Panel, root: &Path) -> Value {
    let dock = root.join("dock");
    fs::create_dir(&dock).unwrap();
    body(post_json_over_tcp(panel.addr, "/api/docks", &json!({"id":"owned", "path":dock}).to_string()).await);
    save(panel).await
}

async fn start_agent(panel: &Panel, task: &Value) -> String {
    let preview = body(post_json_over_tcp(panel.addr, "/api/agents/preview",
        &json!({"dock":"owned", "taskId":task["id"]}).to_string()).await);
    let response = post_json_over_tcp(panel.addr, "/api/agents", &json!({
        "dock":"owned", "taskId":task["id"], "agentNo":preview["agentNo"], "sendInitialMessage":false
    }).to_string()).await;
    assert_eq!(response.status, 202, "{}", response.body);
    let accepted: Value = serde_json::from_str(&response.body).unwrap();
    format!("/api/agents/{}", accepted["launchId"].as_str().unwrap())
}

// S2/S5/S6: P56 permits three replacements, never a retry of a launch.
// Terminate only after the external effect and before the host can reply.
// Counting both loads and effects catches a fresh budget per successful boot.
#[tokio::test]
async fn p56_interrupted_launch_is_not_replayed_and_rebuilds_are_bounded() {
    let dir = TempDir::new("worker budget");
    let root = dir.path();
    fs::write(root.join("fault.mts"), r#"
        import {appendFileSync} from 'node:fs';
        appendFileSync('loads', `fault.mts ${process.pid}\n`);
        export default { launch({title}) {
            appendFileSync('effects', `${title}\n`);
            return new Promise(() => {});
        }};
    "#).unwrap();
    configure_host(root, "active='own'\nimplementations.own.entry='fault.mts'");
    let panel = Panel::start_backend(root);
    let task = prepare(&panel, root).await;
    for attempt in 1..=6 {
        let path = start_agent(&panel, &task).await;
        if attempt <= 4 {
            assert!(common::wait_until(Duration::from_secs(4), || {
                fs::read_to_string(root.join("effects")).is_ok_and(|s| s.lines().count() == attempt)
            }).await, "missing new explicit launch {attempt}");
            let (pid, worker) = loaded(root, "fault.mts");
            terminate(pid);
            assert_eq!(unsafe { WaitForSingleObject(worker.as_raw_handle(), 8000) }, WAIT_OBJECT_0);
        }
        let view = stage(&panel, &path, "failed").await;
        if attempt <= 4 {
            assert_eq!(view["harnessStartOutcome"], "unknown", "{view}");
        } else {
            assert_eq!(view["harnessStartOutcome"], "not_started", "{view}");
            assert!(view["failure"].to_string().contains("重建预算已耗尽"), "{view}");
        }
    }
    let log = panel.finish();
    assert!(log.contains("重建预算已耗尽"));
    assert_eq!(fs::read_to_string(root.join("loads")).unwrap().lines().count(), 4);
    let effects = fs::read_to_string(root.join("effects")).unwrap();
    assert_eq!(effects.lines().count(), 4);
    assert_eq!(effects.lines().collect::<std::collections::HashSet<_>>().len(), 4);
}

fn terminate(pid: u32) {
    use windows_sys::Win32::System::Threading::{PROCESS_TERMINATE, TerminateProcess};
    let raw = unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, 0, pid) };
    assert!(!raw.is_null());
    let child = unsafe { OwnedHandle::from_raw_handle(raw) };
    assert_ne!(unsafe { TerminateProcess(child.as_raw_handle(), 0) }, 0);
    assert_eq!(unsafe { WaitForSingleObject(child.as_raw_handle(), 8000) }, WAIT_OBJECT_0);
}

async fn launch(panel: &Panel, task: &Value) {
    let path = start_agent(panel, task).await;
    let view = stage(panel, &path, "initializing").await;
    assert_eq!(view["harnessStartOutcome"], "started");
}

async fn stage(panel: &Panel, path: &str, expected: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let view = body(get_over_tcp(panel.addr, path).await);
        if view["stage"] == expected { return view; }
        assert!(view["stage"] == "starting" && Instant::now() < deadline, "{view}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

// S2/S3/S5/S6: P57. Two overlapping Resume operations release their
// admissions only after the original Worker is gone. A Worker-local map or
// one last target would lose one of these independently owned destinations.
const TARGET_HOST: &str = r#"
import { appendFileSync, readFileSync, writeFileSync, existsSync } from 'node:fs';
import { launchInTerminal } from './sdk.mjs';
appendFileSync('loads', 'own.mts ' + process.pid + '\n');
export default {
    async launch(request, config, bind) {
        const id = request.args.at(-1);
        const target = {id, private: [config.marker, {owner:process.pid}]};
        writeFileSync('slot-' + id, JSON.stringify(target));
        if (id === 'staged') {
            writeFileSync('start', request.env.PI_ARGONAUTS_LAUNCH_ID);
            await bind({target});
            while (!existsSync('foreground')) await new Promise(r => setTimeout(r, 10));
            await bind({pid:Number(readFileSync('foreground')), allowDescendants:true});
            return new Promise(() => {});
        }
        return {...launchInTerminal(request, process.execPath, ['observer.mjs', id]), target};
    },
    focus(target, config, {pid}) {
        const {id} = target;
        if (target.private[0] !== config.marker || target.private[1].owner === process.pid ||
            JSON.stringify(target) !== readFileSync('slot-' + id, 'utf8') ||
            (id === 'staged' ? Number(readFileSync('foreground')) : JSON.parse(readFileSync('owned-' + id)).pid) !== pid) return false;
        appendFileSync('focus', id + ' ' + pid + '\n');
        if (existsSync('interrupt-' + id)) return new Promise(() => {});
        return true;
    }
};
"#;

fn targets(root: &Path) -> Panel { targets_with(root, TARGET_HOST) }

fn targets_with(root: &Path, source: &str) -> Panel {
    fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("../agent-host/sdk.mjs"), root.join("sdk.mjs")).unwrap();
    fs::write(root.join("own.mts"), source).unwrap();
    fs::write(root.join("observer.mjs"), r#"
        import { writeFileSync, renameSync } from 'node:fs';
        const path = 'owned-' + process.argv[2];
        writeFileSync(path + '.tmp', JSON.stringify({pid:process.pid, launchId:process.env.PI_ARGONAUTS_LAUNCH_ID,
            cwd:process.cwd(), harness:'omp'}));
        renameSync(path + '.tmp', path);
        setTimeout(() => process.exit(1), 30000);
    "#).unwrap();
    configure_host(root, "active='own'\nimplementations.own={entry='own.mts',config={marker='PRIVATE-SLOT'}}");
    Panel::start_backend(root)
}

struct Native { handle: OwnedHandle, report: Value }

impl Native {
    async fn observe(root: &Path, id: &str) -> Self {
        use windows_sys::Win32::System::Threading::PROCESS_TERMINATE;
        let path = root.join(format!("owned-{id}"));
        assert!(common::wait_until(Duration::from_secs(5), || path.exists()).await, "{id} did not start");
        let report: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        let pid = report["pid"].as_u64().unwrap() as u32;
        let raw = unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, 0, pid) };
        assert!(!raw.is_null());
        Self { handle: unsafe { OwnedHandle::from_raw_handle(raw) }, report }
    }

    async fn admit(&self, addr: SocketAddr, id: &str) -> common::AgentCredentials {
        let response = post_json_over_tcp(addr, "/api/sessions/events", &json!({
            "kind":"launch_identity","sessionId":id,"data":self.report,
        }).to_string()).await;
        assert_eq!(response.status, 200, "{}", response.body);
        common::register_launch(addr, id, &self.report).await
    }
}

impl Drop for Native {
    fn drop(&mut self) {
        use windows_sys::Win32::System::Threading::TerminateProcess;
        let raw = self.handle.as_raw_handle();
        if unsafe { WaitForSingleObject(raw, 0) } == WAIT_TIMEOUT {
            assert_ne!(unsafe { TerminateProcess(raw, 0) }, 0);
        }
        assert_eq!(unsafe { WaitForSingleObject(raw, 8000) }, WAIT_OBJECT_0);
    }
}

async fn resume(panel: &Panel, root: &Path, id: &str) -> tokio::task::JoinHandle<HttpResponse> {
    let addr = panel.addr;
    let agent = common::AgentCredentials::register(addr, id, json!({"harness":"omp", "cwd":root})).await;
    assert_eq!(agent.event(addr, "unregister", None).await.status, 200);
    let selection = agent.selection(id, "omp").to_string();
    tokio::spawn(async move { post_json_over_tcp(addr, "/api/agents/resume", &selection).await })
}

// P56: if a host binds only at return, its lost launch reply prevents
// admission. Killing the rebuilt Worker inside focus must not repeat either
// operation, or invalidate the independently admitted descendant.
#[tokio::test]
async fn p56_staged_launch_and_interrupted_focus_keep_the_admitted_descendant() {
    let dir = TempDir::new("staged receipt");
    let root = dir.path();
    let panel = targets(root);
    let (pid, worker) = loaded(root, "own.mts");
    fs::write(root.join("interrupt-staged"), "").unwrap();
    let result = resume(&panel, root, "staged").await;
    assert!(common::wait_until(Duration::from_secs(5), || root.join("start").exists()).await);
    let mut foreground = Command::new("node").current_dir(root)
        .env("PI_ARGONAUTS_LAUNCH_ID", fs::read_to_string(root.join("start")).unwrap())
        .args(["-e", "require('child_process').spawn(process.execPath, ['observer.mjs', 'staged'])"]).spawn().unwrap();
    let native = Native::observe(root, "staged").await;
    fs::write(root.join("fg.tmp"), foreground.id().to_string()).unwrap();
    fs::rename(root.join("fg.tmp"), root.join("foreground")).unwrap();
    let admission = tokio::time::timeout(Duration::from_secs(4), native.admit(panel.addr, "staged")).await
        .expect("early ownership proof must allow admission before launch returns");
    terminate(pid);
    assert_eq!(unsafe { WaitForSingleObject(worker.as_raw_handle(), 8000) }, WAIT_OBJECT_0);
    assert!(common::wait_until(Duration::from_secs(5), || root.join("focus").exists()).await);
    let (pid, _) = loaded(root, "own.mts");
    terminate(pid);
    let view: Value = serde_json::from_str(&result.await.unwrap().body).unwrap();
    assert_eq!(view["stage"], "focus", "{view}");
    assert_eq!(view["harnessStartOutcome"], "started");
    assert_eq!(admission.event(panel.addr, "heartbeat", None).await.status, 200);
    let other = resume(&panel, root, "other").await;
    let next = Native::observe(root, "other").await;
    let (pid, _) = loaded(root, "own.mts");
    terminate(pid);
    next.admit(panel.addr, "other").await;
    assert_eq!(body(other.await.unwrap())["stage"], "focused");
    assert_eq!(fs::read_to_string(root.join("focus")).unwrap(),
        format!("staged {}\nother {}\n", foreground.id(), next.report["pid"]));
    let (_, worker) = loaded(root, "own.mts");
    stop(panel, worker);
    drop(native);
    foreground.wait().unwrap();
}

// A host can retain a private close target without offering focus. Its
// presence must not turn an independently confirmed Resume into a failure.
#[tokio::test]
async fn p57_close_only_target_does_not_require_focus_after_rebuild() {
    let dir = TempDir::new("no focus capability");
    let root = dir.path();
    let panel = targets_with(root, &TARGET_HOST.replace("focus(target, config, {pid})", "close(target, config, {pid})"));
    let (pid, _) = loaded(root, "own.mts");
    let result = resume(&panel, root, "nofocus").await;
    let native = Native::observe(root, "nofocus").await;
    terminate(pid);
    native.admit(panel.addr, "nofocus").await;
    let restored = body(result.await.unwrap());
    assert_eq!(restored["outcome"], "restored");
    assert_eq!(restored["stage"], "confirmed");
    assert!(!root.join("focus").exists());
    panel.finish();
}

// S2/S3/S6: a still-live process and identical on-disk history must not
// authorize a previous registration, restore a port or retarget a new Resume.
#[tokio::test]
async fn p58_restart_requires_fresh_admission_and_a_new_resume_target() {
    let dir = TempDir::new("fresh backend");
    let root = dir.path();
    let panel = targets(root);
    let (pid, _) = loaded(root, "own.mts");
    let result = resume(&panel, root, "saved").await;
    let native = Native::observe(root, "saved").await;
    let port = common::reserve_high_loopback();
    let identity = json!({"sessionId":"saved", "kind":"launch_identity", "data":native.report});
    let event = "/api/sessions/events";
    assert_eq!(post_json_over_tcp(panel.addr, event, &identity.to_string()).await.status, 200);
    let old = common::AgentCredentials::register(panel.addr, "saved", json!({"harness":"omp", "cwd":root,
        "pid":native.report["pid"], "inputPort":port.local_addr().unwrap().port(), "launch":{"launchId":native.report["launchId"]}})).await;
    terminate(pid);
    assert_eq!(old.event(panel.addr, "heartbeat", None).await.status, 200);
    assert_eq!(body(result.await.unwrap())["stage"], "focused");
    assert_eq!(snapshot(&panel).await["sessions"][0]["deliverable"], true);
    let history = body(get_over_tcp(panel.addr, "/api/agents/history").await);
    let (_, worker) = loaded(root, "own.mts");
    stop(panel, worker);
    let panel = Panel::start_backend(root);
    assert_eq!(unsafe { WaitForSingleObject(native.handle.as_raw_handle(), 0) }, WAIT_TIMEOUT);
    assert_eq!(snapshot(&panel).await["sessions"], json!([]));
    assert_eq!(old.event(panel.addr, "heartbeat", None).await.status, 401);
    assert_eq!(post_json_over_tcp(panel.addr, event, &identity.to_string()).await.status, 409);
    assert_eq!(body(get_over_tcp(panel.addr, "/api/agents/history").await), history);
    let fresh = common::AgentCredentials::register(panel.addr, "saved", json!({
        "harness":"omp", "cwd":root, "pid":native.report["pid"], "business":true
    })).await;
    assert!(fresh.token != old.token);
    assert_eq!(fresh.agent_id, old.agent_id);
    assert_eq!(snapshot(&panel).await["sessions"][0]["deliverable"], false);
    assert_eq!(body(get_over_tcp(panel.addr, "/api/chief").await)["current"], Value::Null);
    let qualify = json!({"agentId":fresh.agent_id}).to_string();
    assert_ne!(fresh.request(panel.addr, "POST", "/api/chief/qualify", Some(&qualify)).await.status, 200);
    assert_eq!(fresh.event(panel.addr, "unregister", None).await.status, 200);
    fs::remove_file(root.join("owned-saved")).unwrap();
    let addr = panel.addr;
    let selection = old.selection("saved", "omp").to_string();
    let result = tokio::spawn(async move { post_json_over_tcp(addr, "/api/agents/resume", &selection).await });
    let next = Native::observe(root, "saved").await;
    let (pid, _) = loaded(root, "own.mts");
    terminate(pid);
    let restored = next.admit(addr, "saved").await;
    assert!(restored.token != old.token && restored.token != fresh.token);
    assert_eq!(body(result.await.unwrap())["stage"], "focused");
    assert_eq!(fs::read_to_string(root.join("focus")).unwrap(),
        format!("saved {}\nsaved {}\n", native.report["pid"], next.report["pid"]));
    let (_, worker) = loaded(root, "own.mts");
    stop(panel, worker);
}

#[tokio::test]
async fn p57_rebuilt_host_focuses_each_live_resume_without_exposing_targets() {
    let dir = TempDir::new("two owned targets");
    let root = dir.path();
    let panel = targets(root);
    let (pid, worker) = loaded(root, "own.mts");
    let left = resume(&panel, root, "left").await;
    let right = resume(&panel, root, "right").await;
    let a = Native::observe(root, "left").await;
    let b = Native::observe(root, "right").await;
    terminate(pid);
    assert_eq!(unsafe { WaitForSingleObject(worker.as_raw_handle(), 8000) }, WAIT_OBJECT_0);
    for (id, native, result) in [("right", &b, right), ("left", &a, left)] {
        native.admit(panel.addr, id).await;
        let view = body(result.await.unwrap());
        assert_eq!(view["stage"], "focused", "{view}");
        assert_eq!(view["sessionId"], id);
        assert!(!view.to_string().contains("PRIVATE-SLOT"));
    }
    let (_, worker) = loaded(root, "own.mts");
    assert_eq!(fs::read_to_string(root.join("focus")).unwrap(),
        format!("right {}\nleft {}\n", b.report["pid"], a.report["pid"]));
    let history = body(get_over_tcp(panel.addr, "/api/agents/history").await);
    assert!(!history.to_string().contains("PRIVATE-SLOT"));
    assert!(!snapshot(&panel).await.to_string().contains("PRIVATE-SLOT"));
    stop(panel, worker);
}

// S5/S6: a launch-only host must get an interactive process with the original
// arguments. Its launch association alone must not authorize another live PID.
#[tokio::test]
async fn p51_launch_only_terminal_binds_the_actual_process_without_a_target() {
    let dir = TempDir::new("launch only SDK");
    let root = dir.path();
    fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("../agent-host/sdk.mjs"), root.join("sdk.mjs")).unwrap();
    fs::write(root.join("local.mts"), r#"
        import {defineAgentHost, launchInTerminal} from './sdk.mjs';
        import {writeFileSync} from 'node:fs';
        writeFileSync('loads', `local.mts ${process.pid}\n`);
        export default defineAgentHost({
            launch(request) {
                const keys: string[] = Object.keys(request).sort();
                if (keys.join() !== 'args,cwd,env,harness,title' || request.harness !== 'omp' || !request.title)
                    throw Error('unexpected launch');
                return launchInTerminal(request, process.execPath, ['../observe.mjs', '目录 "quoted" & %PATH%']);
            }
        });
    "#).unwrap();
    fs::write(root.join("observe.mjs"), r#"
        import {readFileSync, writeFileSync, renameSync} from 'node:fs';
        const report = pid => fetch(`http://${readFileSync('../endpoint', 'utf8')}/api/sessions/events`, {
            method: 'POST', headers: {'content-type':'application/json'},
            body: JSON.stringify({sessionId:'local-session',kind:'launch_identity',data:{
                harness:'omp', cwd:process.cwd(), pid, launchId:process.env.PI_ARGONAUTS_LAUNCH_ID,
            }}),
        }).then(response => response.status);
        const other = await report(process.ppid);
        const owner = await report(process.pid);
        writeFileSync('observed.tmp', JSON.stringify({pid:process.pid, other, owner, arg:process.argv[2],
            tty:process.stdin.isTTY && process.stdout.isTTY, extension:process.argv.includes(process.env.PI_ARGONAUTS_CONNECT_ARGO_ENTRYPOINT)}));
        renameSync('observed.tmp', 'observed');
        setTimeout(() => process.exit(1), 10000);
        process.stdin.resume();
    "#).unwrap();
    configure_host(root, "active='local'\nimplementations.local.entry='local.mts'");
    let panel = Panel::start_backend(root);
    let (_, worker) = loaded(root, "local.mts");
    fs::write(root.join("endpoint"), panel.addr.to_string()).unwrap();
    let task = prepare(&panel, root).await;
    launch(&panel, &task).await;
    let observed = root.join("dock/observed");
    let deadline = Instant::now() + Duration::from_secs(8);
    while !observed.exists() {
        assert!(Instant::now() < deadline, "terminal did not report its process");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let view: Value = serde_json::from_slice(&fs::read(observed).unwrap()).unwrap();
    let pid = view["pid"].as_u64().unwrap() as u32;
    terminate(pid);
    stop(panel, worker);
    assert_eq!(view["arg"], "目录 \"quoted\" & %PATH%");
    assert_eq!(view["tty"], true);
    assert_eq!(view["extension"], true);
    assert_eq!(view["other"], 409);
    assert_eq!(view["owner"], 200);
}

// S5/S6: the Windows OMP CLI supervises its interactive Bun child. A tool
// launched by that child inherits the same association but cannot claim it.
#[tokio::test]
async fn direct_accepts_the_supervised_omp_process_but_not_its_tool() {
    let dir = TempDir::new("owned Direct install");
    let root = dir.path();
    let package = root.join("node_modules/@oh-my-pi/pi-coding-agent");
    fs::create_dir_all(&package).unwrap();
    fs::write(package.join("package.json"), r#"{"bin":{"omp":"cli.mjs"}}"#).unwrap();
    fs::write(package.join("cli.mjs"), r#"
        import {readFileSync, writeFileSync, renameSync} from 'node:fs';
        const report = () => fetch(`http://${readFileSync('../endpoint','utf8')}/api/sessions/events`, {
            method:'POST', headers:{'content-type':'application/json'},
            body: JSON.stringify({sessionId:'owned-omp',kind:'launch_identity',data:{
                harness:'omp', cwd:process.cwd(), pid:process.pid, launchId:process.env.PI_ARGONAUTS_LAUNCH_ID,
            }}),
        }).then(r => r.status);
        const run = mode => Bun.spawn([process.execPath, import.meta.filename, mode], {
            stdin:'inherit', stdout:'inherit', stderr:'inherit',
        }).exited;
        if (process.argv[2] === 'tool') {
            writeFileSync('tool', String(await report()));
        } else if (process.argv[2] === 'interactive') {
            await run('tool');
            writeFileSync('owner', String(await report()));
        } else {
            await run('interactive');
            renameSync('owner', 'done');
        }
    "#).unwrap();
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    fs::write(root.join("pi-argonauts.toml"), format!(r#"
        core.server.listen_addr = '127.0.0.1:0'
        core.roots.project = '{}'
        mdns.enabled = false
        operations.start = {{script='unused.bat', working_directory='.'}}
        operations.stop = {{script='unused.bat', working_directory='.'}}
    "#, project.display())).unwrap();
    let path = std::env::var_os("PATH").unwrap();
    let paths = std::env::join_paths(std::iter::once(root.to_owned()).chain(std::env::split_paths(&path))).unwrap();
    let panel = Panel::spawn(command(root).env("PATH", paths).env("PI_CODING_AGENT_DIR", root.join("agent")));
    fs::write(root.join("endpoint"), panel.addr.to_string()).unwrap();
    let task = prepare(&panel, root).await;
    launch(&panel, &task).await;
    let done = root.join("dock/done");
    assert!(common::wait_until(Duration::from_secs(8), || done.exists()).await, "Direct did not launch the owned OMP CLI");
    panel.finish();
    assert_eq!(fs::read_to_string(root.join("dock/tool")).unwrap(), "409");
    assert_eq!(fs::read_to_string(done).unwrap(), "200");
}

// S5: a custom client can publish its own actual process without providing
// controls. A successful launch receipt by itself cannot prove this identity.
#[tokio::test]
async fn p50_built_js_client_can_bind_a_new_agent_process() {
    let dir = TempDir::new("SDK client");
    let root = dir.path();
    fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("../agent-host/sdk.mjs"), root.join("sdk.mjs")).unwrap();
    fs::write(root.join("package.json"), r#"{"type":"module"}"#).unwrap();
    fs::write(root.join("client.js"), r#"
        import {defineAgentHost, startedProcess} from './sdk.mjs';
        import {spawn} from 'node:child_process';
        import {writeFileSync} from 'node:fs';
        writeFileSync('loads', `client.js ${process.pid}\n`);
        export default defineAgentHost({
            launch({args, cwd, env}) {
                const child = spawn(process.execPath, ['../native.mjs', ...args], {
                    env: {...process.env, ...env}, cwd, stdio: 'ignore', windowsHide: true,
                });
                return startedProcess(child.pid);
            }
        });
    "#).unwrap();
    fs::write(root.join("native.mjs"), r#"
        import {readFileSync, writeFileSync, renameSync} from 'node:fs';
        const response = await fetch(`http://${readFileSync('../endpoint', 'utf8')}/api/sessions/events`, {
            method: 'POST', headers: {'content-type':'application/json'},
            body: JSON.stringify({sessionId:'from-client',kind:'launch_identity',data:{
                harness:'omp', cwd:process.cwd(), pid:process.pid, launchId:process.env.PI_ARGONAUTS_LAUNCH_ID,
            }}),
        });
        writeFileSync('response.tmp', String(response.status));
        renameSync('response.tmp', 'response');
    "#).unwrap();
    configure_host(root, "active='custom'\nimplementations.custom.entry='client.js'");
    let panel = Panel::start_backend(root);
    let (_, worker) = loaded(root, "client.js");
    fs::write(root.join("endpoint"), panel.addr.to_string()).unwrap();
    let task = prepare(&panel, root).await;
    launch(&panel, &task).await;
    let response = root.join("dock/response");
    let deadline = Instant::now() + Duration::from_secs(8);
    while !response.exists() {
        assert!(Instant::now() < deadline, "custom launch never acquired process proof");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    stop(panel, worker);
    assert_eq!(fs::read_to_string(response).unwrap(), "200");
}

// P48: importing every module would fail on the missing dependency or leave
// an extra load marker. Re-reading either the selection or its config during
// launch would change the second child's independently written record.
#[tokio::test]
async fn p48_only_selected_host_and_private_settings_change_on_restart() {
    let dir = TempDir::new("selected Node host");
    let root = dir.path();
    for name in ["one.mts", "two.mts"] { fs::write(root.join(name), HOST).unwrap(); }
    fs::write(root.join("broken.mts"), "import './absent.mjs';").unwrap();
    let select = |active: &str, mode: &str| configure_host(root, &format!(r#"
        active = '{active}'
        implementations.broken.entry = 'broken.mts'
        implementations.one = {{entry='one.mts', config={{mode='{mode}'}}}}
        implementations.two = {{entry='two.mts', config={{mode='{mode}'}}}}
    "#));
    select("one", "old");
    let panel = Panel::start_backend(root);
    let (first, worker) = loaded(root, "one.mts");
    let task = prepare(&panel, root).await;
    launch(&panel, &task).await;
    select("two", "new");
    launch(&panel, &task).await;
    stop(panel, worker);
    assert_eq!(fs::read_to_string(root.join("loads")).unwrap(), format!("one.mts {first}\n"));
    let panel = Panel::start_backend(root);
    let (second, worker) = loaded(root, "two.mts");
    launch(&panel, &task).await;
    stop(panel, worker);
    assert_eq!(fs::read_to_string(root.join("loads")).unwrap(), format!("one.mts {first}\ntwo.mts {second}\n"));
    assert_eq!(fs::read_to_string(root.join("dock/effects")).unwrap(),
        format!("one.mts {first} 1 old omp\none.mts {first} 2 old omp\ntwo.mts {second} 1 new omp\n"));
}

#[test]
fn portable_config_defaults_to_executable_directory_but_respects_relative_override() {
    let dir = TempDir::new("portable startup");
    let root = dir.path();
    let executable = root.join("pi-argonauts.exe");
    fs::copy(env!("CARGO_BIN_EXE_pi-argonauts"), &executable).unwrap();
    for name in ["other", "default"] {
        fs::write(root.join(format!("{name}.mts")), HOST).unwrap();
        configure_host(root, &format!("active='{name}'\nimplementations.{name}.entry='{name}.mts'"));
        if name == "other" { fs::rename(root.join("pi-argonauts.toml"), root.join("other.toml")).unwrap(); }
    }
    let mut command = backend_command(root, &executable);
    let cwd = command.get_current_dir().unwrap().to_owned();
    let local = cwd.join("pi-argonauts.toml");
    fs::write(&local, "invalid TOML").unwrap();
    let panel = Panel::spawn(&mut command);
    stop(panel, loaded(root, "default.mts").1);
    let panel = Panel::spawn(backend_command(root, &executable).args(["--config", "../other.toml"]));
    stop(panel, loaded(root, "other.mts").1);

    fs::remove_file(&local).unwrap();
    fs::remove_file(root.join("pi-argonauts.toml")).unwrap();
    let missing = command.output().unwrap();
    assert!(!missing.status.success());
    let error = String::from_utf8(missing.stderr).unwrap();
    assert!(error.contains(&local.display().to_string()), "{error}");
    assert!(error.contains(&root.join("pi-argonauts.toml").display().to_string()), "{error}");

    fs::rename(root.join("meta-data"), cwd.join("meta-data")).unwrap();
    fs::write(cwd.join("local.mts"), HOST).unwrap();
    configure_host(&cwd, "active='local'\nimplementations.local.entry='local.mts'");
    let panel = Panel::spawn(&mut command);
    stop(panel, loaded(&cwd, "local.mts").1);
}

fn node_startup_log(version: &str, overrides: Option<(&str, &str)>) -> String {
    let dir = TempDir::new("shared Node version");
    let root = dir.path();
    fs::write(root.join("one.mts"), HOST).unwrap();
    configure_host(root, "active='one'\nimplementations.one.entry='one.mts'\n\
        [core.agent.pi-durable]\nauth_file='owned.json'");
    if let Some((settings, local)) = overrides {
        fs::write(root.join("local.toml"), local).unwrap();
        let path = root.join("pi-argonauts.toml");
        let base = fs::read_to_string(&path).unwrap();
        fs::write(path, format!("local_file='local.toml'\n{settings}\n{base}")).unwrap();
    }
    let options = format!("--import=data:text/javascript,Object.defineProperty(process.versions,%22node%22,%7Bvalue:%22{version}%22%7D)");
    let panel = Panel::spawn(command(root).env("NODE_OPTIONS", options));
    stop(panel, loaded(root, "one.mts").1)
}

#[test]
fn p54_shared_node_only_warns_below_recommended_version() {
    for (version, warns) in [
        ("30.9.20", true), ("30.10.1", true), ("30.10.2-rc.1", true),
        ("30.10.2", false), ("30.10.3", false), ("41.0.0", false), ("unknown", false),
    ] {
        let log = node_startup_log(version, Some((
            "toolchain.node.minimum_version='18.0.0'\ntoolchain.node.version='40.0.0'",
            "toolchain.node.minimum_version='30.10.2'\ntoolchain.bun.version='5.1.0'",
        )));
        assert_eq!(log.contains("警告：core.node"), warns, "{version}: {log}");
        if warns { assert!(log.contains(&format!("{version} 低于 30.10.2")), "{log}"); }
    }
}

#[test]
fn p54_minimal_config_uses_the_shipped_node_minimum() {
    let product: toml::Value = toml::from_str(include_str!("../../../pi-argonauts.toml")).unwrap();
    let minimum = product["toolchain"]["node"]["minimum_version"].as_str().unwrap();
    let log = node_startup_log("1.0.0", None);
    assert!(log.contains(&format!("1.0.0 低于 {minimum}")), "{log}");
    let log = node_startup_log(minimum, None);
    assert!(!log.contains("警告：core.node"), "{log}");
}

#[tokio::test]
async fn p54_public_node_allows_durable_and_worker_together() {
    let dir = TempDir::new("shared Node");
    let root = dir.path();
    fs::write(root.join("one.mts"), HOST).unwrap();
    configure_host(root, "active = 'one'\nimplementations.one = {entry='one.mts', config={mode='shared'}}\n\
        [core.agent.pi-durable]\nauth_file = 'owned.json'");
    let panel = Panel::start_backend(root);
    let (pid, worker) = loaded(root, "one.mts");
    let task = prepare(&panel, root).await;
    launch(&panel, &task).await;
    stop(panel, worker);
    assert_eq!(fs::read_to_string(root.join("dock/effects")).unwrap(), format!("one.mts {pid} 1 shared omp\n"));
}

#[tokio::test]
async fn p54_public_node_loads_once_and_reuses_worker_without_durable() {
    let dir = TempDir::new("public Node");
    let root = dir.path();
    fs::write(root.join("one.mts"), HOST).unwrap();
    configure_host(root, "active = 'one'\nimplementations.one = {entry='one.mts', config={mode='first', custom='PRIVATE-CANARY'}}");
    let panel = Panel::start_backend(root);
    let (pid, worker) = loaded(root, "one.mts");
    for path in ["/api/config", "/api/config/source"] {
        let view = body(get_over_tcp(panel.addr, path).await).to_string();
        assert!(view.contains("core.agent_host.active") && !view.contains("PRIVATE-CANARY"), "{path}");
    }
    let task = prepare(&panel, root).await;
    launch(&panel, &task).await;
    launch(&panel, &task).await;
    stop(panel, worker);
    assert_eq!(fs::read_to_string(root.join("loads")).unwrap(), format!("one.mts {pid}\n"));
    assert_eq!(fs::read_to_string(root.join("dock/effects")).unwrap(),
        format!("one.mts {pid} 1 first omp\none.mts {pid} 2 first omp\n"));
}
