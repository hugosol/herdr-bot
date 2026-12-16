//! Ordinary history stores native identities separately from Chat groups.
//! Native bodies and live registration credentials are never imported.

use std::{collections::{HashMap, HashSet}, io, path::{Path, PathBuf}, sync::Arc};

use serde::{Deserialize, Serialize};

use crate::{AppState, clock::Clock, files::{FileAccess, FileStore},
    tasks::{Agent, TaskType, TriggerConfig, catalog::ExecutionRole}};

/// Write-once launch provenance. `None` marks a record written before this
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
    pub(crate) agent: Agent,
    pub(crate) task_type: TaskType,
    pub(crate) role: ExecutionRole,
    pub(crate) trigger: TriggerConfig,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) skill_args: Option<String>,
    pub(crate) provider_model: Option<String>,
    pub(crate) suite: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) zone_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) chat_name_rule: Option<String>,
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
    pub(crate) chat_id: String,
    pub(crate) is_new: bool,
    pub(crate) session_name: Option<String>,
    pub(crate) launch_title: Option<String>,
}

const HISTORY_VERSION: u8 = 1;
const MAX_SOURCE_IDENTITIES: usize = 64;
const PAGE_SIZE: usize = 50;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalog {
    version: u8,
    chats: Vec<ChatRecord>,
    sessions: Vec<NativeSessionRecord>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SessionIdentity {
    agent_type: String,
    session_id: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ChatRecord {
    chat_id: String,
    first_recorded_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    root: Option<SessionIdentity>,
    #[serde(skip_serializing_if = "Option::is_none")]
    memo: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    agent_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cwd: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_task_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    launch_options: Option<LaunchOptions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name_from_zone: Option<bool>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NativeSessionRecord {
    session_id: String,
    agent_type: String,
    cwd: Option<String>,
    session_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    launch_title: Option<String>,
    first_recorded_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    chat_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    session_file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    startup_identity_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_task_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    launch_options: Option<LaunchOptions>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub(crate) enum ForkSource {
    Root { session_id: String },
    Fork { session_id: String, parent_session_id: String },
    Unknown { session_id: String, #[serde(rename = "reason")] _reason: Option<UnavailableSource> },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum UnavailableSource { Unreadable, QueryFailed }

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

impl NativeSessionRecord {
    fn display_name(&self) -> &str {
        display_name(&self.session_id, self.session_name.as_deref(), self.launch_title.as_deref())
    }

    fn update_name(&mut self, reported: Option<Option<&str>>) -> bool {
        let Some(name) = reported else { return false; };
        if self.session_name.as_deref() == name { return false; }
        self.session_name = name.map(str::to_owned);
        true
    }

    fn into_group(self, chat_id: String, is_new: bool) -> RecordedGroup {
        RecordedGroup { chat_id, is_new, session_name: self.session_name, launch_title: self.launch_title }
    }
}

pub(crate) struct Registration<'a> {
    pub session_id: &'a str,
    pub agent_type: &'a str,
    pub cwd: &'a str,
    pub session_name: Option<Option<&'a str>>,
    pub session_file: Option<&'a str>,
}

impl Catalog {
    fn selected_index(&self, chat_id: &str, agent: &str, session_id: &str) -> io::Result<Option<usize>> {
        let mut records = self.sessions.iter().enumerate().filter(|(_, record)| record.session_id == session_id && record.agent_type == agent);
        let Some((index, record)) = records.next() else { return Ok(None); };
        if records.next().is_some() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "duplicate native identity in ordinary history"));
        }
        if record.chat_id.as_deref() != Some(chat_id) { return Ok(None); }
        if self.chats.iter().filter(|chat| chat.chat_id == chat_id).count() != 1 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "native record has no unique Chat group in ordinary history"));
        }
        Ok(Some(index))
    }

    fn group(&mut self, agent: &str, session: &str, sources: &[ForkSource], now: u64) -> io::Result<Option<String>> {
        let roots = self.chats.iter().filter_map(|chat| {
            let root = chat.root.as_ref().filter(|root| root.agent_type == agent)?;
            Some((root.session_id.as_str(), chat.chat_id.as_str()))
        });
        if sources.is_empty() {
            return Ok(roots.filter(|(root, _)| *root == session).map(|(_, chat)| chat.to_owned()).next());
        }
        let mut assigned: HashMap<_, _> = roots.collect();
        assigned.extend(self.sessions.iter().filter(|record| record.agent_type == agent)
            .filter_map(|record| Some((record.session_id.as_str(), record.chat_id.as_deref()?))));
        let mut reported = HashMap::new();
        for source in sources {
            reported.entry(source.session_id()).and_modify(|entry| *entry = None).or_insert(Some(source));
        }
        let mut visited = HashSet::new();
        let mut current = session;
        for _ in 0..MAX_SOURCE_IDENTITIES {
            if !visited.insert(current) { break; }
            if let Some(chat) = assigned.get(current) { return Ok(Some((*chat).to_owned())); }
            match reported.get(current).and_then(|source| *source) {
                Some(ForkSource::Fork { parent_session_id, .. }) if !parent_session_id.trim().is_empty() => current = parent_session_id,
                Some(ForkSource::Root { .. }) => {
                    let chat_id = crate::herdr::secure_id().map_err(io::Error::other)?;
                    // A prior unknown-source attempt may already have saved the root.
                    // Bind that record without inventing a registration or copying fork metadata.
                    if current != session && let Some(root) = self.sessions.iter_mut()
                        .find(|record| record.agent_type == agent && record.session_id == current)
                    {
                        root.chat_id = Some(chat_id.clone());
                    }
                    self.chats.push(ChatRecord { chat_id: chat_id.clone(), first_recorded_at: now,
                        root: Some(SessionIdentity { agent_type: agent.into(), session_id: current.into() }), ..ChatRecord::default() });
                    return Ok(Some(chat_id));
                }
                _ => break,
            }
        }
        Ok(None)
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct RecordSelector {
    pub(crate) chat_id: String,
    pub(crate) session_id: String,
    pub(crate) agent_type: String,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HistoryQuery {
    page: Option<usize>,
    chat_id: Option<String>,
}

pub(crate) struct HistorySelection {
    pub chat_id: String,
    pub session_id: String,
    pub cwd: Option<String>,
    pub session_file: Option<String>,
    pub startup_identity_path: Option<String>,
    pub display_title: String,
    pub source_task_id: Option<String>,
    pub(crate) launch_options: Option<LaunchOptions>,
}

pub struct History {
    file: PathBuf,
    clock: Arc<dyn Clock>,
    files: FileStore,
}

impl History {
    pub fn new(file: PathBuf, clock: Arc<dyn Clock>) -> Self {
        let history = Self { file, clock, files: FileStore::default() };
        // Upgrade only versioned catalogs. Older identity formats still require
        // the offline tool and its explicit maintenance window.
        if let Err(error) = history.migrate_placement() {
            eprintln!("[history] placement migration failed: {error}");
        }
        history
    }

    fn migrate_placement(&self) -> io::Result<()> {
        self.files.with(std::slice::from_ref(&self.file), |access| {
            let bytes = match access.read(&self.file) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
                result => result?,
            };
            let mut catalog: serde_json::Value = serde_json::from_slice(&bytes)?;
            if catalog["version"] != HISTORY_VERSION { return Ok(()); }
            let mut changed = false;
            for collection in ["chats", "sessions"] {
                if let Some(records) = catalog.get_mut(collection).and_then(serde_json::Value::as_array_mut) {
                    for record in records {
                        changed |= super::placement_migration::remove_placement(record);
                        if let Some(options) = record.get_mut("launchOptions") {
                            changed |= super::placement_migration::remove_placement(options);
                        }
                    }
                }
            }
            if changed {
                super::placement_migration::check_keys(serde_json::from_slice(&bytes)?)?;
                let output = serde_json::to_vec(&catalog)?;
                serde_json::from_slice::<Catalog>(&output)?;
                access.replace(&self.file, &output)?;
            }
            Ok(())
        })?
    }

    fn read(&self) -> io::Result<Catalog> {
        self.files.with(std::slice::from_ref(&self.file), |access| self.read_scoped(access))?
    }

    fn read_scoped(&self, access: &FileAccess) -> io::Result<Catalog> {
        let bytes = match access.read(&self.file) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Catalog { version: HISTORY_VERSION, chats: Vec::new(), sessions: Vec::new() }),
            Err(error) => return Err(error),
        };
        let catalog: Catalog = serde_json::from_slice(&bytes).map_err(|error| io::Error::new(io::ErrorKind::InvalidData,
            format!("{error}; legacy Chat history must be migrated before use")))?;
        if catalog.version != HISTORY_VERSION {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "unsupported ordinary history version"));
        }
        Ok(catalog)
    }

    pub(crate) fn selection(&self, selector: &RecordSelector) -> io::Result<Option<HistorySelection>> {
        let mut catalog = self.read()?;
        let Some(index) = catalog.selected_index(&selector.chat_id, &selector.agent_type, &selector.session_id)? else { return Ok(None); };
        let record = catalog.sessions.swap_remove(index);
        let display_title = record.display_name().to_owned();
        Ok(Some(HistorySelection { chat_id: record.chat_id.expect("selected group"), session_id: record.session_id,
            cwd: record.cwd, session_file: record.session_file, startup_identity_path: record.startup_identity_path,
            display_title,
            source_task_id: record.source_task_id, launch_options: record.launch_options }))
    }

    

    // Heartbeats and exact Resume may refresh the name, never the saved location or launch facts.
    pub(crate) fn refresh_name(&self, chat_id: &str, agent: &str, session_id: &str, name: Option<Option<&str>>) -> io::Result<Option<RecordedGroup>> {
        self.files.with(std::slice::from_ref(&self.file), |access| {
            let mut catalog = self.read_scoped(access)?;
            let Some(index) = catalog.selected_index(chat_id, agent, session_id)? else { return Ok(None); };
            if catalog.sessions[index].update_name(name) { self.save(access, &catalog)?; }
            Ok(Some(catalog.sessions.swap_remove(index).into_group(chat_id.to_owned(), false)))
        })?
    }

    pub(crate) fn record_zone(&self, native: &crate::herdr::NativeSession, agent_type: &str,
        native_name: Option<Option<&str>>, launch: &TaskLaunch, sources: &[ForkSource],
    ) -> io::Result<Option<RecordedGroup>> {
        self.record(Registration { session_id: &native.session_id, session_name: native_name,
            agent_type, cwd: &native.cwd, session_file: native.session_file.as_deref(),
            }, sources, Some(launch), native.startup_identity_path.as_deref(), None)
    }

    pub(crate) fn register(&self, registration: Registration<'_>, sources: &[ForkSource]) -> io::Result<Option<RecordedGroup>> {
        self.record(registration, sources, None, None, None)
    }

    pub(crate) fn record_restore(&self, registration: Registration<'_>, selected: &RecordSelector) -> io::Result<Option<RecordedGroup>> {
        self.record(registration, &[], None, None, Some(selected))
    }

    fn record(&self, registration: Registration<'_>, sources: &[ForkSource], launch: Option<&TaskLaunch>,
        startup_identity_path: Option<&str>, restore: Option<&RecordSelector>,
    ) -> io::Result<Option<RecordedGroup>> {
        let Registration { session_id, agent_type, cwd, session_name, session_file } = registration;
        self.files.with(std::slice::from_ref(&self.file), |access| {
            let mut catalog = self.read_scoped(access)?;
            let now = self.clock.unix_millis();
            let index = catalog.sessions.iter().position(|record| record.session_id == session_id && record.agent_type == agent_type);
            let group_count = catalog.chats.len();
            if let Some(selected) = restore {
                let sources = catalog.sessions.iter().filter(|record| record.agent_type == selected.agent_type && record.session_id == selected.session_id);
                if sources.count() != 1 || !catalog.sessions.iter().any(|record| record.agent_type == selected.agent_type
                    && record.session_id == selected.session_id && record.chat_id.as_deref() == Some(&selected.chat_id))
                    || catalog.chats.iter().filter(|chat| chat.chat_id == selected.chat_id).count() != 1
                    || catalog.sessions.iter().filter(|record| record.agent_type == agent_type && record.session_id == session_id).count() > 1
                    || index.is_some_and(|index| {
                        let record = &catalog.sessions[index];
                        record.chat_id.as_ref().is_some_and(|chat| chat != &selected.chat_id)
                            || record.session_file.iter().chain(&record.startup_identity_path).any(|saved|
                                session_file.is_none_or(|actual| !crate::herdr::launch::same_launch_path(saved, actual)))
                    })
                    || catalog.chats.iter().any(|chat| chat.chat_id != selected.chat_id && chat.root.as_ref()
                        .is_some_and(|root| root.agent_type == agent_type && root.session_id == session_id))
                {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "continuation restore conflicts with historical Chat ownership"));
                }
            }
            let chat_id = match index.and_then(|index| catalog.sessions[index].chat_id.as_ref()) {
                Some(chat_id) => Some(chat_id.clone()),
                None => match restore {
                    Some(selected) => Some(selected.chat_id.clone()),
                    None => catalog.group(agent_type, session_id, sources, now)?,
                },
            };
            let record = match index {
                Some(index) => &mut catalog.sessions[index],
                None => {
                    catalog.sessions.push(NativeSessionRecord { session_id: session_id.into(), agent_type: agent_type.into(),
                        cwd: None, session_name: None, launch_title: None, session_file: None, first_recorded_at: now, chat_id: None,
                        startup_identity_path: None, source_task_id: None, launch_options: None });
                    catalog.sessions.last_mut().expect("just inserted session")
                }
            };
            let mut changed = index.is_none();
            changed |= update(&mut record.chat_id, chat_id.as_deref());
            let session_file = valid_text(session_file).filter(|file| Path::new(file).is_absolute());
            // A resumed continuation may run in another directory without moving
            // its historical record. First discovery still records the actual cwd.
            let anchored = record.launch_options.is_some() && record.session_file.is_some();
            if record.cwd.is_none() || (!anchored && restore.is_none()) {
                changed |= update(&mut record.cwd, Some(cwd));
            }
            if !anchored { changed |= update(&mut record.session_file, session_file); }
            changed |= record.update_name(session_name);
            let launch = launch.filter(|_| record.launch_options.is_none());
            if let Some(launch) = launch {
                update(&mut record.source_task_id, Some(&launch.task_id));
                update(&mut record.launch_title, Some(&launch.title));
                update(&mut record.startup_identity_path, startup_identity_path.filter(|path| Some(*path) == session_file));
                record.launch_options = Some(launch.options.clone());
                changed = true;
            }
            let is_new = catalog.chats.len() > group_count;
            if let Some(chat) = chat_id.as_ref().and_then(|id| catalog.chats.iter_mut().find(|chat| &chat.chat_id == id)) {
                // A first fork may seed display facts, but only the root can refresh them.
                if is_new || chat.root.as_ref().is_some_and(|root| root.agent_type == agent_type && root.session_id == session_id) {
                    changed |= update(&mut chat.agent_type, Some(&record.agent_type));
                    changed |= update(&mut chat.cwd, record.cwd.as_deref());
                    if is_new || launch.is_some() {
                        changed |= update(&mut chat.source_task_id, record.source_task_id.as_deref());
                        if let Some(options) = &record.launch_options {
                            chat.launch_options = Some(options.clone());
                            changed = true;
                        }
                    }
                }
                if record.launch_title.is_some() && valid_text(chat.title.as_deref()).is_none() {
                    let title = if is_new {
                        record.launch_title.as_deref()
                    } else {
                        first_launch_title(catalog.sessions.iter().filter(|r| r.chat_id.as_ref() == Some(&chat.chat_id)))
                    };
                    changed |= update(&mut chat.title, title);
                }
            }
            if changed { self.save(access, &catalog)?; }
            Ok(chat_id.map(|chat_id| {
                let index = index.unwrap_or(catalog.sessions.len() - 1);
                catalog.sessions.swap_remove(index).into_group(chat_id, is_new)
            }))
        })?
    }

    fn set_memo(&self, chat_id: &str, memo: &str) -> io::Result<bool> {
        self.files.with(std::slice::from_ref(&self.file), |access| {
            let mut catalog = self.read_scoped(access)?;
            let Some(chat) = catalog.chats.iter_mut().find(|record| record.chat_id == chat_id) else { return Ok(false); };
            if chat.memo.as_deref() != Some(memo) {
                chat.memo = Some(memo.to_owned());
                self.save(access, &catalog)?;
            }
            Ok(true)
        })?
    }

    fn save(&self, access: &FileAccess, catalog: &Catalog) -> io::Result<()> {
        if let Some(parent) = self.file.parent().filter(|parent| !parent.as_os_str().is_empty()) {
            access.create_dir_all(parent)?;
        }
        let bytes = serde_json::to_vec(catalog).map_err(io::Error::other)?;
        access.replace(&self.file, &bytes)
    }
}

// Older catalogs kept the launch title only on the native record. Never borrow a later fork's name.
fn first_launch_title<'a>(records: impl Iterator<Item = &'a NativeSessionRecord>) -> Option<&'a str> {
    records.filter_map(|record| Some((record.first_recorded_at, valid_text(record.launch_title.as_deref())?)))
        .min_by_key(|&(time, _)| time).map(|(_, title)| title)
}

fn valid_text(value: Option<&str>) -> Option<&str> { value.filter(|text| !text.trim().is_empty()) }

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
    pub(crate) chat_id: String,
    pub(crate) memo: String,
}

pub(crate) async fn put_memo(state: &AppState, request: &MemoRequest) -> Result<(), super::Error> {
    match state.history.set_memo(&request.chat_id, &request.memo) {
        Ok(true) => Ok(()),
        Ok(false) => Err(super::Error::NotFound("unknown-chat", "找不到所选历史 Chat。".into())),
        Err(error) => Err(super::Error::Internal("history-save-failed", format!("保存备忘失败：{error}"))),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GroupView<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    chat_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    root: Option<&'a SessionIdentity>,
    #[serde(skip_serializing_if = "Option::is_none")]
    memo: Option<&'a str>,
    title: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    agent_type: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cwd: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_task_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    launch_options: Option<&'a LaunchOptions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name_from_zone: Option<bool>,
    first_recorded_at: u64,
    records: Vec<SessionView<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionView<'a> {
    session_id: &'a str,
    agent_type: &'a str,
    cwd: Option<&'a str>,
    session_name: Option<&'a str>,
    display_name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    launch_title: Option<&'a str>,
    first_recorded_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    session_file: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_task_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    launch_options: Option<&'a LaunchOptions>,
}

pub(crate) async fn get_history(state: &AppState, query: HistoryQuery) -> Result<serde_json::Value, super::Error> {
    let catalog = state.history.read().map_err(|error| super::Error::Internal(
        "history-unreadable", format!("读取历史会话失败：{error}")))?;
    let mut grouped = HashMap::<&str, Vec<&NativeSessionRecord>>::new();
    let mut rows = Vec::new();
    for session in &catalog.sessions {
        match session.chat_id.as_deref() {
            Some(chat) if query.chat_id.as_deref().is_none_or(|wanted| wanted == chat) => grouped.entry(chat).or_default().push(session),
            None if query.chat_id.is_none() => rows.push((None, vec![session], session.first_recorded_at)),
            _ => {},
        }
    }
    for chat in &catalog.chats {
        if query.chat_id.as_deref().is_none_or(|wanted| wanted == chat.chat_id) {
            rows.push((Some(chat), grouped.remove(chat.chat_id.as_str()).unwrap_or_default(), chat.first_recorded_at));
        }
    }
    rows.sort_by(|(a, a_sessions, a_time), (b, b_sessions, b_time)| {
        b_time.cmp(a_time).then_with(|| a.map(|chat| &chat.chat_id).cmp(&b.map(|chat| &chat.chat_id)))
            .then_with(|| a_sessions.first().map(|session| (&session.agent_type, &session.session_id))
                .cmp(&b_sessions.first().map(|session| (&session.agent_type, &session.session_id))))
    });
    let total = rows.len();
    let total_pages = total.div_ceil(PAGE_SIZE).max(1);
    let page = query.page.unwrap_or(1).clamp(1, total_pages);
    let first = (page - 1) * PAGE_SIZE;
    let rows = &rows[first..(first + PAGE_SIZE).min(total)];
    let mut sessions = Vec::with_capacity(rows.len());
    for (chat, records, first_recorded_at) in rows {
        let (agent_type, cwd, source_task_id, launch_options) = match chat {
            Some(chat) => (chat.agent_type.as_deref(), chat.cwd.as_deref(),
                chat.source_task_id.as_deref(), chat.launch_options.as_ref()),
            None => {
                let record = records[0];
                (Some(record.agent_type.as_str()),
                    record.cwd.as_deref(), record.source_task_id.as_deref(), record.launch_options.as_ref())
            }
        };
        let title = chat.and_then(|chat| valid_text(chat.title.as_deref())
            .or_else(|| first_launch_title(records.iter().copied())));
        let mut record_views = Vec::with_capacity(records.len());
        let mut latest = None;
        for record in records {
            let display_name = record.display_name();
            if title.is_none() && latest.is_none_or(|(time, _)| record.first_recorded_at >= time) {
                latest = Some((record.first_recorded_at, display_name));
            }
            record_views.push(SessionView {
                display_name,
                session_id: &record.session_id, agent_type: &record.agent_type, cwd: record.cwd.as_deref(),
                session_name: record.session_name.as_deref(), launch_title: record.launch_title.as_deref(),
                first_recorded_at: record.first_recorded_at,
                session_file: record.session_file.as_deref(), source_task_id: record.source_task_id.as_deref(),
                launch_options: record.launch_options.as_ref(),
            });
        }
        sessions.push(GroupView {
            chat_id: chat.map(|chat| chat.chat_id.as_str()), root: chat.and_then(|chat| chat.root.as_ref()),
            memo: chat.and_then(|chat| chat.memo.as_deref()), first_recorded_at: *first_recorded_at,
            title: title.or_else(|| latest.map(|(_, name)| name))
                .unwrap_or_else(|| &chat.expect("only a saved Chat can have no sessions").chat_id),
            agent_type, cwd, source_task_id, launch_options,
            name_from_zone: chat.and_then(|chat| chat.name_from_zone),
            records: record_views,
        });
    }
    Ok(serde_json::json!({"sessions": sessions, "page": page, "pageSize": PAGE_SIZE, "total": total, "totalPages": total_pages}))
}
