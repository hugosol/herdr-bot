//! A Task delivery commits when its approved, complete report is appended. Only
//! the writer of that report owns notification and closure, even after Resume.
use super::{Action, Content, Error, Outcome, Report, check_content, notify_and_record, now};
use crate::{AppState, chief_delegation::Record, runs::{ApprovalSource, completion::{CloseOutcome, close_agent_sessions}}};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Approval {
    agent_id: String,
    execution_id: String,
    source: ApprovalSource,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Delivery {
    agent_id: String,
    execution_id: String,
    body: Content,
}

pub(super) fn legacy_forbidden() -> Error {
    Error::Forbidden("chief-delivery-required", "本次委派只允许通过 approve_and_report 交付一次。".into())
}

fn execution(state: &AppState, agent: &str, expected: Option<&str>) -> Result<(Record, bool), Error> {
    let (record, automatic) = state.delegations.sender(agent).map_err(Error::Storage)?
        .and_then(|record| record.auto_complete().map(|mode| (record, mode)))
        .ok_or_else(|| Error::Forbidden("chief-report-unassociated", "当前 Agent 没有对应的 Task 委派。".into()))?;
    if expected.is_some_and(|id| id != record.id) {
        return Err(Error::Conflict("delegation-execution-mismatch", "委派执行身份不匹配。".into()));
    }
    Ok((record, automatic))
}

pub(crate) async fn context(state: AppState, input: Action) -> Result<Value, Error> {
    let _membership = state.authorize_agent(&input.agent_id).await.map_err(Error::Authentication)?;
    let (record, automatic) = execution(&state, &input.agent_id, None)?;
    let approved = record.approval_source.is_some();
    let report = if approved {
        state.chief_reports.read().map_err(Error::Storage)?.into_iter().find(|r| r.delegation_id == record.id)
    } else { None };
    let mut result = json!({"executionId": record.id, "autoApproved": automatic, "autoClose": automatic,
        "approved": approved, "approvalSource": record.approval_source, "completed": report.is_some()});
    if let Some(report) = report { result["reportId"] = Value::String(report.id); }
    Ok(result)
}

pub(crate) async fn approve(state: AppState, input: Approval) -> Result<Value, Error> {
    let _membership = state.authorize_agent(&input.agent_id).await.map_err(Error::Authentication)?;
    let (record, automatic) = execution(&state, &input.agent_id, Some(&input.execution_id))?;
    let source = if automatic { ApprovalSource::Auto } else { ApprovalSource::Manual };
    if input.source != source {
        return Err(Error::Conflict("approval-source-mismatch", "批准来源与本次委派的批准模式不符。".into()));
    }
    if record.approval_source.is_none() {
        state.delegations.update_delivery(&record.id, |r| r.approval_source = Some(source)).map_err(Error::Storage)?;
    }
    Ok(json!({"executionId": record.id, "approved": true, "approvalSource": source}))
}

pub(crate) async fn submit(state: AppState, input: Delivery) -> Result<Value, Error> {
    tokio::spawn(commit(state, input)).await.map_err(|_| Error::Internal("report-result-uncertain",
        "请先核实本次委派的交付状态，不要重新执行工作。".into()))?
}

async fn commit(state: AppState, input: Delivery) -> Result<Value, Error> {
    let (report, automatic) = {
        let _membership = state.authorize_agent(&input.agent_id).await.map_err(Error::Authentication)?;
        let (record, automatic) = execution(&state, &input.agent_id, Some(&input.execution_id))?;
        if input.body.result != Outcome::Success {
            return Err(Error::Invalid("success-required", "工作失败或受阻时请留在原会话等待用户介入。".into()));
        }
        if record.approval_source.is_none() {
            return Err(Error::Conflict("approval-required", "本次委派的成果尚未批准。".into()));
        }
        check_content(&input.body)?;
        let report = Report { id: crate::agents::new_launch_id(), at: now(), delegation_id: input.execution_id,
            from: input.agent_id, body: input.body };
        if let Some(saved) = state.chief_reports.save(&report, Some(record.output_rule()))? {
            if saved.body != report.body {
                return Err(Error::Conflict("delivery-completed", "本次委派已经交付，不能覆盖原报告。".into()));
            }
            let notification = state.chief_reports.notification_status(&saved.id);
            return Ok(json!({"saved":true, "completed":true, "report":saved, "notification":notification,
                "autoClose":record.auto_close}));
        }
        (report, automatic)
    };
    let close = async {
        if !automatic { return None; }
        let outcome = match close_agent_sessions(&state, &report.from).await {
            Ok(_) => CloseOutcome::Closed,
            Err((code, message)) => CloseOutcome::Failed { code: code.into(), message },
        };
        if let Err(error) = state.delegations.update_delivery(&report.delegation_id, |r| r.auto_close = Some(outcome.clone())) {
            eprintln!("cannot record auto-close result for {}: {error}", report.delegation_id);
        }
        Some(outcome)
    };
    let (closed, (notification, diagnostic)) = tokio::join!(close, notify_and_record(&state, &report, false));
    Ok(json!({"saved":true, "completed":true, "report":report, "notification":notification,
        "diagnostic":diagnostic, "autoClose":closed}))
}
