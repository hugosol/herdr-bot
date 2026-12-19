//! Suite identity comes from the directory. Native documents are launch inputs,
//! not part of the Task catalog or the editable suite.json document.
mod assembly;
mod pi;
mod mcp_paths;
mod package;

use std::{collections::HashSet, path::PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{AppState, files::{FileAccess, FileStore}, tasks::{Agent, TaskError}};
pub use package::valid_id;
pub(crate) use package::Edit;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Codemode { On, Only }

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "harness", rename_all = "lowercase", deny_unknown_fields)]
pub enum Definition {
    Omp {
        name: String,
        #[serde(default)] skills: Vec<String>,
        #[serde(default)] extensions: Vec<String>,
    },
    Pi {
        name: String,
        #[serde(default)] skills: Vec<String>,
        #[serde(default)] extensions: Vec<String>,
        #[serde(default)] prompts: Vec<String>,
        codemode: Codemode,
    },
}

#[derive(Debug, Clone)]
struct Native {
    mcp: Option<Value>,
    lsp: Option<Value>,
    dap: Option<Value>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Suite {
    pub id: String,
    #[serde(flatten)]
    pub definition: Definition,
    #[serde(skip)]
    native: Native,
}

pub struct Suites {
    pub directory: PathBuf,
    pub generated_directory: PathBuf,
    files: FileStore,
}

#[derive(Debug)]
pub enum SuiteErrorKind { Invalid, Storage, NotFound, Conflict }

#[derive(Debug)]
pub struct SuiteError {
    pub kind: SuiteErrorKind,
    pub code: &'static str,
    pub message: String,
}

impl SuiteError {
    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self { kind: SuiteErrorKind::Invalid, code: "invalid-suite", message: message.into() }
    }
    fn storage(error: impl std::fmt::Display) -> Self {
        Self { kind: SuiteErrorKind::Storage, code: "suite-storage-failed", message: format!("Suite 文件操作失败：{error}") }
    }
    fn not_found() -> Self {
        Self { kind: SuiteErrorKind::NotFound, code: "suite-not-found", message: "目标 Suite 不存在，可能已被删除。".into() }
    }
    fn conflict(code: &'static str, message: impl Into<String>) -> Self {
        Self { kind: SuiteErrorKind::Conflict, code, message: message.into() }
    }
}

impl Definition {
    fn harness(&self) -> Agent {
        match self { Self::Omp { .. } => Agent::Omp, Self::Pi { .. } => Agent::Pi }
    }
}

impl Suite {
    fn id(&self) -> &str { &self.id }
    fn harness(&self) -> Agent { self.definition.harness() }
    fn skills(&self) -> &[String] {
        match &self.definition { Definition::Omp { skills, .. } | Definition::Pi { skills, .. } => skills }
    }
    fn extensions(&self) -> &[String] {
        match &self.definition { Definition::Omp { extensions, .. } | Definition::Pi { extensions, .. } => extensions }
    }
    fn require_harness(&self, agent: Agent) -> Result<(), TaskError> {
        if self.harness() != agent {
            return Err(TaskError::InvalidSuite(format!("Suite「{}」不适用于 {}；请明确重选或取消选择。", self.id, agent.label())));
        }
        Ok(())
    }
    fn validate(&self) -> Result<(), SuiteError> {
        let name = match &self.definition {
            Definition::Omp { name, .. } => name,
            Definition::Pi { name, prompts, .. } => {
                if self.native.lsp.is_some() || self.native.dap.is_some() {
                    return Err(SuiteError::invalid("Pi Suite 不支持 lsp.json 或 dap.json。"));
                }
                validate_entries("prompts", prompts)?;
                name
            }
        };
        if name.trim().is_empty() { return Err(SuiteError::invalid("suite.json 的名称不能为空。")); }
        validate_entries("skills", self.skills())?;
        validate_entries("extensions", self.extensions())
    }
}

fn validate_entries(name: &str, entries: &[String]) -> Result<(), SuiteError> {
    let mut seen = HashSet::new();
    if entries.iter().any(|value| value.trim().is_empty() || !seen.insert(value)) {
        return Err(SuiteError::invalid(format!("suite.json 的 {name} 声明不能包含空值或重复项。")));
    }
    Ok(())
}

impl Suites {
    pub fn new(directory: PathBuf, generated_directory: PathBuf) -> Self {
        Self { directory, generated_directory, files: FileStore::default() }
    }

    pub(crate) fn resolve_selection(&self, access: &FileAccess, id: Option<&str>, agent: Agent) -> Result<Option<Suite>, TaskError> {
        let Some(id) = id else { return Ok(None) };
        let suite = self.load(access, id).map_err(|error| TaskError::InvalidSuite(format!("Suite「{id}」：{}", error.message)))?;
        suite.require_harness(agent)?;
        Ok(Some(suite))
    }

    pub fn list(&self) -> Result<Vec<Suite>, SuiteError> {
        self.catalog().map(|(suites, _)| suites)
    }
}

#[derive(Serialize)]
struct BrokenSuite { id: String, message: String }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SuiteList {
    suites: Vec<Suite>,
    errors: Vec<BrokenSuite>,
    fixed_extensions: Vec<crate::tasks::catalog::FixedExtensionOption>,
}

pub(crate) enum CatalogAction<'a> {
    List,
    Save(Option<&'a str>, Edit),
    Delete { id: &'a str, revision: &'a str },
}

pub(crate) fn listing(state: &AppState, action: CatalogAction<'_>) -> Result<SuiteList, SuiteError> {
    let fixed_extensions = state.tasks.suite_extensions().map_err(|error| SuiteError {
        kind: SuiteErrorKind::Storage, code: error.code(), message: error.message(),
    })?;
    match action {
        CatalogAction::List => {},
        CatalogAction::Save(target, edit) => state.suites.save(target, edit)?,
        CatalogAction::Delete { id, revision } => state.suites.delete(id, revision, &state.tasks)?,
    }
    let (suites, errors) = state.suites.catalog()?;
    Ok(SuiteList { suites, errors, fixed_extensions })
}
