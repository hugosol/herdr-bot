//! Immutable chief reports. Delegation provenance grants sender eligibility;
//! current chief authority chooses the recipient, independently of the report.
use crate::{AppState, files::FileStore, report_delivery::{Notification, SavedReport, SubmitError, save_and_notify}};
use crate::scheduler::{maps::{OutputRule, ResolvedFile}, object_array};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{collections::BTreeSet, io, path::{Path, PathBuf}, time::{SystemTime, UNIX_EPOCH}};

#[derive(Clone, Serialize, Deserialize)]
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
#[derive(Clone, Serialize, Deserialize)]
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
    pub(crate) chat_id: String,
    pub(crate) claim_id: String,
    at: u64,
}

pub(crate) struct Reports { file: PathBuf, files: FileStore }
impl Reports {
    pub(crate) fn new(file: PathBuf) -> Self { Self { file, files: FileStore } }
    fn read(&self) -> io::Result<Vec<Report>> {
        self.files.with(std::slice::from_ref(&self.file), |access| {
            if !access.try_exists(&self.file)? { return Ok(Vec::new()); }
            access.read_jsonl(&self.file).map_err(io::Error::other)
        })?
    }
    pub(crate) fn receipt(&self, id: &str) -> io::Result<Option<Receipt>> {
        let file = self.file.with_extension("receipts.jsonl");
        self.files.with(std::slice::from_ref(&file), |access| {
            if !access.try_exists(&file)? { return Ok(None); }
            let receipts: Vec<Receipt> = access.read_jsonl(&file).map_err(io::Error::other)?;
            Ok(receipts.into_iter().find(|receipt| receipt.report_id == id))
        })?
    }
    pub(crate) fn receive(&self, id: &str, claim: &crate::chief::Claim) -> io::Result<(Receipt, bool)> {
        let file = self.file.with_extension("receipts.jsonl");
        self.files.with(std::slice::from_ref(&file), |access| {
            if access.try_exists(&file)? {
                let receipts: Vec<Receipt> = access.read_jsonl(&file).map_err(io::Error::other)?;
                if let Some(receipt) = receipts.into_iter().find(|receipt| receipt.report_id == id) {
                    return Ok((receipt, false));
                }
            } else {
                if let Some(parent) = file.parent() { access.create_dir_all(parent)?; }
                access.create(&file, b"")?;
            }
            let receipt = Receipt {
                report_id: id.into(), chat_id: claim.chat_id.clone().expect("qualified chief"),
                claim_id: claim.claim_id.clone(), at: now(),
            };
            access.append_jsonl::<Receipt>(&file, &receipt).map_err(io::Error::other)?;
            Ok((receipt, true))
        })?
    }
    fn save(&self, report: &Report, replay: bool) -> io::Result<Option<Report>> {
        self.files.with(std::slice::from_ref(&self.file), |access| {
            if let Some(parent) = self.file.parent() { access.create_dir_all(parent)?; }
            if !access.try_exists(&self.file)? { access.create(&self.file, b"")?; }
            else if replay {
                let reports: Vec<Report> = access.read_jsonl(&self.file).map_err(io::Error::other)?;
                if let Some(existing) = reports.into_iter().find(|saved| saved.id == report.id) { return Ok(Some(existing)); }
            }
            access.append_jsonl::<Report>(&self.file, report).map_err(io::Error::other)?;
            Ok(None)
        })?
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Submission { chat_id: String, body: Content }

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
        || !run.manager.as_ref().is_some_and(|manager| manager.chat_id == input.chat_id) {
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
    drop(state.authorize_agent(&input.chat_id).await.map_err(Error::Authentication)?);
    check_content(&input.body)?;
    let delegation_id = if let Some(delegation) = state.delegations.sender(&input.chat_id).map_err(Error::Storage)? {
        if let Some(run_id) = &delegation.run_id {
            input.body.outputs = map_outputs(&state, run_id, delegation.output_rule(), &input).await?;
        } else {
            check_task_outputs(delegation.output_rule(), &input.body)?;
        }
        delegation.id
    } else {
        #[cfg(windows)]
        let association = crate::pi_durable::workflow::chief_sender(&state, &input.chat_id)
            .map_err(|error| Error::Internal(error.code, error.message))?;
        #[cfg(not(windows))]
        let association: Option<(String, Vec<OutputRule>)> = None;
        let (id, rules) = association.ok_or_else(|| Error::Forbidden("chief-report-unassociated", "只有 chief 实际委派的独立 Chat 或直接 Map manager 可以提交 chief 报告。".into()))?;
        check_task_outputs(&rules, &input.body)?;
        id
    };
    let submitted = save_and_notify(state.herdr.clone(), async move {
        let report = Report {
            id: crate::chats::new_creation_id(),
            at: SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64,
            delegation_id, from: input.chat_id, body: input.body,
        };
        let text = format!("Chief report\nReport: {}\n\n{}", report.id, serde_json::to_string_pretty(&report).map_err(|error| error.to_string())?);
        // Persistence completes and releases file coordination before any
        // inventory query or delivery. A lookup failure cannot undo this fact.
        {
            let _membership = state.authorize_agent(&report.from).await?;
            state.chief_reports.save(&report, false).map_err(|error| error.to_string())?;
        }
        let target = recipient(&state, &report).await;
        let diagnostic = json!({"event":"chief-report-delivery","reportId":report.id,"delegationId":report.delegation_id});
        Ok(SavedReport { report, target, text, diagnostic })
    }).await;
    match submitted {
        Ok(submitted) => Ok(json!({"saved":true,"report":submitted.report,"notification":submitted.notification,"diagnostic":submitted.diagnostic,
            "guidance":"报告已保存。通知不代表可靠接收、呈现、用户已读或业务验收；不要因失败或结果不确定重新提交报告，系统不会自动重投。"})),
        Err(SubmitError::Save(message)) => Err(Error::Save(message)),
        Err(SubmitError::Authentication(error)) => Err(Error::Authentication(error)),
        Err(SubmitError::Internal(error)) => Err(Error::Internal( "report-result-uncertain", format!("无法确认报告操作结果；请先读取已保存报告，不要重新提交：{error}"))),
    }
}

async fn recipient(state: &AppState, report: &Report) -> Result<std::sync::Arc<crate::herdr::LaunchTarget>, Notification> {
    let report_id = &report.id;
    match state.chief_reports.receipt(report_id) {
        Ok(Some(_)) => return Err(Notification::not_attempted("报告已可靠接收；未再次通知，也不表示已呈现或验收。")),
        Ok(None) => {},
        Err(error) => return Err(Notification::not_attempted(format!("无法核实持久接收状态；未通知：{error}"))),
    }
    let claim = state.chief.current().map_err(|error| Notification::not_attempted(format!("无法读取当前 chief 权威：{error:?}")))?
        .filter(|claim| claim.phase == "registered")
        .ok_or_else(|| Notification::not_attempted("没有可接收的当前 chief；报告仍已保存。"))?;
    let chat_id = claim.chat_id.as_deref().ok_or_else(|| Notification::not_attempted("当前 chief 尚无真实 Chat 身份。"))?;
    #[cfg(windows)]
    {
        if let Some(notification) = crate::pi_durable::native::deliver_chief(state, report, &claim).await {
            return Err(notification);
        }
        if let Some(delivered) = crate::pi_durable::workflow::deliver_chief(state, report_id, json!(report), &claim).await {
            return Err(if delivered { Notification::durable_submitted() }
                else { Notification::not_attempted("当前 durable chief 不接受报告，或原报告已接收。") });
        }
    }
    let unavailable = || Notification::not_attempted("当前 chief 没有已确认的在线 Herdr 目标；未发起通知。");
    let verified = state.sessions.verify_target(&state.herdr, chat_id).await
        .map_err(|error| Notification::not_attempted(error.message()))?.ok_or_else(unavailable)?;
    // The lookup awaited external work. Check both current admission and
    // chief claim before authorizing a notification to that exact target.
    let _membership = state.chief.membership.lock().await;
    let target = state.sessions.current_target(chat_id, verified).await.ok_or_else(unavailable)?;
    let eligible = state.chief.authorize(chat_id, |current| {
        if current.claim_id != claim.claim_id { return Err(crate::chief::Error::NotCurrent); }
        // The receipt commit also holds chief authorization: this is ordered
        // with concurrent receipt/revocation, without holding files over I/O.
        state.chief_reports.receipt(report_id).map(|receipt| receipt.is_none()).map_err(crate::chief::Error::from)
    }).map_err(|error| Notification::not_attempted(format!("当前 chief 已失去接收资格或接收状态不可核实：{error:?}")))?;
    if !eligible { return Err(Notification::not_attempted("报告已可靠接收；未再次通知。")); }
    Ok(target)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Filter { chat_id: Option<String> }
pub(crate) async fn list(state: &AppState, filter: Filter) -> Result<serde_json::Value, Error> {
    match state.chief_reports.read() {
        Ok(reports) => Ok(json!({"reports":reports.into_iter().filter(|report| filter.chat_id.as_ref().is_none_or(|id| id == &report.from)).collect::<Vec<_>>()})),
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
pub(crate) struct Action { chat_id: String }

pub(crate) fn find(state: &AppState, id: &str) -> Result<Report, Error> {
    state.chief_reports.read().map_err(Error::Storage)?.into_iter().find(|report| report.id == id)
        .ok_or_else(|| Error::NotFound("chief-report-not-found", "报告不存在。".into()))
}

pub(crate) async fn agent_get(state: &AppState, id: &str) -> Result<serde_json::Value, Error> {
    let chat_id = state.caller_chat();
    let _membership = state.authorize_agent(chat_id).await.map_err(Error::Authentication)?;
    let report = find(state, id)?;
    check_sender(state, &report, chat_id)?;
    Ok(serde_json::to_value(report).expect("report serialization"))
}

fn check_sender(state: &AppState, report: &Report, chat_id: &str) -> Result<(), Error> {
    if report.from == chat_id {
        let delegation = state.delegations.sender(chat_id).map_err(Error::Storage)?;
        if delegation.is_some_and(|delegation| report.delegation_id == delegation.id) { return Ok(()); }
        #[cfg(windows)]
        if crate::pi_durable::workflow::chief_sender(state, chat_id).map_err(|error| Error::Internal(error.code, error.message))?
            .is_some_and(|(id, _)| report.delegation_id == id) { return Ok(()); }
    }
    Err(Error::Forbidden("chief-report-unassociated", "只有原被委派 Chat 可以核实并重发原报告。".into()))
}

pub(crate) async fn receipt(state: &AppState, id: String) -> Result<serde_json::Value, Error> {
    if let Err(error) = find(&state, &id) { return Err(error); }
    match state.chief_reports.receipt(&id) {
        Ok(receipt) => {
            #[cfg(windows)]
            if let Some(accepted) = crate::pi_durable::workflow::chief_acceptance(state, &id)
                .map_err(|error| Error::Internal(error.code, error.message))?
            {
                return Ok(json!({"received":receipt.is_some(),"receipt":receipt,"accepted":accepted && receipt.is_some()}));
            }
            Ok(json!({"received":receipt.is_some(),"receipt":receipt}))
        }
        Err(error) => Err(Error::Storage(error)),
    }
}

pub(crate) async fn receive(state: AppState, id: String, input: Action) -> Result<serde_json::Value, Error> {
    let _membership = state.authorize_agent(&input.chat_id).await.map_err(Error::Authentication)?;
    let report = match find(&state, &id) { Ok(report) => report, Err(error) => return Err(error) };
    // Chief replacement and receipt commit share this linearization point. A
    // response lost after commit does not authorize processing a second time.
    match state.chief.authorize(&input.chat_id, |claim| {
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
    let _membership = state.authorize_agent(&input.chat_id).await.map_err(Error::Authentication)?;
    state.chief.qualify(&input.chat_id).map_err(Error::Chief)?;
    explicit_view(&state, &id)
}

pub(crate) fn explicit_view(state: &AppState, id: &str) -> Result<serde_json::Value, Error> {
    let report = find(state, id)?;
    let receipt = state.chief_reports.receipt(id).map_err(Error::Storage)?;
    Ok(json!({"report":report,"received":receipt.is_some(),"receipt":receipt,"process":false,
        "guidance":"这是用户明确请求查看的原报告，不是自动补投或再次接收授权；接收记录不代表已呈现、已读或验收。需理解文件成果时，按 outputs 中的实际地址读取文件，不根据 ID 猜测内容。"}))
}

pub(crate) async fn resend(state: AppState, id: String, input: Action) -> Result<serde_json::Value, Error> {
    // No body, recipient or new identity is accepted: approval refers to this
    // exact saved report. Revised content requires a separate approved submit.
    let report = {
        let _membership = state.authorize_agent(&input.chat_id).await.map_err(Error::Authentication)?;
        let report = find(&state, &id)?;
        check_sender(&state, &report, &input.chat_id)?;
        report
    };
    let delivery_state = state.clone();
    let submitted = save_and_notify(state.herdr.clone(), async move {
        let text = format!("Chief report\nReport: {}\n\n{}", report.id, serde_json::to_string_pretty(&report).map_err(|error| error.to_string())?);
        drop(delivery_state.authorize_agent(&input.chat_id).await?);
        let target = recipient(&delivery_state, &report).await;
        let diagnostic = json!({"event":"chief-report-resend","reportId":report.id,"delegationId":report.delegation_id});
        Ok(SavedReport { report, target, text, diagnostic })
    }).await;
    match submitted {
        Ok(submitted) => match state.chief_reports.receipt(&id) {
            Ok(receipt) => Ok(json!({"saved":true,"report":submitted.report,"received":receipt.is_some(),"receipt":receipt,
                "notification":submitted.notification,"diagnostic":submitted.diagnostic,
                "guidance":"原报告保持不变。已接收不代表已呈现、用户已读或验收；不会自动重投。呈现中断时请用户在当前 chief 明确要求查看。"})),
            Err(error) => Err(Error::Storage(error)),
        },
        Err(SubmitError::Save(message)) => Err(Error::Internal( "report-resend-failed", message)),
        Err(SubmitError::Authentication(error)) => Err(Error::Authentication(error)),
        Err(SubmitError::Internal(error)) => Err(Error::Internal( "report-result-uncertain", format!("无法确认重发结果；原报告仍保留，不要自动重试：{error}"))),
    }
}

#[cfg(windows)]
pub(crate) async fn submit_durable(state: &AppState, report: Report) -> Result<serde_json::Value, Error> {
    if let Some(existing) = state.chief_reports.save(&report, true).map_err(Error::Storage)? {
        return Ok(json!({"saved":true,"report":existing,"notification":Notification::not_attempted("原报告已保存。" )}));
    }
    deliver_durable_sender(state, report, "chief-report-delivery").await
}

#[cfg(windows)]
pub(crate) async fn resend_durable(state: &AppState, report: Report) -> Result<serde_json::Value, Error> {
    deliver_durable_sender(state, report, "chief-report-resend").await
}

#[cfg(windows)]
async fn deliver_durable_sender(state: &AppState, report: Report, event: &'static str) -> Result<serde_json::Value, Error> {
    let state = state.clone();
    match save_and_notify(state.herdr.clone(), async move {
        let text = format!("Chief report\nReport: {}\n\n{}", report.id, serde_json::to_string_pretty(&report).map_err(|error| error.to_string())?);
        let target = recipient(&state, &report).await;
        let diagnostic = json!({"event":event,"reportId":report.id,"delegationId":report.delegation_id});
        Ok(SavedReport { report, target, text, diagnostic })
    }).await {
        Ok(submitted) => Ok(json!({"saved":true,"report":submitted.report,"notification":submitted.notification,"diagnostic":submitted.diagnostic})),
        Err(SubmitError::Save(message)) => Err(Error::Save(message)),
        Err(SubmitError::Authentication(error)) => Err(Error::Authentication(error)),
        Err(SubmitError::Internal(error)) => Err(Error::Internal("report-result-uncertain", error.to_string())),
    }
}

fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64 }

#[derive(Debug)]
pub(crate) enum Error {
    Invalid(&'static str, String), Forbidden(&'static str, String), NotFound(&'static str, String), Internal(&'static str, String),
    Storage(io::Error), Chief(crate::chief::Error), Save(String), Authentication(crate::sessions::SessionEventError),
}
