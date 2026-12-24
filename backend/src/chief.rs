//! Backend-wide chief authority. Reservations precede external effects; a
//! trusted admission can bind a Agent to a claim. Harness tools require both
//! the claim and the current online registration.
use std::{collections::BTreeSet, io, path::PathBuf, sync::Mutex};
use serde::{Deserialize, Serialize};
use crate::{AppState, files::{FileAccess, FileStore}};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Claim {
    pub claim_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launch_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    pub phase: String,
    // A durable claim cannot be exercised by a connect-argo registration.
    #[serde(skip)]
    pub durable: bool,
}
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Ledger {
    known: BTreeSet<String>,
    /// Explicit release revokes authority, not the observed external outcome.
    retired: Vec<Claim>,
    #[serde(rename = "current", skip_serializing)]
    _legacy_current: Option<serde::de::IgnoredAny>,
}

pub(crate) struct Authority {
    file: PathBuf,
    files: FileStore,
    current: Mutex<Option<Claim>>,
    /// Orders local business authorization commits with registration revocation.
    /// External Herdr calls never hold it.
    pub membership: tokio::sync::Mutex<()>,
}
impl Authority {
    pub fn new(file: PathBuf) -> Self {
        Self { file, files: FileStore, current: Mutex::new(None), membership: tokio::sync::Mutex::new(()) }
    }
    fn with<T>(&self, operation: impl FnOnce(&mut Option<Claim>, Ledger, &FileAccess) -> Result<T, Error>) -> Result<T, Error> {
        self.files.with(std::slice::from_ref(&self.file), |access| {
            let ledger = match access.read(&self.file) {
                Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other)?,
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ledger::default(),
                Err(error) => return Err(error.into()),
            };
            // Keep the file lease through the runtime transition or authorization commit.
            let mut current = self.current.lock().unwrap();
            operation(&mut current, ledger, access)
        }).map_err(Error::from)?
    }
    fn persist(&self, access: &FileAccess, ledger: &Ledger) -> Result<(), Error> {
        let bytes = serde_json::to_vec(ledger).map_err(io::Error::other)?;
        if let Some(parent) = self.file.parent() { access.create_dir_all(parent)?; }
        access.replace(&self.file, &bytes)?;
        Ok(())
    }
    fn remember(&self, access: &FileAccess, mut ledger: Ledger, agent_id: &str) -> Result<(), Error> {
        if !ledger.known.contains(agent_id) {
            ledger.known.insert(agent_id.into());
            self.persist(access, &ledger)?;
        }
        Ok(())
    }
    pub fn current(&self) -> Result<Option<Claim>,Error> { self.with(|current, _, _| Ok(current.clone())) }
    pub fn reserve_launch(&self, launch_id: &str) -> Result<(),Error> {
        self.with(|current, _, _| {
            if current.is_some() { return Err(Error::Occupied); }
            *current = Some(Claim { durable: false, claim_id: crate::agents::new_launch_id(), launch_id: Some(launch_id.into()),agent_id:None,phase:"starting".into() });
            Ok(())
        })
    }
    pub fn launch_failed(&self, launch_id: &str, definite: bool) -> Result<(),Error> {
        self.with(|current, _, _| {
            let Some(claim) = current.as_mut().filter(|claim|claim.launch_id.as_deref()==Some(launch_id)) else { return Ok(()); };
            if definite && claim.agent_id.is_none() { *current = None; }
            else if claim.phase != "registered" { claim.phase = "uncertain".into(); }
            Ok(())
        })
    }
    pub fn bind(&self, launch_id: &str, agent_id: &str) -> Result<(),Error> {
        self.with(|current, ledger, access| {
            let Some(claim) = current.as_mut().filter(|claim|claim.launch_id.as_deref()==Some(launch_id)) else { return Err(Error::NotCurrent); };
            if claim.agent_id.as_deref().is_some_and(|id|id!=agent_id) { return Err(Error::NotCurrent); }
            self.remember(access, ledger, agent_id)?;
            claim.agent_id = Some(agent_id.into());
            claim.phase = "registered".into();
            Ok(())
        })
    }
    pub fn reserve_resume(&self, agent_id: &str) -> Result<String,Error> {
        self.with(|current, ledger, _| {
            if let Some(claim) = current.as_ref() {
                return if claim.agent_id.as_deref() == Some(agent_id) && claim.phase == "registered" {
                    Ok(claim.claim_id.clone())
                } else {
                    Err(Error::Occupied)
                };
            }
            if !ledger.known.contains(agent_id) { return Err(Error::NotCurrent); }
            let claim_id = crate::agents::new_launch_id();
            *current = Some(Claim { durable: false, claim_id:claim_id.clone(), launch_id:None,agent_id:Some(agent_id.into()),phase:"resuming".into() });
            Ok(claim_id)
        })
    }
    pub fn is_known(&self, agent_id: &str) -> Result<bool,Error> { self.with(|_, ledger, _| Ok(ledger.known.contains(agent_id))) }
    pub fn restoring_effect(&self, agent_id: &str, definite_failure: bool) -> Result<(),Error> {
        self.with(|current, ledger, _| {
            if !ledger.known.contains(agent_id) { return Err(Error::NotCurrent); }
            let Some(claim) = current.as_mut().filter(|claim|claim.agent_id.as_deref()==Some(agent_id)) else { return Err(Error::NotCurrent); };
            if claim.phase!="registered" {
                if definite_failure { *current = None; }
                else { claim.phase="uncertain".into(); }
            }
            Ok(())
        })
    }
    pub fn resume_finished(&self, claim_id: &str, success: bool) -> Result<(),Error> {
        self.with(|current, _, _| {
            let Some(claim) = current.as_ref().filter(|claim|claim.claim_id==claim_id) else { return if success { Err(Error::NotCurrent) } else { Ok(()) }; };
            if success && claim.phase != "registered" { return Err(Error::NotCurrent); }
            if !success && claim.phase == "resuming" { *current = None; }
            Ok(())
        })
    }
    #[cfg(windows)]
    pub(crate) fn reserve_durable(&self, agent_id: &str, restoring: bool) -> Result<String, Error> {
        self.with(|current, _, _| {
            if current.is_some() { return Err(Error::Occupied); }
            let claim_id = crate::agents::new_launch_id();
            let phase = if restoring { "resuming" } else { "starting" };
            *current = Some(Claim { durable: true, claim_id: claim_id.clone(), launch_id: None, agent_id: Some(agent_id.into()), phase: phase.into() });
            Ok(claim_id)
        })
    }
    #[cfg(windows)]
    pub(crate) fn register_durable(&self, agent_id: &str, claim_id: &str) -> Result<(), Error> {
        self.with(|current, ledger, access| {
            let claim = current.as_mut().filter(|claim| claim.claim_id == claim_id && claim.agent_id.as_deref() == Some(agent_id))
                .ok_or(Error::NotCurrent)?;
            self.remember(access, ledger, agent_id)?;
            claim.phase = "registered".into();
            Ok(())
        })
    }
    pub fn register(&self, agent_id: &str) -> Result<(),Error> {
        self.with(|current, ledger, _| {
            if !ledger.known.contains(agent_id) { return Err(Error::NotCurrent); }
            let claim = current.as_mut().filter(|claim| claim.agent_id.as_deref() == Some(agent_id))
                .ok_or(Error::NotCurrent)?;
            claim.phase = "registered".into();
            Ok(())
        })
    }
    pub fn release(&self, claim_id:&str) -> Result<Claim,Error> {
        self.with(|current, mut ledger, access| {
            let claim = current.as_ref().filter(|claim|claim.claim_id==claim_id).ok_or(Error::NotCurrent)?;
            ledger.retired.push(claim.clone());
            self.persist(access, &ledger)?;
            Ok(current.take().expect("matched current claim"))
        })
    }
    /// Consumers must call this at the actual dispatch/receipt authorization
    /// point, not cache a previous success or infer authority from Task type.
    pub fn qualify(&self, agent_id: &str) -> Result<Claim,Error> {
        self.authorize(agent_id, |claim| Ok(claim.clone()))
    }
    /// Serialize a local authorization commit with replacement/revocation. The
    /// operation must not await or perform external effects: an authorization
    /// already committed here is not a promise to retract external input.
    pub fn authorize<T>(&self, agent_id: &str, operation: impl FnOnce(&Claim) -> Result<T, Error>) -> Result<T, Error> {
        self.with(|current, _, _| {
            let claim = current.as_ref().filter(|claim| claim.agent_id.as_deref()==Some(agent_id) && claim.phase=="registered").ok_or(Error::NotCurrent)?;
            operation(claim)
        })
    }
}
#[derive(Debug)]
pub(crate) enum Error { Occupied, NotCurrent, Authentication(crate::sessions::SessionEventError), Storage(io::Error) }
impl From<io::Error> for Error { fn from(error: io::Error) -> Self { Self::Storage(error) } }
pub(crate) async fn get_current(state: &AppState) -> Result<Option<Claim>, Error> {
    let _membership = state.chief.membership.lock().await;
    state.chief.current()
}
pub(crate) async fn release(state: &AppState, claim_id: &str) -> Result<Claim, Error> {
    let _membership = state.chief.membership.lock().await;
    let released = state.chief.release(claim_id)?;
    Ok(released)
}
pub(crate) async fn qualify(state: &AppState, agent_id: &str) -> Result<Claim, Error> {
    let _membership = state.authorize_agent(agent_id).await.map_err(Error::Authentication)?;
    state.chief.qualify(agent_id)
}

pub(crate) async fn locate(state: &AppState) -> Result<serde_json::Value, crate::agents::Error> {
    use crate::agents::Error;
    let unavailable = || Error::NotFound("chief-unavailable", "当前 chief 没有已确认的在线 Herdr 目标。".into());
    let claim = get_current(state).await.map_err(Error::Chief)?
        .filter(|claim| claim.phase == "registered").ok_or_else(unavailable)?;
    let agent_id = claim.agent_id.as_deref().ok_or_else(unavailable)?;
    let verified = state.sessions.verify_instance(agent_id).await
        .map_err(|error| Error::Internal("chief-lookup-failed", error.message()))?.ok_or_else(unavailable)?;
    let instance = {
        let _membership = state.chief.membership.lock().await;
        if !state.chief.current().map_err(Error::Chief)?.is_some_and(|current| current.claim_id == claim.claim_id && current.phase == "registered") {
            return Err(unavailable());
        }
        state.sessions.current_instance(agent_id, verified).await.ok_or_else(unavailable)?
    };
    instance.focus().await
        .map_err(|error| Error::Internal("chief-focus-failed", error.message()))?;
    Ok(serde_json::json!({"outcome":"located","matchCount":1,"message":"已定位到当前 chief 的终端。"}))
}
