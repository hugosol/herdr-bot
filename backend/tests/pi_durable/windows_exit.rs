use super::WAIT;

pub(super) fn hold_windows_exit(
    pid: u32,
    ready: tokio::sync::oneshot::Sender<()>,
    exiting: tokio::sync::oneshot::Sender<()>,
    gate: std::sync::mpsc::Receiver<()>,
) {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, DBG_CONTINUE, DBG_EXCEPTION_NOT_HANDLED, EXCEPTION_BREAKPOINT},
        System::Diagnostics::Debug::{ContinueDebugEvent, CREATE_PROCESS_DEBUG_EVENT, DEBUG_EVENT, DebugActiveProcess,
            DebugActiveProcessStop, DebugSetProcessKillOnExit, EXCEPTION_DEBUG_EVENT, EXIT_PROCESS_DEBUG_EVENT,
            LOAD_DLL_DEBUG_EVENT, WaitForDebugEvent},
    };

    struct Detach(u32);
    impl Drop for Detach {
        fn drop(&mut self) { unsafe { DebugActiveProcessStop(self.0) }; }
    }
    // Attach only to the independently identified test Node. Keep the OS
    // termination path genuine: ContinueDebugEvent is the sole gate.
    assert_ne!(unsafe { DebugActiveProcess(pid) }, 0, "{}", std::io::Error::last_os_error());
    let _detach = Detach(pid);
    assert_ne!(unsafe { DebugSetProcessKillOnExit(0) }, 0);
    let mut ready = Some(ready);
    loop {
        let mut event = DEBUG_EVENT::default();
        assert_ne!(unsafe { WaitForDebugEvent(&mut event, (WAIT + WAIT).as_millis() as u32) }, 0, "{}", std::io::Error::last_os_error());
        let status = match event.dwDebugEventCode {
            CREATE_PROCESS_DEBUG_EVENT | LOAD_DLL_DEBUG_EVENT => {
                let file = unsafe { if event.dwDebugEventCode == CREATE_PROCESS_DEBUG_EVENT {
                    event.u.CreateProcessInfo.hFile
                } else { event.u.LoadDll.hFile } };
                if !file.is_null() { unsafe { CloseHandle(file) }; }
                DBG_CONTINUE
            }
            EXCEPTION_DEBUG_EVENT if unsafe { event.u.Exception.ExceptionRecord.ExceptionCode } == EXCEPTION_BREAKPOINT
                && ready.is_some() => DBG_CONTINUE,
            EXCEPTION_DEBUG_EVENT => DBG_EXCEPTION_NOT_HANDLED,
            EXIT_PROCESS_DEBUG_EVENT => {
                let _ = exiting.send(());
                let _ = gate.recv_timeout(WAIT); // Release also on assertion failure.
                assert_ne!(unsafe { ContinueDebugEvent(event.dwProcessId, event.dwThreadId, DBG_CONTINUE) }, 0);
                return;
            }
            _ => DBG_CONTINUE,
        };
        assert_ne!(unsafe { ContinueDebugEvent(event.dwProcessId, event.dwThreadId, status) }, 0);
        if event.dwDebugEventCode == EXCEPTION_DEBUG_EVENT && status == DBG_CONTINUE
            && let Some(ready) = ready.take()
        {
            let _ = ready.send(());
        }
    }
}
