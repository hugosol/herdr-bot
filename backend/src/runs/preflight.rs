//! Read-only launch validation shared by previews and actual Run startup.
use crate::{
    scheduler::{DirectoryError, maps::{self, InputMode, ResolvedFile, VariableDefault, WorkflowMap, check::{self, Issue}}, object_array, with_definitions},
    tasks::{Harness, Task, TaskType},
};
use serde::{Deserialize, Serialize};
use std::{collections::{BTreeMap, BTreeSet, HashMap}, path::Path};

/// Reject links, reparse points and streams; the file need not be in a dock.
pub(crate) fn check_input_path(path: &str) -> Result<(), String> {
    let file = Path::new(path);
    if !file.is_absolute() { return Err("文件输入必须是绝对地址".into()); }
    let parent = file.parent().and_then(Path::to_str).ok_or("文件输入缺少有效父目录")?;
    let name = file.file_name().and_then(|name| name.to_str()).ok_or("文件输入缺少有效文件名")?;
    crate::docks::browse::checked_file(parent, name).map(drop).map_err(|error| error.message())
}

/// Check readability without reading bytes or retaining a handle.
pub(crate) fn check_input_file(path: &str) -> Result<(), String> {
    check_input_path(path)?;
    std::fs::File::open(path).map(drop).map_err(|error| format!("文件 {path} 不可读：{error}"))
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct RunPreflightRequest {
    #[serde(default)]
    pub manager_task_id: String,
    #[serde(default)]
    pub dock: String,
    #[serde(default)]
    pub user_input: String,
    #[serde(default, deserialize_with = "object_array")]
    pub file_inputs: Vec<ResolvedFile>,
    #[serde(default, deserialize_with = "maps::named_map")]
    pub parameters: BTreeMap<String, String>,
}

pub(crate) struct RunPreflight {
    pub naming: super::RunNaming,
    pub map: WorkflowMap,
    pub dock_bindings: BTreeMap<String, String>,
    pub map_source: String,
}

#[derive(Serialize)]
#[serde(transparent)]
pub(crate) struct PreflightFailure(Vec<Issue>);
impl PreflightFailure {
    pub(super) fn one(code: &'static str, target: &'static str, message: String) -> Self {
        Self(vec![Issue::launch(code, target, message)])
    }

    pub(crate) fn source(name: &str, error: DirectoryError) -> Self {
        Self(check::invalid_source(name, error).issues)
    }

    pub(super) fn unreadable(name: &str, message: String) -> Self {
        Self::source(name, DirectoryError { code: "map-read-failed", message })
    }

    pub(crate) fn message(&self) -> String {
        self.0.iter().map(|issue| issue.message.as_str()).collect::<Vec<_>>().join("；")
    }

    pub(crate) fn has_code(&self, code: &str) -> bool {
        self.0.iter().any(|issue| issue.code == code)
    }

    pub(crate) fn into_payload(self) -> serde_json::Value {
        serde_json::json!({
            "code": "run-preflight-rejected", "message": "启动预检未通过；请返回对应原配置修正后重新校验。",
            "issues": self.0,
        })
    }
}

// Check each registered root once, but diagnose every reference to a bad root.
struct DockChecks<'a> {
    registered: &'a [crate::docks::RegisteredDock],
    roots: BTreeMap<&'a str, Result<&'a str, crate::docks::browse::BrowseError>>,
}

impl<'a> DockChecks<'a> {
    fn check(&mut self, requested: &str, target: &'static str) -> Result<&'a str, Issue> {
        if requested.trim().is_empty() {
            return Err(Issue::launch("dock-required", target, "请选择或填写已登记的 Dock ID；请回到 Dock 登记或 node 定义修正。"));
        }
        if !self.roots.contains_key(requested) {
            let dock = self.registered.iter().find(|dock| dock.id == requested)
                .ok_or_else(|| Issue::launch("dock-not-registered", target, format!("Dock ID {requested} 未在本机绑定；请在 Dock 登记中绑定目录。")))?;
            self.roots.insert(&dock.id, crate::docks::browse::checked_root(&dock.path).map(|_| dock.path.as_str()));
        }
        self.roots[requested].as_ref().copied().map_err(|error| Issue::launch(error.code(), target, error.message()))
    }
}

fn input_issue(id: &str, code: &'static str, message: String) -> Issue {
    let mut issue = Issue::launch(code, "run-input", message);
    issue.input_id = Some(id.to_owned());
    issue
}

fn check_inputs(
    map: &WorkflowMap, input: &RunPreflightRequest, files: &[super::launch::Binding],
    docks: &mut DockChecks<'_>, issues: &mut Vec<Issue>,
) {
    let mut supplied = BTreeSet::new();
    let mut identities = HashMap::new();
    let mut check_file = |variable: &str, source: String, path: &str| -> Result<(), Issue> {
        let identity = crate::pi_durable::native::file_identity(path)
            .map_err(|error| Issue::launch("file-unreadable", "run-input", format!("{source} 的文件 {path} 不可读：{error}")))?;
        if let Some((other, origin)) = identities.get(&identity) {
            return Err(Issue::launch("file-binding-conflict", "run-input",
                format!("变量 {variable}（{source}）与 {other}（{origin}）指向同一文件：{path}。")));
        }
        identities.insert(identity, (variable.to_owned(), source));
        Ok(())
    };
    let text = input.parameters.keys().map(|id| (id, None));
    for (id, path) in text.chain(files.iter().map(|file| (&file.id, Some(file.path.as_str())))) {
        let Some(declaration) = map.inputs.get(id) else {
            issues.push(input_issue(id, "input-undeclared", format!("Map 未声明公开输入 {id}。")));
            continue;
        };
        let variable = declaration.variable.as_str();
        if !supplied.insert(variable) {
            issues.push(input_issue(id, "input-already-bound", format!("公开输入 {id} 重复提交。")));
            continue;
        }
        match (&declaration.mode, path) {
            (InputMode::Text, None) => {}
            (InputMode::File, Some(path)) => {
                if let Err(mut issue) = check_file(variable, format!("公开输入 {id}"), path) {
                    issue.input_id = Some(id.clone());
                    issue.variable_id = Some(variable.to_owned());
                    issues.push(issue);
                }
            }
            _ => issues.push(input_issue(id, "run-input-invalid", format!("公开输入 {id} 的提交方式与声明的 mode 不符。"))),
        }
    }
    for variable in &map.variables {
        let Some(VariableDefault::File { dock_id, path }) = &variable.default else { continue };
        if supplied.contains(variable.id.as_str()) { continue; }
        let dock = dock_id.as_deref().unwrap_or(&input.dock);
        let result = docks.check(dock, "file").and_then(|root| {
            let resolved = crate::docks::browse::checked_file(root, path)
                .map_err(|error| Issue::launch("file-unreadable", "file", format!("变量 {} 的默认文件 {dock}/{path} 不可读：{}", variable.id, error.message())))?;
            check_file(&variable.id, format!("默认文件 {dock}/{path}"), &resolved)
        });
        if let Err(mut issue) = result {
            issue.variable_id = Some(variable.id.clone());
            issues.push(issue);
        }
    }
}

pub(super) async fn read_source(state: &crate::AppState, name: &str) -> Result<String, PreflightFailure> {
    let directory = state.map_directory.clone();
    let file = name.to_owned();
    tokio::task::spawn_blocking(move || with_definitions(
        std::slice::from_ref(&directory), "map-read-failed",
        |access| maps::read_map_source(access, &directory, &file),
    )).await.map_err(|error| PreflightFailure::unreadable(name, error.to_string()))?
        .map_err(|error| PreflightFailure::source(name, error))
}

/// Always inspect the selected bytes, including edits made to a prepared copy.
pub(super) async fn check_source(
    state: &crate::AppState, name: &str, map_source: String, input: &RunPreflightRequest,
    files: &[super::launch::Binding],
) -> Result<(RunPreflight, Task), PreflightFailure> {
    let (map, map_source) = {
        let state = state.clone();
        let file = name.to_owned();
        tokio::task::spawn_blocking(move || {
            let map = maps::parse_map(&map_source).map_err(|error| PreflightFailure::source(&file, error))?;
            let result = check::inspect(&state, &file, &map);
            if !result.valid { return Err(PreflightFailure(result.issues)); }
            Ok((map, map_source))
        }).await.map_err(|error| PreflightFailure::unreadable(name, error.to_string()))??
    };
    let manager_error = |error: crate::tasks::TaskError| PreflightFailure::one(error.code(), "manager", error.message());
    let tasks = state.tasks.snapshot().map_err(manager_error)?;
    let task = tasks.get(&input.manager_task_id).map_err(manager_error)?;
    let registered = state.docks.list().await.map_err(|error| PreflightFailure::one(error.code(), "dock", error.message()))?;
    let mut docks = DockChecks { registered: &registered, roots: BTreeMap::new() };
    let mut issues = Vec::new();
    if task.task_type != TaskType::Manager {
        let mut issue = Issue::launch("task-role-invalid", "manager", format!("Task {} 必须是 manager 类型；请回到此 Task 修正。", task.id));
        issue.task_id = Some(task.id.clone());
        issues.push(issue);
    }
    if task.harness != Harness::PiDurable {
        issues.push(Issue::launch("manager-runtime-incompatible", "manager", format!("Map 启动只支持 pi-durable manager Task；{} 已退役。", task.harness.label())));
    }
    if let Err(issue) = docks.check(&input.dock, "manager") { issues.push(issue); }
    for (id, node) in &map.nodes {
        if let Some(dock) = node.0.dock.fixed() && let Err(mut issue) = docks.check(dock, "node") {
            issue.node_id = Some(id.clone());
            issue.bot_id = Some(node.0.bot_id.clone());
            issues.push(issue);
        }
    }
    check_inputs(&map, input, files, &mut docks, &mut issues);
    if let Err((code, message)) = crate::pi_durable::check_map_runtime(state) {
        issues.push(Issue::launch(code, "manager", message));
    }
    if !issues.is_empty() { return Err(PreflightFailure(issues)); }
    let dock_bindings = docks.roots.into_iter()
        .map(|(id, path)| (id.to_owned(), path.expect("validated Dock").to_owned())).collect();
    let naming = super::RunNaming {
        map_path: vec![map.title.clone()],
        node_titles: map.nodes.iter().map(|(id, node)| (id.clone(), node.0.title.clone())).collect(),
    };
    Ok((RunPreflight { naming, map, dock_bindings, map_source }, task.clone()))
}
