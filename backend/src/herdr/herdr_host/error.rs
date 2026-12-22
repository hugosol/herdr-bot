/// Herdr 控制失败：每个类别都说明失败发生在哪个控制步骤，不把未知说成确定。
#[derive(Debug, Clone)]
pub enum HerdrError {
    Unsupported(&'static str),
    Workspace(WorkspaceFailure),
    /// CLI 未能生成进程，确认该次命令没有外部效果。
    NotStarted(String),
    /// CLI 已生成，但无法可靠观察通信或结束；外部效果不确定。
    Unavailable(String),
    /// 命令在时限内没有返回；不能据此断言操作没有发生。
    Timeout(&'static str),
    NativeSessionMismatch,
    AgentAdmission { code: &'static str, message: &'static str },
    /// Herdr 明确返回了失败。
    CommandFailed {
        command: &'static str,
        message: String,
    },
    /// The TUI refused agent start because the target pane was not an available shell.
    HarnessStartRejected { message: String },
    /// Herdr 成功退出但响应缺少本 adapter 需要的对象标识。
    UnexpectedResponse {
        command: &'static str,
        detail: String,
    },
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceFailure {
    container: Container,
    name: String,
    issue: WorkspaceIssue,
}

#[derive(Debug, Clone, serde::Deserialize)]
enum Container { Space, Workspace }

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
enum WorkspaceIssue { NotFound, Ambiguous, DuplicateId, NotLocal, Unavailable, QueryFailed }

impl WorkspaceFailure {
    fn message(&self) -> String {
        let (host, kind) = match self.container {
            Container::Space => ("Herdr App", "Space"),
            Container::Workspace => ("Herdr TUI", "Workspace"),
        };
        let name = &self.name;
        match self.issue {
            WorkspaceIssue::NotFound => format!("找不到名为「{name}」的 {host} {kind}。请先创建该 {kind}，或修改默认 {kind} 配置后重试。"),
            WorkspaceIssue::Ambiguous => format!("{host} {kind}「{name}」重名。请将其中一个改名，确保名称唯一后重试。"),
            WorkspaceIssue::DuplicateId => format!("{host} {kind}「{name}」与其他 {kind} 的 ID 重复，无法唯一定位。"),
            WorkspaceIssue::NotLocal => format!("{host} {kind}「{name}」不在本机。请改用本机 {kind}。"),
            WorkspaceIssue::Unavailable => format!("无法确认 {host} {kind}「{name}」在本机可用。请检查该 {kind} 的状态。"),
            WorkspaceIssue::QueryFailed => format!("无法查询 {host} {kind} 列表，无法确认「{name}」是否存在。请检查 {host} 是否正在运行。"),
        }
    }
}

impl HerdrError {
    /// 机器可读的稳定类别。
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unsupported(_) => "host-operation-unsupported",
            Self::Workspace(failure) => match failure.issue {
                WorkspaceIssue::NotFound => "workspace-not-found",
                WorkspaceIssue::Ambiguous | WorkspaceIssue::DuplicateId => "workspace-ambiguous",
                WorkspaceIssue::NotLocal => "workspace-not-local",
                WorkspaceIssue::Unavailable => "workspace-unavailable",
                WorkspaceIssue::QueryFailed => "workspace-query-failed",
            },
            Self::NotStarted(_) | Self::Unavailable(_) => "herdr-unavailable",
            Self::Timeout(_) => "herdr-timeout",
            Self::NativeSessionMismatch => "native-session-mismatch",
            Self::AgentAdmission { code, .. } => code,
            Self::CommandFailed { .. }
            | Self::HarnessStartRejected { .. } => "herdr-command-failed",
            Self::UnexpectedResponse { .. } => "herdr-unexpected-response",
        }
    }

    /// 面向使用者的说明。
    pub fn message(&self) -> String {
        match self {
            Self::Unsupported(operation) => format!("当前托管方式不支持 {operation}。"),
            Self::Workspace(failure) => failure.message(),
            Self::NotStarted(reason) => {
                format!("无法运行或连接 Herdr：{reason}。本次没有继续创建。")
            }
            Self::Unavailable(reason) => {
                format!("无法确认 Herdr 命令结果：{reason}。外部效果不确定，本次没有继续创建。")
            }
            Self::Timeout(command) => {
                format!("Herdr 的 {command} 在时限内没有返回；无法确认这一步是否已经产生效果。")
            }
            Self::NativeSessionMismatch => "已观察到的原生会话标识或文件与所选历史记录不一致。".into(),
            Self::AgentAdmission { message, .. } => (*message).into(),
            Self::HarnessStartRejected { message } => {
                format!("Herdr 的 agent start 失败：{message}")
            }
            Self::CommandFailed { command, message } => {
                format!("Herdr 的 {command} 失败：{message}")
            }
            Self::UnexpectedResponse { command, detail } => {
                format!("Herdr 的 {command} 返回了无法理解的响应：{detail}")
            }
        }
    }
}

pub(crate) enum StartError {
    Workspace(HerdrError),
    Tab(HerdrError),
    Harness(HerdrError),
}

pub(crate) enum LaunchVerificationError {
    Ended,
    Unproven(HerdrError),
    ReportedIdentity(HerdrError),
}

impl From<HerdrError> for LaunchVerificationError {
    fn from(error: HerdrError) -> Self { Self::Unproven(error) }
}

impl From<LaunchVerificationError> for HerdrError {
    fn from(error: LaunchVerificationError) -> Self {
        match error {
            LaunchVerificationError::Ended => HerdrError::CommandFailed { command: "verify", message: "启动终端已结束".into() },
            LaunchVerificationError::Unproven(error)
            | LaunchVerificationError::ReportedIdentity(error) => error,
        }
    }
}
