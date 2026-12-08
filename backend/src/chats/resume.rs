//! Restore a selected native record with native and, when needed, business admission.
use super::{Error, history::{HistorySelection, LaunchOptions, LaunchOrigin, RecordSelector}, startup::RestoreEnvironment};
use serde_json::Value;
use serde_json::json;
use crate::{AppState, herdr::HerdrError, tasks::{Task, TaskError}};
use std::sync::{Arc, Mutex};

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

    pub(super) async fn plans_business(self, state: &AppState, kind: &str) -> bool {
        if !matches!(kind, "omp" | "pi") || (self.launch_options.is_none() && self.source_task_id.is_none()) { return false; }
        let source = self.source(state).await;
        degradation::Feedback::default().environment_args(state, self, kind, &source).await
            .is_ok_and(|environment| environment.business)
    }
}

type EnvironmentPlan = Result<RestoreEnvironment, (&'static str, String)>;

pub(crate) async fn post_resume(state: AppState, request: RecordSelector) -> Result<Value, Error> {
    let kind = match request.agent_type.as_str() {
        "pi" => "pi",
        "omp" => "omp",
        _ => return Err(Error::Invalid("unsupported-agent", "无法确定受支持的 agent 类型；尚未恢复。".into())),
    };
    let selected = match state.history.selection(&request) {
        Ok(Some(selected)) => selected,
        Ok(None) => return Err(Error::NotFound( "unknown-chat", "找不到所选历史 Chat。".into())),
        Err(error) => return Err(Error::Internal( "history-unreadable", format!("读取历史会话失败：{error}"))),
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
            "所选会话或所属 Chat 已有冲突的 Resume 正在执行；本次请求不会排队。".into()));
    };
    if let Err(error) = state.sessions.check_occupancy(&selected.chat_id, kind, &selected.session_id, business).await {
        let (code, message) = error.launch_denial().expect("occupancy denial");
        return Err(Error::Conflict(code, format!("{message}包括离线保留期；清除登记后才能恢复。")));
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
        Err(_) => Err(Error::Internal( "resume-result-unavailable",
            "无法确认 Resume 执行结果；请检查 Herdr 后再重试。".into())),
    }
}

async fn verified_saved_file<'a>(selected: &'a super::history::HistorySelection, kind: &str) -> Result<Option<&'a str>, (&'static str, String)> {
    let Some(file) = selected.session_file.as_deref().or(selected.startup_identity_path.as_deref())
        .or_else(|| std::path::Path::new(&selected.session_id).is_absolute().then_some(selected.session_id.as_str()))
        else { return Ok(None); };
    match crate::herdr::read_existing_native_id(file, kind).await {
        Ok(Some(file_id)) if file_id == selected.session_id => Ok(Some(file)),
        Ok(Some(_)) => Err(("native-session-mismatch", "历史会话文件属于另一原生对话。".into())),
        Ok(None) => Err(("native-session-file-missing", format!("所选历史会话文件不存在：{file}。"))),
        Err(error) => Err((error.code(), format!("读取历史会话文件失败：{}", error.message()))),
    }
}

pub(super) async fn retro_input(state: &AppState, selector: &RecordSelector, input: &str) -> Result<String, Error> {
    let kind = selector.agent_type.as_str();
    if !matches!(kind, "pi" | "omp") {
        return Err(Error::Invalid("unsupported-agent", "所选历史记录的 agent 类型不受支持。".into()));
    }
    let selected = state.history.selection(selector)
        .map_err(|error| Error::Internal("history-unreadable", format!("读取历史会话失败：{error}")))?
        .ok_or_else(|| Error::NotFound("unknown-chat", "找不到所选历史 Chat 的原生记录。".into()))?;
    let file = match verified_saved_file(&selected, kind).await {
        Ok(Some(file)) => file,
        Ok(None) => return Err(Error::NotFound("native-session-file-missing", "所选记录未保存可核验的原生会话文件。".into())),
        Err((code @ "native-session-file-missing", message)) => return Err(Error::NotFound(code, message)),
        Err((code, message)) => return Err(Error::Invalid(code, message)),
    };
    Ok(format!("用户补充的复盘方向（不改变目标）：\n{input}\n\n复盘目标仅为服务器验证属于所选 Chat 的这一条记录。Agent：{kind}，原生 ID：{}。原生会话文件：{}。读取时核对文件头中的原生 ID；不一致时停止。", json!(selected.session_id), json!(file)))
}

fn agent_label(kind: &str) -> &'static str {
    if kind == "omp" { "OMP" } else { "Pi" }
}

async fn restore_history(state: &AppState, selected: &HistorySelection, kind: &'static str, environment: EnvironmentPlan, settings: degradation::Feedback) -> Result<Value, Error> {
    let mut feedback = degradation::Feedback::for_host(state.herdr.workspace_kind());
    restore_with_feedback(state, selected, kind, environment, settings, &mut feedback).await
}

async fn restore_with_feedback(state: &AppState, selected: &HistorySelection, kind: &'static str, environment: EnvironmentPlan, settings: degradation::Feedback, feedback: &mut degradation::Feedback) -> Result<Value, Error> {
    use super::startup::{self, Destination, RestoreError, StartError};
    let label = agent_label(kind);
    let scenario = crate::herdr::placement::Scenario::Resume {
        historical_cwd: selected.cwd.as_deref(),
        original_workspace_id: selected.original_workspace_id.as_deref(),
        git_timeout: state.git_timeout,
    };
    let mut placement = match scenario.directory(&state.herdr).await {
        Ok(placement) => placement,
        Err(error) => return restore_failure(feedback, label, "cwd", error.code(), &error.message(), None),
    };
    if let Some(item) = placement.degradation.take() {
        feedback.record(item.element, item.reason, item.strategy);
    }
    let cwd = placement.directory.as_deref();
    let id = selected.session_id.as_str();
    let load = match verified_saved_file(selected, kind).await {
        Ok(Some(file)) => file,
        Ok(None) => {
            feedback.record("session-file", "历史记录未提供会话文件。".into(),
                format!("使用所选原生 ID {id} 请求恢复；实际运行身份另行核验，不改写或修复原生文件。"));
            id
        }
        Err((code, message)) => return restore_failure(feedback, label, "session", code, &message, None),
    };
    feedback.add_settings(settings);
    let environment = match environment {
        Ok(environment) => environment,
        Err((code, message)) => return restore_failure(feedback, label, "settings", code, &message, None),
    };

    let mapped = match placement.workspace(&state.herdr).await {
        Ok(mapped) => mapped,
        Err(error) => return restore_failure(feedback, label, "workspace", error.code(), &error.message(), None),
    };
    if let Some(item) = mapped.degradation {
        feedback.record(item.element, item.reason, item.strategy);
    }
    let workspace = mapped.workspace;
    let name = selected.display_title.as_deref().unwrap_or(if kind == "omp" { "Resume OMP Chat" } else { "Resume Pi Chat" });
    let restores_chief = environment.chief;
    if restores_chief { state.chief.restoring_effect(&selected.chat_id, false).map_err(Error::Chief)?; }
    let restored_chat = match startup::restore(&state.herdr, &state.launches,
        Destination { workspace: &workspace.id, cwd, title: name, kind }, &selected.chat_id, id, load, environment).await
    {
        Ok(restored_chat) => restored_chat,
        Err(RestoreError::Start { error: start, effect }) => {
            let (stage, error, target) = match start {
                StartError::Tab(error) => ("tab", error, None),
                StartError::Agent { target, error } => ("start", error, Some(target)),
            };
            if effect == super::ChatLaunchEffect::Unknown || matches!(error, HerdrError::Timeout(_)) {
                let (location, alias) = match &target {
                    Some(target) => (json!(target.location), target.agent_name()),
                    None => (json!({"workspaceId":workspace.id}), None),
                };
                return startup_unconfirmed(feedback, label, stage, &error.message(), location, alias);
            }
            if restores_chief && effect == super::ChatLaunchEffect::NotStarted {
                state.chief.restoring_effect(&selected.chat_id, true).map_err(Error::Chief)?;
            }
            return restore_failure(feedback, label, stage, error.code(), &error.message(), target.as_ref().map(|target| &target.location));
        }
        Err(RestoreError::Unconfirmed { target, detail }) => {
            return startup_unconfirmed(feedback, label, "confirm", &detail, json!(target.location), target.agent_name());
        }
        Err(RestoreError::Confirm { target, error }) => {
            return restore_failure(feedback, label, "confirm", error.code(), &error.message(), Some(&target.location));
        }
        Err(RestoreError::Focus { target, error }) => {
            return restore_failure(feedback, label, "focus", error.code(), &error.message(), Some(&target.location));
        }
    };
    let target = &restored_chat.target;
    let actual_cwd = &restored_chat.actual_cwd;
    let trigger_feedback = if selected.launch_options.is_some() { "未重放初始 prompt、Skill 或输入。" }
        else { "未重放发起配置或提交输入。" };
    let restored_identity = if restored_chat.session_id == id {
        format!("已确认恢复同一 {label} 原生对话")
    } else {
        format!("已确认续接所选 {label} 对话，实际原生会话：{}", restored_chat.session_id)
    };
    feedback.response(true, json!({"outcome":"restored","stage":"focused","target":target.location,"matchCount":0,"actualCwd":actual_cwd,
        "chatId":selected.chat_id,"sessionId":restored_chat.session_id,"sessionFile":restored_chat.session_file,
        "requestedSessionId":id,"message":format!("{restored_identity}、完成 Chat 接入并定位到 Herdr 目标，实际工作目录：{actual_cwd}。不表示 Windows 窗口已置前。{trigger_feedback}") }))
}

// Recovery policy and feedback live together, independently of history enrichment.
// Recording a degradation means its replacement strategy has actually been selected.
mod degradation {
    use super::*;
    use serde::Serialize;
    use crate::tasks::{Agent, catalog::{ExecutionRole, ExtensionScope}};

    #[derive(Serialize)]
    struct Item {
        element: &'static str,
        reason: String,
        strategy: String,
    }

    #[derive(Default)]
    pub(super) struct Feedback { items: Vec<Item>, workspace_kind: &'static str }

    impl Feedback {
        pub(super) fn for_host(workspace_kind: &'static str) -> Self { Self { items: Vec::new(), workspace_kind } }

        pub(super) fn record(&mut self, element: &'static str, reason: String, strategy: String) {
            self.items.push(Item { element, reason, strategy });
        }

        pub(super) fn add_settings(&mut self, settings: Self) { self.items.extend(settings.items); }

        fn fallback_environment(&mut self, reason: String, agent: Agent, associated_scope: Option<ExtensionScope>, entrypoint: &str) -> RestoreEnvironment {
            self.record("extensions", reason,
                "保持 agent 原生默认扩展发现，并显式加载必需的 connect-bot；不回放来源 Task 的其他扩展或 Suite 资源。".into());
            for id in associated_scope.into_iter().flat_map(|scope| scope.required_ids(agent)) {
                self.record("extension", format!("当前恢复未装配角色扩展「{id}」。"), "不改变原执行归属。".into());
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
                                "按普通会话恢复；chief 报告扩展可能缺失。".into());
                            None
                        }
                    },
                (None, Some(id)) if matches!(recorded_role, None | Some(ExecutionRole::Standalone | ExecutionRole::Manager)) =>
                    match state.delegations.provenance(selected.chat_id) {
                        Ok(record) => record.filter(|record| record.source_task_id() == id),
                        Err(error) => {
                            self.record("delegation", format!("无法读取委派来源：{error}。"),
                                "按普通会话恢复；chief 报告扩展可能缺失。".into());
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
                    business: env.has_business_tools(), chief: env.has_chief_tools(),
                    args: crate::chats::agent_args(&env, options.provider_model.as_deref(), thinking),
                    connect_bot_entrypoint: entrypoint.to_owned(),
                });
            }
            let task = match (source_id, source) {
                (_, Some(Ok(task))) => task,
                (Some(id), Some(Err(TaskError::NotFound))) => return Ok(self.fallback_environment(
                    format!("来源 Task 已删除（ID {id}，成功读取存储确认不存在）。"), agent, associated_scope, entrypoint)),
                (Some(id), Some(Err(error))) => return Ok(self.fallback_environment(
                    format!("无法读取来源 Task（ID {id}）的会话环境（env config）：{}", error.message()), agent, associated_scope, entrypoint)),
                _ => return Ok(self.fallback_environment(
                    "历史记录缺少来源 Task 关联；不按名称、cwd 或当前 Task 推测来源。".into(), agent, associated_scope, entrypoint)),
            };
            let suite = match state.tasks.resolve_environment_suite(task.env.suite.as_deref(), agent) {
                Ok(suite) => suite,
                Err(error) => return Ok(self.fallback_environment(
                    format!("来源 Task（ID {}）的 Suite 配置不可用：{}", task.id, error.message()), agent, associated_scope, entrypoint)),
            };
            // A known selection must not turn an unavailable declared resource
            // into an unrelated native environment. No Herdr start has run yet.
            let suite_args = state.tasks.prepare_selected_environment(suite.as_ref(), agent)
                .map_err(|error| (error.code(), error.message()))?;
            let scope = associated_scope.unwrap_or_else(|| ExecutionRole::from(task.task_type).into());
            let env = self.environment(&catalog, agent, scope, suite_args, &state.herdr);
            Ok(RestoreEnvironment {
                business: env.has_business_tools(), chief: env.has_chief_tools(),
                args: crate::chats::agent_launch_args(&env, None), connect_bot_entrypoint: entrypoint.to_owned(),
            })
        }

        fn environment(&mut self, catalog: &crate::tasks::catalog::Catalog, agent: Agent, scope: ExtensionScope, suite_args: Vec<String>, herdr: &crate::herdr::HerdrClient) -> crate::tasks::catalog::ResolvedEnvConfig {
            use crate::tasks::catalog::{ExtensionKind, ResolvedEnvConfig};
            for id in scope.required_ids(agent) {
                if !catalog.extensions.iter().any(|extension| extension.id == id) {
                    self.record("extension", format!("角色扩展「{id}」的当前固定映射缺失。"), "跳过此扩展；保留其余可用项，仍关闭扩展自动发现。".into());
                }
            }
            let mut env = ResolvedEnvConfig {
                suite_args,
                extensions: catalog.extensions.iter()
                    .filter(|extension| extension.applies_to(agent, scope) && extension.kind == ExtensionKind::Fixed)
                    .cloned().collect(),
            };
            crate::herdr::native_status::select_host(herdr, &mut env);
            env.extensions.retain(|extension| extension.is_connect_bot() || match extension.check_entrypoint() {
                Ok(()) => true,
                Err(reason) => {
                    self.record("extension", reason, "跳过此扩展；保留其余可用项，仍关闭扩展自动发现。".into());
                    false
                }
            });
            env
        }

        pub(super) fn response(&self, success: bool, mut value: serde_json::Value) -> Result<Value, Error> {
            value["fallback"] = json!(self.items.iter().any(|item| matches!(item.element, "workspace" | "cwd")));
            value["degradations"] = json!(self.items);
            if value["outcome"] == "restored" && !self.items.iter().any(|item| item.element == "workspace") {
                value["message"] = json!(format!("已在原 {} 恢复；{}", self.workspace_kind, value["message"].as_str().unwrap_or_default()));
            }
            if !self.items.is_empty() {
                let mut message = String::from("恢复存在降级：");
                for item in &self.items {
                    message.push_str(&item.reason);
                    message.push(' ');
                    message.push_str(&item.strategy);
                    message.push(' ');
                }
                message.push_str(value["message"].as_str().unwrap_or_default());
                value["message"] = json!(message);
            }
            if success { Ok(value) } else { Err(Error::ResumeFailure(value)) }
        }
    }
}

fn startup_unconfirmed(feedback: &degradation::Feedback, label: &str, stage: &str, detail: &str, target: serde_json::Value, agent_name: Option<&str>) -> Result<Value, Error> {
    feedback.response(false, json!({"outcome":"unconfirmed","stage":stage,"code":"restore-unconfirmed",
        "target":target,"agentName":agent_name,
        "progress":{"tabCreated":(stage != "tab").then_some(true),"startSubmitted":stage != "tab","conversationConfirmed":false,"focused":false},
        "message":format!("{label} 启动结果未确认（{stage} 阶段）：{detail} 创建 Tab 或提交启动命令不等于已确认加载正确对话并完成聚焦，不能据此判断未启动。已取得的目标保留供检查，不自动关闭、终止、再次创建、启动或提交输入。请检查 Herdr 与当前 Chat 接入状态；本次操作不会重试。")
    }))
}

fn restore_failure(feedback: &degradation::Feedback, label: &str, stage: &str, code: &str, message: &str, target: Option<&crate::herdr::NavigationTarget>) -> Result<Value, Error> {
    feedback.response(false, json!({"outcome":"failed","stage":stage,"code":code,"target":target,
        "message":format!("{label} 恢复在 {stage} 阶段失败：{message} 尚未确认恢复成功；已创建的目标保留供检查，不自动另开或提交输入。") }))
}


