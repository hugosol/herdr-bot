//! Hosts create targets. A target retains the client that created it, even after
//! the launch request ends or the native session changes.

mod error;
mod types;

use std::sync::Arc;
use futures_util::future::BoxFuture;
use super::NativeSession;

pub use error::HerdrError;
pub(crate) use error::{LaunchVerificationError, StartError};
pub use types::HarnessStartOutcome;
pub(crate) use types::{LaunchRequest, LaunchResult, OwnerEvidence};

pub(crate) trait AgentHost: Send + Sync {
    /// Publish ownership proof (with optional controls) once, before waiting for readiness.
    /// A lost receipt is not evidence that no process started.
    fn launch<'a>(self: Arc<Self>, request: LaunchRequest<'a>) -> BoxFuture<'a, LaunchResult>;
}

/// Admission always requires independent proof. A verifier need not provide
/// a target, and the caller cannot supply a different host for its controls.
pub(crate) trait LaunchProof: Send + Sync {
    fn verify<'a>(&'a self, owner: OwnerEvidence<'a>) -> BoxFuture<'a, Result<NativeSession, LaunchVerificationError>>;
    fn target(self: Arc<Self>) -> Option<Arc<dyn AgentTarget>> { None }
    fn missing_controls(&self) -> Option<&'static str> { None }
}

pub(crate) trait AgentTarget: LaunchProof {
    /// Only a definitive local exit permits disposal without a host observation.
    fn ended(&self) -> bool { false }
    fn supports_focus(&self) -> bool { true }
    /// A queued control must not cross into a later admission of the same process.
    fn revoke_pending(&self) {}
    fn for_next_admission(self: Arc<Self>) -> Option<Arc<dyn AgentTarget>> { self.target() }

    fn focus(&self) -> BoxFuture<'_, Result<(), HerdrError>>;
    fn close(&self) -> BoxFuture<'_, Result<(), HerdrError>>;
}
