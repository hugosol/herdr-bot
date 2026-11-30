use super::*;
use std::{io, os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle}, path::Path, time::Duration};
use windows_sys::Win32::{
    Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject},
};

struct Process(OwnedHandle);

impl Process {
    fn open_live(pid: u32) -> Self {
        // SAFETY: OpenProcess returns a new handle to the exact live PID the
        // gated, owned script just reported; it is retained across exit.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, 0, pid) };
        assert!(!handle.is_null(), "{pid}: {}", io::Error::last_os_error());
        let process = Self(unsafe { OwnedHandle::from_raw_handle(handle) });
        assert_eq!(unsafe { WaitForSingleObject(process.0.as_raw_handle(), 0) }, WAIT_TIMEOUT, "{pid} was not live at capture");
        process
    }

    async fn exit(&self) -> u32 {
        assert!(wait_until(Duration::from_secs(3), || {
            match unsafe { WaitForSingleObject(self.0.as_raw_handle(), 0) } {
                WAIT_OBJECT_0 => true,
                WAIT_TIMEOUT => false,
                other => panic!("cannot observe process termination: {other}: {}", io::Error::last_os_error()),
            }
        }).await, "owned process did not exit");
        let mut code = 0;
        assert_ne!(unsafe { GetExitCodeProcess(self.0.as_raw_handle(), &mut code) }, 0);
        code
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // Clean up the owned fixture on a failing assertion, too. Its handle
        // can't be retargeted by a recycled PID.
        let handle = self.0.as_raw_handle();
        if unsafe { WaitForSingleObject(handle, 0) } == WAIT_TIMEOUT {
            unsafe { TerminateProcess(handle, 1); WaitForSingleObject(handle, 2000); }
        }
    }
}

const SCRIPT: &str = r#"
export default async function(context) {
    const subordinate = Bun.spawn([process.execPath, '-e', 'await Bun.sleep(12000)'],
        { stdin:'ignore', stdout:'inherit', stderr:'inherit' });
    subordinate.unref();
    await Bun.write('effect.txt', 'unique-owned-effect:' + context.input);
    await Bun.write('owned-pids', process.pid + ' ' + subordinate.pid);
    const deadline = Date.now() + 12000;
    while (!(await Bun.file('release').exists())) {
        if (Date.now() >= deadline) throw Error('test gate expired');
        await Bun.sleep(10);
    }
    await Bun.write('finished.txt', 'only when released');
    if (context.input === 'throw') throw Error('owned business exception');
    return {status:context.input === 'failure' ? 'failure' : 'success'};
}"#;

async fn processes(zone: &Path) -> (Process, Process, u32) {
    let mut ids = None;
    assert!(wait_until(DEADLINE, || {
        let Ok(text) = fs::read_to_string(zone.join("owned-pids")) else { return false; };
        let Some((bun, subordinate)) = text.split_once(' ') else { return false; };
        ids = bun.parse::<u32>().ok().zip(subordinate.parse::<u32>().ok());
        ids.is_some()
    }).await, "missing independent Bun PID evidence");
    let (bun, subordinate) = ids.unwrap();
    (Process::open_live(bun), Process::open_live(subordinate), bun)
}

fn deploy(fixture: &Fixture, input: &str) {
    bind(fixture, "gated", "gated.ts");
    source(fixture, "gated.ts", SCRIPT);
    bind(fixture, "backup", "backup.ts");
    source(fixture, "backup.ts", "export default async () => { await Bun.write('backup.txt', 'unexpected'); return {status:'success'}; }");
    fixture.definitions(json!([rule("owned", action("gated", "selected", input, json!([])), json!([
        fallback("script", "BindingRejected", action("backup", "disabled", "backup", json!([])))
    ]))]));
}

// P27/P36: the startup diagnostic must arrive while the actual script cannot
// return. On both business-failure paths its bytes survive and no backup starts.
// An owned descendant intentionally inherits the protocol pipes and outlives
// the root without process/resource cleanup, which would delay the terminal fact.
#[tokio::test]
async fn owns_normal_and_failed_processes_after_the_launch_decision() {
    for (input, expected, native_code) in [("success", "script-succeeded", 0), ("failure", "script-failed", 0), ("throw", "script-failed", 1)] {
        let fixture = fixture().await;
        deploy(&fixture, input);
        let _backend = fixture.start().await;
        let zone = fixture.path().join("selected");
        let (bun, subordinate, pid) = processes(&zone).await;
        assert!(wait_until(DEADLINE, || log(&fixture).contains(&format!("outcome=script-started launch_effect=Started fallback_candidate=- pid={pid}"))).await, "{}", log(&fixture));
        assert_eq!(fs::read(zone.join("effect.txt")).unwrap(), format!("unique-owned-effect:{input}").as_bytes());
        assert!(!zone.join("finished.txt").exists());
        assert!(!log(&fixture).contains(&format!("outcome={expected}")));
        fs::write(zone.join("release"), "go").unwrap();
        assert_eq!(bun.exit().await, native_code);
        subordinate.exit().await;
        assert!(wait_until(DEADLINE, || log(&fixture).contains(&format!("outcome={expected} pid={pid} exit=Some"))).await, "{}", log(&fixture));
        assert_eq!(fs::read(zone.join("finished.txt")).unwrap(), b"only when released");
        assert_eq!(fs::read(zone.join("effect.txt")).unwrap(), format!("unique-owned-effect:{input}").as_bytes());
        assert!(!fixture.path().join("disabled/backup.txt").exists());
        assert!(!log(&fixture).contains("action=2"));
        assert!(fixture.host.calls().is_empty());
    }
}

// P36: only terminate the backend. The test independently waits on each handle
// while the business gate stays shut; no synthetic exit code or business result.
#[tokio::test]
async fn backend_exit_stops_its_script_tree_without_fabricating_a_business_result() {
    let fixture = fixture().await;
    deploy(&fixture, "interrupted");
    let mut backend = fixture.start().await;
    let zone = fixture.path().join("selected");
    let (bun, subordinate, pid) = processes(&zone).await;
    assert!(wait_until(DEADLINE, || log(&fixture).contains(&format!("pid={pid}"))).await, "{}", log(&fixture));
    let _observed_backend_exit = backend.stop();
    bun.exit().await;
    subordinate.exit().await;
    assert_eq!(fs::read(zone.join("effect.txt")).unwrap(), b"unique-owned-effect:interrupted");
    assert!(!zone.join("finished.txt").exists());
    assert!(!fixture.path().join("disabled/backup.txt").exists());
    let diagnostic = log(&fixture);
    assert!(diagnostic.contains("outcome=script-started"), "{diagnostic}");
    for impossible in ["outcome=script-succeeded", "outcome=script-failed", " action=2 "] {
        assert!(!diagnostic.contains(impossible), "{diagnostic}");
    }
    assert!(fixture.host.calls().is_empty());
}
