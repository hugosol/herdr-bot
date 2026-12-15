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
