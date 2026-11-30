use serde::{Deserialize, Serialize};

use crate::{AppState, herdr::{launch::{LaunchCorrelation, Phase, Report}, secure_id}};

use super::{Credentials, Observation, SessionRow, StateValue};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub(crate) enum SessionEvent {
    Register { session_id: String, data: RegisterData },
    Heartbeat { chat_id: String, #[serde(default)] data: HeartbeatData },
    State { chat_id: String, data: StateData },
    Session { chat_id: String, data: SessionData },
    Unregister { chat_id: String },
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
    original_workspace_id: Option<String>,
    launch: Option<LaunchCorrelation>,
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
    agent_type: String,
    session_name: Option<String>,
    session_file: Option<String>,
    model: Option<String>,
    pid: Option<u32>,
}

impl NativeFacts {
    fn validate(&self, session_id: &str) -> Result<(), SessionEventError> {
        if session_id.trim().is_empty() || self.cwd.trim().is_empty() || !matches!(self.agent_type.as_str(), "omp" | "pi") {
            return Err(SessionEventError::InvalidNativeSession);
        }
        Ok(())
    }

    fn record(&self, state: &AppState, chat_id: &str, session_id: &str, workspace: Option<&str>) -> std::io::Result<()> {
        state.history.register(chat_id, session_id, self.session_name.as_deref(), &self.agent_type,
            &self.cwd, self.session_file.as_deref(), workspace)
    }
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct HeartbeatData { value: Option<StateValue> }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StateData { value: StateValue }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RegisterAccepted {
    outcome: &'static str,
    chat_id: String,
    token: String,
    online_count: usize,
    history_saved: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    history_warning: Option<HistoryWarning>,
}

#[derive(Serialize)]
struct HistoryWarning { code: &'static str, message: &'static str }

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
    AlreadyRegistered,
    HistorySaveFailed,
    EntropyUnavailable,
    Chief(Box<crate::chief::Error>),
}

impl SessionEventError {
    pub(crate) fn credential_code(&self) -> &'static str {
        if matches!(self, Self::Offline) { "chat-offline" } else { "invalid-chat-credentials" }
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
    state.launches.accept(&state.herdr, launch.0, launch.1, launch.2).await
        .map_err(|_| SessionEventError::LaunchMismatch)?;
    Ok(SessionEventAccepted::Accepted { outcome: "accepted" })
}

async fn register(state: &AppState, session_id: String, data: RegisterData) -> Result<SessionEventAccepted, SessionEventError> {
    let RegisterData { native, launch, original_workspace_id, extra } = data;
    if !extra.is_empty() { return Err(SessionEventError::InvalidNativeSession); }
    native.validate(&session_id)?;
    let admission = match launch {
        Some(launch) => Some(state.launches.admission(&state.herdr, launch, &session_id, &native.agent_type,
            &native.cwd, native.pid.ok_or(SessionEventError::LaunchMismatch)?, native.session_file.as_deref()).await
            .map_err(|_| SessionEventError::LaunchMismatch)?),
        None => None,
    };
    let chat_id = match &admission {
        Some(admission) => admission.chat_id().to_owned(),
        None => secure_id().map_err(|_| SessionEventError::EntropyUnavailable)?,
    };
    let token = secure_id().map_err(|_| SessionEventError::EntropyUnavailable)?;
    let accepted = {
        let _membership = state.chief.membership.lock().await;
        let mut inner = state.sessions.inner.lock().await;
        if inner.rows.contains_key(&chat_id) { return Err(SessionEventError::AlreadyRegistered); }
        if let Some(admission) = &admission {
            admission.claim().map_err(|_| SessionEventError::AlreadyRegistered)?;
            if admission.is_restore() && let Err(error) = state.chief.register(&chat_id) {
                admission.release_claim();
                return Err(SessionEventError::Chief(Box::new(error)));
            }
        }
        let history_error = match &admission {
            Some(admission) => admission.save_history(&state.history, native.session_name.as_deref()),
            None => native.record(state, &chat_id, &session_id, original_workspace_id.as_deref()),
        }.err();
        let history_warning = history_error.map(|error| {
            eprintln!("history save failed for chat={chat_id}: {error}");
            HistoryWarning { code: "history-save-failed", message: "接入成功，但本次历史记录未保存。" }
        });
        let now = state.sessions.now();
        let stamp = super::AgentStamp { generation: inner.next_generation, native_revision: 0 };
        inner.next_generation += 1;
        let managed = admission.map(|admission| admission.confirm(history_warning.is_none()));
        let row = SessionRow {
            chat_id: chat_id.clone(), token: token.clone(), managed,
            session_id, cwd: native.cwd, session_name: native.session_name, agent_type: Some(native.agent_type),
            session_file: native.session_file, model: native.model, pid: native.pid, state: None,
            last_seen: now, online: true, registered_at: now, stamp,
        };
        let view = row.view(now, state.sessions.policy);
        let old = inner.rows.insert(chat_id.clone(), row);
        debug_assert!(old.is_none());
        state.sessions.hub.publish(Observation::SessionUpsert(view));
        let online_count = inner.rows.values().filter(|row| state.sessions.policy.is_online(row.last_seen, now)).count();
        RegisterAccepted { outcome: "registered", chat_id, token, online_count, history_saved: history_warning.is_none(), history_warning }
    };
    state.shutdown.sessions_changed().await;
    Ok(SessionEventAccepted::Registered(accepted))
}

async fn apply(state: &AppState, event: SessionEvent, credentials: Credentials<'_>) -> Result<(), SessionEventError> {
    enum Change { Status(Option<StateValue>), Session(SessionData), Remove }
    let (chat_id, online_required, change) = match event {
        SessionEvent::Heartbeat { chat_id, data } => (chat_id, false, Change::Status(data.value)),
        SessionEvent::State { chat_id, data } => (chat_id, true, Change::Status(Some(data.value))),
        SessionEvent::Session { chat_id, data } => (chat_id, true, Change::Session(data)),
        SessionEvent::Unregister { chat_id } => (chat_id, false, Change::Remove),
        _ => unreachable!("bootstrap events handled separately"),
    };
    if credentials.chat_id != chat_id { return Err(SessionEventError::InvalidCredentials); }
    let _business_authorization_guard = match change {
        Change::Session(_) | Change::Remove => Some(state.chief.membership.lock().await),
        Change::Status(_) => None,
    };
    let sessions = &state.sessions;
    let mut inner = sessions.inner.lock().await;
    let now = sessions.now();
    sessions.checked(&inner, credentials, now, online_required)?;
    if matches!(change, Change::Remove) {
        let row = inner.rows.remove(&chat_id).expect("authorized row");
        if let Some(managed) = row.managed { managed.revoke(); }
        sessions.hub.publish(Observation::SessionRemove { chat_id: chat_id.clone() });
        if let Err(error) = state.chief.remove(&chat_id) { eprintln!("chief removal persistence failed chat={chat_id}: {error:?}"); }
        return Ok(());
    }
    let row = inner.rows.get_mut(&chat_id).expect("authorized row");
    let mut changed = !sessions.policy.is_online(row.last_seen, now);
    match change {
        Change::Status(value) => {
            if let Some(managed) = &mut row.managed { managed.acknowledge(); }
            if let Some(value) = value {
                changed |= row.state != Some(value);
                row.state = Some(value);
            }
        }
        Change::Session(SessionData { session_id, native, extra }) => {
            if !extra.is_empty() { return Err(SessionEventError::InvalidNativeSession); }
            native.validate(&session_id)?;
            // An unsaved managed launch cannot become a legacy Chat on session switch.
            if row.managed.as_ref().is_some_and(|managed| !managed.history_saved) {
                return Err(SessionEventError::HistorySaveFailed);
            }
            native.record(state, &chat_id, &session_id, None).map_err(|error| {
                eprintln!("native history save failed chat={chat_id}: {error}");
                SessionEventError::HistorySaveFailed
            })?;
            changed |= row.session_id != session_id || row.agent_type.as_deref() != Some(native.agent_type.as_str())
                || row.cwd != native.cwd || row.session_name != native.session_name || row.model != native.model;
            if row.session_id != session_id || row.agent_type.as_deref() != Some(native.agent_type.as_str()) || row.pid != native.pid {
                row.stamp.native_revision += 1;
                changed |= row.state.take().is_some();
                if let Some(managed) = &row.managed { managed.revoke(); }
            }
            row.session_id = session_id;
            row.agent_type = Some(native.agent_type);
            row.cwd = native.cwd;
            row.session_name = native.session_name;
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
