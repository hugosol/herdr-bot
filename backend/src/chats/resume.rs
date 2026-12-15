//! Restore a selected native record with native and, when needed, business admission.
use super::{Error, history::{HistorySelection, LaunchOptions, LaunchOrigin, RecordSelector}, startup::RestoreEnvironment};
use serde_json::Value;
use serde_json::json;
use crate::{AppState, herdr::HerdrError, tasks::{Task, TaskError}};
use std::{borrow::Cow, path::Path, sync::{Arc, Mutex}};

type SourceTask = Option<Result<Task, TaskError>>;

/// Each accepted native restore holds a permit; only business restores also conflict by Chat.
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
            (other.agent_type == selection.agent_type && other.session_id == selection.session_id)
                || (business && active.business && other.chat_id == selection.chat_id)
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
    pub(super) chat_id: &'a str,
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

type EnvironmentPlan = Result<RestoreEnvironment, (&'static str, String)>;

pub(crate) async fn post_resume(state: AppState, request: RecordSelector) -> Result<Value, Error> {
    let kind = match request.agent_type.as_str() {
        "pi" => "pi",
        "omp" => "omp",
        _ => return Err(Error::Invalid("unsupported-agent", "恢复失败，会话的 Agent 类型不受支持。".into())),
    };
    let selected = match state.history.selection(&request) {
        Ok(Some(selected)) => selected,
        Ok(None) => return Err(Error::NotFound("unknown-chat", "恢复失败，找不到所选会话。".into())),
        Err(error) => return Err(Error::Internal("history-unreadable", format!("恢复失败，无法读取历史会话。{error}"))),
    };
    let selection = EnvironmentSelection {
        chat_id: &selected.chat_id, source_task_id: selected.source_task_id.as_deref(), launch_options: selected.launch_options.as_ref(),
    };
    let source = selection.source(&state).await;
    let mut settings = degradation::Feedback::default();
    let mut environment = settings.environment_args(&state, selection, kind, &source).await;
    let business = environment.as_ref().is_ok_and(|environment| environment.business);
    let Some(permit) = state.resume_executions.try_qualify(request, business) else {
        return Err(Error::Conflict("resume-in-progress",
            "此会话或所属 Chat 正在恢复，请稍后再试。".into()));
    };
    if let Err(error) = state.sessions.check_occupancy(&selected.chat_id, kind, &selected.session_id, business).await {
        let (code, _) = error.launch_denial().expect("occupancy denial");
        return Err(Error::Conflict(code, degradation::OCCUPIED.into()));
    }
    let chief_claim = if let Ok(environment) = &mut environment && environment.chief {
        environment.chief = state.chief.is_known(&selected.chat_id).map_err(Error::Chief)?;
        if environment.chief { Some(state.chief.reserve_resume(&selected.chat_id).map_err(Error::Chief)?) } else { None }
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
    Unreadable(HerdrError),
}

async fn verified_saved_file<'a>(selected: &'a HistorySelection, kind: &str) -> Result<Option<(&'a str, String)>, SavedFileError<'a>> {
    let Some(file) = selected.session_file.as_deref().or(selected.startup_identity_path.as_deref())
        .or_else(|| std::path::Path::new(&selected.session_id).is_absolute().then_some(selected.session_id.as_str()))
        else { return Ok(None); };
    match crate::herdr::read_existing_native(file, kind).await {
        Ok(Some(native)) if native.session_id == selected.session_id => Ok(Some((file, native.cwd))),
        Ok(Some(_)) => Err(SavedFileError::Mismatch),
        Ok(None) => Err(SavedFileError::Missing(file)),
        Err(error) => Err(SavedFileError::Unreadable(error)),
    }
}

pub(super) async fn retro_input(state: &AppState, selector: &RecordSelector, input: Option<&str>) -> Result<Option<String>, Error> {
    let kind = selector.agent_type.as_str();
    if !matches!(kind, "pi" | "omp") {
        return Err(Error::Invalid("unsupported-agent", "所选历史记录的 agent 类型不受支持。".into()));
    }
    let selected = state.history.selection(selector)
        .map_err(|error| Error::Internal("history-unreadable", format!("读取历史会话失败：{error}")))?
        .ok_or_else(|| Error::NotFound("unknown-chat", "找不到所选历史 Chat 的原生记录。".into()))?;
    let Some(input) = input else { return Ok(None); };
    let file = match verified_saved_file(&selected, kind).await {
        Ok(Some((file, _))) => file,
        Ok(None) => return Err(Error::NotFound("native-session-file-missing", "所选记录未保存可核验的原生会话文件。".into())),
        Err(SavedFileError::Missing(file)) => return Err(Error::NotFound("native-session-file-missing", format!("所选历史会话文件不存在：{file}。"))),
        Err(SavedFileError::Mismatch) => return Err(Error::Invalid("native-session-mismatch", "历史会话文件属于另一原生对话。".into())),
        Err(SavedFileError::Unreadable(error)) => return Err(Error::Invalid(error.code(), format!("读取历史会话文件失败：{}", error.message()))),
    };
    Ok(Some(format!("用户补充的复盘方向（不改变目标）：\n{input}\n\n复盘目标仅为服务器验证属于所选 Chat 的这一条记录。Agent：{kind}，原生 ID：{}。原生会话文件：{}。读取时核对文件头中的原生 ID；不一致时停止。", json!(selected.session_id), json!(file))))
}

fn usable(cwd: &str) -> bool {
    let path = Path::new(cwd);
    path.is_absolute() && path.is_dir()
}

// A registered repository may still have the deleted linked checkout in its
// worktree list. Neither a parent directory nor a host label proves ownership.
fn main_worktree(zones: &[crate::zones::RegisteredZone], checkout: &str, timeout: std::time::Duration) -> Option<String> {
    use crate::zones::{display_path, git::run_git, same_path};
    let deadline = std::time::Instant::now() + timeout;
    let mut found: Option<String> = None;
    for zone in zones {
        let root = Path::new(&zone.path);
        if !root.is_absolute() || !root.join(".git/worktrees").is_dir() { continue; }
        let remaining = deadline.checked_duration_since(std::time::Instant::now())?;
        let output = run_git(root, &["--git-dir=.git", "worktree", "list", "--porcelain", "-z"], remaining).ok()?;
        if !output.status.success() { continue; }
        let mut records = std::str::from_utf8(&output.stdout).ok()?.split("\0\0");
        let main = records.next()?;
        let path = main.split('\0').next()?.strip_prefix("worktree ")?;
        if main.split('\0').any(|field| field == "bare") || !same_path(path, &zone.path) { continue; }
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
    let id = selected.launch_options.as_ref().and_then(|options| options.zone_id.as_deref());
    let checkout = selected.cwd.as_deref().or(header).filter(|cwd| Path::new(cwd).is_absolute());
    if (checkout.is_some() || id.is_some()) && let Ok(zones) = state.zones.list().await {
        let binding = id.and_then(|id| zones.iter().find(|zone| zone.id == id)).map(|zone| zone.path.clone());
        if let Some(checkout) = checkout {
            let checkout = checkout.to_owned();
            let timeout = state.git_timeout;
            if let Ok(Some(root)) = tokio::task::spawn_blocking(move || main_worktree(&zones, &checkout, timeout)).await {
                return Ok((root.into(), Some("主工作树")));
            }
        }
        if let Some(path) = binding.filter(|path| usable(path) && crate::zones::browse::checked_root(path).is_ok()) {
            return Ok((path.into(), Some("原 zone 当前绑定目录")));
        }
    }
    let Some(default) = state.default_resume_directory.as_deref() else { return Err("未配置全局缺省恢复目录"); };
    let cwd = default.to_str().filter(|cwd| usable(cwd)).ok_or("全局缺省恢复目录不可用")?;
    Ok((cwd.into(), Some("全局缺省恢复目录")))
}

async fn restore_history(state: &AppState, selected: &HistorySelection, kind: &'static str, environment: EnvironmentPlan, settings: degradation::Feedback) -> Result<Value, Error> {
    use crate::herdr::herdr_host::StartError;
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
            feedback.start = Some(super::ChatLaunchEffect::NotStarted);
            return feedback.failed("cwd", "resume-directory-unavailable", reason, None);
        }
    };
    let cwd = directory.as_ref();
    if let Some(source) = fallback {
        feedback.record("cwd", "原工作目录缺失或不可用。".into(), format!("选用{source} {cwd}。"), None);
    }
    feedback.add_settings(settings);
    let environment = match environment {
        Ok(environment) => environment,
        Err((code, message)) => return feedback.failed("settings", code, &message, None),
    };

    let mapped = match crate::herdr::placement::workspace(&state.herdr, cwd).await {
        Ok(mapped) => mapped,
        Err(error) => return feedback.workspace_failed(&state.herdr, error),
    };
    if let Some(item) = mapped.degradation {
        feedback.record(item.element, item.reason, item.strategy, None);
    }
    let workspace = mapped.workspace;
    let mut environment = environment;
    if kind == "omp" && header.as_deref().is_some_and(|path| !crate::zones::same_path(path, cwd) && usable(path)) {
        // OMP adopts an accessible header even past --cwd. Let the managed
        // entrypoint restore the selected runtime directory before Suite hooks.
        let args = &mut environment.args;
        if let Some(index) = args.windows(2).position(|pair| pair[0] == "--extension"
            && crate::zones::same_path(&pair[1], &environment.connect_bot_entrypoint)) {
            args[..index + 2].rotate_right(2);
        }
        args.push(format!("--cwd={cwd}"));
    }
    let name = selected.display_title.as_deref().unwrap_or(if kind == "omp" { "Resume OMP Chat" } else { "Resume Pi Chat" });
    let restores_chief = environment.chief;
    if restores_chief { state.chief.restoring_effect(&selected.chat_id, false).map_err(Error::Chief)?; }
    let restored_chat = match startup::restore(state.herdr.agent_host(), &state.launches,
        Destination { workspace: workspace.as_ref().map(|w| w.id.as_str()), cwd: Some(cwd), title: name, kind }, &selected.chat_id, id, load, environment).await
    {
        Ok(restored_chat) => restored_chat,
        Err(RestoreError { kind, target, effect }) => {
            feedback.start = Some(effect);
            let (stage, error) = match kind {
                RestoreFailure::Start(StartError::Tab(error)) => ("tab", error),
                RestoreFailure::Start(StartError::Agent(error)) => ("start", error),
                RestoreFailure::Confirm(error) => ("confirm", error),
                RestoreFailure::Focus(error) => ("focus", error),
            };
            let terminal = target.as_ref().and_then(|t| t.terminal());
            let uncertain = effect == super::ChatLaunchEffect::Unknown
                || matches!(error, HerdrError::Timeout(_)) && stage != "focus"
                || stage == "start" && effect == super::ChatLaunchEffect::Started
                    && !matches!(error, HerdrError::AgentStartedNotReady { .. });
            if uncertain {
                let (location, alias) = match terminal {
                    Some(terminal) => (json!(terminal.location), terminal.agent_name),
                    None => (workspace.as_ref().map_or(Value::Null, |w| json!({"workspaceId":w.id})), None),
                };
                return feedback.unconfirmed(stage, &error, location, alias);
            }
            if restores_chief && effect == super::ChatLaunchEffect::NotStarted {
                state.chief.restoring_effect(&selected.chat_id, true).map_err(Error::Chief)?;
            }
            return feedback.failed(stage, error.code(), &error.message(), terminal.map(|t| t.location));
        }
    };
    feedback.start = Some(super::ChatLaunchEffect::Started);
    let actual_cwd = &restored_chat.actual_cwd;
    let message = feedback.restored_message(actual_cwd, fallback, state.herdr.workspace_kind(), workspace.as_ref().map_or("", |w| &w.label));
    Ok(feedback.response(json!({"outcome":"restored","stage":if restored_chat.target.is_some() { "focused" } else { "confirmed" },"target":restored_chat.target.as_ref().and_then(|t| t.terminal()).map(|t| t.location),"matchCount":0,"actualCwd":actual_cwd,
        "chatId":selected.chat_id,"sessionId":restored_chat.session_id,"sessionFile":restored_chat.session_file,
        "requestedSessionId":id,"message":message})))
}

mod degradation {
    use super::*;
    use serde::Serialize;
    use std::borrow::Cow;
    use crate::{herdr::NavigationTarget, tasks::{Agent, catalog::{ExecutionRole, ExtensionScope}}};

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
        pub(super) start: Option<crate::chats::ChatLaunchEffect>,
    }

    impl Feedback {
        pub(super) fn record(&mut self, element: &'static str, reason: String, strategy: String, notice: Option<Notice>) {
            self.items.push(Item { element, reason, strategy, notice });
        }

        pub(super) fn add_settings(&mut self, settings: Self) { self.items.extend(settings.items); }

        fn fallback_environment(&mut self, notice: &'static str, reason: String, agent: Agent, associated_scope: Option<ExtensionScope>, entrypoint: &str) -> RestoreEnvironment {
            self.record("extensions", reason,
                "保持 agent 原生默认扩展发现，并显式加载必需的 connect-bot；不装配来源 Task 的其他扩展或 Suite 资源。".into(),
                Some(Notice::DefaultEnvironment(notice)));
            for id in associated_scope.into_iter().flat_map(|scope| scope.required_ids(agent)) {
                self.record("extension", format!("当前恢复未装配角色扩展「{id}」。"), "使用默认环境，不装配此角色扩展。".into(), None);
            }
            RestoreEnvironment { business: false, chief: false, args: vec!["--extension".into(), entrypoint.to_owned()], connect_bot_entrypoint: entrypoint.to_owned() }
        }

        pub(super) async fn environment_args(&mut self, state: &AppState, selected: EnvironmentSelection<'_>, kind: &str, source: &SourceTask) -> EnvironmentPlan {
            let agent = if kind == "omp" { Agent::Omp } else { Agent::Pi };
            if selected.launch_options.as_ref().is_some_and(|options| options.agent != agent) {
                return Err(("launch-agent-mismatch", "发起时的 agent 类型与所选历史不一致；尚未恢复。".into()));
            }
            let catalog = state.tasks.catalog().map_err(|error| ("connect-bot-unavailable", error.message()))?;
            let connect = catalog.connect_bot(agent).map_err(|error| ("connect-bot-unavailable", error.message()))?;
            connect.check_entrypoint().map_err(|error| ("connect-bot-unavailable", error))?;
            let entrypoint = connect.entrypoint.to_str().ok_or(("connect-bot-unavailable", "connect-bot 入口不是 UTF-8 路径。".to_owned()))?;
            if matches!(source, Some(Ok(task)) if task.agent != agent) {
                return Err(("task-agent-mismatch", "来源 Task 的 agent 类型与所选历史不一致；尚未恢复。".into()));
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
                    match state.delegations.provenance(selected.chat_id) {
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
                    match state.delegations.provenance(selected.chat_id) {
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
                state.runs.chat_association(state, selected.chat_id, source_id, agent).await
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
            let associated_scope = if report { Some(ExtensionScope::from(role.unwrap_or(ExecutionRole::Standalone)).with_chief_report()) }
                else { role.map(ExtensionScope::from) };
            if let Some(options) = selected.launch_options {
                let suite = state.tasks.resolve_environment_suite(options.suite.as_deref(), agent)
                    .map_err(|error| (error.code(), error.message()))?;
                let suite_args = state.tasks.prepare_selected_environment(suite.as_ref(), agent)
                    .map_err(|error| (error.code(), error.message()))?;
                // The recorded role selects extensions, not execution permissions.
                let scope = associated_scope.unwrap_or_else(|| options.role.into());
                let env = self.environment(&catalog, agent, scope, suite_args, &state.herdr);
                let thinking = (options.trigger.thinking != "default").then_some(options.trigger.thinking.as_str());
                return Ok(RestoreEnvironment {
                    business: env.has_business_tools(), chief: false,
                    args: crate::chats::agent_args(&env, options.provider_model.as_deref(), thinking),
                    connect_bot_entrypoint: entrypoint.to_owned(),
                });
            }
            let task = match (source_id, source) {
                (_, Some(Ok(task))) => task,
                (Some(id), Some(Err(TaskError::NotFound))) => return Ok(self.fallback_environment(
                    "来源 Task 已删除", format!("来源 Task 已删除（ID {id}，成功读取存储确认不存在）。"), agent, associated_scope, entrypoint)),
                (Some(id), Some(Err(error))) => return Ok(self.fallback_environment(
                    "无法读取来源 Task", format!("无法读取来源 Task（ID {id}）的会话环境（env config）：{}", error.message()), agent, associated_scope, entrypoint)),
                _ => return Ok(self.fallback_environment(
                    "未记录会话环境配置", "历史记录缺少来源 Task 关联；不按名称、cwd 或当前 Task 推测来源。".into(), agent, associated_scope, entrypoint)),
            };
            let suite = match state.tasks.resolve_environment_suite(task.env.suite.as_deref(), agent) {
                Ok(suite) => suite,
                Err(error) => return Ok(self.fallback_environment(
                    "原 Suite 不可用", format!("来源 Task（ID {}）的 Suite 配置不可用：{}", task.id, error.message()), agent, associated_scope, entrypoint)),
            };
            // A known selection must not turn an unavailable declared resource
            // into an unrelated native environment. No Herdr start has run yet.
            let suite_args = state.tasks.prepare_selected_environment(suite.as_ref(), agent)
                .map_err(|error| (error.code(), error.message()))?;
            let scope = associated_scope.unwrap_or_else(|| ExecutionRole::from(task.task_type).into());
            let env = self.environment(&catalog, agent, scope, suite_args, &state.herdr);
            Ok(RestoreEnvironment {
                business: env.has_business_tools(), chief: false,
                args: crate::chats::agent_launch_args(&env, None), connect_bot_entrypoint: entrypoint.to_owned(),
            })
        }

        fn environment(&mut self, catalog: &crate::tasks::catalog::Catalog, agent: Agent, scope: ExtensionScope, suite_args: Vec<String>, herdr: &crate::herdr::HerdrClient) -> crate::tasks::catalog::ResolvedEnvConfig {
            use crate::tasks::catalog::{ExtensionKind, ResolvedEnvConfig};
            for id in scope.required_ids(agent) {
                if !catalog.extensions.iter().any(|extension| extension.id == id) {
                    self.skip_extension(id, format!("角色扩展「{id}」的当前固定映射缺失。"));
                }
            }
            let mut env = ResolvedEnvConfig {
                suite_args,
                extensions: catalog.extensions.iter()
                    .filter(|extension| extension.applies_to(agent, scope) && extension.kind == ExtensionKind::Fixed)
                    .cloned().collect(),
            };
            crate::herdr::native_status::select_host(herdr, &mut env);
            env.extensions.retain_mut(|extension| extension.is_connect_bot() || match extension.check_entrypoint() {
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

        pub(super) fn restored_message(&self, actual_cwd: &str, fallback: Option<&str>, workspace_kind: &str, workspace_label: &str) -> String {
            use std::fmt::Write as _;

            let mut message = String::new();
            if let Some(source) = fallback {
                let _ = write!(message, "原工作目录不可用，已在{source} `{actual_cwd}` 恢复。");
            }
            if self.has_element("workspace") {
                let prefix = if message.is_empty() { "已恢复到" } else { "目标为" };
                let _ = write!(message, "{prefix}默认 {workspace_kind}「{workspace_label}」。");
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
            value["agentStartOutcome"] = json!(self.start.unwrap_or(crate::chats::ChatLaunchEffect::NotStarted));
            value["fallback"] = json!(self.has_element("workspace") || self.has_element("cwd"));
            value["degradations"] = json!(self.items);
            value
        }

        pub(super) fn unconfirmed(&self, stage: &str, error: &HerdrError, target: Value, agent_name: Option<&str>) -> Result<Value, Error> {
            Err(Error::ResumeFailure(self.response(json!({"outcome":"unconfirmed","stage":stage,"code":"restore-unconfirmed",
                "admissionTimedOut":matches!(error, HerdrError::Timeout(crate::herdr::launch::ADMISSION_WAIT)),
                "target":target,"agentName":agent_name,"detail":error.message(),"message":UNCONFIRMED,
                "progress":{"tabCreated":target.get("tabId").map(|_| true),"startSubmitted":self.start != Some(crate::chats::ChatLaunchEffect::NotStarted),"conversationConfirmed":false,"focused":false},
            }))))
        }

        pub(super) fn saved_file_failed(&self, error: SavedFileError<'_>) -> Result<Value, Error> {
            match error {
                SavedFileError::Missing(file) => self.failure("session", "native-session-file-missing", file,
                    &format!("恢复失败，会话文件不存在：{file}。"), None),
                SavedFileError::Mismatch => self.failure("session", "native-session-mismatch", "记录的文件属于另一个会话。",
                    "恢复失败，记录的文件属于另一个会话。", None),
                SavedFileError::Unreadable(error) => {
                    let detail = error.message();
                    self.failure("session", error.code(), &detail, &format!("恢复失败，无法读取会话文件。{detail}"), None)
                }
            }
        }

        pub(super) fn workspace_failed(&self, herdr: &crate::herdr::HerdrClient, error: HerdrError) -> Result<Value, Error> {
            let kind = herdr.workspace_kind();
            let name = herdr.workspace_name();
            let message = match error.code() {
                "workspace-not-found" => format!("恢复失败，找不到默认 {kind}「{name}」。请在 Herdr 中创建该位置或修改配置。"),
                "workspace-ambiguous" => format!("恢复失败，默认 {kind}「{name}」存在重名。请确保名称唯一。"),
                _ => format!("恢复失败，无法查询 Herdr 目标位置。当前配置的默认 {kind} 为「{name}」。"),
            };
            self.failure("workspace", error.code(), &error.message(), &message, None)
        }

        pub(super) fn failed(&self, stage: &str, code: &str, detail: &str, target: Option<&NavigationTarget>) -> Result<Value, Error> {
            let message: Cow<'_, str> = match (stage, code) {
                ("focus", _) => "会话已恢复，但无法定位到对应终端。请在 Herdr 中查看。".into(),
                (_, "session-occupied" | "chat-occupied") => OCCUPIED.into(),
                (_, "execution-association-invalid" | "chat-role-conflict") => "恢复失败，会话角色与执行记录不一致。".into(),
                (_, "launch-agent-mismatch") => "恢复失败，会话的 Agent 类型与发起记录不一致。".into(),
                (_, "task-agent-mismatch") => "恢复失败，会话的 Agent 类型与来源 Task 不一致。".into(),
                ("settings", "connect-bot-unavailable") => format!("恢复失败，connect-bot 不可用。{detail}").into(),
                ("settings", _) => format!("恢复失败，Suite 不可用。{detail}").into(),
                ("cwd", _) => format!("恢复失败，无法确定可用的工作目录。{detail}。").into(),
                ("tab", _) => "恢复失败，无法创建 Herdr 终端。".into(),
                ("start", _) if self.start == Some(crate::chats::ChatLaunchEffect::Started) =>
                    "agent 已启动但未就绪。请检查终端和 connect-bot 扩展，避免重复启动。".into(),
                ("start", _) => "恢复失败，无法启动 Agent。".into(),
                ("confirm", "native-session-mismatch") => "恢复失败，实际会话与所选记录不一致。".into(),
                _ => "恢复失败，无法验证实际会话。".into(),
            };
            self.failure(stage, code, detail, &message, target)
        }

        fn failure(&self, stage: &str, code: &str, detail: &str, message: &str, target: Option<&NavigationTarget>) -> Result<Value, Error> {
            Err(Error::ResumeFailure(self.response(json!({"outcome":"failed","stage":stage,"code":code,"target":target,
                "detail":detail,"message":message}))))
        }
    }
}


