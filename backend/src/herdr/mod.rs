//! Herdr integration shared by Chat, workflow, and report delivery.
//!
//! Callers use this module's control and identity interface; CLI transport and
//! native identity evidence stay private. Placement selects positions without
//! creating or navigating them. Business authority and persistence stay with
//! the calling modules.

mod app;
mod client;
mod identity;
pub(crate) mod launch;
pub(crate) mod native_status;
pub(crate) mod placement;

pub use client::{AgentLaunchEffect, CreatedTab, HerdrClient, HerdrError, NavigationTarget, Workspace};
pub(crate) use app::nonce as secure_id;
pub(crate) use client::{LaunchTarget, LaunchVerificationError};
pub use identity::NativeSession;
pub(crate) use identity::read_existing_native_id;
