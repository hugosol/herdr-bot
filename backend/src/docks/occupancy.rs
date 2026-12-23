use std::path::Path;

use super::{RegisteredDock, contains_path, display_path};

pub(super) async fn in_use(state: &crate::AppState, dock: &RegisteredDock) -> bool {
    // Follow the handoff from accepted jobs to native launches to registrations.
    let mut cwds = Vec::new();
    state.agent_launches.collect_pending_cwds(&mut cwds).await;
    state.launches.collect_pending_cwds(&mut cwds);
    state.sessions.collect_registered_cwds(&mut cwds).await;
    #[cfg(windows)]
    state.pi_durable.collect_occupied_cwds(&mut cwds);
    if cwds.is_empty() { return false; }

    let root = dock.path.clone();
    tokio::task::spawn_blocking(move || {
        cwds.sort_unstable();
        cwds.dedup();
        cwds.iter().any(|cwd| {
            let path = Path::new(cwd);
            if !path.is_absolute() { return false; }
            // A registered cwd can be an alias, or a child that has since disappeared.
            let resolved = path.canonicalize();
            contains_path(&root, &display_path(resolved.as_deref().unwrap_or(path)))
        })
    }).await.unwrap_or_else(|error| {
        eprintln!("无法核实 Dock 的 Agent 占用情况：{error}");
        true
    })
}
