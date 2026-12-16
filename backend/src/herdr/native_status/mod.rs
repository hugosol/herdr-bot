//! The official TUI uses Pane status extensions. Other hosts do not.
mod tui;

use super::HerdrClient;
use crate::tasks::catalog::ResolvedEnvConfig;

pub(crate) fn select_host(herdr: &HerdrClient, env: &mut ResolvedEnvConfig) {
    if !herdr.tui_status {
        env.extensions.retain(|extension| !tui::is_status_extension(&extension.id));
    }
}
