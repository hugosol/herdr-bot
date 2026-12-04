//! Accepted script work owns its lifetime, independently of the HTTP caller.
#[cfg(windows)]
mod windows_job;

use super::*;
use serde_json::{Value, json};
use super::script_output::{Pipe, Tail};
use std::{io::{Read, Write}, path::{Path, Component}, process::{Command, Stdio}, sync::{Mutex as SyncMutex, Weak}};

pub(super) fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64 }

#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub(crate) struct PreparedScript { path: PathBuf, source: String }

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScriptFallback { BindingRejected }

impl ScriptFallback {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        match name { "BindingRejected" => Some(Self::BindingRejected), _ => None }
    }

    pub(crate) fn name(self) -> &'static str {
        match self { Self::BindingRejected => "BindingRejected" }
    }
}

#[derive(Debug)]
pub(crate) enum ScriptLaunchError {
    BindingRejected(String),
    Unknown { failure: Value, pid: Option<u32>, exit: Option<ExitStatus> },
}

impl ScriptLaunchError {
    pub(crate) fn fallback_candidate(&self) -> Option<ScriptFallback> {
        match self {
            Self::BindingRejected(_) => Some(ScriptFallback::BindingRejected),
            Self::Unknown { .. } => None,
        }
    }
}

impl std::fmt::Display for ScriptLaunchError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BindingRejected(message) => formatter.write_str(message),
            Self::Unknown { failure, .. } => write!(formatter, "{failure}"),
        }
    }
}

impl std::error::Error for ScriptLaunchError {}

pub(crate) fn prepare_script(state: &AppState, script: &str) -> Result<PreparedScript, ScriptLaunchError> {
    read_script(state, script).map_err(ScriptLaunchError::BindingRejected)
}

fn read_script(state: &AppState, script: &str) -> Result<PreparedScript, String> {
    let relative = Path::new(script);
    if relative.extension().and_then(|value| value.to_str()) != Some("ts") || !relative.components().all(|part| matches!(part, Component::Normal(_))) {
        return Err("script 必须是 scripts 目录内的相对 .ts 路径，不得包含父目录。".into());
    }
    let root = state.bot_directory.parent().ok_or("Bot 目录没有父目录")?.join("scripts").canonicalize().map_err(|error| format!("无法读取 scripts 目录：{error}"))?;
    let path = root.join(relative).canonicalize().map_err(|error| format!("无法读取脚本 {script}：{error}"))?;
    if !path.starts_with(&root) { return Err("脚本路径逃离 scripts 目录。".into()); }
    if !path.metadata().map_err(|error| error.to_string())?.is_file() { return Err("脚本入口必须是普通文件。".into()); }
    let bytes = crate::files::FileStore::default().read(&path).map_err(|error| format!("无法读取脚本 {script}：{error}"))?;
    let source = String::from_utf8(bytes).map_err(|error| format!("脚本 {script} 不是有效 UTF-8：{error}"))?;
    // Rust canonicalization produces verbatim Windows paths; Bun's module loader
    // resolves ordinary drive/UNC paths. Keep both sides of onLoad identical.
    #[cfg(windows)]
    let path = {
        let text = path.to_str().ok_or("脚本路径不是有效 Unicode")?;
        if let Some(unc) = text.strip_prefix(r"\\?\UNC\") { PathBuf::from(format!(r"\\{unc}")) }
        else { PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(text)) }
    };
    Ok(PreparedScript { path, source })
}

pub(crate) fn validate_binding(state: &AppState, script: &str) -> Result<(), String> {
    prepare_script(state, script).map(|_| ()).map_err(|error| error.to_string())
}

const PREFIX: &[u8] = b"\x1eherdr-script:";
const LOG_LIMIT: usize = 16 * 1024;

fn diagnostic(code: &str, message: impl ToString) -> Value {
    json!({"stage":"execution","code":code,"message":message.to_string()})
}
fn retain_log(log: &mut Vec<u8>, bytes: &[u8]) {
    if bytes.len() >= LOG_LIMIT { log.clear(); log.extend_from_slice(&bytes[bytes.len() - LOG_LIMIT..]); }
    else {
        let remove = (log.len() + bytes.len()).saturating_sub(LOG_LIMIT);
        if remove > 0 { log.drain(..remove); }
        log.extend_from_slice(bytes);
    }
}

// A reserved frame can follow an unterminated progress line. Neither the
// frame nor its terminating LF belongs to that ordinary stdout line.
// Only ordinary logs are bounded; the protocol carries whole business documents.
fn records(mut reader: impl Read, mut log: impl FnMut(&[u8]), mut record: impl FnMut(&[u8]) -> Result<(), String>) -> Result<(), String> {
    let mut buffer = [0; 8192];
    let mut payload = Vec::new();
    let mut matched = 0;
    loop {
        let count = reader.read(&mut buffer).map_err(|error| error.to_string())?;
        if count == 0 {
            if matched == PREFIX.len() { record(&payload)?; }
            else if matched != 0 { log(&PREFIX[..matched]); }
            return Ok(());
        }
        let mut bytes = &buffer[..count];
        while !bytes.is_empty() {
            if matched == PREFIX.len() {
                if let Some(end) = bytes.iter().position(|byte| *byte == b'\n') {
                    payload.extend_from_slice(&bytes[..end]);
                    record(&payload)?;
                    payload.clear();
                    matched = 0;
                    bytes = &bytes[end + 1..];
                } else {
                    payload.extend_from_slice(bytes);
                    break;
                }
            } else if matched != 0 {
                if bytes[0] == PREFIX[matched] {
                    matched += 1;
                    bytes = &bytes[1..];
                } else {
                    log(&PREFIX[..matched]);
                    matched = 0;
                }
            } else if let Some(start) = bytes.iter().position(|byte| *byte == PREFIX[0]) {
                if start != 0 { log(&bytes[..start]); }
                matched = 1;
                bytes = &bytes[start + 1..];
            } else {
                log(bytes);
                break;
            }
        }
    }
}

use crate::scheduler::maps::ResolvedFile;
use std::process::ExitStatus;

pub(crate) struct Outcome {
    pub(crate) failure: Option<Value>,
    pub(crate) outputs: Vec<ResolvedFile>,
    pid: Option<u32>,
    pub(crate) exit: Option<ExitStatus>,
    pub(crate) exit_confirmed: bool,
}

impl Outcome {
    pub(crate) fn terminal_outcome(&self) -> &'static str {
        if !self.exit_confirmed { "script-result-unknown" }
        else if self.failure.is_some() { "script-failed" }
        else { "script-succeeded" }
    }
}

struct ReapOnDrop(std::process::Child);
impl Drop for ReapOnDrop {
    fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); }
}

struct Invocation<'a> {
    run_id: Option<&'a str>,
    execution_id: &'a str,
    zone: &'a str,
    input: &'a str,
    inputs: &'a [ResolvedFile],
    output_rule: &'a [crate::scheduler::maps::OutputRule],
    material_zone: &'a str,
    output_directory: PathBuf,
}

fn execute(state: &AppState, invocation: Invocation<'_>, prepared: PreparedScript, runtime: tokio::runtime::Handle, live: Weak<SyncMutex<Tail>>, started: impl FnOnce(u32)) -> Outcome {
    let mut outputs = Vec::new();
    let mut logs = Vec::new();
    let mut result = None;
    let mut started = Some(started);
    let mut pid = None;
    let mut exit = None;
    let mut exit_confirmed = false;
    let work = (|| -> Result<(), Value> {
        let service_url = state.service_origin()
            .map_err(|error| diagnostic("service-url-unavailable", error))?;
        #[cfg(windows)]
        let job = windows_job::Job::new().map_err(|error| diagnostic("script-process-ownership", error))?;
        let child = Command::new("bun").args(["--no-install", "--eval", include_str!("script-runner.ts")]).current_dir(invocation.zone).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()
            .map_err(|error| diagnostic("bun-unavailable", format!("无法启动 Bun；请安装 Bun 并确保服务进程 PATH 包含 bun（不自动下载）：{error}")))?;
        let mut child = ReapOnDrop(child);
        pid = Some(child.0.id());
        #[cfg(windows)]
        if let Err(error) = job.assign(&child.0) {
            let _ = child.0.kill();
            exit = child.0.wait().ok();
            return Err(diagnostic("script-process-ownership", error));
        }
        let mut stdin = child.0.stdin.take().expect("piped stdin");
        let stdout = child.0.stdout.take().expect("piped stdout");
        let mut stderr = child.0.stderr.take().expect("piped stderr");
        let stderr_live = live.clone();
        let stderr_thread = std::thread::spawn(move || {
            let mut log = Vec::new();
            let mut bytes = [0; 8192];
            while let Ok(count) = stderr.read(&mut bytes) {
                if count == 0 { break; }
                if let Some(tail) = stderr_live.upgrade() { tail.lock().unwrap().append(Pipe::Stderr, &bytes[..count]); }
                retain_log(&mut log, &bytes[..count]);
            }
            if let Some(tail) = stderr_live.upgrade() { tail.lock().unwrap().end_pipe(Pipe::Stderr); }
            log
        });
        let (sender, receiver) = std::sync::mpsc::sync_channel(16);
        let stdout_thread = std::thread::spawn(move || {
            let mut log = Vec::new();
            let read = records(stdout, |bytes| {
                if let Some(tail) = live.upgrade() { tail.lock().unwrap().append(Pipe::Stdout, bytes); }
                retain_log(&mut log, bytes);
            }, |payload| {
                let message: Value = serde_json::from_slice(payload).map_err(|error| error.to_string())?;
                sender.send(Ok(message)).map_err(|_| "协议接收端已关闭".to_string())
            });
            if let Some(tail) = live.upgrade() { tail.lock().unwrap().end_pipe(Pipe::Stdout); }
            if let Err(error) = read { let _ = sender.send(Err(error)); }
            else if log.last().is_some_and(|byte| *byte != b'\n') { retain_log(&mut log, b"\n"); }
            log
        });
        #[derive(serde::Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Context<'a> {
            service_url: &'a str,
            proxy: Option<&'a str>,
            run_id: Option<&'a str>,
            execution_id: &'a str,
            zone: &'a str,
            input: &'a str,
            inputs: &'a [ResolvedFile],
            output_rule: &'a [crate::scheduler::maps::OutputRule],
            output_directory: &'a Path,
        }
        #[derive(serde::Serialize)]
        struct Request<'a> { script: &'a Path, source: &'a str, context: Context<'a> }
        let request = Request { script: &prepared.path, source: &prepared.source, context: Context {
            service_url, proxy: state.proxy.as_deref(), run_id: invocation.run_id, execution_id: invocation.execution_id,
            zone: invocation.zone, input: invocation.input, inputs: invocation.inputs, output_rule: invocation.output_rule,
            output_directory: &invocation.output_directory,
        } };
        #[cfg(windows)]
        let mut tree = None;
        let protocol = (|| -> Result<(), String> {
            // Serialize once; piping small serializer writes directly to Bun is expensive.
            let mut request = serde_json::to_vec(&request).map_err(|error| error.to_string())?;
            request.push(b'\n');
            stdin.write_all(&request).map_err(|error| error.to_string())?;
            loop {
                #[cfg(windows)]
                let message = if exit.is_none() {
                    // A descendant can inherit a pipe and keep it open even
                    // after the actual runner has exited. Do not wait for EOF
                    // from that descendant before ending the owned job.
                    exit = child.0.try_wait().map_err(|error| error.to_string())?;
                    if exit.is_some() {
                        tree = Some(job.finish());
                        if tree.as_ref().is_some_and(Result::is_err) { break; }
                        receiver.recv().ok()
                    } else {
                        match receiver.recv_timeout(std::time::Duration::from_millis(25)) {
                            Ok(message) => Some(message),
                            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => None,
                        }
                    }
                } else { receiver.recv().ok() };
                #[cfg(not(windows))]
                let message = receiver.recv().ok();
                let Some(message) = message else { break; };
                let message = message?;
                match message.get("type").and_then(Value::as_str) {
                    Some("started") if started.is_some() => started.take().unwrap()(child.0.id()),
                    Some("call") if started.is_none() && result.is_none() => {
                        let id = message.get("id").and_then(Value::as_u64).ok_or("无效 host call id")?;
                        let operation = message.get("operation").and_then(Value::as_str).ok_or("缺少 host operation")?;
                        let response = match runtime.block_on(crate::scheduler::bots::script_host::call(state, invocation.material_zone, &invocation.output_directory, operation, message.get("args").cloned().unwrap_or(Value::Null))) {
                            Ok(value) => json!({"id":id,"ok":true,"value":value}),
                            Err(error) => json!({"id":id,"ok":false,"error":error}),
                        };
                        serde_json::to_writer(&mut stdin, &response).map_err(|error| error.to_string())?;
                        stdin.write_all(b"\n").map_err(|error| error.to_string())?;
                    }
                    Some("result") if started.is_none() && result.is_none() => { result = Some(message.get("value").cloned().unwrap_or(Value::Null)); }
                    _ => return Err("无效或重复脚本协议消息。".into()),
                }
            }
            Ok(())
        })();
        drop(receiver);
        if protocol.is_err() && exit.is_none() { let _ = child.0.kill(); }
        let status = exit.map_or_else(|| child.0.wait(), Ok);
        exit = status.as_ref().ok().copied();
        drop(stdin);
        #[cfg(windows)]
        tree.unwrap_or_else(|| job.finish()).map_err(|error| diagnostic("script-tree-exit-unconfirmed", error))?;
        exit_confirmed = status.is_ok();
        if let Ok(stdout_log) = stdout_thread.join() { retain_log(&mut logs, &stdout_log); }
        if let Ok(stderr_log) = stderr_thread.join() { retain_log(&mut logs, &stderr_log); }
        protocol.map_err(|error| diagnostic("script-protocol", error))?;
        let status = status.map_err(|error| diagnostic("execution-failed", error))?;
        if !status.success() { return Err(diagnostic("script-process-failed", format!("Bun 退出：{status}"))); }
        if started.is_some() { return Err(diagnostic("script-protocol", "Bun 没有确认运行脚本")); }
        Ok(())
    })();
    let mut failure = work.err();
    if let Some(value) = result {
        let status = value.get("status").and_then(Value::as_str);
        let mut validation = if value.as_object().is_some_and(|object| object.keys().all(|key| matches!(key.as_str(), "status" | "outputs" | "failure"))) {
            None
        } else {
            Some(diagnostic("invalid-result", "脚本结果必须是仅含 status、outputs、failure 的对象"))
        };
        if let Some(files) = value.get("outputs") {
            if let Some(files) = files.as_array() {
                let mut seen = std::collections::BTreeSet::new();
                for file in files {
                    let checked = (|| -> Result<crate::scheduler::maps::ResolvedFile,String> {
                        let file: crate::scheduler::maps::ResolvedFile = serde_json::from_value(file.clone()).map_err(|error| error.to_string())?;
                        if !seen.insert(file.id.clone()) { return Err(format!("重复输出 id：{}", file.id)); }
                        if !invocation.output_rule.iter().any(|rule| rule.id == file.id) { return Err(format!("未声明的输出 id：{}", file.id)); }
                        if !Path::new(&file.path).is_absolute() { return Err(format!("输出路径必须是绝对路径：{}", file.id)); }
                        if !std::fs::metadata(&file.path).map_err(|error| format!("输出 {} 无法读取：{error}",file.id))?.is_file() { return Err(format!("输出 {} 必须是普通文件",file.id)); }
                        let opened = std::fs::File::open(&file.path).map_err(|error| format!("输出 {} 无法读取：{error}",file.id))?;
                        if !opened.metadata().map_err(|error| error.to_string())?.is_file() { return Err(format!("输出 {} 必须是普通文件",file.id)); }
                        Ok(file)
                    })();
                    match checked { Ok(file) => outputs.push(file), Err(message) => { validation.get_or_insert_with(|| diagnostic("invalid-output", message)); } }
                }
            } else { validation = Some(diagnostic("invalid-output", "outputs 必须是数组")); }
        }
        if status == Some("success") && invocation.output_rule.iter().any(|rule| !outputs.iter().any(|file| file.id == rule.id)) {
            validation.get_or_insert_with(|| diagnostic("missing-output", "成功结果缺少声明的输出文件"));
        }
        let script_failure = value.get("failure").filter(|failure| failure.is_object()).cloned();
        if failure.is_none() {
            failure = match status {
                Some("success") => validation.take(),
                Some("failure") => Some(script_failure.clone().unwrap_or_else(|| diagnostic("script-failed", "脚本返回 failure"))),
                _ => Some(diagnostic("invalid-result", "脚本结果必须包含 status: success 或 failure")),
            };
        } else if let (Some(failure), Some(script_failure)) = (&mut failure, script_failure) {
            failure["scriptFailure"] = script_failure;
        }
        if let (Some(failure), Some(validation)) = (&mut failure, validation) { failure["outputValidation"] = validation; }
    } else if failure.is_none() { failure = Some(diagnostic("missing-result", "脚本没有返回结果")); }
    if let Some(failure) = &mut failure { if !logs.is_empty() { failure["logs"] = String::from_utf8_lossy(&logs).into_owned().into(); } }
    Outcome { failure, outputs, pid, exit, exit_confirmed }
}

pub(crate) async fn launch_standalone(state: AppState, script: String, zone: String, input: String, inputs: Vec<ResolvedFile>)
    -> Result<(u32, tokio::task::JoinHandle<Outcome>), ScriptLaunchError>
{
    let task_failed = |error| ScriptLaunchError::Unknown {
        failure: diagnostic("execution-failed", error), pid: None, exit: None,
    };
    let runtime = tokio::runtime::Handle::current();
    let prepared = {
        let state = state.clone();
        tokio::task::spawn_blocking(move || prepare_script(&state, &script)).await.map_err(task_failed)??
    };
    let (started, receipt) = tokio::sync::oneshot::channel();
    let execution = tokio::task::spawn_blocking(move || {
        let execution_id = crate::chats::new_creation_id();
        let invocation = Invocation {
            run_id: None, execution_id: &execution_id, zone: &zone, input: &input, inputs: &inputs,
            output_rule: &[], material_zone: &zone, output_directory: Path::new(&zone).join(".trigger").join(&execution_id),
        };
        execute(&state, invocation, prepared, runtime, Weak::new(), |pid| { let _ = started.send(pid); })
    });
    match receipt.await {
        Ok(pid) => Ok((pid, execution)),
        Err(_) => {
            let outcome = execution.await.map_err(task_failed)?;
            let failure = outcome.failure.expect("execution without the start receipt is not successful");
            Err(ScriptLaunchError::Unknown { failure, pid: outcome.pid, exit: outcome.exit })
        }
    }
}

#[cfg(windows)]
pub(crate) struct DurableInvocation {
    pub(crate) call_id: Option<String>,
    pub(crate) attempt_id: String,
    pub(crate) cwd: String,
    pub(crate) material_zone: String,
    pub(crate) input: String,
    pub(crate) inputs: Vec<ResolvedFile>,
    pub(crate) parameters: std::collections::BTreeMap<String, Value>,
    pub(crate) text_parameters: std::collections::BTreeSet<String>,
    pub(crate) output_rule: Vec<crate::scheduler::maps::OutputRule>,
}

#[cfg(windows)]
pub(crate) struct DurableScript {
    pub(crate) started: tokio::sync::oneshot::Receiver<u32>,
    pub(crate) result: tokio::task::JoinHandle<Result<Outcome, String>>,
}

#[cfg(windows)]
pub(crate) fn run_durable(state: AppState, mut request: DurableInvocation, prepared: PreparedScript) -> DurableScript {
    use sha2::{Digest, Sha256};
    let (sender, started) = tokio::sync::oneshot::channel();
    let runtime = tokio::runtime::Handle::current();
    let result = tokio::task::spawn_blocking(move || {
        crate::zones::browse::checked_root(&request.cwd).map_err(|error| error.message())?;
        let directory = Path::new(&request.material_zone).join(".manager-zone").join(".workflow-durable")
            .join(format!("{:x}", Sha256::digest(request.attempt_id.as_bytes())));
        for (index, (id, document)) in request.parameters.into_iter().enumerate() {
            let publish = |extension, bytes: &[u8]| crate::scheduler::bots::script_host::publish_material(
                &request.material_zone, &directory, &format!("parameter-{index}.{extension}"), bytes).map_err(|error| error.to_string());
            let path = if request.text_parameters.contains(&id) {
                publish("txt", document.as_str().ok_or("text parameter is not a string")?.as_bytes())?
            } else {
                let bytes = serde_json::to_vec_pretty(&document).map_err(|error| error.to_string())?;
                publish("json", &bytes)?
            };
            request.inputs.push(ResolvedFile { id, path });
        }
        let invocation = Invocation {
            run_id: request.call_id.as_deref(), execution_id: &request.attempt_id, zone: &request.cwd,
            input: &request.input, inputs: &request.inputs, output_rule: &request.output_rule,
            material_zone: &request.material_zone, output_directory: directory,
        };
        Ok(execute(&state, invocation, prepared, runtime, Weak::new(), |pid| { let _ = sender.send(pid); }))
    });
    DurableScript { started, result }
}

pub(super) fn launch(state: AppState, run: Run, node_id: String, prepared: PreparedScript, input: String) {
    let execution = run.nodes[&node_id].execution.as_ref().expect("saved script execution").clone();
    let script = execution.script().expect("only TS targets launch");
    let started_at = match script.lifecycle { Lifecycle::Running { started_at } => started_at, _ => unreachable!("new script must be running") };
    let binding = script.script.clone();
    let live = state.runs.script_output.start(&run.id, &node_id, &execution.id);
    tokio::spawn(async move {
        let runtime = tokio::runtime::Handle::current();
        let owned = state.clone();
        let run_id = run.id.clone();
        let execution_id = execution.id.clone();
        let executing = live.clone();
        let outcome = tokio::task::spawn_blocking(move || {
            let invocation = Invocation {
                run_id: Some(&run.id), execution_id: &execution.id, zone: &execution.zone, input: &input,
                inputs: execution.inputs.as_deref().unwrap_or_default(), output_rule: execution.output_rule.as_deref().unwrap_or_default(),
                material_zone: &run.zone, output_directory: Path::new(&run.zone).join(".manager-zone").join(".workflow").join(&run.id).join(&execution.id),
            };
            execute(&owned, invocation, prepared, runtime, executing, |_| {})
        }).await;
        let Outcome { failure, outputs, .. } = outcome.unwrap_or_else(|error| Outcome { failure: Some(diagnostic("execution-failed", error)), outputs: Vec::new(), pid: None, exit: None, exit_confirmed: false });
        if let Some(tail) = live.upgrade() { tail.lock().unwrap().end(failure.is_none()); }
        let ended_at = now().max(started_at);
        let (lifecycle, body, can_complete) = match failure {
            Some(failure) => {
                let body = format!("TypeScript {binding} 失败；未自动完成节点，也未回滚实际效果。\n{failure}");
                (Lifecycle::Failed { started_at, ended_at, failure }, body, false)
            }
            None => (Lifecycle::Succeeded { started_at, ended_at }, format!("TypeScript {binding} 成功；输出已验证，尚待 manager 显式 complete。"), true),
        };
        if let Err(error) = reports::submit(state, run_id.clone(), node_id.clone(), execution_id.clone(), reports::ReportSubmission {
            origin: reports::ReportOrigin::Script(lifecycle), body, can_complete, outputs,
        }).await {
            let message = match error {
                crate::report_delivery::SubmitError::Save(message) => message,
                crate::report_delivery::SubmitError::Authentication(error) => error.credential_code().to_owned(),
                crate::report_delivery::SubmitError::Internal(error) => error.to_string(),
            };
            eprintln!("[workflow] run={run_id} node={node_id} execution={execution_id} script-report-save-failed={message}；不重投业务或伪造成功报告。");
        }
    });
}
