//! Resume restores an explicitly selected native record into an unoccupied Chat.
use super::{Error, history::RecordSelector};
use serde_json::Value;
use serde_json::json;
use crate::{AppState, herdr::HerdrError, tasks::{Task, TaskError}};
use std::{collections::HashSet, sync::{Arc, Mutex}};

type SourceTask = Option<Result<Task, TaskError>>;

/// Exact saved Chat identities share a non-waiting permit within one app instance.
/// Only selected history records enter this map; unrelated Chats never share a permit.
#[derive(Default)]
pub(crate) struct ResumeExecutions {
    chats: Mutex<HashSet<String>>,
}

struct ResumePermit {
    executions: Arc<ResumeExecutions>,
    chat_id: String,
}

impl ResumeExecutions {
    fn try_qualify(self: &Arc<Self>, chat_id: &str) -> Option<ResumePermit> {
        let mut chats = self.chats.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if chats.contains(chat_id) { return None; }
        chats.insert(chat_id.to_owned());
        Some(ResumePermit { executions: self.clone(), chat_id: chat_id.to_owned() })
    }
}

impl Drop for ResumePermit {
    fn drop(&mut self) {
        self.executions.chats.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).remove(&self.chat_id);
    }
}

pub(crate) async fn post_resume(state: AppState, request: RecordSelector) -> Result<Value, Error> {
    if !matches!(request.agent_type.as_str(), "omp" | "pi") {
        return Err(Error::Invalid("unsupported-agent", "无法确定受支持的 agent 类型；尚未恢复。".into()));
    }
    let selected = match state.history.selection(&request) {
        Ok(Some(selected)) => selected,
        Ok(None) => return Err(Error::NotFound( "unknown-chat", "找不到所选历史 Chat。".into())),
        Err(error) => return Err(Error::Internal( "history-unreadable", format!("读取历史会话失败：{error}"))),
    };
    let Some(permit) = state.resume_executions.try_qualify(&selected.chat_id) else {
        return Err(Error::Conflict( "resume-in-progress",
            "同一 Chat 已有 Resume 正在执行；本次请求未执行，也不会排队。请等待完成后由用户重新发起。".into()));
    };
    if state.sessions.occupied(&selected.chat_id).await {
        return Err(Error::Conflict("chat-occupied", "Chat 仍有登记（包括离线保留期）；清除登记后才能恢复。".into()));
    }
    let source = match (selected.launch_options.as_ref(), selected.source_task_id.as_deref()) {
        (None, Some(id)) => Some(state.tasks.get(id).await),
        _ => None,
    };
    let known_chief = state.chief.is_known(&selected.chat_id).map_err(Error::Chief)?;
    let chief_claim = if known_chief {
        Some(state.chief.reserve_resume(&selected.chat_id).map_err(Error::Chief)?)
    } else { None };
    // The accepted operation owns its permit, not the HTTP connection. Dropping
    // the request detaches this task rather than releasing a still-active Resume.
    match tokio::spawn(async move {
        let _permit = permit;
        let response = resume_selected(&state, &selected, &source).await;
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

async fn resume_selected(state: &AppState, selected: &crate::chats::history::HistorySelection, source: &SourceTask) -> Result<Value, Error> {
    let kind = match selected.agent_type.as_deref() {
        Some("pi") => "pi",
        Some("omp") => "omp",
        _ => return Err(Error::Invalid( "unsupported-agent", "无法确定受支持的 agent 类型；尚未恢复。".into())),
    };
    restore_history(state, selected, kind, source).await
}

async fn verify_saved_file(file: &str, kind: &str, id: &str) -> Result<bool, (&'static str, String)> {
    match crate::herdr::read_existing_native_id(file, kind).await {
        Ok(Some(file_id)) if file_id == id => Ok(true),
        Ok(Some(_)) => Err(("native-session-mismatch", "历史会话文件属于另一原生对话。".into())),
        Ok(None) => Ok(false),
        Err(error) => Err((error.code(), format!("读取历史会话文件失败：{}", error.message()))),
    }
}

pub(super) async fn retro_input(state: &AppState, selector: &RecordSelector, input: &str) -> Result<String, Error> {
    let kind = selector.agent_type.as_str();
    let index = match kind {
        "pi" => 0,
        "omp" => 1,
        _ => return Err(Error::Invalid("unsupported-agent", "所选历史记录的 agent 类型不受支持。".into())),
    };
    let selected = state.history.selection(selector)
        .map_err(|error| Error::Internal("history-unreadable", format!("读取历史会话失败：{error}")))?
        .ok_or_else(|| Error::NotFound("unknown-chat", "找不到所选历史 Chat 的原生记录。".into()))?;
    let id = state.herdr.selected_native_id(kind, &selected).await
        .map_err(|error| Error::Invalid(error.code(), error.message()))?;
    let file = selected.session_file.as_deref().or_else(|| std::path::Path::new(&selected.session_id).is_absolute().then_some(selected.session_id.as_str()));
    let reference = if let Some(file) = file {
        match verify_saved_file(file, kind, &id).await {
            Ok(true) => format!("原生会话文件：{}", json!(file)),
            Ok(false) => return Err(Error::NotFound("native-session-file-missing", "所选原生会话文件不存在。".into())),
            Err((code, message)) => return Err(Error::Invalid(code, message)),
        }
    } else {
        let directory = state.native_session_directories[index].as_deref()
            .ok_or_else(|| Error::NotFound("native-session-file-missing", "没有所选原生会话文件或配置的目录。".into()))?;
        format!("仅在原生会话目录 {} 中查找完全匹配此 ID 的记录（必须校验文件头）；没有匹配时停止。", json!(directory))
    };
    Ok(format!("用户补充的复盘方向（不改变目标）：\n{input}\n\n复盘目标仅为服务器验证属于所选 Chat 的这一条记录。Agent：{kind}，原生 ID：{}。{reference}", json!(id)))
}

fn agent_label(kind: &str) -> &'static str {
    if kind == "omp" { "OMP" } else { "Pi" }
}

async fn restore_history(state: &AppState, selected: &crate::chats::history::HistorySelection, kind: &'static str, source: &SourceTask) -> Result<Value, Error> {
    let mut feedback = degradation::Feedback::for_host(state.herdr.workspace_kind());
    restore_with_feedback(state, selected, kind, source, &mut feedback).await
}

async fn restore_with_feedback(state: &AppState, selected: &crate::chats::history::HistorySelection, kind: &'static str, source: &SourceTask, feedback: &mut degradation::Feedback) -> Result<Value, Error> {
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
    let (id, load) = match feedback.native_load(&state.herdr, selected, kind).await {
        Ok(identity) => identity,
        Err((code, message)) => return restore_failure(feedback, label, "session", code, &message, None),
    };
    let environment = match feedback.environment_args(state, selected, kind, source).await {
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
    let name = selected.session_name.as_deref().unwrap_or(if kind == "omp" { "Resume OMP Chat" } else { "Resume Pi Chat" });
    state.chief.restoring_effect(&selected.chat_id, false).map_err(Error::Chief)?;
    let restored_chat = match startup::restore(&state.herdr, &state.launches,
        Destination { workspace: &workspace.id, cwd, title: name, kind }, &selected.chat_id, &id, load, environment).await
    {
        Ok(restored_chat) => restored_chat,
        Err(RestoreError::Start(start)) => {
            let (stage, error, target) = match start {
                StartError::Tab(error) => ("tab", error, None),
                StartError::Agent { target, error } => ("start", error, Some(target)),
            };
            if matches!(error, HerdrError::Timeout(_)) {
                let (location, alias) = match &target {
                    Some(target) => (json!(target.location), target.agent_name()),
                    None => (json!({"workspaceId":workspace.id}), None),
                };
                return startup_unconfirmed(feedback, label, stage, &error.message(), location, alias);
            }
            if matches!(error, HerdrError::CommandFailed { .. } | HerdrError::NotStarted(_)) {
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
    feedback.response(true, json!({"outcome":"restored","stage":"focused","target":target.location,"matchCount":0,"actualCwd":actual_cwd,
        "chatId":selected.chat_id,"sessionId":id,"message":format!("已确认恢复同一 {label} 原生对话、完成 Chat 接入并定位到 Herdr 目标，实际工作目录：{actual_cwd}。不表示 Windows 窗口已置前。{trigger_feedback}") }))
}

// Recovery policy and feedback live together, independently of history enrichment.
// Recording a degradation means its replacement strategy has actually been selected.
mod degradation {
    use super::*;
    use serde::Serialize;
    use crate::{chats::startup::RestoreEnvironment, tasks::{Agent, catalog::ExecutionRole}};

    fn role_extension_ids(agent: Agent, role: ExecutionRole) -> &'static [&'static str] {
        use ExecutionRole::{Chief, ChiefDelegated, Manager, NestedManager, Node, Standalone};
        match (agent, role) {
            (_, Standalone | Chief) => &[],
            (Agent::Omp, Manager) => &["omp-manager-chat"],
            (Agent::Omp, Node) => &["omp-node-chat"],
            (Agent::Omp, NestedManager) => &["omp-manager-chat", "omp-node-chat"],
            (Agent::Omp, ChiefDelegated) => &["omp-chief-report"],
            (Agent::Pi, Manager) => &["pi-manager-chat"],
            (Agent::Pi, Node) => &["pi-node-chat"],
            (Agent::Pi, NestedManager) => &["pi-manager-chat", "pi-node-chat"],
            (Agent::Pi, ChiefDelegated) => &["pi-chief-report"],
        }
    }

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

        fn fallback_environment(&mut self, reason: String, agent: Agent, associated_role: Option<ExecutionRole>, entrypoint: &str) -> RestoreEnvironment {
            self.record("extensions", reason,
                "保持 agent 原生默认扩展发现，并显式加载必需的 connect-bot；不回放来源 Task 的其他扩展或 Suite 资源。".into());
            for id in associated_role.into_iter().flat_map(|role| role_extension_ids(agent, role)) {
                self.record("extension", format!("当前恢复未装配角色扩展「{id}」。"), "不改变原执行归属。".into());
            }
            RestoreEnvironment { args: vec!["--extension".into(), entrypoint.to_owned()], connect_bot_entrypoint: entrypoint.to_owned() }
        }

        pub(super) async fn environment_args(&mut self, state: &AppState, selected: &crate::chats::history::HistorySelection, kind: &str, source: &SourceTask) -> Result<RestoreEnvironment, (&'static str, String)> {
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
            // Execution ownership comes from saved Chat identity even when the
            // current environment cannot be read or assembled.
            let source_id = selected.source_task_id.as_deref();
            let associated_role = match state.runs.chat_role(state, &selected.chat_id, source_id, agent).await
                .map_err(|message| ("execution-association-invalid", message))? {
                Some(role) => Some(role),
                None => state.delegations.sender(&selected.chat_id)
                    .map_err(|error| ("chief-delegation-storage", error.to_string()))?
                    .filter(|record| record.run_id.is_none())
                    .map(|_| ExecutionRole::ChiefDelegated),
            };
            if let Some(options) = &selected.launch_options {
                let suite = state.tasks.resolve_environment_suite(options.suite.as_deref(), agent)
                    .map_err(|error| (error.code(), error.message()))?;
                let suite_args = state.tasks.prepare_selected_environment(suite.as_ref(), agent)
                    .map_err(|error| (error.code(), error.message()))?;
                // The recorded role selects extensions, not execution permissions.
                let role = associated_role.unwrap_or(options.role);
                let env = self.environment(&catalog, agent, role, suite_args, &state.herdr);
                let thinking = (options.trigger.thinking != "default").then_some(options.trigger.thinking.as_str());
                return Ok(RestoreEnvironment {
                    args: crate::chats::agent_args(&env, options.provider_model.as_deref(), thinking),
                    connect_bot_entrypoint: entrypoint.to_owned(),
                });
            }
            let task = match (source_id, source) {
                (_, Some(Ok(task))) => task,
                (Some(id), Some(Err(TaskError::NotFound))) => return Ok(self.fallback_environment(
                    format!("来源 Task 已删除（ID {id}，成功读取存储确认不存在）。"), agent, associated_role, entrypoint)),
                (Some(id), Some(Err(error))) => return Ok(self.fallback_environment(
                    format!("无法读取来源 Task（ID {id}）的会话环境（env config）：{}", error.message()), agent, associated_role, entrypoint)),
                _ => return Ok(self.fallback_environment(
                    "历史记录缺少来源 Task 关联；不按名称、cwd 或当前 Task 推测来源。".into(), agent, associated_role, entrypoint)),
            };
            let suite = match state.tasks.resolve_environment_suite(task.env.suite.as_deref(), agent) {
                Ok(suite) => suite,
                Err(error) => return Ok(self.fallback_environment(
                    format!("来源 Task（ID {}）的 Suite 配置不可用：{}", task.id, error.message()), agent, associated_role, entrypoint)),
            };
            // A known selection must not turn an unavailable declared resource
            // into an unrelated native environment. No Herdr start has run yet.
            let suite_args = state.tasks.prepare_selected_environment(suite.as_ref(), agent)
                .map_err(|error| (error.code(), error.message()))?;
            let role = associated_role.unwrap_or_else(|| task.task_type.into());
            let env = self.environment(&catalog, agent, role, suite_args, &state.herdr);
            Ok(RestoreEnvironment {
                args: crate::chats::agent_launch_args(&env, None), connect_bot_entrypoint: entrypoint.to_owned(),
            })
        }

        fn environment(&mut self, catalog: &crate::tasks::catalog::Catalog, agent: Agent, role: ExecutionRole, suite_args: Vec<String>, herdr: &crate::herdr::HerdrClient) -> crate::tasks::catalog::ResolvedEnvConfig {
            use crate::tasks::catalog::{ExtensionKind, ResolvedEnvConfig};
            for &id in role_extension_ids(agent, role) {
                if !catalog.extensions.iter().any(|extension| extension.id == id) {
                    self.record("extension", format!("角色扩展「{id}」的当前固定映射缺失。"), "跳过此扩展；保留其余可用项，仍关闭扩展自动发现。".into());
                }
            }
            let mut env = ResolvedEnvConfig {
                suite_args,
                extensions: catalog.extensions.iter()
                    .filter(|extension| extension.applies_to(agent, role) && extension.kind == ExtensionKind::Fixed)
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

        pub(super) async fn native_load(&mut self, herdr: &crate::herdr::HerdrClient, selected: &crate::chats::history::HistorySelection, kind: &str) -> Result<(String, String), (&'static str, String)> {
            let is_path = std::path::Path::new(&selected.session_id).is_absolute();
            let id = herdr.selected_native_id(kind, selected).await.map_err(|error| (error.code(), error.message()))?.into_owned();
            let reason = if let Some(file) = selected.session_file.as_deref() {
                if verify_saved_file(file, kind, &id).await? { return Ok((id, file.to_owned())); }
                format!("找不到历史会话文件 {file}。")
            } else if is_path {
                return Ok((id, selected.session_id.clone()));
            } else { "历史记录未提供会话文件。".into() };
            self.record("session-file", reason, format!("仅使用精确原生 ID {id} 加载同一对话；不扫描、改写或修复原生文件。"));
            Ok((id.clone(), id))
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
        "message":format!("{label} 启动结果未确认（{stage} 阶段等待超时）：{detail} 创建 Tab 或提交启动命令不等于已确认加载正确对话并完成聚焦，不能据此判断未启动。已取得的目标保留供检查，不自动关闭、终止、再次创建、启动或提交输入。请检查 Herdr 与当前 Chat 接入状态；本次操作不会重试。")
    }))
}

fn restore_failure(feedback: &degradation::Feedback, label: &str, stage: &str, code: &str, message: &str, target: Option<&crate::herdr::NavigationTarget>) -> Result<Value, Error> {
    feedback.response(false, json!({"outcome":"failed","stage":stage,"code":code,"target":target,
        "message":format!("{label} 恢复在 {stage} 阶段失败：{message} 尚未确认恢复成功；已创建的目标保留供检查，不自动另开或提交输入。") }))
}


