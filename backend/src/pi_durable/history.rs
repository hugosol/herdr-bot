//! Stored Agents are discoverable without starting a writable Harness.
use super::*;
use rusqlite::{Connection, Row, params};
use std::ffi::OsStr;

pub(super) type StoredAgent = Metadata<String, Launch, TaskLaunchOptions>;

#[derive(Serialize)]
struct HistoryItem {
    #[serde(flatten)]
    metadata: StoredAgent,
    status: Status,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HistoryRow {
    #[serde(flatten)]
    item: HistoryItem,
    first_recorded_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    memo: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HistoryView {
    #[serde(flatten)]
    item: HistoryItem,
    transcript_conversation_id: u64,
    messages: Vec<Message>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tools: Vec<ToolSummary>,
    working: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct TranscriptQuery {
    conversation_id: Option<u64>,
}

pub(super) fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

const COLUMNS: &str = "agent_id, conversation_id, anchor_conversation_id, launch_run_id, runtime_kind,
    purpose, name, dock_id, cwd, model, thinking, source_task_id, launch_options, instructions";

impl<S: AsRef<str>, L: std::borrow::Borrow<Launch>, O: Serialize> Metadata<S, L, O> {
    pub(super) fn insert(&self, db: &Connection, recorded: u64) -> anyhow::Result<usize> {
        let launch = self.launch.borrow();
        let options = self.launch_options.as_ref().map(serde_json::to_string).transpose()?;
        let kind = match self.runtime_kind { RuntimeKind::Legacy => "legacy", RuntimeKind::Native => "native" };
        let purpose = self.purpose.map(|p| match p { Purpose::Chief => "chief", Purpose::Manager => "manager" });
        let thinking = match launch.thinking {
            Thinking::Off => "off", Thinking::Minimal => "minimal", Thinking::Low => "low",
            Thinking::Medium => "medium", Thinking::High => "high", Thinking::Xhigh => "xhigh", Thinking::Max => "max",
        };
        let mut statement = db.prepare_cached(&format!("INSERT INTO inner_agents ({COLUMNS}, first_recorded_at)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT(agent_id) DO NOTHING"))?;
        Ok(statement.execute(params![
            self.agent_id.as_ref(), self.conversation_id, self.anchor_conversation_id,
            self.launch_run_id.as_ref().map(AsRef::as_ref), kind, purpose, launch.name, launch.dock_id,
            self.cwd.as_ref(), launch.model, thinking, self.source_task_id.as_ref().map(AsRef::as_ref),
            options, self.instructions.as_ref().map(AsRef::as_ref), recorded,
        ])?)
    }
}

fn from_row(row: &Row<'_>) -> anyhow::Result<StoredAgent> {
    let metadata = StoredAgent {
        agent_id: row.get(0)?, conversation_id: row.get(1)?, anchor_conversation_id: row.get(2)?,
        launch_run_id: row.get(3)?,
        runtime_kind: match row.get_ref(4)?.as_str()? {
            "legacy" => RuntimeKind::Legacy, "native" => RuntimeKind::Native,
            _ => anyhow::bail!("无效的运行时类型"),
        },
        purpose: match row.get_ref(5)?.as_str_or_null()? {
            Some("chief") => Some(Purpose::Chief), Some("manager") => Some(Purpose::Manager), None => None,
            _ => anyhow::bail!("无效的 Agent 用途"),
        },
        launch: Launch {
            name: row.get(6)?, dock_id: row.get(7)?, model: row.get(9)?,
            thinking: Thinking::parse(row.get_ref(10)?.as_str()?).ok_or_else(|| anyhow::anyhow!("无效的思考级别"))?,
        },
        cwd: row.get(8)?, source_task_id: row.get(11)?,
        launch_options: row.get_ref(12)?.as_str_or_null()?.map(serde_json::from_str).transpose()?,
        instructions: row.get(13)?,
    };
    anyhow::ensure!(valid_id(&metadata.agent_id) && complete(&metadata), "Console 记录不完整");
    Ok(metadata)
}

fn complete(agent: &StoredAgent) -> bool {
    agent.conversation_id > 0 && Path::new(&agent.cwd).is_absolute()
        && (agent.purpose != Some(Purpose::Manager) || (agent.launch_run_id.is_some()
            && agent.anchor_conversation_id.is_some_and(|anchor| anchor != 0 && anchor != agent.conversation_id)))
}

pub(super) fn validate_workflow(metadata: &StoredAgent) -> Result<(), Failure> {
    match metadata.runtime_kind {
        RuntimeKind::Native if metadata.purpose.is_none()
            || (metadata.purpose == Some(Purpose::Chief) && metadata.anchor_conversation_id.is_some()) => {
            Err(FailureCode::WorkflowIncompatible.failure())
        }
        RuntimeKind::Legacy if metadata.purpose.is_some() => Err(FailureCode::WorkflowIncompatible.failure()),
        _ => Ok(()),
    }
}

// All callers run on blocking workers. Never hold the SQLite connection while consulting Node.
pub(super) fn load_stored(runtime: &Runtime, storage: &Path, id: &str) -> Result<Option<StoredAgent>, Failure> {
    let key = id.to_owned();
    let stored = tokio::runtime::Handle::current().block_on(runtime.db.call(move |db| -> anyhow::Result<_> {
        let mut stmt = db.prepare_cached(&format!("SELECT {COLUMNS} FROM inner_agents WHERE agent_id=?"))?;
        let mut rows = stmt.query([key])?;
        rows.next()?.map(from_row).transpose()
    })).map_err(|_| FailureCode::StorageCorrupt.failure())?;
    if let Some(agent) = &stored {
        validate_workflow(agent)?;
        if !storage.exists() { return Err(FailureCode::StorageMissing.failure()); }
    }
    Ok(stored)
}

pub(super) fn load_available(runtime: &Runtime, storage: &Path, id: &str) -> Result<Option<StoredAgent>, Failure> {
    let stored = load_stored(runtime, storage, id)?;
    if stored.is_some() || !storage.join(map::PENDING_METADATA).is_file() { return Ok(stored); }
    let (agent, recorded) = map::recover_metadata(runtime, storage, id)?;
    tokio::runtime::Handle::current().block_on(runtime.db.call(move |db| {
        agent.insert(db, recorded).map(|_| Some(agent))
    })).map_err(|_| FailureCode::StorageInitialization.failure())
}

fn status(runtime: &Runtime, storage: &Path, id: &str) -> Status {
    if let Some(agent) = runtime.get(id) { return agent.status.borrow().status; }
    if StorageLease::occupied(storage).unwrap_or(true) { Status::Occupied } else { Status::Released }
}

const PAGE_SIZE: usize = 50;

#[derive(Deserialize)]
pub(super) struct HistoryQuery {
    page: Option<usize>,
    q: Option<String>,
    purpose: Option<TaskType>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Page<T> {
    agents: Vec<T>,
    page: usize,
    page_size: usize,
    total: usize,
    total_pages: usize,
}

fn read_page(db: &mut Connection, query: HistoryQuery) -> anyhow::Result<Page<(StoredAgent, i64, Option<String>)>> {
    // SQLite IS matches the NULL stored for ordinary Agents, distinct from omitting the filter.
    const MATCHING: &str = "FROM inner_agents WHERE (?1 OR purpose IS ?2)
        AND (?3='' OR instr(lower(name), ?3) OR instr(lower(memo), ?3))";
    let (all_purposes, purpose) = match query.purpose {
        None => (true, None),
        Some(TaskType::Normal) => (false, None),
        Some(TaskType::Chief) => (false, Some("chief")),
        Some(TaskType::Manager) => (false, Some("manager")),
    };
    let search = query.q.as_deref().unwrap_or_default().trim().to_ascii_lowercase();
    let tx = db.transaction()?;
    let total: usize = if all_purposes && search.is_empty() {
        tx.query_row("SELECT count(*) FROM inner_agents", [], |r| r.get(0))?
    } else {
        tx.query_row(&format!("SELECT count(*) {MATCHING}"), params![all_purposes, purpose, search], |r| r.get(0))?
    };
    let pages = total.div_ceil(PAGE_SIZE).max(1);
    let page = query.page.unwrap_or(1).clamp(1, pages);
    let mut agents = Vec::with_capacity(total.min(PAGE_SIZE));
    if total > 0 {
        let mut stmt = tx.prepare_cached(&format!("SELECT {COLUMNS}, first_recorded_at, memo {MATCHING}
            ORDER BY first_recorded_at DESC, agent_id LIMIT ?4 OFFSET ?5"))?;
        let mut rows = stmt.query(params![all_purposes, purpose, search, PAGE_SIZE, (page - 1) * PAGE_SIZE])?;
        while let Some(row) = rows.next()? {
            agents.push((from_row(row)?, row.get("first_recorded_at")?, row.get("memo")?));
        }
    }
    tx.commit()?;
    Ok(Page { agents, page, page_size: PAGE_SIZE, total, total_pages: pages })
}

pub(super) async fn list(State(state): State<AppState>, Query(query): Query<HistoryQuery>) -> Response {
    let runtime = state.pi_durable;
    let Some(config) = runtime.config.as_ref() else {
        return Json(Page::<HistoryRow> { agents: vec![], page: 1, page_size: PAGE_SIZE, total: 0, total_pages: 1 }).into_response();
    };
    let root = config.data_directory.clone();
    let Ok(page) = runtime.db.call(move |db| read_page(db, query)).await else {
        return (StatusCode::BAD_GATEWAY, Json(FailureCode::StorageCorrupt.failure())).into_response();
    };
    match tokio::task::spawn_blocking(move || {
        let agents = page.agents.into_iter().map(|(metadata, first_recorded_at, memo)| {
            let status = status(&runtime, &root.join(&metadata.agent_id), &metadata.agent_id);
            HistoryRow { item: HistoryItem { metadata, status }, first_recorded_at, memo }
        }).collect();
        Page::<HistoryRow> { agents, page: page.page, page_size: page.page_size, total: page.total, total_pages: page.total_pages }
    }).await {
        Ok(page) => Json(page).into_response(),
        Err(_) => (StatusCode::BAD_GATEWAY, Json(FailureCode::ObservationFailed.failure())).into_response(),
    }
}

pub(super) async fn put_memo(State(state): State<AppState>, Json(input): Json<agents::history::MemoRequest>) -> Response {
    match agents::history::put_memo(&state, agents::history::MemoTarget::Console, input).await {
        Ok(saved) => Json(saved).into_response(),
        Err(error) => HttpError(error).into_response(),
    }
}

pub(super) async fn read(State(state): State<AppState>, AgentPath(id): AgentPath<String>, Query(query): Query<TranscriptQuery>) -> Response {
    let runtime = state.pi_durable;
    let Some(config) = runtime.config.clone().filter(|_| valid_id(&id)) else { return not_found(); };
    if query.conversation_id == Some(0) {
        return rejected(StatusCode::BAD_REQUEST, "invalid-console-history", "conversation 标识必须为正整数。");
    }
    if let (Some(target), Some(agent)) = (query.conversation_id, runtime.get(&id)) {
        let view = agent.status.borrow();
        if matches!(view.status, Status::Ready | Status::Aborting) && !view_owns_conversation(&view, target) {
            return rejected(StatusCode::NOT_FOUND, "console-conversation-not-found", "该 conversation 不属于当前 Agent 的运行。");
        }
    }
    match tokio::task::spawn_blocking(move || -> Result<Response, Failure> {
        let storage = config.data_directory.join(&id);
        let Some(metadata) = load_available(&runtime, &storage, &id)? else { return Ok(not_found()); };
        let executable = resolve_node(&config.node).ok_or_else(|| FailureCode::NodeNotFound.failure())?;
        let cli = &runtime.cli;
        check_cli(cli)?;
        let transcript_conversation_id = query.conversation_id.unwrap_or(metadata.conversation_id);
        let (messages, tools) = transcript(&executable, cli, &storage, &metadata, transcript_conversation_id)?;
        let item = HistoryItem { status: status(&runtime, &storage, &id), metadata };
        Ok(Json(HistoryView { item, transcript_conversation_id, messages, tools, working: false }).into_response())
    }).await {
        Ok(Ok(response)) => response,
        Ok(Err(failure)) => (StatusCode::BAD_GATEWAY, Json(failure)).into_response(),
        Err(_) => (StatusCode::BAD_GATEWAY, Json(FailureCode::ObservationFailed.failure())).into_response(),
    }
}

fn transcript(executable: &Path, cli: &Path, storage: &Path, agent: &StoredAgent, conversation_id: u64) -> Result<(Vec<Message>, Vec<ToolSummary>), Failure> {
    let mut reader = WindowsOwnedRuntime::spawn(executable, storage, &[cli.as_os_str(), OsStr::new("--history")])
        .map_err(|error| FailureCode::NodeStartFailed.io(error))?;
    let result = read_transcript(&mut reader, storage, agent, conversation_id);
    // HistoryEnd means SQLite is closed, not that Windows has released the
    // reader's cwd and other handles. Confirm the owned process tree as well.
    reader.release(EXIT_TIMEOUT).map_err(|error| Failure {
        exit_unconfirmed: true, ..FailureCode::ObservationFailed.io(error)
    })?;
    result
}

fn read_transcript(reader: &mut WindowsOwnedRuntime, storage: &Path, agent: &StoredAgent, conversation_id: u64) -> Result<(Vec<Message>, Vec<ToolSummary>), Failure> {
    let mut stderr = reader.stderr.take().unwrap();
    tokio::task::spawn_blocking(move || io::copy(&mut stderr, &mut io::sink()));
    let run_id = crate::agent_host::secure_id().map_err(|_| FailureCode::ObservationFailed.failure())?;
    let mut stdin = reader.stdin.take().unwrap();
    let mut init = serde_json::json!({"agentId":agent.agent_id, "runId":run_id,
        "database":storage.join(DATABASE), "conversationId":agent.anchor_conversation_id.unwrap_or(agent.conversation_id)});
    if agent.anchor_conversation_id.is_some() { init["managerConversationId"] = agent.conversation_id.into(); }
    if conversation_id != agent.conversation_id { init["historyConversationId"] = conversation_id.into(); }
    if agent.runtime_kind == RuntimeKind::Native { init["runtimeKind"] = "native".into(); }
    stdin.write_all(&encode_command(&init).unwrap()).map_err(|error| FailureCode::ObservationFailed.io(error))?;
    drop(stdin);
    let mut stdout = BufReader::new(reader.stdout.take().unwrap());
    let mut line = Vec::new();
    let mut messages = Vec::new();
    let mut tools = Vec::<ToolSummary>::new();
    loop {
        let frame = read_frame(&mut stdout, &mut line)?;
        if frame.agent_id != agent.agent_id || frame.run_id != run_id {
            return Err(FailureCode::InvalidProtocol.failure());
        }
        match frame.event {
            RuntimeEvent::HistoryEnd { conversation_id: ended } if ended == conversation_id => return Ok((messages, tools)),
            RuntimeEvent::Conversation { messages: entries, tools: summaries, .. } => {
                messages.extend(entries);
                merge_tools(&mut tools, summaries);
            }
            RuntimeEvent::Error { code } => return Err(code.failure()),
            _ => return Err(FailureCode::InvalidProtocol.failure()),
        }
    }
}
