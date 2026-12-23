//! Trusted local code, not a sandbox. The private Job owns the Worker, never
//! a durable Agent. Only protocol frames cross into the backend's diagnostics.
use std::{
    collections::HashMap, ffi::OsStr, io::{self, BufRead, BufReader, PipeReader, PipeWriter, Read, Write},
    sync::{Arc, mpsc, atomic::{AtomicBool, Ordering}}, thread, time::Duration,
};
use anyhow::{Context, Result, bail};
use futures_util::future::BoxFuture;
use tokio::sync::Mutex;
use crate::{Config, config::{AgentHostConfig, NodeStartupError}, node::resolve_node, windows_owned_runtime::WindowsOwnedRuntime};
use super::{
    HerdrError, NativeSession, herdr_host::{AgentHost, HarnessStartOutcome, AgentTarget, LaunchProof,
        LaunchRequest, LaunchResult, LaunchVerificationError, OwnerEvidence, StartError},
    launch::{CONNECT_ARGO_ENTRYPOINT_ENV, LAUNCH_ID_ENV},
};

mod process;

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Binding {
    target: Option<Controls>,
    pid: Option<u32>,
    #[serde(default)]
    allow_descendants: bool,
    #[serde(default)]
    focus: bool,
    #[serde(default)]
    close: bool,
}

#[derive(serde::Deserialize)]
struct Controls {
    data: serde_json::Value,
    focus: bool,
    close: bool,
}

type Bindings = tokio::sync::mpsc::UnboundedSender<Binding>;

const REBUILD_LIMIT: u8 = 3;
const EXHAUSTED: &str = "AgentHost Worker 重建预算已耗尽，请重启后端";

pub(super) struct Worker {
    settings: Arc<Settings>,
    state: Mutex<Supervisor>,
}

struct Settings {
    host_entry_error: Option<String>,
    roots: crate::paths::Roots,
    node: std::path::PathBuf,
    minimum_node: semver::Version,
    cwd: std::path::PathBuf,
    active: String,
    init: Vec<u8>,
}

struct Supervisor {
    remaining: u8,
    current: Option<Generation>,
}

struct Generation {
    input: PipeWriter,
    next_id: u64,
    session: Arc<std::sync::Mutex<Option<Session>>>,
}

struct Session {
    process: WindowsOwnedRuntime,
    pending: HashMap<u64, Pending>,
}

struct Pending {
    bindings: Option<Bindings>,
    reply: tokio::sync::oneshot::Sender<String>,
}

impl Generation {
    fn alive(&self) -> bool {
        use std::os::windows::io::{AsHandle, AsRawHandle};
        use windows_sys::Win32::{Foundation::WAIT_TIMEOUT, System::Threading::WaitForSingleObject};
        self.session.lock().unwrap().as_ref().is_some_and(|session| {
            // SAFETY: the generation owns this handle through the zero-time wait.
            unsafe { WaitForSingleObject(session.process.as_handle().as_raw_handle(), 0) == WAIT_TIMEOUT }
        })
    }
}

// Cancelling an unfinished call retires its generation just like a broken
// pipe. No other outstanding operation can be replayed on the replacement.
struct InFlight {
    session: Arc<std::sync::Mutex<Option<Session>>>,
    id: u64,
}

impl Drop for InFlight {
    fn drop(&mut self) {
        let mut session = self.session.lock().unwrap();
        if session.as_ref().is_some_and(|s| s.pending.contains_key(&self.id)) {
            session.take();
        }
    }
}

fn read_frame(output: &mut BufReader<PipeReader>) -> io::Result<String> {
    let mut line = String::new();
    output.by_ref().take(256 * 1024).read_line(&mut line)?;
    if line.pop() != Some('\n') { return Err(io::ErrorKind::InvalidData.into()); }
    Ok(line)
}

impl Session {
    fn route(&mut self, mut line: String) -> io::Result<()> {
        let (prefix, frame) = line.split_once(':').ok_or(io::ErrorKind::InvalidData)?;
        let id = prefix.parse::<u64>().map_err(|_| io::ErrorKind::InvalidData)?;
        if let Some(binding) = frame.strip_prefix("bind:") {
            let sender = self.pending.get(&id).and_then(|p| p.bindings.as_ref()).ok_or(io::ErrorKind::InvalidData)?;
            sender.send(serde_json::from_str(binding)?).map_err(|_| io::ErrorKind::BrokenPipe)?;
        } else {
            let pending = self.pending.remove(&id).ok_or(io::ErrorKind::InvalidData)?;
            line.drain(..=prefix.len());
            let _ = pending.reply.send(line);
        }
        Ok(())
    }
}

impl std::fmt::Debug for Worker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Worker").finish_non_exhaustive()
    }
}

impl Worker {
    pub(super) fn start(config: &Config, host: &AgentHostConfig) -> Result<Self> {
        let node = config.node.as_deref().and_then(resolve_node).context(NodeStartupError("AgentHost 需要可执行的 environment.core.node"))?;
        let settings = Arc::new(Settings {
            host_entry_error: config.source.host_entry_error.clone(),
            roots: config.roots.clone(), node, minimum_node: config.toolchain.node.minimum_version.clone(),
            cwd: config.base_directory.clone(), active: host.active.clone(),
            init: serde_json::to_vec(&host.implementations[&host.active])?,
        });
        let current = Some(settings.spawn()?);
        Ok(Self { settings, state: Mutex::new(Supervisor { remaining: REBUILD_LIMIT, current }) })
    }

    async fn request(&self, bytes: Vec<u8>, owner: Option<&Target>, bindings: Option<Bindings>) -> Result<String, HerdrError> {
        let mut state = self.state.lock().await;
        let generation = match state.current.take().filter(Generation::alive) {
            Some(current) => current,
            None if state.remaining == 0 => {
                eprintln!("{EXHAUSTED}");
                return Err(HerdrError::NotStarted(EXHAUSTED.into()));
            }
            None => {
                state.remaining -= 1;
                let settings = self.settings.clone();
                tokio::task::spawn_blocking(move || settings.spawn()).await.ok().and_then(Result::ok)
                    .ok_or_else(|| HerdrError::NotStarted(if state.remaining == 0 { EXHAUSTED.into() }
                        else { format!("AgentHost Worker 重建失败，剩余 {} 次", state.remaining) }))?
            }
        };
        // Never rely on liveness observed before queuing or rebuilding.
        if owner.is_some_and(|target| target.revoked.load(Ordering::Acquire) || target.proof.live_pid().is_none()) {
            state.current = Some(generation);
            return Err(HerdrError::NativeSessionMismatch);
        }
        // Serialize writes, not host operations. Each binding and final reply
        // is routed to the caller that issued this generation-local ID.
        let interrupted = || HerdrError::Unavailable("AgentHost Worker 回执中断".into());
        let Generation { mut input, next_id: id, session } = generation;
        let (reply, rx) = tokio::sync::oneshot::channel();
        session.lock().unwrap().as_mut().ok_or_else(interrupted)?.pending.insert(id, Pending { bindings, reply });
        let _flight = InFlight { session: session.clone(), id };
        let input = tokio::task::spawn_blocking(move || -> io::Result<_> {
            write!(input, "{id}:")?;
            input.write_all(&bytes)?;
            input.write_all(b"\n")?;
            Ok(input)
        }).await.ok().and_then(Result::ok).ok_or_else(interrupted)?;
        state.current = Some(Generation { input, next_id: id + 1, session });
        drop(state);
        rx.await.map_err(|_| interrupted())
    }
}

impl Settings {
    fn spawn(self: &Arc<Self>) -> Result<Generation> {
        let args = ["--input-type=module", "--eval", include_str!("worker.mjs")].map(OsStr::new);
        let mut process = WindowsOwnedRuntime::spawn(&self.node, &self.cwd, &args)
            .context(NodeStartupError("无法启动 environment.core.node AgentHost Worker"))?;
        let mut stderr = process.stderr.take().unwrap();
        thread::spawn(move || io::copy(&mut stderr, &mut io::sink()));
        let mut input = process.stdin.take().unwrap();
        let mut output = BufReader::new(process.stdout.take().unwrap());
        let session = Arc::new(std::sync::Mutex::new(Some(Session { process, pending: HashMap::new() })));
        let reader = Arc::downgrade(&session);
        let settings = Arc::clone(self);
        let (tx, rx) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let hello = read_frame(&mut output).and_then(|line| {
                let minimum = &settings.minimum_node;
                if let Ok(actual) = serde_json::from_str::<semver::Version>(&line)
                    && actual.cmp_precedence(minimum).is_lt()
                {
                    eprintln!("[pi-argonauts] 警告：core.node 的 Node.js 版本 {actual} 低于 {minimum}，仍将尝试加载 AgentHost。");
                }
                input.write_all(&settings.init)?;
                input.write_all(b"\n")?;
                read_frame(&mut output)
            });
            if tx.send(hello.map(|line| (input, line))).is_err() { return; }
            // The reader must not keep the private Job alive while idle.
            loop {
                let frame = read_frame(&mut output);
                let Some(session) = reader.upgrade() else { return; };
                let mut guard = session.lock().unwrap();
                let Some(live) = guard.as_mut() else { return; };
                if frame.and_then(|line| live.route(line)).is_err() {
                    guard.take();
                    return;
                }
            }
        });
        let (input, line) = rx.recv_timeout(Duration::from_secs(10))
            .context("environment.core.node AgentHost Worker 初始化未完成")?
            .context("environment.core.node AgentHost Worker 初始化响应无效")?;
        match line.as_str() {
            "typescript" => Err(NodeStartupError("environment.core.node: TypeScript 原生类型擦除不可用").into()),
            "ready" => Ok(Generation { input, next_id: 1, session }),
            phase @ ("entry" | "default export" | "launch" | "config" | "focus" | "close") =>
                bail!("AgentHost {}: {phase} 验证或加载失败", self.active),
            _ => bail!("environment.core.node AgentHost Worker 初始化响应无效"),
        }
    }

}

// A target never leaves its creating host. Only opaque JSON and the pinned
// process survive a Worker generation; neither belongs to durable history.
struct Target {
    proof: Arc<Proof>,
    revoked: AtomicBool,
}

struct Proof {
    worker: Arc<Worker>,
    process: Option<process::Process>,
    descendant: std::sync::OnceLock<process::Process>,
    allow_descendants: bool,
    issued: std::time::SystemTime,
    data: Option<Controls>,
    missing_controls: Option<&'static str>,
}

impl LaunchProof for Target {
    fn missing_controls(&self) -> Option<&'static str> { self.proof.missing_controls }

    fn target(self: Arc<Self>) -> Option<Arc<dyn AgentTarget>> {
        self.proof.data.as_ref()?;
        Some(self)
    }

    fn verify<'a>(&'a self, owner: OwnerEvidence<'a>) -> BoxFuture<'a, Result<NativeSession, LaunchVerificationError>> {
        Box::pin(self.proof.verify(owner))
    }
}

impl Proof {
    async fn verify(&self, owner: OwnerEvidence<'_>) -> Result<NativeSession, LaunchVerificationError> {
        let root = self.live_pid().ok_or(LaunchVerificationError::Ended)?;
        if let Some(agent) = self.descendant.get() { return agent.verify(owner).await; }
        if self.allow_descendants && root != owner.pid {
            let pid = owner.pid;
            let child = process::Process::pin(pid, self.issued).ok_or(LaunchVerificationError::Ended)?;
            if !tokio::task::spawn_blocking(move || super::launch::process_is_descendant(root, pid)).await.unwrap_or(false) {
                return Err(HerdrError::NativeSessionMismatch.into());
            }
            return self.descendant.get_or_init(|| child).verify(owner).await;
        }
        self.process.as_ref().unwrap().verify(owner).await
    }

    fn live_pid(&self) -> Option<u32> {
        if let Some(agent) = self.descendant.get() { agent.live_pid()?; }
        self.process.as_ref()?.live_pid()
    }
}

impl Target {
    fn new(proof: Proof) -> Self { Self { proof: Arc::new(proof), revoked: AtomicBool::new(false) } }

    async fn control(&self, operation: &'static str) -> Result<(), HerdrError> {
        #[derive(serde::Serialize)]
        struct Command<'a> { operation: &'static str, target: &'a serde_json::Value, pid: u32 }
        let pid = self.proof.live_pid().ok_or(HerdrError::NativeSessionMismatch)?;
        let controls = self.proof.data.as_ref().unwrap();
        if !(if operation == "focus" { controls.focus } else { controls.close }) {
            return Err(HerdrError::Unsupported(operation));
        }
        let bytes = serde_json::to_vec(&Command { operation, target: &controls.data, pid }).expect("stored JSON target");
        let line = tokio::time::timeout(Duration::from_secs(30), self.proof.worker.request(bytes, Some(self), None))
            .await.map_err(|_| HerdrError::Timeout(operation))??;
        match line.as_str() {
            "ok" if operation == "close" => {
                let agent = self.proof.descendant.get().or(self.proof.process.as_ref()).unwrap();
                if agent.exited().await { Ok(()) }
                else { Err(HerdrError::Unavailable("AgentHost 已回执关闭，但未确认目标进程退出".into())) }
            }
            "ok" => Ok(()),
            "unsupported" => Err(HerdrError::Unsupported(operation)),
            "refused" => Err(HerdrError::CommandFailed { command: operation, message: "AgentHost 拒绝操作此目标".into() }),
            _ => Err(HerdrError::Unavailable(format!("AgentHost {operation} 回执不确定"))),
        }
    }
}

impl AgentTarget for Target {
    fn ended(&self) -> bool { self.proof.process.is_some() && self.proof.live_pid().is_none() }
    fn supports_focus(&self) -> bool { self.proof.data.as_ref().is_some_and(|controls| controls.focus) }
    fn revoke_pending(&self) { self.revoked.store(true, Ordering::Release); }
    fn for_next_admission(self: Arc<Self>) -> Option<Arc<dyn AgentTarget>> {
        Some(Arc::new(Self { proof: self.proof.clone(), revoked: AtomicBool::new(false) }))
    }
    fn focus(&self) -> BoxFuture<'_, Result<(), HerdrError>> { Box::pin(self.control("focus")) }
    fn close(&self) -> BoxFuture<'_, Result<(), HerdrError>> { Box::pin(self.control("close")) }
}

impl AgentHost for Worker {
    fn launch<'a>(self: Arc<Self>, request: LaunchRequest<'a>) -> BoxFuture<'a, LaunchResult> {
        Box::pin(async move {
            if let Some(message) = &self.settings.host_entry_error {
                return Err((StartError::Harness(HerdrError::NotStarted(message.clone())), HarnessStartOutcome::NotStarted));
            }
            let bootstrap = request.bootstrap;
            let mut payload = serde_json::json!({
                "harness":request.kind, "args":request.args, "cwd":request.cwd, "title":request.title,
                "env":{
                    (LAUNCH_ID_ENV):bootstrap.launch_id,
                    (CONNECT_ARGO_ENTRYPOINT_ENV):bootstrap.connect_argo_entrypoint,
                },
            });
            let entry = |key| self.settings.roots.environment_entry(key)
                .map(|path| path.filter(|p| p.is_absolute()))
                .map_err(|error| (StartError::Harness(HerdrError::NotStarted(error.to_string())), HarnessStartOutcome::NotStarted));
            let omp = request.kind == "omp";
            if let Some(path) = entry(if omp { "core.omp" } else { "core.pi" })? {
                payload["harnessPath"] = serde_json::json!(path);
            }
            if let Some(path) = entry(if omp { "core.bun" } else { "core.node" })? {
                payload[if omp { "bunPath" } else { "nodePath" }] = serde_json::json!(path);
            }
            let bytes = serde_json::to_vec(&payload).expect("launch fields are strings");
            let issued = std::time::SystemTime::now();
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            let exchange = tokio::time::timeout(Duration::from_secs(30), self.request(bytes, None, Some(tx)));
            let mut data = None;
            let mut publish = Some(request.on_bound);
            let mut pinned = false;
            // Drain every binding, including one queued just before the final
            // line or EOF. Publish the process as soon as independent proof is
            // available, so admission need not wait for the host's receipt.
            let (reply, ()) = tokio::join!(exchange, async {
                while let Some(binding) = rx.recv().await {
                    if let Some(target) = binding.target { data = Some(target); }
                    if let Some(pid) = binding.pid {
                        let process = process::Process::pin(pid, issued);
                        pinned = process.is_some();
                        let missing_controls = match (binding.focus, binding.close) {
                            (true, true) => Some("启动回执丢失，终端定位和关闭已不可用。请手动检查终端。"),
                            (true, false) => Some("启动回执丢失，终端定位已不可用。请手动检查终端。"),
                            (false, true) => Some("启动回执丢失，终端关闭已不可用。请手动检查终端。"),
                            (false, false) => None,
                        };
                        let proof = Proof { worker: self.clone(), process, issued, data: data.take(), missing_controls,
                            allow_descendants: binding.allow_descendants, descendant: Default::default() };
                        publish.take().unwrap()(Arc::new(Target::new(proof))).await;
                    }
                }
            });
            if let Ok(Err(error @ HerdrError::NotStarted(_))) = reply {
                return Err((StartError::Harness(error), HarnessStartOutcome::NotStarted));
            }
            let line = reply.as_ref().ok().and_then(|line| line.as_deref().ok());
            if let Some(publish) = publish {
                #[derive(serde::Deserialize)]
                struct Plan { terminal: process::Terminal }
                let process = if let Some(plan) = line.and_then(|text| serde_json::from_str::<Plan>(text).ok()) {
                    Some(plan.terminal.start(request.args, request.cwd, request.title, request.bootstrap).map_err(|error| (
                        StartError::Harness(HerdrError::NotStarted(format!("无法启动独立终端：{error}"))),
                        HarnessStartOutcome::NotStarted,
                    ))?)
                } else { None };
                let started = process.is_some();
                if started || data.is_some() {
                    publish(Arc::new(Target::new(Proof { worker: self.clone(), process, issued, data,
                        allow_descendants: false, descendant: Default::default(), missing_controls: None }))).await;
                }
                if started { return Ok(HarnessStartOutcome::Started); }
            } else if !pinned && line == Some("started") {
                return Err((StartError::Harness(HerdrError::Unavailable("无法确认 AgentHost 启动的进程".into())),
                    HarnessStartOutcome::Started));
            }
            if let Some(payload) = line.and_then(|reply| reply.strip_prefix("workspace:"))
                && let Ok(failure) = serde_json::from_str(payload)
            {
                return Err((StartError::Workspace(HerdrError::Workspace(failure)), HarnessStartOutcome::NotStarted));
            }
            match line {
                Some("started") => Ok(HarnessStartOutcome::Started),
                Some(reason @ ("placement" | "ambiguous" | "unavailable")) => {
                    let message = match reason {
                        "ambiguous" => "AgentHost 展示位置重名，无法唯一选择",
                        "unavailable" => "AgentHost 展示位置不可用",
                        _ => "AgentHost 无法确认本机展示位置",
                    };
                    Err((StartError::Tab(HerdrError::NotStarted(message.into())), HarnessStartOutcome::NotStarted))
                }
                Some("not_started") => Err((StartError::Harness(HerdrError::HarnessStartRejected {
                    message: "AgentHost 拒绝启动".into(),
                }), HarnessStartOutcome::NotStarted)),
                _ => Err((StartError::Harness(HerdrError::Unavailable("AgentHost 启动回执不确定".into())), HarnessStartOutcome::Unknown)),
            }
        })
    }
}
