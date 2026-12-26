//! Resolve the current chief when a scheduled Trigger fires, never at save time.
use crate::{AppState, chief};

#[derive(Debug)]
pub(crate) enum MessageError {
    ChiefAbsent,
    ChiefOffline,
    ChiefStarting,
    ChiefRestoring,
    ChiefOccupied,
    ChiefChanged,
    ChiefLookup(chief::Error),
    NativeRejected(&'static str),
    NativeUncertain(&'static str),
}

impl MessageError {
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
            Self::NativeRejected(code) => ("message-send-rejected", code),
            Self::NativeUncertain(code) => ("message-send-uncertain", code),
        }
    }
}

pub(crate) async fn send(state: &AppState, text: &str) -> Result<(), MessageError> {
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
        return crate::pi_durable::send_trigger_message(state, agent_id, &claim.claim_id, text).await;
    }
    Err(MessageError::ChiefOffline)
}
