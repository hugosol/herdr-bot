//! Trusted local code, not a sandbox. The private Job owns the Worker, never
//! a durable Chat. Only protocol frames cross into the backend's diagnostics.
use std::{
    ffi::OsStr, io::{self, BufRead, BufReader, PipeReader, PipeWriter, Read, Write},
    sync::{Arc, mpsc}, thread, time::Duration,
};
use anyhow::{Context, Result, bail};
use futures_util::future::BoxFuture;
use tokio::sync::Mutex;
use crate::{Config, config::AgentHostConfig, node::resolve_node, windows_owned_runtime::WindowsOwnedRuntime};
use super::{
    HerdrError, herdr_host::{AgentHost, AgentLaunchEffect, LaunchRequest, LaunchResult, StartError},
    launch::{CONNECT_BOT_ENTRYPOINT_ENV, LAUNCH_ID_ENV},
};

mod process;

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
enum ProcessReceipt {
    Terminal(process::Terminal),
    Pid(u32),
}

pub(super) struct Worker {
    _process: WindowsOwnedRuntime,
    channel: Mutex<Option<Channel>>,
}

struct Channel {
    input: PipeWriter,
    output: BufReader<PipeReader>,
}

impl Channel {
    fn exchange(mut self, bytes: &[u8]) -> io::Result<(Self, String)> {
        self.input.write_all(bytes)?;
        self.input.write_all(b"\n")?;
        let mut line = String::new();
        self.output.by_ref().take(256 * 1024).read_line(&mut line)?;
        if !line.ends_with('\n') { return Err(io::ErrorKind::InvalidData.into()); }
        line.pop();
        Ok((self, line))
    }
}

impl std::fmt::Debug for Worker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Worker").finish_non_exhaustive()
    }
}

impl Worker {
    pub(super) fn start(config: &Config, host: &AgentHostConfig) -> Result<Self> {
        let node = config.node.as_deref().and_then(resolve_node).context("AgentHost 需要可执行的 core.node")?;
        let required = if config.pi_durable.is_some() {
            let manifest: serde_json::Value = serde_json::from_str(include_str!("../../../pi-durable/package.json"))?;
            manifest["engines"]["node"].as_str().context("pi-durable 缺少 Node 版本要求")?.to_owned()
        } else { String::new() };
        let args = ["--input-type=module", "--eval", include_str!("worker.mjs"), "--", &required].map(OsStr::new);
        let mut process = WindowsOwnedRuntime::spawn(&node, &config.base_directory, &args)
            .context("无法启动 core.node AgentHost Worker")?;
        let mut stderr = process.stderr.take().unwrap();
        thread::spawn(move || io::copy(&mut stderr, &mut io::sink()));
        let channel = Channel {
            input: process.stdin.take().unwrap(),
            output: BufReader::new(process.stdout.take().unwrap()),
        };
        let init = serde_json::to_vec(&host.implementations[&host.active])?;
        let (tx, rx) = mpsc::sync_channel(1);
        thread::spawn(move || tx.send(channel.exchange(&init)));
        let (channel, line) = rx.recv_timeout(Duration::from_secs(10))
            .context("core.node AgentHost Worker 初始化未完成")?
            .context("core.node AgentHost Worker 初始化响应无效")?;
        match line.as_str() {
            "version" => bail!("core.node: pi-durable 需要 Node {required}"),
            "typescript" => bail!("core.node: TypeScript 原生类型擦除不可用"),
            "ready" => Ok(Self { _process: process, channel: Mutex::new(Some(channel)) }),
            phase @ ("entry" | "default export" | "launch" | "config" | "focus" | "close") =>
                bail!("AgentHost {}: {phase} 验证或加载失败", host.active),
            _ => bail!("core.node AgentHost Worker 初始化响应无效"),
        }
    }

    async fn request(&self, bytes: Vec<u8>) -> Option<String> {
        // One owner per exchange. A timeout or broken frame retires the pipes:
        // a late reply can neither satisfy the next launch nor cause a replay.
        let mut slot = self.channel.lock().await;
        let channel = slot.take()?;
        let (channel, reply) = tokio::task::spawn_blocking(move || channel.exchange(&bytes)).await.ok()?.ok()?;
        *slot = Some(channel);
        Some(reply)
    }
}

impl AgentHost for Worker {
    fn launch<'a>(self: Arc<Self>, request: LaunchRequest<'a>) -> BoxFuture<'a, LaunchResult> {
        Box::pin(async move {
            let bootstrap = request.bootstrap;
            let bytes = serde_json::to_vec(&serde_json::json!({
                "agent":request.kind, "args":request.args, "cwd":request.cwd, "title":request.title,
                "env":{
                    (LAUNCH_ID_ENV):bootstrap.launch_id,
                    (CONNECT_BOT_ENTRYPOINT_ENV):bootstrap.connect_bot_entrypoint,
                },
            })).expect("launch fields are strings");
            let issued = std::time::SystemTime::now();
            let reply = tokio::time::timeout(Duration::from_secs(30), self.request(bytes)).await;
            match reply.as_ref().ok().and_then(|line| line.as_deref()) {
                Some(line) if line.starts_with('{') && let Ok(receipt) = serde_json::from_str::<ProcessReceipt>(line) => {
                    let process = match receipt {
                        ProcessReceipt::Terminal(plan) => plan.start(&request).map_err(|error| (
                            StartError::Agent(HerdrError::NotStarted(format!("无法启动独立终端：{error}"))),
                            AgentLaunchEffect::NotStarted,
                        ))?,
                        ProcessReceipt::Pid(pid) => process::Process::pin(pid, issued).ok_or_else(|| (
                            StartError::Agent(HerdrError::Unavailable("无法确认 AgentHost 启动的进程".into())),
                            AgentLaunchEffect::Started,
                        ))?,
                    };
                    (request.on_bound)(Arc::new(process)).await;
                    Ok(AgentLaunchEffect::Started)
                }
                Some("started") => Ok(AgentLaunchEffect::Started),
                Some("not_started") => Err((StartError::Agent(HerdrError::AgentStartRejected {
                    message: "AgentHost 拒绝启动".into(),
                }), AgentLaunchEffect::NotStarted)),
                _ => Err((StartError::Agent(HerdrError::Unavailable("AgentHost 启动回执不确定".into())), AgentLaunchEffect::Unknown)),
            }
        })
    }
}
