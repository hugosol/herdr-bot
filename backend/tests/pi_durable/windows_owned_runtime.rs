use pi_argonauts::windows_owned_runtime::WindowsOwnedRuntime;
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Read, Write};
use std::os::windows::io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{self, Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_NOT_ENOUGH_QUOTA, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicAccountingInformation,
    JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
};

const WAIT: Duration = Duration::from_secs(4);

// S2: real Node and a detached tool, with independently observed file effects
// and process handles. Sharing one Job across Agents would also stop the sibling.
#[test]
fn releasing_one_agent_stops_only_its_tree() {
    let first = Fixture::new();
    let second = Fixture::new();
    let a = first.start_tree();
    let mut b = second.start_tree();
    let a_processes = first.tree_handles();
    let b_processes = second.tree_handles();

    a.release(WAIT).unwrap();
    a_processes.iter().for_each(Process::assert_exited);
    b_processes.iter().for_each(Process::assert_live);
    b.stdin.as_mut().unwrap().write_all(b"continue sibling\n").unwrap();
    assert_eq!(second.effect("received"), "continue sibling\n");
    b.release(WAIT).unwrap();
    b_processes.iter().for_each(Process::assert_exited);
}

// S2: the owner exits without running Rust destructors. If Job close is not
// the mechanism, or Node inherits the Job handle, the detached tree survives.
#[test]
fn normal_owner_exit_closes_the_job() {
    owner_exit("normal_owner_exit_closes_the_job", false);
}

#[test]
fn forced_owner_exit_closes_the_job() {
    owner_exit("forced_owner_exit_closes_the_job", true);
}

fn owner_exit(test: &str, forced: bool) {
    if env::var_os(ROLE).as_deref() == Some(OsStr::new("owner")) {
        let _runtime = start_tree(&env::current_dir().unwrap());
        assert!(io::stdin().read_line(&mut String::new()).unwrap() > 0);
        process::exit(0);
    }
    let fixture = Fixture::new();
    let mut owner = fixture.start_helper(test, "owner");
    let tree = fixture.tree_handles();
    assert_eq!(unsafe { WaitForSingleObject(owner.0.as_raw_handle(), 0) }, WAIT_TIMEOUT);
    if forced {
        owner.0.kill().unwrap();
    } else {
        owner.0.stdin.as_mut().unwrap().write_all(b"exit normally\n").unwrap();
    }
    assert_exited(&owner.0);
    assert_eq!(owner.0.wait().unwrap().success(), !forced);
    tree.iter().for_each(Process::assert_exited);
}

// `detached: true` alone does not ask Windows to break away from a Job.
// This tool, invoked by real Node, actually requests the native flag.
#[test]
fn tool_cannot_break_away_from_its_agent() {
    const TEST: &str = "tool_cannot_break_away_from_its_agent";
    if env::var_os(ROLE).as_deref() == Some(OsStr::new("breakaway")) {
        let result = Command::new(node())
            .args(["-e", "require('node:fs').writeFileSync('probe-ready', String(process.pid)); setTimeout(() => {}, 12000)"])
            .creation_flags(windows_sys::Win32::System::Threading::CREATE_BREAKAWAY_FROM_JOB)
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
            .spawn();
        let result = match result {
            Ok(child) => child.id().to_string(),
            Err(error) => format!("denied:{}", error.raw_os_error().unwrap()),
        };
        fs::write("breakaway-result", result).unwrap();
        return;
    }
    let fixture = Fixture::new();
    let exe = env::current_exe().unwrap();
    let mut runtime = WindowsOwnedRuntime::spawn(&node(), &fixture.0, &[
        OsStr::new("-e"),
        OsStr::new(r#"
            const [exe, test] = process.argv.slice(1);
            const tool = require('node:child_process').spawn(exe, ['--exact', test], {
                stdio: 'ignore',
                env: { ...process.env, HERDR_OWNED_RUNTIME_TEST_ROLE: 'breakaway' },
            });
            tool.once('error', error => require('node:fs').writeFileSync('breakaway-result', String(error)));
        "#),
        exe.as_os_str(), OsStr::new(&format!("windows_owned_runtime::{TEST}")),
    ]).unwrap();
    assert_exited(&runtime);
    let mut stderr = String::new();
    runtime.stderr.as_mut().unwrap().read_to_string(&mut stderr).unwrap();
    assert!(stderr.is_empty(), "{stderr}");
    let result = fixture.effect("breakaway-result");
    // A genuine denial is allowed. If Windows starts the candidate anyway,
    // it must still be contained by this job, not merely by an ambient job.
    let candidate = if result == format!("denied:{ERROR_ACCESS_DENIED}") {
        None
    } else {
        let pid = result.parse::<u32>().unwrap_or_else(|_| panic!("unexpected result: {result}"));
        let candidate = Process::open_live(pid);
        assert_eq!(fixture.effect("probe-ready"), result);
        Some(candidate)
    };
    runtime.release(WAIT).unwrap();
    if let Some(candidate) = candidate {
        candidate.assert_exited();
    }
}

// S2: an outer Job admits a positive-control Node launch. Then its real
// Windows admission limit rejects the same executable's managed launch.
// No injected OS result and no product test endpoint.
#[test]
fn binding_rejection_never_runs_node_or_leaves_a_process() {
    const TEST: &str = "binding_rejection_never_runs_node_or_leaves_a_process";
    const BUSINESS: &str = "require('node:fs').writeFileSync(process.argv[1], 'executed')";
    if env::var_os(ROLE).as_deref() == Some(OsStr::new("restricted-owner")) {
        assert!(io::stdin().read_line(&mut String::new()).unwrap() > 0);
        let cwd = env::current_dir().unwrap();
        let node = node();
        let spawn = |effect| WindowsOwnedRuntime::spawn(&node, &cwd, &[
            OsStr::new("-e"), OsStr::new(BUSINESS), OsStr::new(effect),
        ]);
        let baseline = spawn("baseline").unwrap();
        assert_exited(&baseline);
        drop(baseline);
        fs::write("baseline-done", "done").unwrap();
        assert!(io::stdin().read_line(&mut String::new()).unwrap() > 0);
        let outcome = match spawn("forbidden-effect") {
            Ok(runtime) => {
                assert_exited(&runtime);
                "unexpectedly started".to_owned()
            }
            Err(error) => error.raw_os_error().expect("kernel rejection").to_string(),
        };
        fs::write("binding-result", outcome).unwrap();
        assert!(io::stdin().read_line(&mut String::new()).unwrap() > 0);
        return;
    }

    let fixture = Fixture::new();
    let ambient = restricted_job();
    let mut owner = fixture.start_helper(TEST, "restricted-owner");
    assert_win32(unsafe { AssignProcessToJobObject(ambient.as_raw_handle(), owner.0.as_raw_handle()) });
    let stdin = owner.0.stdin.as_mut().unwrap();
    stdin.write_all(b"assigned\n").unwrap();
    assert_eq!(fixture.effect("baseline-done"), "done");
    assert_eq!(fixture.effect("baseline"), "executed");
    configure_ambient_job(&ambient, Some(1));
    stdin.write_all(b"quota now full\n").unwrap();
    let outcome = fixture.effect("binding-result");
    assert_eq!(outcome, ERROR_NOT_ENOUGH_QUOTA.to_string());
    assert!(!fixture.0.join("forbidden-effect").exists());

    // Atomic creation returned no process handle. Any surviving child would
    // still be in this non-breakaway outer Job. Account for all its live
    // members while the owner is still blocked, then verify the owner's exit.
    let mut accounting = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
    assert_win32(unsafe {
        QueryInformationJobObject(ambient.as_raw_handle(), JobObjectBasicAccountingInformation,
            (&mut accounting as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
            size_of_val(&accounting) as u32, std::ptr::null_mut())
    });
    assert_eq!(accounting.ActiveProcesses, 1, "the owner must be the only remaining process");
    stdin.write_all(b"done\n").unwrap();
    assert_exited(&owner.0);
    assert!(owner.0.wait().unwrap().success());
}

fn restricted_job() -> OwnedHandle {
    let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    assert!(!job.is_null(), "{}", io::Error::last_os_error());
    let job = unsafe { OwnedHandle::from_raw_handle(job) };
    configure_ambient_job(&job, None);
    job
}

fn configure_ambient_job(job: &OwnedHandle, active_limit: Option<u32>) {
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    if let Some(limit) = active_limit {
        limits.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
        limits.BasicLimitInformation.ActiveProcessLimit = limit;
    }
    assert_win32(unsafe {
        SetInformationJobObject(job.as_raw_handle(), JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(), size_of_val(&limits) as u32)
    });
}

fn assert_win32(ok: i32) {
    assert_ne!(ok, 0, "{}", io::Error::last_os_error());
}

// The launch interface must preserve literal arguments for the future CLI,
// including a path with spaces/Unicode and Windows quote/backslash edge cases.
#[test]
fn passes_literal_arguments_and_uses_the_configured_directory() {
    let fixture = Fixture::new();
    let cwd = fixture.0.join("带 空格");
    fs::create_dir(&cwd).unwrap();
    let args = [
        "-e",
        "require('node:fs').writeFileSync('cwd-effect', 'exact dock'); process.stdout.write(JSON.stringify(process.argv.slice(1))); process.stderr.write('diagnostic');",
        "",
        r#"with spaces\"#,
        r#"embedded\"quote"#,
    ];
    let mut runtime = WindowsOwnedRuntime::spawn(&node(), &cwd, &args.map(OsStr::new)).unwrap();
    assert_exited(&runtime);
    let mut stdout = String::new();
    let mut stderr = String::new();
    runtime.stdout.take().unwrap().read_to_string(&mut stdout).unwrap();
    runtime.stderr.take().unwrap().read_to_string(&mut stderr).unwrap();
    assert_eq!(stdout, r#"["","with spaces\\","embedded\\\"quote"]"#);
    assert_eq!(stderr, "diagnostic");
    assert_eq!(fs::read(cwd.join("cwd-effect")).unwrap(), b"exact dock");
}

const ROLE: &str = "HERDR_OWNED_RUNTIME_TEST_ROLE";

const TREE: &str = r#"
const fs = require('node:fs');
const { spawn } = require('node:child_process');
const tool = spawn(process.execPath, ['-e',
    "require('node:fs').writeFileSync('tool-ready', String(process.pid)); setTimeout(() => {}, 12000)"
], { detached: true, stdio: 'ignore' });
tool.once('spawn', () => fs.writeFileSync('node-ready', String(process.pid)));
tool.once('error', error => { throw error; });
tool.unref();
process.stdin.once('data', data => fs.writeFileSync('received', data));
setTimeout(() => process.exit(0), 12000);
"#;

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        loop {
            let root = env::temp_dir().join(format!(
                "herdr-owned-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
            ));
            match fs::create_dir(&root) {
                Ok(()) => return Self(root),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("create {}: {error}", root.display()),
            }
        }
    }

    fn start_tree(&self) -> WindowsOwnedRuntime {
        start_tree(&self.0)
    }

    fn start_helper(&self, test: &str, role: &str) -> Helper {
        Helper(helper(test, role).current_dir(&self.0).spawn().unwrap())
    }

    fn effect(&self, name: &str) -> String {
        let deadline = Instant::now() + WAIT;
        let path = self.0.join(name);
        loop {
            match fs::read_to_string(&path) {
                Ok(text) if !text.is_empty() => return text,
                Ok(_) => assert!(Instant::now() < deadline, "empty {}", path.display()),
                Err(error) if error.kind() == io::ErrorKind::NotFound && Instant::now() < deadline => {}
                Err(error) => panic!("read {}: {error}", path.display()),
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn tree_handles(&self) -> [Process; 2] {
        ["node-ready", "tool-ready"].map(|name| Process::open_live(self.effect(name).parse().unwrap()))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            let message = format!("cleanup {}: {error}", self.0.display());
            assert!(thread::panicking(), "{message}");
            eprintln!("{message}");
        }
    }
}

fn start_tree(cwd: &Path) -> WindowsOwnedRuntime {
    WindowsOwnedRuntime::spawn(&node(), cwd, &[OsStr::new("-e"), OsStr::new(TREE)]).unwrap()
}

fn helper(test: &str, role: &str) -> Command {
    let mut command = Command::new(env::current_exe().unwrap());
    command
        .args(["--exact", &format!("windows_owned_runtime::{test}")])
        .env(ROLE, role)
        .stdin(Stdio::piped());
    command
}

struct Helper(Child);

impl Drop for Helper {
    fn drop(&mut self) {
        if self.0.try_wait().unwrap().is_none() {
            self.0.kill().unwrap();
            self.0.wait().unwrap();
        }
    }
}

fn node() -> PathBuf {
    env::split_paths(&env::var_os("PATH").expect("PATH for installed Node"))
        .map(|dir| dir.join("node.exe"))
        .find(|path| path.is_absolute() && path.is_file())
        .expect("real node.exe on PATH")
}

struct Process(OwnedHandle);

impl Process {
    fn open_live(pid: u32) -> Self {
        // Retain the OS handle while the independently identified fixture is live.
        let raw = unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, 0, pid) };
        assert!(!raw.is_null(), "open {pid}: {}", io::Error::last_os_error());
        let process = Self(unsafe { OwnedHandle::from_raw_handle(raw) });
        process.assert_live();
        process
    }

    fn assert_live(&self) {
        assert_eq!(unsafe { WaitForSingleObject(self.0.as_raw_handle(), 0) }, WAIT_TIMEOUT);
    }

    fn assert_exited(&self) {
        assert_exited(&self.0);
    }
}

fn assert_exited(process: &impl AsHandle) {
    let handle = process.as_handle();
    assert_eq!(unsafe { WaitForSingleObject(handle.as_raw_handle(), WAIT.as_millis() as u32) }, WAIT_OBJECT_0);
}

impl Drop for Process {
    fn drop(&mut self) {
        // Failure-path cleanup only. A successful assertion observes exit
        // before this fallback touches the process.
        let handle = self.0.as_raw_handle();
        if unsafe { WaitForSingleObject(handle, 0) } == WAIT_TIMEOUT {
            unsafe { TerminateProcess(handle, 1) };
            self.assert_exited();
        }
    }
}
