//! Map startup errors, independent of the HTTP readback and Trigger.

use crate::herdr::AgentLaunchEffect;

pub(crate) enum Error {
    Unknown { effect: AgentLaunchEffect },
}

/// Retained trigger-facing vocabulary; native Map launches no longer start an agent here.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fallback { AgentStartRejected }

impl Fallback {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        (name == Self::AgentStartRejected.name()).then_some(Self::AgentStartRejected)
    }

    pub(crate) fn name(self) -> &'static str {
        match self { Self::AgentStartRejected => "AgentStartRejected" }
    }
}

impl Error {
    pub(crate) fn effect(&self) -> AgentLaunchEffect {
        match self {
            Self::Unknown { effect, .. } => *effect,
        }
    }

    pub(crate) fn fallback_candidate(&self) -> Option<Fallback> { None }

    pub(crate) fn code(&self) -> &'static str {
        "map-startup-failed"
    }
}
