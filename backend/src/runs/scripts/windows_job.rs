use std::io;
use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::process::Child;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
    QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
};

pub(super) struct Job(OwnedHandle);

impl Job {
    pub(super) fn new() -> io::Result<Self> {
        // SAFETY: Request a private job with a non-inheritable handle. When
        // the service exits (even forcibly), the OS closes the last handle.
        let handle = unsafe { CreateJobObjectW(null(), null()) };
        if handle.is_null() { return Err(io::Error::last_os_error()); }
        let job = Self(unsafe { OwnedHandle::from_raw_handle(handle) });
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: The structure matches the information class and byte size.
        let ok = unsafe { SetInformationJobObject(handle, JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(), size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32) };
        if ok == 0 { return Err(io::Error::last_os_error()); }
        Ok(job)
    }

    pub(super) fn assign(&self, child: &Child) -> io::Result<()> {
        // SAFETY: Both handles are live. The runner has not received a script
        // request yet, so the selected user entry cannot execute before this.
        let ok = unsafe { AssignProcessToJobObject(self.0.as_raw_handle(), child.as_raw_handle()) };
        if ok == 0 { return Err(io::Error::last_os_error()); }
        Ok(())
    }

    pub(super) fn finish(&self) -> io::Result<()> {
        if self.is_empty()? { return Ok(()); }
        // SAFETY: This private, live job identifies only this invocation.
        let ok = unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) };
        if ok == 0 { return Err(io::Error::last_os_error()); }
        let deadline = Instant::now() + Duration::from_secs(3);
        while !self.is_empty()? {
            if Instant::now() >= deadline {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "未确认本次脚本的所有进程退出"));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }

    fn is_empty(&self) -> io::Result<bool> {
        let mut accounting = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        // SAFETY: The output buffer matches the information class and size.
        let ok = unsafe { QueryInformationJobObject(self.0.as_raw_handle(), JobObjectBasicAccountingInformation,
            (&mut accounting as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(), size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32, null_mut()) };
        if ok == 0 { return Err(io::Error::last_os_error()); }
        Ok(accounting.ActiveProcesses == 0)
    }
}
