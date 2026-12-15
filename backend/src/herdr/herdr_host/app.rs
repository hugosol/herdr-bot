use std::sync::Arc;

use futures_util::future::BoxFuture;
use super::{AgentHost, AgentLaunchEffect, AgentTarget, HerdrError, LaunchRequest, LaunchResult,
    LaunchVerificationError, NavigationTarget, OwnerEvidence, StartError, Terminal, WorkspaceKind};
use crate::herdr::{NativeSession, app::{AppHost, AppTerminal}, client::nonempty, identity::native_error, launch};

struct AppTarget {
    host: Arc<AppHost>,
    location: NavigationTarget,
    terminal: AppTerminal,
}

impl AgentHost for AppHost {
    fn launch<'a>(self: Arc<Self>, request: LaunchRequest<'a>) -> BoxFuture<'a, LaunchResult> {
        Box::pin(async move {
            let workspace = request.herdr_workspace()?;
            let mut effect = AgentLaunchEffect::NotStarted;
            let (tab, terminal) = self.create(workspace, request.cwd, request.title, request.kind,
                request.args, request.bootstrap, &mut effect).await.map_err(|error| (StartError::Tab(error), effect))?;
            let target: Arc<dyn AgentTarget> = Arc::new(AppTarget {
                host: self, location: NavigationTarget::new(workspace, tab), terminal,
            });
            (request.on_target)(&target).await;
            Ok((target, effect))
        })
    }
}

impl AgentTarget for AppTarget {
    fn terminal(&self) -> Option<Terminal<'_>> {
        Some(Terminal { kind: WorkspaceKind::Space, location: &self.location, agent_name: None })
    }

    fn verify<'a>(&'a self, owner: OwnerEvidence<'a>) -> BoxFuture<'a, Result<NativeSession, LaunchVerificationError>> {
        Box::pin(async move {
            let bootstrap_pid = self.terminal.bootstrap_pid();
            let record = self.host.observe_owner(&self.location, &self.terminal).await?
                .ok_or(LaunchVerificationError::Ended)?;
            if !nonempty(record.get("cwd")).is_some_and(|path| launch::same_launch_path(path, owner.cwd)) {
                return Err(native_error("App terminal cwd conflicts with launch report").into());
            }
            let pid = owner.pid;
            if bootstrap_pid != pid && !tokio::task::spawn_blocking(move || launch::process_is_descendant(bootstrap_pid, pid)).await.unwrap_or(false) {
                return Err(native_error("reported owner is not a process of this App launch").into());
            }
            owner.reported_identity().await
        })
    }

    fn submit<'a>(&'a self, text: &'a str) -> BoxFuture<'a, Result<(), HerdrError>> {
        Box::pin(self.host.submit(&self.terminal, text))
    }

    fn focus(&self) -> BoxFuture<'_, Result<(), HerdrError>> {
        Box::pin(self.host.focus_observed_pane(&self.location))
    }

    fn close(&self) -> BoxFuture<'_, Result<(), HerdrError>> {
        Box::pin(self.host.close_tab(&self.location, &self.terminal))
    }
}
