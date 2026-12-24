//! Managed direct Agents use a private Windows Job and a structured Node pipe.
use std::{
    collections::{HashMap, VecDeque},
    convert::Infallible,
    ffi::OsStr,
    io::{self, BufRead, BufReader, PipeWriter, Read, Write},
    os::windows::io::{AsHandle, AsRawHandle},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::{AtomicU64, Ordering}},
    time::Duration,
};

use axum::{
    Json, Router,
    extract::{Path as AgentPath, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response, sse::{Event, KeepAlive, Sse}},
    routing::{get, post},
};
use futures_util::{Stream, StreamExt, stream};
use serde::{Deserialize, Serialize};
use tokio::sync::{oneshot, watch};
use windows_sys::Win32::{Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT}, System::Threading::{GetExitCodeProcess, GetProcessId, WaitForSingleObject}};

use crate::node::resolve_node;
use crate::{AppState, Config, agents, tasks::{Harness, TaskType, TriggerConfig}, config::PiDurableConfig, controllers::{rejected, rejected_owned, responses::HttpError}, files::FileStore, runs::launch::Binding, windows_owned_runtime::{StorageLease, WindowsOwnedRuntime}};

// Readiness includes cold Node module loading, model setup, and opening SQLite.
const READY_TIMEOUT: Duration = Duration::from_secs(30);
const EXIT_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_FRAME: u64 = 4 * 1024 * 1024;
const INPUT_TIMEOUT: Duration = Duration::from_secs(5);
const MESSAGE_WINDOW: usize = 100;
const MAX_INPUT: usize = 64 * 1024;
const DATABASE: &str = "conversation.sqlite";

pub(crate) mod history;
mod map;
pub(crate) use map::{SchedulerMap, check_map_runtime, map_receipt, start_map, supported_thinking};
pub(crate) mod native;
mod external_task;

const ABORT_TIMEOUT: Duration = Duration::from_secs(3);

type PendingReplies<T> = Mutex<HashMap<u64, oneshot::Sender<T>>>;
type FocusReplies = Mutex<HashMap<u64, (u64, oneshot::Sender<bool>)>>;

use crate::config::keys::NATIVE_MODULE as NATIVE_WORKFLOW_MODULE;

pub(crate) struct Runtime {
    db: tokio_rusqlite::Connection,
    config: Option<PiDurableConfig>,
    cli: PathBuf,
    auth_error: Option<String>,
    workflow_error: Option<String>,
    proxy: Result<Option<String>, FailureCode>,
    agents: Mutex<HashMap<String, Arc<Agent>>>,
    host: std::sync::OnceLock<std::sync::Weak<AppState>>,
    native_launches: Option<native::Launches>,
}

impl Runtime {
    pub(crate) fn new(config: &Config, db: tokio_rusqlite::Connection) -> Self {
        let project = config.roots.resolve(Path::new("${core.roots.project}"), &config.base_directory);
        let root = project.as_deref().unwrap_or(&config.base_directory);
        let cli = root.join("lib/pi-durable.mjs");
        let cli = if cli.is_file() { cli } else { root.join("pi-durable/dist/cli.mjs") };
        let proxy = match config.feature_error("core.server.proxy") {
            Some(_) => Err(FailureCode::ProxyConfiguration),
            None => Ok(config.proxy.clone()),
        };
        Self { db, config: config.pi_durable.clone(), cli, proxy, agents: Mutex::default(),
            auth_error: config.feature_error(crate::config::keys::AUTH_FILE).map(str::to_owned),
            workflow_error: config.feature_error(NATIVE_WORKFLOW_MODULE).map(str::to_owned),
            host: std::sync::OnceLock::new(),
            native_launches: config.pi_durable.as_ref()
                .filter(|config| config.native_workflow.is_some()).map(native::Launches::new) }
    }

    fn missing_workflow(&self) -> String {
        self.workflow_error.clone().unwrap_or_else(|| format!("请配置 {NATIVE_WORKFLOW_MODULE}。"))
    }

    fn check_proxy(&self) -> Result<(), (&'static str, String)> {
        self.proxy.as_ref().map(drop).map_err(|code| ("proxy-configuration", code.failure().message.into()))
    }

    pub(crate) fn attach(&self, state: &Arc<AppState>) { let _ = self.host.set(Arc::downgrade(state)); }

    fn get(&self, id: &str) -> Option<Arc<Agent>> {
        self.agents.lock().unwrap().get(id).cloned()
    }

    pub(crate) fn is_chief(&self, id: &str) -> bool {
        self.get(id).is_some_and(|agent| agent.purpose == Some(Purpose::Chief) && agent.ready())
    }

    pub(crate) fn trigger_message_supported(&self, id: &str) -> Option<bool> {
        self.agents.lock().unwrap().get(id).map(|agent| agent.purpose == Some(Purpose::Chief))
    }
}

#[derive(Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Purpose { Chief, Manager }

#[derive(Clone, Copy, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum RuntimeKind { #[default] Legacy, Native }

impl RuntimeKind {
    fn selected(purpose: Option<Purpose>, config: &PiDurableConfig) -> Self {
        if purpose.is_some() && config.native_workflow.is_some() { Self::Native } else { Self::Legacy }
    }

    fn is_legacy(&self) -> bool { *self == Self::Legacy }
}

struct Agent {
    id: String,
    run_id: String,
    launch: Launch,
    cwd: String,
    purpose: Option<Purpose>,
    instructions: Option<String>,
    resume_conversation: Option<u64>,
    launch_run_id: Option<String>,
    receipts: Mutex<HashMap<u64, oneshot::Sender<(String, Option<MapReceipt>)>>>,
    status: watch::Sender<View>,
    process: Mutex<Option<WindowsOwnedRuntime>>,
    stdin: Arc<Mutex<Option<PipeWriter>>>,
    next_command: AtomicU64,
    pending: PendingReplies<Option<u64>>,
    focus_replies: FocusReplies,
    approval_replies: PendingReplies<ApprovalReply>,
    native_node_replies: PendingReplies<native::NodeReply>,
    native_report_replies: PendingReplies<native::NodeReply>,
    runtime_kind: RuntimeKind,
    chief: Arc<crate::chief::Authority>,
    chief_claim: Mutex<Option<String>>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Launch {
    dock_id: String,
    name: String,
    model: String,
    #[serde(default)]
    thinking: Thinking,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum LaunchRequest { Task(TaskRequest), Direct(Launch) }

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TaskRequest {
    task_id: String,
    dock_id: Option<String>,
    agent_no: Option<String>,
    expected_name: Option<String>,
    #[serde(default, deserialize_with = "crate::agents::present_value")]
    quick_title: Option<String>,
    model: Option<String>,
    thinking: Option<String>,
    prompt: Option<String>,
    input: Option<String>,
    #[serde(default = "crate::agents::default_send_initial_message")]
    send_initial_message: bool,
    purpose: Option<Purpose>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct TaskLaunchOptions {
    harness: Harness,
    #[serde(flatten)]
    trigger: TriggerConfig,
    #[serde(skip_serializing_if = "Option::is_none")]
    quick_title: Option<String>,
    input: Option<String>,
    #[serde(default = "crate::agents::default_send_initial_message")]
    send_initial_message: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ChiefLaunchSnapshot {
    #[serde(rename = "harness")]
    _harness: DurableHarness,
    model: String,
    thinking: String,
    prompt: String,
    #[serde(default = "crate::agents::default_send_initial_message")]
    pub(crate) send_initial_message: bool,
}

#[derive(Deserialize)]
enum DurableHarness { #[serde(rename = "pi-durable")] PiDurable }

pub(crate) struct PreparedLaunch {
    launch: Launch,
    cwd: String,
    source_task_id: Option<String>,
    launch_options: Option<TaskLaunchOptions>,
    initial_input: String,
    purpose: Option<Purpose>,
}

impl LaunchRequest {
    async fn prepare(self, state: &AppState, task: Option<crate::tasks::Task>, files: &[crate::scheduler::maps::ResolvedFile]) -> Result<PreparedLaunch, agents::Error> {
        use agents::Error;
        let (mut launch, cwd, source_task_id, launch_options, initial_input, purpose) = match self {
            Self::Direct(launch) => {
                let cwd = agents::agent_dock(state, &launch.dock_id).await?;
                (launch, cwd, None, None, String::new(), None)
            }
            Self::Task(input) => {
                let mut task = match task {
                    Some(task) => task,
                    None => state.tasks.get(&input.task_id).await.map_err(|error| Error::Task(error, ""))?,
                };
                let expected = match input.purpose {
                    Some(Purpose::Chief) => TaskType::Chief,
                    Some(Purpose::Manager) => return Err(Error::Invalid("console-manager-map-required", "manager 必须通过 Map 发起。".into())),
                    None => TaskType::Normal,
                };
                if task.harness != Harness::PiDurable || task.task_type != expected {
                    return Err(Error::Invalid("console-task-required", "实际 Task 的 harness 与角色必须匹配所选发起入口。".into()));
                }
                let send_initial_message = input.send_initial_message;
                if task.env.suite.is_some() || (send_initial_message && task.trigger.skill.is_some()) {
                    return Err(Error::Invalid("durable-options-unsupported", "pi-durable 不支持 Suite、扩展或初始 Skill；请修正来源 Task。".into()));
                }
                let dock_id = input.dock_id.as_deref().or(task.default_dock.as_deref()).unwrap_or_default();
                let cwd = agents::agent_dock(state, dock_id).await?;
                let dock_id = dock_id.trim().to_owned();
                if let Some(prompt) = input.prompt { task.trigger.prompt = prompt; }
                if let Some(model) = input.model { task.trigger.model = model; }
                if let Some(thinking) = input.thinking { task.trigger.thinking = thinking; }
                let quick_title = agents::normalize_quick_title(input.quick_title)?;
                let agent_no = input.agent_no.unwrap_or_else(agents::new_agent_no);
                if !agents::is_valid_agent_no(&agent_no) {
                    return Err(Error::Invalid("agent-no-invalid", "短编号必须为 6 个小写十六进制字符。".into()));
                }
                let name = agents::console_task_name(task.task_type, quick_title.as_deref().unwrap_or(&agent_no))?;
                if input.expected_name.is_some_and(|expected| expected != name) {
                    return Err(Error::Conflict("name-preview-stale", "本次名称已不同；请重新预览后再发起。".into()));
                }
                let resolved = state.tasks.catalog().and_then(|catalog| catalog.resolve_trigger_for_launch(&task, send_initial_message))
                    .map_err(|error| Error::Task(error, ""))?;
                let model = resolved.provider_model.ok_or_else(|| Error::Invalid("invalid-model", "pi-durable 必须选择明确的模型。".into()))?;
                let thinking = Thinking::parse(resolved.thinking.as_deref().unwrap_or("off"))
                    .ok_or_else(|| Error::Invalid("unsupported-durable-thinking", "pi-durable 不支持该思考级别。".into()))?;
                let (initial, user_input) = if send_initial_message {
                    let initial = state.prompts.task(&task.trigger.prompt, input.input.as_deref().unwrap_or_default(), files)
                        .map_err(|error| Error::Invalid("prompt-dictionary-invalid", error.to_string()))?;
                    if initial.len() > MAX_INPUT {
                        return Err(Error::Invalid("invalid-console-input", "初始指示和输入合计不得超过 64 KiB。".into()));
                    }
                    (initial, input.input)
                } else {
                    (String::new(), None)
                };
                let options = TaskLaunchOptions { harness: task.harness, trigger: task.trigger, quick_title,
                    input: user_input, send_initial_message };
                (Launch { dock_id, name, model, thinking }, cwd, Some(task.id), Some(options), initial, input.purpose)
            }
        };
        if launch.name.trim().is_empty() || launch.name.contains(['\r', '\n']) {
            return Err(Error::Invalid("invalid-agent-name", "Agent 名称必须为非空单行文本。".into()));
        }
        if !launch.model.split_once('/').is_some_and(|(provider, model)| !provider.is_empty() && !model.is_empty()) {
            return Err(Error::Invalid("invalid-model", "请选择 provider/model 格式的模型。".into()));
        }
        launch.dock_id = launch.dock_id.trim().to_owned();
        Ok(PreparedLaunch { launch, cwd, source_task_id, launch_options, initial_input, purpose })
    }
}

pub(crate) async fn prepare_chief_bot(state: &AppState, agent: agents::BotAgent, snapshot: Option<&ChiefLaunchSnapshot>) -> Result<PreparedLaunch, agents::AgentPreparationError> {
    let agents::BotAgent { task, dock, input, files } = agent;
    let request = LaunchRequest::Task(TaskRequest {
        task_id: String::new(), dock_id: Some(dock), agent_no: None, expected_name: None,
        quick_title: None,
        model: snapshot.map(|selection| selection.model.clone()),
        thinking: snapshot.map(|selection| selection.thinking.clone()),
        prompt: snapshot.map(|selection| selection.prompt.clone()),
        input: Some(input), send_initial_message: snapshot.is_none_or(|selection| selection.send_initial_message),
        purpose: Some(Purpose::Chief),
    });
    Ok(request.prepare(state, Some(task), &files).await?)
}

pub(crate) fn validate_chief_runtime(state: &AppState) -> Result<(), agents::AgentPreparationError> {
    let runtime = &state.pi_durable;
    launch_config(runtime, Some(Purpose::Chief)).map_err(|error| {
        let (code, message) = error.diagnostic();
        agents::Error::Invalid(code, message)
    })?;
    runtime.check_proxy().map_err(|(code, message)| agents::Error::Invalid(code, message).into())
}

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Thinking { #[default] Off, Minimal, Low, Medium, High, Xhigh, Max }

impl Thinking {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "off" => Some(Self::Off), "minimal" => Some(Self::Minimal), "low" => Some(Self::Low),
            "medium" => Some(Self::Medium), "high" => Some(Self::High), "xhigh" => Some(Self::Xhigh),
            "max" => Some(Self::Max),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
enum Status { Starting, Ready, Aborting, Releasing, Released, ReleaseUnconfirmed, Failed, Occupied }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct View {
    agent_id: String,
    run_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    conversation_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    focused_conversation_id: Option<u64>,
    #[serde(skip_serializing)]
    anchor_conversation_id: Option<u64>,
    name: String,
    dock_id: String,
    model: String,
    thinking: Thinking,
    status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    pid: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    failure: Option<Failure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_task_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    launch_options: Option<TaskLaunchOptions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    initial_input_failure: Option<InputResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    purpose: Option<Purpose>,
    #[serde(skip_serializing_if = "Option::is_none")]
    confirmations: Option<Vec<serde_json::Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    workflow: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    phases: Option<Vec<serde_json::Value>>,
    messages: VecDeque<Message>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tools: Vec<ToolSummary>,
    #[serde(skip_serializing_if = "String::is_empty")]
    streaming_text: String,
    working: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    input_completed: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    input_failure: Option<InputFailure>,
    #[serde(skip)]
    abort: Option<(u64, oneshot::Sender<bool>)>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    abort_completed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    abort_failure: Option<OperationError>,
    #[serde(skip_serializing_if = "Option::is_none")]
    release_failure: Option<OperationError>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Message {
    entry_id: u64,
    role: Role,
    text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    timestamp: Option<u64>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Role { User, Assistant }

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct ToolSummary {
    conversation_id: u64,
    entry_id: u64,
    call_id: String,
    status: ToolStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    is_error: Option<bool>,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    offset: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    limit: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    timeout: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    arguments_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    arguments_truncated: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    result_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    result_truncated: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error_truncated: Option<bool>,
    /// Structured chief delegation target projected from the existing tool result.
    #[serde(skip_serializing_if = "Option::is_none")]
    target: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dispatch_attempt: Option<DispatchAttempt>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct DispatchAttempt {
    attempt_id: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    script: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum ToolStatus { Pending, Running, Sleeping, Waiting, Done }

impl ToolSummary {
    fn identity(&self) -> (u64, u64, &str) {
        (self.conversation_id, self.entry_id, &self.call_id)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InputFailure { request_id: String, code: InputFailureCode, message: &'static str }

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
enum InputFailureCode { InputUnanswered, InputAborted, AuthInvalid, AuthRefreshFailed, ModelFailed }

impl InputFailureCode {
    fn message(&self) -> &'static str {
        match self {
            Self::InputUnanswered => "本次输入未得到回答。",
            Self::InputAborted => "本次输入已因中止取消。",
            Self::AuthInvalid => "所选 provider 拒绝了 Pi 凭据。",
            Self::AuthRefreshFailed => "无法刷新所选 provider 的 Pi OAuth 凭据。请启动一次 Pi，使用所选 provider 刷新凭据后，再返回此对话重试。",
            Self::ModelFailed => "所选模型未能完成本次请求。",
        }
    }
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
enum FailureCode {
    NodeNotFound, NodeStartFailed, CliNotFound, RuntimeDependency,
    AuthFile, AuthMissing, AuthInvalid, ModelConfiguration, StorageInitialization, InitializationTimeout,
    ProcessExited, InvalidProtocol, ObservationFailed, StorageMissing, StorageCorrupt, StorageIncomplete,
    StorageOccupied, CwdUnavailable, ProxyConfiguration, ChiefRegistrationFailed, WorkflowIncompatible,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Failure {
    code: FailureCode,
    message: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    os_error: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    exit_code: Option<u32>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    exit_unconfirmed: bool,
}

impl FailureCode {
    fn failure(self) -> Failure {
        let message = match self {
            Self::NodeNotFound => "找不到配置的 Node 可执行程序。",
            Self::NodeStartFailed => "无法启动受管 Node 进程。",
            Self::CliNotFound => "找不到 pi-durable 宿主。请恢复发布包中的 lib/pi-durable.mjs，或在项目根目录运行 npm --prefix pi-durable run build 生成 pi-durable/dist/cli.mjs。",
            Self::RuntimeDependency => "无法加载 pi-durable 宿主的固定版本依赖。",
            Self::ProxyConfiguration => "无法配置 pi-durable 代理；core.server.proxy 必须使用 HTTP 代理，且 Node 必须支持 http.setGlobalProxyFromEnv。",
            Self::AuthFile => "找不到或无法读取配置的 Pi 认证文件。",
            Self::AuthMissing => "指定的 Pi 认证文件没有所选 provider 的凭据。",
            Self::AuthInvalid => "无法使用指定文件中所选 provider 的 Pi 凭据。",
            Self::ModelConfiguration => "找不到所选模型，或模型配置无效。",
            Self::StorageInitialization => "无法初始化 pi-durable 对话存储。",
            Self::StorageMissing => "找不到原 pi-durable 数据库。",
            Self::StorageCorrupt => "原 pi-durable 对话存储损坏或无法读取。",
            Self::StorageIncomplete => "原 pi-durable 对话存储未完整初始化。",
            Self::WorkflowIncompatible => "无法加载 core.agent.pi-durable.native_workflow.module 指定的模块，或该模块与原 pi-durable workflow 不兼容；未修改历史存储。",
            Self::StorageOccupied => "此 Agent 的运行存储已被占用，尚不能恢复。",
            Self::CwdUnavailable => "原工作目录不可用；未在其他目录恢复此 Agent。",
            Self::InitializationTimeout => "未在时限内确认 pi-durable 对话就绪。",
            Self::ProcessExited => "pi-durable 进程已退出。",
            Self::InvalidProtocol => "pi-durable 宿主返回了无效的协议回执。",
            Self::ObservationFailed => "无法继续观察 pi-durable 对话。",
            Self::ChiefRegistrationFailed => "无法登记当前 pi-durable chief；可能已存在另一 chief。",
        };
        Failure { code: self, message, os_error: None, exit_code: None, exit_unconfirmed: false }
    }
    fn io(self, error: io::Error) -> Failure { Failure { os_error: error.raw_os_error(), ..self.failure() } }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Init<'a> {
    agent_id: &'a str,
    run_id: &'a str,
    cwd: &'a str,
    auth_file: &'a Path,
    proxy: Option<&'a str>,
    database: &'a Path,
    #[serde(skip_serializing_if = "Option::is_none")]
    conversation_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    history_conversation_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    manager_conversation_id: Option<u64>,
    model: &'a str,
    thinking: Thinking,
    #[serde(skip_serializing_if = "Option::is_none")]
    native_workflow: Option<&'a crate::config::NativeWorkflowConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    native_map: Option<NativeMapInit<'a>>,
}

fn slice_is_empty<T>(value: &[T]) -> bool { value.is_empty() }

#[derive(Serialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
enum NativeMapInit<'a> {
    Start {
        launch_id: &'a str, map: &'a str, definition: &'a serde_json::Value, request: &'a str,
        #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
        parameters: &'a std::collections::BTreeMap<String, serde_json::Value>,
        #[serde(skip_serializing_if = "slice_is_empty")]
        files: &'a [Binding],
        instructions: &'a str, thinking_level: Thinking,
    },
    Resume { launch_id: &'a str },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct MapReceipt { launch_id: String, call_id: String, conversation_id: u64, anchor_conversation_id: u64 }
impl MapReceipt {
    fn matches(&self, launch: &str) -> bool {
        let prefix = "scheduler:";
        self.launch_id == launch && self.call_id.strip_prefix(prefix) == Some(launch)
            && self.conversation_id != 0 && self.anchor_conversation_id != 0
            && self.conversation_id != self.anchor_conversation_id
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Frame {
    agent_id: String,
    run_id: String,
    #[serde(flatten)]
    event: RuntimeEvent,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum RuntimeEvent {
    Ready { conversation_id: u64, manager_conversation_id: Option<u64>, pid: u32 },
    MapLaunchResult { command_id: u64, launch_id: String, receipt: Option<MapReceipt> },
    HistoryEnd { conversation_id: u64 },
    Conversation { conversation_id: Option<u64>, messages: Vec<Message>, tools: Vec<ToolSummary>, streaming_text: String, working: bool },
    Operation { operation_id: String, conversation_id: u64, operation: serde_json::Value },
    NativeProjection { calls: Vec<serde_json::Value>, confirmations: Vec<serde_json::Value>, #[serde(default)] phases: Vec<serde_json::Value> },
    ApprovalAnswered { command_id: u64, #[serde(flatten)] reply: ApprovalReply },
    NativeNodeResult { command_id: u64, ok: bool, #[serde(default)] value: serde_json::Value, error: Option<native::WireError> },
    NativeChiefReportResult { command_id: u64, ok: bool, #[serde(default)] value: serde_json::Value, error: Option<native::WireError> },
    InputAccepted { command_id: u64, submission_id: u64 },
    InputRejected { command_id: u64 },
    FocusApplied { command_id: u64, applied: bool, conversation_id: Option<u64> },
    InputCompleted { request_id: String },
    InputFailed { request_id: String, code: InputFailureCode },
    AbortFinished { command_id: u64, aborted: bool },
    Error { code: FailureCode },
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Metadata<S, L, O> {
    agent_id: S,
    conversation_id: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    anchor_conversation_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    launch_run_id: Option<S>,
    #[serde(default, skip_serializing_if = "RuntimeKind::is_legacy")]
    runtime_kind: RuntimeKind,
    cwd: S,
    #[serde(flatten)]
    launch: L,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_task_id: Option<S>,
    #[serde(skip_serializing_if = "Option::is_none")]
    launch_options: Option<O>,
    #[serde(skip_serializing_if = "Option::is_none")]
    purpose: Option<Purpose>,
    #[serde(skip_serializing_if = "Option::is_none")]
    instructions: Option<S>,
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/agents/console", get(active_agents).post(launch))
        .route("/api/agents/console/history", get(history::list))
        .route("/api/agents/console/history/{id}", get(history::read))
        .route("/api/agents/console/{id}", get(read_agent))
        .route("/api/agents/console/{id}/resume", post(resume))
        .route("/api/agents/console/{id}/input", post(submit_input))
        .route("/api/agents/console/{id}/focus", post(focus))
        .route("/api/agents/console/{id}/script-output-previews", post(native::read_previews))
        .route("/api/agents/console/{id}/confirm", post(confirm))
        .route("/api/agents/console/{id}/abort", post(abort_agent))
        .route("/api/agents/console/{id}/release", post(release_agent))
        .route("/api/agents/console/{id}/events", get(events))
        .route("/api/agents/console/events", get(workspace_events))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ConfirmRequest { run_id: String, confirmation_id: String, approved: bool, #[serde(default)] parameters: Option<serde_json::Value> }

async fn confirm(State(state): State<AppState>, AgentPath(id): AgentPath<String>, Json(request): Json<ConfirmRequest>) -> Response {
    let Some(agent) = state.pi_durable.get(&id) else { return not_found(); };
    if agent.run_id != request.run_id { return rejected(StatusCode::CONFLICT, "console-run-mismatch", "该操作不属于此 Agent 的运行实例。"); }
    if agent.runtime_kind != RuntimeKind::Native {
        return rejected(StatusCode::CONFLICT, "console-approval-unavailable", "该 Agent 不接受原生审批。");
    }
    if request.confirmation_id.trim().is_empty() || request.confirmation_id.len() > 128 {
        return rejected(StatusCode::BAD_REQUEST, "invalid-console-approval", "审批标识必须非空且不得超过 128 字节。");
    }
    if agent.status.borrow().confirmations.as_ref().is_some_and(|items| items.iter().any(|item| {
        item["confirmationId"] == request.confirmation_id && item["delegation"].is_object()
    })) {
        return rejected(StatusCode::CONFLICT, "console-approval-unavailable", "请在委派发起窗口确认本次配置或拒绝委派。");
    }
    let reply = agent.request_approval(|command_id| Command::Approval {
        command_id, confirmation_id: &request.confirmation_id, approved: request.approved, parameters: request.parameters.as_ref(),
    }).await;
    match reply {
        Ok(ApprovalReply { error: Some(error), .. }) => return rejected_owned(StatusCode::BAD_REQUEST, "console-parameter-invalid", error.message),
        Ok(ApprovalReply { accepted: false, .. }) => return rejected(StatusCode::CONFLICT, "console-approval-unavailable", "该审批已关闭或不接受此决定。"),
        Ok(_) => {}
        Err(ApprovalError::NotReady) => return rejected(StatusCode::CONFLICT, "console-run-not-ready", "该 Agent 运行实例当前不接受审批答复。"),
        Err(ApprovalError::Unconfirmed) => return rejected(StatusCode::BAD_GATEWAY, "console-approval-unconfirmed", "尚未确认审批答复；可重送同一决定。"),
    }
    Json(serde_json::json!({"agentId":id,"runId":request.run_id,"confirmationId":request.confirmation_id,"approved":request.approved})).into_response()
}

async fn launch(State(state): State<AppState>, Json(request): Json<LaunchRequest>) -> Response {
    let prepared = match request.prepare(&state, None, &[]).await {
        Ok(launch) => launch,
        Err(error) => return HttpError(error).into_response(),
    };
    match start_prepared(&state, prepared).await {
        Ok(view) => startup_response(&view.borrow()),
        Err(error) => error.response(),
    }
}

async fn start_prepared(state: &AppState, prepared: PreparedLaunch) -> Result<watch::Receiver<View>, StartError> {
    let runtime = Arc::clone(&state.pi_durable);
    let PreparedLaunch { launch, cwd, source_task_id, launch_options, initial_input, purpose } = prepared;
    let config = launch_config(&runtime, purpose).map_err(StartError::Configuration)?.clone();
    let id = crate::agent_host::secure_id().map_err(|_| StartError::Identity)?;
    let runtime_kind = RuntimeKind::selected(purpose, &config);
    let metadata = Metadata { agent_id: id, conversation_id: 0, anchor_conversation_id: None, launch_run_id: None,
        runtime_kind, cwd, launch, source_task_id, launch_options, purpose, instructions: None };
    let agent = Agent::new(metadata, None, Arc::clone(&state.chief)).map_err(|_| StartError::Identity)?;
    agent.reserve_chief()?;
    runtime.agents.lock().unwrap().insert(agent.id.clone(), Arc::clone(&agent));
    Ok(startup(runtime, agent, config, initial_input, None).await)
}

pub(crate) async fn launch_chief_bot(state: &AppState, prepared: PreparedLaunch) -> Result<String, ChiefBotFailure> {
    use agents::HarnessStartOutcome::{NotStarted, Started, Unknown};
    let observer = start_prepared(state, prepared).await.map_err(|error| {
        let (reason, fallback) = match error {
            StartError::Chief(crate::chief::Error::Occupied) => ("chief-already-exists", Some(agents::AgentLaunchFallback::ChiefAlreadyExists)),
            StartError::Chief(_) => ("chief-authority-failed", None),
            StartError::Identity => ("console-identity-failed", None),
            StartError::Configuration(error) => (error.diagnostic().0, None),
        };
        ChiefBotFailure { agent_id: None, effect: NotStarted, reason, fallback }
    })?;
    let view = observer.borrow();
    let (effect, reason) = if let Some(InputResult::Failed { code, .. }) = view.initial_input_failure.as_ref() {
        (Started, *code)
    } else if let Some(failure) = view.failure.as_ref() {
        let effect = if view.conversation_id.is_some() { Started } else if matches!(failure.code,
            FailureCode::NodeNotFound | FailureCode::NodeStartFailed | FailureCode::CliNotFound | FailureCode::StorageOccupied
        ) { NotStarted } else { Unknown };
        (effect, "durable-startup-failed")
    } else if view.status == Status::Ready {
        return Ok(view.agent_id.clone());
    } else {
        (Unknown, "durable-startup-unconfirmed")
    };
    Err(ChiefBotFailure { agent_id: Some(view.agent_id.clone()), effect, reason, fallback: None })
}

pub(crate) struct ChiefBotFailure {
    pub(crate) agent_id: Option<String>,
    pub(crate) effect: agents::HarnessStartOutcome,
    pub(crate) reason: &'static str,
    pub(crate) fallback: Option<agents::AgentLaunchFallback>,
}

async fn resume(State(state): State<AppState>, AgentPath(id): AgentPath<String>) -> Response {
    let runtime = Arc::clone(&state.pi_durable);
    let config = match launch_config(&runtime, None) {
        Ok(config) => config.clone(),
        Err(error) => return error.response(),
    };
    if !history::valid_id(&id) { return not_found(); }
    if let Some(agent) = runtime.get(&id) { return existing_run(&agent); }
    let storage = config.data_directory.join(&id);
    let metadata_runtime = Arc::clone(&runtime);
    let load = tokio::task::spawn_blocking(move || {
        history::load_available(&metadata_runtime, &storage, &id).transpose()
    }).await;
    let metadata = match load {
        Ok(Some(Ok(metadata))) => metadata,
        Ok(Some(Err(failure))) => return (StatusCode::BAD_GATEWAY, Json(failure)).into_response(),
        Ok(None) => return not_found(),
        Err(_) => return (StatusCode::BAD_GATEWAY, Json(FailureCode::StorageCorrupt.failure())).into_response(),
    };
    if metadata.runtime_kind != RuntimeKind::selected(metadata.purpose, &config) {
        return rejected_owned(StatusCode::CONFLICT, "workflow-incompatible", runtime.missing_workflow());
    }
    let original = metadata.anchor_conversation_id.unwrap_or(metadata.conversation_id);
    if let Err(error) = launch_config(&runtime, metadata.purpose) { return error.response(); }
    let Ok(agent) = Agent::new(metadata, Some(original), state.chief) else { return identity_failed(); };
    {
        use std::collections::hash_map::Entry;
        match runtime.agents.lock().unwrap().entry(agent.id.clone()) {
            Entry::Occupied(entry) => return existing_run(entry.get()),
            Entry::Vacant(entry) => {
                if let Err(error) = agent.reserve_chief() { return error.response(); }
                entry.insert(Arc::clone(&agent));
            }
        }
    }
    let view = startup(runtime, agent, config, String::new(), None).await;
    startup_response(&view.borrow())
}

fn existing_run(agent: &Agent) -> Response {
    let view = agent.status.borrow();
    if matches!(view.status, Status::Ready | Status::Aborting) {
        return Json(&*view).into_response();
    }
    occupied()
}

fn occupied() -> Response {
    rejected(StatusCode::CONFLICT, "console-agent-occupied", "此 Agent 的运行存储已被占用，尚不能恢复。")
}

enum StartError {
    Configuration(LaunchConfigError),
    Identity,
    Chief(crate::chief::Error),
}

impl StartError {
    fn response(self) -> Response {
        match self {
            Self::Configuration(error) => error.response(),
            Self::Identity => identity_failed(),
            Self::Chief(error) => HttpError(agents::Error::Chief(error)).into_response(),
        }
    }
}

enum LaunchConfigError { NotConfigured(String), WorkflowNotConfigured(String) }

impl LaunchConfigError {
    fn diagnostic(self) -> (&'static str, String) {
        match self {
            Self::NotConfigured(message) => ("durable-not-configured", message),
            Self::WorkflowNotConfigured(message) => ("durable-workflow-not-configured", message),
        }
    }

    fn response(self) -> Response {
        let (code, message) = self.diagnostic();
        rejected_owned(StatusCode::SERVICE_UNAVAILABLE, code, message)
    }
}

fn launch_config(runtime: &Runtime, purpose: Option<Purpose>) -> Result<&PiDurableConfig, LaunchConfigError> {
    let config = runtime.config.as_ref().ok_or_else(|| LaunchConfigError::NotConfigured(
        runtime.auth_error.clone().unwrap_or_else(|| format!("请配置 {}。", crate::config::keys::AUTH_FILE)),
    ))?;
    if purpose.is_some() {
        let native = config.native_workflow.as_ref()
            .ok_or_else(|| LaunchConfigError::WorkflowNotConfigured(runtime.missing_workflow()))?;
        if !native.module.is_file() {
            return Err(LaunchConfigError::WorkflowNotConfigured(format!("{NATIVE_WORKFLOW_MODULE} 指定的模块文件不存在或不可访问。")));
        }
    }
    Ok(config)
}

fn identity_failed() -> Response {
    rejected(StatusCode::INTERNAL_SERVER_ERROR, "console-identity-failed", "无法分配 Agent 运行身份。")
}

async fn startup(runtime: Arc<Runtime>, agent: Arc<Agent>, config: PiDurableConfig, initial_input: String, map_start: Option<map::MapStart>) -> watch::Receiver<View> {
    let observer = agent.status.subscribe();
    // Once accepted, startup owns its deadline even if the HTTP caller disconnects.
    let startup = tokio::spawn(async move {
        let mut ready = agent.status.subscribe();
        let job = Arc::clone(&agent);
        let worker = Arc::clone(&runtime);
        if tokio::task::spawn_blocking(move || match &worker.proxy {
            Err(code) => job.fail(code.failure()),
            Ok(proxy) => job.start(config, &worker.cli, proxy.as_deref(), worker.host.get().cloned().unwrap_or_default(), map_start),
        }).await.is_err() {
            agent.fail(FailureCode::ProcessExited.failure());
        }
        if tokio::time::timeout(READY_TIMEOUT, ready.wait_for(|view| view.status != Status::Starting)).await.is_err() {
            let job = Arc::clone(&agent);
            let _ = tokio::task::spawn_blocking(move || job.timeout()).await;
        }
        if !initial_input.trim().is_empty() && agent.status.borrow().status == Status::Ready {
            let (_, result) = agent.dispatch_input("initial", &initial_input, None).await;
            if matches!(result, InputResult::Failed { .. }) {
                agent.status.send_modify(|view| view.initial_input_failure = Some(result));
            }
        }
        if agent.resume_conversation.is_some() || agent.purpose == Some(Purpose::Manager) {
            let mut agents = runtime.agents.lock().unwrap();
            let failed = agent.status.borrow().failure.as_ref().is_some_and(|failure| !failure.exit_unconfirmed);
            if failed && agents.get(&agent.id).is_some_and(|current| Arc::ptr_eq(current, &agent)) {
                agents.remove(&agent.id);
            }
        }
    });
    let _ = startup.await;
    observer
}

fn startup_response(view: &View) -> Response {
    if view.failure.as_ref().is_some_and(|failure| matches!(failure.code, FailureCode::StorageOccupied)) {
        return occupied();
    }
    let status = if view.status == Status::Ready && view.initial_input_failure.is_none() { StatusCode::CREATED } else { StatusCode::BAD_GATEWAY };
    (status, Json(view)).into_response()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ActiveAgent<'a> {
    agent_id: &'a str,
    run_id: &'a str,
    conversation_id: u64,
    name: &'a str,
    model: &'a str,
    thinking: Thinking,
    status: Status,
    pid: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    failure: Option<&'a Failure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    initial_input_failure: Option<&'a InputResult>,
}

impl View {
    fn active(&self) -> bool {
        match self.status {
            Status::Ready | Status::Aborting | Status::Releasing | Status::ReleaseUnconfirmed => true,
            Status::Failed => self.failure.as_ref().is_some_and(|failure| failure.exit_unconfirmed),
            _ => false,
        }
    }
}

impl Runtime {
    pub(crate) fn collect_occupied_cwds(&self, cwds: &mut Vec<String>) {
        let agents = self.agents.lock().unwrap();
        cwds.extend(agents.values().filter_map(|agent| {
            let view = agent.status.borrow();
            (view.status == Status::Starting || view.active()).then(|| agent.cwd.clone())
        }));
    }
}

async fn active_agents(State(state): State<AppState>) -> Response {
    #[derive(Serialize)]
    struct Listing<'a> { agents: Vec<ActiveAgent<'a>> }
    let registry = state.pi_durable.agents.lock().unwrap();
    let views: Vec<_> = registry.values().map(|agent| agent.status.borrow()).collect();
    let mut agents: Vec<_> = views.iter().filter_map(|view| {
        if !view.active() { return None; }
        Some(ActiveAgent {
            agent_id: &view.agent_id, run_id: &view.run_id, conversation_id: view.conversation_id?,
            name: &view.name, model: &view.model, thinking: view.thinking,
            status: view.status, pid: view.pid, failure: view.failure.as_ref(),
            initial_input_failure: view.initial_input_failure.as_ref(),
        })
    }).collect();
    agents.sort_unstable_by_key(|agent| agent.agent_id);
    Json(Listing { agents }).into_response()
}

async fn read_agent(State(state): State<AppState>, AgentPath(id): AgentPath<String>) -> Response {
    let Some(agent) = state.pi_durable.get(&id) else { return not_found(); };
    Json(&*agent.status.borrow()).into_response()
}

async fn events(State(state): State<AppState>, AgentPath(id): AgentPath<String>) -> Response {
    let Some(agent) = state.pi_durable.get(&id) else { return not_found(); };
    Sse::new(snapshots(agent.status.subscribe())).keep_alive(KeepAlive::default()).into_response()
}

#[derive(Deserialize)]
struct WorkspaceEvents { ids: String }

async fn workspace_events(State(state): State<AppState>, Query(query): Query<WorkspaceEvents>) -> Response {
    // A browser has a finite connection pool per origin. Multiplex the open
    // Agents rather than taking one console HTTP connection per tab.
    let observers: Vec<_> = {
        let agents = state.pi_durable.agents.lock().unwrap();
        query.ids.split(',').filter_map(|id| agents.get(id).map(|agent| agent.status.subscribe())).collect()
    };
    if observers.is_empty() { return not_found(); }
    let events = stream::select_all(observers.into_iter().map(|observer| snapshots(observer).boxed()));
    Sse::new(events).keep_alive(KeepAlive::default()).into_response()
}

fn snapshots(status: watch::Receiver<View>) -> impl Stream<Item = Result<Event, Infallible>> {
    stream::unfold((status, true), |(mut status, first)| async move {
        if !first && status.changed().await.is_err() { return None; }
        let data = serde_json::to_string(&*status.borrow_and_update()).expect("serializable Agent view");
        let mut event = Event::default().event("snapshot").data(data);
        if first { event = event.retry(Duration::from_secs(2)); }
        Some((Ok(event), (status, false)))
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Input {
    run_id: String,
    request_id: String,
    text: String,
    conversation_id: Option<u64>,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Command<'a> {
    Input { command_id: u64, request_id: &'a str, text: &'a str, conversation_id: Option<u64> },
    Focus { command_id: u64, conversation_id: u64 },
    Abort { command_id: u64 },
    Approval { command_id: u64, confirmation_id: &'a str, approved: bool, #[serde(skip_serializing_if = "Option::is_none")] parameters: Option<&'a serde_json::Value> },
    DelegationDecision {
        command_id: u64, confirmation_id: &'a str, request_id: &'a str,
        #[serde(flatten)] decision: &'a native::DelegationDecision,
    },
    DelegationReceipt { command_id: u64, confirmation_id: &'a str, request_id: &'a str },
    Resume,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InputReceipt<'a> {
    agent_id: &'a str,
    run_id: &'a str,
    request_id: &'a str,
    #[serde(flatten)]
    result: InputResult,
}

#[derive(Serialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
enum InputResult {
    Admitted { submission_id: u64 },
    Failed { code: &'static str, message: &'static str },
}

#[derive(Deserialize)]
struct ApprovalReply { accepted: bool, approved: Option<bool>, error: Option<native::WireError> }

enum ApprovalError { NotReady, Unconfirmed }

struct Pending<'a, T> { id: u64, entries: &'a PendingReplies<T> }
impl<T> Drop for Pending<'_, T> {
    fn drop(&mut self) { self.entries.lock().unwrap().remove(&self.id); }
}

struct FocusPending<'a> { id: u64, entries: &'a FocusReplies }
impl Drop for FocusPending<'_> {
    fn drop(&mut self) { self.entries.lock().unwrap().remove(&self.id); }
}

pub(crate) async fn send_trigger_message(state: &AppState, agent_id: &str, claim_id: Option<&str>, text: &str) -> Option<Result<(), agents::messaging::MessageError>> {
    use agents::messaging::MessageError;
    let agent = state.pi_durable.get(agent_id)?;
    Some(async {
        if agent.purpose != Some(Purpose::Chief) { return Err(MessageError::DurableUnsupported); }
        if text.trim().is_empty() || text.len() > MAX_INPUT {
            return Err(MessageError::NativeRejected("invalid-console-input"));
        }
        let request_id = crate::agent_host::secure_id().map_err(|_| MessageError::NativeRejected("console-identity-failed"))?;
        if let Some(claim_id) = claim_id {
            let _membership = state.chief.membership.lock().await;
            state.chief.authorize(agent_id, |current| {
                if current.claim_id != claim_id { return Err(crate::chief::Error::NotCurrent); }
                Ok(())
            }).map_err(|error| match error {
                crate::chief::Error::NotCurrent => MessageError::ChiefChanged,
                error => MessageError::ChiefLookup(error),
            })?;
        }
        let (_, result) = agent.dispatch_input(&request_id, text, None).await;
        match result {
            InputResult::Admitted { .. } => Ok(()),
            InputResult::Failed { code: "console-input-unconfirmed", .. } => Err(MessageError::NativeUncertain("console-input-unconfirmed")),
            InputResult::Failed { code, .. } => Err(MessageError::NativeRejected(code)),
        }
    }.await)
}

async fn submit_input(State(state): State<AppState>, AgentPath(id): AgentPath<String>, Json(input): Json<Input>) -> Response {
    let Some(agent) = state.pi_durable.get(&id) else { return not_found(); };
    if input.run_id != agent.run_id || agent.status.borrow().status != Status::Ready {
        return rejected(StatusCode::CONFLICT, "console-run-not-ready", "该 Agent 运行实例不接受输入。");
    }
    if input.text.trim().is_empty() || input.text.len() > MAX_INPUT
        || input.request_id.trim().is_empty() || input.request_id.len() > 128
    {
        return rejected(StatusCode::BAD_REQUEST, "invalid-console-input", "输入与请求标识必须非空，分别不得超过 64 KiB 和 128 字节。");
    }
    if let Some(conversation_id) = input.conversation_id {
        if conversation_id == 0 {
            return rejected(StatusCode::BAD_REQUEST, "invalid-console-input", "conversation 标识必须为正整数。");
        }
        if !view_owns_conversation(&agent.status.borrow(), conversation_id) {
            return rejected(StatusCode::BAD_REQUEST, "console-input-unknown", "该 conversation 不属于当前 Agent 的运行。");
        }
    }
    let (status, result) = agent.dispatch_input(&input.request_id, &input.text, input.conversation_id).await;
    (status, Json(InputReceipt {
        agent_id: &agent.id, run_id: &agent.run_id, request_id: &input.request_id, result,
    })).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FocusRequest {
    run_id: String,
    conversation_id: u64,
}

async fn focus(State(state): State<AppState>, AgentPath(id): AgentPath<String>, Json(request): Json<FocusRequest>) -> Response {
    let Some(agent) = state.pi_durable.get(&id) else { return not_found(); };
    if request.run_id != agent.run_id {
        return rejected(StatusCode::CONFLICT, "console-run-mismatch", "该操作不属于此 Agent 的运行实例。");
    }
    if request.conversation_id == 0 {
        return rejected(StatusCode::BAD_REQUEST, "invalid-console-focus", "conversation 标识必须为正整数。");
    }
    let (status, current, known) = {
        let view = agent.status.borrow();
        (view.status, view.focused_conversation_id.or(view.conversation_id), view_owns_conversation(&view, request.conversation_id))
    };
    if status != Status::Ready {
        return rejected(StatusCode::CONFLICT, "console-focus-unavailable", "该 Agent 运行实例当前不可切换 conversation。");
    }
    if current == Some(request.conversation_id) {
        return focus_receipt(&agent, request.conversation_id);
    }
    if !known {
        return rejected(StatusCode::BAD_REQUEST, "console-focus-unknown", "该 conversation 不属于当前 Agent 的运行。");
    }
    match agent.focus_conversation(request.conversation_id).await {
        Ok(true) => focus_receipt(&agent, request.conversation_id),
        Ok(false) => rejected(StatusCode::CONFLICT, "console-focus-unavailable", "该 Agent 运行实例当前不可切换 conversation。"),
        Err(response) => response,
    }
}

fn view_owns_conversation(view: &View, conversation_id: u64) -> bool {
    if view.conversation_id == Some(conversation_id) { return true; }
    view.workflow.as_ref().and_then(|workflow| workflow.get("calls")).and_then(|calls| calls.as_array())
        .is_some_and(|calls| calls.iter().any(|call| {
            call.get("conversationId").and_then(|value| value.as_u64()) == Some(conversation_id)
        }))
}

fn focus_receipt(agent: &Agent, conversation_id: u64) -> Response {
    Json(serde_json::json!({
        "agentId": agent.id, "runId": agent.run_id, "conversationId": conversation_id,
    })).into_response()
}

impl Agent {
    async fn request_approval<'a>(&self, command: impl FnOnce(u64) -> Command<'a>) -> Result<ApprovalReply, ApprovalError> {
        let command_id = self.next_command.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel::<ApprovalReply>();
        self.approval_replies.lock().unwrap().insert(command_id, tx);
        let _pending = Pending { id: command_id, entries: &self.approval_replies };
        let stdin = Arc::clone(&self.stdin);
        let status = self.status.clone();
        let bytes = encode_command(&command(command_id)).expect("serializable approval command");
        let write = tokio::task::spawn_blocking(move || -> io::Result<bool> {
            let mut stdin = stdin.lock().unwrap();
            if status.borrow().status != Status::Ready { return Ok(false); }
            stdin.as_mut().ok_or(io::ErrorKind::BrokenPipe)?.write_all(&bytes)?;
            Ok(true)
        });
        tokio::time::timeout(INPUT_TIMEOUT, async {
            match write.await {
                Ok(Ok(true)) => rx.await.map_err(|_| ApprovalError::Unconfirmed),
                Ok(Ok(false)) => Err(ApprovalError::NotReady),
                _ => Err(ApprovalError::Unconfirmed),
            }
        }).await.unwrap_or(Err(ApprovalError::Unconfirmed))
    }

    async fn focus_conversation(&self, conversation_id: u64) -> Result<bool, Response> {
        let command_id = self.next_command.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.focus_replies.lock().unwrap().insert(command_id, (conversation_id, tx));
        let _pending = FocusPending { id: command_id, entries: &self.focus_replies };
        let stdin = Arc::clone(&self.stdin);
        let status = self.status.clone();
        let command = Command::Focus { command_id, conversation_id };
        let bytes = encode_command(&command).expect("serializable focus command");
        let write = tokio::task::spawn_blocking(move || -> io::Result<bool> {
            let mut stdin = stdin.lock().unwrap();
            if status.borrow().status != Status::Ready { return Ok(false); }
            stdin.as_mut().ok_or(io::ErrorKind::BrokenPipe)?.write_all(&bytes)?;
            Ok(true)
        });
        let result = tokio::time::timeout(INPUT_TIMEOUT, async {
            match write.await.ok()?.ok()? {
                true => rx.await.ok(),
                false => Some(false),
            }
        }).await;
        match result {
            Ok(Some(applied)) => Ok(applied),
            _ => Err(rejected(StatusCode::BAD_GATEWAY, "console-focus-unconfirmed", "未确认切换 conversation；仍保留原正文。")),
        }
    }

    async fn dispatch_input(&self, request_id: &str, text: &str, conversation_id: Option<u64>) -> (StatusCode, InputResult) {
        let command_id = self.next_command.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(command_id, tx);
        let _pending = Pending { id: command_id, entries: &self.pending };
        let stdin = Arc::clone(&self.stdin);
        let status = self.status.clone();
        let command = Command::Input { command_id, request_id, text, conversation_id };
        let bytes = encode_command(&command).expect("serializable input command");
        let write = tokio::task::spawn_blocking(move || -> io::Result<bool> {
            let mut stdin = stdin.lock().unwrap();
            // Admission and pipe ordering share the writer lock: an input
            // can precede the abort command but cannot slip in behind it.
            if status.borrow().status != Status::Ready { return Ok(false); }
            stdin.as_mut().ok_or(io::ErrorKind::BrokenPipe)?.write_all(&bytes)?;
            status.send_if_modified(|view| std::mem::take(&mut view.abort_completed));
            Ok(true)
        });
        let result = tokio::time::timeout(INPUT_TIMEOUT, async {
            match write.await.ok()?.ok()? {
                true => rx.await.ok().map(Ok),
                false => Some(Err(())),
            }
        }).await;
        match result {
        Ok(Some(Ok(Some(submission_id)))) => (StatusCode::ACCEPTED, InputResult::Admitted { submission_id }),
        Ok(Some(Err(()))) => (StatusCode::CONFLICT, InputResult::Failed {
            code: "console-run-not-ready", message: "该 Agent 运行实例不接受输入。",
        }),
        Ok(Some(Ok(None))) => (StatusCode::BAD_GATEWAY, InputResult::Failed {
            code: "console-input-rejected", message: "原生对话拒绝提交输入。",
        }),
        _ => (StatusCode::BAD_GATEWAY, InputResult::Failed {
            code: "console-input-unconfirmed", message: "未确认输入是否提交；不自动重发。",
        }),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RunRequest { run_id: String }

#[derive(Clone, Copy, Serialize)]
struct OperationError { code: &'static str, message: &'static str }

impl OperationError {
    fn response(self, status: StatusCode) -> Response { rejected(status, self.code, self.message) }
}

const ABORT_REJECTED: OperationError = OperationError {
    code: "console-abort-failed", message: "原生对话未能中止；仍可释放会话。",
};
const ABORT_UNCONFIRMED: OperationError = OperationError {
    code: "console-abort-unconfirmed", message: "尚未确认中止；仍可释放会话。",
};

const RELEASE_UNCONFIRMED: OperationError = OperationError {
    code: "console-release-unconfirmed", message: "未确认进程树退出；已保留此 Agent 的占用。",
};

fn run_receipt(agent: &Agent, outcome: &'static str) -> Response {
    Json(serde_json::json!({"agentId": agent.id, "runId": agent.run_id, "outcome": outcome})).into_response()
}

async fn abort_agent(State(state): State<AppState>, AgentPath(id): AgentPath<String>, Json(run): Json<RunRequest>) -> Response {
    let Some(agent) = state.pi_durable.get(&id) else { return not_found(); };
    if run.run_id != agent.run_id {
        return rejected(StatusCode::CONFLICT, "console-run-mismatch", "该操作不属于此 Agent 的运行实例。");
    }
    let command_id = agent.next_command.fetch_add(1, Ordering::Relaxed);
    let (sender, receiver) = oneshot::channel();
    let mut sender = Some(sender);
    if !agent.status.send_if_modified(|view| {
        if view.status != Status::Ready { return false; }
        view.status = Status::Aborting;
        view.abort = Some((command_id, sender.take().unwrap()));
        view.abort_completed = false;
        view.abort_failure = None;
        true
    }) {
        return rejected(StatusCode::CONFLICT, "console-abort-unavailable", "该 Agent 运行实例当前不可中止。");
    }
    // Dispatch and track completion even when the HTTP client goes away.
    let abort = tokio::spawn(async move {
        let writer = Arc::clone(&agent.stdin);
        let bytes = encode_command(&Command::Abort { command_id }).expect("serializable abort command");
        let write = tokio::task::spawn_blocking(move || write_pipe(&writer, &bytes));
        match tokio::time::timeout(ABORT_TIMEOUT, async {
            write.await.ok()?.ok()?;
            receiver.await.ok()
        }).await {
            Ok(Some(true)) => run_receipt(&agent, "aborted"),
            Ok(Some(false)) => ABORT_REJECTED.response(StatusCode::BAD_GATEWAY),
            _ => {
                agent.status.send_if_modified(|view| {
                    if !view.abort.as_ref().is_some_and(|(expected, _)| *expected == command_id) { return false; }
                    // A late native reply may still complete this operation.
                    view.abort_failure = Some(ABORT_UNCONFIRMED);
                    true
                });
                ABORT_UNCONFIRMED.response(StatusCode::BAD_GATEWAY)
            }
        }
    });
    abort.await.unwrap_or_else(|_| ABORT_UNCONFIRMED.response(StatusCode::BAD_GATEWAY))
}

async fn release_agent(State(state): State<AppState>, AgentPath(id): AgentPath<String>, Json(run): Json<RunRequest>) -> Response {
    let runtime = state.pi_durable;
    let Some(agent) = runtime.get(&id) else { return not_found(); };
    if run.run_id != agent.run_id {
        return rejected(StatusCode::CONFLICT, "console-run-mismatch", "该操作不属于此 Agent 的运行实例。");
    }
    // Kernel termination must not wait on the native command loop or on an
    // HTTP caller remaining connected. Keep the map entry while it owns the Job.
    tokio::task::spawn_blocking(move || {
        let mut process = agent.process.lock().unwrap();
        if !agent.status.send_if_modified(|view| {
            if !matches!(view.status, Status::Ready | Status::Aborting | Status::Failed | Status::ReleaseUnconfirmed) { return false; }
            view.status = Status::Releasing;
            view.release_failure = None;
            view.abort.take();
            true
        }) {
            return rejected(StatusCode::CONFLICT, "console-release-unavailable", "该 Agent 运行实例当前不可释放。");
        }
        if let Some(child) = process.as_ref()
            && let Err(error) = child.release(EXIT_TIMEOUT)
        {
            eprintln!("[pi-argonauts] 无法确认 pi-durable 进程树退出（Agent {}）：{error}", agent.id);
            agent.status.send_modify(|view| {
                view.status = Status::ReleaseUnconfirmed;
                view.release_failure = Some(RELEASE_UNCONFIRMED);
                view.working = false;
                view.streaming_text.clear();
            });
            return RELEASE_UNCONFIRMED.response(StatusCode::BAD_GATEWAY);
        }
        process.take();
        agent.stdin.lock().unwrap().take();
        agent.pending.lock().unwrap().clear();
        agent.close_workflow(true);
        let mut agents = runtime.agents.lock().unwrap();
        // Publish while holding the registry lock so subsequent recovery
        // cannot claim the Agent before the old run has its terminal state.
        agent.status.send_modify(|view| {
            view.status = Status::Released;
            view.working = false;
            view.streaming_text.clear();
        });
        agents.remove(&id);
        run_receipt(&agent, "released")
    }).await.unwrap_or_else(|_| RELEASE_UNCONFIRMED.response(StatusCode::BAD_GATEWAY))
}

fn not_found() -> Response {
    rejected(StatusCode::NOT_FOUND, "console-agent-not-found", "找不到此 Console Agent 运行实例。")
}

impl Agent {
    fn new(metadata: history::StoredAgent, resume_conversation: Option<u64>, chief: Arc<crate::chief::Authority>) -> io::Result<Arc<Self>> {
        let Metadata { agent_id: id, conversation_id, launch_run_id, launch, cwd, source_task_id, launch_options, purpose, runtime_kind, instructions, .. } = metadata;
        let run_id = crate::agent_host::secure_id()?;
        let initial = View {
            agent_id: id.clone(), run_id: run_id.clone(), conversation_id: resume_conversation.map(|_| conversation_id),
            focused_conversation_id: resume_conversation.map(|_| conversation_id),
            anchor_conversation_id: resume_conversation,
            name: launch.name.clone(), dock_id: launch.dock_id.clone(), status: Status::Starting,
            model: launch.model.clone(), thinking: launch.thinking,
            pid: None, failure: None, messages: VecDeque::new(), tools: Vec::new(), streaming_text: String::new(),
            working: false, input_completed: None, input_failure: None,
            abort: None, abort_completed: false, abort_failure: None, release_failure: None,
            source_task_id, launch_options, initial_input_failure: None, purpose,
            confirmations: (runtime_kind == RuntimeKind::Native).then(Vec::new), workflow: None,
            phases: (runtime_kind == RuntimeKind::Native).then(Vec::new),
        };
        Ok(Arc::new(Self {
            id, run_id, launch, cwd, purpose, instructions, resume_conversation, launch_run_id, receipts: Mutex::default(),
            status: watch::Sender::new(initial), process: Mutex::new(None),
            stdin: Arc::default(), next_command: AtomicU64::new(1), pending: Mutex::default(),
            focus_replies: Mutex::default(),
            runtime_kind, approval_replies: Mutex::default(), native_node_replies: Mutex::default(), native_report_replies: Mutex::default(),
            chief, chief_claim: Mutex::default(),
        }))
    }

    fn reserve_chief(&self) -> Result<(), StartError> {
        if self.purpose == Some(Purpose::Chief) {
            let claim = self.chief.reserve_durable(&self.id, self.resume_conversation.is_some()).map_err(StartError::Chief)?;
            *self.chief_claim.lock().unwrap() = Some(claim);
        }
        Ok(())
    }

    fn ready(&self) -> bool { self.status.borrow().status == Status::Ready }
    fn anchor(&self) -> Option<u64> { self.status.borrow().anchor_conversation_id }

    fn metadata<'a>(&'a self, view: &'a View, conversation_id: u64, anchor_conversation_id: Option<u64>) -> Metadata<&'a str, &'a Launch, &'a TaskLaunchOptions> {
        Metadata { agent_id: self.id.as_str(), conversation_id, anchor_conversation_id,
            launch_run_id: (self.purpose == Some(Purpose::Manager)).then(|| self.launch_run_id.as_deref().unwrap_or(&self.run_id)),
            runtime_kind: self.runtime_kind,
            cwd: self.cwd.as_str(), launch: &self.launch,
            source_task_id: view.source_task_id.as_deref(), launch_options: view.launch_options.as_ref(),
            purpose: self.purpose, instructions: self.instructions.as_deref(),
        }
    }

    async fn send_frame(&self, frame: serde_json::Value) -> io::Result<()> {
        let stdin = self.stdin.clone();
        let bytes = encode_command(&frame).map_err(io::Error::other)?;
        tokio::task::spawn_blocking(move || write_pipe(&stdin, &bytes)).await.map_err(io::Error::other)?
    }

    fn close_workflow(&self, exit_confirmed: bool) {
        if self.runtime_kind == RuntimeKind::Native {
            self.approval_replies.lock().unwrap().clear();
            self.native_node_replies.lock().unwrap().clear();
            self.native_report_replies.lock().unwrap().clear();
            self.status.send_if_modified(|view| {
                let Some(approvals) = &mut view.confirmations else { return false; };
                if approvals.is_empty() { return false; }
                approvals.clear();
                true
            });
        }
        if exit_confirmed && let Some(claim) = self.chief_claim.lock().unwrap().take() {
            let _ = self.chief.release(&claim);
        }
    }

    fn start(self: Arc<Self>, config: PiDurableConfig, cli: &Path, proxy: Option<&str>, host: std::sync::Weak<AppState>, map_start: Option<map::MapStart>) {
        if let Err(failure) = self.start_process(config, cli, proxy, host, map_start) { self.fail(failure); }
    }

    fn start_process(self: &Arc<Self>, config: PiDurableConfig, cli: &Path, proxy: Option<&str>, host: std::sync::Weak<AppState>, map_start: Option<map::MapStart>) -> Result<(), Failure> {
        let Some(executable) = resolve_node(&config.node) else { return Err(FailureCode::NodeNotFound.failure()); };
        check_cli(cli)?;
        let storage = config.data_directory.join(&self.id);
        let cwd = Path::new(&self.cwd);
        if self.resume_conversation.is_some() {
            if !cwd.is_dir() { return Err(FailureCode::CwdUnavailable.failure()); }
        } else {
            FileStore.with(std::slice::from_ref(&storage), |files| {
                files.create_dir_all(&config.data_directory)?;
                files.create_dir(&storage)?;
                if self.purpose == Some(Purpose::Manager) {
                    let bytes = serde_json::to_vec(&self.metadata(&self.status.borrow(), 0, None))?;
                    files.create(&storage.join(map::PENDING_METADATA), &bytes)?;
                }
                Ok(())
            }).and_then(|result| result).map_err(|error| FailureCode::StorageInitialization.io(error))?;
        }

        let reservation = StorageLease::claim(&storage).map_err(|error| match error.kind() {
            io::ErrorKind::AlreadyExists => FailureCode::StorageOccupied.io(error),
            io::ErrorKind::NotFound if self.resume_conversation.is_some() => FailureCode::StorageMissing.io(error),
            _ => FailureCode::StorageInitialization.io(error),
        })?;
        let mut process = WindowsOwnedRuntime::spawn_claimed(&executable, cwd, &[cli.as_os_str()], reservation)
            .map_err(|error| match error.kind() {
                _ if self.resume_conversation.is_some() && !cwd.is_dir() => FailureCode::CwdUnavailable.io(error),
                io::ErrorKind::NotFound => FailureCode::NodeNotFound.io(error),
                _ => FailureCode::NodeStartFailed.io(error),
            })?;
        let stdout = process.stdout.take().unwrap();
        let mut stderr = process.stderr.take().unwrap();
        let stdin = process.stdin.take().unwrap();
        tokio::task::spawn_blocking(move || io::copy(&mut stderr, &mut io::sink()));
        let init = Init {
            agent_id: &self.id, run_id: &self.run_id, cwd: &self.cwd, auth_file: &config.auth_file,
            proxy, database: &storage.join(DATABASE), conversation_id: self.resume_conversation,
            history_conversation_id: None,
            manager_conversation_id: if self.purpose == Some(Purpose::Manager) { self.status.borrow().conversation_id } else { None },
            model: &self.launch.model, thinking: self.launch.thinking,
            native_workflow: config.native_workflow.as_ref().filter(|_| self.runtime_kind == RuntimeKind::Native),
            native_map: match &map_start {
                Some(map::MapStart::Native { map, definition, request, parameters, files }) => Some(NativeMapInit::Start {
                    launch_id: &self.id, map, definition, request, parameters, files,
                    instructions: self.instructions.as_deref().expect("native manager instructions prepared"), thinking_level: self.launch.thinking,
                }),
                None if self.runtime_kind == RuntimeKind::Native && self.purpose == Some(Purpose::Manager) => {
                    Some(NativeMapInit::Resume { launch_id: &self.id })
                }
                _ => None,
            },
        };
        let bytes = encode_command(&init).expect("serializable Agent initialization");
        *self.stdin.lock().unwrap() = Some(stdin);
        *self.process.lock().unwrap() = Some(process);
        let writer = Arc::clone(&self.stdin);
        let weak = Arc::downgrade(self);
        tokio::task::spawn_blocking(move || {
            if write_pipe(&writer, &bytes).is_err() {
                if let Some(agent) = weak.upgrade() { agent.fail(FailureCode::ProcessExited.failure()); }
            }
        });
        let weak = Arc::downgrade(self);
        tokio::task::spawn_blocking(move || {
            let mut reader = BufReader::new(stdout);
            let mut line = Vec::new();
            loop {
                let frame = read_frame(&mut reader, &mut line);
                let Some(agent) = weak.upgrade() else { return; };
                let result = frame.and_then(|frame| agent.event(frame, &storage, &host));
                if let Err(failure) = result { agent.fail(failure); return; }
            }
        });
        Ok(())
    }

    fn event(self: &Arc<Self>, frame: Frame, storage: &Path, host: &std::sync::Weak<AppState>) -> Result<(), Failure> {
        if frame.agent_id != self.id { return Err(FailureCode::InvalidProtocol.failure()); }
        if frame.run_id != self.run_id { return Ok(()); }
        match frame.event {
            RuntimeEvent::Ready { conversation_id, manager_conversation_id, pid } if conversation_id != 0 && pid != 0 => {
                let visible = match (self.purpose, manager_conversation_id) {
                    (Some(Purpose::Manager), Some(manager)) if manager != 0 && manager != conversation_id => manager,
                    (Some(Purpose::Manager), _) | (_, Some(_)) => return Err(FailureCode::InvalidProtocol.failure()),
                    (_, None) => conversation_id,
                };
                // Serialize timeout and initialization; never publish metadata for a timed-out startup.
                let process = self.process.lock().unwrap();
                if self.status.borrow().status != Status::Starting
                    || !process.as_ref().is_some_and(|process| {
                        let handle = process.as_handle().as_raw_handle();
                        // SAFETY: the owned handle identifies the only Node of this Agent.
                        unsafe { GetProcessId(handle) == pid && WaitForSingleObject(handle, 0) == WAIT_TIMEOUT }
                    })
                    || !storage.join(DATABASE).is_file()
                {
                    return Err(FailureCode::InvalidProtocol.failure());
                }
                if self.resume_conversation.is_some_and(|original| conversation_id != original || self.status.borrow().conversation_id != Some(visible)) {
                    return Err(FailureCode::StorageIncomplete.failure());
                }
                if self.purpose == Some(Purpose::Chief) {
                    let claim = self.chief_claim.lock().unwrap();
                    let claim = claim.as_deref().expect("chief reservation precedes startup");
                    self.chief.register_durable(&self.id, claim).map_err(|_| FailureCode::ChiefRegistrationFailed.failure())?;
                }
                if self.resume_conversation.is_none() {
                    let state = host.upgrade().ok_or_else(|| FailureCode::StorageInitialization.failure())?;
                    let agent = Arc::clone(self);
                    let recorded = state.sessions.clock().unix_millis();
                    tokio::runtime::Handle::current().block_on(state.pi_durable.db.call(move |db| {
                        let view = agent.status.borrow();
                        agent.metadata(&view, visible, manager_conversation_id.map(|_| conversation_id)).insert(db, recorded)
                    })).map_err(|_| FailureCode::StorageInitialization.failure())?;
                }
                if self.resume_conversation.is_some() && self.runtime_kind == RuntimeKind::Native {
                    let command = encode_command(&Command::Resume).expect("serializable Resume command");
                    write_pipe(&self.stdin, &command).map_err(|error| FailureCode::InvalidProtocol.io(error))?;
                }
                self.status.send_modify(|view| {
                    view.conversation_id = Some(visible);
                    view.focused_conversation_id = Some(visible);
                    view.anchor_conversation_id = Some(conversation_id);
                    view.pid = Some(pid);
                    view.status = Status::Ready;
                });
                if self.resume_conversation.is_some() && self.runtime_kind.is_legacy() {
                    let command = encode_command(&Command::Resume).expect("serializable Resume command");
                    write_pipe(&self.stdin, &command).map_err(|error| FailureCode::InvalidProtocol.io(error))?;
                }
                Ok(())
            }
            RuntimeEvent::MapLaunchResult { command_id, launch_id, receipt } => {
                if let Some(sender) = self.receipts.lock().unwrap().remove(&command_id) {
                    let _ = sender.send((launch_id, receipt));
                }
                Ok(())
            }
            RuntimeEvent::Error { code } => Err(code.failure()),
            RuntimeEvent::AbortFinished { command_id, aborted } => {
                self.status.send_if_modified(|view| {
                    if !view.abort.as_ref().is_some_and(|(expected, _)| *expected == command_id) { return false; }
                    let (_, sender) = view.abort.take().unwrap();
                    view.status = Status::Ready;
                    view.abort_completed = aborted;
                    view.abort_failure = (!aborted).then_some(ABORT_REJECTED);
                    if aborted {
                        view.working = false;
                        view.streaming_text.clear();
                    }
                    let _ = sender.send(aborted);
                    true
                });
                Ok(())
            }
            RuntimeEvent::FocusApplied { command_id, applied, conversation_id } => {
                let Some((target, sender)) = self.focus_replies.lock().unwrap().remove(&command_id) else { return Ok(()); };
                if (applied && conversation_id != Some(target)) || (!applied && conversation_id.is_some()) {
                    return Err(FailureCode::InvalidProtocol.failure());
                }
                let accepted = applied && self.status.send_if_modified(|view| {
                    if !matches!(view.status, Status::Ready | Status::Aborting) { return false; }
                    view.focused_conversation_id = Some(target);
                    view.messages.clear();
                    view.tools.clear();
                    view.streaming_text.clear();
                    true
                });
                let _ = sender.send(accepted);
                Ok(())
            }
            RuntimeEvent::NativeProjection { calls, confirmations, phases } if self.runtime_kind == RuntimeKind::Native => {
                self.status.send_if_modified(|view| {
                    if !matches!(view.status, Status::Ready | Status::Aborting) { return false; }
                    view.workflow = Some(serde_json::json!({"calls":calls}));
                    view.confirmations = Some(confirmations);
                    view.phases = Some(phases);
                    true
                });
                Ok(())
            }
            RuntimeEvent::ApprovalAnswered { command_id, reply } if self.runtime_kind == RuntimeKind::Native => {
                if let Some(sender) = self.approval_replies.lock().unwrap().remove(&command_id) {
                    let _ = sender.send(reply);
                }
                Ok(())
            }
            event @ (RuntimeEvent::NativeNodeResult { .. } | RuntimeEvent::NativeChiefReportResult { .. })
                if self.runtime_kind == RuntimeKind::Native => {
                let (replies, command_id, ok, value, error) = match event {
                    RuntimeEvent::NativeNodeResult { command_id, ok, value, error } => (&self.native_node_replies, command_id, ok, value, error),
                    RuntimeEvent::NativeChiefReportResult { command_id, ok, value, error } => (&self.native_report_replies, command_id, ok, value, error),
                    _ => unreachable!("native command result"),
                };
                let reply = match (ok, error) {
                    (true, None) => Ok(value),
                    (false, Some(error)) => Err(error),
                    _ => return Err(FailureCode::InvalidProtocol.failure()),
                };
                if let Some(sender) = replies.lock().unwrap().remove(&command_id) { let _ = sender.send(reply); }
                Ok(())
            }
            RuntimeEvent::Operation { operation_id, conversation_id, operation } if self.runtime_kind == RuntimeKind::Native => {
                let state = host.upgrade().ok_or_else(|| FailureCode::InvalidProtocol.failure())?;
                tokio::spawn(native::handle(state, self.clone(), operation_id, conversation_id, operation));
                Ok(())
            }
            RuntimeEvent::Conversation { conversation_id, messages, tools, streaming_text, working } => {
                self.status.send_if_modified(|view| {
                    let restoring = self.resume_conversation.is_some() && view.status == Status::Starting;
                    let focused = view.focused_conversation_id.or(view.conversation_id);
                    let content = conversation_id.is_none() || conversation_id == focused;
                    let visible = conversation_id.is_none() || conversation_id == view.conversation_id;
                    if !content && !visible { return false; }
                    if !restoring && !matches!(view.status, Status::Ready | Status::Aborting) { return false; }
                    if content {
                        for message in messages {
                            if let Some(existing) = view.messages.iter_mut().find(|existing| existing.entry_id == message.entry_id) {
                                *existing = message;
                            } else {
                                if view.messages.len() == MESSAGE_WINDOW { view.messages.pop_front(); }
                                view.messages.push_back(message);
                            }
                        }
                        merge_tools(&mut view.tools, tools);
                        if !restoring { view.streaming_text = streaming_text; }
                    }
                    if visible && !restoring { view.working = working; }
                    true
                });
                Ok(())
            }
            event if matches!(self.status.borrow().status, Status::Ready | Status::Aborting) => {
                match event {
                    RuntimeEvent::InputAccepted { command_id, submission_id } if submission_id != 0 => {
                        self.complete_input(command_id, Some(submission_id));
                    }
                    RuntimeEvent::InputRejected { command_id } => self.complete_input(command_id, None),
                    RuntimeEvent::InputCompleted { request_id } => self.status.send_modify(|view| {
                        view.input_completed = Some(request_id);
                        view.input_failure = None;
                    }),
                    RuntimeEvent::InputFailed { request_id, code } => self.status.send_modify(|view| {
                        view.input_completed = None;
                        view.input_failure = Some(InputFailure { request_id, message: code.message(), code });
                    }),
                    _ => return Err(FailureCode::InvalidProtocol.failure()),
                }
                Ok(())
            }
            _ => Err(FailureCode::InvalidProtocol.failure()),
        }
    }

    fn complete_input(&self, id: u64, result: Option<u64>) {
        if let Some(sender) = self.pending.lock().unwrap().remove(&id) {
            let _ = sender.send(result);
        }
    }

    fn timeout(&self) {
        let mut process = self.process.lock().unwrap();
        if self.status.borrow().status == Status::Starting {
            self.fail_owned(&mut process, FailureCode::InitializationTimeout.failure());
        }
    }

    fn fail(&self, failure: Failure) {
        self.fail_owned(&mut self.process.lock().unwrap(), failure);
    }

    fn fail_owned(&self, process: &mut Option<WindowsOwnedRuntime>, mut failure: Failure) {
        if matches!(self.status.borrow().status, Status::Failed | Status::Releasing | Status::Released | Status::ReleaseUnconfirmed) { return; }
        if let Some(child) = process.as_ref() {
            if matches!(failure.code, FailureCode::ProcessExited) {
                // Preserve the real exit code before cleanup could terminate the Job.
                let handle = child.as_handle().as_raw_handle();
                let mut code = 0;
                // SAFETY: the Job still owns this live process handle. EOF can precede signaling.
                if unsafe { WaitForSingleObject(handle, 100) == WAIT_OBJECT_0 && GetExitCodeProcess(handle, &mut code) != 0 } {
                    failure.exit_code = Some(code);
                }
            }
            if child.release(EXIT_TIMEOUT).is_ok() {
                process.take();
                self.stdin.lock().unwrap().take();
            } else {
                failure.exit_unconfirmed = true;
            }
        }
        self.status.send_modify(|view| {
            view.status = Status::Failed;
            view.abort.take();
            view.failure = Some(failure);
            view.working = false;
            view.streaming_text.clear();
        });
        self.pending.lock().unwrap().clear();
        self.close_workflow(process.is_none());
    }
}

fn merge_tools(rows: &mut Vec<ToolSummary>, summaries: Vec<ToolSummary>) {
    for tool in summaries {
        // The active round is at the end; preserve the native call order.
        let existing = rows.iter_mut().rev()
            .take_while(|row| row.entry_id >= tool.entry_id)
            .find(|row| row.identity() == tool.identity());
        if let Some(existing) = existing { *existing = tool; }
        else { rows.push(tool); }
    }
}

fn check_cli(cli: &Path) -> Result<(), Failure> {
    if cli.is_file() { Ok(()) } else { Err(FailureCode::CliNotFound.failure()) }
}

fn write_pipe(writer: &Mutex<Option<PipeWriter>>, bytes: &[u8]) -> io::Result<()> {
    writer.lock().unwrap().as_mut().ok_or(io::ErrorKind::BrokenPipe)?.write_all(bytes)
}

fn encode_command(value: &impl Serialize) -> serde_json::Result<Vec<u8>> {
    let mut line = serde_json::to_vec(value)?;
    line.push(b'\n');
    Ok(line)
}

fn read_receipt_event(
    runtime: &Runtime, storage: &Path, id: &str, run_id: &str, mode: &str, mut init: serde_json::Value,
) -> Result<RuntimeEvent, Failure> {
    let config = runtime.config.as_ref().ok_or_else(|| FailureCode::StorageIncomplete.failure())?;
    let executable = resolve_node(&config.node).ok_or_else(|| FailureCode::NodeNotFound.failure())?;
    check_cli(&runtime.cli)?;
    let mut reader = WindowsOwnedRuntime::spawn(&executable, storage, &[runtime.cli.as_os_str(), OsStr::new(mode)])
        .map_err(|error| FailureCode::NodeStartFailed.io(error))?;
    let result = (|| {
        init["agentId"] = id.into();
        init["runId"] = run_id.into();
        init["database"] = serde_json::json!(storage.join(DATABASE));
        init["commandId"] = 1.into();
        init["runtimeKind"] = serde_json::json!(RuntimeKind::Native);
        let bytes = encode_command(&init).map_err(|_| FailureCode::InvalidProtocol.failure())?;
        reader.stdin.take().expect("runtime stdin").write_all(&bytes).map_err(|error| FailureCode::InvalidProtocol.io(error))?;
        let stdout = reader.stdout.take().expect("runtime stdout");
        let frame = read_frame(&mut BufReader::new(stdout), &mut Vec::new())?;
        if frame.agent_id != id || frame.run_id != run_id { return Err(FailureCode::InvalidProtocol.failure()); }
        match frame.event {
            RuntimeEvent::Error { code } => Err(code.failure()),
            event => Ok(event),
        }
    })();
    reader.release(EXIT_TIMEOUT).map_err(|error| FailureCode::ObservationFailed.io(error))?;
    result
}

fn read_frame(reader: &mut impl BufRead, line: &mut Vec<u8>) -> Result<Frame, Failure> {
    line.clear();
    match reader.take(MAX_FRAME).read_until(b'\n', line) {
        Ok(0) | Err(_) => Err(FailureCode::ProcessExited.failure()),
        Ok(_) if line.last() == Some(&b'\n') => serde_json::from_slice(line).map_err(|_| FailureCode::InvalidProtocol.failure()),
        Ok(_) => Err(FailureCode::InvalidProtocol.failure()),
    }
}
