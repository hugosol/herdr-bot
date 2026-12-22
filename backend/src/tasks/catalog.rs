//! Hand-maintained option metadata. Each operation loads one complete, validated snapshot.
//! No generated defaults, watcher, or stale-cache fallback.
use crate::tasks::{Harness, Task, TaskError, TaskType};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    pub harnesses: Vec<HarnessOption>,
    pub models: Vec<ModelOption>,
    pub skills: Vec<SkillOption>,
    pub extensions: Vec<ExtensionOption>,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HarnessOption {
    pub id: Harness,
    pub label: String,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ModelOption {
    pub id: String,
    pub label: String,
    pub provider_model: Option<String>,
    #[serde(default)]
    pub thinking: BTreeMap<String, Vec<String>>,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SkillOption {
    pub id: String,
    pub label: String,
    pub native_name: String,
}
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExtensionOption {
    pub id: String,
    pub label: String,
    pub harness: Harness,
    pub kind: ExtensionKind,
    #[serde(default)]
    pub entrypoint: PathBuf,
    #[serde(skip)]
    entrypoint_error: Option<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ExtensionKind {
    Fixed,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskOptions {
    harnesses: Vec<String>,
    models: Vec<String>,
    thinking: BTreeMap<String, BTreeMap<String, Vec<String>>>,
    skills: Vec<String>,
    labels: BTreeMap<String, BTreeMap<String, String>>,
    extensions: Vec<ExtensionOption>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FixedExtensionOption {
    #[serde(flatten)]
    extension: ExtensionOption,
    roles: Vec<&'static str>,
}

/// Runtime context is supplied by the launch owner, never by extension metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExecutionRole {
    #[serde(alias = "chiefDelegated")]
    Standalone,
    Manager,
    Node,
    NestedManager,
    Chief,
}

impl From<TaskType> for ExecutionRole {
    fn from(task_type: TaskType) -> Self {
        match task_type { TaskType::Normal => Self::Standalone, TaskType::Manager => Self::Manager, TaskType::Chief => Self::Chief }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ExtensionScope {
    role: ExecutionRole,
    chief_report: bool,
}

impl From<ExecutionRole> for ExtensionScope {
    fn from(role: ExecutionRole) -> Self { Self { role, chief_report: false } }
}

impl ExtensionScope {
    pub(crate) fn with_chief_report(self) -> Self { Self { chief_report: true, ..self } }

    pub(crate) fn required_ids(self, harness: Harness) -> impl Iterator<Item = &'static str> {
        FIXED_CAPABILITIES.into_iter().filter_map(move |(capability, omp, pi)| {
            if !capability.enabled(self) { return None; }
            match harness {
                Harness::Omp => Some(omp),
                Harness::Pi => Some(pi),
                Harness::PiDurable => None,
            }
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FixedCapability { Manager, Node, Chief, ChiefReport }

// Manager and Chief remain mapped only so older metadata entries cannot fall
// through as generic fixed extensions. They never apply to a scope.
const FIXED_CAPABILITIES: [(FixedCapability, &str, &str); 4] = [
    (FixedCapability::Manager, "omp-manager-agent", "pi-manager-agent"),
    (FixedCapability::Node, "omp-node-agent", "pi-node-agent"),
    (FixedCapability::Chief, "omp-chief-agent", "pi-chief-agent"),
    (FixedCapability::ChiefReport, "omp-chief-report", "pi-chief-report"),
];

impl FixedCapability {
    fn enabled(self, scope: ExtensionScope) -> bool {
        match self {
            Self::Manager | Self::Chief => false,
            Self::Node => matches!(scope.role, ExecutionRole::Node | ExecutionRole::NestedManager),
            Self::ChiefReport => scope.chief_report,
        }
    }
}

impl Catalog {
    pub fn load(path: &Path, roots: &crate::paths::Roots) -> Result<Self, TaskError> {
        Self::parse_paths(path, roots, &Self::read(path)?)
    }

    /// Display resolved global fixed entries without requiring installed resources.
    pub(crate) fn suite_extensions(path: &Path, roots: &crate::paths::Roots) -> Result<Vec<FixedExtensionOption>, TaskError> {
        let catalog = Self::load(path, roots)?;
        let mut options = Vec::with_capacity(catalog.extensions.len());
        for extension in catalog.extensions {
            if extension.entrypoint.as_os_str().is_empty() {
                return Err(TaskError::Metadata(format!("选项元数据 {}：扩展 {} 缺少入口路径", path.display(), extension.id)));
            }
            let roles: Vec<&str> = [
                (ExecutionRole::Standalone.into(), "standalone"),
                (ExecutionRole::Node.into(), "node"),
                (ExtensionScope::from(ExecutionRole::Standalone).with_chief_report(), "chief-delegated"),
            ].into_iter().filter_map(|(scope, name)| extension.applies_to(extension.harness, scope).then_some(name)).collect();
            if roles.is_empty() { continue; }
            options.push(FixedExtensionOption { extension, roles });
        }
        Ok(options)
    }

    pub(super) fn load_source(path: &Path, roots: &crate::paths::Roots) -> Result<toml::Table, TaskError> {
        let raw = Self::read(path)?;
        Self::parse_paths(path, roots, &raw)?;
        toml::from_str(&raw)
            .map_err(|error| TaskError::Metadata(format!("选项元数据 {}：TOML：{error}", path.display())))
    }

    pub(super) fn read(path: &Path) -> Result<String, TaskError> {
        crate::files::FileStore::default().read_to_string(path)
            .map_err(|error| TaskError::Metadata(format!("选项元数据 {}：读取失败：{error}", path.display())))
    }

    pub(super) fn parse_paths(path: &Path, roots: &crate::paths::Roots, raw: &str) -> Result<Self, TaskError> {
        let result = (|| -> Result<Self, String> {
            let mut catalog: Self = toml::from_str(raw).map_err(|e| format!("TOML：{e}"))?;
            catalog.validate()?;
            let base = path.parent().unwrap_or_else(|| Path::new("."));
            for extension in &mut catalog.extensions {
                if !extension.entrypoint.as_os_str().is_empty() {
                    match roots.resolve(&extension.entrypoint, base) {
                        Ok(path) => extension.entrypoint = path,
                        Err(error) if matches!(crate::paths::expression(&extension.entrypoint), Ok(Some(_))) => {
                            extension.entrypoint_error = Some(format!("{error:#}"));
                        }
                        Err(error) => return Err(format!("扩展 {} 路径：{error:#}", extension.id)),
                    }
                }
            }
            Ok(catalog)
        })();
        result.map_err(|reason| {
            TaskError::Metadata(format!("选项元数据 {}：{reason}", path.display()))
        })
    }

    fn validate(&self) -> Result<(), String> {
        fn identifiers<'a>(
            items: impl Iterator<Item = (&'a str, &'a str)>,
            kind: &str,
        ) -> Result<(), String> {
            let mut seen = BTreeSet::new();
            for (id, label) in items {
                if id.trim().is_empty() || id.trim() != id || label.trim().is_empty() {
                    return Err(format!("{kind} 标识或显示名称为空/含首尾空白：{id:?}"));
                }
                if !seen.insert(id) {
                    return Err(format!("{kind} 重复标识：{id}"));
                }
            }
            Ok(())
        }
        identifiers(
            self.harnesses.iter().map(|v| (v.id.label(), v.label.as_str())),
            "harness",
        )?;
        identifiers(
            self.models
                .iter()
                .map(|v| (v.id.as_str(), v.label.as_str())),
            "model",
        )?;
        identifiers(
            self.skills
                .iter()
                .map(|v| (v.id.as_str(), v.label.as_str())),
            "skill",
        )?;
        identifiers(
            self.extensions
                .iter()
                .map(|v| (v.id.as_str(), v.label.as_str())),
            "extension",
        )?;
        if self.harnesses.is_empty() {
            return Err("harnesses 不能为空".into());
        }
        if !self.models.iter().any(|v| v.id == "default") {
            return Err("models 缺少 default".into());
        }
        for model in &self.models {
            if model.id == "default" {
                if model.provider_model.is_some() || !model.thinking.is_empty() {
                    return Err("default 模型不能指定 provider_model 或 thinking 覆盖".into());
                }
                continue;
            }
            let mapping = model.provider_model.as_deref().unwrap_or("");
            if !mapping.split_once('/').is_some_and(|(provider, name)| {
                !provider.trim().is_empty() && !name.trim().is_empty()
            }) || mapping.trim() != mapping
            {
                return Err(format!("model {} 需要完整 provider/model 映射", model.id));
            }
            if model.thinking.is_empty() {
                return Err(format!("model {} 缺少 harness 适用关系", model.id));
            }
            for (harness, levels) in &model.thinking {
                if !self.harnesses.iter().any(|v| v.id.label() == harness) {
                    return Err(format!("model {} 引用未知 harness {harness}", model.id));
                }
                let mut seen = BTreeSet::new();
                for level in levels {
                    if level.trim().is_empty()
                        || level.trim() != level
                        || level == "default"
                        || !seen.insert(level)
                    {
                        return Err(format!(
                            "model {} / {harness} thinking 非法或重复：{level:?}",
                            model.id
                        ));
                    }
                }
            }
        }
        for skill in &self.skills {
            if skill.native_name.trim().is_empty()
                || skill.native_name.contains(char::is_whitespace)
            {
                return Err(format!("skill {} 的 native_name 无效", skill.id));
            }
        }
        for extension in &self.extensions {
            if extension.harness == Harness::PiDurable {
                return Err(format!("pi-durable 不支持扩展 {}", extension.id));
            }
            if let Some((harness, _)) = extension.capability() {
                if extension.harness != harness || extension.kind != ExtensionKind::Fixed {
                    return Err(format!("角色扩展 {} 必须属于对应 harness 且为固定扩展", extension.id));
                }
            }
            if !self.harnesses.iter().any(|v| v.id == extension.harness) {
                return Err(format!(
                    "extension {} 引用未知 harness {}",
                    extension.id,
                    extension.harness.label()
                ));
            }
            // A missing entrypoint is an item-local availability failure. Strict
            // launch rejects it below; Resume can skip it without losing peers.
        }
        for harness in &self.harnesses {
            if harness.id == Harness::PiDurable { continue; }
            if !self
                .extensions
                .iter()
                .any(|v| v.harness == harness.id && v.kind == ExtensionKind::Fixed)
            {
                return Err(format!("harness {} 缺少固定扩展", harness.id.label()));
            }
        }
        Ok(())
    }

    pub fn supported_thinking(&self, harness: Harness, model: &str) -> &[String] {
        self.models
            .iter()
            .find(|v| v.id == model)
            .and_then(|v| v.thinking.get(harness.label()))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn validate_selection(
        &self,
        harness: Harness,
        model: &str,
        thinking: &str,
        skill: Option<&str>,
    ) -> Result<(), TaskError> {
        if !self.harnesses.iter().any(|v| v.id == harness) {
            return Err(TaskError::UnknownHarness(harness.label().into()));
        }
        let selected = self
            .models
            .iter()
            .find(|v| v.id == model)
            .filter(|v| v.id == "default" || v.thinking.contains_key(harness.label()))
            .ok_or_else(|| TaskError::UnknownModel(model.into()))?;
        if selected.id == "default" && thinking != "default" {
            return Err(TaskError::ThinkingRequiresDefaultModel);
        }
        if thinking != "default" {
            if !self.models.iter().any(|v| {
                v.thinking
                    .values()
                    .any(|levels| levels.iter().any(|level| level == thinking))
            }) {
                return Err(TaskError::UnknownThinking(thinking.into()));
            }
            if !self
                .supported_thinking(harness, model)
                .iter()
                .any(|v| v == thinking)
            {
                return Err(TaskError::ThinkingUnsupported {
                    harness,
                    model: model.into(),
                    thinking: thinking.into(),
                    supported: self.supported_thinking(harness, model).to_vec(),
                });
            }
        }
        if let Some(skill) = skill {
            if harness == Harness::PiDurable { return Err(TaskError::DurableOptionsUnsupported); }
            if !self.skills.iter().any(|v| v.id == skill) {
                return Err(TaskError::UnknownSkill(skill.into()));
            }
        }
        Ok(())
    }

    pub fn options(&self) -> TaskOptions {
        let mut thinking = BTreeMap::new();
        for harness in &self.harnesses {
            let mut models = BTreeMap::new();
            for model in &self.models {
                if model.id == "default" || model.thinking.contains_key(harness.id.label()) {
                    models.insert(
                        model.id.clone(),
                        self.supported_thinking(harness.id, &model.id).to_vec(),
                    );
                }
            }
            thinking.insert(harness.id.label().into(), models);
        }
        let labels = BTreeMap::from([
            (
                "harnesses".into(),
                self.harnesses
                    .iter()
                    .map(|v| (v.id.label().into(), v.label.clone()))
                    .collect(),
            ),
            (
                "models".into(),
                self.models
                    .iter()
                    .map(|v| (v.id.clone(), v.label.clone()))
                    .collect(),
            ),
            (
                "skills".into(),
                self.skills
                    .iter()
                    .map(|v| (v.id.clone(), v.label.clone()))
                    .collect(),
            ),
        ]);
        TaskOptions {
            harnesses: self.harnesses.iter().map(|v| v.id.label().into()).collect(),
            models: self.models.iter().map(|v| v.id.clone()).collect(),
            skills: self.skills.iter().map(|v| v.id.clone()).collect(),
            thinking,
            labels,
            extensions: self.extensions.iter().filter(|extension| extension.kind == ExtensionKind::Fixed).cloned().collect(),
        }
    }

    /// Resolve stable IDs once, before any external work; the caller owns this snapshot.
    pub fn resolve(&self, task: &Task, send_initial_message: bool) -> Result<ResolvedPreset, TaskError> {
        self.resolve_preset(task, ExecutionRole::from(task.task_type).into(), send_initial_message)
    }

    pub fn resolve_for_role(&self, task: &Task, role: ExecutionRole) -> Result<ResolvedPreset, TaskError> {
        self.resolve_for_scope(task, role.into())
    }

    pub(crate) fn resolve_for_scope(&self, task: &Task, scope: ExtensionScope) -> Result<ResolvedPreset, TaskError> {
        self.resolve_preset(task, scope, true)
    }

    fn resolve_preset(&self, task: &Task, scope: ExtensionScope, send_initial_message: bool) -> Result<ResolvedPreset, TaskError> {
        task.harness.require_herdr()?;
        let trigger = self.resolve_trigger_for_launch(task, send_initial_message)?;
        Ok(ResolvedPreset { role: scope.role, env: self.resolve_env(task.harness, scope)?, trigger })
    }

    pub(crate) fn resolve_trigger_for_launch(&self, task: &Task, send_initial_message: bool) -> Result<ResolvedTriggerConfig, TaskError> {
        let skill = task.trigger.skill.as_deref().filter(|_| send_initial_message);
        self.validate_selection(task.harness, &task.trigger.model, &task.trigger.thinking, skill)?;
        Ok(ResolvedTriggerConfig {
            provider_model: self.models.iter()
                .find(|v| v.id == task.trigger.model)
                .and_then(|v| v.provider_model.clone()),
            thinking: (task.trigger.thinking != "default").then(|| task.trigger.thinking.clone()),
            native_skill: skill.and_then(|id| self.skills.iter().find(|v| v.id == id))
                .map(|v| v.native_name.clone()),
        })
    }

    pub(crate) fn connect_bot(&self, harness: Harness) -> Result<&ExtensionOption, TaskError> {
        self.extensions.iter().find(|extension| extension.harness == harness && extension.is_connect_bot())
            .ok_or_else(|| TaskError::Metadata(format!("缺少 {} 的必需 connect-bot 固定扩展。", harness.label())))
    }

    /// Resolve only the current session environment. Trigger choices may have
    /// become invalid since the Task was saved and are deliberately not consulted.
    fn resolve_env(&self, harness: Harness, scope: ExtensionScope) -> Result<ResolvedEnvConfig, TaskError> {
        self.connect_bot(harness)?;
        for id in scope.required_ids(harness) {
            if !self.extensions.iter().any(|extension| extension.id == id) {
                return Err(TaskError::Metadata(format!("当前目录缺少必需的固定扩展「{id}」。")));
            }
        }
        Ok(ResolvedEnvConfig {
            suite_args: Vec::new(),
            extensions: self.extensions.iter().filter(|extension| {
                extension.applies_to(harness, scope) && extension.kind == ExtensionKind::Fixed
            }).cloned().collect(),
        })
    }
}

/// A creation snapshot keeps launch-only actions separate from session resources.
/// The persisted Task and HTTP representation do not change format.
#[derive(Clone, Deserialize, Serialize)]
pub struct ResolvedPreset {
    pub(crate) role: ExecutionRole,
    pub trigger: ResolvedTriggerConfig,
    pub env: ResolvedEnvConfig,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct ResolvedTriggerConfig {
    pub provider_model: Option<String>,
    pub thinking: Option<String>,
    pub native_skill: Option<String>,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct ResolvedEnvConfig {
    pub extensions: Vec<ExtensionOption>,
    pub suite_args: Vec<String>,
}

impl ResolvedEnvConfig {
    pub(crate) fn has_business_tools(&self) -> bool {
        self.extensions.iter().any(|extension| extension.capability().is_some())
    }

    /// Inspect this creation's extension files or directory roots for readability.
    /// Directory discovery and package interpretation remain owned by the target harness.
    /// Never import, execute, or probe extension services.
    /// A successful check is not a promise that files cannot change before the harness loads them.
    pub fn check_entrypoints(&self) -> Result<(), String> {
        for extension in &self.extensions {
            extension.check_entrypoint()?;
        }
        Ok(())
    }
}

impl ExtensionOption {
    pub(crate) fn is_connect_bot(&self) -> bool {
        matches!((self.harness, self.id.as_str()), (Harness::Omp, "omp-connect-bot") | (Harness::Pi, "pi-connect-bot"))
    }

    fn capability(&self) -> Option<(Harness, FixedCapability)> {
        FIXED_CAPABILITIES.into_iter().find_map(|(capability, omp, pi)| {
            if self.id == omp { Some((Harness::Omp, capability)) }
            else if self.id == pi { Some((Harness::Pi, capability)) }
            else { None }
        })
    }

    pub(crate) fn applies_to(&self, harness: Harness, scope: ExtensionScope) -> bool {
        self.harness == harness && self.capability().is_none_or(|(_, capability)| capability.enabled(scope))
    }

    /// Check availability only; the harness remains responsible for loading.
    pub fn check_entrypoint(&self) -> Result<(), String> {
        use std::io::Read;
        let extension = self;
        let check = || -> Result<(), String> {
                if let Some(reason) = &extension.entrypoint_error {
                    return Err(reason.clone());
                }
                if extension.entrypoint.as_os_str().is_empty() {
                    return Err("入口映射缺失".into());
                }
                if fs::metadata(&extension.entrypoint).is_ok_and(|metadata| metadata.is_dir()) {
                    let mut entries = fs::read_dir(&extension.entrypoint)
                        .map_err(|error| format!("入口目录无法读取：{error}"))?;
                    entries
                        .next()
                        .transpose()
                        .map_err(|error| format!("入口目录无法读取：{error}"))?;
                    return Ok(());
                }
                let mut file = fs::File::open(&extension.entrypoint).map_err(|error| {
                    if error.kind() == std::io::ErrorKind::NotFound {
                        format!("入口不存在：{error}")
                    } else {
                        format!("入口无法读取：{error}")
                    }
                })?;
                let metadata = file
                    .metadata()
                    .map_err(|error| format!("无法检查文件类型：{error}"))?;
                if !metadata.is_file() {
                    return Err("入口不是文件".into());
                }
                file.read(&mut [0u8; 1])
                    .map_err(|error| format!("入口无法读取：{error}"))?;
                Ok(())
            };
            check().map_err(|reason| {
                format!(
                    "扩展「{}」（{}）入口 {}：{reason}。",
                    extension.label,
                    extension.id,
                    extension.entrypoint.display()
                )
            })
    }
}
