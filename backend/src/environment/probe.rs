use std::io;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncReadExt;
use tokio::process::{Child, Command};
use tokio::time::timeout;

const TIMEOUT: Duration = Duration::from_secs(5);
const OUTPUT_LIMIT: usize = 64 * 1024;

pub(super) struct Output {
    pub(super) stdout: String,
    pub(super) stderr: String,
    pub(super) error: Option<String>,
}

pub(super) async fn run(path: &Path, args: &[String]) -> Output {
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let probe = async {
        let mut command = Command::new(path);
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut tree = spawn(command)?;
        // 子进程退出后，后代仍可能持有管道。先读到两端 EOF，再回收组长，
        // 以免在超时清理时使用已经被系统重新分配的进程组 ID。
        capture(&mut tree.child, &mut stdout, &mut stderr).await?;
        tree.child.wait().await
    };
    let error = match timeout(TIMEOUT, probe).await {
        Err(_) => Some("探测超时（5 秒），输出可能不完整".into()),
        Ok(Err(error)) => Some(format!("探测失败：{error}")),
        Ok(Ok(status)) if status.success() => None,
        Ok(Ok(status)) => Some(match status.code() {
            Some(code) => format!("探测失败，退出码为 {code}"),
            None => format!("探测异常终止：{status}"),
        }),
    };
    Output { stdout: text(stdout), stderr: text(stderr), error }
}

fn text(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned())
}

async fn capture(child: &mut Child, stdout: &mut Vec<u8>, stderr: &mut Vec<u8>) -> io::Result<()> {
    let mut out = child.stdout.take().expect("stdout 已设为管道");
    let mut err = child.stderr.take().expect("stderr 已设为管道");
    let (mut out_open, mut err_open) = (true, true);
    let (mut out_buf, mut err_buf) = ([0; 2048], [0; 2048]);
    while out_open || err_open {
        let remaining = OUTPUT_LIMIT - stdout.len() - stderr.len();
        // 恰好填满时仍需区分 EOF 和多出的第一个字节。
        let size = out_buf.len().min(remaining + 1);
        let (bytes, target, open) = tokio::select! {
            n = out.read(&mut out_buf[..size]), if out_open =>
                (&out_buf[..n?], &mut *stdout, &mut out_open),
            n = err.read(&mut err_buf[..size]), if err_open =>
                (&err_buf[..n?], &mut *stderr, &mut err_open),
        };
        *open = !bytes.is_empty();
        target.extend_from_slice(&bytes[..bytes.len().min(remaining)]);
        if bytes.len() > remaining {
            return Err(io::Error::other("标准输出和标准错误合计超过 64 KiB，输出已截断"));
        }
    }
    Ok(())
}

struct ProcessTree {
    child: Child,
    #[cfg(windows)]
    _job: std::os::windows::io::OwnedHandle,
}

#[cfg(unix)]
fn spawn(mut command: Command) -> io::Result<ProcessTree> {
    Ok(ProcessTree { child: command.process_group(0).spawn()? })
}

#[cfg(unix)]
impl Drop for ProcessTree {
    fn drop(&mut self) {
        if let Some(id) = self.child.id() {
            // SAFETY: process_group(0) made this unreaped child the leader of its own group.
            unsafe { libc::killpg(id as libc::pid_t, libc::SIGKILL) };
        }
    }
}

#[cfg(windows)]
fn spawn(mut command: Command) -> io::Result<ProcessTree> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{HANDLE, NTSTATUS, RtlNtStatusToDosError};
    use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;
    use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED};

    // 与 Git 相同，稳定版 Command 只公开进程句柄，不公开初始线程句柄。
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtResumeProcess(process: HANDLE) -> NTSTATUS;
    }

    let path = Path::new(command.as_std().get_program());
    if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"))
    {
        // Rust 通过 cmd.exe 启动批处理。拒绝展开和控制符，不拼接命令行。
        let unsafe_char = |c: char| c.is_control() || "\"%!^&|<>".contains(c);
        if path.to_string_lossy().contains(unsafe_char)
            || command
                .as_std()
                .get_args()
                .any(|arg| arg.to_string_lossy().contains(|c| unsafe_char(c) || matches!(c, '(' | ')')))
        {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "批处理入口或参数含有不安全的字符"));
        }
    }
    let job = crate::windows_owned_runtime::create_job()?;
    let child = command.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED).spawn()?;
    let process = child.raw_handle().expect("刚启动的进程持有句柄");
    // SAFETY: Both handles are live. The child cannot spawn descendants until resumed.
    if unsafe { AssignProcessToJobObject(job.as_raw_handle(), process) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: The suspended child is now owned by our private kill-on-close Job.
    let status = unsafe { NtResumeProcess(process) };
    if status < 0 {
        // SAFETY: This converts the native status by value.
        return Err(io::Error::from_raw_os_error(unsafe { RtlNtStatusToDosError(status) } as i32));
    }
    Ok(ProcessTree { child, _job: job })
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn node(script: &str) -> Output {
        let name = if cfg!(windows) { "node.exe" } else { "node" };
        let path = std::env::split_paths(&std::env::var_os("PATH").unwrap())
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join(name))
            .find(|path| path.is_file())
            .expect("测试需要 Node.js");
        run(&path, &["-e".into(), script.into()]).await
    }

    #[tokio::test]
    async fn nonzero_exit_preserves_both_streams_without_trimming() {
        let output = node(
            r#"
            process.stdout.write(' 版本 1 \r\n');
            process.stderr.write('warning\n\n');
            process.exitCode = 7;
        "#,
        )
        .await;
        assert_eq!(output.stdout, " 版本 1 \r\n");
        assert_eq!(output.stderr, "warning\n\n");
        assert!(output.error.unwrap().contains('7'));
    }

    #[tokio::test]
    async fn exactly_64_kib_across_both_streams_is_complete() {
        let output =
            node("process.stdout.write('a'.repeat(32768)); process.stderr.write('b'.repeat(32768))").await;
        assert_eq!(output.error, None);
        assert_eq!(output.stdout, "a".repeat(32768));
        assert_eq!(output.stderr, "b".repeat(32768));
    }

    #[tokio::test]
    async fn one_extra_byte_fails_and_retains_the_shared_budget() {
        let output = node(
            r#"
            process.stdout.write('a'.repeat(32768));
            process.stderr.write('b'.repeat(32769));
            setTimeout(() => {}, 10000);
        "#,
        )
        .await;
        assert!(output.error.unwrap().contains("64 KiB"));
        assert_eq!(output.stdout.len() + output.stderr.len(), 65536);
        assert!(output.stdout.bytes().all(|byte| byte == b'a'));
        assert!(output.stderr.bytes().all(|byte| byte == b'b'));
    }

    #[tokio::test]
    async fn inherited_pipe_cannot_outlive_the_probe_deadline() {
        let output = node(
            r#"
            require('node:child_process').spawn(process.execPath,
                ['-e', "process.stderr.write('ready'); setTimeout(() => {}, 10000)"],
                {stdio: 'inherit', detached: process.platform === 'win32', windowsHide: true}).unref();
        "#,
        )
        .await;
        assert!(output.error.unwrap().contains("超时"));
        assert_eq!(output.stderr, "ready");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn batch_entry_accepts_version_flag_but_rejects_command_expansion() {
        let dir = std::env::temp_dir().join(format!("probe {}", crate::chats::new_creation_id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("npm.CmD");
        std::fs::write(&path, "@echo %~1\r\n").unwrap();
        let version = run(&path, &["--version".into()]).await;
        let unsafe_args = run(&path, &["%PATH% & echo unexpected".into()]).await;
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(version.error, None);
        assert_eq!(version.stdout.trim(), "--version");
        assert!(unsafe_args.error.is_some());
        assert!(unsafe_args.stdout.is_empty());
    }
}
