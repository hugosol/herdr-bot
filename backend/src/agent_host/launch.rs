//! A launch report is not a session registration. Verify native ownership
//! independently and bind the acknowledged registration to this launch.

use std::{collections::HashMap, path::Path, sync::{Arc, Mutex, Weak}, time::{Duration, Instant}};

use crate::agents::history::{Entry, ForkSource, History, RecordedGroup, RecordSelector, Registration, TaskLaunch};
use crate::agents::progress::NativeEvents;
use serde::Deserialize;
use tokio::sync::watch;

use super::{AgentInstance, AgentTarget, HostError, LaunchVerificationError, NativeSession, OwnerEvidence, host::LaunchProof, identity::native_error};

pub(crate) const LAUNCH_ID_ENV: &str = "PI_ARGONAUTS_LAUNCH_ID";
pub(super) const CONNECT_ARGO_ENTRYPOINT_ENV: &str = "PI_ARGONAUTS_CONNECT_ARGO_ENTRYPOINT";

#[derive(Clone, Copy)]
pub(crate) struct Bootstrap<'a> {
    pub(super) launch_id: &'a str,
    pub(super) connect_argo_entrypoint: &'a str,
}

pub(crate) fn same_launch_path(left: &str, right: &str) -> bool {
    fn normal(path: &str) -> std::borrow::Cow<'_, str> {
        if path.starts_with(r"\\?\") { crate::docks::display_path(Path::new(path)).into() } else { path.into() }
    }
    crate::docks::same_path(&normal(left), &normal(right))
}

const READY_TIMEOUT: Duration = Duration::from_secs(30);
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Report {
    launch_id: String,
    harness: String,
    cwd: String,
    pid: u32,
    session_file: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct LaunchCorrelation {
    launch_id: String,
}

#[derive(Clone, Copy)]
pub(crate) enum Phase { Identity, Ready, Ended }

#[derive(Debug, Clone, PartialEq, Eq)]
struct Owner {
    session_id: String,
    pid: u32,
    cwd: String,
    session_file: Option<String>,
}

pub(crate) const ADMISSION_WAIT: &str = "native launch and Agent registration";

#[derive(Default)]
struct State {
    proof: Option<Arc<dyn LaunchProof>>,
    owner: Option<Owner>,
    identity: bool,
    early_ready: Option<Owner>,
    ready: bool,
    failure: Option<HostError>,
    registered: Option<Registered>,
    closed: bool,
}

struct Pending {
    events: Option<Arc<NativeEvents>>,
    kind: &'static str,
    cwd: Option<String>,
    origin: Origin,
    business: bool,
    state: watch::Sender<State>,
}

struct Registered { owner: Owner, agent_id: String, stamp: crate::sessions::AgentStamp, token_seen: bool }

#[derive(Clone, Copy)]
pub(crate) enum LaunchRole { Standalone, Chief, Business }

enum Origin {
    Task { facts: Arc<TaskLaunch>, role: LaunchRole },
    Restore(ExpectedSession),
}

impl Pending {
    fn restore(&self) -> Option<&ExpectedSession> {
        if let Origin::Restore(expected) = &self.origin { Some(expected) } else { None }
    }
}

struct ExpectedSession { agent_id: String, id: String, file: Option<String>, chief: bool }

impl ExpectedSession {
    async fn matches(&self, native: &NativeSession, kind: &str) -> bool {
        if native.session_id == self.id {
            return self.file.as_deref().is_none_or(|selected| {
                native.session_file.as_deref().is_some_and(|path| same_launch_path(path, selected))
            });
        }
        kind == "omp" && super::identity::omp_continues(&self.id, self.file.as_deref(), native).await
    }

    fn pending_file(native: &NativeSession) -> bool {
        native.startup_identity_path.is_some() || native.session_file.as_deref().is_some_and(|file| !Path::new(file).is_file())
    }
}

pub(crate) struct Admission {
    pending: Arc<Pending>,
    target: Option<Arc<dyn AgentTarget>>,
    owner: Owner,
    native: NativeSession,
}

pub(crate) struct InstanceRegistration {
    instance: AgentInstance,
    startup: Weak<Pending>,
    acknowledged: bool,
}

impl InstanceRegistration {
    pub(crate) fn attached(target: Option<Arc<dyn AgentTarget>>) -> Self {
        Self {
            instance: AgentInstance { observer: Default::default(), target },
            startup: Weak::new(),
            acknowledged: false,
        }
    }

    pub(crate) fn instance(&self) -> &AgentInstance { &self.instance }

    pub(crate) fn controllable(&self) -> Option<&AgentInstance> {
        (self.acknowledged && self.instance.target.is_some()).then_some(&self.instance)
    }

    pub(crate) fn discard_ended_target(&mut self) {
        if self.instance.target.as_ref().is_some_and(|target| target.ended()) { self.instance.target = None; }
    }

    pub(crate) fn release_target(self) -> Option<Arc<dyn AgentTarget>> {
        self.revoke();
        self.instance.target.filter(|target| self.acknowledged && !target.ended())?.for_next_admission()
    }

    pub(crate) fn report(&mut self, state: Option<crate::sessions::StateValue>, sequence: Option<u64>) -> bool {
        let changed = self.instance.observer.report(state, sequence);
        if self.acknowledged { return changed; }
        self.acknowledged = true;
        if let Some(pending) = self.startup.upgrade() {
            pending.state.send_modify(|state| {
                if let Some(registered) = &mut state.registered { registered.token_seen = true; }
            });
        }
        changed
    }

    pub(crate) fn revoke(&self) {
        if let Some(target) = &self.instance.target { target.revoke_pending(); }
        if let Some(pending) = self.startup.upgrade() {
            pending.state.send_if_modified(|state| !std::mem::replace(&mut state.closed, true));
        }
    }
}

pub(crate) struct Launches {
    pending: Mutex<HashMap<String, Arc<Pending>>>,
    clock: Arc<dyn crate::clock::Clock>,
    sessions: Arc<crate::sessions::SessionsState>,
}

pub(crate) struct Launch {
    launches: Arc<Launches>,
    id: String,
    pending: Arc<Pending>,
}

impl Launches {
    pub(crate) fn new(sessions: Arc<crate::sessions::SessionsState>) -> Self {
        Self { pending: Mutex::new(HashMap::new()), clock: sessions.clock(), sessions }
    }

    pub(crate) fn collect_pending_cwds(&self, cwds: &mut Vec<String>) {
        let pending = self.pending.lock().unwrap();
        cwds.extend(pending.values().filter_map(|launch| {
            let state = launch.state.borrow();
            if state.closed || state.failure.is_some() { return None; }
            launch.cwd.clone()
        }));
    }

    pub(crate) fn begin_task(self: &Arc<Self>, kind: &'static str, cwd: Option<&str>, facts: TaskLaunch, role: LaunchRole, business: bool, events: Option<Arc<NativeEvents>>) -> Result<Launch, HostError> {
        self.track(kind, cwd, Origin::Task { facts: Arc::new(facts), role }, business, events)
    }

    pub(crate) fn begin_restore(self: &Arc<Self>, agent_id: &str, kind: &'static str, cwd: Option<&str>, session_id: &str, file: Option<&str>, business: bool, chief: bool) -> Result<Launch, HostError> {
        self.track(kind, cwd, Origin::Restore(ExpectedSession { agent_id: agent_id.to_owned(), id: session_id.to_owned(), file: file.map(str::to_owned), chief }), business, None)
    }

    fn track(self: &Arc<Self>, kind: &'static str, cwd: Option<&str>, origin: Origin, business: bool, events: Option<Arc<NativeEvents>>) -> Result<Launch, HostError> {
        let id = super::secure_id().map_err(|error| HostError::NotStarted(format!("launch entropy unavailable: {error}")))?;
        let pending = Arc::new(Pending {
            kind, cwd: cwd.map(str::to_owned), origin, business, events,
            state: watch::channel(State::default()).0,
        });
        self.pending.lock().unwrap().insert(id.clone(), Arc::clone(&pending));
        Ok(Launch { launches: Arc::clone(self), id, pending })
    }

    pub(crate) async fn admission(
        &self, launch: LaunchCorrelation, session_id: &str,
        kind: &str, cwd: &str, pid: u32, session_file: Option<&str>,
    ) -> Result<Admission, ()> {
        let pending = self.pending.lock().unwrap().get(&launch.launch_id).cloned().ok_or(())?;
        if kind != pending.kind || pid == 0 || !Path::new(cwd).is_absolute()
            || pending.cwd.as_deref().is_some_and(|expected| !same_launch_path(cwd, expected))
            || session_file.is_some_and(|path| !Path::new(path).is_absolute())
            || pending.restore().is_some() && !Path::new(cwd).is_dir()
        { return Err(()); }
        let mut receiver = pending.state.subscribe();
        let proof = tokio::time::timeout(READY_TIMEOUT, receiver.wait_for(|state| state.proof.is_some() || state.closed))
            .await.map_err(|_| ())?.map_err(|_| ())?.proof.clone().ok_or(())?;
        let native = proof.verify(OwnerEvidence { kind, cwd, pid, id: session_id, file: session_file }).await.map_err(|_| ())?;
        if let Some(selected) = pending.restore() {
            if ExpectedSession::pending_file(&native) || !selected.matches(&native, kind).await { return Err(()); }
        }
        let owner = Owner { session_id: session_id.to_owned(), pid, cwd: cwd.to_owned(), session_file: session_file.map(str::to_owned) };
        Ok(Admission { pending, target: proof.target(), owner, native })
    }

    pub(crate) async fn accept(
        &self, session_id: String, report: Report, phase: Phase,
    ) -> Result<(), ()> {
        let pending = match self.pending.lock().unwrap().get(&report.launch_id).cloned() {
            Some(pending) => pending,
            // A native agent can exit after its launch was already closed (for example a
            // losing Resume admission). The exit report mutates nothing, so accept it.
            None if matches!(phase, Phase::Ended) => return Ok(()),
            None => return Err(()),
        };
        let wrong_kind = report.harness != pending.kind;
        let restore_identity = pending.restore().is_some() && matches!(phase, Phase::Identity);
        if (wrong_kind && !restore_identity) || report.pid == 0
            || session_id.trim().is_empty() || !Path::new(&report.cwd).is_absolute()
            || pending.cwd.as_deref().is_some_and(|cwd| !same_launch_path(&report.cwd, cwd))
            || report.session_file.as_deref().is_some_and(|path| !Path::new(path).is_absolute())
        {
            return Err(());
        }
        let owner = Owner { session_id, pid: report.pid, cwd: report.cwd, session_file: report.session_file };
        // An exiting process may no longer be observable. Only previously
        // verified evidence can terminate this launch without a live check.
        if matches!(phase, Phase::Ended) && pending.state.send_if_modified(|state| {
            if state.rejects(&owner) || !(state.owner.is_some() || state.registered.is_some()
                || state.early_ready.as_ref() == Some(&owner)) { return false; }
            state.closed = true;
            true
        }) { return Ok(()); }
        let mut state = pending.state.subscribe();
        let proof = tokio::time::timeout(READY_TIMEOUT, state.wait_for(|state| state.proof.is_some() || state.closed))
            .await.map_err(|_| ())?.map_err(|_| ())?.proof.clone().ok_or(())?;
        {
            let state = state.borrow();
            if state.rejects(&owner) { return Err(()); }
            if matches!(phase, Phase::Identity) && state.identity || matches!(phase, Phase::Ready) && state.ready {
                return Ok(());
            }
        }
        let verified = proof.verify(OwnerEvidence {
            kind: pending.kind, cwd: &owner.cwd, pid: owner.pid, id: &owner.session_id, file: owner.session_file.as_deref(),
        }).await;
        let (error, terminal) = match verified {
            Ok(_) if wrong_kind => (Some(native_error("reported recovery harness conflicts with the selected Agent")), true),
            Ok(native) if {
                if let Some(selected) = pending.restore() { !selected.matches(&native, pending.kind).await } else { false }
            } => (Some(HostError::NativeSessionMismatch), true),
            Ok(native) if pending.restore().is_some() && ExpectedSession::pending_file(&native) => return Err(()),
            Ok(_) => (None, false),
            Err(LaunchVerificationError::ReportedIdentity(error)) => (Some(error), restore_identity),
            Err(error @ LaunchVerificationError::Ended) => (Some(error.into()), false),
            Err(LaunchVerificationError::Unproven(error)) => (Some(error), false),
        };
        if let Some(error) = error {
            eprintln!("launch evidence rejected: {}", error.message());
            if terminal {
                pending.state.send_if_modified(|state| {
                    if state.rejects(&owner) { return false; }
                    state.failure = Some(error);
                    true
                });
            }
            return Err(());
        }
        let mut accepted = false;
        pending.state.send_if_modified(|state| {
            if state.rejects(&owner) { return false; }
            accepted = true;
            match phase {
                Phase::Identity => {
                    if state.identity { return false; }
                    state.ready = state.early_ready.take().is_some_and(|early| early == owner);
                    if let Some(events) = &pending.events {
                        let mut events = events.lock().unwrap();
                        events.identity = Some(Instant::now());
                        if !state.ready { events.ready = None; }
                    }
                    state.owner = Some(owner);
                    state.identity = true;
                    true
                }
                Phase::Ready => {
                    if state.ready || state.early_ready.as_ref() == Some(&owner) { return false; }
                    // Show verified reports immediately. Only the identity match authorizes input.
                    if let Some(events) = &pending.events { events.lock().unwrap().ready = Some(Instant::now()); }
                    if state.identity { state.ready = true; } else { state.early_ready = Some(owner); }
                    true
                }
                Phase::Ended => {
                    state.owner = Some(owner);
                    state.closed = true;
                    true
                }
            }
        });
        accepted.then_some(()).ok_or(())
    }
}

impl Admission {
    pub(crate) fn business(&self) -> bool { self.pending.business }

    pub(crate) fn restores_chief(&self) -> bool { self.pending.restore().is_some_and(|expected| expected.chief) }

    pub(crate) fn role(&self) -> Option<LaunchRole> {
        match &self.pending.origin {
            Origin::Task { role, .. } => Some(*role),
            Origin::Restore(_) => None,
        }
    }


    pub(crate) async fn save_history(&self, history: &History, mut registration: Registration, sources: Vec<ForkSource>) -> anyhow::Result<Option<RecordedGroup>> {
        match &self.pending.origin {
            Origin::Task { facts, .. } => {
                registration.cwd.clone_from(&self.native.cwd);
                registration.session_file.clone_from(&self.native.session_file);
                history.record(registration, sources, Entry::Launch {
                    facts: Arc::clone(facts), startup_path: self.native.startup_identity_path.clone(),
                }).await
            }
            Origin::Restore(expected) => {
                let selected = RecordSelector { agent_id: expected.agent_id.clone(),
                    harness: self.pending.kind.into(), session_id: expected.id.clone() };
                if self.native.session_id == expected.id {
                    history.refresh_name(selected, registration.session_name).await
                } else {
                    history.record(registration, Vec::new(), Entry::Continuation(selected)).await
                }
            }
        }
    }

    // Registration attempts are serialized by the membership lock. A replay
    // must not turn occupancy of this very launch into a terminal failure.
    pub(crate) fn available(&self) -> bool {
        let state = self.pending.state.borrow();
        state.registered.is_none() && !state.rejects(&self.owner)
    }

    pub(crate) fn reject(&self, error: HostError) {
        self.pending.state.send_if_modified(|state| {
            if state.rejects(&self.owner) || state.registered.is_some() { return false; }
            state.failure = Some(error);
            true
        });
    }

    pub(crate) fn confirm(self, agent_id: &str, stamp: crate::sessions::AgentStamp) -> Option<InstanceRegistration> {
        // Qualification can await role checks. An end or timeout during that
        // interval wins over the in-flight registration.
        self.pending.state.send_if_modified(|state| {
            if state.rejects(&self.owner) || state.registered.is_some() { return false; }
            if let Some(events) = &self.pending.events {
                let mut events = events.lock().unwrap();
                events.registration = Some(Instant::now());
                if state.early_ready.as_ref().is_some_and(|early| *early != self.owner) { events.ready = None; }
            }
            state.registered = Some(Registered { owner: self.owner, agent_id: agent_id.into(), stamp, token_seen: false });
            true
        }).then(|| InstanceRegistration { startup: Arc::downgrade(&self.pending), ..InstanceRegistration::attached(self.target) })
    }
}

impl State {
    fn rejects(&self, owner: &Owner) -> bool {
        self.closed || self.failure.is_some()
            || self.owner.as_ref().is_some_and(|active| active != owner)
            || self.registered.as_ref().is_some_and(|active| active.owner != *owner)
    }

}

impl Launch {
    /// A verified native owner proves startup independently of the host receipt.
    pub(crate) fn start_effect(&self, receipt: super::HarnessStartOutcome) -> super::HarnessStartOutcome {
        let state = self.pending.state.borrow();
        if state.owner.is_some() || state.early_ready.is_some() || state.registered.is_some() {
            super::HarnessStartOutcome::Started
        } else {
            receipt
        }
    }

    pub(crate) fn admitted_session(&self) -> Option<(String, String)> {
        self.pending.state.borrow().registered.as_ref().filter(|registered| registered.token_seen)
            .map(|registered| (registered.agent_id.clone(), registered.owner.session_id.clone()))
    }

    pub(crate) async fn recover_lost_receipt(&self) -> bool {
        let (stamp, warning) = {
            let state = self.pending.state.borrow();
            let Some(registration) = state.registered.as_ref().filter(|row| row.token_seen) else { return false; };
            (registration.stamp, state.proof.as_ref().and_then(|proof| proof.missing_controls()))
        };
        if let Some(warning) = warning {
            self.sessions().warn_host_control(stamp, warning).await;
        }
        true
    }

    pub(crate) fn options(&self) -> &crate::agents::history::LaunchOptions {
        match &self.pending.origin {
            Origin::Task { facts, .. } => &facts.options,
            Origin::Restore(_) => unreachable!("only a started Task has initial actions"),
        }
    }

    pub(crate) fn bootstrap<'a>(&'a self, connect_argo_entrypoint: &'a str) -> Bootstrap<'a> {
        Bootstrap { launch_id: &self.id, connect_argo_entrypoint }
    }

    pub(crate) fn bind_proof(&self, proof: Arc<dyn LaunchProof>) {
        self.pending.state.send_modify(|state| state.proof = Some(proof));
    }

    pub(crate) fn readiness_deadline(&self) -> Instant { self.launches.clock.now() + READY_TIMEOUT }

    pub(crate) async fn ready(&self, agent_id: &str, deadline: Instant) -> Result<(), HostError> {
        let mut receiver = self.pending.state.subscribe();
        drop(self.wait_for(&mut receiver, deadline, true).await?);
        self.require_admission(agent_id).await
    }

    pub(crate) async fn restored(&self) -> Result<(NativeSession, Option<AgentInstance>), HostError> {
        let mut receiver = self.pending.state.subscribe();
        let (owner, proof, agent_id) = {
            let state = self.wait_for(&mut receiver, self.readiness_deadline(), false).await?;
            let registration = state.registered.as_ref().expect("verified launch registration");
            (registration.owner.clone(), state.proof.clone().expect("verified launch owner"), registration.agent_id.clone())
        };
        // Resume is about to operate a terminal; recheck its current owner first.
        self.verify(proof.as_ref(), &owner, &agent_id).await
    }

    pub(crate) async fn admitted(&self, deadline: Instant) -> Result<(String, String), HostError> {
        let mut receiver = self.pending.state.subscribe();
        let (cwd, agent_id) = {
            let state = self.wait_for(&mut receiver, deadline, false).await?;
            let registration = state.registered.as_ref().expect("verified launch registration");
            (registration.owner.cwd.clone(), registration.agent_id.clone())
        };
        self.require_admission(&agent_id).await?;
        Ok((cwd, agent_id))
    }

    async fn wait_for<'a>(&self, receiver: &'a mut watch::Receiver<State>, deadline: Instant, require_ready: bool) -> Result<watch::Ref<'a, State>, HostError> {
        let state = tokio::select! {
            biased;
            state = receiver.wait_for(|state| {
                state.failure.is_some() || state.closed || state.identity && (!require_ready || state.ready)
                    && state.registered.as_ref().is_some_and(|registration| registration.token_seen)
            }) => state.map_err(|_| native_error("launch evidence no longer available"))?,
            () = crate::clock::sleep_until(self.launches.clock.as_ref(), deadline) => {
                let description = if require_ready { "native input readiness" }
                    else if self.pending.restore().is_none() && self.pending.state.borrow().registered.as_ref().is_some_and(|row| !row.token_seen) {
                        return Err(HostError::AgentAdmission { code: "registration-unconfirmed",
                            message: "登记已保存，但未收到本次接入凭据的确认；未放行初始输入，不会自动重试登记。" });
                    } else { ADMISSION_WAIT };
                return Err(HostError::Timeout(description));
            },
        };
        if let Some(error) = &state.failure { return Err(error.clone()); }
        if state.closed {
            return Err(native_error("launch owner ended before input"));
        }
        Ok(state)
    }

    pub(crate) fn sessions(&self) -> &crate::sessions::SessionsState { &self.launches.sessions }

    async fn verify(&self, proof: &dyn LaunchProof, owner: &Owner, agent_id: &str) -> Result<(NativeSession, Option<AgentInstance>), HostError> {
        let identity = proof.verify(OwnerEvidence {
            kind: self.pending.kind, cwd: &owner.cwd, pid: owner.pid, id: &owner.session_id, file: owner.session_file.as_deref(),
        }).await?;
        if let Some(selected) = self.pending.restore() {
            if ExpectedSession::pending_file(&identity) || !selected.matches(&identity, self.pending.kind).await {
                return Err(HostError::NativeSessionMismatch);
            }
        }
        let focus = self.with_instance(agent_id, |instance| {
            instance.supports_focus().then(|| instance.clone())
        }).await?;
        Ok((identity, focus))
    }

    pub(crate) fn admission_stamp(&self, agent_id: &str) -> Result<crate::sessions::AgentStamp, HostError> {
        let state = self.pending.state.borrow();
        if let Some(error) = &state.failure { return Err(error.clone()); }
        let registration = state.registered.as_ref().filter(|row| row.agent_id == agent_id && row.token_seen)
            .ok_or_else(|| native_error("Agent registration is no longer valid for the launch owner"))?;
        if state.closed || !state.identity {
            return Err(native_error("launch owner ended before input"));
        }
        Ok(registration.stamp)
    }

    pub(crate) async fn require_admission(&self, agent_id: &str) -> Result<(), HostError> {
        self.with_instance(agent_id, |_| ()).await
    }

    async fn with_instance<R>(&self, agent_id: &str, read: impl FnOnce(&AgentInstance) -> R) -> Result<R, HostError> {
        self.launches.sessions.with_current_instance(agent_id, self.admission_stamp(agent_id)?, read).await
            .map_err(|_| native_error("Agent registration is not online for the launch owner"))
    }
}

impl Drop for Launch {
    fn drop(&mut self) {
        self.pending.state.send_modify(|state| state.closed = true);
        self.launches.pending.lock().unwrap().remove(&self.id);
    }
}

// App's Windows frontend starts a launcher through the core. The core pins
// the root PID; check real process ancestry rather than treating that PID or
// the terminal address as the native agent's PID.
#[cfg(windows)]
pub(super) fn process_is_descendant(root: u32, mut child: u32) -> bool {
    use std::{mem::size_of, os::windows::io::{FromRawHandle, OwnedHandle}};
    use windows_sys::Win32::{Foundation::{FILETIME, INVALID_HANDLE_VALUE, STILL_ACTIVE}, System::{Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS}, Threading::{GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION}}};

    fn started(pid: u32) -> Option<u64> {
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if process.is_null() { return None; }
        let _handle = unsafe { OwnedHandle::from_raw_handle(process.cast()) };
        let mut exit_code = 0;
        if unsafe { GetExitCodeProcess(process, &mut exit_code) } == 0 || exit_code != STILL_ACTIVE as u32 {
            return None;
        }
        let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
        if unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) } == 0 { return None; }
        Some((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
    }

    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE { return false; }
    let _handle = unsafe { OwnedHandle::from_raw_handle(snapshot.cast()) };
    let mut record = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    let mut found = unsafe { Process32FirstW(snapshot, &mut record) };
    let mut processes = Vec::new();
    while found != 0 {
        processes.push((record.th32ProcessID, record.th32ParentProcessID));
        found = unsafe { Process32NextW(snapshot, &mut record) };
    }
    let Some(mut child_started) = started(child) else { return false; };
    for _ in 0..processes.len() {
        let Some((_, parent)) = processes.iter().find(|(pid, _)| *pid == child) else { break; };
        let Some(parent_started) = started(*parent) else { break; };
        if parent_started > child_started || *parent == child { break; }
        if *parent == root { return true; }
        child = *parent;
        child_started = parent_started;
    }
    false
}

#[cfg(target_os = "linux")]
pub(super) fn process_is_descendant(root: u32, mut child: u32) -> bool {
    while child > 1 {
        let Some(parent) = std::fs::read_to_string(format!("/proc/{child}/stat")).ok()
            .and_then(|stat| stat.rsplit_once(") ")?.1.split_whitespace().nth(1)?.parse::<u32>().ok()) else { return false; };
        if parent == root { return true; }
        if parent == child { return false; }
        child = parent;
    }
    false
}

#[cfg(not(any(windows, target_os = "linux")))]
pub(super) fn process_is_descendant(_root: u32, _child: u32) -> bool { false }

/// The report supplies the native identity; an existing file may corroborate
/// it, but an allocated path is not considered a persisted session file.
pub(super) async fn reported_native_session(kind: &str, cwd: &str, session_id: &str, file: Option<&str>) -> Result<NativeSession, HostError> {
    let report = NativeSession { session_id: session_id.into(), cwd: cwd.into(), session_file: file.map(str::to_owned), startup_identity_path: None };
    let Some(file) = file else { return Ok(report); };
    let file = std::path::PathBuf::from(file);
    let allow_title = kind == "omp";
    let deadline = tokio::time::Instant::now() + super::identity::QUERY_TIMEOUT;
    let mut identity = tokio::task::spawn_blocking(move || super::identity::native_header_or_pending(file, allow_title, deadline, Some(report)))
        .await.map_err(|error| native_error(&format!("cannot inspect native file: {error}")))??;
    if identity.session_id != session_id { return Err(native_error("reported session file belongs to another native session")); }
    if identity.cwd != cwd { identity.cwd = cwd.into(); }
    Ok(identity)
}
