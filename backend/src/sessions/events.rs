use serde::{Deserialize, Serialize};

use crate::{AppState, agents::history::{ForkSource, RecordedGroup, Registration, Entry, RecordSelector}, herdr::{HerdrError, launch::{LaunchCorrelation, LaunchRole, Phase, Report}, secure_id}, tasks::{Harness, catalog::ExecutionRole}};

use super::{Credentials, Observation, SessionRow, StateValue};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub(crate) enum SessionEvent {
    Register { session_id: String, data: RegisterData },
    Heartbeat { agent_id: String, #[serde(default)] data: HeartbeatData },
    State { agent_id: String, data: StateData },
    Session { agent_id: String, data: SessionData },
    Unregister { agent_id: String },
    #[serde(rename = "launch_identity")]
    LaunchIdentity { session_id: String, data: Report },
    #[serde(rename = "launch_ready")]
    LaunchReady { session_id: String, data: Report },
    #[serde(rename = "launch_ended")]
    LaunchEnded { session_id: String, data: Report },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RegisterData {
    #[serde(flatten)]
    native: NativeFacts,
    #[serde(default, deserialize_with = "input_port")]
    input_port: Option<std::num::NonZeroU16>,
    launch: Option<LaunchCorrelation>,
    #[serde(default)]
    business: bool,
    #[serde(default)]
    fork_sources: Vec<ForkSource>,
    #[serde(flatten)]
    extra: std::collections::BTreeMap<String, serde::de::IgnoredAny>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SessionData {
    session_id: String,
    #[serde(flatten)]
    native: NativeFacts,
    #[serde(flatten)]
    extra: std::collections::BTreeMap<String, serde::de::IgnoredAny>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NativeFacts {
    cwd: String,
    harness: String,
    #[serde(default, deserialize_with = "reported_name")]
    session_name: Option<Option<String>>,
    session_file: Option<String>,
    model: Option<String>,
    pid: Option<u32>,
}

// Omitted means the host could not read the name. Null or blank explicitly clears it.
fn reported_name<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    let name = Option::<String>::deserialize(d)?;
    Ok(Some(name.filter(|s| !s.trim().is_empty())))
}

// Absence means reporting only. An explicit null, zero or address is not a port.
fn input_port<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<std::num::NonZeroU16>, D::Error> {
    std::num::NonZeroU16::deserialize(d).map(Some)
}

impl NativeFacts {
    fn validate(&self, session_id: &str) -> Result<(), SessionEventError> {
        if session_id.trim().is_empty() || self.cwd.trim().is_empty() || !matches!(self.harness.as_str(), "omp" | "pi") {
            return Err(SessionEventError::InvalidNativeSession);
        }
        Ok(())
    }

    fn registration(&self, session_id: &str) -> Registration {
        Registration {
            session_id: session_id.into(), harness: self.harness.clone(), cwd: self.cwd.clone(),
            session_name: self.session_name.clone(), session_file: self.session_file.clone(),
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct HeartbeatData {
    value: Option<StateValue>,
    round_sequence: Option<u64>,
    #[serde(default, deserialize_with = "reported_name")]
    session_name: Option<Option<String>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct StateData { value: StateValue, round_sequence: Option<u64> }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RegisterAccepted {
    outcome: &'static str,
    agent_id: String,
    token: String,
    online_count: usize,
    history_saved: bool,
}

#[derive(Serialize)]
#[serde(untagged)]
pub(crate) enum SessionEventAccepted {
    Registered(RegisterAccepted),
    Accepted { outcome: &'static str },
}

#[derive(Debug)]
pub(crate) enum SessionEventError {
    Forbidden,
    InvalidCredentials,
    Offline,
    InvalidNativeSession,
    LaunchMismatch,
    SessionOccupied,
    AgentOccupied,
    HistorySaveFailed,
    RoleConflict,
    RoleUnverified,
    Ungrouped,
    EntropyUnavailable,
    Chief(Box<crate::chief::Error>),
}

impl SessionEventError {
    pub(crate) fn launch_denial(&self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::SessionOccupied => Some(("session-occupied", "该原生会话仍有登记。")),
            Self::AgentOccupied => Some(("agent-occupied", "该 Agent 仍有业务登记。")),
            Self::HistorySaveFailed => Some(("history-save-failed", "无法保存本次原生会话记录；未授予接入资格。")),
            Self::RoleConflict => Some(("agent-role-conflict", "本次发起的预期业务角色与已有 Agent 关联冲突；原角色保留，未授予接入资格。")),
            Self::RoleUnverified => Some(("agent-role-unverified", "无法核实已有 Agent 的业务关联；未授予接入资格。")),
            _ => None,
        }
    }

}

pub(crate) async fn accept_event(state: &AppState, event: SessionEvent, credentials: Option<Credentials<'_>>) -> Result<SessionEventAccepted, SessionEventError> {
    let launch = match event {
        SessionEvent::LaunchIdentity { session_id, data } => (session_id, data, Phase::Identity),
        SessionEvent::LaunchReady { session_id, data } => (session_id, data, Phase::Ready),
        SessionEvent::LaunchEnded { session_id, data } => (session_id, data, Phase::Ended),
        SessionEvent::Register { session_id, data } => {
            // First admission is not a way for an old connection to get a new token.
            if credentials.is_some() { return Err(SessionEventError::InvalidCredentials); }
            return register(state, session_id, data).await;
        }
        event => {
            let credentials = credentials.ok_or(SessionEventError::InvalidCredentials)?;
            apply(state, event, credentials).await?;
            state.shutdown.sessions_changed().await;
            return Ok(SessionEventAccepted::Accepted { outcome: "accepted" });
        }
    };
    if credentials.is_some() { return Err(SessionEventError::InvalidCredentials); }
    state.launches.accept(launch.0, launch.1, launch.2).await
        .map_err(|_| SessionEventError::LaunchMismatch)?;
    Ok(SessionEventAccepted::Accepted { outcome: "accepted" })
}

async fn verify_launch_role(state: &AppState, agent_id: &str, role: LaunchRole, harness: Harness) -> Result<(), SessionEventError> {
    let chief = state.chief.is_known(agent_id).map_err(|_| SessionEventError::RoleUnverified)?;
    if chief && !matches!(role, LaunchRole::Chief) { return Err(SessionEventError::RoleConflict); }
    let delegated = state.delegations.sender(agent_id).map_err(|_| SessionEventError::RoleUnverified)?.is_some();
    if delegated { return Err(SessionEventError::RoleConflict); }
    let association = state.runs.agent_association(state, agent_id, None, harness).await
        .map_err(|error| { eprintln!("cannot verify managed Agent role: {error}"); SessionEventError::RoleUnverified })?;
    if association.is_some_and(|association| !matches!(role, LaunchRole::Standalone) || association.role != ExecutionRole::Standalone) {
        return Err(SessionEventError::RoleConflict);
    }
    Ok(())
}

async fn register(state: &AppState, session_id: String, data: RegisterData) -> Result<SessionEventAccepted, SessionEventError> {
    let RegisterData { native, input_port, launch, fork_sources, extra, business } = data;
    if !extra.is_empty() { return Err(SessionEventError::InvalidNativeSession); }
    native.validate(&session_id)?;
    let admission = match launch {
        Some(launch) => Some(state.launches.admission(launch, &session_id, &native.harness,
            &native.cwd, native.pid.ok_or(SessionEventError::LaunchMismatch)?, native.session_file.as_deref()).await
            .map_err(|_| SessionEventError::LaunchMismatch)?),
        None => None,
    };
    let accepted = {
        let _membership = state.chief.membership.lock().await;
        if admission.as_ref().is_some_and(|admission| !admission.available()) {
            return Err(SessionEventError::LaunchMismatch);
        }
        if state.sessions.inner.lock().await.rows.values().any(|row| row.is_native(&native.harness, &session_id)) {
            if let Some(admission) = &admission {
                let (code, message) = SessionEventError::SessionOccupied.launch_denial().expect("native occupancy denial");
                admission.reject(HerdrError::AgentAdmission { code, message });
            }
            return Err(SessionEventError::SessionOccupied);
        }
        let qualified = async {
            let registration = native.registration(&session_id);
            let RecordedGroup { agent_id, is_new, session_name, launch_title } = match &admission {
                Some(admission) => admission.save_history(&state.history, registration, fork_sources).await,
                None => state.history.record(registration, fork_sources, Entry::Register).await,
            }.map_err(|_| SessionEventError::HistorySaveFailed)?.ok_or(SessionEventError::Ungrouped)?;
            if admission.as_ref().is_some_and(|admission| admission.business() != business) {
                return Err(SessionEventError::RoleConflict);
            }
            if business && state.sessions.inner.lock().await.business_row(&agent_id).is_some() { return Err(SessionEventError::AgentOccupied); }
            if business && !is_new && let Some(role) = admission.as_ref().and_then(|admission| admission.role()) {
                let harness = if native.harness == "pi" { Harness::Pi } else { Harness::Omp };
                verify_launch_role(state, &agent_id, role, harness).await?;
            }
            let token = secure_id().map_err(|_| SessionEventError::EntropyUnavailable)?;
            Ok((agent_id, token, session_name, launch_title))
        }.await;
        let (agent_id, token, session_name, launch_title) = qualified.inspect_err(|error| {
            if let Some(admission) = &admission && let Some((code, message)) = error.launch_denial() {
                admission.reject(HerdrError::AgentAdmission { code, message });
            }
        })?;
        let mut inner = state.sessions.inner.lock().await;
        let now = state.sessions.now();
        let stamp = super::AgentStamp { generation: inner.next_generation, native_revision: 0 };
        inner.next_generation += 1;
        let managed = match admission {
            Some(admission) => {
                let restores_chief = admission.restores_chief();
                let managed = admission.confirm(&agent_id, stamp).ok_or(SessionEventError::LaunchMismatch)?;
                if restores_chief {
                    state.chief.register(&agent_id).map_err(|error| {
                        managed.revoke();
                        SessionEventError::Chief(Box::new(error))
                    })?;
                }
                if let Some(pid) = native.pid { inner.retired_targets.remove(&pid); }
                Some(managed)
            }
            None => native.pid.and_then(|pid| {
                let std::collections::hash_map::Entry::Occupied(entry) = inner.retired_targets.entry(pid) else { return None; };
                let candidate = entry.get();
                if candidate.kind != native.harness || state.sessions.policy.is_expired(candidate.released_at, now) { return None; }
                Some(crate::herdr::launch::ManagedRegistration::rebound(entry.remove().target))
            }),
        };
        let row = SessionRow {
            agent_id: agent_id.clone(), token: token.clone(), managed, business, input_port, round_sequence: 0, initial_input_warning: None, host_control_warning: None,
            session_id, cwd: native.cwd, session_name, launch_title, harness: native.harness,
            session_file: native.session_file, model: native.model, pid: native.pid, state: None,
            last_seen: now, online: true, registered_at: now, stamp,
        };
        let view = row.view(now, state.sessions.policy);
        let old = inner.rows.insert(stamp.generation, row);
        debug_assert!(old.is_none());
        state.sessions.hub.publish(Observation::SessionUpsert(view));
        let online_count = inner.rows.values().filter(|row| state.sessions.policy.is_online(row.last_seen, now)).count();
        RegisterAccepted { outcome: "registered", agent_id, token, online_count, history_saved: true }
    };
    state.shutdown.sessions_changed().await;
    Ok(SessionEventAccepted::Registered(accepted))
}

async fn apply(state: &AppState, event: SessionEvent, credentials: Credentials<'_>) -> Result<(), SessionEventError> {
    enum Change { Status(HeartbeatData), Session(SessionData), Remove }
    let (agent_id, online_required, change) = match event {
        SessionEvent::Heartbeat { agent_id, data } => (agent_id, false, Change::Status(data)),
        SessionEvent::State { agent_id, data } => (agent_id, true, Change::Status(HeartbeatData {
            value: Some(data.value), round_sequence: data.round_sequence, session_name: None,
        })),
        SessionEvent::Session { agent_id, data } => (agent_id, true, Change::Session(data)),
        SessionEvent::Unregister { agent_id } => (agent_id, false, Change::Remove),
        _ => unreachable!("bootstrap events handled separately"),
    };
    if credentials.agent_id != agent_id { return Err(SessionEventError::InvalidCredentials); }
    let _business_authorization_guard = match change {
        Change::Session(_) | Change::Remove => Some(state.chief.membership.lock().await),
        Change::Status(..) => None,
    };
    let sessions = &state.sessions;
    let mut inner = sessions.inner.lock().await;
    let now = sessions.now();
    let generation = sessions.checked(&inner, credentials, now, online_required)?.stamp.generation;
    if matches!(change, Change::Remove) {
        let row = inner.rows.remove(&generation).expect("authorized row");
        if let Some(target) = row.managed.and_then(|managed| managed.release_target()) && let Some(pid) = row.pid {
            inner.retired_targets.insert(pid, super::RetiredTarget { kind: row.harness.clone(), target, released_at: now });
        }
        sessions.hub.publish(Observation::SessionRemove { agent_id, harness: row.harness, session_id: row.session_id });
        return Ok(());
    }
    let row = inner.rows.get_mut(&generation).expect("authorized row");
    let mut changed = !sessions.policy.is_online(row.last_seen, now);
    match change {
        Change::Status(HeartbeatData { value, round_sequence, session_name }) => {
            if let Some(name) = session_name && name != row.session_name {
                state.history.refresh_name(RecordSelector { agent_id: agent_id.clone(), harness: row.harness.clone(), session_id: row.session_id.clone() }, Some(name.clone())).await
                    .map_err(|_| SessionEventError::HistorySaveFailed)?.ok_or(SessionEventError::Ungrouped)?;
                row.session_name = name;
                changed = true;
            }
            if let Some(sequence) = round_sequence && sequence > row.round_sequence {
                row.round_sequence = sequence;
                changed = true;
            }
            if let Some(managed) = &mut row.managed { managed.acknowledge(); }
            if let Some(value) = value {
                changed |= row.state != Some(value);
                row.state = Some(value);
            }
        }
        Change::Session(SessionData { session_id, native, extra }) => {
            if !extra.is_empty() { return Err(SessionEventError::InvalidNativeSession); }
            native.validate(&session_id)?;
            // Updating metadata cannot move a live token to another native identity.
            if !row.is_native(&native.harness, &session_id) {
                return Err(SessionEventError::InvalidNativeSession);
            }
            let saved = state.history.record(native.registration(&session_id), Vec::new(), Entry::Register).await
                .map_err(|_| SessionEventError::HistorySaveFailed)?.ok_or(SessionEventError::Ungrouped)?;
            changed |= row.cwd != native.cwd || row.session_name != saved.session_name || row.model != native.model;
            if row.pid != native.pid {
                row.stamp.native_revision += 1;
                changed |= row.initial_input_warning.take().is_some();
                changed |= row.input_port.take().is_some() || row.round_sequence != 0;
                row.round_sequence = 0;
                changed |= row.state.take().is_some();
                if let Some(managed) = row.managed.take() {
                    if managed.target().is_some() {
                        row.host_control_warning = Some("会话进程已变化，原终端的定位和关闭已不可用。请手动检查终端。");
                        changed = true;
                    }
                    managed.revoke();
                }
            }
            row.cwd = native.cwd;
            row.session_name = saved.session_name;
            row.session_file = native.session_file;
            row.model = native.model;
            row.pid = native.pid;
        }
        Change::Remove => unreachable!(),
    }
    row.last_seen = now;
    row.online = true;
    if changed { sessions.hub.publish(Observation::SessionUpsert(row.view(now, sessions.policy))); }
    Ok(())
}
