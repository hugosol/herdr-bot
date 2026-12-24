//! Shared launch, process ownership, native identity and host controls.
use std::io;
#[cfg(unix)]
use std::{fs::File, io::Read};

mod client;
#[cfg(windows)]
mod worker;
pub(crate) mod host;
mod identity;
mod instance;
pub(crate) mod launch;
pub(crate) mod native_status;

pub(crate) use client::HostClient;
pub(crate) use instance::AgentInstance;
pub use host::{HarnessStartOutcome, HostError};
pub(crate) use host::{AgentTarget, LaunchVerificationError, OwnerEvidence};
pub use identity::NativeSession;
pub(crate) use identity::read_existing_native;

pub(crate) fn secure_id() -> io::Result<String> {
    let mut bytes = [0u8; 16];
    random_bytes(&mut bytes)?;
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut nonce = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        nonce.push(char::from(HEX[usize::from(byte >> 4)]));
        nonce.push(char::from(HEX[usize::from(byte & 15)]));
    }
    Ok(nonce)
}

#[cfg(unix)]
fn random_bytes(bytes: &mut [u8; 16]) -> io::Result<()> {
    File::open("/dev/urandom")?.read_exact(bytes)
}

#[cfg(windows)]
fn random_bytes(bytes: &mut [u8; 16]) -> io::Result<()> {
    #[link(name = "bcrypt")]
    unsafe extern "system" {
        fn BCryptGenRandom(algorithm: *mut std::ffi::c_void, buffer: *mut u8, len: u32, flags: u32) -> i32;
    }
    const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 2;
    // This flag selects the system RNG with a null algorithm handle.
    let status = unsafe { BCryptGenRandom(std::ptr::null_mut(), bytes.as_mut_ptr(), bytes.len() as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    if status >= 0 { Ok(()) } else { Err(io::Error::other(format!("BCryptGenRandom: NTSTATUS {status:#x}"))) }
}
