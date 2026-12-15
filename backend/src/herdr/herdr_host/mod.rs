//! Hosts create targets. A target retains the client that created it, even after
//! the launch request ends or the native session changes.

mod app;
mod error;
mod tui;
mod types;

use std::sync::Arc;
use futures_util::future::BoxFuture;
use super::NativeSession;

pub use error::HerdrError;
pub(crate) use error::{LaunchVerificationError, StartError};
pub(super) use tui::TuiHost;
pub use types::{AgentLaunchEffect, NavigationTarget};
pub(crate) use types::{LaunchRequest, LaunchResult, OwnerEvidence, Terminal, WorkspaceKind};

pub(crate) trait AgentHost: Send + Sync {
    /// Publish the bound target once, before waiting for agent readiness.
    /// A lost receipt is not evidence that no process started.
    fn launch<'a>(self: Arc<Self>, request: LaunchRequest<'a>) -> BoxFuture<'a, LaunchResult>;
}

pub(crate) trait AgentTarget: Send + Sync {
    fn terminal(&self) -> Option<Terminal<'_>>;
    fn verify<'a>(&'a self, owner: OwnerEvidence<'a>) -> BoxFuture<'a, Result<NativeSession, LaunchVerificationError>>;

    /// The caller has verified ownership and committed authorization. Do not
    /// insert another host lookup or change focus before sending the input.
    fn submit<'a>(&'a self, text: &'a str) -> BoxFuture<'a, Result<(), HerdrError>>;
    fn focus(&self) -> BoxFuture<'_, Result<(), HerdrError>>;
    fn close(&self) -> BoxFuture<'_, Result<(), HerdrError>>;
}
