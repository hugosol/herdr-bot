//! Human-confirmed failure facts; never launches, prompts or stops a Chat.
use super::*;
use super::operation::{Action, Decision};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct FailRequest {
    pub(crate) chat_id: String,
    pub(crate) node_id: String,
    pub(crate) reason: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DispatchFinding {
    Uncertain,
    NotCreated,
    Created,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ReconcileRequest {
    pub(crate) chat_id: String,
    pub(crate) node_id: String,
    pub(crate) finding: DispatchFinding,
    pub(crate) reason: String,
}

pub(crate) async fn manager_reconcile_dispatch(state: AppState, input: ReconcileRequest) -> RunResult {
    operation::execute(state, &input.chat_id, Action::Reconcile { node_id: input.node_id, finding: input.finding, reason: input.reason }).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct RecoverRequest {
    pub(crate) chat_id: String,
    pub(crate) node_id: String,
    pub(crate) confirmed: bool,
    pub(crate) reason: String,
}

pub(crate) async fn manager_recover(state: AppState, input: RecoverRequest) -> RunResult {
    operation::execute(state, &input.chat_id, Action::Recover { node_id: input.node_id, confirmed: input.confirmed, reason: input.reason }).await
}

pub(crate) async fn manager_fail(state: AppState, input: FailRequest) -> RunResult {
    operation::execute(state, &input.chat_id, Action::Fail { node_id: input.node_id, reason: input.reason }).await
}

pub(super) async fn reconcile(state: &AppState, run: &mut Run, node_id: String, finding: DispatchFinding, reason: String) -> Result<Decision, String> {
    if !matches!(run.status.as_str(), "running" | "paused") {
        return Decision::reject("run-terminal", "Run 已结束，不接受状态变更。");
    }
    let Some(node) = run.nodes.get(&node_id) else {
        return Decision::reject("node-unknown", "node 不在本次 Run 中。");
    };
    if node.status != "failed" || !node.failure.as_ref().is_some_and(|failure| failure.stage != "execution") {
        return Decision::reject("node-not-dispatch-failed", "仅派发阶段 failed 可核实；执行失败请 recover 或确认交接后 complete。");
    }
    if reason.trim().is_empty() {
        return Decision::reject("reconciliation-reason-required", "请说明人工核实的事实及依据；不确定时保持 failed。");
    }
    let failure = node.failure.clone();
    let execution = node.execution.clone();
    let changed = match finding {
        DispatchFinding::Uncertain => false,
        DispatchFinding::Created => {
            let Some(effects) = failure.as_ref().and_then(|failure| failure.effects.as_ref()) else {
                return Decision::reject("dispatch-chat-unverified", "缺少已记录派发效果；保持 failed，不猜测身份。");
            };
            let (Some(execution), Some(chat_id), Some(workspace), Some(tab), Some(pane)) = (execution.as_ref(), effects.chat_id.as_ref(), effects.workspace_id.as_ref(), effects.tab_id.as_ref(), effects.pane_id.as_ref()) else {
                return Decision::reject("dispatch-chat-unverified", "缺少原派发受管 Chat 关联；保持 failed，不猜测身份。");
            };
            let native = if execution.end_node {
                let Some(native) = execution.agent().map(|agent| agent.label()).zip(effects.session_id.as_deref()) else {
                    return Decision::reject("dispatch-chat-unverified", "缺少原结束节点的精确原生会话；保持 failed。");
                };
                Some(native)
            } else { None };
            let (target, current) = match state.sessions.target_registration(&state.herdr, chat_id, native).await {
                Ok(Some(registration)) => registration,
                Ok(None) => return Decision::reject("dispatch-chat-unverified", "原派发 Chat 不在线；保持 failed。"),
                Err(error) => return Decision::reject("dispatch-chat-unverified", format!("未确认原 Chat：{}；保持 failed。", error.message())),
            };
            if !crate::zones::same_path(&current.cwd, &execution.zone) || target.location.workspace_id != *workspace
                || target.location.tab_id != *tab || target.location.pane_id != *pane
                || Some(current.agent_type.as_str()) != execution.agent().map(|agent| agent.label())
                || execution.chat().is_some_and(|chat| chat.chat_id != *chat_id)
                || run.chat_claimed_by_other_execution(chat_id, &execution.id) {
                return Decision::reject("dispatch-chat-mismatch", "原 Chat 的身份或 zone 不一致，或已属于其他执行；保持 failed，不替换执行。");
            }
            let chat = ChatReference { chat_id: chat_id.clone(), workspace_id: workspace.clone(), tab_id: tab.clone(), pane_id: pane.clone(),
                agent_name: target.agent_name().unwrap_or(&current.agent_type).to_owned() };
            if let Some(child_id) = execution.child_run_id() {
                let lock = state.runs.operations.lock().await.entry(child_id.clone()).or_default().clone();
                let _child_operation = lock.lock().await;
                let mut child = state.runs.read(state, child_id).await?;
                if !child.parent.as_ref().is_some_and(|parent| parent.run_id == run.id && parent.node_id == node_id && parent.execution_id == execution.id)
                    || Some(child.manager_task_id.as_str()) != execution.task_id()
                    || !crate::zones::same_path(&child.zone, &execution.zone)
                    || child.manager.as_ref().is_some_and(|known| known != &chat) {
                    return Decision::reject("dispatch-child-mismatch", "子 Run 与原父执行或 Chat 不一致；保留失败现场，不替换关联。");
                }
                if child.manager.is_none() {
                    let _membership = authorize_manager(state, run).await.map_err(|_| "原管理者 Chat 已失去当前接入资格。")?;
                    child.manager = Some(chat.clone());
                    save_run(state, &child).await?;
                }
            }
            let node = run.nodes.get_mut(&node_id).unwrap();
            *node.execution.as_mut().unwrap().chat_mut() = Some(chat);
            // Seeing a Chat proves neither delivery nor rejection of its
            // trigger. Preserve the original failure and retry barrier until
            // the input effect itself is known; never replay it here.
            if !effects.input_attempted || effects.input_submitted {
                node.status = "running".into();
                node.failure = None;
            }
            true
        }
        DispatchFinding::NotCreated => {
            if execution.as_ref().and_then(|execution| execution.child_run_id()).is_some()
                || failure.as_ref().and_then(|failure| failure.effects.as_ref()).is_some_and(|effects| effects.child_run_id.is_some()) {
                return Decision::reject("dispatch-child-already-known", "子 Run 已登记；Chat 缺席不代表子 Run 未创建。保留父执行和已有子 Run，不自动重建或重派。");
            }
            if execution.as_ref().and_then(|execution| execution.chat()).is_some() || failure.as_ref().and_then(|failure| failure.effects.as_ref()).is_some_and(|effects| effects.session_id.is_some()) {
                return Decision::reject("dispatch-chat-already-known", "已取得真实 Chat 身份，不能核实为未创建；不要抹除已发生事实。");
            }
            let node = run.nodes.get_mut(&node_id).unwrap();
            node.status = "pending".into();
            node.execution = None;
            node.failure = None;
            true
        }
    };
    let event = serde_json::json!({"id":crate::chats::new_creation_id(),"at":SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64,"actor":run.manager,"action":"reconcile_dispatch","nodeId":node_id,"before":"failed","after":run.nodes[&node_id].status,"finding":finding,"reason":reason,"failure":failure,"execution":execution,"currentExecution":run.nodes[&node_id].execution});
    Ok(if changed { Decision::Commit(event) } else { Decision::HistoryOnly(event) })
}

pub(super) fn recover(run: &mut Run, node_id: String, confirmed: bool, reason: String) -> Result<Decision, String> {
    if !matches!(run.status.as_str(), "running" | "paused") {
        return Decision::reject("run-terminal", "Run 已结束，不接受状态变更。");
    }
    let Some(node) = run.nodes.get(&node_id) else {
        return Decision::reject("node-unknown", "node 不在本次 Run 中。");
    };
    if node.status != "failed" || !node.failure.as_ref().is_some_and(|failure| failure.stage == "execution") || node.execution.as_ref().and_then(|execution| execution.chat()).is_none() {
        return Decision::reject("node-not-recoverable", "仅有关联原 Chat 的执行阶段 failed 可 recover；派发失败请先核实。");
    }
    if !confirmed || reason.trim().is_empty() {
        return Decision::reject("recovery-confirmation-required", "请先由人工确认现场已修复、原 Chat 可继续，并说明依据。");
    }
    let node = run.nodes.get_mut(&node_id).unwrap();
    let failure = node.failure.take();
    node.status = "running".into();
    let event = serde_json::json!({"id":crate::chats::new_creation_id(),"at":SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64,"actor":run.manager,"action":"recover","nodeId":node_id,"before":"failed","after":"running","reason":reason,"failure":failure,"execution":run.nodes[&node_id].execution});
    Ok(Decision::Commit(event))
}

pub(super) fn fail(run: &mut Run, node_id: String, reason: String) -> Result<Decision, String> {
    if !matches!(run.status.as_str(), "running" | "paused") {
        return Decision::reject("run-terminal", "Run 已结束，不接受状态变更。");
    }
    let Some(node) = run.nodes.get(&node_id) else {
        return Decision::reject("node-unknown", "node 不在本次 Run 中。");
    };
    if node.status == "failed" {
        return Ok(Decision::Unchanged);
    }
    if node.status != "running" {
        return Decision::reject("node-not-failable", "仅 running 执行可标记失败；重复 failed 保留首次事实。");
    }
    if reason.trim().is_empty() {
        return Decision::reject("failure-reason-required", "请记录已核实的执行失败原因。");
    }
    let execution = node.execution.as_ref().ok_or("缺少原 execution 关联。")?;
    if execution.script().is_none() && execution.chat().is_none() {
        return Err("执行缺少原 Chat 关联。".into());
    }
    let failure = StartupFailure { stage: "execution".into(), message: reason.clone(), effects: None };
    let node = run.nodes.get_mut(&node_id).unwrap();
    node.status = "failed".into();
    node.failure = Some(failure);
    let event = serde_json::json!({"id":crate::chats::new_creation_id(),"at":SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64,"actor":run.manager,"action":"fail","nodeId":node_id,"before":"running","after":"failed","reason":reason,"failure":run.nodes[&node_id].failure,"execution":run.nodes[&node_id].execution});
    Ok(Decision::Commit(event))
}
