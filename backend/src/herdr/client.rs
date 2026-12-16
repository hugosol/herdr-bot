use std::sync::Arc;
use super::herdr_host::AgentHost;

/// One supervised Worker for the selected TypeScript implementation.
pub(crate) struct HerdrClient {
    host: Arc<dyn AgentHost>,
    pub(super) tui_status: bool,
}

impl HerdrClient {
    pub(crate) fn configured(config: &crate::Config) -> anyhow::Result<Self> {
        #[cfg(not(windows))]
        anyhow::bail!("AgentHost requires Windows");
        #[cfg(windows)]
        {
            let host = &config.agent_host;
            Ok(Self {
                host: Arc::new(super::worker::Worker::start(config, host)?),
                tui_status: host.implementations[&host.active].entry.ends_with(crate::config::TUI_ENTRY),
            })
        }
    }

    pub(crate) fn agent_host(&self) -> Arc<dyn AgentHost> { self.host.clone() }
}
