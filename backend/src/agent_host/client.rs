use std::sync::Arc;
use super::host::AgentHost;

/// One supervised Worker for the selected TypeScript implementation.
pub(crate) struct HostClient {
    host: Arc<dyn AgentHost>,
    pub(super) tui_status: bool,
}

impl HostClient {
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

    pub(crate) fn launcher(&self) -> Arc<dyn AgentHost> { self.host.clone() }
}
