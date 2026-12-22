//! Initial Agent message assembly from verified launch facts. Callers own role
//! selection, file resolution, admission, and submission.
mod compose;
mod context;
mod dictionary;
mod roles;

pub(crate) use context::ChiefDelegationContext;
pub(crate) use dictionary::config_instructions;
pub use dictionary::{Field, PromptDictionary};
