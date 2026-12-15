//! The backend, not the private Worker Job, creates independent consoles.
use std::{
    ffi::OsStr, io, mem::size_of, os::windows::{ffi::OsStrExt, io::{AsRawHandle, FromRawHandle, OwnedHandle}},
    path::PathBuf, ptr::null,
};
use futures_util::future::BoxFuture;
use windows_sys::Win32::{Foundation::WAIT_TIMEOUT, System::Threading::{
    CREATE_NEW_CONSOLE, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, PROCESS_INFORMATION, STARTUPINFOW,
    WaitForSingleObject,
}};
use crate::{
    herdr::{HerdrError, NativeSession, herdr_host::{LaunchProof, LaunchRequest, LaunchVerificationError, OwnerEvidence},
        launch::{CONNECT_BOT_ENTRYPOINT_ENV, LAUNCH_ID_ENV}},
    windows_owned_runtime::{push_arg, wide_z},
};

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Terminal {
    executable: PathBuf,
    prefix_args: Vec<String>,
}

pub(super) struct Process {
    handle: OwnedHandle,
    pid: u32,
    supervisor: Option<Supervisor>,
}

// Interactive OMP on Windows keeps a Bun restart supervisor in the console.
// Only its first verified native child can own this launch, never an arbitrary
// descendant, a later replacement, or the child of an SDK-supplied PID.
struct Supervisor {
    issued: std::time::SystemTime,
    child: std::sync::OnceLock<(u32, OwnedHandle)>,
}

impl Terminal {
    pub(super) fn start(self, request: &LaunchRequest<'_>) -> io::Result<Process> {
        if !self.executable.is_absolute() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "终端程序必须使用绝对路径"));
        }
        let executable = wide_z(self.executable.as_os_str())?;
        let mut line = vec![b'"' as u16];
        line.extend_from_slice(&executable[..executable.len() - 1]);
        line.push(b'"' as u16);
        for arg in self.prefix_args.iter().chain(request.args) {
            push_arg(&mut line, OsStr::new(arg))?;
        }
        line.push(0);
        let cwd = request.cwd.map(|s| wide_z(OsStr::new(s))).transpose()?;
        let mut title = wide_z(OsStr::new(request.title))?;
        let startup = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32, lpTitle: title.as_mut_ptr(), ..Default::default()
        };
        let mut env = std::env::vars_os().collect::<Vec<_>>();
        for (name, value) in [(LAUNCH_ID_ENV, request.bootstrap.launch_id),
            (CONNECT_BOT_ENTRYPOINT_ENV, request.bootstrap.connect_bot_entrypoint)] {
            env.retain(|(key, _)| !key.eq_ignore_ascii_case(name));
            env.push((name.into(), value.into()));
        }
        env.sort_by_cached_key(|(key, _)| key.to_ascii_uppercase());
        let mut block = Vec::new();
        for (name, value) in env {
            block.extend(name.encode_wide());
            block.push(b'=' as u16);
            block.extend(value.encode_wide());
            block.push(0);
        }
        block.push(0);
        let supervisor = self.executable.file_name()
            .filter(|name| name.eq_ignore_ascii_case("bun.exe"))
            .map(|_| Supervisor { issued: std::time::SystemTime::now(), child: Default::default() });
        let mut process = PROCESS_INFORMATION::default();
        // SAFETY: buffers are NUL-terminated and live through the call. No
        // backend pipes or Job handles are inherited as console I/O.
        if unsafe { CreateProcessW(executable.as_ptr(), line.as_mut_ptr(), null(), null(), 0,
            CREATE_NEW_CONSOLE | CREATE_UNICODE_ENVIRONMENT, block.as_ptr().cast(),
            cwd.as_ref().map_or(null(), |path| path.as_ptr()), &startup, &mut process) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: CreateProcessW returned two newly owned handles. Dropping
        // either handle only releases our reference; it never ends the agent.
        unsafe {
            drop(OwnedHandle::from_raw_handle(process.hThread));
            Ok(Process { handle: OwnedHandle::from_raw_handle(process.hProcess), pid: process.dwProcessId, supervisor })
        }
    }
}

impl Process {
    // The selected local host (not the HTTP reporter) supplies the PID. Do
    // not let a stale client receipt attach a process from a previous launch.
    pub(super) fn pin(pid: u32, issued: std::time::SystemTime) -> Option<Self> {
        use std::time::{Duration, UNIX_EPOCH};
        use windows_sys::Win32::{Foundation::FILETIME, System::Threading::{
            GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
        }};
        // SAFETY: a successful call returns a newly owned process handle.
        let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, 0, pid) };
        if raw.is_null() { return None; }
        let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
        let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
        // SAFETY: all outputs are initialized buffers and handle is still owned.
        if unsafe { GetProcessTimes(raw, &mut created, &mut exited, &mut kernel, &mut user) } == 0 { return None; }
        let ticks = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
        // FILETIME counts 100 ns intervals from 1601-01-01 UTC.
        let since_epoch = ticks.checked_sub(116_444_736_000_000_000)?;
        let started = UNIX_EPOCH + Duration::from_nanos(since_epoch.checked_mul(100)?);
        (started >= issued).then_some(Self { handle, pid, supervisor: None })
    }

    fn supervised_child(&self, pid: u32) -> Option<&OwnedHandle> {
        use windows_sys::{
            Wdk::System::Threading::{NtQueryInformationProcess, ProcessBasicInformation},
            Win32::System::Threading::{PROCESS_BASIC_INFORMATION, QueryFullProcessImageNameW},
        };

        fn image(handle: &OwnedHandle) -> Option<Vec<u16>> {
            let mut len = 32768;
            let mut path = Vec::with_capacity(len as usize);
            // SAFETY: the process handle is pinned and len bounds the writable UTF-16 buffer.
            unsafe {
                if QueryFullProcessImageNameW(handle.as_raw_handle(), 0, path.as_mut_ptr(), &mut len) == 0 {
                    return None;
                }
                path.set_len(len as usize);
            }
            Some(path)
        }

        let supervisor = self.supervisor.as_ref()?;
        if supervisor.child.get().is_none() {
            let child = Self::pin(pid, supervisor.issued)?;
            let mut info = PROCESS_BASIC_INFORMATION::default();
            // SAFETY: query the pinned process directly into the matching Win32 structure.
            let status = unsafe { NtQueryInformationProcess(
                child.handle.as_raw_handle(), ProcessBasicInformation, (&raw mut info).cast(),
                size_of::<PROCESS_BASIC_INFORMATION>() as u32, std::ptr::null_mut(),
            ) };
            if status < 0 || info.InheritedFromUniqueProcessId != self.pid as usize
                || image(&self.handle)? != image(&child.handle)? { return None; }
            let _ = supervisor.child.set((pid, child.handle));
        }
        let (bound, handle) = supervisor.child.get()?;
        (*bound == pid).then_some(handle)
    }
}

impl LaunchProof for Process {
    fn verify<'a>(&'a self, owner: OwnerEvidence<'a>) -> BoxFuture<'a, Result<NativeSession, LaunchVerificationError>> {
        Box::pin(async move {
            let child = if owner.pid == self.pid {
                None
            } else if owner.kind == "omp" {
                Some(self.supervised_child(owner.pid).ok_or(HerdrError::NativeSessionMismatch)?)
            } else {
                return Err(HerdrError::NativeSessionMismatch.into());
            };
            // SAFETY: live handles pin the original processes even if PIDs are reused.
            let ended = |handle: &OwnedHandle| unsafe { WaitForSingleObject(handle.as_raw_handle(), 0) } != WAIT_TIMEOUT;
            if ended(&self.handle) || child.is_some_and(ended) {
                return Err(LaunchVerificationError::Ended);
            }
            owner.reported_identity().await
        })
    }
}
