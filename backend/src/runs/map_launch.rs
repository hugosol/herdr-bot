//! Map startup errors, independent of the HTTP readback and Trigger.

use crate::agent_host::HarnessStartOutcome;

pub(crate) enum Error {
    Unknown { effect: HarnessStartOutcome },
}

impl Error {
    pub(crate) fn effect(&self) -> HarnessStartOutcome {
        match self {
            Self::Unknown { effect, .. } => *effect,
        }
    }

    pub(crate) fn code(&self) -> &'static str {
        "map-startup-failed"
    }
}

