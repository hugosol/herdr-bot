//! Restore a selected native record with native and, when needed, business admission.
use super::{Error, history::{HistorySelection, LaunchOptions, LaunchOrigin, RecordSelector}, startup::RestoreEnvironment};
use serde_json::Value;
use serde_json::json;
use crate::{AppState, agent_host::HostError, tasks::{Task, TaskError}};
use std::{borrow::Cow, path::Path, sync::{Arc, Mutex}};

type SourceTask = Option<Result<Task, TaskError>>;

/// Each accepted native restore holds a permit; only business restores also conflict by Agent.
#[derive(Default)]
pub(crate) struct ResumeExecutions {
    pending: Mutex<Vec<Arc<PendingResume>>>,
}

struct PendingResume {
    selection: RecordSelector,
    business: bool,
}

struct ResumePermit {
    executions: Arc<ResumeExecutions>,
    pending: Arc<PendingResume>,
}

impl ResumeExecutions {
    fn try_qualify(self: &Arc<Self>, selection: RecordSelector, business: bool) -> Option<ResumePermit> {
        let mut pending = self.pending.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if pending.iter().any(|active| {
            let other = &active.selection;
            (other.harness == selection.harness && other.session_id == selection.session_id)
                || (business && active.business && other.agent_id == selection.agent_id)
        }) { return None; }
        let admitted = Arc::new(PendingResume { selection, business });
        pending.push(admitted.clone());
        Some(ResumePermit { executions: self.clone(), pending: admitted })
    }
}

impl Drop for ResumePermit {
    fn drop(&mut self) {
        self.executions.pending.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
            .retain(|pending| !Arc::ptr_eq(pending, &self.pending));
    }
}

#[derive(Clone, Copy)]
pub(super) struct EnvironmentSelection<'a> {
    pub(super) agent_id: &'a str,
    pub(super) source_task_id: Option<&'a str>,
    pub(super) launch_options: Option<&'a LaunchOptions>,
}

impl EnvironmentSelection<'_> {
    async fn source(self, state: &AppState) -> SourceTask {
        match (self.launch_options, self.source_task_id) {
            (None, Some(id)) => Some(state.tasks.get(id).await),
            _ => None,
        }
    }
}

// Admission needs the fixed extensions before recovery has selected a directory.
struct SelectedEnvironment {
    harness: crate::tasks::Harness,
    suite: Option<crate::suites::Suite>,
    env: crate::tasks::catalog::ResolvedEnvConfig,
}

struct PlannedEnvironment {
    selected: Option<SelectedEnvironment>,
    connect_argo_entrypoint: String,
    chief: bool,
}

impl PlannedEnvironment {
    fn business(&self) -> bool {
        self.selected.as_ref().is_some_and(|selection| selection.env.has_business_tools())
    }

    fn assemble(self, state: &AppState, options: Option<&LaunchOptions>, cwd: &Path) -> Result<RestoreEnvironment, TaskError> {
        let business = self.business();
        let args = match self.selected {
            Some(SelectedEnvironment { harness, suite, mut env }) => {
                env.suite_args = state.tasks.prepare_selected_environment(suite.as_ref(), harness, cwd)?;
                let model = options.and_then(|options| options.provider_model.as_deref());
                let thinking = options.map(|options| options.trigger.thinking.as_str()).filter(|value| *value != "default");
                super::agent_args(&env, model, thinking)
            }
            None => vec!["--extension".into(), self.connect_argo_entrypoint.clone()],
        };
        Ok(RestoreEnvironment { business, chief: self.chief, args, connect_argo_entrypoint: self.connect_argo_entrypoint })
    }
}

type EnvironmentPlan = Result<PlannedEnvironment, (&'static str, String)>;

pub(crate) async fn post_resume(state: AppState, request: RecordSelector) -> Result<Value, Error> {
    let kind = match request.harness.as_str() {
        "pi" => "pi",
        "omp" => "omp",
        _ => return Err(Error::Invalid("unsupported-harness", "恢复失败，会话的 Harness 类型不受支持。".into())),
    };
    let selected = match state.history.selection(&request).await {
        Ok(Some(selected)) => selected,
        Ok(None) => return Err(Error::NotFound("unknown-agent", "恢复失败，找不到所选会话。".into())),
        Err(error) => return Err(Error::Internal("history-unreadable", format!("恢复失败，无法读取历史会话。{error}"))),
    };
    let selection = EnvironmentSelection {
        agent_id: &selected.agent_id, source_task_id: selected.source_task_id.as_deref(), launch_options: selected.launch_options.as_ref(),
    };
    let source = selection.source(&state).await;
    let mut settings = degradation::Feedback::default();
    let mut environment = settings.environment_args(&state, selection, kind, &source).await;
    let business = environment.as_ref().is_ok_and(PlannedEnvironment::business);
    let Some(permit) = state.resume_executions.try_qualify(request, business) else {
        return Err(Error::Conflict("resume-in-progress",
            "此会话或所属 Agent 正在恢复，请稍后再试。".into()));
    };
    if let Err(error) = state.sessions.check_occupancy(&selected.agent_id, kind, &selected.session_id, business).await {
        let (code, _) = error.launch_denial().expect("occupancy denial");
        return Err(Error::Conflict(code, degradation::OCCUPIED.into()));
    }
    let chief_claim = if let Ok(environment) = &mut environment && environment.chief {
        environment.chief = state.chief.is_known(&selected.agent_id).map_err(Error::Chief)?;
        if environment.chief { Some(state.chief.reserve_resume(&selected.agent_id).map_err(Error::Chief)?) } else { None }
    } else { None };
    // The accepted operation owns its permit, not the HTTP connection. Dropping
    // the request detaches this task rather than releasing a still-active Resume.
    match tokio::spawn(async move {
        let _permit = permit;
        let response = restore_history(&state, &selected, kind, environment, settings).await;
        if let Some(claim) = chief_claim {
            let confirmed = response.as_ref().is_ok_and(|value| value["outcome"] == "restored");
            if let Err(error) = state.chief.resume_finished(&claim, confirmed) { return Err(Error::Chief(error)); }
        }
        response
    }).await {
        Ok(response) => response,
        Err(_) => Err(Error::Internal("resume-result-unavailable", degradation::UNCONFIRMED.into())),
    }
}

enum SavedFileError<'a> {
    Missing(&'a str),
    Mismatch,
    Unreadable(HostError),
}

async fn verified_saved_file<'a>(selected: &'a HistorySelection, kind: &str) -> Result<Option<(&'a str, String)>, SavedFileError<'a>> {
    let Some(file) = selected.session_file.as_deref().or(selected.startup_identity_path.as_deref())
        .or_else(|| std::path::Path::new(&selected.session_id).is_absolute().then_some(selected.session_id.as_str()))
        else { return Ok(None); };
    match crate::agent_host::read_existing_native(file, kind).await {
        Ok(Some(native)) if native.session_id == selected.session_id => Ok(Some((file, native.cwd))),
        Ok(Some(_)) => Err(SavedFileError::Mismatch),
        Ok(None) => Err(SavedFileError::Missing(file)),
        Err(error) => Err(SavedFileError::Unreadable(error)),
    }
}

pub(super) async fn retro_input(state: &AppState, selector: &RecordSelector, input: Option<&str>) -> Result<Option<String>, Error> {
    let kind = selector.harness.as_str();
    if !matches!(kind, "pi" | "omp") {
        return Err(Error::Invalid("unsupported-harness", "所选历史记录的 harness 类型不受支持。".into()));
    }
    let selected = state.history.selection(selector).await
        .map_err(|error| Error::Internal("history-unreadable", format!("读取历史会话失败：{error}")))?
        .ok_or_else(|| Error::NotFound("unknown-agent", "找不到所选历史 Agent 的原生记录。".into()))?;
    let Some(input) = input else { return Ok(None); };
    let file = match verified_saved_file(&selected, kind).await {
        Ok(Some((file, _))) => file,
        Ok(None) => return Err(Error::NotFound("native-session-file-missing", "所选记录未保存可核验的原生会话文件。".into())),
        Err(SavedFileError::Missing(file)) => return Err(Error::NotFound("native-session-file-missing", format!("所选历史会话文件不存在：{file}。"))),
        Err(SavedFileError::Mismatch) => return Err(Error::Invalid("native-session-mismatch", "历史会话文件属于另一原生对话。".into())),
        Err(SavedFileError::Unreadable(error)) => return Err(Error::Invalid(error.code(), format!("读取历史会话文件失败：{}", error.message()))),
    };
    Ok(Some(format!("用户补充的复盘方向（不改变目标）：\n{input}\n\n复盘目标仅为服务器验证属于所选 Agent 的这一条记录。Harness：{kind}，原生 ID：{}。原生会话文件：{}。读取时核对文件头中的原生 ID；不一致时停止。", json!(selected.session_id), json!(file))))
}

fn usable(cwd: &str) -> bool {
    let path = Path::new(cwd);
    path.is_absolute() && path.is_dir()
}

// A registered repository may still have the deleted linked checkout in its
// worktree list. Neither a parent directory nor a host label proves ownership.
fn main_worktree(docks: &[crate::docks::RegisteredDock], checkout: &str, mut command: crate::docks::git::runner::GitCommand<'_>) -> Option<String> {
    use crate::docks::{display_path, same_path};
    let deadline = std::time::Instant::now() + command.timeout;
    let mut found: Option<String> = None;
    for dock in docks {
        let root = Path::new(&dock.path);
        if !root.is_absolute() || !root.join(".git/worktrees").is_dir() { continue; }
        command.timeout = deadline.checked_duration_since(std::time::Instant::now())?;
        let output = command.run(root, &["--git-dir=.git", "worktree", "list", "--porcelain", "-z"]).ok()?;
        if !output.status.success() { continue; }
        let mut records = std::str::from_utf8(&output.stdout).ok()?.split("\0\0");
        let main = records.next()?;
        let path = main.split('\0').next()?.strip_prefix("worktree ")?;
        if main.split('\0').any(|field| field == "bare") || !same_path(path, &dock.path) { continue; }
        if records.any(|entry| entry.split('\0').next().and_then(|line| line.strip_prefix("worktree "))
            .is_some_and(|linked| same_path(linked, checkout))) {
            if found.as_ref().is_some_and(|known| !same_path(known, path)) { return None; }
            found = Some(display_path(root));
        }
    }
    found
}

async fn recovery_directory<'a>(state: &'a AppState, selected: &'a HistorySelection, header: Option<&'a str>)
    -> Result<(Cow<'a, str>, Option<&'static str>), &'static str>
{
    if let Some(cwd) = selected.cwd.as_deref().filter(|cwd| usable(cwd)) {
        return Ok((cwd.into(), None));
    }
    if let Some(cwd) = header.filter(|cwd| usable(cwd)) {
        return Ok((cwd.into(), Some("原生会话文件头目录")));
    }
    use crate::config::ResumeDefault;
    let id = selected.launch_options.as_ref().and_then(|options| options.dock_id.as_deref());
    let checkout = selected.cwd.as_deref().or(header).filter(|cwd| Path::new(cwd).is_absolute());
    let default_dock = match &state.resume_default {
        Some(ResumeDefault::Dock(name)) => Some(name.as_ref()),
        _ => None,
    };
    if (checkout.is_some() || id.is_some() || default_dock.is_some()) && let Ok(docks) = state.docks.list().await {
        let find = |id: &str| docks.iter().position(|dock| dock.id == id);
        let original = id.and_then(find);
        let fallback = default_dock.and_then(|name| find(name).or_else(|| {
            if name.contains('/') { return None; }
            docks.iter().position(|dock| dock.id.strip_prefix("default/") == Some(name))
        }));
        let checkout = checkout.map(str::to_owned);
        let timeout = state.git_timeout;
        let sync_state = state.sync_state.clone();
        if let Ok(Some((path, source))) = tokio::task::spawn_blocking(move || {
            if let Some(checkout) = checkout
                && let Some(root) = main_worktree(&docks, &checkout, sync_state.command(timeout)) {
                return Some((root, "主工作树"));
            }
            let mut docks = docks;
            for (index, source) in [(original, "原 Dock 当前绑定目录"), (fallback, "默认 Dock 绑定目录")] {
                if let Some(index) = index && crate::docks::browse::checked_root(&docks[index].path).is_ok() {
                    return Some((docks.swap_remove(index).path, source));
                }
            }
            None
        }).await {
            return Ok((path.into(), Some(source)));
        }
    }
    let default = match &state.resume_default {
        Some(ResumeDefault::Directory(path)) => path,
        Some(ResumeDefault::Dock(_)) => return Err("未配置全局缺省恢复目录，且没有可用的默认 Dock 绑定"),
        None => return Err("未配置全局缺省恢复目录"),
    };
    let cwd = default.to_str().filter(|cwd| usable(cwd)).ok_or("全局缺省恢复目录不可用")?;
    Ok((cwd.into(), Some("全局缺省恢复目录")))
}

async fn restore_history(state: &AppState, selected: &HistorySelection, kind: &'static str, environment: EnvironmentPlan, settings: degradation::Feedback) -> Result<Value, Error> {
    use crate::agent_host::host::StartError;
    use super::startup::{self, Destination, RestoreError, RestoreFailure};
    let mut feedback = degradation::Feedback::default();
    let id = selected.session_id.as_str();
    let (load, header) = match verified_saved_file(selected, kind).await {
        Ok(Some((file, cwd))) => (file, Some(cwd)),
        Ok(None) => {
            feedback.record("session-file", "历史记录未提供会话文件。".into(),
                format!("使用所选原生 ID {id} 请求恢复。"), None);
            (id, None)
        }
        Err(error) => return feedback.saved_file_failed(error),
    };
    let (directory, fallback) = match recovery_directory(state, selected, header.as_deref()).await {
        Ok(directory) => directory,
        Err(reason) => {
            feedback.start = Some(super::HarnessStartOutcome::NotStarted);
            return feedback.failed("cwd", "resume-directory-unavailable", reason);
        }
    };
    let cwd = directory.as_ref();
    if let Some(source) = fallback {
        feedback.record("cwd", "原工作目录缺失或不可用。".into(), format!("选用{source} {cwd}。"), None);
    }
    feedback.add_settings(settings);
    let environment = match environment {
        Ok(environment) => environment,
        Err((code, message)) => return feedback.failed("settings", code, &message),
    };

    let mut environment = match environment.assemble(state, selected.launch_options.as_ref(), Path::new(cwd)) {
        Ok(environment) => environment,
        Err(error) => return feedback.failed("settings", error.code(), &error.message()),
    };
    if kind == "omp" && header.as_deref().is_some_and(|path| !crate::docks::same_path(path, cwd) && usable(path)) {
        // OMP adopts an accessible header even past --cwd. Let the managed
        // entrypoint restore the selected runtime directory before Suite hooks.
        let args = &mut environment.args;
        if let Some(index) = args.windows(2).position(|pair| pair[0] == "--extension"
            && crate::docks::same_path(&pair[1], &environment.connect_argo_entrypoint)) {
            args[..index + 2].rotate_right(2);
        }
        args.push(format!("--cwd={cwd}"));
    }
    let name = &selected.display_title;
    let restores_chief = environment.chief;
    if restores_chief { state.chief.restoring_effect(&selected.agent_id, false).map_err(Error::Chief)?; }
    let restored_agent = match startup::restore(state.agent_host.launcher(), &state.launches,
        Destination { cwd: Some(cwd), title: name, kind }, &selected.agent_id, id, load, environment).await
    {
        Ok(restored_agent) => restored_agent,
        Err(RestoreError { kind, effect }) => {
            feedback.start = Some(effect);
            let (stage, error) = match kind {
                RestoreFailure::Start(StartError::Workspace(error)) => ("workspace", error),
                RestoreFailure::Start(StartError::Tab(error)) => ("tab", error),
                RestoreFailure::Start(StartError::Harness(error)) => ("start", error),
                RestoreFailure::Confirm(error) => ("confirm", error),
                RestoreFailure::Focus(error) => ("focus", error),
            };
            let uncertain = effect == super::HarnessStartOutcome::Unknown
                || matches!(error, HostError::Timeout(_)) && stage != "focus"
                || stage == "start" && effect == super::HarnessStartOutcome::Started;
            if uncertain {
                return feedback.unconfirmed(stage, &error);
            }
            if restores_chief && effect == super::HarnessStartOutcome::NotStarted {
                state.chief.restoring_effect(&selected.agent_id, true).map_err(Error::Chief)?;
            }
            return feedback.failed(stage, error.code(), &error.message());
        }
    };
    feedback.start = Some(super::HarnessStartOutcome::Started);
    let actual_cwd = &restored_agent.actual_cwd;
    let message = feedback.restored_message(actual_cwd, fallback);
    Ok(feedback.response(json!({"outcome":"restored","stage":if restored_agent.focused { "focused" } else { "confirmed" },"matchCount":0,"actualCwd":actual_cwd,
        "agentId":selected.agent_id,"sessionId":restored_agent.session_id,"sessionFile":restored_agent.session_file,
        "requestedSessionId":id,"message":message})))
}

mod degradation {
    use super::*;
    use serde::Serialize;
    use std::borrow::Cow;
    use crate::tasks::{Harness, catalog::{ExecutionRole, ExtensionScope}};

    pub(super) const OCCUPIED: &str = "此会话仍被占用，请结束接入或等待登记释放后再恢复。";
    pub(super) const UNCONFIRMED: &str = "恢复结果未确认，请先检查 Herdr，避免重复启动。";

    pub(super) enum Notice {
        DefaultEnvironment(&'static str),
        SkippedExtension(String),
        Delegation,
    }

    #[derive(Serialize)]
    struct Item {
        element: &'static str,
        reason: String,
        strategy: String,
        #[serde(skip)]
        notice: Option<Notice>,
    }

    #[derive(Default)]
    pub(super) struct Feedback {
        items: Vec<Item>,
        pub(super) start: Option<crate::agents::HarnessStartOutcome>,
    }

    impl Feedback {
        pub(super) fn record(&mut self, element: &'static str, reason: String, strategy: String, notice: Option<Notice>) {
            self.items.push(Item { element, reason, strategy, notice });
        }

        pub(super) fn add_settings(&mut self, settings: Self) { self.items.extend(settings.items); }

        fn fallback_environment(&mut self, notice: &'static str, reason: String, harness: Harness, associated_scope: Option<ExtensionScope>, entrypoint: &str) -> PlannedEnvironment {
            self.record("extensions", reason,
                "保持 harness 原生默认扩展发现，并显式加载必需的 connect-argo；不装配来源 Task 的其他扩展或 Suite 资源。".into(),
                Some(Notice::DefaultEnvironment(notice)));
            for id in associated_scope.into_iter().flat_map(|scope| scope.required_ids(harness)) {
                self.record("extension", format!("当前恢复未装配角色扩展「{id}」。"), "使用默认环境，不装配此角色扩展。".into(), None);
            }
            PlannedEnvironment { selected: None, chief: false, connect_argo_entrypoint: entrypoint.to_owned() }
        }

        pub(super) async fn environment_args(&mut self, state: &AppState, selected: EnvironmentSelection<'_>, kind: &str, source: &SourceTask) -> EnvironmentPlan {
            let harness = if kind == "omp" { Harness::Omp } else { Harness::Pi };
            if selected.launch_options.as_ref().is_some_and(|options| options.harness != harness) {
                return Err(("launch-harness-mismatch", "发起时的 harness 类型与所选历史不一致；尚未恢复。".into()));
            }
            let catalog = state.tasks.catalog().map_err(|error| ("connect-argo-unavailable", error.message()))?;
            let connect = catalog.connect_argo(harness).map_err(|error| ("connect-argo-unavailable", error.message()))?;
            connect.check_entrypoint().map_err(|error| ("connect-argo-unavailable", error))?;
            let entrypoint = connect.entrypoint.to_str().ok_or(("connect-argo-unavailable", "connect-argo 入口不是 UTF-8 路径。".to_owned()))?;
            if matches!(source, Some(Ok(task)) if task.harness != harness) {
                return Err(("task-harness-mismatch", "来源 Task 的 harness 类型与所选历史不一致；尚未恢复。".into()));
            }
            // Group membership alone is not provenance for loading role tools. A
            // verified native launch carries its own role; legacy records with a
            // saved source may resolve the matching persisted execution role.
            let source_id = selected.source_task_id;
            let recorded_role = selected.launch_options.as_ref().map(|options| options.role);
            let origin = selected.launch_options.as_ref().and_then(|options| options.origin.clone());
            // The launch record owns provenance. Only records written before the
            // origin field fall back to the delegation ledger, and that lookup
            // never blocks a restore: an unreadable ledger degrades the report
            // scope instead of failing the whole session.
            let delegation = match (origin.as_ref(), source_id) {
                (Some(LaunchOrigin::Delegation { id }), _) =>
                    match state.delegations.provenance(selected.agent_id) {
                        Ok(Some(record)) if &record.id == id => Some(record),
                        // The launch record no longer matches topology: keep the
                        // restore, drop the report scope it cannot route.
                        Ok(_) => None,
                        Err(error) => {
                            self.record("delegation", format!("无法读取委派来源：{error}。"),
                                "不装配无法路由的 chief 报告扩展。".into(), Some(Notice::Delegation));
                            None
                        }
                    },
                (None, Some(id)) if matches!(recorded_role, None | Some(ExecutionRole::Standalone | ExecutionRole::Manager)) =>
                    match state.delegations.provenance(selected.agent_id) {
                        Ok(record) => record.filter(|record| record.source_task_id() == id),
                        Err(error) => {
                            self.record("delegation", format!("无法读取委派来源：{error}。"),
                                "不装配无法路由的 chief 报告扩展。".into(), Some(Notice::Delegation));
                            None
                        }
                    },
                _ => None,
            };
            let workflow_role = recorded_role.filter(|role| matches!(role,
                ExecutionRole::Manager | ExecutionRole::Node | ExecutionRole::NestedManager));
            let requires_execution = matches!(workflow_role, Some(ExecutionRole::Node | ExecutionRole::NestedManager));
            let delegated_run = delegation.as_ref().and_then(|record| record.run_id.as_deref());
            let association = if workflow_role.is_some() || delegated_run.is_some() || (source_id.is_some() && recorded_role.is_none()) {
                state.runs.agent_association(state, selected.agent_id, source_id, harness).await
                    .map_err(|message| ("execution-association-invalid", message))?
            } else { None };
            if (requires_execution && (source_id.is_none() || association.is_none()))
                || workflow_role.zip(association.as_ref()).is_some_and(|(expected, run)| run.role != expected)
                || delegated_run.is_some_and(|expected| association.as_ref().is_none_or(|run| run.run_id != expected || run.role != ExecutionRole::Manager))
            {
                return Err(("execution-association-invalid", "所选原生会话的发起角色与持久 Run 执行关联不一致。".into()));
            }
            let role = recorded_role.or_else(|| association.as_ref().map(|run| run.role));
            let report = match origin.as_ref() {
                Some(LaunchOrigin::Delegation { .. }) =>
                    delegation.as_ref().is_some_and(|record| record.run_id.is_none())
                        && matches!(role, None | Some(ExecutionRole::Standalone)) && association.is_none(),
                Some(LaunchOrigin::Task) => false,
                None => delegation.as_ref().is_some_and(|record| match (role, &association) {
                    (None | Some(ExecutionRole::Standalone), None) => record.run_id.is_none(),
                    (Some(ExecutionRole::Manager), Some(run)) => run.role == ExecutionRole::Manager && record.run_id.as_deref() == Some(run.run_id.as_str()),
                    _ => false,
                }),
            };
            let associated_scope = if report { Some(ExtensionScope::from(role.unwrap_or(ExecutionRole::Standalone)).with_single_delivery()) }
                else { role.map(ExtensionScope::from) };
            let (suite, role) = if let Some(options) = selected.launch_options {
                let suite = state.tasks.resolve_environment_suite(options.suite.as_deref(), harness)
                    .map_err(|error| (error.code(), error.message()))?;
                (suite, options.role)
            } else {
                let task = match (source_id, source) {
                    (_, Some(Ok(task))) => task,
                    (Some(id), Some(Err(TaskError::NotFound))) => return Ok(self.fallback_environment(
                        "来源 Task 已删除", format!("来源 Task 已删除（ID {id}，成功读取存储确认不存在）。"), harness, associated_scope, entrypoint)),
                    (Some(id), Some(Err(error))) => return Ok(self.fallback_environment(
                        "无法读取来源 Task", format!("无法读取来源 Task（ID {id}）的会话环境（env config）：{}", error.message()), harness, associated_scope, entrypoint)),
                    _ => return Ok(self.fallback_environment(
                        "未记录会话环境配置", "历史记录缺少来源 Task 关联；不按名称、cwd 或当前 Task 推测来源。".into(), harness, associated_scope, entrypoint)),
                };
                let suite = match state.tasks.resolve_environment_suite(task.env.suite.as_deref(), harness) {
                    Ok(suite) => suite,
                    Err(error) => return Ok(self.fallback_environment(
                        "原 Suite 不可用", format!("来源 Task（ID {}）的 Suite 配置不可用：{}", task.id, error.message()), harness, associated_scope, entrypoint)),
                };
                (suite, ExecutionRole::from(task.task_type))
            };
            let scope = associated_scope.unwrap_or_else(|| role.into());
            let env = self.environment(&catalog, harness, scope, &state.agent_host);
            Ok(PlannedEnvironment {
                selected: Some(SelectedEnvironment { harness, suite, env }),
                chief: false, connect_argo_entrypoint: entrypoint.to_owned(),
            })
        }

        fn environment(&mut self, catalog: &crate::tasks::catalog::Catalog, harness: Harness, scope: ExtensionScope, host: &crate::agent_host::HostClient) -> crate::tasks::catalog::ResolvedEnvConfig {
            use crate::tasks::catalog::{ExtensionKind, ResolvedEnvConfig};
            for id in scope.required_ids(harness) {
                if !catalog.extensions.iter().any(|extension| extension.id == id) {
                    self.skip_extension(id, format!("角色扩展「{id}」的当前固定映射缺失。"));
                }
            }
            let mut env = ResolvedEnvConfig {
                suite_args: Vec::new(),
                extensions: catalog.extensions.iter()
                    .filter(|extension| extension.applies_to(harness, scope) && extension.kind == ExtensionKind::Fixed)
                    .cloned().collect(),
            };
            crate::agent_host::native_status::select_host(host, &mut env);
            env.extensions.retain_mut(|extension| extension.is_connect_argo() || match extension.check_entrypoint() {
                Ok(()) => true,
                Err(reason) => {
                    self.skip_extension(std::mem::take(&mut extension.label), reason);
                    false
                }
            });
            env
        }

        fn skip_extension(&mut self, label: impl Into<String>, reason: String) {
            self.record("extension", reason, "跳过此扩展；保留其余可用项，仍关闭扩展自动发现。".into(),
                Some(Notice::SkippedExtension(label.into())));
        }

        fn has_element(&self, element: &str) -> bool {
            self.items.iter().any(|item| item.element == element)
        }

        pub(super) fn restored_message(&self, actual_cwd: &str, fallback: Option<&str>) -> String {
            use std::fmt::Write as _;

            let mut message = String::new();
            if let Some(source) = fallback {
                let _ = write!(message, "原工作目录不可用，已在{source} `{actual_cwd}` 恢复。");
            }

            let mut skipped = self.items.iter().filter_map(|item| match &item.notice {
                Some(Notice::SkippedExtension(label)) => Some(label.as_str()),
                _ => None,
            });
            for item in &self.items {
                match &item.notice {
                    Some(Notice::DefaultEnvironment(reason)) => {
                        let suffix = if message.is_empty() { "已使用默认环境恢复。" } else { "使用了默认环境。" };
                        let _ = write!(message, "{reason}，{suffix}");
                    }
                    Some(Notice::Delegation) => {
                        if message.is_empty() { message.push_str("已恢复，但"); }
                        message.push_str("向 chief 报告的能力可能不可用。");
                    }
                    _ => {}
                }
            }
            if let Some(first) = skipped.next() {
                if message.is_empty() { message.push_str("已恢复，"); }
                message.push_str("以下扩展未加载：");
                message.push_str(first);
                for label in skipped {
                    message.push('、');
                    message.push_str(label);
                }
                message.push('。');
            }
            if message.is_empty() { message.push_str("已恢复会话。"); }
            message
        }

        pub(super) fn response(&self, mut value: Value) -> Value {
            // Preflight exits before calling the host. Later failures retain the observed effect.
            value["harnessStartOutcome"] = json!(self.start.unwrap_or(crate::agents::HarnessStartOutcome::NotStarted));
            value["fallback"] = json!(self.has_element("cwd"));
            value["degradations"] = json!(self.items);
            value
        }

        pub(super) fn unconfirmed(&self, stage: &str, error: &HostError) -> Result<Value, Error> {
            Err(Error::ResumeFailure(self.response(json!({"outcome":"unconfirmed","stage":stage,"code":"restore-unconfirmed",
                "admissionTimedOut":matches!(error, HostError::Timeout(crate::agent_host::launch::ADMISSION_WAIT)),
                "detail":error.message(),"message":UNCONFIRMED,
                "progress":{"startSubmitted":self.start != Some(crate::agents::HarnessStartOutcome::NotStarted),"conversationConfirmed":false,"focused":false},
            }))))
        }

        pub(super) fn saved_file_failed(&self, error: SavedFileError<'_>) -> Result<Value, Error> {
            match error {
                SavedFileError::Missing(file) => self.failure("session", "native-session-file-missing", file,
                    &format!("恢复失败，会话文件不存在：{file}。")),
                SavedFileError::Mismatch => self.failure("session", "native-session-mismatch", "记录的文件属于另一个会话。",
                    "恢复失败，记录的文件属于另一个会话。"),
                SavedFileError::Unreadable(error) => {
                    let detail = error.message();
                    self.failure("session", error.code(), &detail, &format!("恢复失败，无法读取会话文件。{detail}"))
                }
            }
        }

        pub(super) fn failed(&self, stage: &str, code: &str, detail: &str) -> Result<Value, Error> {
            let message: Cow<'_, str> = match (stage, code) {
                ("focus", _) => "会话已恢复，但无法定位到对应终端。请手动检查终端。".into(),
                (_, "session-occupied" | "agent-occupied") => OCCUPIED.into(),
                (_, "execution-association-invalid" | "agent-role-conflict") => "恢复失败，会话角色与执行记录不一致。".into(),
                (_, "launch-harness-mismatch") => "恢复失败，会话的 Harness 类型与发起记录不一致。".into(),
                (_, "task-harness-mismatch") => "恢复失败，会话的 Harness 类型与来源 Task 不一致。".into(),
                ("settings", "connect-argo-unavailable") => format!("恢复失败，connect-argo 不可用。{detail}").into(),
                ("settings", _) => format!("恢复失败，Suite 不可用。{detail}").into(),
                ("cwd", _) => format!("恢复失败，无法确定可用的工作目录。{detail}。").into(),
                ("workspace", _) => format!("恢复失败，{detail}").into(),
                ("tab", _) => "恢复失败，无法创建终端。".into(),
                ("start", _) if self.start == Some(crate::agents::HarnessStartOutcome::Started) =>
                    "harness 已启动但未就绪。请检查终端和 connect-argo 扩展，避免重复启动。".into(),
                ("start", _) => "恢复失败，无法启动 Harness。".into(),
                ("confirm", "native-session-mismatch") => "恢复失败，实际会话与所选记录不一致。".into(),
                _ => "恢复失败，无法验证实际会话。".into(),
            };
            self.failure(stage, code, detail, &message)
        }

        fn failure(&self, stage: &str, code: &str, detail: &str, message: &str) -> Result<Value, Error> {
            Err(Error::ResumeFailure(self.response(json!({"outcome":"failed","stage":stage,"code":code,
                "detail":detail,"message":message}))))
        }
    }
}


