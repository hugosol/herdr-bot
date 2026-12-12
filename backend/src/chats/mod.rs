//! 从 zone 创建一个 Chat：命名、单次输入合成、后端拥有的创建生命周期。
//!
//! 一次创建只属于它自己：显示名可以重复，对象身份来自 Herdr 返回的 Tab / Pane 标识，agent 的
//! 控制别名由后端单独生成，不拿可能重名、含中文或空格的 Tab 名当唯一身份。创建任务在后端运行，
//! 与提交它的 HTTP 请求连接解耦；请求断开只失去观察，不会取消已经接受的创建。
//!
//! 生命周期只有四个可见阶段：`starting`（查找 Workspace、新建 Tab、启动 agent）、`submitting`
//! （提交合成后的初始指示）、`succeeded`（就绪与提交都已确认）、`failed`。失败保留已经取得的
//! 对象标识，不删除、不重建、不重发；没有取得的标识不会被补造。

pub mod history;
pub(crate) mod messaging;
pub mod resume;
pub(crate) mod startup;

use crate::{AppState, tasks, herdr};
use crate::herdr::placement::WorkspaceTarget;

#[derive(Debug)]
pub(crate) enum Error {
    Invalid(&'static str, String), Conflict(&'static str, String), NotFound(&'static str, String), Internal(&'static str, String),
    Task(crate::tasks::TaskError, &'static str), Zone(crate::zones::ZoneError), Browse(crate::zones::browse::BrowseError), Chief(crate::chief::Error),
    ResumeFailure(serde_json::Value),
}
/// Chat 名称预览请求：指定已登记 zone、Task 和本次可选的 agent／Suite。
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ChatPreviewRequest {
    zone: String,
    task_id: String,
    #[serde(default, deserialize_with = "present_value")]
    agent: Option<tasks::Agent>,
    #[serde(default, deserialize_with = "nullable_override")]
    suite: Option<Option<String>>,
}

pub(crate) fn default_send_initial_message() -> bool { true }

/// 创建 Chat 的请求：沿用预览的名称和短编号；input 可为空。
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateChatRequest {
    #[serde(default = "default_send_initial_message")]
    send_initial_message: bool,
    zone: String,
    task_id: String,
    chat_no: String,
    #[serde(default)]
    workspace_target: WorkspaceTarget,
    #[serde(default, deserialize_with = "present_value")]
    input: Option<String>,
    retro: Option<history::RecordSelector>,
    /// Launch-only overrides; omitted fields retain the saved Task values.
    #[serde(default, deserialize_with = "present_value")]
    agent: Option<tasks::Agent>,
    #[serde(default, deserialize_with = "nullable_override")]
    suite: Option<Option<String>>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    thinking: Option<String>,
    #[serde(default, deserialize_with = "nullable_override")]
    skill: Option<Option<String>>,
    #[serde(default, deserialize_with = "present_value")]
    prompt: Option<String>,
    /// 仅用于本次创建的命名规则；省略时使用 Task 规则，不写回 Task。
    #[serde(default)]
    chat_name_rule: Option<String>,
    /// 预览时看到的名称；若有效规则渲染出的名称变化，明确拒绝而不是悄悄改名。
    #[serde(default)]
    expected_name: Option<String>,
}

// Omission inherits the Task; explicit null clears the optional selection.
fn nullable_override<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Option<String>>, D::Error> {
    Option::deserialize(deserializer).map(Some)
}

fn present_value<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(deserializer: D) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

fn apply_environment_overrides(task: &mut Task, agent: Option<tasks::Agent>, suite: Option<Option<String>>) {
    if let Some(agent) = agent { task.agent = agent; }
    if let Some(suite) = suite { task.env.suite = suite; }
}

/// Chat 名称预览的成功响应：本次创建使用的名称和短编号。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ChatPreviewResponse {
    chat_no: String,
    name: String,
    zone: String,
    zone_name: String,
    task_id: String,
    task_name: String,
    chat_name_rule: String,
    agent: &'static str,
}

pub(crate) async fn preview_chat(state: &AppState, input: ChatPreviewRequest) -> Result<ChatPreviewResponse, Error> {
    let zone = chat_zone(state, &input.zone).await?;
    let mut task = state.tasks.get(&input.task_id).await.map_err(|error| Error::Task(error, ""))?;
    apply_environment_overrides(&mut task, input.agent, input.suite);
    if let Err(error) = state.tasks.validate_suite(&task) {
        return Err(Error::Task(error, ""));
    }
    let chat_no = new_chat_no();
    let name = render_chat_name(&task.chat_name, &zone, &task, &chat_no);
    let agent = task.agent.label();
    Ok(ChatPreviewResponse {
            chat_no,
            name,
            zone_name: std::path::Path::new(&zone)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            zone,
            task_id: task.id,
            task_name: task.name,
            chat_name_rule: task.chat_name,
            agent,
    })
}

pub use crate::herdr::AgentLaunchEffect as ChatLaunchEffect;

/// Only a classified refusal is eligible for fallback. Even a known effect of
/// `NotStarted` is insufficient when the underlying error is unclassified.
#[derive(Debug)]
pub enum ChatLaunchError {
    AgentStartRejected(HerdrError),
    Unclassified { effect: ChatLaunchEffect, diagnostic: ChatLaunchDiagnostic },
}

/// The verified subset of launch errors that is safe to match in configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChatLaunchFallback {
    AgentStartRejected,
    ChiefAlreadyExists,
}

impl ChatLaunchFallback {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        [Self::AgentStartRejected, Self::ChiefAlreadyExists].into_iter().find(|candidate| candidate.name() == name)
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::AgentStartRejected => "AgentStartRejected",
            Self::ChiefAlreadyExists => "ChiefAlreadyExists",
        }
    }
}

impl ChatLaunchError {
    pub(crate) fn fallback_candidate(&self) -> Option<ChatLaunchFallback> {
        match self {
            Self::AgentStartRejected(_) => Some(ChatLaunchFallback::AgentStartRejected),
            Self::Unclassified { .. } => None,
        }
    }

    pub fn effect(&self) -> ChatLaunchEffect {
        match self {
            Self::AgentStartRejected(_) => ChatLaunchEffect::NotStarted,
            Self::Unclassified { effect, .. } => *effect,
        }
    }

    /// Stable attribution for Trigger logs. Raw host replies can contain credentials.
    pub(crate) fn diagnostic_code(&self) -> &'static str {
        match self {
            Self::AgentStartRejected(error) => error.code(),
            Self::Unclassified { diagnostic, .. } => match diagnostic {
                ChatLaunchDiagnostic::Host(error) => error.code(),
                ChatLaunchDiagnostic::Preparation(_) => "chat-preparation-rejected",
                ChatLaunchDiagnostic::Placement { code, .. } => code,
                ChatLaunchDiagnostic::Binding(_) => "chat-binding-failed",
                ChatLaunchDiagnostic::Prompt(_) => "prompt-dictionary-invalid",
                ChatLaunchDiagnostic::RetryCancelled { .. } => "initial-input-retry-cancelled",
                ChatLaunchDiagnostic::Completion(_) => "chat-launch-completion-unknown",
            },
        }
    }

    fn unclassified(effect: ChatLaunchEffect, diagnostic: ChatLaunchDiagnostic) -> Self {
        Self::Unclassified { effect, diagnostic }
    }
}

#[derive(Debug)]
pub enum ChatLaunchDiagnostic {
    Preparation(ChatPreparationError),
    Host(HerdrError),
    Placement { code: &'static str, message: String },
    Binding(ChatBindingFailure),
    Prompt(anyhow::Error),
    RetryCancelled { blocked: HerdrError, reason: HerdrError },
    Completion(tokio::task::JoinError),
}

#[derive(Debug)]
pub struct ChatBindingFailure {
    chief: Result<(), crate::chief::Error>,
    delegation: Result<(), std::io::Error>,
}

/// Rejected before any host launch. The HTTP adapter retains the original error.
#[derive(Debug)]
pub struct ChatPreparationError(pub(crate) Error);

impl From<Error> for ChatPreparationError {
    fn from(error: Error) -> Self { Self(error) }
}

impl From<ChatPreparationError> for ChatLaunchError {
    fn from(error: ChatPreparationError) -> Self {
        Self::unclassified(ChatLaunchEffect::NotStarted, ChatLaunchDiagnostic::Preparation(error))
    }
}

/// An accepted launch continues even if the caller drops this receipt.
#[derive(Debug)]
pub struct AcceptedChatCreation {
    pub view: ChatCreationView,
    completion: tokio::task::JoinHandle<Result<(), ChatLaunchError>>,
}

impl AcceptedChatCreation {
    /// Wait for this same launch, including existing initial-input retries.
    pub async fn finish(self) -> Result<(), ChatLaunchError> {
        self.completion.await.map_err(|error| ChatLaunchError::unclassified(
            ChatLaunchEffect::Unknown, ChatLaunchDiagnostic::Completion(error),
        ))?
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ChatLaunchSnapshot {
    #[serde(default = "default_send_initial_message")]
    pub(crate) send_initial_message: bool,
    agent: tasks::Agent,
    #[serde(deserialize_with = "Option::<String>::deserialize")]
    suite: Option<String>,
    model: String,
    thinking: String,
    #[serde(deserialize_with = "Option::<String>::deserialize")]
    skill: Option<String>,
    prompt: String,
    chat_name_rule: String,
    workspace_target: WorkspaceTarget,
}

pub async fn create_chat(state: AppState, input: CreateChatRequest) -> Result<AcceptedChatCreation, ChatPreparationError> {
    let prepared = prepare_creation(&state, input, CreationSource::Manual).await?;
    accept_creation(state, prepared).await
}

pub(crate) struct BotChat {
    pub(crate) task: Task,
    pub(crate) zone: String,
    pub(crate) input: String,
    pub(crate) files: Vec<crate::scheduler::maps::ResolvedFile>,
}

impl BotChat {
    async fn prepare(self, state: &AppState, snapshot: Option<&ChatLaunchSnapshot>, chat_no: String) -> Result<PreparedCreation, ChatPreparationError> {
        let input = CreateChatRequest {
            send_initial_message: snapshot.is_none_or(|selection| selection.send_initial_message),
            zone: self.zone, task_id: String::new(), chat_no,
            workspace_target: snapshot.map_or(WorkspaceTarget::default(), |selection| selection.workspace_target),
            input: Some(self.input), retro: None, expected_name: None,
            agent: snapshot.map(|selection| selection.agent),
            suite: snapshot.map(|selection| selection.suite.clone()),
            model: snapshot.map(|selection| selection.model.clone()),
            thinking: snapshot.map(|selection| selection.thinking.clone()),
            skill: snapshot.map(|selection| selection.skill.clone()),
            prompt: snapshot.map(|selection| selection.prompt.clone()),
            chat_name_rule: snapshot.map(|selection| selection.chat_name_rule.clone()),
        };
        prepare_creation(state, input, CreationSource::Bot { task: self.task, files: self.files }).await
    }

    pub(crate) async fn validate(self, state: &AppState, snapshot: Option<&ChatLaunchSnapshot>) -> Result<(), ChatPreparationError> {
        let prepared = self.prepare(state, snapshot, "000000".into()).await?;
        state.tasks.validate_environment(&prepared.task).map_err(task_preparation_error)?;
        Ok(())
    }

    pub(crate) async fn launch(self, state: AppState, snapshot: Option<&ChatLaunchSnapshot>) -> Result<AcceptedChatCreation, ChatPreparationError> {
        let prepared = self.prepare(&state, snapshot, new_chat_no()).await?;
        accept_creation(state, prepared).await
    }
}

enum CreationSource {
    Manual,
    Bot { task: Task, files: Vec<crate::scheduler::maps::ResolvedFile> },
}

struct PreparedCreation {
    zone: String,
    workspace_name: String,
    task: Task,
    name: String,
    preset: tasks::catalog::ResolvedPreset,
    selection: CreationSelection,
}

fn task_preparation_error(error: tasks::TaskError) -> Error {
    Error::Task(error, " 未创建 Herdr Tab、未启动 agent、未提交输入。")
}

async fn prepare_creation(
    state: &AppState,
    input: CreateChatRequest,
    source: CreationSource,
) -> Result<PreparedCreation, ChatPreparationError> {
    if !is_valid_chat_no(&input.chat_no) {
        return Err(Error::Invalid(
            "chat-no-invalid",
            "Chat 名称预览的短编号 chatNo 必须是 6 个小写十六进制字符。".to_string(),
        ).into());
    }
    let zone = chat_zone(state, &input.zone).await?;
    let (mut task, file_inputs) = match source {
        CreationSource::Manual => (state.tasks.get(&input.task_id).await.map_err(task_preparation_error)?, Vec::new()),
        CreationSource::Bot { task, files } => (task, files),
    };
    if task.task_type != tasks::TaskType::Normal {
        return Err(Error::Invalid(
            "task-role-retired",
            "pi/omp 的 chief 与 manager 发起入口已退役；请在 orchestrate 发起 chief，或通过 Map 发起 manager。".to_string(),
        ).into());
    }
    task.agent.require_herdr().map_err(task_preparation_error)?;
    if let Some(agent) = input.agent { agent.require_herdr().map_err(task_preparation_error)?; }
    let workspace_name = match input.workspace_target.name(&zone, state.herdr.workspace_name()) {
        Some(name) => name,
        None => return Err(Error::Invalid(
            "workspace-name-unavailable",
            "该 zone 无可用目录名，请选择默认 Workspace。未创建 Herdr Tab、未启动 agent、未提交输入。".to_string(),
        ).into()),
    };
    apply_environment_overrides(&mut task, input.agent, input.suite);
    if let Some(model) = input.model { task.trigger.model = model; }
    if let Some(thinking) = input.thinking { task.trigger.thinking = thinking; }
    if let Some(skill) = input.skill { task.trigger.skill = skill; }
    if let Some(prompt) = input.prompt { task.trigger.prompt = prompt; }
    if let Some(rule) = input.chat_name_rule { task.chat_name = rule; }
    let rule = &task.chat_name;
    if rule.trim().is_empty() {
        return Err(Error::Invalid(
            "chat-name-rule-required",
            "本次 chat-name 命名规则不能为空。未创建 Herdr Tab、未启动 agent、未提交输入。"
                .to_string(),
        ).into());
    }
    if rule.contains(|c| c == '\n' || c == '\r') {
        return Err(Error::Invalid(
            "chat-name-rule-not-single-line",
            "本次 chat-name 必须是单行规则，不能包含换行。未创建 Herdr Tab、未启动 agent、未提交输入。".to_string(),
        ).into());
    }
    let name = render_chat_name(rule, &zone, &task, &input.chat_no);
    if name.trim().is_empty() {
        return Err(Error::Invalid(
            "chat-name-required",
            "命名规则生成的 Chat 名称不能为空。未创建 Herdr Tab、未启动 agent、未提交输入。"
                .to_string(),
        ).into());
    }
    if let Some(expected) = input.expected_name {
        if expected != name {
            return Err(Error::Conflict(
                "name-preview-stale",
                "Task在预览之后发生了变化，本次名称已不同；请重新预览后再创建。".to_string(),
            ).into());
        }
    }

    let mut preset = state.tasks.catalog().and_then(|catalog| catalog.resolve(&task, input.send_initial_message)).map_err(task_preparation_error)?;
    crate::herdr::native_status::select_host(&state.herdr, &mut preset.env);
    if let Err(message) = preset.env.check_entrypoints() {
        return Err(Error::Internal(
            "extension-entrypoint-invalid",
            format!("{message} 未创建 Herdr Tab、未启动 agent、未提交输入。"),
        ).into());
    }
    let retro_input = match &input.retro {
        Some(selector) => resume::retro_input(state, selector, input.send_initial_message.then_some(input.input.as_deref().unwrap_or_default())).await?,
        None if task.id == "task-retro" => return Err(Error::Invalid("retro-record-required", "请选择一个明确的历史原生会话记录。".into()).into()),
        None => None,
    };
    let selection = CreationSelection {
        zone_id: input.zone.trim().to_owned(),
        workspace_target: Some(input.workspace_target),
        send_initial_message: input.send_initial_message,
        input: input.input.filter(|_| input.send_initial_message),
        file_inputs,
        retro_input,
        retro: input.retro,
    };
    Ok(PreparedCreation { zone, workspace_name, task, name, preset, selection })
}

async fn accept_creation(state: AppState, prepared: PreparedCreation) -> Result<AcceptedChatCreation, ChatPreparationError> {
    let PreparedCreation { zone, workspace_name, task, name, mut preset, selection } = prepared;
    preset.env.suite_args = state.tasks.prepare_environment(&task).map_err(task_preparation_error)?;
    let creation_id = new_creation_id();
    let chief = (task.task_type == tasks::TaskType::Chief).then(|| Arc::clone(&state.chief));
    if let Some(chief) = &chief {
        chief.reserve_creation(&creation_id).map_err(Error::Chief)?;
    }
    let view = ChatCreationView::starting(creation_id, name, zone.clone(), task.id.clone());
    let job = state.chat_creations.insert(view.clone()).await;
    let herdr = Arc::clone(&state.herdr);
    let prompts = state.prompts.clone();
    let completion = tokio::spawn(async move {
        let scenario = match &chief {
            Some(_) => herdr::placement::Scenario::Chief { cwd: &zone, workspace_name: &workspace_name },
            None => herdr::placement::Scenario::Chat { cwd: &zone, workspace_name: &workspace_name },
        };
        run_creation(
            herdr,
            Arc::clone(&state.launches),
            prompts,
            Arc::clone(&job),
            task,
            preset,
            scenario,
            selection,
            &state.chief,
            Arc::clone(&state.topology),
            None,
        )
        .await
    });
    Ok(AcceptedChatCreation { view, completion })
}

pub(crate) async fn chat_zone(state: &AppState, requested: &str) -> Result<String, Error> {
    let trimmed = requested.trim();
    if trimmed.is_empty() {
        return Err(Error::Invalid(
            "zone-required",
            "请选择已登记的 zone。".to_string(),
        ));
    }
    let path = state.zones.resolve(trimmed).await.map_err(Error::Zone)?;
    crate::zones::browse::checked_root(&path).map_err(Error::Browse)?;
    Ok(path)
}



use std::collections::HashMap;
use std::path::Path;
use std::process;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::herdr::{HerdrClient, HerdrError, placement};
use crate::tasks::Task;

/// Chat 显示名短编号的长度（小写十六进制字符数）。
pub const CHAT_NO_LEN: usize = 6;

/// 一次创建在页面上可见的阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    /// 正在查找容器并启动目标。
    Starting,
    /// 已获得目标位置，等待本次会话完成输入初始化。
    Initializing,
    /// 目标 agent 已就绪，正在提交初始指示。
    Submitting,
    /// 宿主确认未写入，正在等待唯一一次重试。
    Retrying,
    /// 就绪与提交都已确认。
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
    Unknown,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
enum WorkspaceKind {
    Space,
    Workspace,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct WorkspacePlacement {
    id: String,
    label: String,
    kind: WorkspaceKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    degradation: Option<WorkspaceDegradation>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct WorkspaceDegradation {
    reason: String,
    strategy: String,
}

/// 公开的创建状态；也是创建被接受时的回执与页面轮询读取的同一形状。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatCreationView {
    /// 本次创建的生命周期标识（不是 Herdr Tab ID）。
    pub id: String,
    /// 启动后登记的持久 Chat 标识，与显示名短编号无关。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<String>,
    /// 按本次有效命名规则（创建覆盖或 Task 默认）生成并实际用作 Tab 显示名的名称。
    pub name: String,
    /// 发起创建的已登记 zone 目录。
    pub zone: String,
    /// 创建被接受时使用的 Task 标识。
    pub task_id: String,
    pub stage: Stage,
    /// 成功查找后选定的 Herdr 容器，不代表已经创建 Tab。
    #[serde(skip_serializing_if = "Option::is_none")]
    workspace: Option<WorkspacePlacement>,
    /// 已取得的 Herdr Tab 标识；未取得时不出现。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab_id: Option<String>,
    /// 已取得的 Herdr Pane 标识；未取得时不出现。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pane_id: Option<String>,
    /// 后端生成的 agent 控制别名；未开始启动时不出现。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_name: Option<String>,
    /// The host's startup evidence, independent of terminal placement and Chat admission.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_start_outcome: Option<ChatLaunchEffect>,
    /// 只有初始指示提交被确认后才为 true；失败时不把未知说成已提交。
    pub input_submitted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_outcome: Option<UnconfirmedInput>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_reason: Option<String>,
    /// 失败阶段与说明；成功时不出现。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
}

impl ChatCreationView {
    pub fn starting(id: String, name: String, zone: String, task_id: String) -> Self {
        Self {
            id,
            chat_id: None,
            name,
            zone,
            task_id,
            stage: Stage::Starting,
            workspace: None,
            tab_id: None,
            pane_id: None,
            agent_name: None,
            agent_start_outcome: None,
            input_submitted: false,
            input_outcome: None,
            retry_reason: None,
            failure: None,
        }
    }
}

/// 进程内的创建生命周期表：按创建标识读取当前状态。
///
/// 这里不是 Chat 列表，也不提供历史或恢复；它只让提交创建的页面在请求结束后观察同一次创建。
/// 每条创建各自独立，不共享全局创建资格。
pub struct ChatCreations {
    jobs: Mutex<HashMap<String, Arc<Mutex<ChatCreationView>>>>,
}

impl ChatCreations {
    pub fn new() -> Self {
        Self {
            jobs: Mutex::new(HashMap::new()),
        }
    }

    /// 登记一次已接受的创建并返回它的状态句柄。
    pub async fn insert(&self, view: ChatCreationView) -> Arc<Mutex<ChatCreationView>> {
        let handle = Arc::new(Mutex::new(view.clone()));
        self.jobs
            .lock()
            .await
            .insert(view.id.clone(), handle.clone());
        handle
    }

    /// 读取一次创建当前的状态；未知标识是 `None`，不会被解释成成功或失败。
    pub async fn get(&self, id: &str) -> Option<ChatCreationView> {
        let handle = self.jobs.lock().await.get(id).cloned()?;
        let view = handle.lock().await.clone();
        Some(view)
    }
}

impl Default for ChatCreations {
    fn default() -> Self {
        Self::new()
    }
}

/// 生成 `{chat.no}` 使用的短编号，不是持久 Chat 标识或 Herdr Tab ID。
pub fn new_chat_no() -> String {
    format!("{:06x}", next_token() & 0xff_ffff)
}

/// 生成一次创建的生命周期标识。
pub fn new_creation_id() -> String {
    format!("bc-{:012x}", next_token() & 0xffff_ffff_ffff)
}

/// 生成 agent 控制别名：满足 Herdr 的 `[a-z][a-z0-9_-]{0,31}`，且不依赖显示名。
pub fn new_agent_name() -> String {
    format!("chat-{:012x}", next_token() & 0xffff_ffff_ffff)
}

/// 校验名称预览和创建共用的短编号格式。
pub fn is_valid_chat_no(value: &str) -> bool {
    value.len() == CHAT_NO_LEN
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// 按 Task 的命名规则渲染展示名。
///
/// 只替换四个已知占位符，其余保留原样。`{chat.no}` 是本次的显示名短编号，
/// `{zone.name}` 是 zone 目录的末级名称。
pub fn render_chat_name(rule: &str, zone: &str, task: &Task, chat_no: &str) -> String {
    let zone_name = Path::new(zone)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    // 只扫描规则本身一次；替换值中的占位符按字面保留，与页面本地预览一致。
    let mut rendered = String::with_capacity(rule.len());
    let mut remaining = rule;
    while let Some(start) = remaining.find('{') {
        rendered.push_str(&remaining[..start]);
        remaining = &remaining[start..];
        let replacement = [
            ("{zone.name}", zone_name.as_str()),
            ("{task.name}", task.name.as_str()),
            ("{agent}", task.agent.label()),
            ("{chat.no}", chat_no),
        ]
        .into_iter()
        .find(|(placeholder, _)| remaining.starts_with(*placeholder));
        if let Some((placeholder, value)) = replacement {
            rendered.push_str(value);
            remaining = &remaining[placeholder.len()..];
        } else {
            rendered.push('{');
            remaining = &remaining[1..];
        }
    }
    rendered.push_str(remaining);
    rendered
}

/// 目标 agent 的原生启动参数：只有显式配置时才传 `--model` / `--thinking`。
///
/// 模型使用本次元数据快照中的完整 provider / model 映射；默认值不传覆盖。
/// 原生会话位置与自动续接均由 agent 的有效配置决定，不覆盖目录或强制新建。
/// 两种 Agent 均关闭扩展自动发现，只显式加载本次快照的固定与 Task 所选入口。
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
            crate::zones::same_path(&pair[1], &entry) || extension.is_connect_bot() && canonical
                .get_or_insert_with(|| extension.entrypoint.canonicalize().ok()).as_ref()
                .is_some_and(|path| Path::new(&pair[1]).canonicalize().is_ok_and(|candidate| &candidate == path))
        )) { continue; }
        args.push("--extension".to_string());
        args.push(entry.into_owned());
    }
    args
}

pub(crate) struct CreationSelection {
    pub(crate) send_initial_message: bool,
    pub(crate) zone_id: String,
    pub(crate) workspace_target: Option<WorkspaceTarget>,
    pub(crate) input: Option<String>,
    pub(crate) file_inputs: Vec<crate::scheduler::maps::ResolvedFile>,
    pub(crate) retro_input: Option<String>,
    pub(crate) retro: Option<history::RecordSelector>,
}

/// 执行一次已接受的创建；调用方已经固定了 Task 与 zone 的当时取值。
///
/// 两种宿主都要求本次目标与原生会话的 ready 上报；仅宿主的启动回执不能授权输入。
/// 提交初始输入前也必须确认 connect-bot 已接入；不等待模型轮次或 Skill 执行。
pub(crate) async fn run_creation(
    herdr: Arc<HerdrClient>,
    launches: Arc<herdr::launch::Launches>,
    prompts: crate::prompts::PromptDictionary,
    job: Arc<Mutex<ChatCreationView>>,
    task: Task,
    preset: crate::tasks::catalog::ResolvedPreset,
    scenario: placement::Scenario<'_>,
    selection: CreationSelection,
    role_authority: &crate::chief::Authority,
    topology: Arc<crate::chief_topology::Topology>,
    delegation: Option<crate::chief_delegation::Launch>,
) -> Result<(), ChatLaunchError> {
    use ChatLaunchEffect::{NotStarted, Started};

    let authority = (task.task_type == tasks::TaskType::Chief).then_some(role_authority);
    let mapping = match scenario.directory(&herdr).await {
        Ok(mapping) => mapping,
        Err(error) => return Err(fail(&job, FailureStage::Workspace, error, authority, NotStarted).await),
    };
    let placement::WorkspaceMapping { workspace, degradation } = match mapping.workspace(&herdr).await {
        Ok(mapping) => mapping,
        Err(placement::PlacementError::Herdr(error)) => {
            return Err(fail(&job, FailureStage::Workspace, error, authority, NotStarted).await);
        }
    };


    let zone = mapping.directory.as_deref().expect("Chat launch always specifies an execution directory");
    let name = {
        let mut view = job.lock().await;
        view.workspace = Some(WorkspacePlacement {
            id: workspace.id.clone(),
            label: workspace.label.clone(),
            kind: if herdr.is_app() { WorkspaceKind::Space } else { WorkspaceKind::Workspace },
            degradation: degradation.map(|item| WorkspaceDegradation {
                reason: item.reason,
                strategy: item.strategy,
            }),
        });
        view.name.clone()
    };
    use startup::{Destination, LaunchSelection, Progress, StartError, TaskStartFailure};
    let kind = task.agent.label();
    let progress = |event: Progress<'_>| {
        let (tab, start_outcome) = match event {
            Progress::Tab(target) => (Some((target.location.tab_id.clone(), target.location.pane_id.clone(), target.agent_name().map(str::to_owned))), None),
            Progress::Started(effect) => (None, Some(effect)),
        };
        let job = job.as_ref();
        async move {
            let mut view = job.lock().await;
            if let Some((tab_id, pane_id, alias)) = tab {
                view.tab_id = Some(tab_id);
                view.pane_id = Some(pane_id);
                view.agent_name = alias;
            } else {
                view.agent_start_outcome = start_outcome;
                view.stage = Stage::Initializing;
            }
        }
    };
    let CreationSelection { zone_id, workspace_target, send_initial_message, input, file_inputs, retro_input, retro } = selection;
    let launch_selection = LaunchSelection {
        role: if authority.is_some() { herdr::launch::LaunchRole::Chief }
            else if delegation.is_some() { herdr::launch::LaunchRole::Business }
            else { herdr::launch::LaunchRole::Standalone },
        zone_id: Some(&zone_id), workspace_name: workspace.label, workspace_target,
        chat_name_rule: Some(&task.chat_name), send_initial_message, input, retro,
        origin: Some(match &delegation {
            Some(launch) => history::LaunchOrigin::Delegation { id: launch.id.clone() },
            None => history::LaunchOrigin::Task,
        }),
    };
    let started = match startup::start_task(&herdr, &launches,
        Destination { workspace: &workspace.id, cwd: Some(zone), title: &name, kind }, &preset, &task, launch_selection, progress).await
    {
        Ok(started) => started,
        Err(error) => {
            if let Some((chat_id, _)) = error.admitted { job.lock().await.chat_id = Some(chat_id); }
            let (stage, diagnostic) = match error.kind {
                TaskStartFailure::Start(StartError::Tab(error)) => (FailureStage::Tab, error),
                TaskStartFailure::Start(StartError::Agent { error, .. }) | TaskStartFailure::Admission(error) => (FailureStage::Start, error),
            };
            return Err(fail(&job, stage, diagnostic, authority, error.effect).await);
        }
    };
    let identity = &started.identity;
    let chat_id = started.chat_id();
    {
        let mut view = job.lock().await;
        view.agent_start_outcome = Some(Started);
        view.chat_id = Some(chat_id.to_owned());
    }
    if authority.is_some() || delegation.is_some() {
        let creation_id = job.lock().await.id.clone();
        let (bound, delegated) = {
            let _membership = role_authority.membership.lock().await;
            let admission = started.require_admission().await;
            let bound = if let Some(chief) = authority {
                if admission.is_ok() { chief.bind(&creation_id, chat_id) }
                else { Err(crate::chief::Error::NotCurrent) }
            } else { Ok(()) };
            let delegated = if let Some(delegation) = &delegation {
                if let Err(error) = admission { Err(std::io::Error::other(error.message())) }
                else if !crate::zones::same_path(&identity.cwd,&zone) {
                    Err(std::io::Error::other(format!("实际 cwd {} 与批准目录 {} 不同",identity.cwd,zone)))
                } else { delegation.store.bind(&delegation.id, chat_id) }
            } else { Ok(None) };
            (bound, delegated)
        };
        if bound.is_err() || delegated.is_err() {
            let mut view = job.lock().await;
            if let Some(chief) = authority {
                if let Err(error) = chief.creation_failed(&creation_id,false) { eprintln!("chief binding failure persistence failed: {error:?}"); }
            }
            view.stage=Stage::Failed;
            view.input_outcome = Some(UnconfirmedInput::NotSubmitted);
            let failure = ChatBindingFailure { chief: bound, delegation: delegated.map(|_| ()) };
            view.failure = Some(Failure {
                stage: FailureStage::Submit,
                code: if delegation.is_some() { "delegation-binding-failed" } else { "chief-binding-failed" }.into(),
                message: format!("身份绑定失败：authority={:?}, delegation={:?}；agent 已启动，未提交初始输入，保留现场。",
                    failure.chief, failure.delegation),
            });
            return Err(ChatLaunchError::unclassified(Started, ChatLaunchDiagnostic::Binding(failure)));
        }
        if let Ok(Some(node)) = delegated {
            if let Err(error) = topology.upsert(node) {
                eprintln!("chat topology persistence failed: {error:?}");
            }
        }
    }
    if let Err(error) = started.ready().await {
        return Err(fail(&job, FailureStage::Start, error, authority, Started).await);
    }
    if let Some(chief) = authority {
        let _membership = chief.membership.lock().await;
        if chief.qualify(chat_id).is_err() {
            let error = HerdrError::ChatAdmission { code: "chief-not-current", message: "本次发起已失去当前 chief 角色；未提交初始输入。" };
            return Err(fail(&job, FailureStage::Start, error, authority, Started).await);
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
        let skill = preset.trigger.native_skill.as_deref();
        let input = retro_input.as_deref().unwrap_or_else(|| started.initial_input());
        let message = if authority.is_some() {
            prompts.chief(&task.trigger.prompt, skill, input, &file_inputs)
        } else {
            prompts.task(&task.trigger.prompt, skill, input, &file_inputs)
        };
        composed = match message {
            Ok(text) => text,
            Err(error) => {
                let mut view = job.lock().await;
                if let Some(chief) = authority {
                    if let Err(error) = chief.creation_failed(&view.id,false) { eprintln!("chief prompt failure persistence failed: {error:?}"); }
                }
                view.stage = Stage::Failed;
                view.input_outcome = Some(UnconfirmedInput::NotSubmitted);
                view.failure = Some(Failure {
                    stage: FailureStage::Submit,
                    code: "prompt-dictionary-invalid".into(),
                    message: format!("{error:#} 未提交初始指示；已创建的 Tab、Pane 与 agent 保留。"),
                });
                return Err(ChatLaunchError::unclassified(Started, ChatLaunchDiagnostic::Prompt(error)));
            }
        };
        &composed
    };
    // An empty trigger starts an interactive Chat without inventing a user
    // turn. Herdr rejects empty prompts; readiness already confirms startup.
    if !text.is_empty() {
        job.lock().await.stage = Stage::Submitting;
        use herdr::launch::{InitialInputError, InitialInputProgress};
        let progress = |event: InitialInputProgress<'_>| {
            let retry_reason = match event {
                InitialInputProgress::WaitingToRetry(error) => Some(error.message()),
                InitialInputProgress::RetrySubmitting => None,
            };
            let job = job.as_ref();
            async move {
                let mut view = job.lock().await;
                view.stage = if retry_reason.is_some() { Stage::Retrying } else { Stage::Submitting };
                view.input_outcome = retry_reason.as_ref().map(|_| UnconfirmedInput::NotSubmitted);
                view.retry_reason = retry_reason;
            }
        };
        match started.submit_retrying(text, progress).await {
            Ok(()) => {}
            Err(InitialInputError::BeforeSend(error)) => {
                return Err(fail(&job, FailureStage::Start, error, authority, Started).await);
            }
            Err(InitialInputError::Send(error)) => {
                return Err(fail(&job, FailureStage::Submit, error, authority, Started).await);
            }
            Err(InitialInputError::RetryCancelled { blocked, reason }) => {
                record_failure(&job, authority, false, Started, UnconfirmedInput::NotSubmitted, Failure {
                    stage: FailureStage::Submit,
                    code: "initial-input-retry-cancelled".into(),
                    message: format!("{} 初始指示未提交；原启动目标不再有效或无法确认，已取消重试。{}", blocked.message(), reason.message()),
                }).await;
                return Err(ChatLaunchError::unclassified(Started, ChatLaunchDiagnostic::RetryCancelled { blocked, reason }));
            }
        }
    }

    let mut view = job.lock().await;
    view.input_submitted = !text.is_empty();
    view.stage = Stage::Succeeded;
    Ok(())
}

/// 记录失败：阶段固定为 `failed`，失败位置、类别与说明保留；已取得的标识不动。
async fn fail(
    job: &Mutex<ChatCreationView>, stage: FailureStage, error: HerdrError,
    chief: Option<&crate::chief::Authority>, effect: ChatLaunchEffect,
) -> ChatLaunchError {
    // Keep the existing chief ledger policy separate from the launch result.
    let definite = matches!(stage,FailureStage::Workspace)
        || (matches!(stage,FailureStage::Tab | FailureStage::Start)
            && matches!(error, HerdrError::CommandFailed { .. } | HerdrError::AgentStartRejected { .. }
                | HerdrError::AgentStartedNotReady { .. } | HerdrError::NotStarted(_)));
    let outcome = match (stage, &error) {
        (FailureStage::Submit, HerdrError::InputBlocked { .. } | HerdrError::NotStarted(_)) => UnconfirmedInput::NotSubmitted,
        (FailureStage::Submit, _) => UnconfirmedInput::Unknown,
        _ => UnconfirmedInput::NotSubmitted,
    };
    record_failure(job, chief, definite, effect, outcome, Failure {
        stage,
        code: error.code().to_string(),
        message: stage_message(stage, &error, outcome, effect),
    }).await;
    match error {
        error @ HerdrError::AgentStartRejected { .. } if effect == ChatLaunchEffect::NotStarted => {
            ChatLaunchError::AgentStartRejected(error)
        }
        error => ChatLaunchError::unclassified(effect, ChatLaunchDiagnostic::Host(error)),
    }
}

async fn record_failure(
    job: &Mutex<ChatCreationView>, chief: Option<&crate::chief::Authority>, definite: bool,
    effect: ChatLaunchEffect, outcome: UnconfirmedInput, failure: Failure,
) {
    let mut view = job.lock().await;
    if let Some(chief) = chief {
        if let Err(error) = chief.creation_failed(&view.id, definite) {
            eprintln!("chief failure persistence failed: {error:?}");
        }
    }
    if !view.stage.is_terminal() {
        view.stage = Stage::Failed;
        view.failure = Some(failure);
        view.agent_start_outcome = Some(effect);
        view.input_outcome = Some(outcome);
        view.retry_reason = None;
    }
}

/// 在 Herdr 的原始说明之外补上现场状态；不把未知的提交结果说成确定。
///
/// 同一阶段里，“明确被拒绝”和“超时/响应不可理解”是两种不同事实：前者可以说提交失败，
/// 后者只能说明结果未确认，不能把它表述成确定未发送。已经取得的对象标识不会被撤销。
fn stage_message(stage: FailureStage, error: &HerdrError, input: UnconfirmedInput, effect: ChatLaunchEffect) -> String {
    let base = error.message();
    let outcome_unknown = matches!(
        error,
        HerdrError::Timeout(_) | HerdrError::Unavailable(_) | HerdrError::UnexpectedResponse { .. }
    );
    match stage {
        FailureStage::Workspace => format!("{base} 本次没有新建 Tab，也没有启动 agent。"),
        FailureStage::Tab if outcome_unknown => {
            format!("{base} 无法确认 Tab 是否已经创建；本次没有继续启动 agent。")
        }
        FailureStage::Tab => format!("{base} 新建 Tab 被拒绝；本次没有继续启动 agent。"),
        FailureStage::Start => {
            let launch = match effect {
                ChatLaunchEffect::NotStarted => "agent 未启动",
                ChatLaunchEffect::Started => "agent 已启动",
                ChatLaunchEffect::Unknown => "无法确认 agent 是否已启动",
            };
            format!("{base} Tab 与 Pane 已保留；{launch}，没有提交初始指示。")
        }
        FailureStage::Submit if matches!(input, UnconfirmedInput::Unknown) => format!(
            "{base} agent 已就绪；初始指示的投递结果未确认，不能据此断定未发送。Tab、Pane 与 agent 已保留。"
        ),
        FailureStage::Submit => {
            format!("{base} agent 已就绪；初始指示未提交，不会自动重发。Tab、Pane 与 agent 已保留。")
        }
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
    use crate::tasks::{Agent, Task};

    fn task(rule: &str) -> Task {
        Task {
            id: "tpl-literal".to_string(),
            group: None,
            default_zone: None,
            task_type: crate::tasks::TaskType::Normal,
            name: "审查".to_string(),
            chat_name: rule.to_string(),
            agent: Agent::Omp,
            trigger: crate::tasks::TriggerConfig {
                model: "default".into(),
                thinking: "default".into(),
                skill: None,
                prompt: String::new(),
            },
            env: crate::tasks::EnvConfig { suite: None },
        }
    }

    /// P8：四个已承诺字段与固定文字按预写的完整名称渲染，不依赖实现计算期望。
    #[test]
    fn renders_the_four_fields_with_literal_expected_names() {
        let task = task("{zone.name} · {task.name} · {agent} · {chat.no}");
        assert_eq!(
            render_chat_name(
                &task.chat_name,
                r"C:\Projects\alpha",
                &task,
                "a7f3c2"
            ),
            "alpha · 审查 · omp · a7f3c2"
        );
        assert_eq!(
            render_chat_name(
                &task.chat_name,
                r"D:\work\团队 目录",
                &task,
                "0f1e2d"
            ),
            "团队 目录 · 审查 · omp · 0f1e2d"
        );
    }

    #[test]
    fn leaves_unknown_placeholders_literal() {
        let task = task("{task.name} · {chat.no} · {chat.id} · {unknown} · {zone.name}");
        assert_eq!(
            render_chat_name(&task.chat_name, "/tmp/beta", &task, "00a1b2"),
            "审查 · 00a1b2 · {chat.id} · {unknown} · beta"
        );
    }

    #[test]
    fn chat_no_is_six_lowercase_hex_characters() {
        let chat_no = new_chat_no();
        assert_eq!(chat_no.len(), CHAT_NO_LEN);
        assert!(is_valid_chat_no(&chat_no), "{chat_no}");
        for invalid in ["", "A7F3C2", "a7f3c", "a7f3c2x", "a7f3c\n"] {
            assert!(!is_valid_chat_no(invalid), "{invalid:?} 不应是合法短编号");
        }
    }
}
