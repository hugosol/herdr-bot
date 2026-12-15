use std::sync::Arc;

use futures_util::future::BoxFuture;

use super::{AgentTarget, HerdrError, LaunchVerificationError, StartError};
use crate::herdr::{CreatedTab, NativeSession, launch::{Bootstrap, reported_native_session}};

/// The agent process effect, separate from placement or readiness.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentLaunchEffect {
    NotStarted,
    Started,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NavigationTarget {
    pub workspace_id: String,
    pub tab_id: String,
    pub pane_id: String,
}

impl NavigationTarget {
    pub(super) fn new(workspace: &str, tab: CreatedTab) -> Self {
        Self { workspace_id: workspace.into(), tab_id: tab.tab_id, pane_id: tab.pane_id }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) enum WorkspaceKind {
    Space,
    Workspace,
}

pub(crate) struct Terminal<'a> {
    pub kind: WorkspaceKind,
    pub location: &'a NavigationTarget,
    pub agent_name: Option<&'a str>,
}

pub(crate) struct LaunchRequest<'a> {
    pub cwd: Option<&'a str>,
    pub workspace: Option<&'a str>,
    pub title: &'a str,
    pub kind: &'a str,
    pub args: &'a [String],
    pub bootstrap: Bootstrap<'a>,
    pub on_target: &'a mut (dyn FnMut(&Arc<dyn AgentTarget>) -> BoxFuture<'a, ()> + Send),
}

impl<'a> LaunchRequest<'a> {
    pub(super) fn herdr_workspace(&self) -> Result<&'a str, (StartError, AgentLaunchEffect)> {
        self.workspace.ok_or((StartError::Tab(HerdrError::Unsupported("无工作区启动")), AgentLaunchEffect::NotStarted))
    }
}

pub(crate) type LaunchResult = Result<(Arc<dyn AgentTarget>, AgentLaunchEffect), (StartError, AgentLaunchEffect)>;

/// Facts reported by the session, not proof that it owns the terminal.
#[derive(Clone, Copy)]
pub(crate) struct OwnerEvidence<'a> {
    pub kind: &'a str,
    pub cwd: &'a str,
    pub pid: u32,
    pub id: &'a str,
    pub file: Option<&'a str>,
}

impl OwnerEvidence<'_> {
    pub(super) async fn reported_identity(self) -> Result<NativeSession, LaunchVerificationError> {
        reported_native_session(self.kind, self.cwd, self.id, self.file).await.map_err(LaunchVerificationError::ReportedIdentity)
    }
}
