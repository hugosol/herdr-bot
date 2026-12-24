use std::sync::Arc;

use super::{AgentTarget, HostError, LaunchVerificationError, NativeSession, OwnerEvidence};
use crate::sessions::StateValue;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct WorkStatus {
    pub(crate) state: Option<StateValue>,
    pub(crate) round_sequence: u64,
}

pub(crate) trait ObserveStatus {
    fn status(&self) -> WorkStatus;
}

#[derive(Clone, Default)]
pub(crate) struct ConnectArgoStatus(WorkStatus);

impl ConnectArgoStatus {
    pub(super) fn report(&mut self, state: Option<StateValue>, sequence: Option<u64>) -> bool {
        let previous = self.0;
        if let Some(value) = state {
            self.0.state = Some(value);
        }
        if let Some(sequence) = sequence {
            self.0.round_sequence = self.0.round_sequence.max(sequence);
        }
        self.0 != previous
    }
}

impl ObserveStatus for ConnectArgoStatus {
    fn status(&self) -> WorkStatus { self.0 }
}

/// A snapshot of this admission's capabilities. Clones share the revocable
/// target so in-flight controls cannot cross a native session switch.
#[derive(Clone)]
pub(crate) struct AgentInstance<S: ObserveStatus = ConnectArgoStatus> {
    pub(super) observer: S,
    pub(super) target: Option<Arc<dyn AgentTarget>>,
}

impl<S: ObserveStatus> AgentInstance<S> {
    pub(crate) fn status(&self) -> WorkStatus { self.observer.status() }

    pub(crate) fn supports_focus(&self) -> bool {
        self.target.as_ref().is_some_and(|target| target.supports_focus())
    }

    pub(crate) async fn verify(&self, owner: OwnerEvidence<'_>) -> Result<NativeSession, LaunchVerificationError> {
        self.target.as_ref().ok_or(HostError::Unsupported("核验未确认的目标"))?.verify(owner).await
    }

    pub(crate) async fn focus(&self) -> Result<(), HostError> {
        self.target.as_ref().ok_or(HostError::Unsupported("focus"))?.focus().await
    }

    pub(crate) async fn close(&self) -> Result<(), HostError> {
        self.target.as_ref().ok_or(HostError::Unsupported("close"))?.close().await
    }
}
