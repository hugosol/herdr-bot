use super::CommandAction;

pub(crate) struct PreviewDelegation;
impl CommandAction for PreviewDelegation {
    const ACTION: &'static str = "预览 Bot 委派";
}

pub(crate) struct CommitDelegation;
impl CommandAction for CommitDelegation {
    const ACTION: &'static str = "发起 Bot 委派";
}

pub(crate) struct SubmitReport;
impl CommandAction for SubmitReport {
    const ACTION: &'static str = "提交 chief 报告";
}

pub(crate) struct DeliveryContext;
impl CommandAction for DeliveryContext {
    const ACTION: &'static str = "读取委派执行上下文";
}

pub(crate) struct ApproveDelivery;
impl CommandAction for ApproveDelivery {
    const ACTION: &'static str = "批准委派成果";
}

pub(crate) struct ReceiveReport;
impl CommandAction for ReceiveReport {
    const ACTION: &'static str = "可靠接收 chief 报告";
}

pub(crate) struct ViewReport;
impl CommandAction for ViewReport {
    const ACTION: &'static str = "明确查看 chief 原报告";
}

pub(crate) struct ResendReport;
impl CommandAction for ResendReport {
    const ACTION: &'static str = "人工重发 chief 报告";
}
