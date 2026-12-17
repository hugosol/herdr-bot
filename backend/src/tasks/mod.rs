//! Task：由后端以文件持久保存，电脑与手机共享同一份。
//!
//! Task 是创建 Chat 时复用的预设：显示名、Chat 自动命名规则、agent、模型、思考级别、可选 Skill
//! 与固定 prompt。新 Chat 的 Resume 使用发起时选定的模型、思考级别和 Suite ID，不重放初始指示。
//! 没有发起配置记录的历史 Chat 仍按来源 Task 恢复。编辑或删除不改变已经运行的 Chat。
//!
//! 持久化语义与 zone 登记相同：只有存储文件成功写入后才返回成功；写入先写同目录的临时文件并
//! `sync_all`，再原子替换存储文件。文件不存在表示还没有任何 Task，不是读取错误；读取失败或内容
//! 损坏都是明确错误，不会伪装成空列表，也不会覆盖原文件。所有实例通过 FileStore 协调同一路径的读取与写入。
//!
//! agent / model / thinking / Skill 的可用选项由独立 TOML 目录维护；每次保存按当前元数据校验。
//! 持久文件只保留稳定标识，不保存映射副本；读取不因单个选择失效而丢弃其他 Task。

pub mod catalog;

use std::collections::HashSet;
use std::io;
use std::sync::{Arc, Mutex};
use crate::files::{FileAccess, FileStore};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Task 存储文件在配置缺省时的相对路径（由配置加载按服务配置文件所在目录解析）。
pub const DEFAULT_STORAGE_FILE: &str = "meta-data/tasks.json";

/// Task 可选的 agent 类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Agent {
    Omp,
    Pi,
    #[serde(rename = "pi-durable")]
    PiDurable,
}

impl Agent {
    /// 序列化后的固定值（存入存储文件、HTTP 响应也使用同一个值）。
    pub fn label(self) -> &'static str {
        match self {
            Agent::Omp => "omp",
            Agent::Pi => "pi",
            Agent::PiDurable => "pi-durable",
        }
    }

    pub(crate) fn require_herdr(self) -> Result<(), TaskError> {
        if self == Self::PiDurable { Err(TaskError::DurableExecutionUnsupported) } else { Ok(()) }
    }
}

/// Task 用途；历史存储必须显式迁移，不提供读取缺省值。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskType { Normal, Manager, Chief }

/// 一个已保存的 Task。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Task {
    /// 稳定标识；编辑以它为定位，不依赖可改动的显示名。
    pub id: String,
    /// Task 显示名，不是新 Chat 的固定名字。
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Task 列表发起 Chat 时的初始 zone ID；允许保留未登记的 ID。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_zone: Option<String>,
    /// Chat 自动命名规则：单行固定文字与占位符。
    pub chat_name: String,
    pub agent: Agent,
    pub task_type: TaskType,
    // Flattening preserves the existing HTTP and persisted Task format; these
    // are distinct execution inputs, not a new disk format or legacy aliases.
    #[serde(flatten)]
    pub trigger: TriggerConfig,
    #[serde(flatten)]
    pub env: EnvConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggerConfig {
    pub model: String,
    pub thinking: String,
    /// 不选 Skill 时为 `None`。
    pub skill: Option<String>,
    /// 可多行、可为空的固定初始指示，只在发起时提交。
    pub prompt: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvConfig {
    /// One stable Suite ID, never a copied definition or inferred selection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suite: Option<String>,
}

/// 一次新增或编辑请求的原始字段；字符串先按字段逐个校验，失败时给出明确类别。
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskInput {
    name: Option<String>,
    #[serde(default, deserialize_with = "nullable_change")]
    group: Option<Option<String>>,
    default_zone: Option<String>,
    chat_name: Option<String>,
    agent: Option<String>,
    task_type: Option<String>,
    model: Option<String>,
    thinking: Option<String>,
    #[serde(default, deserialize_with = "nullable_change")]
    skill: Option<Option<String>>,
    prompt: Option<String>,
    #[serde(default, deserialize_with = "nullable_change")]
    suite: Option<Option<String>>,
}

/// 校验后的 Task 字段（不含标识）。
struct TaskFields {
    name: String,
    group: Option<Option<String>>,
    default_zone: Option<String>,
    chat_name: String,
    agent: Agent,
    task_type: TaskType,
    model: String,
    thinking: String,
    skill: Option<Option<String>>,
    prompt: String,
    suite: Option<Option<String>>,
}

pub(crate) fn valid_group(group: Option<&str>) -> bool {
    group.is_none_or(|name| !name.is_empty() && name.trim() == name)
}

fn nullable_change<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct GroupInput {
    #[serde(deserialize_with = "Option::<String>::deserialize")]
    pub group: Option<String>,
}

impl TaskInput {
    fn validate(self, catalog: &crate::tasks::catalog::Catalog) -> Result<TaskFields, TaskError> {
        let name = self.name.unwrap_or_default();
        if name.trim().is_empty() {
            return Err(TaskError::NameRequired);
        }

        let chat_name = self.chat_name.unwrap_or_default();
        if chat_name.trim().is_empty() {
            return Err(TaskError::ChatNameRequired);
        }
        if chat_name.contains(|c| c == '\n' || c == '\r') {
            return Err(TaskError::ChatNameNotSingleLine);
        }

        let agent = self
            .agent
            .as_deref()
            .ok_or(TaskError::AgentRequired)?
            .trim();
        let agent = catalog
            .agents
            .iter()
            .find(|candidate| candidate.id.label() == agent)
            .map(|candidate| candidate.id)
            .ok_or_else(|| TaskError::UnknownAgent(agent.to_string()))?;

        let task_type = match self.task_type.as_deref().unwrap_or("normal") {
            "normal" => TaskType::Normal, "manager" => TaskType::Manager, "chief" => TaskType::Chief,
            _ => return Err(TaskError::InvalidTaskType),
        };

        if agent != Agent::PiDurable && task_type != TaskType::Normal {
            return Err(TaskError::RoleRetired);
        }
        if agent == Agent::PiDurable && matches!(&self.suite, Some(Some(_))) {
            return Err(TaskError::DurableOptionsUnsupported);
        }

        let model = self
            .model
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or("default")
            .to_owned();
        let thinking = self
            .thinking
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or("default")
            .to_owned();
        let skill = self.skill.map(|value| value.as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(|v| v.strip_prefix('/').unwrap_or(v).to_owned()));
        catalog.validate_selection(agent, &model, &thinking, skill.as_ref().and_then(|value| value.as_deref()))?;

        if !valid_group(self.group.as_ref().and_then(|group| group.as_deref())) {
            return Err(TaskError::InvalidGroup);
        }
        Ok(TaskFields {
            name,
            group: self.group,
            default_zone: self.default_zone,
            chat_name,
            agent,
            task_type,
            model,
            thinking,
            skill,
            prompt: self.prompt.unwrap_or_default(),
            suite: self.suite,
        })
    }
}

/// 一次 Task 操作的明确失败类别。
#[derive(Debug)]
pub enum TaskError {
    NameRequired,
    InvalidGroup,
    ChatNameRequired,
    ChatNameNotSingleLine,
    AgentRequired,
    UnknownAgent(String),
    InvalidTaskType,
    UnknownModel(String),
    UnknownThinking(String),
    ThinkingRequiresDefaultModel,
    ThinkingUnsupported {
        agent: Agent,
        model: String,
        thinking: String,
        supported: Vec<String>,
    },
    UnknownSkill(String),
    RoleRetired,
    DurableOptionsUnsupported,
    DurableExecutionUnsupported,
    InvalidSuite(String),
    Metadata(String),
    NotFound,
    Unreadable(io::Error),
    Corrupt(String),
    WriteFailed(io::Error),
}

impl TaskError {
    /// 机器可读的稳定类别。
    pub fn code(&self) -> &'static str {
        match self {
            Self::NameRequired => "task-name-required",
            Self::InvalidGroup => "group-invalid",
            Self::ChatNameRequired => "task-chat-name-required",
            Self::ChatNameNotSingleLine => "task-chat-name-not-single-line",
            Self::AgentRequired => "task-agent-required",
            Self::UnknownAgent(_) => "task-agent-invalid",
            Self::InvalidTaskType => "invalid-task-type",
            Self::UnknownModel(_) => "task-model-invalid",
            Self::UnknownThinking(_) => "task-thinking-invalid",
            Self::ThinkingRequiresDefaultModel => "task-thinking-requires-default-model",
            Self::ThinkingUnsupported { .. } => "task-thinking-unsupported",
            Self::UnknownSkill(_) => "task-skill-invalid",
            Self::RoleRetired => "task-role-retired",
            Self::DurableOptionsUnsupported => "durable-options-unsupported",
            Self::DurableExecutionUnsupported => "durable-execution-unsupported",
            Self::InvalidSuite(_) => "task-suite-invalid",
            Self::Metadata(_) => "metadata-invalid",
            Self::NotFound => "task-not-found",
            Self::Unreadable(_) => "tasks-unreadable",
            Self::Corrupt(_) => "tasks-corrupt",
            Self::WriteFailed(_) => "tasks-write-failed",
        }
    }

    /// 面向使用者的说明。
    pub fn message(&self) -> String {
        match self {
            Self::NameRequired => "Task显示名不能为空。".to_string(),
            Self::InvalidGroup => "分组名称不能为空或包含首尾空白。".to_string(),
            Self::ChatNameRequired => "chat-name 命名规则不能为空。".to_string(),
            Self::ChatNameNotSingleLine => {
                "chat-name 必须是单行规则：固定文字与占位符不能包含换行。".to_string()
            }
            Self::AgentRequired => "请选择当前选项目录中的 agent。".to_string(),
            Self::InvalidTaskType => "Task 类型必须为 normal、manager 或 chief。".to_string(),
            Self::UnknownAgent(value) => {
                format!("agent 不在当前选项目录中，收到：{value}。")
            }
            Self::UnknownModel(value) => {
                format!("model 不在当前 Agent 的可用选项目录中，收到：{value}。")
            }
            Self::UnknownThinking(value) => {
                format!(
                    "thinking 不是已定义的思考级别，收到：{value}；请从页面提供的固定选项中选择。"
                )
            }
            Self::ThinkingRequiresDefaultModel => {
                "model 沿用默认值时，thinking 也必须沿用默认值。".to_string()
            }
            Self::ThinkingUnsupported {
                agent,
                model,
                thinking,
                supported,
            } => {
                let options = supported
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join("、");
                format!(
                    "thinking「{}」不适用于 {} / {}；该组合可用：{}。",
                    thinking,
                    agent.label(),
                    model,
                    if options.is_empty() {
                        "沿用默认值"
                    } else {
                        options.as_str()
                    }
                )
            }
            Self::UnknownSkill(value) => {
                format!("Skill 不在当前选项目录中，收到：{value}；可不选 Skill。")
            }
            Self::RoleRetired => "pi/omp 的 chief 与 manager Task 已退役；请改选 normal，或使用 pi-durable。".into(),
            Self::DurableOptionsUnsupported => "pi-durable 不支持 Suite、扩展或初始 Skill。".into(),
            Self::DurableExecutionUnsupported => "pi-durable 不支持原生 Herdr 或 Trigger 执行；请使用 Orchestrate 入口。".into(),
            Self::InvalidSuite(detail) => detail.clone(),
            Self::Metadata(detail) => detail.clone(),
            Self::NotFound => "目标Task不存在：可能已被删除。".to_string(),
            Self::Unreadable(error) => {
                format!("读取 Task存储文件失败：{error}；没有把它当成空列表。")
            }
            Self::Corrupt(detail) => {
                format!("Task存储文件内容无效：{detail}；请先修复该文件。")
            }
            Self::WriteFailed(error) => {
                format!("保存 Task失败：{error}；此前已保存的Task保持不变。")
            }
        }
    }
}

/// One successful parse per file and Tasks instance. Always compare the current
/// contents, not timestamps: definitions can be edited outside the service.
struct Parsed<T>(Mutex<Option<(String, Arc<T>)>>);

impl<T> Parsed<T> {
    fn new() -> Self { Self(Mutex::new(None)) }

    fn get(&self, raw: String, parse: impl FnOnce(&str) -> Result<T, TaskError>) -> Result<Arc<T>, TaskError> {
        let mut cached = self.0.lock().unwrap();
        if let Some((source, value)) = cached.as_ref() {
            if *source == raw { return Ok(Arc::clone(value)); }
        }
        let value = Arc::new(parse(&raw)?);
        *cached = Some((raw, Arc::clone(&value)));
        Ok(value)
    }
}

/// 持久保存在一个 JSON 文件里的 Task 列表。
pub struct Tasks {
    storage_file: PathBuf,
    metadata_file: PathBuf,
    roots: crate::paths::Roots,
    suites: Arc<crate::suites::Suites>,
    files: FileStore,
    definitions: Parsed<Vec<Task>>,
    options: Parsed<catalog::Catalog>,
}

impl Tasks {
    pub fn new(storage_file: PathBuf, metadata_file: PathBuf, roots: crate::paths::Roots, suites: std::sync::Arc<crate::suites::Suites>) -> Self {
        Self {
            storage_file,
            metadata_file,
            roots,
            suites,
            files: FileStore::default(),
            definitions: Parsed::new(),
            options: Parsed::new(),
        }
    }

    pub(crate) fn metadata_file(&self) -> &Path {
        &self.metadata_file
    }

    pub fn catalog(&self) -> Result<Arc<catalog::Catalog>, TaskError> {
        self.options.get(catalog::Catalog::read(&self.metadata_file)?, |raw| {
            catalog::Catalog::parse_paths(&self.metadata_file, &self.roots, false, raw)
        })
    }

    pub(crate) fn catalog_source(&self) -> Result<toml::Table, TaskError> {
        catalog::Catalog::load_source(&self.metadata_file, &self.roots)
    }

    pub(crate) fn suite_extensions(&self) -> Result<Vec<catalog::FixedExtensionOption>, TaskError> {
        catalog::Catalog::suite_extensions(&self.metadata_file, &self.roots)
    }

    /// 存储文件位置（启动日志与测试观察用）。
    pub fn storage_file(&self) -> &Path {
        &self.storage_file
    }

    /// 读取当前 Task 列表；文件尚不存在时是空列表。
    pub async fn list(&self) -> Result<Arc<Vec<Task>>, TaskError> {
        let source = self.files.with(std::slice::from_ref(&self.storage_file), |access| self.read_source(access))
            .map_err(TaskError::Unreadable)??;
        match source {
            Some(raw) => self.definitions.get(raw, parse_tasks),
            None => Ok(Arc::default()),
        }
    }

    /// 按标识读取一个 Task；不存在是明确错误。
    pub async fn get(&self, id: &str) -> Result<Task, TaskError> {
        self.list().await?
            .iter()
            .find(|task| task.id == id)
            .cloned()
            .ok_or(TaskError::NotFound)
    }

    pub(crate) fn validate_suite(&self, task: &Task) -> Result<(), TaskError> {
        self.resolve_environment_suite(task.env.suite.as_deref(), task.agent).map(|_| ())
    }

    pub(crate) fn roots(&self) -> &crate::paths::Roots { &self.roots }

    pub(crate) fn validate_environment(&self, task: &Task) -> Result<(), TaskError> {
        let suite = self.resolve_environment_suite(task.env.suite.as_deref(), task.agent)?;
        self.suites.validate_environment(suite.as_ref(), task.agent, &self.roots)
    }

    /// Re-read authority immediately before launch; do not hold coordination
    /// across Herdr or any other external effect.
    pub fn prepare_environment(&self, task: &Task, cwd: &Path) -> Result<Vec<String>, TaskError> {
        let suite = self.resolve_environment_suite(task.env.suite.as_deref(), task.agent)?;
        self.prepare_selected_environment(suite.as_ref(), task.agent, cwd)
    }

    pub(crate) fn resolve_environment_suite(&self, suite: Option<&str>, agent: Agent) -> Result<Option<crate::suites::Suite>, TaskError> {
        if suite.is_none() { return Ok(None); }
        self.files.with(std::slice::from_ref(&self.suites.directory), |access| {
            self.suites.resolve_selection(access, suite, agent)
        }).map_err(TaskError::Unreadable)?
    }

    pub(crate) fn prepare_selected_environment(&self, suite: Option<&crate::suites::Suite>, agent: Agent, cwd: &Path) -> Result<Vec<String>, TaskError> {
        self.suites.prepare_environment(suite, agent, &self.roots, cwd)
    }

    /// 新增一个 Task；成功返回保存后的完整列表。
    pub async fn create(&self, input: TaskInput) -> Result<Vec<Task>, TaskError> {
        let fields = input.validate(self.catalog()?.as_ref())?;

        self.change(|access, tasks| {
            let _ = self.suites.resolve_selection(access, fields.suite.as_ref().and_then(|value| value.as_deref()), fields.agent)?;
            let id = next_id(tasks);
            tasks.push(Task {
                id,
                name: fields.name,
                group: fields.group.flatten(),
                default_zone: fields.default_zone,
                chat_name: fields.chat_name,
                agent: fields.agent,
                task_type: fields.task_type,
                trigger: TriggerConfig {
                    model: fields.model,
                    thinking: fields.thinking,
                    skill: fields.skill.flatten(),
                    prompt: fields.prompt,
                },
                env: EnvConfig { suite: fields.suite.flatten() },
            });
            Ok(())
        })
    }

    /// 编辑一个 Task；标识保持不变，只有存储成功后才返回新列表。
    pub async fn update(
        &self,
        id: &str,
        input: TaskInput,
    ) -> Result<Vec<Task>, TaskError> {
        let fields = input.validate(self.catalog()?.as_ref())?;

        self.change(|access, tasks| {
            let _ = self.suites.resolve_selection(access, fields.suite.as_ref().and_then(|value| value.as_deref()), fields.agent)?;
            let target = tasks
                .iter_mut()
                .find(|task| task.id == id)
                .ok_or(TaskError::NotFound)?;
            if fields.agent == Agent::PiDurable && (
                fields.suite.is_none() && target.env.suite.is_some()
                || fields.skill.is_none() && target.trigger.skill.is_some()
            ) {
                return Err(TaskError::DurableOptionsUnsupported);
            }
            target.name = fields.name;
            if let Some(group) = fields.group { target.group = group; }
            target.default_zone = fields.default_zone;
            target.chat_name = fields.chat_name;
            target.agent = fields.agent;
            target.task_type = fields.task_type;
            target.trigger = TriggerConfig {
                model: fields.model,
                thinking: fields.thinking,
                skill: fields.skill.flatten(),
                prompt: fields.prompt,
            };
            target.env = EnvConfig { suite: fields.suite.flatten() };
            Ok(())
        })
    }

    pub(crate) async fn set_group(&self, id: &str, group: Option<String>) -> Result<Vec<Task>, TaskError> {
        if !valid_group(group.as_deref()) { return Err(TaskError::InvalidGroup); }
        self.change(|_, tasks| {
            let target = tasks.iter_mut().find(|task| task.id == id).ok_or(TaskError::NotFound)?;
            target.group = group;
            Ok(())
        })
    }

    /// 删除一个 Task；不改变任何已经创建的 Chat。
    pub async fn delete(&self, id: &str) -> Result<Vec<Task>, TaskError> {
        self.change(|_, tasks| {
            let before = tasks.len();
            tasks.retain(|task| task.id != id);
            if tasks.len() == before {
                return Err(TaskError::NotFound);
            }
            Ok(())
        })
    }

    /// 读取并校验存储文件；文件不存在是空列表，其余失败都是明确错误。
    pub(crate) fn read(&self, access: &FileAccess) -> Result<Vec<Task>, TaskError> {
        match self.read_source(access)? {
            Some(raw) => parse_tasks(&raw),
            None => Ok(Vec::new()),
        }
    }

    fn read_source(&self, access: &FileAccess) -> Result<Option<String>, TaskError> {
        match access.read_to_string(&self.storage_file) {
            Ok(raw) => Ok(Some(raw)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(TaskError::Unreadable(error)),
        }
    }

    /// Read, validate, mutate and publish under one shared resource scope.
    fn change(&self, change: impl FnOnce(&FileAccess, &mut Vec<Task>) -> Result<(), TaskError>) -> Result<Vec<Task>, TaskError> {
        self.files.with(&[self.storage_file.clone(), self.suites.directory.clone(), self.metadata_file.clone()], |access| {
            access.update_json(
                &self.storage_file,
                |access| self.read(access).map(|tasks| TasksDocument { tasks }),
                |document| {
                    change(access, &mut document.tasks)
                },
                |document| serde_json::to_vec_pretty(document).map_err(|error| {
                    TaskError::WriteFailed(io::Error::new(io::ErrorKind::InvalidData, error))
                }),
                TaskError::WriteFailed,
            ).map(|(document, ())| document.tasks)
        }).map_err(TaskError::Unreadable)?
    }
}

/// 存储文件的完整内容。
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TasksDocument {
    tasks: Vec<Task>,
}

/// 校验持久文件结构和 Task 身份；选项适用性只在保存/创建时按当前目录校验。
fn parse_tasks(raw: &str) -> Result<Vec<Task>, TaskError> {
    let document: TasksDocument = serde_json::from_str(raw)
        .map_err(|error| TaskError::Corrupt(error.to_string()))?;
    let mut seen = HashSet::with_capacity(document.tasks.len());
    for task in &document.tasks {
        if task.id.trim().is_empty() {
            return Err(TaskError::Corrupt("Task缺少标识".to_string()));
        }
        if !seen.insert(task.id.as_str()) {
            return Err(TaskError::Corrupt("Task标识重复".to_string()));
        }

        if !valid_group(task.group.as_deref()) {
            return Err(TaskError::Corrupt(format!("Task {} 分组名称无效", task.id)));
        }
        if task.name.trim().is_empty() {
            return Err(TaskError::Corrupt(format!(
                "Task {} 缺少显示名",
                task.id
            )));
        }
        if task.chat_name.trim().is_empty()
            || task.chat_name.contains(|c| c == '\n' || c == '\r')
        {
            return Err(TaskError::Corrupt(format!(
                "Task {} 的 chat-name 不是合法单行规则",
                task.id
            )));
        }
    }
    Ok(document.tasks)
}

/// 生成一个不与现有 Task 重复的标识。
fn next_id(tasks: &[Task]) -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    loop {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let candidate = format!(
            "task-{nanos:x}-{:x}",
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        if !tasks.iter().any(|task| task.id == candidate) {
            return candidate;
        }
    }
}

/// Task 列表的响应：当前完整列表与固定选项。
#[derive(Debug, Serialize)]
pub(crate) struct TaskListResponse {
    tasks: Arc<Vec<Task>>,
    options: TaskOptionsResponse,
}

#[derive(Debug, Serialize)]
struct TaskOptionsResponse {
    #[serde(flatten)]
    catalog: catalog::TaskOptions,
    suites: Vec<crate::suites::Suite>,
}


pub(crate) enum CatalogError { Task(TaskError), Suite(crate::suites::SuiteError) }

impl Tasks {
    pub(crate) fn catalog_result(&self, result: Result<Arc<Vec<Task>>, TaskError>) -> Result<TaskListResponse, CatalogError> {
        let catalog = self.catalog().map_err(CatalogError::Task)?;
        let suites = self.suites.list().map_err(CatalogError::Suite)?;
        let tasks = result.map_err(CatalogError::Task)?;
        Ok(TaskListResponse { tasks, options: TaskOptionsResponse { catalog: catalog.options(), suites } })
    }
    pub(crate) async fn list_catalog(self: &std::sync::Arc<Self>) -> Result<TaskListResponse, CatalogError> {
        let tasks = std::sync::Arc::clone(self);
        let runtime = tokio::runtime::Handle::current();
        tokio::task::spawn_blocking(move || tasks.catalog_result(runtime.block_on(tasks.list())))
            .await.map_err(|error| CatalogError::Task(TaskError::Unreadable(std::io::Error::other(error))))?
    }
    pub(crate) async fn get_validated(&self, id: &str) -> Result<Task, TaskError> {
        self.catalog()?;
        self.get(id).await
    }
}
