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
    pub(crate) fn require_herdr(&self, _state: &AppState) -> Result<(), crate::tasks::TaskError> {
        #[cfg(windows)]
        if let Self::Chat { chat_id } = self && _state.pi_durable.contains_chat(chat_id) {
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
            Self::HostLookup(error) => ("message-lookup-failed", error.code()),
            Self::SendRejected(error) => ("message-send-rejected", error.code()),
            Self::SendUncertain(error) => ("message-send-uncertain", error.code()),
        }
    }
}

pub(crate) async fn send(state: &AppState, recipient: &Target, text: &str) -> Result<(), MessageError> {
    recipient.require_herdr(state).map_err(|_| MessageError::DurableUnsupported)?;
    let claim = match recipient {
        Target::Chat { .. } => None,
        Target::CurrentChief => {
            let claim = chief::get_current(state).await.map_err(MessageError::ChiefLookup)?
                .ok_or(MessageError::ChiefAbsent)?;
            match claim.phase.as_str() {
                "registered" => Some(claim),
                "starting" | "awaiting-registration" => return Err(MessageError::ChiefStarting),
                "resuming" => return Err(MessageError::ChiefRestoring),
                _ => return Err(MessageError::ChiefOccupied),
            }
        }
    };
    let chat_id = match recipient {
        Target::Chat { chat_id } => chat_id,
        Target::CurrentChief => claim.as_ref().and_then(|claim| claim.chat_id.as_ref())
            .ok_or(MessageError::ChiefOccupied)?,
    };
    let verified = match recipient {
        Target::Chat { .. } => state.sessions.verify_chat_target(&state.herdr, chat_id).await,
        Target::CurrentChief => state.sessions.verify_target(&state.herdr, chat_id).await,
    }.map_err(MessageError::HostLookup)?;
    let target = {
        // The native lookup awaited external I/O. Commit authorization only
        // after checking the same live registration and the same chief claim.
        let _membership = state.chief.membership.lock().await;
        let target = match verified {
            Some(verified) => state.sessions.current_target(chat_id, verified).await,
            None => None,
        };
        if let Some(claim) = &claim {
            state.chief.authorize(chat_id, |current| {
                if current.claim_id != claim.claim_id { return Err(chief::Error::NotCurrent); }
                Ok(())
            }).map_err(|error| match error {
                chief::Error::NotCurrent => MessageError::ChiefChanged,
                error => MessageError::ChiefLookup(error),
            })?;
        }
        target.ok_or(if claim.is_some() { MessageError::ChiefOffline } else { MessageError::ChatUnavailable })?
    };
    // No additional host lookup or focus between authorization and submission.
    // A later role change cannot recall an already authorized submission.
    target.submit_observed(&state.herdr, text).await.map_err(|error| match error {
        HerdrError::NotStarted(_) | HerdrError::InputBlocked { .. } => MessageError::SendRejected(error),
        // A generic CLI error can follow a partial write.
        error => MessageError::SendUncertain(error),
    })
}
