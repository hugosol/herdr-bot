//! Immutable chief reports. Delegation provenance grants sender eligibility;
//! current chief authority chooses the recipient, independently of the report.
pub(crate) mod delivery;

use crate::{AppState, files::FileStore, report_delivery::Notification, sessions::input::Recipient};
use crate::scheduler::{maps::{OutputRule, ResolvedFile}, object_array};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{collections::BTreeSet, io, path::{Path, PathBuf}, time::{SystemTime, UNIX_EPOCH}};

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Content {
    pub(crate) background: String,
    pub(crate) execution: String,
    pub(crate) result: Outcome,
    pub(crate) summary: String,
    pub(crate) deliverables: Vec<String>,
    pub(crate) pending_decisions: Vec<String>,
    #[serde(default, deserialize_with = "object_array")]
    pub(crate) outputs: Vec<ResolvedFile>,
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Outcome { Success, Failure, Blocked }

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Report {
    pub(crate) id: String,
    pub(crate) at: u64,
    pub(crate) delegation_id: String,
    pub(crate) from: String,
    pub(crate) body: Content,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Receipt {
    report_id: String,
    pub(crate) agent_id: String,
    pub(crate) claim_id: String,
    at: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NotificationRecord {
    report_id: String,
    notification: serde_json::Value,
}

pub(crate) struct Reports { file: PathBuf, receipts: PathBuf, notifications: PathBuf, files: FileStore }
impl Reports {
    pub(crate) fn new(directory: &std::path::Path) -> Self {
        Self {
            file: directory.join("session-history.chief-reports.jsonl"),
            receipts: directory.join("session-history.chief-reports.receipts.jsonl"),
            notifications: directory.join("session-history.chief-reports.notifications.jsonl"),
            files: FileStore,
        }
    }
    fn read(&self) -> io::Result<Vec<Report>> {
        self.files.with(std::slice::from_ref(&self.file), |access| {
            if !access.try_exists(&self.file)? { return Ok(Vec::new()); }
            access.read_jsonl(&self.file).map_err(io::Error::other)
        })?
    }
    pub(crate) fn receipt(&self, id: &str) -> io::Result<Option<Receipt>> {
        let file = &self.receipts;
        self.files.with(std::slice::from_ref(file), |access| {
            if !access.try_exists(file)? { return Ok(None); }
            let receipts: Vec<Receipt> = access.read_jsonl(file).map_err(io::Error::other)?;
            Ok(receipts.into_iter().find(|receipt| receipt.report_id == id))
        })?
    }
    pub(crate) fn receive(&self, id: &str, claim: &crate::chief::Claim) -> io::Result<(Receipt, bool)> {
        let file = &self.receipts;
        self.files.with(std::slice::from_ref(file), |access| {
            if access.try_exists(file)? {
                let receipts: Vec<Receipt> = access.read_jsonl(file).map_err(io::Error::other)?;
                if let Some(receipt) = receipts.into_iter().find(|receipt| receipt.report_id == id) {
                    return Ok((receipt, false));
                }
            } else {
                if let Some(parent) = file.parent() { access.create_dir_all(parent)?; }
                access.create(file, b"")?;
            }
            let receipt = Receipt {
                report_id: id.into(), agent_id: claim.agent_id.clone().expect("qualified chief"),
                claim_id: claim.claim_id.clone(), at: now(),
            };
            access.append_jsonl::<Receipt>(file, &receipt).map_err(io::Error::other)?;
            Ok((receipt, true))
        })?
    }
    fn record_notification(&self, id: &str, notification: &Notification) -> io::Result<()> {
        let file = &self.notifications;
        self.files.with(std::slice::from_ref(file), |access| {
            if !access.try_exists(file)? { access.create(file, b"")?; }
            let record = json!({"reportId":id,"notification":notification});
            access.append_jsonl::<NotificationRecord>(file, &record).map_err(io::Error::other)
        })?
    }
    fn notification_status(&self, id: &str) -> Option<serde_json::Value> {
        self.last_notification(id).unwrap_or_else(|_| Some(json!({"status":"uncertain",
            "reason":"无法读取通知结果；原报告仍已保存，不要自动重发。"})))
    }
    fn last_notification(&self, id: &str) -> io::Result<Option<serde_json::Value>> {
        let file = &self.notifications;
        self.files.with(std::slice::from_ref(file), |access| {
            if !access.try_exists(file)? { return Ok(None); }
            let records: Vec<NotificationRecord> = access.read_jsonl(file).map_err(io::Error::other)?;
            Ok(records.into_iter().rev().find(|record| record.report_id == id).map(|record| record.notification))
        })?
    }
    fn save(&self, report: &Report, single: Option<&[OutputRule]>) -> Result<Option<Report>, Error> {
        let failed = |error: io::Error| Error::Save(error.to_string());
        self.files.with(std::slice::from_ref(&self.file), |access| {
            if !access.try_exists(&self.file).map_err(failed)? {
                if let Some(parent) = self.file.parent() { access.create_dir_all(parent).map_err(failed)?; }
                access.create(&self.file, b"").map_err(failed)?;
            }
            access.append_jsonl_checked(&self.file, report, |reports: Vec<Report>| {
                if let Some(outputs) = single {
                    // A replay must still work after an output has moved or disappeared.
                    if let Some(saved) = reports.into_iter().find(|r| r.delegation_id == report.delegation_id) {
                        return Ok(Some(saved));
                    }
                    check_task_outputs(outputs, &report.body)?;
                }
                Ok(None)
            }, Error::Save)
        }).map_err(failed)?
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Submission { agent_id: String, body: Content }

fn check_output_file(file: &ResolvedFile) -> Result<(), Error> {
    if file.path.contains('\0') || !Path::new(&file.path).is_absolute() {
        return Err(Error::Invalid("invalid-output-path", format!("输出 {} 必须使用本机绝对文件地址。", file.id)));
    }
    crate::runs::preflight::check_input_file(&file.path)
        .map_err(|error| Error::Invalid("output-unreadable", format!("输出 {}：{error}", file.id)))
}

fn check_task_outputs(rules: &[OutputRule], body: &Content) -> Result<(), Error> {
    let mut ids = BTreeSet::new();
    for file in &body.outputs {
        if file.id.trim().is_empty() || !ids.insert(file.id.as_str()) {
            return Err(Error::Invalid("invalid-output-id", "输出 ID 必须非空且不得重复。".into()));
        }
        if !rules.iter().any(|rule| rule.id == file.id) {
            return Err(Error::Invalid("undeclared-output", format!("本次委派未要求文件输出 {}。", file.id)));
        }
        check_output_file(file)?;
    }
    if matches!(body.result, Outcome::Success) {
        if let Some(missing) = rules.iter().find(|rule| !ids.contains(rule.id.as_str())) {
            return Err(Error::Invalid("output-missing", format!("缺少本次委派要求的文件输出 {}。", missing.id)));
        }
    }
    Ok(())
}

async fn map_outputs(
    state: &AppState,
    run_id: &str,
    rules: &[OutputRule],
    input: &Submission,
) -> Result<Vec<ResolvedFile>, Error> {
    if !input.body.outputs.is_empty() {
        return Err(Error::Invalid("map-output-override", "Map 文件成果由已结束 Run 的 mapOutput 提供，不接受报告填入地址。".into()));
    }
    // Reporting a failure, or a success without a file handoff, does not end
    // the Run or require it to be ended.
    if rules.is_empty() || !matches!(input.body.result, Outcome::Success) {
        return Ok(Vec::new());
    }
    crate::runs::validate_id(run_id).map_err(|_| Error::Internal("map-run-association-invalid", "委派记录中的 Run ID 无效。".into()))?;
    let run = state.runs.read(state, run_id).await
        .map_err(|message| Error::Internal("map-run-read-failed", message))?;
    if !matches!(&run.origin, crate::runs::prelaunch::Origin::Chief { delegation_id } if delegation_id == run_id)
        || !run.manager.as_ref().is_some_and(|manager| manager.agent_id == input.agent_id) {
        return Err(Error::Internal("map-run-association-invalid", "委派记录与 Run 的真实管理者关联不一致。".into()));
    }
    if run.status != "completed" || run.finished.is_none() {
        return Err(Error::Invalid("map-run-not-finished", "交付公开文件成果前须显式 finish 本次 Map Run。".into()));
    }
    let mut files = run.map_output.files;
    let mut outputs = Vec::with_capacity(rules.len());
    for rule in rules {
        let index = files.iter().position(|file| file.id == rule.id)
            .ok_or_else(|| Error::Invalid("output-missing", format!("Run 未保存本次委派所需的公开文件输出 {}。", rule.id)))?;
        let file = files.swap_remove(index);
        check_output_file(&file)?;
        outputs.push(file);
    }
    Ok(outputs)
}

pub(crate) fn check_content(content: &Content) -> Result<(), Error> {
    if [&content.background, &content.execution, &content.summary].iter().any(|text| text.trim().is_empty()) {
        return Err(Error::Invalid("invalid-report", "报告必须保留需求背景、执行对象及结果说明。".into()));
    }
    Ok(())
}

pub(crate) async fn submit(state: AppState, mut input: Submission) -> Result<serde_json::Value, Error> {
    drop(state.authorize_agent(&input.agent_id).await.map_err(Error::Authentication)?);
    check_content(&input.body)?;
    let delegation_id = if let Some(delegation) = state.delegations.sender(&input.agent_id).map_err(Error::Storage)? {
        if delegation.auto_complete().is_some() { return Err(delivery::legacy_forbidden()); }
        if let Some(run_id) = &delegation.run_id {
            input.body.outputs = map_outputs(&state, run_id, delegation.output_rule(), &input).await?;
        } else {
            check_task_outputs(delegation.output_rule(), &input.body)?;
        }
        delegation.id
    } else {
        return Err(Error::Forbidden("chief-report-unassociated", "只有 chief 实际委派的独立 Agent 或直接 Map manager 可以提交 chief 报告。".into()));
    };
    let report = Report {
        id: crate::agents::new_launch_id(), at: now(), delegation_id, from: input.agent_id, body: input.body,
    };
    save_and_notify(state, report, false).await
}

// Once accepted, the operation outlives the HTTP connection. No file guard is
// held across delivery and a diagnostic failure cannot undo or repeat the save.
async fn save_and_notify(state: AppState, report: Report, resend: bool) -> Result<serde_json::Value, Error> {
    tokio::spawn(async move {
        {
            let _membership = state.authorize_agent(&report.from).await.map_err(Error::Authentication)?;
            let delegation = check_sender(&state, &report, &report.from)?;
            if delegation.auto_complete().is_some() { return Err(delivery::legacy_forbidden()); }
            if !resend {
                state.chief_reports.save(&report, None)?;
            }
        }
        let (notification, diagnostic) = notify_and_record(&state, &report, resend).await;
        let mut result = json!({"saved":true,"report":report,"notification":notification,"diagnostic":diagnostic,
            "guidance":"报告已保存。通知不代表可靠接收、呈现、用户已读或业务验收；不要因失败或结果不确定重新提交报告，系统不会自动重投。"});
        if resend {
            let receipt = state.chief_reports.receipt(&report.id).map_err(Error::Storage)?;
            result["received"] = json!(receipt.is_some());
            result["receipt"] = json!(receipt);
            result["guidance"] = json!("原报告保持不变。已接收不代表已呈现、用户已读或验收；不会自动重投。呈现中断时请用户在当前 chief 明确要求查看。");
        }
        Ok(result)
    }).await.map_err(|_| Error::Internal("report-result-uncertain", "无法确认报告操作结果；请先读取已保存报告，不要重新提交。".into()))?
}

async fn notify_and_record(state: &AppState, report: &Report, resend: bool) -> (Notification, serde_json::Value) {
    let notification = notify(state, report).await;
    let recorded = state.chief_reports.record_notification(&report.id, &notification).is_ok();
    let diagnostic = notification.diagnose(report, resend, recorded);
    (notification, diagnostic)
}

async fn notify(state: &AppState, report: &Report) -> Notification {
    match state.chief_reports.receipt(&report.id) {
        Ok(Some(_)) => return Notification::not_attempted("报告已可靠接收；未再次通知，也不表示已呈现或验收。"),
        Ok(None) => {},
        Err(_) => return Notification::not_attempted("无法核实持久接收状态；未通知。"),
    }
    let claim = match state.chief.current() {
        Ok(Some(claim)) if claim.phase == "registered" => claim,
        Ok(_) => return Notification::not_attempted("没有可接收的当前 chief；报告仍已保存。"),
        Err(_) => return Notification::not_attempted("无法读取当前 chief 权威；未通知。"),
    };
    if claim.durable {
        #[cfg(windows)]
        if let Some(notification) = crate::pi_durable::native::deliver_chief(state, report, &claim).await {
            return notification;
        }
        return Notification::not_attempted("当前 durable chief 不可用；未通知。");
    }
    let agent_id = claim.agent_id.as_deref().expect("registered chief");
    let text = format!("Chief report\nReport: {}\n\n{}", report.id, serde_json::to_string_pretty(report).expect("report serialization"));
    let result = state.sessions.send_input_if(Recipient::Business(agent_id), &text, || {
        state.chief.authorize(agent_id, |current| {
            if current.claim_id != claim.claim_id { return Ok(false); }
            Ok(state.chief_reports.receipt(&report.id)?.is_none())
        }).unwrap_or(false)
    }).await;
    Notification::from_input(result)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Filter { agent_id: Option<String> }
pub(crate) async fn list(state: &AppState, filter: Filter) -> Result<serde_json::Value, Error> {
    match state.chief_reports.read() {
        Ok(reports) => Ok(json!({"reports":reports.into_iter().filter(|report| filter.agent_id.as_ref().is_none_or(|id| id == &report.from)).collect::<Vec<_>>()})),
        Err(error) => Err(Error::Storage(error)),
    }
}
pub(crate) async fn get(state: &AppState, id: String) -> Result<serde_json::Value, Error> {
    match state.chief_reports.read() {
        Ok(reports) => match reports.into_iter().find(|report| report.id == id) {
            Some(report) => Ok(serde_json::to_value(report).expect("report serialization")),
            None => Err(Error::NotFound( "chief-report-not-found", "报告不存在。".into())),
        },
        Err(error) => Err(Error::Storage(error)),
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Action { agent_id: String }

pub(crate) fn find(state: &AppState, id: &str) -> Result<Report, Error> {
    state.chief_reports.read().map_err(Error::Storage)?.into_iter().find(|report| report.id == id)
        .ok_or_else(|| Error::NotFound("chief-report-not-found", "报告不存在。".into()))
}

pub(crate) async fn agent_get(state: &AppState, id: &str) -> Result<serde_json::Value, Error> {
    let agent_id = state.caller_agent();
    let _membership = state.authorize_agent(agent_id).await.map_err(Error::Authentication)?;
    let report = find(state, id)?;
    check_sender(state, &report, agent_id)?;
    Ok(serde_json::to_value(report).expect("report serialization"))
}

fn check_sender(state: &AppState, report: &Report, agent_id: &str) -> Result<crate::chief_delegation::Record, Error> {
    if report.from == agent_id {
        let delegation = state.delegations.sender(agent_id).map_err(Error::Storage)?;
        if let Some(record) = delegation.filter(|d| report.delegation_id == d.id) { return Ok(record); }
    }
    Err(Error::Forbidden("chief-report-unassociated", "只有原被委派 Agent 可以核实并重发原报告。".into()))
}

pub(crate) async fn receipt(state: &AppState, id: String) -> Result<serde_json::Value, Error> {
    if let Err(error) = find(&state, &id) { return Err(error); }
    match state.chief_reports.receipt(&id) {
        Ok(receipt) => {
            Ok(json!({"received":receipt.is_some(),"receipt":receipt}))
        }
        Err(error) => Err(Error::Storage(error)),
    }
}

pub(crate) async fn receive(state: AppState, id: String, input: Action) -> Result<serde_json::Value, Error> {
    let _membership = state.authorize_agent(&input.agent_id).await.map_err(Error::Authentication)?;
    let report = match find(&state, &id) { Ok(report) => report, Err(error) => return Err(error) };
    // Chief replacement and receipt commit share this linearization point. A
    // response lost after commit does not authorize processing a second time.
    match state.chief.authorize(&input.agent_id, |claim| {
        if claim.durable { return Err(crate::chief::Error::NotCurrent); }
        state.chief_reports.receive(&id, claim).map_err(crate::chief::Error::from)
    }) {
        Ok((receipt, process)) => Ok(json!({"received":true,"process":process,"receipt":receipt,"report":report,
            "guidance":"接收已持久保存，不代表已呈现、用户已读或验收。仅 process=true 授权本次处理；重复接收不得自动呈现。呈现中断后由用户明确要求查看原报告。"})),
        Err(error) => Err(Error::Chief(error)),
    }
}

/// Explicit user-requested recovery, never scheduled on start/resume. Reading
/// is not another receive grant and cannot change an existing receipt.
pub(crate) async fn view(state: AppState, id: String, input: Action) -> Result<serde_json::Value, Error> {
    let _membership = state.authorize_agent(&input.agent_id).await.map_err(Error::Authentication)?;
    if state.chief.qualify(&input.agent_id).map_err(Error::Chief)?.durable {
        return Err(Error::Chief(crate::chief::Error::NotCurrent));
    }
    explicit_view(&state, &id)
}

pub(crate) fn explicit_view(state: &AppState, id: &str) -> Result<serde_json::Value, Error> {
    let report = find(state, id)?;
    let receipt = state.chief_reports.receipt(id).map_err(Error::Storage)?;
    let notification = state.chief_reports.notification_status(id);
    Ok(json!({"report":report,"notification":notification,"received":receipt.is_some(),"receipt":receipt,"process":false,
        "guidance":"这是用户明确请求查看的原报告，不是自动补投或再次接收授权；接收记录不代表已呈现、已读或验收。需理解文件成果时，按 outputs 中的实际地址读取文件，不根据 ID 猜测内容。"}))
}

pub(crate) async fn resend(state: AppState, id: String, input: Action) -> Result<serde_json::Value, Error> {
    // No body, recipient or new identity is accepted: approval refers to this
    // exact saved report. Revised content requires a separate approved submit.
    let report = {
        let _membership = state.authorize_agent(&input.agent_id).await.map_err(Error::Authentication)?;
        let report = find(&state, &id)?;
        check_sender(&state, &report, &input.agent_id)?;
        report
    };
    save_and_notify(state, report, true).await
}

fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64 }

#[derive(Debug)]
pub(crate) enum Error {
    Conflict(&'static str, String),
    Invalid(&'static str, String), Forbidden(&'static str, String), NotFound(&'static str, String), Internal(&'static str, String),
    Storage(io::Error), Chief(crate::chief::Error), Save(String), Authentication(crate::sessions::SessionEventError),
}
