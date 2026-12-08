//! Reports are append-only facts. Delivery and diagnostics cannot undo a save.
use super::*;
use crate::report_delivery::{SavedReport, SubmitError, save_and_notify};

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Report {
    pub id: String,
    pub r#type: String,
    pub at: u64,
    pub run_id: String,
    pub node_id: String,
    pub execution_id: String,
    pub from: Option<ChatReference>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<ScriptSource>,
    pub to: ChatReference,
    pub body: String,
    // Absence is retained for historical reports, never interpreted as true.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can_complete: Option<bool>,
    #[serde(default, deserialize_with = "crate::scheduler::object_array")]
    pub outputs: Vec<crate::scheduler::maps::ResolvedFile>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
pub enum ScriptSource {
    #[serde(rename = "typescript")]
    Typescript { script: String },
    #[serde(rename = "rust_script")]
    RustScript { #[serde(rename = "rustScript")] rust_script: String },
}

pub(super) async fn read(state: &AppState, run: &Run) -> Result<Vec<Report>, String> {
    let paths = Runs::paths(state, &run.id);
    let reports = state.runs.files.with_async(&paths.clone(), move |access| Box::pin(async move {
        access.read_jsonl::<Report>(&paths[2])
    })).await.map_err(|e| e.to_string())??;
    for report in &reports {
        if report.run_id != run.id { return Err("报告 Run 归属不一致。".into()); }
        let execution = run.nodes.get(&report.node_id).and_then(|node| node.executions().find(|execution| execution.id == report.execution_id));
        match execution.map(|execution| &execution.target) {
            Some(ExecutionTarget::Script(script)) if report.from.is_none() && report.source.as_ref().is_some_and(|source| matches!(source, ScriptSource::Typescript { script: path } if path == &script.script)) => {},
            Some(ExecutionTarget::LegacyScript(script)) if report.from.is_none() && report.source.as_ref().is_some_and(|source| matches!(source, ScriptSource::RustScript { rust_script } if rust_script == &script.rust_script)) => {},
            // Legacy Chat reports remain readable even when retained execution or
            // Chat associations are incomplete. New submissions authenticate the
            // actual sender before saving; script provenance is never inferred.
            Some(ExecutionTarget::Chat(_)) | None if report.source.is_none() && report.from.is_some() => {},
            _ => return Err("报告来源与所属 execution 类型、能力或真实 Chat 不一致。".into()),
        }
    }
    Ok(reports)
}

pub(super) async fn summary(state: &AppState, run: &Run, include_reports: bool) -> Result<serde_json::Value, String> {
    let reports = read(state, run).await?;
    let mut pending = BTreeMap::new();
    for report in &reports {
        if run.nodes.get(&report.node_id).is_some_and(|node| {
            (node.status == "running" || (node.status == "failed" && node.failure.as_ref().is_some_and(|f| f.stage == "execution")))
                && node.execution.as_ref().is_some_and(|execution| execution.id == report.execution_id)
        }) {
            pending.insert(&report.node_id, &report.id);
        }
    }
    let mut value = serde_json::json!({"pendingReports":pending});
    if include_reports { value["reports"] = serde_json::to_value(&reports).map_err(|e| e.to_string())?; }
    Ok(value)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ReportRequest {
    pub(crate) chat_id: String,
    pub(crate) body: String,
    pub(crate) can_complete: bool,
    #[serde(default, deserialize_with = "crate::scheduler::object_array")]
    pub(crate) outputs: Vec<crate::scheduler::maps::ResolvedFile>,
}

// Retained execution identities may append history, never control current work.
async fn node_run(state: &AppState, chat_id: &str) -> Result<(Run, String, String), RunError> {
    drop(state.authorize_agent(chat_id).await.map_err(RunError::Authentication)?);
    let ids: Vec<_> = state.runs.active.lock().await.keys().cloned().collect();
    let mut matched = None;
    let mut managers = Vec::new();
    let mut read_error = None;
    for id in ids {
        let run = match state.runs.read(state, &id).await {
            Ok(run) => run,
            Err(message) => {
                read_error.get_or_insert(message);
                continue;
            }
        };
        if run.manager.as_ref().is_some_and(|chat| chat.chat_id == chat_id) {
            managers.push(run.clone());
        }
        for (node_id, node) in &run.nodes {
            for execution in node.executions() {
                if execution.chat().is_some_and(|chat| chat.chat_id == chat_id) {
                    if execution.end_node {
                        return Err(error(FailureKind::Forbidden, "end-node-no-authority", "end Chat 不具有节点报告权限。"));
                    }
                    if matched.is_some() {
                        return Err(error(FailureKind::Forbidden, "node-ambiguous", "原生身份关联不唯一。"));
                    }
                    matched = Some((run.clone(), node_id.clone(), execution.id.clone()));
                }
            }
        }
    }
    let child_execution = matched.as_ref().is_some_and(|(parent, node_id, execution_id)|
        parent.nodes[node_id].executions().any(|execution| execution.id == *execution_id && execution.child_run_id().is_some()));
    if child_execution && managers.is_empty() {
        return Err(error(FailureKind::Forbidden, "node-role-invalid", "子 Run 缺少对应管理者真实 Chat 关联。"));
    }
    if !managers.is_empty() {
        let authorized = managers.len() == 1 && matched.as_ref().is_some_and(|(parent, node_id, execution_id)| {
            parent.nodes[node_id].executions().find(|execution| execution.id == *execution_id)
                .is_some_and(|execution| nested_pair(&managers[0], parent, node_id, execution))
        });
        let source_valid = if let Some((parent, node_id, execution_id)) = &matched {
            if let Some(execution) = parent.nodes[node_id].executions().find(|execution| execution.id == *execution_id) {
                nested_source(state, &managers[0], execution).await
            } else { false }
        } else { false };
        if !authorized || !source_valid { return Err(error(FailureKind::Forbidden, "node-role-invalid", "管理者身份没有唯一合法的父执行关联。")); }
    }
    matched.ok_or_else(|| match read_error {
        Some(message) => error(FailureKind::Failed, "run-read-failed", &message),
        None => error(FailureKind::Forbidden, "node-unassociated", "当前原生身份没有唯一的当前节点执行归属。"),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ContextRequest {
    pub(crate) chat_id: String,
}

pub(crate) async fn node_context(state: AppState, input: ContextRequest) -> RunResult {
    #[cfg(windows)]
    {
        if let Some(result) = crate::pi_durable::native::node_context(&state, &input.chat_id).await { return result; }
        if let Some(result) = crate::pi_durable::workflow::node_context(&state, &input.chat_id).await { return result; }
    }
    let (run, node_id, execution_id) = match node_run(&state, &input.chat_id).await {
        Ok(binding) => binding,
        Err(response) => return Err(response),
    };
    let Some(execution) = run.nodes[&node_id].executions().find(|execution| execution.id == execution_id) else {
        return Err(error(FailureKind::Forbidden, "node-unassociated", "当前原生身份没有唯一的节点执行归属。"));
    };
    let _membership = state.authorize_agent(&input.chat_id).await.map_err(RunError::Authentication)?;
    Ok(RunOutcome::Value(serde_json::json!({"runId":run.id,"nodeId":node_id,"executionId":execution_id,"autoApproved":execution.auto_approved,"approved":execution.approved,"approvalSource":execution.approval_source})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ApproveRequest {
    pub(crate) chat_id: String,
    pub(crate) execution_id: String,
    pub(crate) source: ApprovalSource,
}

// Native confirmation happens in the official host, never while holding a Run
// permit. The execution ID comes from context, not a model-selected target.
pub(crate) async fn node_approve(state: AppState, input: ApproveRequest) -> RunResult {
    #[cfg(windows)]
    {
        if let Some(result) = crate::pi_durable::native::node_approve(&state, &input.chat_id, &input.execution_id, input.source).await { return result; }
        if let Some(result) = crate::pi_durable::workflow::node_approve(&state, &input.chat_id, &input.execution_id, input.source).await { return result; }
    }
    let (binding, node_id, execution_id) = node_run(&state, &input.chat_id).await?;
    if input.execution_id != execution_id {
        return Err(error(FailureKind::Invalid, "approval-execution-mismatch", "确认所针对的执行与会话归属不一致。"));
    }
    let work = tokio::spawn(async move {
        let lock = state.runs.operations.lock().await.entry(binding.id.clone()).or_default().clone();
        let _operation = lock.lock().await;
        let mut run = state.runs.read(&state, &binding.id).await
            .map_err(|message| error(FailureKind::Failed, "run-read-failed", &message))?;
        if !matches!(run.status.as_str(), "running" | "paused") {
            return Err(error(FailureKind::Invalid, "run-terminal", "Run 已结束，不接受批准。"));
        }
        let node = run.nodes.get_mut(&node_id).ok_or_else(|| error(FailureKind::Forbidden, "node-unassociated", "节点关联已改变。"))?;
        let execution = node.execution.as_mut().filter(|execution| execution.id == execution_id && execution.chat().is_some_and(|chat| chat.chat_id == input.chat_id))
            .ok_or_else(|| error(FailureKind::Invalid, "approval-execution-stale", "该确认不属于当前执行；请重新取得上下文。"))?;
        if execution.end_node || !matches!(node.status.as_str(), "running" | "failed") || node.failure.as_ref().is_some_and(|failure| failure.stage != "execution") {
            return Err(error(FailureKind::Invalid, "node-not-approvable", "当前节点不能批准。"));
        }
        if let Some(child_id) = execution.child_run_id() {
            let child = state.runs.read(&state, child_id).await
                .map_err(|message| error(FailureKind::Failed, "child-run-read-failed", &message))?;
            if child.status != "completed" || child.finished.is_none() {
                return Err(error(FailureKind::Invalid, "child-run-not-finished", "子 Run 必须显式 finish 后才能批准父节点整体成果。"));
            }
        }
        let expected = if execution.auto_approved { ApprovalSource::Auto } else { ApprovalSource::Manual };
        if input.source != expected {
            return Err(error(FailureKind::Invalid, "approval-source-mismatch", "批准来源必须与本次执行冻结的模式一致。"));
        }
        let _membership = state.authorize_agent(&input.chat_id).await.map_err(RunError::Authentication)?;
        let changed = !execution.approved;
        if changed {
            execution.approved = true;
            execution.approval_source = Some(input.source);
            save_run(&state, &run).await.map_err(|message| error(FailureKind::Failed, "approval-save-failed", &message))?;
        }
        Ok(RunOutcome::Value(serde_json::json!({"runId":run.id,"nodeId":node_id,"executionId":execution_id,"autoApproved":expected == ApprovalSource::Auto,"approved":true,"approvalSource":input.source,"changed":changed})))
    }).await;
    work.map_err(|join| error(FailureKind::Failed, "approval-internal", &join.to_string()))?
}

pub(crate) async fn node_report(state: AppState, input: ReportRequest) -> RunResult {
    if state.caller_chat() != input.chat_id { return Err(RunError::Authentication(crate::sessions::SessionEventError::InvalidCredentials)); }
    #[cfg(windows)]
    {
        if let Some(result) = crate::pi_durable::native::node_report(&state, &input.chat_id, &input.body, input.can_complete, &input.outputs).await { return result; }
        if let Some(result) = crate::pi_durable::workflow::node_report(&state, &input.chat_id, &input.body, input.can_complete, &input.outputs).await { return result; }
    }
    let mut ids = std::collections::BTreeSet::new();
    for file in &input.outputs {
        if file.id.trim().is_empty() || !ids.insert(&file.id) {
            return Err(error(FailureKind::Invalid, "invalid-output-id", "输出 ID 必须非空且不得重复。"));
        }
        if file.path.contains('\0') || !std::path::Path::new(&file.path).is_absolute() {
            return Err(error(FailureKind::Invalid, "invalid-output-path", &format!("输出 {} 必须使用本机绝对文件地址。", file.id)));
        }
    }
    let (run, node_id, execution_id) = match node_run(&state, &input.chat_id).await {
        Ok(binding) => binding,
        Err(response) => return Err(response),
    };
    let execution = run.nodes[&node_id].executions().find(|execution| execution.id == execution_id).unwrap();
    let Some(output_rule) = execution.output_rule.as_ref() else {
        return Err(error(FailureKind::Invalid, "output-rule-unknown", "历史执行没有已知的冻结 outputRule，不能提交新报告。"));
    };
    let outputs = if let Some(child_id) = execution.child_run_id() {
        if !input.outputs.is_empty() {
            return Err(error(FailureKind::Invalid, "child-output-override", "子 Run 的文件成果来自已完成 Run 的 mapOutput，不接受报告填入地址。"));
        }
        if input.can_complete {
            let child = state.runs.read(&state, child_id).await
                .map_err(|message| error(FailureKind::Failed, "child-run-read-failed", &message))?;
            if child.status != "completed" || child.finished.is_none() {
                return Err(error(FailureKind::Invalid, "child-run-not-finished", "子 Run 必须显式 finish 后才能提交 canComplete=true；进展报告请使用 false。"));
            }
            let mut files = child.map_output.files;
            let mut outputs = Vec::with_capacity(output_rule.len());
            for rule in output_rule {
                let index = files.iter().position(|file| file.id == rule.id)
                    .ok_or_else(|| error(FailureKind::Invalid, "child-output-missing", &format!("子 Run 未保存父执行所需的公开文件成果 {}。", rule.id)))?;
                outputs.push(files.swap_remove(index));
            }
            outputs
        } else {
            Vec::new()
        }
    } else {
        if input.outputs.iter().any(|file| !output_rule.iter().any(|rule| rule.id == file.id)) {
            return Err(error(FailureKind::Invalid, "undeclared-output", "输出 ID 未在当前执行的 output_rule 中声明。"));
        }
        input.outputs
    };
    let work = submit(state, run.id, node_id, execution_id, ReportSubmission {
        origin: ReportOrigin::Chat(input.chat_id), body: input.body, can_complete: input.can_complete, outputs,
    }).await;
    match work {
        Ok(submitted) => Ok(RunOutcome::Value(serde_json::json!({"saved":true,"report":submitted.report,"notification":submitted.notification,"diagnostic":submitted.diagnostic,"guidance":"报告已保存。不要仅因通知失败重复 report；报告不等于完成，管理者仍须显式交接。"}))),
        Err(SubmitError::Save(message)) => Err(RunError::Failed(serde_json::json!({"code":"report-save-failed","message":message,"saved":false,"notification":{"status":"not-attempted"}}))),
        Err(SubmitError::Authentication(error)) => Err(RunError::Authentication(error)),
        Err(SubmitError::Internal(join)) => Err(error(FailureKind::Failed, "report-internal", &join.to_string())),
    }
}

pub(super) enum ReportOrigin { Chat(String), Script(Lifecycle) }
pub(super) struct ReportSubmission {
    pub origin: ReportOrigin,
    pub body: String,
    pub can_complete: bool,
    pub outputs: Vec<crate::scheduler::maps::ResolvedFile>,
}

// Both real origins use one report authority, output validation and delivery.
// No business or file coordination spans the external notification.
pub(super) async fn submit(state: AppState, run_id: String, node_id: String, execution_id: String, input: ReportSubmission) -> Result<crate::report_delivery::SubmittedReport<Report>, SubmitError> {
    save_and_notify(state.herdr.clone(), async move {
        let (report, parent_call_id) = {
            let lock = state.runs.operations.lock().await.entry(run_id.clone()).or_default().clone();
            let _operation = lock.lock().await;
            let mut run = state.runs.read(&state, &run_id).await?;
            let parent_call_id = run.parent.as_ref().map(|parent| parent.execution_id.clone());
            let node = run.nodes.get_mut(&node_id).ok_or("node 关联已改变。")?;
            let execution = node.execution.iter_mut().chain(node.previous_executions.iter_mut().filter_map(|fact| fact.execution.as_mut())).find(|execution| execution.id == execution_id).ok_or("执行关联已改变。")?;
            let rules = execution.output_rule.as_ref().ok_or("缺少冻结输出规则。")?;
            let mut ids = std::collections::BTreeSet::new();
            for file in &input.outputs {
                if file.id.trim().is_empty() || !ids.insert(&file.id) || !rules.iter().any(|rule| rule.id == file.id) {
                    return Err("输出 ID 未声明或在同份报告重复。".into());
                }
                if file.path.contains('\0') || !std::path::Path::new(&file.path).is_absolute() { return Err("输出必须为本机绝对路径。".into()); }
            }
            let membership = match &input.origin {
                ReportOrigin::Chat(chat_id) => Some(state.authorize_agent(chat_id).await?),
                ReportOrigin::Script(_) => None,
            };
            let (from, source, lifecycle_changed) = match input.origin {
                ReportOrigin::Chat(chat_id) => (Some(execution.chat().filter(|chat| chat.chat_id == chat_id).ok_or("当前执行关联已改变。")?.clone()), None, false),
                ReportOrigin::Script(lifecycle) => {
                    let ExecutionTarget::Script(script) = &mut execution.target else { return Err("脚本报告不能归属 Chat 执行。".into()); };
                    let succeeded = matches!(lifecycle, Lifecycle::Succeeded { .. });
                    script.lifecycle = lifecycle;
                    let source = ScriptSource::Typescript { script: script.script.clone() };
                    if succeeded && input.can_complete {
                        execution.approved = true;
                        execution.approval_source = Some(ApprovalSource::Auto);
                    }
                    (None, Some(source), true)
                }
            };
            if lifecycle_changed { save_run(&state, &run).await?; }
            let target = run.manager.as_ref().ok_or("本 Run 缺少管理者真实 Chat 关联。")?;
            let report = Report {
                id: crate::chats::new_creation_id(), r#type: "report".into(),
                at: SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64,
                run_id: run.id.clone(), node_id, execution_id,
                from, source, to: target.clone(), body: input.body,
                can_complete: Some(input.can_complete), outputs: input.outputs,
            };
            let paths = Runs::paths(&state, &run.id);
            let owned = state.clone();
            let report = state.runs.files.with_async(&paths.clone(), move |access| Box::pin(async move {
                access.append_jsonl::<Report>(&paths[2], &report)?;
                owned.runs.changed(&run.id, true).await;
                Ok::<_, String>(report)
            })).await.map_err(|e| e.to_string())??;
            drop(membership);
            (report, parent_call_id)
        };
        #[cfg(not(windows))]
        let _ = &parent_call_id;
        let text = format!("Workflow report\nRun: {}\nnode: {}\nReport: {}\n\n{}", report.run_id, report.node_id, report.id, report.body);
        let diagnostic = serde_json::json!({"event":"workflow-report-delivery","runId":report.run_id,"reportId":report.id,"targetChat":report.to});
        // Resolve the exact manager only after committing the report. A failed
        // lookup or failed send never changes or schedules the saved report.
        #[cfg(windows)]
        {
            if let Some(notification) = crate::pi_durable::native::deliver_workflow_report(
                &state, &report.to.chat_id, parent_call_id.as_deref(), &report.id, &text).await
            {
                return Ok(SavedReport { report, target: Err(notification), text, diagnostic });
            }
        }
        let target = report.to.live_target(&state).await
            .map_err(|error| crate::report_delivery::Notification::not_attempted(format!("未确认已保存报告的管理者目标：{error:?}")));
        Ok(SavedReport { report, target, text, diagnostic })
    }).await
}
