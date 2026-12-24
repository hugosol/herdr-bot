//! Suite identity comes from the directory. Native documents are launch inputs,
//! not part of the Task catalog or the editable suite.json document.
mod assembly;
mod pi;
mod mcp_paths;
mod package;
#[cfg(test)]
mod tests;

use std::{collections::{BTreeMap, HashSet}, path::PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{AppState, files::{FileAccess, FileStore}, tasks::{Harness, TaskError}};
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
    fn harness(&self) -> Harness {
        match self { Self::Omp { .. } => Harness::Omp, Self::Pi { .. } => Harness::Pi }
    }
}

impl Suite {
    fn id(&self) -> &str { &self.id }
    fn harness(&self) -> Harness { self.definition.harness() }
    fn skills(&self) -> &[String] {
        match &self.definition { Definition::Omp { skills, .. } | Definition::Pi { skills, .. } => skills }
    }
    fn extensions(&self) -> &[String] {
        match &self.definition { Definition::Omp { extensions, .. } | Definition::Pi { extensions, .. } => extensions }
    }
    fn require_harness(&self, harness: Harness) -> Result<(), TaskError> {
        if self.harness() != harness {
            return Err(TaskError::InvalidSuite(format!("Suite「{}」不适用于 {}；请明确重选或取消选择。", self.id, harness.label())));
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
        if name.contains("${environment.") { return Err(SuiteError::invalid("suite.json 的名称不支持环境依赖引用。")); }
        validate_entries("skills", self.skills())?;
        validate_entries("extensions", self.extensions())
    }
}

fn validate_entries(name: &str, entries: &[String]) -> Result<(), SuiteError> {
    if entries.iter().any(|entry| entry.contains("${environment.")) {
        return Err(SuiteError::invalid(format!("suite.json 的 {name} 不支持环境依赖引用。")));
    }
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

    pub(crate) fn resolve_selection(&self, access: &FileAccess, id: Option<&str>, harness: Harness) -> Result<Option<Suite>, TaskError> {
        let Some(id) = id else { return Ok(None) };
        let suite = self.load(access, id).map_err(|error| TaskError::InvalidSuite(format!("Suite「{id}」：{}", error.message)))?;
        suite.require_harness(harness)?;
        Ok(Some(suite))
    }

    pub fn list(&self) -> Result<Vec<Suite>, SuiteError> {
        Self::catalog(&self.directory).map(|(suites, _)| suites)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Inspection { References, Resources, Standalone }

pub(crate) fn environment_suites(directory: &std::path::Path, roots: &crate::paths::Roots, check: bool) -> Vec<crate::environment::SuiteStatus> {
    use crate::environment::{State, SuiteStatus};

    // Directory-level discovery errors belong to the setup manifest scan.
    let Ok((suites, broken)) = Suites::catalog(&directory.to_path_buf()) else { return Vec::new(); };
    let mut statuses = Vec::with_capacity(suites.len() + broken.len());
    for suite in suites {
        let harness = match suite.definition {
            Definition::Omp { .. } => "core.omp",
            Definition::Pi { .. } => "core.pi",
        };
        let mut keys = std::collections::BTreeSet::from([harness]);
        for document in suite.documents() {
            keys.extend(document.fields().filter_map(|field| field.environment));
        }
        let dependencies = keys.into_iter().map(str::to_owned).collect();
        let issues = suite.warnings(directory, roots, if check { Inspection::Resources } else { Inspection::References });
        let (Definition::Omp { name, .. } | Definition::Pi { name, .. }) = suite.definition;
        statuses.push(SuiteStatus { id: suite.id, name, dependencies, issues, state: State::Unchecked });
    }
    for BrokenSuite { id, message } in broken {
        statuses.push(SuiteStatus {
            name: id.clone(), id, dependencies: Vec::new(), issues: vec![message], state: State::Unchecked,
        });
    }
    statuses
}

#[derive(Serialize)]
struct BrokenSuite { id: String, message: String }

#[derive(Serialize)]
struct NativeNames {
    #[serde(skip_serializing_if = "Vec::is_empty")] mcp: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")] lsp: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")] dap: Vec<String>,
}

impl Native {
    const MCP_GROUP: &str = "mcpServers";
    const LSP_GROUP: &str = "servers";
    const DAP_GROUP: &str = "adapters";

    // Only the list response can discard the validated settings and move out their keys.
    fn take_names(&mut self) -> Option<NativeNames> {
        fn keys(document: Option<Value>, group: &str) -> Vec<String> {
            let Some(mut document) = document else { return Vec::new() };
            let Value::Object(entries) = document[group].take() else { unreachable!() };
            entries.into_iter().map(|(name, _)| name).collect()
        }
        let mcp = keys(self.mcp.take(), Self::MCP_GROUP);
        let lsp = keys(self.lsp.take(), Self::LSP_GROUP);
        let dap = keys(self.dap.take(), Self::DAP_GROUP);
        if mcp.is_empty() && lsp.is_empty() && dap.is_empty() { return None; }
        Some(NativeNames { mcp, lsp, dap })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SuiteList {
    suites: Vec<Suite>,
    errors: Vec<BrokenSuite>,
    fixed_extensions: Vec<crate::tasks::catalog::FixedExtensionOption>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    native_names: BTreeMap<String, NativeNames>,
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
    let (mut suites, errors) = Suites::catalog(&state.suites.directory)?;
    let native_names = suites.iter_mut().filter_map(|suite| {
        let names = suite.native.take_names()?;
        Some((suite.id.clone(), names))
    }).collect();
    Ok(SuiteList { suites, errors, fixed_extensions, native_names })
}
