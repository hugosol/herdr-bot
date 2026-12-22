//! Windows process ownership for one Agent runtime. No HTTP or CLI entry point.

use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::io::{self, PipeReader, PipeWriter};
use std::mem::{size_of, size_of_val};
use std::os::windows::{ffi::OsStrExt, fs::OpenOptionsExt};
use std::os::windows::io::{AsHandle, AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_INSUFFICIENT_BUFFER, ERROR_SHARING_VIOLATION,
    ERROR_INVALID_PARAMETER, ERROR_MORE_DATA, HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, IsProcessInJob, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_BASIC_PROCESS_ID_LIST, JobObjectBasicProcessIdList,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicAccountingInformation,
    JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
    TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, GetProcessId, InitializeProcThreadAttributeList,
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    LPPROC_THREAD_ATTRIBUTE_LIST, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST,
    PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW,
    UpdateProcThreadAttribute, WaitForSingleObject,
};

/// Owns the only handle to the private Job, and the backend ends of the CLI pipes.
/// Dropping this value or exiting its owner kills the whole tree. Use `release`
/// when the caller must confirm termination before giving up the Agent's ownership.
pub struct WindowsOwnedRuntime {
    job: OwnedHandle,
    process: OwnedHandle,
    _lease: Option<StorageLease>,
    releasing: Mutex<Option<Vec<OwnedHandle>>>,
    pub stdin: Option<PipeWriter>,
    pub stdout: Option<PipeReader>,
    pub stderr: Option<PipeReader>,
}

/// A share-deny lease is tied to the open file, not the lock file's contents
/// or the spelling of its path. The empty on-disk file never signifies ownership.
pub(crate) struct StorageLease(File);

impl StorageLease {
    const NAME: &str = "writer.lock";
    const SHARING_VIOLATION: i32 = ERROR_SHARING_VIOLATION as i32;

    pub(crate) fn claim(storage: &Path) -> io::Result<Self> {
        OpenOptions::new().write(true).create(true).truncate(false).share_mode(0)
            .open(storage.join(Self::NAME)).map(Self).map_err(|error| {
                if error.raw_os_error() == Some(Self::SHARING_VIOLATION) { io::ErrorKind::AlreadyExists.into() }
                else { error }
            })
    }

    pub(crate) fn occupied(storage: &Path) -> io::Result<bool> {
        // Open and immediately drop a read handle without creating or writing
        // anything. A writer's exclusive sharing mode refuses it.
        match File::open(storage.join(Self::NAME)) {
            Ok(_) => Ok(false),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) if error.raw_os_error() == Some(Self::SHARING_VIOLATION) => Ok(true),
            Err(error) => Err(error),
        }
    }
}

impl WindowsOwnedRuntime {
    /// Launch a configured native executable directly, with piped stdio and the
    /// backend environment. Both paths must be absolute; no shell or PATH lookup.
    pub fn spawn(executable: &Path, cwd: &Path, args: &[&OsStr]) -> io::Result<Self> {
        Self::spawn_with(executable, cwd, args, None)
    }

    pub(crate) fn spawn_claimed(executable: &Path, cwd: &Path, args: &[&OsStr], lease: StorageLease) -> io::Result<Self> {
        Self::spawn_with(executable, cwd, args, Some(lease))
    }

    fn spawn_with(executable: &Path, cwd: &Path, args: &[&OsStr], lease: Option<StorageLease>) -> io::Result<Self> {
        if !executable.is_absolute() || !cwd.is_absolute() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "需要绝对的可执行文件及工作目录路径"));
        }
        let executable = wide_z(executable.as_os_str())?;
        let cwd = wide_z(cwd.as_os_str())?;
        let mut command_line = vec![b'"' as u16];
        command_line.extend_from_slice(&executable[..executable.len() - 1]);
        command_line.push(b'"' as u16);
        for arg in args {
            push_arg(&mut command_line, arg)?;
        }
        command_line.push(0);

        let job = create_job()?;
        let (child_in, stdin) = io::pipe()?;
        let (stdout, child_out) = io::pipe()?;
        let (stderr, child_err) = io::pipe()?;
        let handles = [child_in.as_raw_handle(), child_out.as_raw_handle(), child_err.as_raw_handle()];
        let mut startup = STARTUPINFOEXW::default();
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        [startup.StartupInfo.hStdInput, startup.StartupInfo.hStdOutput, startup.StartupInfo.hStdError] = handles;
        let jobs = [job.as_raw_handle()];
        for handle in handles {
            // SAFETY: Each handle is a live, uniquely owned child pipe endpoint.
            win32(unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) })?;
        }
        let attributes = Attributes::new(&handles, &jobs)?;
        startup.lpAttributeList = attributes.raw;
        let mut process = PROCESS_INFORMATION::default();
        // The kernel binds the new process to the Job as part of creation.
        // Separate CreateProcess/AssignProcess calls would leave an orphaned
        // suspended process if the backend were killed between them.
        // SAFETY: Strings, mutable command line, attributes and handles remain
        // valid through the call, and the kernel owns rollback on failure.
        win32(unsafe {
            CreateProcessW(
                executable.as_ptr(), command_line.as_mut_ptr(), null(), null(), 1,
                CREATE_SUSPENDED | CREATE_NO_WINDOW | EXTENDED_STARTUPINFO_PRESENT,
                null(), cwd.as_ptr(), &startup.StartupInfo, &mut process,
            )
        })?;
        // SAFETY: Success returns two new owned handles.
        let initial_thread = unsafe { OwnedHandle::from_raw_handle(process.hThread) };
        let process = unsafe { OwnedHandle::from_raw_handle(process.hProcess) };
        drop((attributes, child_in, child_out, child_err));
        let runtime = Self {
            job, process, _lease: lease, releasing: Mutex::new(None),
            stdin: Some(stdin), stdout: Some(stdout), stderr: Some(stderr),
        };
        if let Some(lease) = runtime._lease.as_ref() {
            // The writer must keep the share denial after backend death. Do
            // not mark the file inheritable, even briefly: another simultaneous
            // spawn could inherit it and prevent cleanup of an unrelated Agent.
            let mut remote_handle = null_mut();
            // SAFETY: The suspended process and source file are owned by runtime.
            // The returned handle belongs solely to the suspended child.
            win32(unsafe {
                DuplicateHandle(GetCurrentProcess(), lease.0.as_raw_handle(), runtime.process.as_raw_handle(),
                    &mut remote_handle, 0, 0, DUPLICATE_SAME_ACCESS)
            })?;
        }

        // SAFETY: The live initial thread belongs to the process in this Job.
        let suspended = unsafe { ResumeThread(initial_thread.as_raw_handle()) };
        if suspended != 1 {
            let cause = if suspended == u32::MAX {
                io::Error::last_os_error()
            } else {
                io::Error::other(format!("受管进程的初始挂起计数异常：{suspended}"))
            };
            // A failing resume is not proof of termination. Confirm the
            // whole tree stopped before reporting the startup failure.
            return Err(match runtime.release(Duration::from_secs(3)) {
                Ok(()) => cause,
                Err(cleanup) => io::Error::other(format!("恢复受管进程失败：{cause}；无法确认退出：{cleanup}")),
            });
        }
        Ok(runtime)
    }

    /// End this Agent's tree and confirm it is empty within `timeout`.
    /// An error does not confirm release; the caller can retain ownership.
    pub fn release(&self, timeout: Duration) -> io::Result<()> {
        let started = Instant::now();
        // Windows can remove terminating processes from Job accounting before
        // their handles signal. Pin descendants before termination, including
        // across a timeout and a subsequent explicit release of this same Agent.
        let mut releasing = self.releasing.lock().unwrap();
        if releasing.is_none() {
            set_job_limits(&self.job, true)?;
            *releasing = Some(hold_descendants(&self.job, &self.process)?);
        }
        // SAFETY: The private, live Job identifies only this runtime's tree.
        win32(unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) })?;
        loop {
            let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
            // SAFETY: The output buffer matches this information class and size.
            win32(unsafe {
                QueryInformationJobObject(
                    self.job.as_raw_handle(), JobObjectBasicAccountingInformation,
                    (&mut info as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                    size_of_val(&info) as u32, null_mut(),
                )
            })?;
            let remaining = timeout.saturating_sub(started.elapsed());
            if info.ActiveProcesses == 0 {
                wait_for_exit(&self.process, remaining)?;
                for child in releasing.as_ref().unwrap() {
                    wait_for_exit(child, timeout.saturating_sub(started.elapsed()))?;
                }
                return Ok(());
            }
            if remaining.is_zero() {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "未确认 Agent 进程树退出"));
            }
            thread::sleep(remaining.min(Duration::from_millis(10)));
        }
    }
}

impl AsHandle for WindowsOwnedRuntime {
    fn as_handle(&self) -> BorrowedHandle<'_> {
        self.process.as_handle()
    }
}

pub(crate) fn create_job() -> io::Result<OwnedHandle> {
    // SAFETY: Null arguments create an unnamed Job with a non-inheritable handle.
    let raw = unsafe { CreateJobObjectW(null(), null()) };
    if raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    let job = unsafe { OwnedHandle::from_raw_handle(raw) };
    set_job_limits(&job, false)?;
    Ok(job)
}

fn set_job_limits(job: &OwnedHandle, closing: bool) -> io::Result<()> {
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    // Neither explicit nor silent breakaway is allowed.
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    if closing {
        // No member can start another child between enumeration and termination:
        // as long as a potential parent is alive, the sole slot is occupied.
        limits.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
        limits.BasicLimitInformation.ActiveProcessLimit = 1;
    }
    // SAFETY: The buffer matches the class and size; job owns the live handle.
    win32(unsafe {
        SetInformationJobObject(job.as_raw_handle(), JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(), size_of_val(&limits) as u32)
    })
}

fn hold_descendants(job: &OwnedHandle, root: &OwnedHandle) -> io::Result<Vec<OwnedHandle>> {
    // The process list is a pair of DWORD counts followed by pointer-sized IDs.
    const HEADER: usize = std::mem::offset_of!(JOBOBJECT_BASIC_PROCESS_ID_LIST, ProcessIdList) / size_of::<usize>();
    let mut ids = vec![0usize; HEADER + 8];
    let count = loop {
        let bytes = size_of_val(ids.as_slice());
        // SAFETY: pointer-aligned storage includes the header and trailing array.
        let result = win32(unsafe {
            QueryInformationJobObject(job.as_raw_handle(), JobObjectBasicProcessIdList,
                ids.as_mut_ptr().cast(), bytes as u32, null_mut())
        });
        // SAFETY: the allocation is large enough for the fixed portion, and all
        // fields are integers initialized even on ERROR_MORE_DATA.
        let list = unsafe { &*ids.as_ptr().cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>() };
        match result {
            Ok(()) => break list.NumberOfProcessIdsInList as usize,
            Err(error) if error.raw_os_error() == Some(ERROR_MORE_DATA as i32) => {
                ids.resize(HEADER + list.NumberOfAssignedProcesses as usize, 0);
            }
            Err(error) => return Err(error),
        }
    };
    // SAFETY: the original process handle is retained for the life of the Job.
    let root_pid = unsafe { GetProcessId(root.as_raw_handle()) } as usize;
    let mut children = Vec::new();
    for &pid in &ids[HEADER..HEADER + count] {
        if pid == root_pid { continue; }
        // SAFETY: request only observation rights; a member may already have
        // exited, and a reused PID must not attach an unrelated process.
        let raw = unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid as u32) };
        if raw.is_null() {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) { continue; }
            return Err(error);
        }
        // SAFETY: OpenProcess returned a new handle, owned until dropped below.
        let process = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut member = 0;
        // SAFETY: both handles and the output parameter remain live for this call.
        win32(unsafe { IsProcessInJob(raw, job.as_raw_handle(), &mut member) })?;
        if member != 0 { children.push(process); }
    }
    Ok(children)
}

struct Attributes<'a> {
    _storage: Vec<usize>,
    raw: LPPROC_THREAD_ATTRIBUTE_LIST,
    _handles: std::marker::PhantomData<&'a [HANDLE]>,
}

impl<'a> Attributes<'a> {
    fn new(stdio: &'a [HANDLE; 3], jobs: &'a [HANDLE; 1]) -> io::Result<Self> {
        let mut bytes = 0;
        // SAFETY: A null buffer asks Windows for the backing allocation size.
        unsafe { InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut bytes) };
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_INSUFFICIENT_BUFFER as i32) {
            return Err(error);
        }
        let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        let raw = storage.as_mut_ptr().cast();
        // SAFETY: The allocation is correctly aligned and at least `bytes` long.
        win32(unsafe { InitializeProcThreadAttributeList(raw, 2, 0, &mut bytes) })?;
        let attributes = Self { _storage: storage, raw, _handles: std::marker::PhantomData };
        for (key, handles) in [
            (PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &stdio[..]),
            (PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs[..]),
        ] {
            // SAFETY: Both values are read-only handle arrays that outlive
            // the attribute list, despite the mutable PVOID in the C API.
            win32(unsafe { UpdateProcThreadAttribute(raw, 0, key as usize,
                handles.as_ptr().cast_mut().cast(), size_of_val(handles), null_mut(), null_mut()) })?;
        }
        Ok(attributes)
    }
}

impl Drop for Attributes<'_> {
    fn drop(&mut self) {
        // SAFETY: `raw` is initialized and its backing storage is still alive.
        unsafe { DeleteProcThreadAttributeList(self.raw) };
    }
}

fn wait_for_exit(process: &OwnedHandle, timeout: Duration) -> io::Result<()> {
    // SAFETY: `process` remains live and non-pseudo throughout the wait.
    match unsafe { WaitForSingleObject(process.as_raw_handle(), timeout.as_millis().min(u32::MAX as u128 - 1) as u32) } {
        WAIT_OBJECT_0 => Ok(()),
        WAIT_TIMEOUT => Err(io::Error::new(io::ErrorKind::TimedOut, "未确认 Agent 进程退出")),
        _ => Err(io::Error::last_os_error()),
    }
}

fn win32(ok: i32) -> io::Result<()> {
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

pub(crate) fn wide_z(value: &OsStr) -> io::Result<Vec<u16>> {
    let mut wide: Vec<_> = value.encode_wide().collect();
    if wide.contains(&0) {
        return Err(nul_error());
    }
    wide.push(0);
    Ok(wide)
}

pub(crate) fn push_arg(line: &mut Vec<u16>, arg: &OsStr) -> io::Result<()> {
    const QUOTE: u16 = b'"' as u16;
    const SLASH: u16 = b'\\' as u16;
    // Windows C runtime argv rules: double the backslashes preceding a quote
    // (including the closing quote), then escape a literal quote itself.
    line.extend([b' ' as u16, QUOTE]);
    let mut slashes = 0;
    for unit in arg.encode_wide() {
        match unit {
            0 => return Err(nul_error()),
            SLASH => { slashes += 1; continue; }
            QUOTE => slashes = 2 * slashes + 1,
            _ => {}
        }
        line.extend(std::iter::repeat_n(SLASH, slashes));
        line.push(unit);
        slashes = 0;
    }
    line.extend(std::iter::repeat_n(SLASH, 2 * slashes));
    line.push(QUOTE);
    Ok(())
}

fn nul_error() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "启动路径或参数包含 NUL")
}
