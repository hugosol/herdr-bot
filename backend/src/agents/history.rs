//! Native identities may exist before a Agent is known. No native messages or access credentials are stored.
use crate::{
    AppState,
    clock::Clock,
    tasks::{Harness, TaskType, TriggerConfig, catalog::ExecutionRole},
};
use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::Arc,
};

mod page;
pub(crate) use page::get_history;

/// field existed; only those records fall back to the delegation ledger.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub(crate) enum LaunchOrigin {
    Task,
    Delegation { id: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LaunchOptions {
    #[serde(default = "super::default_send_initial_message")]
    pub(crate) send_initial_message: bool,
    pub(crate) harness: Harness,
    pub(crate) task_type: TaskType,
    pub(crate) role: ExecutionRole,
    pub(crate) trigger: TriggerConfig,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) skill_args: Option<String>,
    pub(crate) provider_model: Option<String>,
    pub(crate) suite: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) dock_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) quick_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) input: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) retro: Option<RecordSelector>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) origin: Option<LaunchOrigin>,
}

pub(crate) struct TaskLaunch {
    pub(crate) title: String,
    pub(crate) task_id: String,
    pub(crate) options: LaunchOptions,
}

pub(crate) struct RecordedGroup {
    pub(crate) agent_id: String,
    pub(crate) is_new: bool,
    pub(crate) session_name: Option<String>,
    pub(crate) launch_title: Option<String>,
}

const MAX_SOURCE_IDENTITIES: usize = 64;

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub(crate) enum ForkSource {
    Root {
        session_id: String,
    },
    Fork {
        session_id: String,
        parent_session_id: String,
    },
    Unknown {
        session_id: String,
        #[serde(rename = "reason")]
        _reason: Option<UnavailableSource>,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum UnavailableSource {
    Unreadable,
    QueryFailed,
}

impl ForkSource {
    fn session_id(&self) -> &str {
        match self {
            Self::Root { session_id } | Self::Fork { session_id, .. } | Self::Unknown { session_id, .. } => session_id,
        }
    }
}

pub(crate) fn display_name<'a>(id: &'a str, native: Option<&'a str>, launch: Option<&'a str>) -> &'a str {
    valid_text(native).or_else(|| valid_text(launch)).unwrap_or(id)
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct RecordSelector {
    pub(crate) agent_id: String,
    pub(crate) session_id: String,
    pub(crate) harness: String,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HistoryQuery {
    page: Option<usize>,
    q: Option<String>,
    agent_id: Option<String>,
}

pub(crate) struct HistorySelection {
    pub agent_id: String,
    pub session_id: String,
    pub cwd: Option<String>,
    pub session_file: Option<String>,
    pub startup_identity_path: Option<String>,
    pub display_title: String,
    pub source_task_id: Option<String>,
    pub(crate) launch_options: Option<LaunchOptions>,
}

pub(crate) struct Registration {
    pub session_id: String,
    pub harness: String,
    pub cwd: String,
    pub session_name: Option<Option<String>>,
    pub session_file: Option<String>,
}

pub(crate) enum Entry {
    Register,
    Launch { facts: Arc<TaskLaunch>, startup_path: Option<String> },
    Continuation(RecordSelector),
}

pub struct History {
    db: tokio_rusqlite::Connection,
    clock: Arc<dyn Clock>,
}

impl History {
    pub(crate) fn new(db: tokio_rusqlite::Connection, clock: Arc<dyn Clock>) -> Self {
        Self { db, clock }
    }

    pub(crate) async fn selection(&self, selector: &RecordSelector) -> Result<Option<HistorySelection>> {
        let RecordSelector { agent_id, harness, session_id } = selector.clone();
        self.db.call_raw(move |db| {
            let mut statement = db.prepare_cached(
                "SELECT cwd, session_file, startup_identity_path, session_name, launch_title, source_task_id, launch_options
                 FROM sessions JOIN agents USING (agent_id) WHERE harness=? AND session_id=? AND agent_id=?")?;
            let mut rows = statement.query(params![harness, session_id, agent_id])?;
            let Some(row) = rows.next()? else { return Ok(None) };
            let name: Option<String> = row.get(3)?;
            let launch: Option<String> = row.get(4)?;
            let display_title = display_name(&session_id, name.as_deref(), launch.as_deref()).to_owned();
            Ok(Some(HistorySelection {
                agent_id, session_id, cwd: row.get(0)?, session_file: row.get(1)?, startup_identity_path: row.get(2)?,
                display_title, source_task_id: row.get(5)?,
                launch_options: row.get::<_, Option<String>>(6)?.as_deref().map(serde_json::from_str).transpose()?,
            }))
        }).await?
    }

    // Heartbeats and exact Resume may refresh the name, never the saved location or launch facts.
    pub(crate) async fn refresh_name(
        &self,
        selected: RecordSelector,
        name: Option<Option<String>>,
    ) -> Result<Option<RecordedGroup>> {
        self.db
            .call_raw(move |db| {
                let RecordSelector { agent_id, harness, session_id } = selected;
                let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
                let key = params![harness, session_id, agent_id];
                let Some((mut session_name, launch_title)) = tx.query_row(
                "SELECT session_name, launch_title FROM sessions WHERE harness=? AND session_id=? AND agent_id=?",
                key, |row| Ok((row.get(0)?, row.get(1)?))).optional()? else { return Ok(None) };
                if let Some(new) = name
                    && new != session_name
                {
                    tx.execute(
                        "UPDATE sessions SET session_name=? WHERE harness=? AND session_id=?",
                        params![new, harness, session_id],
                    )?;
                    session_name = new;
                }
                tx.commit()?;
                Ok(Some(RecordedGroup { agent_id, is_new: false, session_name, launch_title }))
            })
            .await?
    }

    pub(crate) async fn record(
        &self,
        registration: Registration,
        sources: Vec<ForkSource>,
        entry: Entry,
    ) -> Result<Option<RecordedGroup>> {
        let clock = Arc::clone(&self.clock);
        self.db
            .call_raw(move |db| {
                let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
                let result = persist(&tx, registration, &sources, entry, clock.unix_millis())?;
                tx.commit()?;
                Ok(result)
            })
            .await?
    }
}

#[derive(Default)]
struct Previous {
    agent_id: Option<String>,
    cwd: Option<String>,
    file: Option<String>,
    startup_path: Option<String>,
    name: Option<String>,
    launch_title: Option<String>,
    has_options: bool,
}

fn persist(
    db: &Connection,
    registration: Registration,
    sources: &[ForkSource],
    entry: Entry,
    now: u64,
) -> Result<Option<RecordedGroup>> {
    let Registration { session_id, harness, cwd, session_name, session_file } = registration;
    let previous = db.query_row(
        "SELECT agent_id, cwd, session_file, startup_identity_path, session_name, launch_title, launch_options IS NOT NULL
         FROM sessions WHERE harness=? AND session_id=?", params![harness, session_id], |r| Ok(Previous {
            agent_id: r.get(0)?, cwd: r.get(1)?, file: r.get(2)?, startup_path: r.get(3)?,
            name: r.get(4)?, launch_title: r.get(5)?, has_options: r.get(6)?,
        })).optional()?;
    let mut changed = previous.is_none();
    let mut saved = previous.unwrap_or_default();
    let mut is_new = false;
    if let Entry::Continuation(selected) = &entry {
        let valid: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sessions WHERE harness=?1 AND session_id=?2 AND agent_id=?3)
                AND NOT EXISTS(SELECT 1 FROM agents WHERE root_harness=?4 AND root_session_id=?5 AND agent_id<>?3)",
            params![selected.harness, selected.session_id, selected.agent_id, harness, session_id],
            |r| r.get(0),
        )?;
        ensure!(
            valid
                && saved.agent_id.as_ref().is_none_or(|id| id == &selected.agent_id)
                && saved.file.iter().chain(&saved.startup_path).all(|path| session_file
                    .as_deref()
                    .is_some_and(|actual| crate::agent_host::launch::same_launch_path(path, actual))),
            "continuation restore conflicts with historical Agent ownership"
        );
        if saved.agent_id.is_none() {
            saved.agent_id = Some(selected.agent_id.clone());
            changed = true;
        }
    } else if saved.agent_id.is_none() {
        (saved.agent_id, is_new) = resolve_group(db, &harness, &session_id, sources, now)?;
        changed |= saved.agent_id.is_some();
    }

    let anchored = saved.has_options && saved.file.is_some();
    if saved.cwd.is_none() || (!anchored && !matches!(entry, Entry::Continuation(_))) {
        changed |= update(&mut saved.cwd, Some(&cwd));
    }
    let file = valid_text(session_file.as_deref()).filter(|file| Path::new(file).is_absolute());
    if !anchored {
        changed |= update(&mut saved.file, file);
    }
    if let Some(name) = session_name
        && name != saved.name
    {
        saved.name = name;
        changed = true;
    }
    let mut task_id = None;
    let mut options = None;
    if let Entry::Launch { facts, startup_path } = &entry
        && !saved.has_options
    {
        task_id = valid_text(Some(&facts.task_id));
        update(&mut saved.launch_title, Some(&facts.title));
        update(&mut saved.startup_path, startup_path.as_deref().filter(|path| Some(*path) == file));
        options = Some(serde_json::to_string(&facts.options)?);
        changed = true;
    }
    if changed {
        db.execute("INSERT INTO sessions (harness,session_id,agent_id,cwd,session_file,startup_identity_path,
                        session_name,launch_title,source_task_id,launch_options,first_recorded_at)
                    VALUES (?,?,?,?,?,?,?,?,?,?,?) ON CONFLICT(harness,session_id) DO UPDATE SET
                        agent_id=excluded.agent_id, cwd=excluded.cwd, session_file=excluded.session_file,
                        startup_identity_path=excluded.startup_identity_path, session_name=excluded.session_name,
                        launch_title=excluded.launch_title, source_task_id=coalesce(excluded.source_task_id,source_task_id),
                        launch_options=coalesce(launch_options,excluded.launch_options)",
            params![harness,session_id,saved.agent_id,saved.cwd,saved.file,saved.startup_path,
                    saved.name,saved.launch_title,task_id,options,now])?;
        if let Some(id) = &saved.agent_id
            && saved.launch_title.is_some()
        {
            db.execute(
                "UPDATE agents SET title=(SELECT launch_title FROM sessions WHERE agent_id=?1
                            AND trim(launch_title)<>'' ORDER BY first_recorded_at,rowid LIMIT 1)
                        WHERE agent_id=?1 AND (title IS NULL OR trim(title)='')",
                [id],
            )?;
        }
    }
    Ok(saved.agent_id.map(|agent_id| RecordedGroup {
        agent_id,
        is_new,
        session_name: saved.name,
        launch_title: saved.launch_title,
    }))
}

// Only follow the supplied ancestry; a root can be known without ever having registered.
fn resolve_group(
    db: &Connection,
    harness: &str,
    session: &str,
    sources: &[ForkSource],
    now: u64,
) -> Result<(Option<String>, bool)> {
    let mut reported = HashMap::new();
    for source in sources {
        reported.entry(source.session_id()).and_modify(|entry| *entry = None).or_insert(Some(source));
    }
    let mut assigned = db.prepare_cached(
        "SELECT agent_id FROM sessions WHERE harness=?1 AND session_id=?2 AND agent_id IS NOT NULL
         UNION ALL SELECT agent_id FROM agents WHERE root_harness=?1 AND root_session_id=?2 LIMIT 1",
    )?;
    let mut visited = HashSet::new();
    let mut current = session;
    for _ in 0..MAX_SOURCE_IDENTITIES {
        if !visited.insert(current) {
            break;
        }
        if let Some(agent) = assigned.query_row([harness, current], |row| row.get(0)).optional()? {
            return Ok((Some(agent), false));
        }
        match reported.get(current).and_then(|source| *source) {
            Some(ForkSource::Fork { parent_session_id, .. }) if !parent_session_id.trim().is_empty() => {
                current = parent_session_id
            }
            Some(ForkSource::Root { .. }) => {
                let id = crate::agent_host::secure_id()?;
                db.execute(
                    "INSERT INTO agents (agent_id,root_harness,root_session_id,first_recorded_at) VALUES (?,?,?,?)",
                    params![id, harness, current, now],
                )?;
                if current != session {
                    db.execute(
                        "UPDATE sessions SET agent_id=? WHERE harness=? AND session_id=? AND agent_id IS NULL",
                        params![id, harness, current],
                    )?;
                }
                return Ok((Some(id), true));
            }
            _ => break,
        }
    }
    Ok((None, false))
}

fn valid_text(value: Option<&str>) -> Option<&str> {
    value.filter(|text| !text.trim().is_empty())
}

fn update(target: &mut Option<String>, value: Option<&str>) -> bool {
    if let Some(value) = valid_text(value).filter(|value| target.as_deref() != Some(value)) {
        *target = Some(value.to_owned());
        return true;
    }
    false
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct MemoRequest {
    pub(crate) agent_id: String,
    pub(crate) memo: String,
}

pub(crate) enum MemoTarget { Agent, Console }

pub(crate) async fn put_memo(state: &AppState, target: MemoTarget, request: MemoRequest) -> Result<MemoRequest, super::Error> {
    let update = match target {
        MemoTarget::Agent => "UPDATE agents SET memo=? WHERE agent_id=?",
        MemoTarget::Console => "UPDATE inner_agents SET memo=? WHERE agent_id=?",
    };
    state
        .history
        .db
        .call(move |db| {
            let updated = db.execute(update, params![request.memo, request.agent_id])?;
            Ok::<_, rusqlite::Error>((updated != 0).then_some(request))
        })
        .await
        .map_err(|error| super::Error::Internal("history-save-failed", format!("保存备注失败：{error}")))?
        .ok_or_else(|| super::Error::NotFound("unknown-agent", "找不到所选历史 Agent。".into()))
}
