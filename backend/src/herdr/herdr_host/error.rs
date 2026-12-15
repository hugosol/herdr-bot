use std::sync::Arc;
use super::AgentTarget;

/// Herdr 控制失败：每个类别都说明失败发生在哪个控制步骤，不把未知说成确定。
#[derive(Debug, Clone)]
pub enum HerdrError {
    Unsupported(&'static str),
    /// CLI 未能生成进程，确认该次命令没有外部效果。
    NotStarted(String),
    /// CLI 已生成，但无法可靠观察通信或结束；外部效果不确定。
    Unavailable(String),
    /// 命令在时限内没有返回；不能据此断言操作没有发生。
    Timeout(&'static str),
    /// 配置名称没有匹配到任何 Workspace。
    WorkspaceNotFound { name: String },
    /// 配置名称匹配到多个 Workspace，不能任取一个。
    WorkspaceAmbiguous { name: String, matches: usize },
    /// Closing the selected Tab would also close other workspaces.
    UnsafeCloseScope,
    NativeSessionMismatch,
    ChatAdmission { code: &'static str, message: &'static str },
    /// Herdr 明确返回了失败。
    CommandFailed {
        command: &'static str,
        message: String,
    },
    /// The input command exited without a host error receipt; a write may have happened.
    UnconfirmedSubmission { command: &'static str, message: String },
    /// The TUI refused agent start because the target pane was not an available shell.
    AgentStartRejected { message: String },
    /// The TUI observed the started agent blocked before it became ready.
    AgentStartedNotReady { message: String },
    /// The input operation explicitly rejected a blocked target before writing.
    InputBlocked { command: &'static str, message: String },
    /// Herdr 成功退出但响应缺少本 adapter 需要的对象标识。
    UnexpectedResponse {
        command: &'static str,
        detail: String,
    },
}

impl HerdrError {
    /// 机器可读的稳定类别。
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unsupported(_) => "host-operation-unsupported",
            Self::NotStarted(_) | Self::Unavailable(_) => "herdr-unavailable",
            Self::Timeout(_) => "herdr-timeout",
            Self::WorkspaceNotFound { .. } => "workspace-not-found",
            Self::WorkspaceAmbiguous { .. } => "workspace-ambiguous",
            Self::UnsafeCloseScope => "close-scope-denied",
            Self::NativeSessionMismatch => "native-session-mismatch",
            Self::ChatAdmission { code, .. } => code,
            Self::CommandFailed { .. } | Self::UnconfirmedSubmission { .. }
            | Self::AgentStartRejected { .. } | Self::AgentStartedNotReady { .. } => "herdr-command-failed",
            Self::InputBlocked { .. } => "herdr-input-blocked",
            Self::UnexpectedResponse { .. } => "herdr-unexpected-response",
        }
    }

    /// 面向使用者的说明。
    pub fn message(&self) -> String {
        match self {
            Self::Unsupported(operation) => format!("当前托管方式不支持 {operation}。"),
            Self::NotStarted(reason) => {
                format!("无法运行或连接 Herdr：{reason}。本次没有继续创建。")
            }
            Self::Unavailable(reason) => {
                format!("无法确认 Herdr 命令结果：{reason}。外部效果不确定，本次没有继续创建。")
            }
            Self::Timeout(command) => {
                format!("Herdr 的 {command} 在时限内没有返回；无法确认这一步是否已经产生效果。")
            }
            Self::WorkspaceNotFound { name } => {
                format!("找不到名称恰好为 “{name}” 的 Herdr Workspace（匹配到 0 个）。")
            }
            Self::WorkspaceAmbiguous { name, matches } => {
                format!(
                    "名称恰好为 “{name}” 的 Herdr Workspace 有 {matches} 个；不能任取一个，本次没有继续创建。"
                )
            }
            Self::UnsafeCloseScope => "关闭此 Tab 会扩大到 worktree group；未发送关闭命令。".into(),
            Self::NativeSessionMismatch => "已观察到的原生会话标识或文件与所选历史记录不一致。".into(),
            Self::ChatAdmission { message, .. } => (*message).into(),
            Self::AgentStartRejected { message } | Self::AgentStartedNotReady { message } => {
                format!("Herdr 的 agent start 失败：{message}")
            }
            Self::UnconfirmedSubmission { command, message } => {
                format!("Herdr 的 {command} 未返回可确认的回执，无法确定提交结果：{message}")
            }
            Self::CommandFailed { command, message } | Self::InputBlocked { command, message } => {
                format!("Herdr 的 {command} 失败：{message}")
            }
            Self::UnexpectedResponse { command, detail } => {
                format!("Herdr 的 {command} 返回了无法理解的响应：{detail}")
            }
        }
    }
}

pub(crate) enum StartError {
    Tab(HerdrError),
    Agent { target: Arc<dyn AgentTarget>, error: HerdrError },
}

pub(crate) enum LaunchVerificationError {
    Ended,
    Unproven(HerdrError),
    OfficialIdentity(HerdrError),
    ReportedIdentity(HerdrError),
}

impl From<HerdrError> for LaunchVerificationError {
    fn from(error: HerdrError) -> Self { Self::Unproven(error) }
}

impl From<LaunchVerificationError> for HerdrError {
    fn from(error: LaunchVerificationError) -> Self {
        match error {
            LaunchVerificationError::Ended => HerdrError::CommandFailed { command: "hc get", message: "启动终端已结束".into() },
            LaunchVerificationError::Unproven(error) | LaunchVerificationError::OfficialIdentity(error)
            | LaunchVerificationError::ReportedIdentity(error) => error,
        }
    }
}
