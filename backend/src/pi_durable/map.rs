use super::*;
use serde_json::{Value, json};

pub(super) const PENDING_METADATA: &str = "map-launch.json";

pub(crate) fn native_map_runtime(state: &AppState) -> bool {
    state.pi_durable.config.as_ref().is_some_and(|config| RuntimeKind::selected(Some(Purpose::Manager), config) == RuntimeKind::Native)
}

pub(crate) fn check_map_runtime(state: &AppState) -> Result<(), &'static str> {
    let runtime = &state.pi_durable;
    let config = runtime.config.as_ref().ok_or("未配置 pi-durable 运行环境。")?;
    let kind = RuntimeKind::selected(Some(Purpose::Manager), config);
    if kind.module_path(config).is_none_or(|path| !path.is_file()) {
        return Err("未配置可加载的 pi-durable workflow 模块。");
    }
    if !runtime.cli.is_file() { return Err("找不到 pi-durable CLI。"); }
    Ok(())
}

pub(crate) fn supported_thinking(value: &str) -> bool { Thinking::parse(value).is_some() }

pub(crate) enum SchedulerMap {
    Legacy(Value),
    Native { manager: crate::runs::launch::ManagerConfig, map: String, definition: crate::scheduler::maps::WorkflowMap, input: crate::runs::launch::DurableInput },
}

pub(super) enum MapStart {
    Legacy(Value),
    Native { map: String, definition: Value, request: String, parameters: std::collections::BTreeMap<String, Value>, files: Vec<crate::runs::launch::Binding> },
}

pub(crate) async fn start_map(state: &AppState, id: &str, title: &str, task: &crate::tasks::Task, zone_id: &str, start: SchedulerMap) -> Option<Value> {
    let runtime = Arc::clone(&state.pi_durable);
    let config = runtime.config.clone()?;
    let (runtime_kind, cwd, model, thinking, instructions, start) = match start {
        SchedulerMap::Legacy(plan) => {
            let manager = &plan["manager"];
            (RuntimeKind::Legacy, manager["cwd"].as_str()?.to_owned(), manager["model"].as_str()?.to_owned(),
                Thinking::parse(manager["thinking"].as_str()?)?, None, MapStart::Legacy(plan))
        }
        SchedulerMap::Native { manager, map, definition, input } => {
            (RuntimeKind::Native, manager.cwd, manager.model, Thinking::parse(&manager.thinking)?, Some(manager.prompt),
                MapStart::Native { map, definition: native::map_definition(definition), request: input.input, parameters: input.parameters, files: input.files })
        }
    };
    let purpose = Some(Purpose::Manager);
    let launch = Launch { zone_id: zone_id.into(), name: title.into(), model, thinking };
    let metadata = Metadata { chat_id: id.to_owned(), conversation_id: 0, anchor_conversation_id: None,
        launch_run_id: None, workflow_version: runtime_kind.workflow_version(purpose), runtime_kind, cwd, launch,
        source_task_id: Some(task.id.clone()), launch_options: Some(TaskLaunchOptions {
            agent: task.agent, trigger: task.trigger.clone(), chat_name_rule: task.chat_name.clone(), input: None,
        }), purpose, instructions };
    let chat = Chat::new(metadata, None, Arc::clone(&state.chief)).ok()?;
    {
        if runtime.chats.lock().unwrap().insert(id.to_owned(), Arc::clone(&chat)).is_some() { unreachable!("unique launch identity"); }
    }
    let _response = startup(runtime, chat, config, String::new(), Some(start)).await;
    map_receipt(state, id).await
}

pub(crate) async fn map_receipt(state: &AppState, id: &str) -> Option<Value> {
    if !history::valid_id(id) { return None; }
    let runtime = Arc::clone(&state.pi_durable);
    if let Some(chat) = runtime.get(id).filter(|chat| chat.purpose == Some(Purpose::Manager)) {
        let view = chat.status.borrow();
        if view.conversation_id.is_some() && view.anchor_conversation_id.is_some() {
            return serde_json::to_value(&*view).ok();
        }
    }
    let id = id.to_owned();
    tokio::task::spawn_blocking(move || {
        let config = runtime.config.as_ref()?;
        let storage = config.data_directory.join(&id);
        let metadata = history::load_available(&runtime, &storage, &id).ok()?;
        if metadata.purpose != Some(Purpose::Manager) { return None; }
        Some(json!({"chatId":id,"runId":metadata.launch_run_id?,"conversationId":metadata.conversation_id,
            "name":metadata.launch.name,"zoneId":metadata.launch.zone_id,
            "model":metadata.launch.model,"thinking":metadata.launch.thinking,"status":"released","purpose":Purpose::Manager,"messages":[],"working":false}))
    }).await.ok().flatten()
}

pub(super) fn recover_metadata(runtime: &Runtime, storage: &Path, id: &str) -> Result<history::StoredChat, Failure> {
    if !storage.join(DATABASE).is_file() { return Err(FailureCode::StorageIncomplete.failure()); }
    let bytes = std::fs::read(storage.join(PENDING_METADATA)).map_err(|error| FailureCode::StorageIncomplete.io(error))?;
    let mut metadata: history::StoredChat = serde_json::from_slice(&bytes).map_err(|_| FailureCode::StorageCorrupt.failure())?;
    if metadata.chat_id != id || metadata.purpose != Some(Purpose::Manager) || !Path::new(&metadata.cwd).is_absolute() {
        return Err(FailureCode::StorageIncomplete.failure());
    }
    history::validate_workflow(&metadata)?;
    let run_id = metadata.launch_run_id.as_deref().ok_or_else(|| FailureCode::StorageIncomplete.failure())?;
    let receipt = read_receipt(runtime, storage, id, run_id, id, metadata.runtime_kind)?;
    metadata.conversation_id = receipt.conversation_id;
    metadata.anchor_conversation_id = Some(receipt.anchor_conversation_id);
    Ok(metadata)
}

fn read_receipt(runtime: &Runtime, storage: &Path, id: &str, run_id: &str, launch: &str, kind: RuntimeKind) -> Result<MapReceipt, Failure> {
    let config = runtime.config.as_ref().ok_or_else(|| FailureCode::StorageIncomplete.failure())?;
    let executable = resolve_node(&config.node).ok_or_else(|| FailureCode::NodeNotFound.failure())?;
    let mut reader = WindowsOwnedRuntime::spawn(&executable, storage, &[runtime.cli.as_os_str(), OsStr::new("--map-launch")])
        .map_err(|error| FailureCode::NodeStartFailed.io(error))?;
    let result = (|| {
        let mut init = json!({"chatId":id,"runId":run_id,"database":storage.join(DATABASE),"launchId":launch,"commandId":1});
        if kind == RuntimeKind::Native { init["runtimeKind"] = json!(kind); }
        let bytes = encode_command(&init).map_err(|_| FailureCode::InvalidProtocol.failure())?;
        reader.stdin.take().expect("runtime stdin").write_all(&bytes).map_err(|error| FailureCode::InvalidProtocol.io(error))?;
        let stdout = reader.stdout.take().expect("runtime stdout");
        let frame = read_frame(&mut BufReader::new(stdout), &mut Vec::new())?;
        if frame.chat_id != id || frame.run_id != run_id { return Err(FailureCode::InvalidProtocol.failure()); }
        match frame.event {
            RuntimeEvent::MapLaunchResult { command_id: 1, launch_id, receipt: Some(receipt) } if launch_id == launch && receipt.matches(launch, kind) => Ok(receipt),
            RuntimeEvent::MapLaunchResult { .. } => Err(FailureCode::StorageIncomplete.failure()),
            RuntimeEvent::Error { code } => Err(code.failure()),
            _ => Err(FailureCode::InvalidProtocol.failure()),
        }
    })();
    reader.release(EXIT_TIMEOUT).map_err(|error| FailureCode::ObservationFailed.io(error))?;
    result
}

pub(super) async fn read_chat_receipt(state: &AppState, chat: &Chat, launch: &str) -> Option<MapReceipt> {
    let runtime = state.pi_durable.clone();
    let storage = runtime.config.as_ref()?.data_directory.join(&chat.id);
    let (id, run, launch, kind) = (chat.id.clone(), chat.run_id.clone(), launch.to_owned(), chat.runtime_kind);
    tokio::task::spawn_blocking(move || read_receipt(&runtime, &storage, &id, &run, &launch, kind).ok()).await.ok().flatten()
}

impl Chat {
    pub(super) async fn query_map_launch(&self, id: &str) -> Option<MapReceipt> {
        let command_id = self.next_command.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = oneshot::channel();
        self.receipts.lock().unwrap().insert(command_id, sender);
        let result = tokio::time::timeout(INPUT_TIMEOUT, async {
            self.send_frame(json!({"type":"mapLaunch","launchId":id,"commandId":command_id})).await.ok()?;
            let (launch, receipt) = receiver.await.ok()?;
            receipt.filter(|receipt| launch == id && receipt.matches(id, self.runtime_kind))
        }).await.ok().flatten();
        self.receipts.lock().unwrap().remove(&command_id);
        result
    }
}
