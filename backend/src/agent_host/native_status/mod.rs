//! The official TUI uses Pane status extensions. Other hosts do not.
mod tui;

use super::HostClient;
use crate::tasks::catalog::ResolvedEnvConfig;

pub(crate) fn select_host(host: &HostClient, env: &mut ResolvedEnvConfig) {
    if !host.tui_status {
        env.extensions.retain(|extension| !tui::is_status_extension(&extension.id));
    }
}
