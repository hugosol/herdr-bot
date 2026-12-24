use std::sync::Arc;

use futures_util::future::BoxFuture;

use super::{LaunchProof, LaunchVerificationError, StartError};
use crate::agent_host::{NativeSession, launch::{Bootstrap, reported_native_session}};

/// The agent process effect, separate from placement or readiness.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HarnessStartOutcome {
    NotStarted,
    Started,
    Unknown,
}

pub(crate) struct LaunchRequest<'a> {
    pub cwd: Option<&'a str>,
    pub title: &'a str,
    pub kind: &'a str,
    pub args: &'a [String],
    pub bootstrap: Bootstrap<'a>,
    pub on_bound: Box<dyn FnOnce(Arc<dyn LaunchProof>) -> BoxFuture<'a, ()> + Send + 'a>,
}

pub(crate) type LaunchResult = Result<HarnessStartOutcome, (StartError, HarnessStartOutcome)>;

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
    pub(in crate::agent_host) async fn reported_identity(self) -> Result<NativeSession, LaunchVerificationError> {
        reported_native_session(self.kind, self.cwd, self.id, self.file).await.map_err(LaunchVerificationError::ReportedIdentity)
    }
}
