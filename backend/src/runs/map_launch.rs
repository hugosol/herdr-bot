//! Manager startup errors, independent of the HTTP readback and Trigger.

use crate::chats::startup::{StartError, TaskStartFailure};
use crate::herdr::{AgentLaunchEffect, HerdrError};

pub(crate) enum Error {
    AgentStartRejected(HerdrError),
    Unknown { effect: AgentLaunchEffect, cause: Cause },
}

pub(crate) enum Cause {
    Host(HerdrError),
    Internal(String),
    Interrupted(tokio::task::JoinError),
}

/// Only verified failures before manager agent startup are matchable.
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
    pub(super) fn from_start(failure: TaskStartFailure, effect: AgentLaunchEffect) -> Self {
        match failure {
            TaskStartFailure::Start(StartError::Agent { error: error @ HerdrError::AgentStartRejected { .. }, .. })
                if effect == AgentLaunchEffect::NotStarted => Self::AgentStartRejected(error),
            TaskStartFailure::Start(StartError::Tab(error) | StartError::Agent { error, .. })
            | TaskStartFailure::Admission(error) => Self::Unknown { effect, cause: Cause::Host(error) },
        }
    }

    pub(crate) fn effect(&self) -> AgentLaunchEffect {
        match self {
            Self::AgentStartRejected(_) => AgentLaunchEffect::NotStarted,
            Self::Unknown { effect, .. } => *effect,
        }
    }

    pub(crate) fn fallback_candidate(&self) -> Option<Fallback> {
        match self {
            Self::AgentStartRejected(_) => Some(Fallback::AgentStartRejected),
            Self::Unknown { .. } => None,
        }
    }

    pub(crate) fn code(&self) -> &'static str {
        match self {
            Self::AgentStartRejected(error) | Self::Unknown { cause: Cause::Host(error), .. } => error.code(),
            Self::Unknown { cause: Cause::Internal(_), .. } => "map-startup-failed",
            Self::Unknown { cause: Cause::Interrupted(_), .. } => "map-startup-interrupted",
        }
    }

    pub(super) fn message(&self) -> String {
        match self {
            Self::AgentStartRejected(error) | Self::Unknown { cause: Cause::Host(error), .. } => error.message(),
            Self::Unknown { cause: Cause::Internal(message), .. } => message.clone(),
            Self::Unknown { cause: Cause::Interrupted(error), .. } => error.to_string(),
        }
    }

    pub(super) fn into_message(self) -> String {
        match self {
            Self::Unknown { cause: Cause::Internal(message), .. } => message,
            error => error.message(),
        }
    }
}
