//! Stored Chats are discoverable without starting a writable Harness.
use super::*;
use std::{ffi::OsStr, fs};

pub(super) type StoredChat = Metadata<String, Launch, TaskLaunchOptions>;

#[derive(Serialize)]
struct HistoryItem {
    #[serde(flatten)]
    metadata: StoredChat,
    status: Status,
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

pub(super) fn load(storage: &Path, id: &str) -> Result<StoredChat, Failure> {
    let bytes = fs::read(storage.join(METADATA)).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound { FailureCode::StorageIncomplete.io(error) }
        else { FailureCode::StorageCorrupt.io(error) }
    })?;
    let metadata: StoredChat = serde_json::from_slice(&bytes).map_err(|_| FailureCode::StorageCorrupt.failure())?;
    if metadata.chat_id != id || metadata.conversation_id == 0 || !Path::new(&metadata.cwd).is_absolute() {
        return Err(FailureCode::StorageIncomplete.failure());
    }
    validate_workflow(&metadata)?;
    if metadata.purpose == Some(Purpose::Manager)
        && (metadata.anchor_conversation_id.is_none_or(|anchor| anchor == 0 || anchor == metadata.conversation_id) || metadata.launch_run_id.is_none()) {
        return Err(FailureCode::StorageIncomplete.failure());
    }
    Ok(metadata)
}

pub(super) fn validate_workflow(metadata: &StoredChat) -> Result<(), Failure> {
    match metadata.runtime_kind {
        RuntimeKind::Native if metadata.purpose.is_none()
            || (metadata.purpose == Some(Purpose::Chief) && metadata.anchor_conversation_id.is_some()) => {
            Err(FailureCode::WorkflowIncompatible.failure())
        }
        RuntimeKind::Legacy if metadata.purpose.is_some() => Err(FailureCode::WorkflowIncompatible.failure()),
        _ => Ok(()),
    }
}

pub(super) fn load_available(runtime: &Runtime, storage: &Path, id: &str) -> Result<StoredChat, Failure> {
    match load(storage, id) {
        Err(failure) if matches!(failure.code, FailureCode::StorageIncomplete) && storage.join(map::PENDING_METADATA).is_file() => map::recover_metadata(runtime, storage, id),
        result => result,
    }
}

fn status(runtime: &Runtime, storage: &Path, id: &str) -> Status {
    if let Some(chat) = runtime.get(id) { return chat.status.borrow().status; }
    if StorageLease::occupied(storage).unwrap_or(true) { Status::Occupied } else { Status::Released }
}

pub(super) async fn list(State(state): State<AppState>) -> Response {
    let runtime = state.pi_durable;
    let Some(config) = runtime.config.as_ref() else { return Json(serde_json::json!({"chats": []})).into_response(); };
    let root = config.data_directory.clone();
    match tokio::task::spawn_blocking(move || -> io::Result<_> {
        let entries = match fs::read_dir(root) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut chats: Vec<_> = entries.filter_map(|entry| {
            let entry = entry.ok()?;
            if !entry.file_type().ok()?.is_dir() { return None; }
            let id = entry.file_name();
            let id = id.to_str().filter(|id| valid_id(id))?;
            let path = entry.path();
            let metadata = load_available(&runtime, &path, id).ok()?;
            let created = fs::metadata(path.join(METADATA)).or_else(|_| fs::metadata(path.join(map::PENDING_METADATA))).and_then(|file| file.modified()).ok();
            Some((created, HistoryItem { status: status(&runtime, &path, id), metadata }))
        }).collect();
        chats.sort_unstable_by(|(left_time, left), (right_time, right)| {
            right_time.cmp(left_time).then_with(|| left.metadata.chat_id.cmp(&right.metadata.chat_id))
        });
        Ok(chats.into_iter().map(|(_, item)| item).collect())
    }).await {
        Ok(Ok(chats)) => Json(serde_json::json!({"chats": chats})).into_response(),
        _ => (StatusCode::BAD_GATEWAY, Json(FailureCode::StorageCorrupt.failure())).into_response(),
    }
}

pub(super) async fn read(State(state): State<AppState>, ChatPath(id): ChatPath<String>, Query(query): Query<TranscriptQuery>) -> Response {
    let runtime = state.pi_durable;
    let Some(config) = runtime.config.clone().filter(|_| valid_id(&id)) else { return not_found(); };
    if query.conversation_id == Some(0) {
        return rejected(StatusCode::BAD_REQUEST, "invalid-orchestrate-history", "conversation 标识必须为正整数。");
    }
    if let (Some(target), Some(chat)) = (query.conversation_id, runtime.get(&id)) {
        let view = chat.status.borrow();
        if matches!(view.status, Status::Ready | Status::Aborting) && !view_owns_conversation(&view, target) {
            return rejected(StatusCode::NOT_FOUND, "orchestrate-conversation-not-found", "该 conversation 不属于当前 Chat 的运行。");
        }
    }
    match tokio::task::spawn_blocking(move || {
        let storage = config.data_directory.join(&id);
        if !storage.exists() { return Ok(not_found()); }
        let metadata = load_available(&runtime, &storage, &id)?;
        let executable = resolve_node(&config.node).ok_or_else(|| FailureCode::NodeNotFound.failure())?;
        let cli = &runtime.cli;
        if !cli.is_file() { return Err(FailureCode::CliNotFound.failure()); }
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

fn transcript(executable: &Path, cli: &Path, storage: &Path, chat: &StoredChat, conversation_id: u64) -> Result<(Vec<Message>, Vec<ToolSummary>), Failure> {
    let mut reader = WindowsOwnedRuntime::spawn(executable, storage, &[cli.as_os_str(), OsStr::new("--history")])
        .map_err(|error| FailureCode::NodeStartFailed.io(error))?;
    let result = read_transcript(&mut reader, storage, chat, conversation_id);
    // HistoryEnd means SQLite is closed, not that Windows has released the
    // reader's cwd and other handles. Confirm the owned process tree as well.
    reader.release(EXIT_TIMEOUT).map_err(|error| Failure {
        exit_unconfirmed: true, ..FailureCode::ObservationFailed.io(error)
    })?;
    result
}

fn read_transcript(reader: &mut WindowsOwnedRuntime, storage: &Path, chat: &StoredChat, conversation_id: u64) -> Result<(Vec<Message>, Vec<ToolSummary>), Failure> {
    let mut stderr = reader.stderr.take().unwrap();
    tokio::task::spawn_blocking(move || io::copy(&mut stderr, &mut io::sink()));
    let run_id = crate::herdr::secure_id().map_err(|_| FailureCode::ObservationFailed.failure())?;
    let mut stdin = reader.stdin.take().unwrap();
    let mut init = serde_json::json!({"chatId":chat.chat_id, "runId":run_id,
        "database":storage.join(DATABASE), "conversationId":chat.anchor_conversation_id.unwrap_or(chat.conversation_id)});
    if chat.anchor_conversation_id.is_some() { init["managerConversationId"] = chat.conversation_id.into(); }
    if conversation_id != chat.conversation_id { init["historyConversationId"] = conversation_id.into(); }
    if chat.runtime_kind == RuntimeKind::Native { init["runtimeKind"] = "native".into(); }
    stdin.write_all(&encode_command(&init).unwrap()).map_err(|error| FailureCode::ObservationFailed.io(error))?;
    drop(stdin);
    let mut stdout = BufReader::new(reader.stdout.take().unwrap());
    let mut line = Vec::new();
    let mut messages = Vec::new();
    let mut tools = Vec::<ToolSummary>::new();
    loop {
        let frame = read_frame(&mut stdout, &mut line)?;
        if frame.chat_id != chat.chat_id || frame.run_id != run_id {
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
