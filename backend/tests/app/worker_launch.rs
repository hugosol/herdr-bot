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
    launch({agent, cwd}, config) {
        execFileSync(process.execPath, ['-e', `require('node:fs').appendFileSync('effects', process.argv[1] + '\\n')`,
            `${name} ${process.pid} ${++calls} ${config.mode} ${agent}`], {cwd});
        return {effect: 'started'};
    }
};
"#;

fn configure_host(root: &Path, selection: &str) {
    fs::write(root.join("herdr-bot.toml"), format!(r#"
        core.server.listen_addr = '127.0.0.1:0'
        core.node = 'node'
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

fn stop(panel: Panel, worker: OwnedHandle) {
    panel.finish();
    assert_eq!(unsafe { WaitForSingleObject(worker.as_raw_handle(), 8000) }, WAIT_OBJECT_0);
}

async fn prepare(panel: &Panel, root: &Path) -> Value {
    let zone = root.join("zone");
    fs::create_dir(&zone).unwrap();
    body(post_json_over_tcp(panel.addr, "/api/zones", &json!({"id":"owned", "path":zone}).to_string()).await);
    save(panel).await
}

async fn launch(panel: &Panel, task: &Value) {
    let preview = body(post_json_over_tcp(panel.addr, "/api/chats/preview",
        &json!({"zone":"owned", "taskId":task["id"]}).to_string()).await);
    let response = post_json_over_tcp(panel.addr, "/api/chats", &json!({
        "zone":"owned", "taskId":task["id"], "chatNo":preview["chatNo"], "sendInitialMessage":false
    }).to_string()).await;
    assert_eq!(response.status, 202, "{}", response.body);
    let accepted: Value = serde_json::from_str(&response.body).unwrap();
    let path = format!("/api/chats/{}", accepted["id"].as_str().unwrap());
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let view = body(get_over_tcp(panel.addr, &path).await);
        if view["stage"] == "initializing" {
            assert_eq!(view["agentStartOutcome"], "started");
            return;
        }
        assert!(view["stage"] == "starting" && Instant::now() < deadline, "{view}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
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
                if (keys.join() !== 'agent,args,cwd,env,title' || request.agent !== 'omp' || !request.title)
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
                agentType:'omp', cwd:process.cwd(), pid, launchId:process.env.HERDR_BOT_LAUNCH_ID,
            }}),
        }).then(response => response.status);
        const other = await report(process.ppid);
        const owner = await report(process.pid);
        writeFileSync('observed.tmp', JSON.stringify({pid:process.pid, other, owner, arg:process.argv[2],
            tty:process.stdin.isTTY && process.stdout.isTTY, extension:process.argv.includes(process.env.HERDR_BOT_CONNECT_BOT_ENTRYPOINT)}));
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
    let observed = root.join("zone/observed");
    let deadline = Instant::now() + Duration::from_secs(8);
    while !observed.exists() {
        assert!(Instant::now() < deadline, "terminal did not report its process");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let view: Value = serde_json::from_slice(&fs::read(observed).unwrap()).unwrap();
    let pid = view["pid"].as_u64().unwrap() as u32;
    use windows_sys::Win32::System::Threading::{PROCESS_TERMINATE, TerminateProcess};
    let raw = unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, 0, pid) };
    assert!(!raw.is_null());
    let child = unsafe { OwnedHandle::from_raw_handle(raw) };
    assert_ne!(unsafe { TerminateProcess(child.as_raw_handle(), 0) }, 0);
    assert_eq!(unsafe { WaitForSingleObject(child.as_raw_handle(), 8000) }, WAIT_OBJECT_0);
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
                agentType:'omp', cwd:process.cwd(), pid:process.pid, launchId:process.env.HERDR_BOT_LAUNCH_ID,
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
    fs::write(root.join("herdr-bot.toml"), format!(r#"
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
    let done = root.join("zone/done");
    assert!(common::wait_until(Duration::from_secs(8), || done.exists()).await, "Direct did not launch the owned OMP CLI");
    panel.finish();
    assert_eq!(fs::read_to_string(root.join("zone/tool")).unwrap(), "409");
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
                agentType:'omp', cwd:process.cwd(), pid:process.pid, launchId:process.env.HERDR_BOT_LAUNCH_ID,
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
    let response = root.join("zone/response");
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
    assert_eq!(fs::read_to_string(root.join("zone/effects")).unwrap(),
        format!("one.mts {first} 1 old omp\none.mts {first} 2 old omp\ntwo.mts {second} 1 new omp\n"));
}

// Complement the patch-mismatch rejection: an implementation rejecting all
// shared deployments would also reject this exact-version installation.
#[tokio::test]
async fn p54_exact_public_node_allows_durable_and_worker_together() {
    let dir = TempDir::new("shared Node");
    let root = dir.path();
    fs::write(root.join("one.mts"), HOST).unwrap();
    configure_host(root, "active = 'one'\nimplementations.one = {entry='one.mts', config={mode='shared'}}\n\
        [core.chat.pi-durable]\nauth_file = 'owned.json'\ndata_directory = 'durable'");
    let panel = Panel::start_backend(root);
    let (pid, worker) = loaded(root, "one.mts");
    let task = prepare(&panel, root).await;
    launch(&panel, &task).await;
    stop(panel, worker);
    assert_eq!(fs::read_to_string(root.join("zone/effects")).unwrap(), format!("one.mts {pid} 1 shared omp\n"));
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
    assert_eq!(fs::read_to_string(root.join("zone/effects")).unwrap(),
        format!("one.mts {pid} 1 first omp\none.mts {pid} 2 first omp\n"));
}
