//! Read-only launch validation shared by previews and actual Run startup.
use crate::{files::FileAccess, tasks::{Agent, TaskType}};
use crate::scheduler::{DirectoryError, object_array, with_definitions};
use crate::scheduler::bots::{BotCatalog, read_bots};
use crate::scheduler::maps::{WorkflowMap, InputRule, MapFileInput, ResolvedFile, check_child_interface, parse_map, read_map};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};


/// Reject links, reparse points and streams; the file need not be in a zone.
pub(super) fn check_input_path(path: &str) -> Result<(), String> {
    let file = Path::new(path);
    if !file.is_absolute() { return Err("文件输入必须是绝对地址".into()); }
    let parent = file.parent().and_then(Path::to_str).ok_or("文件输入缺少有效父目录")?;
    let name = file.file_name().and_then(|name| name.to_str()).ok_or("文件输入缺少有效文件名")?;
    crate::zones::browse::checked_file(parent, name).map(drop).map_err(|error| error.message())
}

/// Check readability without reading bytes or retaining a handle.
pub(crate) fn check_input_file(path: &str) -> Result<(), String> {
    check_input_path(path)?;
    std::fs::File::open(path).map(drop).map_err(|error| format!("文件 {path} 不可读：{error}"))
}

/// User-selected launch options. Missing values are allowed until validation.
#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct RunPreflightRequest {
    #[serde(default)]
    pub manager_task_id: String,
    #[serde(default)]
    pub zone: String,
    #[serde(default)]
    pub user_input: String,
    #[serde(default, deserialize_with = "object_array")]
    pub file_inputs: Vec<ResolvedFile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub github_exploration: Option<GitHubExploration>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct GitHubExploration {
    #[serde(default)]
    pub github_url: String,
    #[serde(default)]
    pub parent_directory: String,
}

impl GitHubExploration {
    pub(super) const CLONE: &'static str = "clone_request";
    pub(crate) const FIELDS: [&'static str; 2] = ["github_url", "parent_directory"];
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RunPreflight {
    pub workspace_name: String,
    #[serde(skip)]
    pub naming: super::RunNaming,
    #[serde(skip)]
    pub(crate) map: WorkflowMap,
    #[serde(skip)]
    pub zone_bindings: BTreeMap<String, String>,
    #[serde(skip)]
    pub(crate) map_source: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PreflightIssue {
    code: &'static str,
    target: &'static str,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    node_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bot_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    task_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    input_id: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    call_chain: Vec<String>,
}

impl PreflightIssue {
    fn new(code: &'static str, target: &'static str, message: impl Into<String>) -> Self {
        Self { code, target, message: message.into(), node_id: None, bot_id: None, task_id: None, input_id: None, call_chain: Vec::new() }
    }
}

pub(crate) struct PreflightFailure(Vec<PreflightIssue>);
impl PreflightFailure {
    pub(super) fn one(code: &'static str, target: &'static str, message: String) -> Self {
        Self(vec![PreflightIssue::new(code, target, message)])
    }

    pub(super) fn map(code: &'static str, message: String) -> Self {
        Self::one(code, "map", message)
    }

    fn directory(error: DirectoryError) -> Self {
        Self::map(error.code, error.message)
    }

    pub(crate) fn message(&self) -> String {
        self.0.iter().map(|issue| issue.message.as_str()).collect::<Vec<_>>().join("；")
    }

    pub(crate) fn has_code(&self, code: &str) -> bool {
        self.0.iter().any(|issue| issue.code == code)
    }
}
impl PreflightFailure {
    pub(crate) fn into_payload(self) -> serde_json::Value {
        serde_json::json!({
            "code": "run-preflight-rejected", "message": "启动预检未通过；请返回对应原配置修正后重新校验。",
            "issues": self.0,
        })
    }
}

pub(super) fn native_preset(state: &crate::AppState, task: &crate::tasks::Task, scope: crate::tasks::catalog::ExtensionScope) -> Result<crate::tasks::catalog::ResolvedPreset, PreflightFailure> {
    let task_issue = |error: crate::tasks::TaskError| PreflightFailure::one(error.code(), "manager", error.message());
    task.agent.require_herdr().map_err(task_issue)?;
    let mut preset = state.tasks.catalog().and_then(|catalog| catalog.resolve_for_scope(task, scope)).map_err(task_issue)?;
    crate::herdr::native_status::select_host(&state.herdr, &mut preset.env);
    preset.env.check_entrypoints().map_err(|message| PreflightFailure::one("extension-entrypoint-invalid", "manager", message))?;
    state.tasks.validate_environment(task).map_err(task_issue)?;
    Ok(preset)
}

fn check_role(tasks: &[crate::tasks::Task], id: &str, role: TaskType, durable: bool, target: &'static str) -> Option<PreflightIssue> {
    let role_name = if role == TaskType::Manager { "manager" } else { "normal" };
    let mut issue = match tasks.iter().find(|task| task.id == id) {
        None => PreflightIssue::new("task-missing", target, format!("Task {id} 不存在；请在 task 入口配置并修正引用。")),
        Some(task) if task.task_type != role => PreflightIssue::new("task-role-invalid", target, format!("Task {id} 必须是 {role_name} 类型；请回到此 Task 修正。")),
        Some(task) if (task.agent == Agent::PiDurable) != durable => PreflightIssue::new("manager-runtime-incompatible", target,
            format!("Task {id} 的 agent {} 与此 Map 调用位置不兼容。", task.agent.label())),
        Some(_) => return None,
    };
    issue.task_id = Some(id.to_owned());
    Some(issue)
}

fn check_zone<'a>(zones: &'a [crate::zones::RegisteredZone], requested: &str, target: &'static str) -> Result<&'a str, PreflightIssue> {
    if requested.trim().is_empty() {
        return Err(PreflightIssue::new("zone-required", target, "请选择或填写已登记的 zone ID；请回到 zone 登记或 node 定义修正。"));
    }
    let root = zones.iter().find(|zone| zone.id == requested).map(|zone| zone.path.as_str())
        .ok_or_else(|| PreflightIssue::new("zone-not-registered", target, format!("zone ID {requested} 未在本机绑定；请在 zone 登记中绑定目录。旧 Map 路径请先显式迁移。")))?;
    crate::zones::browse::checked_root(root).map_err(|error| PreflightIssue::new(error.code(), target, error.message()))?;
    Ok(root)
}

fn check_node_zones(zones: &[crate::zones::RegisteredZone], node: &crate::scheduler::maps::MapNode, manager_zone: Option<&str>, issues: &mut Vec<PreflightIssue>) {
    if let Some(zone) = node.zone.fixed() {
        if let Err(issue) = check_zone(zones, zone, "node") { issues.push(issue); }
    }
    for rule in &node.input_rule {
        if let InputRule::File { zone_id, .. } = rule {
            if let Some(zone) = zone_id.as_deref().or(manager_zone) {
                if let Err(issue) = check_zone(zones, zone, "file") { issues.push(issue); }
            }
        }
    }
}

fn check_map_calls(
    state: &crate::AppState, access: &FileAccess, directory: &Path, map: &WorkflowMap, bots: &BotCatalog,
    tasks: &[crate::tasks::Task], zones: &[crate::zones::RegisteredZone],
    manager_zone: Option<&str>, durable: bool, path: &mut Vec<String>, issues: &mut Vec<PreflightIssue>,
) {
    for (id, node) in &map.nodes {
        let node = &node.0;
        let first_issue = issues.len();
        if id.is_empty() {
            issues.push(PreflightIssue::new("node-invalid", "node", "node ID 不能为空。"));
        }
        if node.end_node && bots.bots.iter().find(|bot| bot.id == node.bot_id).is_some_and(|bot| bot.script.is_some() || bot.map_file.is_some() || bot.task_id.is_none() || node.manager_task_id.is_some()) {
            issues.push(PreflightIssue::new("end-node-target-invalid", "node", "end_node 仅允许普通 Task Bot。"));
        }
        match bots.bots.iter().find(|bot| bot.id == node.bot_id) {
            None => {
                let reason = bots.problems.iter().find(|problem| problem.bot_id.as_deref() == Some(node.bot_id.as_str()))
                    .map_or("共享 Bot 缺失或无效；请修正引用或文件。", |problem| problem.message.as_str());
                issues.push(PreflightIssue::new("bot-missing", "node", format!("node {id} 的 Bot {}：{reason}", node.bot_id)));
            }
            Some(bot) if bot.script.is_some() => {
                if let Err(error) = super::scripts::validate_binding(state, bot.script.as_deref().expect("script binding")) {
                    issues.push(PreflightIssue::new("script-invalid", "bot", error));
                }
                if node.manager_task_id.is_some() || !node.auto_approved || node.auto_close {
                    issues.push(PreflightIssue::new("script-policy-invalid", "node", "脚本节点仅允许 auto_approved:true、auto_close:false，且无 manager_task_id。"));
                }
            }
            Some(bot) => match (&bot.task_id, &bot.map_file) {
                (Some(task), None) => {
                    if task.trim().is_empty() {
                        issues.push(PreflightIssue::new("bot-task-required", "bot", format!("Bot {} 尚未绑定 Task 或 Map 执行目标。", bot.id)));
                    } else {
                        issues.extend(check_role(tasks, task, TaskType::Normal, false, "task"));
                    }
                    if node.manager_task_id.is_some() {
                        issues.push(PreflightIssue::new("node-manager-unexpected", "node", "普通 Task 型 node 不能指定 manager_task_id。"));
                    }
                }
                (None, Some(target)) => {
                    match node.manager_task_id.as_deref().filter(|id| !id.trim().is_empty()) {
                        Some(manager) => issues.extend(check_role(tasks, manager, TaskType::Manager, durable, "manager")),
                        None => issues.push(PreflightIssue::new("node-manager-required", "node", "Map 型 node 必须指定 manager_task_id。")),
                    }
                    if path.contains(target) {
                        let mut issue = PreflightIssue::new("map-call-cycle", "map", format!("Map 调用循环：{} → {target}", path.join(" → ")));
                        issue.call_chain = path.iter().cloned().chain(std::iter::once(target.clone())).collect();
                        issues.push(issue);
                    } else {
                        match read_map(access, directory, target) {
                            Ok(child) if child.nodes.is_empty() => issues.push(PreflightIssue::new("map-empty", "map", format!("目标 Map {target} 为空，不能启动。"))),
                            Ok(child) => {
                                if let Err(error) = check_child_interface(&child, target, &node.input_rule, &node.output_rule) {
                                    issues.push(PreflightIssue::new(error.code, "node", error.message));
                                }
                                path.push(target.clone());
                                check_map_calls(state, access, directory, &child, bots, tasks, zones, node.zone.fixed(), durable, path, issues);
                                path.pop();
                            }
                            Err(error) => issues.push(PreflightIssue::new(error.code, "map", format!("目标 Map {target} 无法读取：{}", error.message))),
                        }
                    }
                }
                _ => issues.push(PreflightIssue::new("bot-task-required", "bot", format!("Bot {} 尚未绑定唯一的 Task 或 Map 执行目标。", bot.id))),
            },
        }
        check_node_zones(zones, node, manager_zone, issues);
        for issue in &mut issues[first_issue..] {
            if issue.node_id.is_none() {
                issue.node_id = Some(id.clone());
                issue.bot_id = Some(node.bot_id.clone());
                if issue.call_chain.is_empty() { issue.call_chain = path.clone(); }
            }
        }
    }
}

fn input_issues(map_name: &str, declarations: &[MapFileInput], files: &[ResolvedFile], require_complete: bool) -> Vec<PreflightIssue> {
    let mut issues = Vec::new();
    let mut provided = std::collections::BTreeSet::new();
    for binding in files {
        let failure = if !provided.insert(&binding.id) {
            Some(("run-input-duplicate", format!("Run 文件输入 ID 重复：{}", binding.id)))
        } else if !declarations.iter().any(|declaration| declaration.id == binding.id) {
            Some(("run-input-undeclared", format!("Map {map_name} 未声明文件输入：{}", binding.id)))
        } else if let Err(error) = check_input_file(&binding.path) {
            Some(("run-input-unreadable", format!("Run 文件输入 {}：{error}", binding.id)))
        } else { None };
        if let Some((code, message)) = failure {
            let mut issue = PreflightIssue::new(code, "run-input", message);
            issue.input_id = Some(binding.id.clone());
            issues.push(issue);
        }
    }
    if require_complete {
        for declaration in declarations {
            if declaration.required && !provided.contains(&declaration.id) {
                let mut issue = PreflightIssue::new("run-input-required", "run-input", format!("Map {map_name} 缺少必需文件输入：{}", declaration.id));
                issue.input_id = Some(declaration.id.clone());
                issues.push(issue);
            }
        }
    }
    issues
}

pub(crate) fn check_prepared_inputs(map: &WorkflowMap, name: &str, files: &[ResolvedFile], confirmed: bool) -> Option<String> {
    let issues = input_issues(name, map.input_files(), files, confirmed);
    (!issues.is_empty()).then(|| PreflightFailure(issues).message())
}

pub(super) fn check_required_inputs(map: &WorkflowMap, files: &[ResolvedFile]) -> Option<String> {
    for declared in map.input_files().iter().filter(|declared| declared.required) {
        let Some(binding) = files.iter().find(|file| file.id == declared.id) else {
            return Some(format!("缺少必需文件输入：{}", declared.id));
        };
        if let Err(error) = check_input_file(&binding.path) {
            return Some(format!("必需文件输入 {}：{error}", declared.id));
        }
    }
    None
}

fn github_material_issues(declarations: &[MapFileInput], input: &RunPreflightRequest) -> Vec<PreflightIssue> {
    let Some(github) = input.github_exploration.as_ref() else { return Vec::new() };
    let mut issues = Vec::new();
    for (id, value) in [
        ("github_url", &github.github_url),
        ("parent_directory", &github.parent_directory),
    ] {
        if value.trim().is_empty() {
            let mut issue = PreflightIssue::new("github-clone-pair-required", "run-input", "GitHub 仓库链接和克隆父目录都必须填写。");
            issue.input_id = Some(id.into());
            issues.push(issue);
        }
    }
    let id = GitHubExploration::CLONE;
    if !declarations.iter().any(|binding| binding.id == id) {
        issues.push(PreflightIssue::new("run-input-undeclared", "map", format!("Map 未声明表单生成的文件输入：{id}")));
    } else if input.file_inputs.iter().any(|binding| binding.id == id) {
        issues.push(PreflightIssue::new("run-input-duplicate", "map", format!("文件输入 {id} 只能由 GitHub 探索表单生成。")));
    }
    issues
}

pub(super) async fn read_source(state: &crate::AppState, name: &str) -> Result<Vec<u8>, PreflightFailure> {
    let directory = state.map_directory.clone();
    let name = name.to_owned();
    tokio::task::spawn_blocking(move || with_definitions(
        std::slice::from_ref(&directory), "map-read-failed",
        |access| crate::scheduler::maps::read_map_bytes(access, &directory, &name),
    )).await.map_err(|error| PreflightFailure::map("definition-read-failed", error.to_string()))?
        .map_err(PreflightFailure::directory)
}

pub(super) enum DefinitionRoot<'a> {
    Shared(&'a str),
    Copy { source_name: &'a str },
}

/// Inspect the provided root bytes and current references. This does not assemble
/// an environment, allocate execution state, or rewrite any launch options.
pub(super) async fn check_source(state: &crate::AppState, root: DefinitionRoot<'_>, map_source: String, input: &RunPreflightRequest, durable: bool) -> Result<RunPreflight, PreflightFailure> {
    let (map_name, mut path) = match root {
        DefinitionRoot::Shared(name) => (name, vec![name.to_owned()]),
        DefinitionRoot::Copy { source_name } => (source_name, Vec::new()),
    };
    let map = parse_map(&map_source).map_err(PreflightFailure::directory)?;
    if map.nodes.is_empty() {
        return Err(PreflightFailure(vec![PreflightIssue::new("map-empty", "map", "空 Map 不能启动；请返回 Map 新增 node。")]));
    }
    let tasks = state.tasks.list().await.map_err(|error| PreflightFailure(vec![PreflightIssue::new(error.code(), "task", error.message())]))?;
    let zones = state.zones.list().await.map_err(|error| PreflightFailure(vec![PreflightIssue::new(error.code(), "zone", error.message())]))?;
    let mut issues = github_material_issues(map.input_files(), input);
    issues.extend(input_issues(map_name, map.input_files(), &input.file_inputs, false));
    if let Some(issue) = check_role(&tasks, &input.manager_task_id, TaskType::Manager, durable, "manager") { issues.push(issue); }
    let manager_zone = match check_zone(&zones, &input.zone, "manager") {
        Ok(zone) => Some(zone),
        Err(issue) => { issues.push(issue); None },
    };
    if durable && crate::pi_durable::native_map_runtime(state) {
        for (id, node) in &map.nodes {
            let first_issue = issues.len();
            if id.is_empty() { issues.push(PreflightIssue::new("node-invalid", "node", "node ID 不能为空。")); }
            check_node_zones(&zones, &node.0, Some(&input.zone), &mut issues);
            for issue in &mut issues[first_issue..] {
                issue.node_id = Some(id.clone());
                issue.bot_id = Some(node.0.bot_id.clone());
            }
        }
    } else {
        with_definitions(&[state.map_directory.clone(), state.bot_directory.clone()], "map-read-failed", |access| {
            let bots = read_bots(access, &state.bot_directory)?;
            check_map_calls(state, access, &state.map_directory, &map, &bots, &tasks, &zones, Some(&input.zone), durable, &mut path, &mut issues);
            Ok(())
        }).map_err(PreflightFailure::directory)?;
    }
    if !issues.is_empty() { return Err(PreflightFailure(issues)); }
    let zone = manager_zone.expect("valid manager zone when no issues");
    let workspace_name = if durable { String::new() } else { crate::herdr::placement::root_map_workspace_name(zone).unwrap_or_default() };
    if !durable && workspace_name.is_empty() {
        return Err(PreflightFailure(vec![PreflightIssue::new("workspace-name-unavailable", "manager", "管理者 zone 没有可推导的目录名称；请选择有目录名的 zone。")]));
    }
    // Reading the field is intentional: it is accepted verbatim, with no input
    // quality gate or rewriting into node.input / Task.prompt.
    let _ = &input.user_input;
    let mut zone_bindings = BTreeMap::new();
    zone_bindings.insert(input.zone.clone(), zone.to_owned());
    for node in map.nodes.values() {
        for id in node.0.zone.fixed().into_iter().chain(node.0.input_rule.iter().filter_map(|rule| match rule {
            InputRule::File { zone_id: Some(id), .. } => Some(id.as_str()), _ => None,
        })) {
            let path = zones.iter().find(|zone| zone.id == id).expect("preflight checked binding").path.clone();
            zone_bindings.insert(id.to_owned(), path);
        }
    }
    let naming = super::RunNaming {
        map_path: vec![map.title.clone()],
        node_titles: map.nodes.iter().map(|(id, node)| (id.clone(), node.0.title.clone())).collect(),
    };
    Ok(RunPreflight { workspace_name, naming, map, zone_bindings, map_source })
}
