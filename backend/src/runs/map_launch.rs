//! Map startup errors, independent of the HTTP readback and Trigger.

use crate::agent_host::HarnessStartOutcome;

pub(crate) enum Error {
    Unknown { effect: HarnessStartOutcome },
}

/// Retained trigger-facing vocabulary; native Map launches no longer start an harness here.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fallback { HarnessStartRejected }

impl Fallback {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        (name == Self::HarnessStartRejected.name()).then_some(Self::HarnessStartRejected)
    }

    pub(crate) fn name(self) -> &'static str {
        match self { Self::HarnessStartRejected => "HarnessStartRejected" }
    }
}

impl Error {
    pub(crate) fn effect(&self) -> HarnessStartOutcome {
        match self {
            Self::Unknown { effect, .. } => *effect,
        }
    }

    pub(crate) fn fallback_candidate(&self) -> Option<Fallback> { None }

    pub(crate) fn code(&self) -> &'static str {
        "map-startup-failed"
    }
}
