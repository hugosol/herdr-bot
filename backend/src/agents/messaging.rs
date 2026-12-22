//! Submit one complete message to a current Agent, without navigating.
use serde::Deserialize;

use crate::{AppState, chief, sessions::input::{InputError, Recipient}};

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Target {
    Agent { agent_id: String },
    CurrentChief,
}

impl Target {
    pub(crate) fn validate(&self, _state: &AppState) -> Result<(), crate::tasks::TaskError> {
        #[cfg(windows)]
        if let Self::Agent { agent_id } = self && _state.pi_durable.trigger_message_supported(agent_id) == Some(false) {
            return Err(crate::tasks::TaskError::DurableExecutionUnsupported);
        }
        Ok(())
    }
}

/// Only `ChiefAbsent` means there is no current chief claim and can be used as
/// a fallback candidate. In particular, a claim known to exist is never absent
/// merely because its Agent or native target cannot currently be used.
#[derive(Debug)]
pub(crate) enum MessageError {
    ChiefAbsent,
    ChiefOffline,
    ChiefStarting,
    ChiefRestoring,
    ChiefOccupied,
    ChiefChanged,
    ChiefLookup(chief::Error),
    AgentUnavailable,
    DurableUnsupported,
    NativeRejected(&'static str),
    NativeUncertain(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MessageFallback {
    ChiefAbsent,
}

impl MessageFallback {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        (name == Self::ChiefAbsent.name()).then_some(Self::ChiefAbsent)
    }

    pub(crate) fn name(self) -> &'static str {
        match self { Self::ChiefAbsent => "ChiefAbsent" }
    }
}

impl MessageError {
    pub(crate) fn fallback_candidate(&self) -> Option<MessageFallback> {
        matches!(self, Self::ChiefAbsent).then_some(MessageFallback::ChiefAbsent)
    }

    /// Body-free diagnostics; keep the original errors separate from the log.
    pub(crate) fn diagnostic(&self) -> (&'static str, &'static str) {
        match self {
            Self::ChiefAbsent => ("chief-absent", "-"),
            Self::ChiefOffline => ("chief-offline", "-"),
            Self::ChiefStarting => ("chief-starting", "-"),
            Self::ChiefRestoring => ("chief-restoring", "-"),
            Self::ChiefOccupied => ("chief-occupied", "-"),
            Self::ChiefChanged => ("chief-changed", "-"),
            Self::ChiefLookup(error) => ("message-lookup-failed", match error {
                chief::Error::Storage(_) => "chief-storage-failed",
                _ => "chief-authority-failed",
            }),
            Self::AgentUnavailable => ("agent-unavailable", "-"),
            Self::DurableUnsupported => ("durable-execution-unsupported", "-"),
            Self::NativeRejected(code) => ("message-send-rejected", code),
            Self::NativeUncertain(code) => ("message-send-uncertain", code),
        }
    }
}

pub(crate) async fn send(state: &AppState, recipient: &Target, text: &str) -> Result<(), MessageError> {
    let agent_id = match recipient {
        Target::Agent { agent_id } => agent_id,
        Target::CurrentChief => {
            let claim = chief::get_current(state).await.map_err(MessageError::ChiefLookup)?
                .ok_or(MessageError::ChiefAbsent)?;
            match claim.phase.as_str() {
                "registered" => {}
                "starting" | "awaiting-registration" => return Err(MessageError::ChiefStarting),
                "resuming" => return Err(MessageError::ChiefRestoring),
                _ => return Err(MessageError::ChiefOccupied),
            }
            #[cfg(windows)]
            if let Some(agent_id) = claim.agent_id.as_deref() {
                return crate::pi_durable::send_trigger_message(state, agent_id, Some(&claim.claim_id), text).await
                    .unwrap_or(Err(MessageError::ChiefOffline));
            }
            return Err(MessageError::ChiefOffline);
        }
    };
    #[cfg(windows)]
    if let Some(outcome) = crate::pi_durable::send_trigger_message(state, agent_id, None, text).await {
        return outcome;
    }
    state.sessions.send_input(Recipient::Agent(agent_id), text).await.map_err(|error| match error {
        InputError::Unavailable => MessageError::AgentUnavailable,
        InputError::Rejected => MessageError::NativeRejected("input-rejected"),
        InputError::Unknown => MessageError::NativeUncertain("input-unconfirmed"),
    })
}
