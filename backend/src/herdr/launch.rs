//! A launch report is not a session registration. Only the owner of a new,
//! independently observed terminal can authorize that terminal's first input.

use std::{collections::HashMap, future::Future, path::Path, sync::{Arc, Mutex, Weak}, time::{Duration, Instant}};

use crate::chats::history::{ForkSource, History, RecordedGroup, RecordSelector, Registration, TaskLaunch};
use serde::Deserialize;
use tokio::sync::watch;

use super::{HerdrClient, HerdrError, NativeSession, client::{LaunchTarget, LaunchVerificationError}, identity::native_error};

pub(crate) const LAUNCH_ID_ENV: &str = "HERDR_BOT_LAUNCH_ID";
pub(crate) const TARGET_ID_ENV: &str = "HERDR_BOT_LAUNCH_TARGET_ID";
pub(super) const CONNECT_BOT_ENTRYPOINT_ENV: &str = "HERDR_BOT_CONNECT_BOT_ENTRYPOINT";

#[derive(Clone, Copy)]
pub(super) struct Bootstrap<'a> {
    pub(super) launch_id: &'a str,
    pub(super) target_id: &'a str,
    pub(super) connect_bot_entrypoint: &'a str,
}

pub(super) fn same_launch_path(left: &str, right: &str) -> bool {
    fn normal(path: &str) -> std::borrow::Cow<'_, str> {
        if path.starts_with(r"\\?\") { crate::zones::display_path(Path::new(path)).into() } else { path.into() }
    }
    crate::zones::same_path(&normal(left), &normal(right))
}

const READY_TIMEOUT: Duration = Duration::from_secs(30);
const INITIAL_RETRY_DELAY: Duration = Duration::from_secs(1);
const MAX_INITIAL_RETRIES: usize = 5;

pub(crate) enum InitialInputProgress<'a> {
    WaitingToRetry(&'a HerdrError),
    RetrySubmitting,
}

#[derive(Debug)]
pub(crate) enum InitialInputError {
    BeforeSend(HerdrError),
    RetryCancelled { blocked: HerdrError, reason: HerdrError },
    Send(HerdrError),
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Report {
    launch_id: String,
    target_id: String,
    agent_type: String,
    cwd: String,
    pid: u32,
    session_file: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct LaunchCorrelation {
    launch_id: String,
    target_id: String,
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

#[derive(Default, PartialEq, Eq)]
enum Retry {
    #[default]
    Inactive,
    Waiting,
    OwnerChanged,
}

#[derive(Default)]
struct State {
    retry: Retry,
    target: Option<Arc<LaunchTarget>>,
    owner: Option<Owner>,
    identity: bool,
    early_ready: Option<Owner>,
    ready: bool,
    failure: Option<HerdrError>,
    admission_claimed: bool,
    registered: Option<Registered>,
    ended: Vec<(u32, String)>,
    closed: bool,
}

struct Pending {
    target_id: String,
    kind: &'static str,
    cwd: Option<String>,
    origin: Origin,
    business: bool,
    state: watch::Sender<State>,
}

struct Registered { owner: Owner, chat_id: String, stamp: crate::sessions::AgentStamp, token_seen: bool }

#[derive(Clone, Copy)]
pub(crate) enum LaunchRole { Standalone, Chief, Business }

enum Origin {
    Task { facts: TaskLaunch, role: LaunchRole },
    Restore(ExpectedSession),
}

impl Pending {
    fn restore(&self) -> Option<&ExpectedSession> {
        if let Origin::Restore(expected) = &self.origin { Some(expected) } else { None }
    }
}

struct ExpectedSession { chat_id: String, id: String, file: Option<String>, chief: bool }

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
    target: Arc<LaunchTarget>,
    owner: Owner,
    native: NativeSession,
}

pub(crate) struct ManagedRegistration {
    target: Arc<LaunchTarget>,
    startup: Weak<Pending>,
    acknowledged: bool,
}

impl ManagedRegistration {
    pub(crate) fn target(&self) -> Option<&Arc<LaunchTarget>> { self.acknowledged.then_some(&self.target) }

    pub(crate) fn rebound(target: Arc<LaunchTarget>) -> Self {
        Self { target, startup: Weak::new(), acknowledged: false }
    }

    pub(crate) fn release_target(self) -> Option<Arc<LaunchTarget>> {
        self.revoke();
        self.acknowledged.then_some(self.target)
    }

    pub(crate) fn acknowledge(&mut self) {
        if self.acknowledged { return; }
        self.acknowledged = true;
        if let Some(pending) = self.startup.upgrade() {
            pending.state.send_modify(|state| {
                if let Some(registered) = &mut state.registered { registered.token_seen = true; }
            });
        }
    }

    pub(crate) fn revoke(&self) {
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

    pub(crate) fn begin_task(self: &Arc<Self>, kind: &'static str, cwd: Option<&str>, facts: TaskLaunch, role: LaunchRole, business: bool) -> Result<Launch, HerdrError> {
        self.track(kind, cwd, Origin::Task { facts, role }, business)
    }

    pub(crate) fn begin_restore(self: &Arc<Self>, chat_id: &str, kind: &'static str, cwd: Option<&str>, session_id: &str, file: Option<&str>, business: bool, chief: bool) -> Result<Launch, HerdrError> {
        self.track(kind, cwd, Origin::Restore(ExpectedSession { chat_id: chat_id.to_owned(), id: session_id.to_owned(), file: file.map(str::to_owned), chief }), business)
    }

    fn track(self: &Arc<Self>, kind: &'static str, cwd: Option<&str>, origin: Origin, business: bool) -> Result<Launch, HerdrError> {
        let generate = || super::secure_id().map_err(|error| HerdrError::NotStarted(format!("launch entropy unavailable: {error}")));
        let id = generate()?;
        let pending = Arc::new(Pending {
            target_id: generate()?, kind, cwd: cwd.map(str::to_owned), origin, business,
            state: watch::channel(State::default()).0,
        });
        self.pending.lock().unwrap().insert(id.clone(), Arc::clone(&pending));
        Ok(Launch { launches: Arc::clone(self), id, pending })
    }

    pub(crate) async fn admission(
        &self, herdr: &HerdrClient, launch: LaunchCorrelation, session_id: &str,
        kind: &str, cwd: &str, pid: u32, session_file: Option<&str>,
    ) -> Result<Admission, ()> {
        let pending = self.pending.lock().unwrap().get(&launch.launch_id).cloned().ok_or(())?;
        if launch.target_id != pending.target_id || kind != pending.kind || pid == 0 || !Path::new(cwd).is_absolute()
            || pending.cwd.as_deref().is_some_and(|expected| !same_launch_path(cwd, expected))
            || session_file.is_some_and(|path| !Path::new(path).is_absolute())
            || pending.restore().is_some() && !Path::new(cwd).is_dir()
        { return Err(()); }
        let mut receiver = pending.state.subscribe();
        let target = tokio::time::timeout(READY_TIMEOUT, receiver.wait_for(|state| state.target.is_some() || state.closed))
            .await.map_err(|_| ())?.map_err(|_| ())?.target.clone().ok_or(())?;
        let native = target.verify(herdr, kind, cwd, pid, session_id, session_file).await.map_err(|_| ())?;
        if let Some(selected) = pending.restore() {
            if ExpectedSession::pending_file(&native) || !selected.matches(&native, kind).await { return Err(()); }
        }
        let owner = Owner { session_id: session_id.to_owned(), pid, cwd: cwd.to_owned(), session_file: session_file.map(str::to_owned) };
        Ok(Admission { pending, target, owner, native })
    }

    pub(crate) async fn accept(
        &self, herdr: &HerdrClient, session_id: String, report: Report, phase: Phase,
    ) -> Result<(), ()> {
        let pending = match self.pending.lock().unwrap().get(&report.launch_id).cloned() {
            Some(pending) => pending,
            // A native agent can exit after its launch was already closed (for example a
            // losing Resume admission). The exit report mutates nothing, so accept it.
            None if matches!(phase, Phase::Ended) => return Ok(()),
            None => return Err(()),
        };
        let wrong_kind = report.agent_type != pending.kind;
        let restore_identity = pending.restore().is_some() && matches!(phase, Phase::Identity);
        if report.target_id != pending.target_id || (wrong_kind && !restore_identity) || report.pid == 0
            || session_id.trim().is_empty() || !Path::new(&report.cwd).is_absolute()
            || pending.cwd.as_deref().is_some_and(|cwd| !same_launch_path(&report.cwd, cwd))
            || report.session_file.as_deref().is_some_and(|path| !Path::new(path).is_absolute())
        {
            return Err(());
        }
        let owner = Owner { session_id, pid: report.pid, cwd: report.cwd, session_file: report.session_file };
        if matches!(phase, Phase::Ended) {
            let mut accepted = false;
            pending.state.send_if_modified(|state| {
                if state.closed || state.owner.as_ref().is_some_and(|active| !active.same_session(&owner)) {
                    return false;
                }
                accepted = true;
                if owner.ended(state) { return false; }
                state.ended.push((owner.pid, owner.session_id));
                true
            });
            return accepted.then_some(()).ok_or(());
        }
        let mut state = pending.state.subscribe();
        let target = tokio::time::timeout(READY_TIMEOUT, state.wait_for(|state| state.target.is_some() || state.closed))
            .await.map_err(|_| ())?.map_err(|_| ())?.target.clone().ok_or(())?;
        {
            let state = state.borrow();
            if state.rejects(&owner) {
                if !state.observes_replacement(&owner, phase) { return Err(()); }
            } else if matches!(phase, Phase::Identity) && state.identity || matches!(phase, Phase::Ready) && state.ready {
                return Ok(());
            }
        }
        let verified = target.verify(herdr, pending.kind, &owner.cwd, owner.pid, &owner.session_id, owner.session_file.as_deref()).await;
        let (error, terminal) = match verified {
            Ok(_) if wrong_kind => (Some(native_error("reported recovery agent type conflicts with the selected Chat")), true),
            Ok(native) if {
                if let Some(selected) = pending.restore() { !selected.matches(&native, pending.kind).await } else { false }
            } => (Some(HerdrError::NativeSessionMismatch), true),
            Ok(native) if pending.restore().is_some() && ExpectedSession::pending_file(&native) => return Err(()),
            Ok(_) => (None, false),
            Err(LaunchVerificationError::OfficialIdentity(error)) => (Some(error), true),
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
            if state.observes_replacement(&owner, phase) {
                state.retry = Retry::OwnerChanged;
                return true; // Notify the waiter without rebinding this launch.
            }
            if state.rejects(&owner) { return false; }
            accepted = true;
            match phase {
                Phase::Identity => {
                    if state.identity { return false; }
                    state.ready = state.early_ready.take().is_some_and(|early| early == owner);
                    state.owner = Some(owner);
                    state.identity = true;
                    true
                }
                Phase::Ready if state.identity => !std::mem::replace(&mut state.ready, true),
                Phase::Ready => {
                    if state.early_ready.as_ref() == Some(&owner) { return false; }
                    state.early_ready = Some(owner);
                    true
                }
                Phase::Ended => unreachable!(),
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

    pub(crate) fn save_history(&self, history: &History, registration: Registration<'_>, sources: &[ForkSource]) -> std::io::Result<Option<RecordedGroup>> {
        match &self.pending.origin {
            Origin::Task { facts, .. } => history.record_zone(&self.native, self.pending.kind, registration.session_name, facts, sources),
            Origin::Restore(expected) => {
                let selected = RecordSelector { chat_id: expected.chat_id.clone(),
                    agent_type: self.pending.kind.into(), session_id: expected.id.clone() };
                if self.native.session_id == expected.id {
                    history.selection(&selected).map(|selected| selected.map(|selected| RecordedGroup { chat_id: selected.chat_id, is_new: false }))
                } else {
                    history.record_restore(registration, &selected)
                }
            },
        }
    }

    pub(crate) fn claim(&self) -> Result<(), ()> {
        self.pending.state.send_if_modified(|state| {
            if state.admission_claimed || state.closed || self.owner.ended(state)
                || state.failure.is_some()
                || state.owner.as_ref().is_some_and(|owner| !owner.same_session(&self.owner))
            { return false; }
            state.admission_claimed = true;
            true
        }).then_some(()).ok_or(())
    }

    pub(crate) fn reject(&self, error: HerdrError) {
        self.pending.state.send_modify(|state| state.failure = Some(error));
    }

    pub(crate) fn release_claim(&self) {
        self.pending.state.send_modify(|state| state.admission_claimed = false);
    }

    pub(crate) fn confirm(self, chat_id: &str, stamp: crate::sessions::AgentStamp) -> ManagedRegistration {
        self.pending.state.send_modify(|state| state.registered = Some(Registered { owner: self.owner, chat_id: chat_id.into(), stamp, token_seen: false }));
        ManagedRegistration { target: self.target, startup: Arc::downgrade(&self.pending), acknowledged: false }
    }
}

impl State {
    fn rejects(&self, owner: &Owner) -> bool {
        self.closed || self.retry == Retry::OwnerChanged || self.failure.is_some() || owner.ended(self)
            || self.owner.as_ref().is_some_and(|active| active != owner)
            || self.registered.as_ref().is_some_and(|active| !active.owner.same_session(owner))
    }

    fn observes_replacement(&self, owner: &Owner, phase: Phase) -> bool {
        self.retry == Retry::Waiting && matches!(phase, Phase::Identity)
            && !self.closed && self.failure.is_none() && !owner.ended(self)
            && self.owner.as_ref().is_some_and(|active| !active.same_session(owner) && !active.ended(self))
    }

    fn cannot_retry(&self) -> bool {
        self.closed || self.retry == Retry::OwnerChanged || self.failure.is_some()
            || self.registered.is_none() || self.owner.as_ref().is_none_or(|owner| owner.ended(self))
    }

    fn retry_invalidation(&self) -> HerdrError {
        self.failure.clone().unwrap_or_else(|| native_error(if self.retry == Retry::OwnerChanged {
            "launch owner changed before retry"
        } else {
            "launch owner ended before retry"
        }))
    }
}

impl Owner {
    fn same_session(&self, other: &Self) -> bool { self.pid == other.pid && self.session_id == other.session_id }
    fn ended(&self, state: &State) -> bool {
        state.ended.iter().any(|(pid, id)| *pid == self.pid && id == &self.session_id)
    }
}

impl Launch {
    pub(crate) fn start_evidence(&self) -> (bool, Option<(String, String)>) {
        let state = self.pending.state.borrow();
        let admitted = state.registered.as_ref().filter(|registered| registered.token_seen)
            .map(|registered| (registered.chat_id.clone(), registered.owner.session_id.clone()));
        (state.identity || state.early_ready.is_some() || state.registered.is_some(), admitted)
    }

    pub(crate) fn initial_input(&self) -> Option<&str> {
        match &self.pending.origin {
            Origin::Task { facts, .. } => facts.options.input.as_deref(),
            Origin::Restore(_) => None,
        }
    }

    pub(super) fn bootstrap<'a>(&'a self, connect_bot_entrypoint: &'a str) -> Bootstrap<'a> {
        Bootstrap { launch_id: &self.id, target_id: &self.pending.target_id, connect_bot_entrypoint }
    }

    pub(super) fn bind_target(&self, target: Arc<LaunchTarget>) {
        self.pending.state.send_modify(|state| state.target = Some(target));
    }

    pub(crate) fn readiness_deadline(&self) -> Instant { self.launches.clock.now() + READY_TIMEOUT }

    pub(crate) async fn ready(&self, chat_id: &str, deadline: Instant) -> Result<(), HerdrError> {
        let mut receiver = self.pending.state.subscribe();
        drop(self.wait_for(&mut receiver, deadline, true).await?);
        self.require_admission(chat_id).await
    }

    pub(crate) async fn restored(&self, herdr: &HerdrClient) -> Result<NativeSession, HerdrError> {
        self.admitted(herdr, self.readiness_deadline()).await.map(|(native, _)| native)
    }

    pub(crate) async fn admitted(&self, herdr: &HerdrClient, deadline: Instant) -> Result<(NativeSession, String), HerdrError> {
        let mut receiver = self.pending.state.subscribe();
        let (owner, target, chat_id) = {
            let state = self.wait_for(&mut receiver, deadline, false).await?;
            let registration = state.registered.as_ref().expect("verified launch registration");
            (registration.owner.clone(), state.target.clone().expect("verified launch target"), registration.chat_id.clone())
        };
        self.verify(herdr, &target, &owner, &chat_id).await.map(|native| (native, chat_id))
    }

    async fn wait_for<'a>(&self, receiver: &'a mut watch::Receiver<State>, deadline: Instant, require_ready: bool) -> Result<watch::Ref<'a, State>, HerdrError> {
        let state = tokio::select! {
            biased;
            state = receiver.wait_for(|state| {
                state.failure.is_some() || state.closed || state.owner.as_ref().is_some_and(|owner| owner.ended(state) ||
                    state.identity && (!require_ready || state.ready) && state.registered.as_ref().is_some_and(|registration| registration.token_seen && registration.owner.same_session(owner)))
            }) => state.map_err(|_| native_error("launch evidence no longer available"))?,
            () = crate::clock::sleep_until(self.launches.clock.as_ref(), deadline) => {
                let description = if require_ready { "native input readiness" }
                    else if self.pending.restore().is_none() && self.pending.state.borrow().registered.as_ref().is_some_and(|row| !row.token_seen) {
                        return Err(HerdrError::ChatAdmission { code: "registration-unconfirmed",
                            message: "登记已保存，但未收到本次接入凭据的确认；未放行初始输入，不会自动重试登记。" });
                    } else { "native launch and Chat registration" };
                return Err(HerdrError::Timeout(description));
            },
        };
        if let Some(error) = &state.failure { return Err(error.clone()); }
        if state.closed || state.owner.as_ref().is_some_and(|owner| owner.ended(&state)) {
            return Err(native_error("launch owner ended before input"));
        }
        Ok(state)
    }

    /// Submit to the verified launch; only a pre-write block permits another attempt.
    pub(crate) async fn submit_initial<F: Future<Output = ()> + Send>(
        &self, herdr: &HerdrClient, target: &LaunchTarget, text: &str,
        mut progress: impl FnMut(InitialInputProgress<'_>) -> F,
    ) -> Result<(), InitialInputError> {
        self.current(herdr, target).await.map_err(InitialInputError::BeforeSend)?;
        let mut result = target.submit_observed(herdr, text).await;
        for _ in 0..MAX_INITIAL_RETRIES {
            let blocked = match result {
                Err(blocked @ HerdrError::InputBlocked { .. }) => blocked,
                result => return result.map_err(InitialInputError::Send),
            };
            let deadline = self.launches.clock.now() + INITIAL_RETRY_DELAY;
            self.pending.state.send_if_modified(|state| {
                if state.retry != Retry::Inactive { return false; }
                state.retry = Retry::Waiting;
                true
            });
            progress(InitialInputProgress::WaitingToRetry(&blocked)).await;
            if let Err(reason) = self.wait_for_retry(deadline, herdr, target).await {
                return Err(InitialInputError::RetryCancelled { blocked, reason });
            }
            progress(InitialInputProgress::RetrySubmitting).await;
            {
                let state = self.pending.state.borrow();
                if state.cannot_retry() {
                    return Err(InitialInputError::RetryCancelled { blocked, reason: state.retry_invalidation() });
                }
            }
            result = target.submit_observed(herdr, text).await;
            if !matches!(result, Err(HerdrError::InputBlocked { .. })) { break; }
        }
        self.pending.state.send_if_modified(|state| {
            if state.retry != Retry::Waiting { return false; }
            state.retry = Retry::Inactive;
            true
        });
        result.map_err(InitialInputError::Send)
    }

    async fn wait_for_retry(&self, deadline: Instant, herdr: &HerdrClient, target: &LaunchTarget) -> Result<(), HerdrError> {
        let mut state = self.pending.state.subscribe();
        tokio::select! {
            biased;
            invalidated = state.wait_for(State::cannot_retry) => Err(match invalidated {
                Ok(state) => state.retry_invalidation(),
                Err(_) => native_error("launch evidence no longer available"),
            }),
            () = crate::clock::sleep_until(self.launches.clock.as_ref(), deadline) => Ok(()),
        }?;
        self.current(herdr, target).await
    }

    pub(crate) async fn current(&self, herdr: &HerdrClient, target: &LaunchTarget) -> Result<(), HerdrError> {
        let (owner, chat_id) = {
            let state = self.pending.state.borrow();
            let owner = state.owner.clone().ok_or_else(|| native_error("no launch owner"))?;
            let registration = state.registered.as_ref().ok_or_else(|| native_error("no launch registration"))?;
            (owner, registration.chat_id.clone())
        };
        self.verify(herdr, target, &owner, &chat_id).await.map(drop)
    }

    async fn verify(&self, herdr: &HerdrClient, target: &LaunchTarget, owner: &Owner, chat_id: &str) -> Result<NativeSession, HerdrError> {
        let identity = target.verify(herdr, self.pending.kind, &owner.cwd, owner.pid, &owner.session_id, owner.session_file.as_deref()).await?;
        if let Some(selected) = self.pending.restore() {
            if ExpectedSession::pending_file(&identity) || !selected.matches(&identity, self.pending.kind).await {
                return Err(HerdrError::NativeSessionMismatch);
            }
        }
        self.require_admission(chat_id).await?;
        Ok(identity)
    }

    pub(crate) async fn require_admission(&self, chat_id: &str) -> Result<(), HerdrError> {
        let stamp = {
            let state = self.pending.state.borrow();
            if let Some(error) = &state.failure { return Err(error.clone()); }
            if state.retry == Retry::OwnerChanged { return Err(state.retry_invalidation()); }
            let registration = state.registered.as_ref().filter(|row| row.chat_id == chat_id && row.token_seen)
                .ok_or_else(|| native_error("Chat registration is no longer valid for the launch owner"))?;
            if state.closed || registration.owner.ended(&state)
                || state.owner.as_ref().is_none_or(|owner| !registration.owner.same_session(owner))
            {
                return Err(native_error("launch owner ended before input"));
            }
            registration.stamp
        };
        self.launches.sessions.recheck(chat_id, stamp).await
            .map_err(|_| native_error("Chat registration is not online for the launch owner"))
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
pub(super) async fn reported_native_session(kind: &str, cwd: &str, session_id: &str, file: Option<&str>) -> Result<NativeSession, HerdrError> {
    let report = NativeSession { session_id: session_id.into(), cwd: cwd.into(), session_file: file.map(str::to_owned), startup_identity_path: None };
    let Some(file) = file else { return Ok(report); };
    let file = std::path::PathBuf::from(file);
    let allow_title = kind == "omp";
    let deadline = tokio::time::Instant::now() + super::client::QUERY_TIMEOUT;
    let mut identity = tokio::task::spawn_blocking(move || super::identity::native_header_or_pending(file, allow_title, deadline, Some(report)))
        .await.map_err(|error| native_error(&format!("cannot inspect native file: {error}")))??;
    if identity.session_id != session_id { return Err(native_error("reported session file belongs to another native session")); }
    if identity.cwd != cwd { identity.cwd = cwd.into(); }
    Ok(identity)
}
