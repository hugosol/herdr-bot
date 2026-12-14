//! Submit one complete message to a currently managed Chat, without navigating.
use serde::Deserialize;

use crate::{AppState, chief, herdr::HerdrError};

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Target {
    Chat { chat_id: String },
    CurrentChief,
}

impl Target {
    pub(crate) fn validate(&self, _state: &AppState) -> Result<(), crate::tasks::TaskError> {
        #[cfg(windows)]
        if let Self::Chat { chat_id } = self && _state.pi_durable.trigger_message_supported(chat_id) == Some(false) {
            return Err(crate::tasks::TaskError::DurableExecutionUnsupported);
        }
        Ok(())
    }
}

/// Only `ChiefAbsent` means there is no current chief claim and can be used as
/// a fallback candidate. In particular, a claim known to exist is never absent
/// merely because its Chat or native target cannot currently be used.
#[derive(Debug)]
pub(crate) enum MessageError {
    ChiefAbsent,
    ChiefOffline,
    ChiefStarting,
    ChiefRestoring,
    ChiefOccupied,
    ChiefChanged,
    ChiefLookup(chief::Error),
    ChatUnavailable,
    DurableUnsupported,
    #[cfg(windows)]
    NativeRejected(&'static str),
    #[cfg(windows)]
    NativeUncertain(&'static str),
    HostLookup(HerdrError),
    SendRejected(HerdrError),
    SendUncertain(HerdrError),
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
            Self::ChatUnavailable => ("chat-unavailable", "-"),
            Self::DurableUnsupported => ("durable-execution-unsupported", "-"),
            #[cfg(windows)]
            Self::NativeRejected(code) => ("message-send-rejected", code),
            #[cfg(windows)]
            Self::NativeUncertain(code) => ("message-send-uncertain", code),
            Self::HostLookup(error) => ("message-lookup-failed", error.code()),
            Self::SendRejected(error) => ("message-send-rejected", error.code()),
            Self::SendUncertain(error) => ("message-send-uncertain", error.code()),
        }
    }
}

pub(crate) async fn send(state: &AppState, recipient: &Target, text: &str) -> Result<(), MessageError> {
    let chat_id = match recipient {
        Target::Chat { chat_id } => chat_id,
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
            if let Some(chat_id) = claim.chat_id.as_deref() {
                return crate::pi_durable::send_trigger_message(state, chat_id, Some(&claim.claim_id), text).await
                    .unwrap_or(Err(MessageError::ChiefOffline));
            }
            return Err(MessageError::ChiefOffline);
        }
    };
    #[cfg(windows)]
    if let Some(outcome) = crate::pi_durable::send_trigger_message(state, chat_id, None, text).await {
        return outcome;
    }
    let verified = state.sessions.verify_chat_target(&state.herdr, chat_id).await.map_err(MessageError::HostLookup)?
        .ok_or(MessageError::ChatUnavailable)?;
    let target = {
        let _membership = state.chief.membership.lock().await;
        state.sessions.current_target(chat_id, verified).await.ok_or(MessageError::ChatUnavailable)?
    };
    // No additional host lookup or focus between authorization and submission.
    // A later role change cannot recall an already authorized submission.
    target.submit_observed(&state.herdr, text).await.map_err(|error| match error {
        HerdrError::NotStarted(_) | HerdrError::InputBlocked { .. } => MessageError::SendRejected(error),
        // A generic CLI error can follow a partial write.
        error => MessageError::SendUncertain(error),
    })
}
