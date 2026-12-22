use super::CommandAction;

pub(crate) struct PreviewAgent;
impl CommandAction for PreviewAgent {
    const ACTION: &'static str = "Agent 名称预览";
}

pub(crate) struct LaunchAgent;
impl CommandAction for LaunchAgent {
    const ACTION: &'static str = "创建 Agent";
}
