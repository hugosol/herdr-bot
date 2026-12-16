//! Body-free report notification outcomes, independent of persistence and receipt.
use crate::sessions::input::InputError;
use serde::Serialize;
use std::io::Write;

#[derive(Serialize)]
pub(crate) struct Notification {
    status: &'static str,
    reason: String,
}

impl Notification {
    pub(crate) fn not_attempted(reason: impl Into<String>) -> Self {
        Self { status: "not-attempted", reason: reason.into() }
    }

    #[cfg(windows)]
    pub(crate) fn native_received(process: bool) -> Self {
        let reason = if process { "当前 durable chief 已可靠接收；不代表已呈现、已阅读或验收。" }
            else { "此前已由 durable chief 接收；未重复提交给模型。" };
        Self { status: "submitted", reason: reason.into() }
    }

    #[cfg(windows)]
    pub(crate) fn native_refused() -> Self {
        Self { status: "failed", reason: "当前 durable chief 拒绝接收报告。".into() }
    }

    #[cfg(windows)]
    pub(crate) fn native_uncertain() -> Self {
        Self { status: "uncertain", reason: "无法确认 durable chief 接收；原报告仍已保存，系统不会自动重投。".into() }
    }

    #[cfg(windows)]
    pub(crate) fn durable_manager_submitted() -> Self {
        Self { status: "submitted", reason: "已写入当前 durable manager 的会话输入；不代表已呈现或已阅读。".into() }
    }

    #[cfg(windows)]
    pub(crate) fn durable_manager_refused(reason: impl Into<String>) -> Self {
        Self { status: "failed", reason: reason.into() }
    }

    #[cfg(windows)]
    pub(crate) fn durable_manager_uncertain(reason: impl Into<String>) -> Self {
        Self { status: "uncertain", reason: reason.into() }
    }

    pub(crate) fn from_input(result: Result<(), InputError>) -> Self {
        let (status, reason) = match result {
            Ok(()) => ("submitted", "已发起当前 chief 的原生输入；不代表可靠接收、已呈现或已阅读。"),
            Err(InputError::Rejected) => ("failed", "当前 chief 的原生输入被明确拒绝。"),
            Err(InputError::Unknown) => ("uncertain", "无法确认当前 chief 的原生输入结果；不会自动重投。"),
            Err(InputError::Unavailable) => ("not-attempted", "当前 chief 的业务接入不可用或接收资格已改变。"),
        };
        Self { status, reason: reason.into() }
    }

    pub(crate) fn diagnose(&self, report: &crate::chief_reports::Report, resend: bool, recorded: bool) -> serde_json::Value {
        let event = if resend { "chief-report-resend" } else { "chief-report-delivery" };
        let diagnostic = serde_json::json!({"event":event,"reportId":report.id,"delegationId":report.delegation_id,
            "result":self.status,"recorded":recorded});
        let written = writeln!(std::io::stderr().lock(), "{diagnostic}").is_ok();
        serde_json::json!({"status":if written { "written" } else { "failed" }, "recorded":recorded})
    }
}
