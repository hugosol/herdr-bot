//! One Git invocation owns its process and, on Windows, its entire Job.
use std::io::{self, Read};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(windows)]
use super::windows_job::{self, GitJob};
use super::{GitError, output_text};

/// 派生进程可能仍持有管道。两个读取线程共享一段排空宽限。
const OUTPUT_DRAIN: Duration = Duration::from_secs(2);

#[derive(Clone, Copy)]
pub(crate) struct GitCommand<'a> {
    pub(super) program: Result<&'a Path, &'a GitError>,
    pub(crate) timeout: Duration,
    pub(super) local_review: bool,
}

struct GitProcess {
    child: Child,
    #[cfg(windows)]
    job: GitJob,
}

impl GitCommand<'_> {
    pub(super) fn run_checked(self, root: &Path, args: &[&str]) -> Result<Output, GitError> {
        let output = self.run(root, args)?;
        if output.status.success() {
            Ok(output)
        } else {
            Err(super::command_failed(&format!("git {}", args.join(" ")), &output))
        }
    }

    pub(crate) fn run(self, root: &Path, args: &[&str]) -> Result<Output, GitError> {
        let timeout = self.timeout;
        let mut command = Command::new(self.program.map_err(Clone::clone)?);
        if self.local_review {
            // A partial clone must not fetch missing objects or substitute another commit during review.
            command.env("GIT_NO_LAZY_FETCH", "1").env("GIT_NO_REPLACE_OBJECTS", "1");
        }
        command
            .arg("--no-optional-locks")
            .arg("-C")
            .arg(root)
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        let (child, job) = GitJob::spawn(&mut command)?;
        #[cfg(not(windows))]
        let child = command.spawn().map_err(spawn_error)?;
        let mut runner = GitProcess {
            child,
            #[cfg(windows)]
            job,
        };
        let stdout = runner.child.stdout.take().expect("stdout 已设为管道");
        let stderr = runner.child.stderr.take().expect("stderr 已设为管道");
        let stdout = Pipe::start("stdout", stdout).map_err(|reason| runner.abort(reason))?;
        let stderr = Pipe::start("stderr", stderr).map_err(|reason| runner.abort(reason))?;
        let status = runner
            .wait(timeout)
            .map_err(|error| runner.abort(format!("无法等待 Git 结束：{error}")))?;
        // 管道关闭不能证明进程树已停止。超时先终止并确认，再收集诊断。
        let confirmed = status.is_none() && runner.terminate_and_confirm();
        let deadline = Instant::now() + OUTPUT_DRAIN;
        let stdout = stdout.receive(deadline);
        let stderr = stderr.receive(deadline);
        match (status, stdout, stderr) {
            (Some(status), Ok(stdout), Ok(stderr)) => Ok(Output {
                status,
                stdout,
                stderr,
            }),
            (Some(status), stdout, stderr) => {
                // 不把读取不完整的数据交给状态解析器或审查哈希，也不回显成功命令的文件内容。
                let reason = if status.success() {
                    [stdout.err(), stderr.err()]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join("；")
                } else {
                    diagnostics(stdout, stderr)
                };
                Err(runner.abort(reason))
            }
            (None, stdout, stderr) => Err(GitError::TimedOut {
                command: format!("git {}", args.join(" ")),
                timeout,
                output: diagnostics(stdout, stderr),
                confirmed,
            }),
        }
    }
}

impl GitProcess {
    #[cfg(windows)]
    fn wait(&mut self, timeout: Duration) -> io::Result<Option<ExitStatus>> {
        if windows_job::wait_for_exit(&self.child, timeout)? {
            self.child.wait().map(Some)
        } else {
            Ok(None)
        }
    }

    #[cfg(not(windows))]
    fn wait(&mut self, timeout: Duration) -> io::Result<Option<ExitStatus>> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = self.child.try_wait()? {
                return Ok(Some(status));
            }
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return Ok(None);
            };
            thread::sleep(remaining.min(Duration::from_millis(20)));
        }
    }

    fn abort(&mut self, reason: String) -> GitError {
        if self.terminate_and_confirm() {
            GitError::Failed(reason)
        } else {
            GitError::TerminationUnconfirmed(reason)
        }
    }

    #[cfg(windows)]
    fn terminate_and_confirm(&mut self) -> bool {
        self.job.terminate_and_confirm()
    }

    #[cfg(not(windows))]
    fn terminate_and_confirm(&mut self) -> bool {
        // Killing Git alone cannot prove its descendants stopped.
        if self.child.kill().is_ok() {
            let _ = self.child.wait();
        }
        false
    }
}

pub(super) fn spawn_error(error: io::Error) -> GitError {
    if error.kind() == io::ErrorKind::NotFound {
        GitError::GitUnavailable("找不到 git 命令，无法读取 Dock 的 Git 状态。".to_string())
    } else {
        GitError::Failed(format!("无法运行 git：{error}"))
    }
}

struct Pipe {
    name: &'static str,
    result: Receiver<io::Result<Vec<u8>>>,
}

impl Pipe {
    fn start(name: &'static str, mut reader: impl Read + Send + 'static) -> Result<Self, String> {
        let (sender, result) = mpsc::channel();
        thread::Builder::new()
            .spawn(move || {
                let mut bytes = Vec::new();
                let result = reader.read_to_end(&mut bytes).map(|_| bytes);
                let _ = sender.send(result);
            })
            .map_err(|error| format!("无法启动 Git {name} 读取线程：{error}"))?;
        Ok(Self { name, result })
    }

    fn receive(self, deadline: Instant) -> Result<Vec<u8>, String> {
        let name = self.name;
        match self
            .result
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            Ok(Ok(bytes)) => Ok(bytes),
            Ok(Err(error)) => Err(format!("读取 Git {name} 失败：{error}")),
            Err(RecvTimeoutError::Timeout) => Err(format!("等待 Git {name} 管道排空超时。")),
            Err(RecvTimeoutError::Disconnected) => Err(format!("Git {name} 读取线程异常结束。")),
        }
    }
}

fn diagnostics(stdout: Result<Vec<u8>, String>, stderr: Result<Vec<u8>, String>) -> String {
    output_text(
        &stdout.unwrap_or_else(String::into_bytes),
        &stderr.unwrap_or_else(String::into_bytes),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn inherited_writer_cannot_turn_partial_output_into_a_successful_read() {
        let (reader, mut writer) = io::pipe().unwrap();
        writer.write_all(b"partial status").unwrap();
        let stdout = Pipe::start("stdout", reader).unwrap();
        let error = stdout.receive(Instant::now()).unwrap_err();
        drop(writer);
        assert!(
            error.contains("stdout") && error.contains("超时"),
            "{error}"
        );
    }

    #[cfg(windows)]
    #[test]
    fn read_failure_after_valid_bytes_is_not_eof() {
        let write_only = std::fs::OpenOptions::new().write(true).open("NUL").unwrap();
        let source = b"partial index".as_slice().chain(write_only);
        let stdout = Pipe::start("stdout", source).unwrap();
        let error = stdout.receive(Instant::now() + OUTPUT_DRAIN).unwrap_err();
        assert!(
            error.contains("stdout") && error.contains("失败"),
            "{error}"
        );
    }
}
