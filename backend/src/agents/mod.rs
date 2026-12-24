//! 从 Dock 创建一个 Agent：命名、单次输入合成、后端拥有的发起生命周期。
//!
//! 一次创建只属于它自己：显示名可以重复，对象身份来自 Herdr 返回的 Tab / Pane 标识，harness 的
//! 控制别名由后端单独生成，不拿可能重名、含中文或空格的 Tab 名当唯一身份。创建任务在后端运行，
//! 与提交它的 HTTP 请求连接解耦；请求断开只失去观察，不会取消已经接受的创建。
//!
//! 发起阶段与独立到达的原生事件分别记录。失败保留已经取得的对象标识，不删除、不重建、不重发。

pub mod history;
pub(crate) mod progress;
pub(crate) mod messaging;
pub mod resume;
pub(crate) mod startup;

use crate::{AppState, tasks, agent_host};

#[derive(Debug)]
pub(crate) enum Error {
    Invalid(&'static str, String), Conflict(&'static str, String), NotFound(&'static str, String), Internal(&'static str, String),
    Task(crate::tasks::TaskError, &'static str), Dock(crate::docks::DockError), Browse(crate::docks::browse::BrowseError), Chief(crate::chief::Error),
    ResumeFailure(serde_json::Value),
}
/// Agent 名称预览请求：指定已登记 dock、Task 和本次可选的 harness／Suite。
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct AgentPreviewRequest {
    dock: String,
    task_id: String,
    #[serde(default, deserialize_with = "present_value")]
    harness: Option<tasks::Harness>,
    #[serde(default, deserialize_with = "nullable_override")]
    suite: Option<Option<String>>,
}

pub(crate) fn default_send_initial_message() -> bool { true }

pub(crate) mod placement_migration;

/// 发起 Agent 的请求：沿用预览的名称和短编号；input 可为空。
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LaunchAgentRequest {
    #[serde(default = "default_send_initial_message")]
    send_initial_message: bool,
    dock: String,
    task_id: String,
    agent_no: String,
    #[serde(default, deserialize_with = "present_value")]
    input: Option<String>,
    retro: Option<history::RecordSelector>,
    /// Launch-only overrides; omitted fields retain the saved Task values.
    #[serde(default, deserialize_with = "present_value")]
    harness: Option<tasks::Harness>,
    #[serde(default, deserialize_with = "nullable_override")]
    suite: Option<Option<String>>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    thinking: Option<String>,
    #[serde(default, deserialize_with = "nullable_override")]
    skill: Option<Option<String>>,
    skill_args: Option<String>,
    #[serde(default, deserialize_with = "present_value")]
    prompt: Option<String>,
    /// 本次发起的快捷标题；留空时显示短编号。
    #[serde(default, deserialize_with = "present_value")]
    quick_title: Option<String>,
    /// 预览时看到的名称；若发起名称变化，明确拒绝而不是悄悄改名。
    #[serde(default)]
    expected_name: Option<String>,
}

// Omission inherits the Task; explicit null clears the optional selection.
fn nullable_override<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Option<String>>, D::Error> {
    Option::deserialize(deserializer).map(Some)
}

pub(crate) fn present_value<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(deserializer: D) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

fn apply_environment_overrides(task: &mut Task, harness: Option<tasks::Harness>, suite: Option<Option<String>>) {
    if let Some(harness) = harness { task.harness = harness; }
    if let Some(suite) = suite { task.env.suite = suite; }
}

/// Agent 名称预览的成功响应：本次发起使用的名称和短编号。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AgentPreviewResponse {
    agent_no: String,
    name: String,
    dock: String,
    dock_name: String,
    task_id: String,
    task_name: String,
    harness: &'static str,
}

pub(crate) async fn preview_agent(state: &AppState, input: AgentPreviewRequest) -> Result<AgentPreviewResponse, Error> {
    let dock = agent_dock(state, &input.dock).await?;
    let mut task = state.tasks.get(&input.task_id).await.map_err(|error| Error::Task(error, ""))?;
    apply_environment_overrides(&mut task, input.harness, input.suite);
    if let Err(error) = state.tasks.validate_suite(&task) {
        return Err(Error::Task(error, ""));
    }
    let agent_no = new_agent_no();
    let name = match task.harness {
        tasks::Harness::PiDurable => console_task_name(task.task_type, &agent_no)?,
        tasks::Harness::Pi | tasks::Harness::Omp => render_agent_name(&task.name, &input.dock, &agent_no, None),
    };
    Ok(AgentPreviewResponse {
        agent_no,
        name,
        dock_name: launch_dock_name(&input.dock).to_owned(),
        dock,
        task_id: task.id,
        task_name: task.name,
        harness: task.harness.label(),
    })
}

pub use crate::agent_host::HarnessStartOutcome;

/// Only a classified refusal is eligible for fallback. Even a known effect of
/// `NotStarted` is insufficient when the underlying error is unclassified.
#[derive(Debug)]
pub enum AgentLaunchError {
    HarnessStartRejected(HostError),
    Unclassified { effect: HarnessStartOutcome, diagnostic: AgentLaunchDiagnostic },
}

/// The verified subset of launch errors that is safe to match in configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AgentLaunchFallback {
    HarnessStartRejected,
    ChiefAlreadyExists,
}

impl AgentLaunchFallback {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        [Self::HarnessStartRejected, Self::ChiefAlreadyExists].into_iter().find(|candidate| candidate.name() == name)
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::HarnessStartRejected => "HarnessStartRejected",
            Self::ChiefAlreadyExists => "ChiefAlreadyExists",
        }
    }
}

impl AgentLaunchError {
    pub(crate) fn fallback_candidate(&self) -> Option<AgentLaunchFallback> {
        match self {
            Self::HarnessStartRejected(_) => Some(AgentLaunchFallback::HarnessStartRejected),
            Self::Unclassified { .. } => None,
        }
    }

    pub fn effect(&self) -> HarnessStartOutcome {
        match self {
            Self::HarnessStartRejected(_) => HarnessStartOutcome::NotStarted,
            Self::Unclassified { effect, .. } => *effect,
        }
    }

    /// Stable attribution for Trigger logs. Raw host replies can contain credentials.
    pub(crate) fn diagnostic_code(&self) -> &'static str {
        match self {
            Self::HarnessStartRejected(error) => error.code(),
            Self::Unclassified { diagnostic, .. } => match diagnostic {
                AgentLaunchDiagnostic::Host(error) => error.code(),
                AgentLaunchDiagnostic::Preparation(_) => "agent-preparation-rejected",
                AgentLaunchDiagnostic::Placement { code, .. } => code,
                AgentLaunchDiagnostic::Binding(_) => "agent-binding-failed",
                AgentLaunchDiagnostic::Prompt(_) => "prompt-dictionary-invalid",
                AgentLaunchDiagnostic::Input { code } => code,
                AgentLaunchDiagnostic::Completion(_) => "agent-launch-completion-unknown",
            },
        }
    }

    fn unclassified(effect: HarnessStartOutcome, diagnostic: AgentLaunchDiagnostic) -> Self {
        Self::Unclassified { effect, diagnostic }
    }
}

#[derive(Debug)]
pub enum AgentLaunchDiagnostic {
    Preparation(AgentPreparationError),
    Host(HostError),
    Placement { code: &'static str, message: String },
    Binding(AgentBindingFailure),
    Prompt(anyhow::Error),
    Input { code: &'static str },
    Completion(tokio::task::JoinError),
}

#[derive(Debug)]
pub struct AgentBindingFailure {
    chief: Result<(), crate::chief::Error>,
    delegation: Result<(), std::io::Error>,
}

/// Rejected before any host launch. The HTTP adapter retains the original error.
#[derive(Debug)]
pub struct AgentPreparationError(pub(crate) Error);

impl From<Error> for AgentPreparationError {
    fn from(error: Error) -> Self { Self(error) }
}

impl From<AgentPreparationError> for AgentLaunchError {
    fn from(error: AgentPreparationError) -> Self {
        Self::unclassified(HarnessStartOutcome::NotStarted, AgentLaunchDiagnostic::Preparation(error))
    }
}

/// An accepted launch continues even if the caller drops this receipt.
#[derive(Debug)]
pub struct AcceptedAgentLaunch {
    pub view: AgentLaunch,
    completion: tokio::task::JoinHandle<Result<(), AgentLaunchError>>,
}

impl AcceptedAgentLaunch {
    /// Wait for this same launch, including existing initial-input retries.
    pub async fn finish(self) -> Result<(), AgentLaunchError> {
        self.completion.await.map_err(|error| AgentLaunchError::unclassified(
            HarnessStartOutcome::Unknown, AgentLaunchDiagnostic::Completion(error),
        ))?
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct AgentLaunchSnapshot {
    #[serde(default = "default_send_initial_message")]
    pub(crate) send_initial_message: bool,
    harness: tasks::Harness,
    #[serde(deserialize_with = "Option::<String>::deserialize")]
    suite: Option<String>,
    model: String,
    thinking: String,
    #[serde(deserialize_with = "Option::<String>::deserialize")]
    skill: Option<String>,
    prompt: String,
}

pub async fn launch_agent(state: AppState, input: LaunchAgentRequest) -> Result<AcceptedAgentLaunch, AgentPreparationError> {
    let prepared = prepare_launch(&state, input, LaunchSource::Manual).await?;
    accept_launch(state, prepared).await
}

pub(crate) struct BotAgent {
    pub(crate) task: Task,
    pub(crate) dock: String,
    pub(crate) input: String,
    pub(crate) files: Vec<crate::scheduler::maps::ResolvedFile>,
}

impl BotAgent {
    async fn prepare(self, state: &AppState, snapshot: Option<&AgentLaunchSnapshot>, agent_no: String) -> Result<PreparedLaunch, AgentPreparationError> {
        let input = LaunchAgentRequest {
            send_initial_message: snapshot.is_none_or(|selection| selection.send_initial_message),
            dock: self.dock, task_id: String::new(), agent_no,
            input: Some(self.input), retro: None, expected_name: None,
            harness: snapshot.map(|selection| selection.harness),
            suite: snapshot.map(|selection| selection.suite.clone()),
            model: snapshot.map(|selection| selection.model.clone()),
            thinking: snapshot.map(|selection| selection.thinking.clone()),
            skill: snapshot.map(|selection| selection.skill.clone()),
            skill_args: None,
            prompt: snapshot.map(|selection| selection.prompt.clone()),
            quick_title: None,
        };
        prepare_launch(state, input, LaunchSource::Bot { task: self.task, files: self.files }).await
    }

    pub(crate) async fn validate(self, state: &AppState, snapshot: Option<&AgentLaunchSnapshot>) -> Result<(), AgentPreparationError> {
        let prepared = self.prepare(state, snapshot, "000000".into()).await?;
        state.tasks.validate_environment(&prepared.task).map_err(task_preparation_error)?;
        Ok(())
    }

    pub(crate) async fn launch(self, state: AppState, snapshot: Option<&AgentLaunchSnapshot>) -> Result<AcceptedAgentLaunch, AgentPreparationError> {
        let prepared = self.prepare(&state, snapshot, new_agent_no()).await?;
        accept_launch(state, prepared).await
    }
}

enum LaunchSource {
    Manual,
    Bot { task: Task, files: Vec<crate::scheduler::maps::ResolvedFile> },
    Delegation(Task),
}

pub(crate) struct PreparedLaunch {
    pub(crate) started_at: Instant,
    pub(crate) dock: String,
    pub(crate) task: Task,
    pub(crate) name: String,
    pub(crate) preset: tasks::catalog::ResolvedPreset,
    pub(crate) selection: AgentLaunchSelection,
}

/// An operator confirms every setting. Only the fixed prompt comes from the Task.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct DelegatedOptions {
    dock: String,
    user_input: String,
    quick_title: String,
    harness: tasks::Harness,
    #[serde(deserialize_with = "Option::<String>::deserialize")]
    suite: Option<String>,
    model: String,
    thinking: String,
    #[serde(deserialize_with = "Option::<String>::deserialize")]
    skill: Option<String>,
    skill_args: String,
}

impl DelegatedOptions {
    pub(crate) async fn prepare(self, state: &AppState, task: Task, agent_no: String) -> Result<PreparedLaunch, Error> {
        if self.user_input.trim().is_empty() {
            return Err(Error::Invalid("delegation-input-required", "必须明确本次业务输入。".into()));
        }
        let input = LaunchAgentRequest {
            send_initial_message: true, dock: self.dock, task_id: String::new(), agent_no,
            input: Some(self.user_input), retro: None, expected_name: None,
            harness: Some(self.harness), suite: Some(self.suite), model: Some(self.model),
            thinking: Some(self.thinking), skill: Some(self.skill), skill_args: Some(self.skill_args),
            prompt: None, quick_title: Some(self.quick_title),
        };
        prepare_launch(state, input, LaunchSource::Delegation(task)).await.map_err(|error| error.0)
    }
}

fn task_preparation_error(error: tasks::TaskError) -> Error {
    Error::Task(error, " 未创建 Herdr Tab、未启动 harness、未提交输入。")
}

async fn prepare_launch(
    state: &AppState,
    input: LaunchAgentRequest,
    source: LaunchSource,
) -> Result<PreparedLaunch, AgentPreparationError> {
    let started_at = Instant::now();
    if !is_valid_agent_no(&input.agent_no) {
        return Err(Error::Invalid(
            "agent-no-invalid",
            "Agent 名称预览的短编号 agentNo 必须是 6 个小写十六进制字符。".to_string(),
        ).into());
    }
    let dock = agent_dock(state, &input.dock).await?;
    let delegated = matches!(&source, LaunchSource::Delegation(_));
    let (mut task, file_inputs) = match source {
        LaunchSource::Manual => (state.tasks.get(&input.task_id).await.map_err(task_preparation_error)?, Vec::new()),
        LaunchSource::Bot { task, files } => (task, files),
        LaunchSource::Delegation(task) => (task, Vec::new()),
    };
    if task.task_type != tasks::TaskType::Normal {
        return Err(Error::Invalid(
            "task-role-retired",
            "pi/omp 的 chief 与 manager 发起入口已退役；请在 Console 发起 chief，或通过 Map 发起 manager。".to_string(),
        ).into());
    }
    task.harness.require_herdr().map_err(task_preparation_error)?;
    if let Some(harness) = input.harness { harness.require_herdr().map_err(task_preparation_error)?; }
    apply_environment_overrides(&mut task, input.harness, input.suite);
    if let Some(model) = input.model { task.trigger.model = model; }
    if let Some(thinking) = input.thinking { task.trigger.thinking = thinking; }
    if let Some(skill) = input.skill { task.trigger.skill = skill; }
    if task.trigger.skill.is_none() && input.skill_args.as_deref().is_some_and(|args| !args.is_empty()) {
        return Err(Error::Invalid("skill-required", "请先选择初始 Skill 再填写参数。".into()).into());
    }
    if let Some(prompt) = input.prompt { task.trigger.prompt = prompt; }
    let quick_title = normalize_quick_title(input.quick_title)?;
    let name = render_agent_name(&task.name, &input.dock, &input.agent_no, quick_title.as_deref());
    if let Some(expected) = input.expected_name {
        if expected != name {
            return Err(Error::Conflict(
                "name-preview-stale",
                "Task在预览之后发生了变化，本次名称已不同；请重新预览后再创建。".to_string(),
            ).into());
        }
    }

    let mut preset = state.tasks.catalog().and_then(|catalog| {
        if delegated {
            use tasks::catalog::{ExecutionRole, ExtensionScope};
            catalog.resolve_for_scope(&task, ExtensionScope::from(ExecutionRole::Standalone).with_chief_report())
        } else {
            catalog.resolve(&task, input.send_initial_message)
        }
    }).map_err(task_preparation_error)?;
    crate::agent_host::native_status::select_host(&state.agent_host, &mut preset.env);
    if let Err(message) = preset.env.check_entrypoints() {
        return Err(Error::Internal(
            "extension-entrypoint-invalid",
            format!("{message} 未创建 Herdr Tab、未启动 harness、未提交输入。"),
        ).into());
    }
    let retro_input = match &input.retro {
        Some(selector) => resume::retro_input(state, selector, input.send_initial_message.then_some(input.input.as_deref().unwrap_or_default())).await?,
        None if task.id == "task-retro" => return Err(Error::Invalid("retro-record-required", "请选择一个明确的历史原生会话记录。".into()).into()),
        None => None,
    };
    let selection = AgentLaunchSelection {
        dock_id: input.dock.trim().to_owned(),
        quick_title,
        send_initial_message: input.send_initial_message,
        skill_args: input.skill_args,
        input: input.input.filter(|_| input.send_initial_message),
        file_inputs,
        retro_input,
        retro: input.retro,
    };
    Ok(PreparedLaunch { started_at, dock, task, name, preset, selection })
}

async fn accept_launch(state: AppState, prepared: PreparedLaunch) -> Result<AcceptedAgentLaunch, AgentPreparationError> {
    let PreparedLaunch { started_at, dock, task, name, mut preset, selection } = prepared;
    preset.env.suite_args = state.tasks.prepare_environment(&task, Path::new(&dock)).map_err(task_preparation_error)?;
    let launch_id = new_launch_id();
    let chief = (task.task_type == tasks::TaskType::Chief).then(|| Arc::clone(&state.chief));
    if let Some(chief) = &chief {
        chief.reserve_launch(&launch_id).map_err(Error::Chief)?;
    }
    let view = AgentLaunch::starting(launch_id, name, dock.clone(), task.id.clone())
        .observed(started_at, selection.send_initial_message);
    let job = state.agent_launches.insert(view.clone()).await;
    let host = Arc::clone(&state.agent_host);
    let prompts = state.prompts.clone();
    let completion = tokio::spawn(async move {
        let send = selection.send_initial_message;
        let result = run_launch(
            host,
            Arc::clone(&state.launches),
            prompts,
            &job,
            &task,
            preset,
            &dock,
            selection,
            &state.chief,
            Arc::clone(&state.topology),
            None,
        ).await;
        job.lock().await.finish_observation(&task, send);
        result
    });
    Ok(AcceptedAgentLaunch { view, completion })
}

pub(crate) async fn agent_dock(state: &AppState, requested: &str) -> Result<String, Error> {
    let trimmed = requested.trim();
    if trimmed.is_empty() {
        return Err(Error::Invalid(
            "dock-required",
            "请选择已登记的 dock。".to_string(),
        ));
    }
    let path = state.docks.resolve(trimmed).await.map_err(Error::Dock)?;
    crate::docks::browse::checked_root(&path).map_err(Error::Browse)?;
    Ok(path)
}



use std::collections::HashMap;
use std::path::Path;
use std::process;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::agent_host::{HostClient, HostError};
use crate::tasks::Task;

/// Agent 显示名短编号的长度（小写十六进制字符数）。
pub const AGENT_NO_LEN: usize = 6;

/// 一次创建在页面上可见的阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    /// 正在查找容器并启动目标。
    Starting,
    /// 已获得目标位置，等待本次会话完成输入初始化。
    Initializing,
    /// 目标 harness 已就绪，正在提交初始指示。
    Submitting,
    /// 接入和输入就绪已确认，需要发送的初始指示已提交。
    Succeeded,
    /// 任一步失败或超时；已取得的现场标识仍保留在结果里。
    Failed,
}

impl Stage {
    fn is_terminal(self) -> bool {
        matches!(self, Self::Succeeded | Self::Failed)
    }
}

/// 失败发生的位置；与顶部 `stage` 分开，避免把“启动失败”和“提交失败”混成同一种情况。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FailureStage {
    Workspace,
    Tab,
    Start,
    Submit,
}

/// 一次失败的可定位说明。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Failure {
    pub stage: FailureStage,
    pub code: String,
    pub message: String,
}

/// Distinguish a proved non-submission from an unconfirmed external effect.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UnconfirmedInput {
    NotSubmitted,
    Rejected,
    Unknown,
}

/// 公开的发起状态；也是发起被接受时的回执与页面轮询读取的同一形状。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentLaunch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    progress: Option<progress::Progress>,
    #[serde(skip)]
    trace: Option<Arc<progress::Trace>>,
    /// 本次发起的生命周期标识（不是 Herdr Tab ID）。
    pub launch_id: String,
    /// 启动后登记的持久 Agent 标识，与显示名短编号无关。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    /// 本次发起名称，也是新建 Herdr Tab 的标题。
    pub name: String,
    /// 发起的已登记 Dock 目录。
    pub dock: String,
    /// 发起被接受时使用的 Task 标识。
    pub task_id: String,
    pub stage: Stage,
    /// The host's startup evidence, independent of terminal placement and Agent admission.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub harness_start_outcome: Option<HarnessStartOutcome>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub admission_timed_out: bool,
    /// 只有初始指示提交被确认后才为 true；失败时不把未知说成已提交。
    pub input_submitted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_outcome: Option<UnconfirmedInput>,
    /// 失败阶段与说明；成功时不出现。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
}

impl AgentLaunch {
    pub(crate) fn observed(mut self, start: Instant, send: bool) -> Self {
        let trace = progress::Trace::new(start, send);
        self.progress = Some(trace.progress());
        self.trace = Some(Arc::new(trace));
        self
    }

    fn trace(&mut self) -> &mut progress::Trace {
        Arc::make_mut(self.trace.as_mut().expect("accepted task has a launch trace"))
    }

    pub(crate) fn finish_observation(&mut self, task: &Task, send: bool) {
        let trace = self.trace.take().expect("task completes once");
        self.progress = Some(trace.progress());
        trace.log(task, send, self);
    }

    pub fn starting(launch_id: String, name: String, dock: String, task_id: String) -> Self {
        Self {
            progress: None, trace: None,
            launch_id,
            agent_id: None,
            name,
            dock,
            task_id,
            stage: Stage::Starting,
            harness_start_outcome: None,
            admission_timed_out: false,
            input_submitted: false,
            input_outcome: None,
            failure: None,
        }
    }
}

/// 进程内的发起生命周期表：按发起标识读取当前状态。
///
/// 这里不是 Agent 列表，也不提供历史或恢复；它只让提交发起请求的页面在请求结束后观察同一次发起。
/// 每次发起各自独立，不共享全局发起资格。
pub struct AgentLaunches {
    jobs: Mutex<HashMap<String, Arc<Mutex<AgentLaunch>>>>,
}

impl AgentLaunches {
    pub fn new() -> Self {
        Self {
            jobs: Mutex::new(HashMap::new()),
        }
    }

    /// 登记一次已接受的创建并返回它的状态句柄。
    pub async fn insert(&self, view: AgentLaunch) -> Arc<Mutex<AgentLaunch>> {
        let handle = Arc::new(Mutex::new(view.clone()));
        self.jobs
            .lock()
            .await
            .insert(view.launch_id.clone(), handle.clone());
        handle
    }

    pub(crate) async fn collect_pending_cwds(&self, cwds: &mut Vec<String>) {
        let mut collect = |view: &AgentLaunch| {
            if !view.stage.is_terminal() { cwds.push(view.dock.clone()); }
        };
        // The table retains finished jobs. Only keep handles we need to wait for.
        let mut busy = Vec::new();
        for job in self.jobs.lock().await.values() {
            match job.try_lock() {
                Ok(view) => collect(&view),
                Err(_) => busy.push(Arc::clone(job)),
            }
        }
        for job in busy {
            let view = job.lock().await;
            collect(&view);
        }
    }

    /// 读取一次创建当前的状态；未知标识是 `None`，不会被解释成成功或失败。
    pub async fn get(&self, id: &str) -> Option<AgentLaunch> {
        let handle = self.jobs.lock().await.get(id).cloned()?;
        let mut view = handle.lock().await.clone();
        if let Some(trace) = view.trace.take() { view.progress = Some(trace.progress()); }
        Some(view)
    }
}

impl Default for AgentLaunches {
    fn default() -> Self {
        Self::new()
    }
}

/// 生成 Agent 显示编号，不是持久 Agent 标识或 Herdr Tab ID。
pub fn new_agent_no() -> String {
    format!("{:06x}", next_token() & 0xff_ffff)
}

/// 生成一次创建的生命周期标识。
pub fn new_launch_id() -> String {
    format!("bc-{:012x}", next_token() & 0xffff_ffff_ffff)
}

/// 校验名称预览和创建共用的短编号格式。
pub fn is_valid_agent_no(value: &str) -> bool {
    value.len() == AGENT_NO_LEN
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn launch_dock_name(dock_id: &str) -> &str {
    let id = dock_id.trim();
    id.rsplit(['/', '\\']).find(|part| !part.is_empty()).unwrap_or(id)
}

pub(crate) fn normalize_quick_title(input: Option<String>) -> Result<Option<String>, Error> {
    let Some(title) = input else { return Ok(None) };
    let trimmed = title.trim();
    if trimmed.is_empty() { return Ok(None); }
    if trimmed.contains(['\r', '\n', '\u{2028}', '\u{2029}']) {
        return Err(Error::Invalid("invalid-quick-title", "快捷标题必须是单行文本。".into()));
    }
    Ok(Some(if trimmed.len() == title.len() { title } else { trimmed.to_owned() }))
}

pub(crate) fn console_task_name(task_type: tasks::TaskType, suffix: &str) -> Result<String, Error> {
    match task_type {
        tasks::TaskType::Normal => Ok(format!("Agent · {suffix}")),
        tasks::TaskType::Chief => Ok(format!("Chief · {suffix}")),
        tasks::TaskType::Manager => Err(Error::Invalid("console-manager-map-required", "manager 必须通过 Map 发起。".into())),
    }
}

/// 使用 Dock ID 末段而非本机目录；快捷标题只替代编号，不参与初始输入。
pub(crate) fn render_agent_name(task_name: &str, dock_id: &str, agent_no: &str, quick_title: Option<&str>) -> String {
    let dock_name = launch_dock_name(dock_id);
    let suffix = quick_title.unwrap_or(agent_no);
    format!("[{task_name}] {dock_name} · {suffix}")
}

/// 目标 harness 的原生启动参数：只有显式配置时才传 `--model` / `--thinking`。
///
/// 模型使用本次元数据快照中的完整 provider / model 映射；默认值不传覆盖。
/// 原生会话位置与自动续接均由 harness 的有效配置决定，不覆盖目录或强制新建。
/// 两种 Harness 均关闭扩展自动发现，只显式加载本次快照的固定与 Task 所选入口。
pub fn agent_launch_args(
    env: &crate::tasks::catalog::ResolvedEnvConfig,
    trigger: Option<&crate::tasks::catalog::ResolvedTriggerConfig>,
) -> Vec<String> {
    agent_args(env, trigger.and_then(|trigger| trigger.provider_model.as_deref()),
        trigger.and_then(|trigger| trigger.thinking.as_deref()))
}

fn agent_args(env: &tasks::catalog::ResolvedEnvConfig, model: Option<&str>, thinking: Option<&str>) -> Vec<String> {
    let mut args = Vec::new();
    if let Some(model) = model { args.extend(["--model".to_owned(), model.to_owned()]); }
    if let Some(thinking) = thinking { args.extend(["--thinking".to_owned(), thinking.to_owned()]); }
    args.push("--no-extensions".to_string());
    args.extend(env.suite_args.iter().cloned());
    for extension in &env.extensions {
        let entry = extension.entrypoint.to_string_lossy();
        let mut canonical = None;
        if args.windows(2).any(|pair| pair[0] == "--extension" && (
            crate::docks::same_path(&pair[1], &entry) || extension.is_connect_argo() && canonical
                .get_or_insert_with(|| extension.entrypoint.canonicalize().ok()).as_ref()
                .is_some_and(|path| Path::new(&pair[1]).canonicalize().is_ok_and(|candidate| &candidate == path))
        )) { continue; }
        args.push("--extension".to_string());
        args.push(entry.into_owned());
    }
    args
}

pub(crate) struct AgentLaunchSelection {
    pub(crate) send_initial_message: bool,
    pub(crate) dock_id: String,
    pub(crate) quick_title: Option<String>,
    pub(crate) input: Option<String>,
    pub(crate) skill_args: Option<String>,
    pub(crate) file_inputs: Vec<crate::scheduler::maps::ResolvedFile>,
    pub(crate) retro_input: Option<String>,
    pub(crate) retro: Option<history::RecordSelector>,
}

/// 执行一次已接受的创建；调用方已经固定了 Task 与 Dock 的当时取值。
///
/// 每次发起都须核验原生身份、接入和输入就绪，不等待模型作答。
pub(crate) async fn run_launch(
    host: Arc<HostClient>,
    launches: Arc<agent_host::launch::Launches>,
    prompts: crate::prompts::PromptDictionary,
    job: &Mutex<AgentLaunch>,
    task: &Task,
    preset: crate::tasks::catalog::ResolvedPreset,
    dock: &str,
    selection: AgentLaunchSelection,
    role_authority: &crate::chief::Authority,
    topology: Arc<crate::chief_topology::Topology>,
    delegation: Option<crate::chief_delegation::Launch>,
) -> Result<(), AgentLaunchError> {
    use HarnessStartOutcome::Started;

    let authority = (task.task_type == tasks::TaskType::Chief).then_some(role_authority);
    let (name, events) = {
        let mut view = job.lock().await;
        (view.name.clone(), Arc::clone(&view.trace().events))
    };
    use agent_host::host::StartError;
    use startup::{Destination, LaunchSelection, TaskStartFailure};
    let kind = task.harness.label();
    let progress = async |effect| {
        let mut view = job.lock().await;
        view.trace().host = Some(Instant::now());
        view.harness_start_outcome = Some(effect);
        view.stage = Stage::Initializing;
    };
    let AgentLaunchSelection { dock_id, quick_title, send_initial_message, input, skill_args, file_inputs, retro_input, retro } = selection;
    let launch_selection = LaunchSelection {
        events: Some(events),
        role: if authority.is_some() { agent_host::launch::LaunchRole::Chief }
            else if delegation.is_some() { agent_host::launch::LaunchRole::Business }
            else { agent_host::launch::LaunchRole::Standalone },
        dock_id: Some(&dock_id),
        quick_title, send_initial_message, input, skill_args, retro,
        origin: Some(match &delegation {
            Some(launch) => history::LaunchOrigin::Delegation { id: launch.id.clone() },
            None => history::LaunchOrigin::Task,
        }),
    };
    let started = match startup::start_task(host.launcher(), &launches,
        Destination { cwd: Some(dock), title: &name, kind }, &preset, task, launch_selection, progress).await
    {
        Ok(started) => started,
        Err(error) => {
            {
                let mut view = job.lock().await;
                view.trace().host.get_or_insert_with(Instant::now);
                view.agent_id = error.admitted.map(|(agent_id, _)| agent_id);
                view.admission_timed_out = matches!(error.kind, TaskStartFailure::Admission(HostError::Timeout(agent_host::launch::ADMISSION_WAIT)));
            }
            let (stage, diagnostic) = match error.kind {
                TaskStartFailure::Start(StartError::Workspace(error)) => (FailureStage::Workspace, error),
                TaskStartFailure::Start(StartError::Tab(error)) => (FailureStage::Tab, error),
                TaskStartFailure::Start(StartError::Harness(error)) | TaskStartFailure::Admission(error) => (FailureStage::Start, error),
            };
            return Err(fail(job, stage, diagnostic, authority, error.effect).await);
        }
    };
    let agent_id = started.agent_id();
    {
        let mut view = job.lock().await;
        view.harness_start_outcome = Some(Started);
        view.trace().admitted = Some(Instant::now());
        view.agent_id = Some(agent_id.to_owned());
    }
    if authority.is_some() || delegation.is_some() {
        let launch_id = job.lock().await.launch_id.clone();
        let (bound, delegated) = {
            let _membership = role_authority.membership.lock().await;
            let admission = started.require_admission().await;
            let bound = if let Some(chief) = authority {
                if admission.is_ok() { chief.bind(&launch_id, agent_id) }
                else { Err(crate::chief::Error::NotCurrent) }
            } else { Ok(()) };
            let delegated = if let Some(delegation) = &delegation {
                if let Err(error) = admission { Err(std::io::Error::other(error.message())) }
                else if !crate::docks::same_path(&started.cwd,&dock) {
                    Err(std::io::Error::other(format!("实际 cwd {} 与批准目录 {} 不同",started.cwd,dock)))
                } else { delegation.store.bind(&delegation.id, agent_id) }
            } else { Ok(None) };
            (bound, delegated)
        };
        if bound.is_err() || delegated.is_err() {
            let mut view = job.lock().await;
            if let Some(chief) = authority {
                if let Err(error) = chief.launch_failed(&launch_id,false) { eprintln!("chief binding failure persistence failed: {error:?}"); }
            }
            view.stage=Stage::Failed;
            view.input_outcome = Some(UnconfirmedInput::NotSubmitted);
            let failure = AgentBindingFailure { chief: bound, delegation: delegated.map(|_| ()) };
            view.failure = Some(Failure {
                stage: FailureStage::Submit,
                code: if delegation.is_some() { "delegation-binding-failed" } else { "chief-binding-failed" }.into(),
                message: format!("身份绑定失败：authority={:?}, delegation={:?}；harness 已启动，未提交初始输入，保留现场。",
                    failure.chief, failure.delegation),
            });
            return Err(AgentLaunchError::unclassified(Started, AgentLaunchDiagnostic::Binding(failure)));
        }
        if let Ok(Some(node)) = delegated {
            if let Err(error) = topology.upsert(node) {
                eprintln!("agent topology persistence failed: {error:?}");
            }
        }
    }
    if let Err(error) = started.ready().await {
        let reason = match error {
            HostError::Timeout(_) => "等待原生输入就绪超时。".to_owned(),
            _ => error.message(),
        };
        let message = format!("{reason}初始指示未提交，不会自动重发。请检查终端和 connect-argo 扩展。");
        started.warn_initial_input(&message).await;
        record_failure(job, authority, false, Started, UnconfirmedInput::NotSubmitted, Failure {
            stage: FailureStage::Start, code: error.code().into(), message,
        }).await;
        return Err(AgentLaunchError::unclassified(Started, AgentLaunchDiagnostic::Host(error)));
    }
    if let Some(chief) = authority {
        let _membership = chief.membership.lock().await;
        if chief.qualify(agent_id).is_err() {
            let error = HostError::AgentAdmission { code: "chief-not-current", message: "本次发起已失去当前 chief 角色；未提交初始输入。" };
            return Err(fail(job, FailureStage::Start, error, authority, Started).await);
        }
    }
    if !send_initial_message {
        job.lock().await.stage = Stage::Succeeded;
        return Ok(());
    }
    let composed;
    let text = if let Some(delegation) = &delegation {
        delegation.prompt.as_str()
    } else {
        let input = retro_input.as_deref().unwrap_or_else(|| started.initial_input());
        let message = if authority.is_some() {
            prompts.chief(&task.trigger.prompt, input, &file_inputs)
        } else {
            prompts.task(&task.trigger.prompt, input, &file_inputs)
        };
        composed = match message {
            Ok(text) => text,
            Err(error) => {
                let message = format!("{error:#} 初始指示未提交，不会自动重发。已保留会话，可在原生终端继续。");
                started.warn_initial_input(&message).await;
                let mut view = job.lock().await;
                if let Some(chief) = authority {
                    if let Err(error) = chief.launch_failed(&view.launch_id,false) { eprintln!("chief prompt failure persistence failed: {error:?}"); }
                }
                view.stage = Stage::Failed;
                view.input_outcome = Some(UnconfirmedInput::NotSubmitted);
                view.failure = Some(Failure {
                    stage: FailureStage::Submit,
                    code: "prompt-dictionary-invalid".into(),
                    message,
                });
                return Err(AgentLaunchError::unclassified(Started, AgentLaunchDiagnostic::Prompt(error)));
            }
        };
        &composed
    };
    use crate::sessions::input::Input;
    let message = match preset.trigger.native_skill.as_deref() {
        Some(name) => Input::Skill { name, args: started.skill_args(), instructions: text },
        None if text.is_empty() => {
            let mut view = job.lock().await;
            view.trace().input_required = Some(false);
            view.stage = Stage::Succeeded;
            return Ok(());
        }
        None => Input::Text(text),
    };
    {
        let mut view = job.lock().await;
        view.trace().input_required = Some(true);
        view.trace().submitting = Some(Instant::now());
        view.stage = Stage::Submitting;
    }
    use crate::sessions::input::{InputError, Receipt};
    let (code, outcome, message) = match started.submit_initial(message).await {
        Ok(Receipt::Submitted) => {
            let mut view = job.lock().await;
            view.input_submitted = true;
            view.stage = Stage::Succeeded;
            return Ok(());
        }
        Ok(Receipt::Rejected { reason }) => ("initial-input-rejected", UnconfirmedInput::Rejected,
            format!("初始指示被拒绝，未提交：{reason}。")),
        Err(InputError::Unavailable) => ("initial-input-unavailable", UnconfirmedInput::NotSubmitted,
            "本次接入不可投递，初始指示未提交。".to_owned()),
        Err(InputError::Rejected) => ("initial-input-invalid", UnconfirmedInput::NotSubmitted,
            "无法准备安全的输入请求，请检查内容大小。初始指示未提交。".to_owned()),
        Ok(Receipt::Unknown) | Err(InputError::Unknown) => ("initial-input-unknown", UnconfirmedInput::Unknown,
            "未收到明确回执，初始指示的投递结果未确认，可能已发送。".to_owned()),
    };
    let message = format!("harness 已就绪；{message}不会自动重发。已保留会话，可在原生终端继续。");
    started.warn_initial_input(&message).await;
    record_failure(job, authority, false, Started, outcome, Failure {
        stage: FailureStage::Submit, code: code.into(), message,
    }).await;
    Err(AgentLaunchError::unclassified(Started, AgentLaunchDiagnostic::Input { code }))
}

/// 记录失败：阶段固定为 `failed`，失败位置、类别与说明保留；已取得的标识不动。
async fn fail(
    job: &Mutex<AgentLaunch>, stage: FailureStage, error: HostError,
    chief: Option<&crate::chief::Authority>, effect: HarnessStartOutcome,
) -> AgentLaunchError {
    // Keep the existing chief ledger policy separate from the launch result.
    let definite = matches!(stage,FailureStage::Workspace)
        || (matches!(stage,FailureStage::Tab | FailureStage::Start)
            && matches!(error, HostError::CommandFailed { .. } | HostError::HarnessStartRejected { .. }
                | HostError::NotStarted(_)));
    record_failure(job, chief, definite, effect, UnconfirmedInput::NotSubmitted, Failure {
        stage,
        code: error.code().to_string(),
        message: stage_message(stage, &error, effect),
    }).await;
    match error {
        error @ HostError::HarnessStartRejected { .. } if effect == HarnessStartOutcome::NotStarted => {
            AgentLaunchError::HarnessStartRejected(error)
        }
        error => AgentLaunchError::unclassified(effect, AgentLaunchDiagnostic::Host(error)),
    }
}

async fn record_failure(
    job: &Mutex<AgentLaunch>, chief: Option<&crate::chief::Authority>, definite: bool,
    effect: HarnessStartOutcome, outcome: UnconfirmedInput, failure: Failure,
) {
    let mut view = job.lock().await;
    if let Some(chief) = chief {
        if let Err(error) = chief.launch_failed(&view.launch_id, definite) {
            eprintln!("chief failure persistence failed: {error:?}");
        }
    }
    if !view.stage.is_terminal() {
        view.stage = Stage::Failed;
        view.failure = Some(failure);
        view.harness_start_outcome = Some(effect);
        view.input_outcome = Some(outcome);
    }
}

/// 在 Herdr 的原始说明之外补上现场状态；不把未知的提交结果说成确定。
///
/// 同一阶段里，“明确被拒绝”和“超时/响应不可理解”是两种不同事实：前者可以说提交失败，
/// 后者只能说明结果未确认，不能把它表述成确定未发送。已经取得的对象标识不会被撤销。
fn stage_message(stage: FailureStage, error: &HostError, effect: HarnessStartOutcome) -> String {
    let base = error.message();
    let outcome_unknown = matches!(
        error,
        HostError::Timeout(_) | HostError::Unavailable(_) | HostError::UnexpectedResponse { .. }
    );
    match stage {
        FailureStage::Workspace => base,
        FailureStage::Tab if effect == HarnessStartOutcome::Started => {
            format!("{base} harness 已启动，但无法确认运行目标；未提交初始指示，不会自动重启。")
        }
        FailureStage::Tab if effect == HarnessStartOutcome::Unknown => {
            format!("{base} 无法确认 Tab 是否已经创建或 harness 是否已启动；不会自动重启。")
        }
        FailureStage::Tab if outcome_unknown => {
            format!("{base} 无法确认 Tab 是否已经创建；本次没有继续启动 harness。")
        }
        FailureStage::Tab => format!("{base} 新建 Tab 被拒绝；本次没有继续启动 harness。"),
        FailureStage::Start if matches!(error, HostError::Timeout(agent_host::launch::ADMISSION_WAIT)) => {
            format!("{base} Agent 接入超时，初始指示未提交。请先检查终端和 connect-argo 扩展，避免重复启动。")
        }
        FailureStage::Start => {
            let launch = match effect {
                HarnessStartOutcome::NotStarted => "harness 未启动",
                HarnessStartOutcome::Started => "harness 已启动",
                HarnessStartOutcome::Unknown => "无法确认 harness 是否已启动",
            };
            format!("{base} {launch}，没有提交初始指示。")
        }
        FailureStage::Submit => unreachable!("initial input is delivered by connect-argo"),
    }
}

/// 时间、进程与计数混合的短标识，避免同一进程内快速连续创建取到相同值。
fn next_token() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let counter = NEXT.fetch_add(1, Ordering::Relaxed);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos() as u64)
        .unwrap_or(0);
    now.rotate_left(17) ^ counter.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ u64::from(process::id())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_name_uses_the_last_nonempty_dock_id_segment() {
        for dock in ["alpha", "team/alpha//", r" team/work\alpha\/ "] {
            assert_eq!(render_agent_name("审查", dock, "a7f3c2", None), "[审查] alpha · a7f3c2");
        }
        assert_eq!(render_agent_name("审查", "///", "a7f3c2", None), "[审查] /// · a7f3c2");
    }

    #[test]
    fn quick_title_is_trimmed_single_line_literal_text() {
        let title = normalize_quick_title(Some("  登录 {agent.no}  ".into())).unwrap();
        assert_eq!(
            render_agent_name("审查", "team/项目", "00a1b2", title.as_deref()),
            "[审查] 项目 · 登录 {agent.no}"
        );
        assert_eq!(normalize_quick_title(Some(" \t ".into())).unwrap(), None);
        for invalid in ["a\rb", "a\nb", "a\u{2028}b", "a\u{2029}b"] {
            assert!(matches!(normalize_quick_title(Some(invalid.into())), Err(Error::Invalid("invalid-quick-title", _))));
        }
    }

    #[test]
    fn agent_no_is_six_lowercase_hex_characters() {
        let agent_no = new_agent_no();
        assert_eq!(agent_no.len(), AGENT_NO_LEN);
        assert!(is_valid_agent_no(&agent_no), "{agent_no}");
        for invalid in ["", "A7F3C2", "a7f3c", "a7f3c2x", "a7f3c\n"] {
            assert!(!is_valid_agent_no(invalid), "{invalid:?} 不应是合法短编号");
        }
    }
}
