//! Persistent metadata directory, independent of current registrations and shutdown intent.
//! Accepted registration and confirmed zone creation write metadata only; native bodies are never imported.

use std::io;
use crate::files::{FileAccess, FileStore};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use crate::clock::Clock;

use serde::{Deserialize, Serialize};

use crate::{AppState, herdr::placement::WorkspaceTarget, tasks::{Agent, TaskType, TriggerConfig, catalog::ExecutionRole}};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LaunchOptions {
    pub(crate) agent: Agent,
    pub(crate) task_type: TaskType,
    pub(crate) role: ExecutionRole,
    pub(crate) trigger: TriggerConfig,
    pub(crate) provider_model: Option<String>,
    pub(crate) suite: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) zone_id: Option<String>,
    pub(crate) workspace_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) workspace_target: Option<WorkspaceTarget>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) chat_name_rule: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) input: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) retro: Option<RecordSelector>,
}

pub(crate) struct TaskLaunch {
    pub(crate) title: String,
    pub(crate) workspace: String,
    pub(crate) task_id: String,
    pub(crate) options: LaunchOptions,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HistoryRecord {
    chat_id: String,
    session_name: Option<String>,
    #[serde(default)]
    name_from_zone: bool,
    agent_type: Option<String>,
    cwd: Option<String>,
    first_recorded_at: u64,
    records: Vec<NativeSessionRecord>,
    // Trusted creation provenance is write-once and never accepted from register.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_task_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    launch_options: Option<LaunchOptions>,
    // Reject the retired association rather than silently losing trusted provenance.
    // Other unknown history fields remain ignored, as before the terminology cutover.
    #[serde(rename = "sourceBotId", default, skip_serializing, deserialize_with = "reject_legacy_source_association")]
    _legacy_source_association: (),
    // Original location is write-once metadata, never updated by Resume.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    original_workspace_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    memo: Option<String>,
}

fn reject_legacy_source_association<'de, D: serde::Deserializer<'de>>(
    _: D,
) -> Result<(), D::Error> {
    Err(serde::de::Error::custom(
        "sourceBotId is no longer supported; migrate history to sourceTaskId before starting the service",
    ))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HistoryView<'a> {
    chat_id: &'a str,
    records: Vec<NativeSessionView<'a>>,
    session_name: Option<&'a str>,
    agent_type: Option<&'a str>,
    cwd: Option<&'a str>,
    first_recorded_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_task_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    launch_options: Option<&'a LaunchOptions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    original_workspace_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    original_workspace_name: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    memo: Option<&'a str>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NativeSessionRecord {
    session_id: String,
    agent_type: Option<String>,
    cwd: Option<String>,
    session_name: Option<String>,
    first_recorded_at: u64,
    session_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    startup_identity_path: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NativeSessionView<'a> {
    session_id: &'a str,
    agent_type: Option<&'a str>,
    cwd: Option<&'a str>,
    session_name: Option<&'a str>,
    first_recorded_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    session_directory: Option<&'a Path>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct RecordSelector {
    pub(crate) chat_id: String,
    pub(crate) session_id: String,
    pub(crate) agent_type: String,
}

const PAGE_SIZE: usize = 50;

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HistoryQuery {
    page: Option<usize>,
    chat_id: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HistoryList<'a> {
    sessions: Vec<HistoryView<'a>>,
    page: usize,
    page_size: usize,
    total: usize,
    total_pages: usize,
}

pub(crate) struct HistorySelection {
    pub chat_id: String,
    pub session_id: String,
    pub agent_type: Option<String>,
    pub cwd: Option<String>,
    pub session_file: Option<String>,
    pub startup_identity_path: Option<String>,
    pub session_name: Option<String>,
    pub original_workspace_id: Option<String>,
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
        Self { file, clock, files: FileStore::default() }
    }

    fn read(&self) -> io::Result<Vec<HistoryRecord>> {
        self.files.with(std::slice::from_ref(&self.file), |access| self.read_scoped(access))?
    }

    fn read_scoped(&self, access: &FileAccess) -> io::Result<Vec<HistoryRecord>> {
        match access.read(&self.file) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|error| io::Error::new(io::ErrorKind::InvalidData,
                format!("{error}; legacy Chat history must be migrated with scripts/migrate-chat-identity.mjs before use"))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn selection(&self, selector: &RecordSelector) -> io::Result<Option<HistorySelection>> {
        let Some(chat) = self.read()?.into_iter().find(|chat| chat.chat_id == selector.chat_id) else { return Ok(None); };
        Ok(chat.records.into_iter().find(|record| record.session_id == selector.session_id && record.agent_type.as_deref() == Some(selector.agent_type.as_str()))
            .map(|record| HistorySelection { chat_id: chat.chat_id, session_id: record.session_id, agent_type: record.agent_type,
                cwd: record.cwd, session_file: record.session_file, startup_identity_path: record.startup_identity_path, session_name: chat.session_name,
                original_workspace_id: chat.original_workspace_id, source_task_id: chat.source_task_id,
                launch_options: chat.launch_options }))
    }

    pub(crate) fn record_zone(
        &self, chat_id: &str, native: &crate::herdr::NativeSession, agent_type: &str,
        native_name: Option<&str>, launch: &TaskLaunch,
    ) -> io::Result<()> {
        self.record(chat_id, &native.session_id, native_name, agent_type, &native.cwd, native.session_file.as_deref(),
            Some(&launch.workspace), Some(launch), native.startup_identity_path.as_deref())
    }

    pub(crate) fn register(
        &self,
        chat_id: &str,
        session_id: &str,
        session_name: Option<&str>,
        agent_type: &str,
        cwd: &str,
        session_file: Option<&str>,
        original_workspace_id: Option<&str>,
    ) -> io::Result<()> {
        self.record(chat_id, session_id, session_name, agent_type, cwd, session_file, original_workspace_id, None, None)
    }

    fn record(
        &self,
        chat_id: &str,
        session_id: &str,
        session_name: Option<&str>,
        agent_type: &str,
        cwd: &str,
        session_file: Option<&str>,
        original_workspace_id: Option<&str>,
        launch: Option<&TaskLaunch>,
        startup_identity_path: Option<&str>,
    ) -> io::Result<()> {
        let from_zone = launch.is_some();
        self.files.with(std::slice::from_ref(&self.file), |access| {
            access.update_json(
                &self.file,
                |access| self.read_scoped(access),
                |records| {
                    let session_name = valid_text(session_name);
                    let cwd = valid_text(Some(cwd));
                    let original_workspace_id = valid_text(original_workspace_id);
                    let source_task_id = launch.map(|launch| launch.task_id.as_str());
                    let session_file = valid_text(session_file).filter(|value| Path::new(value).is_absolute());
                    let startup_identity_path = valid_text(startup_identity_path)
                        .filter(|path| from_zone && Some(*path) == session_file);
                    let now = self.clock.unix_millis();
                    let chat = match records.iter().position(|chat| chat.chat_id == chat_id) {
                        Some(index) => &mut records[index],
                        None => {
                            records.push(HistoryRecord {
                                chat_id: chat_id.to_owned(), session_name: None, name_from_zone: false,
                                agent_type: Some(agent_type.to_owned()), cwd: None, first_recorded_at: now,
                                records: Vec::new(), source_task_id: None, launch_options: None, _legacy_source_association: (),
                                original_workspace_id: None, memo: None,
                            });
                            records.last_mut().expect("just inserted Chat")
                        }
                    };
                    if from_zone || !chat.name_from_zone {
                        update(&mut chat.session_name, valid_text(launch.map(|launch| launch.title.as_str())).or(session_name));
                        chat.name_from_zone |= from_zone;
                    }
                    if from_zone || chat.cwd.is_none() { update(&mut chat.cwd, cwd); }
                    if chat.original_workspace_id.is_none() { update(&mut chat.original_workspace_id, original_workspace_id); }
                    if chat.source_task_id.is_none() { update(&mut chat.source_task_id, source_task_id); }
                    if chat.launch_options.is_none() { chat.launch_options = launch.map(|launch| launch.options.clone()); }
                    if let Some(native) = chat.records.iter_mut().find(|record| record.session_id == session_id && record.agent_type.as_deref() == Some(agent_type)) {
                        let anchored = chat.name_from_zone && native.session_file.is_some();
                        if from_zone || !anchored || native.cwd.is_none() { update(&mut native.cwd, cwd); }
                        if from_zone || !anchored { update(&mut native.session_file, session_file); }
                        update(&mut native.session_name, session_name);
                        update(&mut native.startup_identity_path, startup_identity_path);
                    } else {
                        chat.records.push(NativeSessionRecord {
                            session_id: session_id.to_owned(), agent_type: Some(agent_type.to_owned()),
                            cwd: cwd.map(str::to_owned), session_name: session_name.map(str::to_owned),
                            first_recorded_at: now, session_file: session_file.map(str::to_owned),
                            startup_identity_path: startup_identity_path.map(str::to_owned),
                        });
                    }
                    Ok(())
                },
                |records| self.encode(access, records),
                |error| error,
            ).map(|(_, result)| result)
        })?
    }

    async fn set_memo(&self, chat_id: &str, memo: &str) -> io::Result<bool> {
        self.files.with(std::slice::from_ref(&self.file), |access| {
            let records = self.read_scoped(access)?;
            let Some(index) = records.iter().position(|record| record.chat_id == chat_id) else {
                return Ok(false);
            };
            access.update_json(
                &self.file,
                |_| Ok(records),
                |records| {
                    records[index].memo = Some(memo.to_owned());
                    Ok(true)
                },
                |records| self.encode(access, records),
                |error| error,
            ).map(|(_, result)| result)
        })?
    }

    // Parent creation remains specific to history; publication belongs to FileAccess.
    fn encode(&self, access: &FileAccess, records: &[HistoryRecord]) -> io::Result<Vec<u8>> {
        if let Some(parent) = self.file.parent().filter(|parent| !parent.as_os_str().is_empty()) {
            access.create_dir_all(parent)?;
        }
        serde_json::to_vec(records).map_err(io::Error::other)
    }
}

fn valid_text(value: Option<&str>) -> Option<&str> {
    value.filter(|text| !text.trim().is_empty())
}

fn update(target: &mut Option<String>, value: Option<&str>) {
    if let Some(value) = value {
        if target.as_deref() != Some(value) {
            *target = Some(value.to_owned());
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct MemoRequest {
    pub(crate) chat_id: String,
    pub(crate) memo: String,
}

pub(crate) async fn put_memo(state: &AppState, request: &MemoRequest) -> Result<(), super::Error> {
    match state.history.set_memo(&request.chat_id, &request.memo).await {
        Ok(true) => Ok(()),
        Ok(false) => Err(super::Error::NotFound("unknown-chat", "找不到所选历史 Chat。".into())),
        Err(error) => Err(super::Error::Internal("history-save-failed", format!("保存备忘失败：{error}"))),
    }
}

pub(crate) async fn get_history(
    state: &AppState,
    query: HistoryQuery,
) -> Result<serde_json::Value, super::Error> {
    let snapshot = state.history.read();
    match snapshot {
        Ok(mut records) => {
            if let Some(chat_id) = query.chat_id { records.retain(|chat| chat.chat_id == chat_id); }
            records.sort_by(|a, b| {
                b.first_recorded_at.cmp(&a.first_recorded_at)
                    .then_with(|| a.chat_id.cmp(&b.chat_id))
            });
            let total = records.len();
            let total_pages = total.div_ceil(PAGE_SIZE).max(1);
            let page = query.page.unwrap_or(1).clamp(1, total_pages);
            let workspaces = if records.iter().skip((page - 1) * PAGE_SIZE).take(PAGE_SIZE)
                .any(|record| record.original_workspace_id.is_some()) {
                state.herdr.workspace_labels().await.unwrap_or_default()
            } else {
                Vec::new()
            };
            let sessions = records.iter().skip((page - 1) * PAGE_SIZE).take(PAGE_SIZE).map(|record| HistoryView {
                chat_id: &record.chat_id,
                records: record.records.iter().map(|native| NativeSessionView {
                    session_id: &native.session_id, agent_type: native.agent_type.as_deref(),
                    cwd: native.cwd.as_deref(), session_name: native.session_name.as_deref(),
                    first_recorded_at: native.first_recorded_at,
                    session_directory: match native.agent_type.as_deref() {
                        Some("pi") => state.native_session_directories[0].as_deref(),
                        Some("omp") => state.native_session_directories[1].as_deref(),
                        _ => None,
                    },
                }).collect(),
                session_name: record.session_name.as_deref(),
                agent_type: record.agent_type.as_deref(),
                cwd: record.cwd.as_deref(),
                first_recorded_at: record.first_recorded_at,
                source_task_id: record.source_task_id.as_deref(),
                launch_options: record.launch_options.as_ref(),
                original_workspace_id: record.original_workspace_id.as_deref(),
                original_workspace_name: record.original_workspace_id.as_deref()
                    .and_then(|id| workspaces.iter().find(|workspace| workspace.id == id))
                    .map(|workspace| workspace.label.as_str()),
                memo: record.memo.as_deref(),
            }).collect();
            Ok(serde_json::to_value(HistoryList { sessions, page, page_size: PAGE_SIZE, total, total_pages }).expect("history serialization"))
        }
        Err(error) => Err(super::Error::Internal(
            "history-unreadable",
            format!("读取历史会话失败：{error}"),
        )),
    }
}
