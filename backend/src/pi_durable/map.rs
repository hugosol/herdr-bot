use super::*;
use serde_json::{Value, json};

pub(super) const PENDING_METADATA: &str = "map-launch.json";

pub(crate) fn native_map_runtime(state: &AppState) -> bool {
    state.pi_durable.config.as_ref().is_some_and(|config| RuntimeKind::selected(Some(Purpose::Manager), config) == RuntimeKind::Native)
}

pub(crate) fn check_map_runtime(state: &AppState) -> Result<(), (&'static str, String)> {
    let runtime = &state.pi_durable;
    let workflow = "durable-workflow-not-configured";
    launch_config(runtime, Some(Purpose::Manager)).map_err(|error| (workflow, error.diagnostic().1))?;
    runtime.check_proxy()?;
    check_cli(&runtime.cli).map_err(|failure| (workflow, failure.message.into()))
}

pub(crate) fn supported_thinking(value: &str) -> bool { Thinking::parse(value).is_some() }

pub(crate) enum SchedulerMap {
    Native { manager: crate::runs::launch::ManagerConfig, map: String, definition: Value, input: crate::runs::launch::DurableInput },
}

pub(super) enum MapStart {
    Native { map: String, definition: Value, request: String, parameters: std::collections::BTreeMap<String, Value>, files: Vec<crate::runs::launch::Binding> },
}

pub(crate) async fn start_map(state: &AppState, id: &str, title: &str, task: &crate::tasks::Task, zone_id: &str, start: SchedulerMap) -> Option<Value> {
    if !native_map_runtime(state) { return None; }
    let runtime = Arc::clone(&state.pi_durable);
    let config = runtime.config.clone()?;
    let SchedulerMap::Native { manager, map, definition, input } = start;
    let start = MapStart::Native { map, definition, request: input.input, parameters: input.parameters, files: input.files };
    let (cwd, model, thinking, instructions) = (manager.cwd, manager.model, Thinking::parse(&manager.thinking)?, Some(manager.prompt));
    let runtime_kind = RuntimeKind::Native;
    let purpose = Some(Purpose::Manager);
    let launch = Launch { zone_id: zone_id.into(), name: title.into(), model, thinking };
    let metadata = Metadata { agent_id: id.to_owned(), conversation_id: 0, anchor_conversation_id: None,
        launch_run_id: None, runtime_kind, cwd, launch,
        source_task_id: Some(task.id.clone()), launch_options: Some(TaskLaunchOptions {
            harness: task.harness, trigger: task.trigger.clone(), quick_title: None, input: None,
            send_initial_message: true,
        }), purpose, instructions };
    let agent = Agent::new(metadata, None, Arc::clone(&state.chief)).ok()?;
    {
        if runtime.agents.lock().unwrap().insert(id.to_owned(), Arc::clone(&agent)).is_some() { unreachable!("unique launch identity"); }
    }
    startup(runtime, agent, config, String::new(), Some(start)).await;
    map_receipt(state, id).await
}

pub(crate) async fn map_receipt(state: &AppState, id: &str) -> Option<Value> {
    if !history::valid_id(id) { return None; }
    let runtime = Arc::clone(&state.pi_durable);
    if let Some(agent) = runtime.get(id).filter(|agent| agent.purpose == Some(Purpose::Manager)) {
        let view = agent.status.borrow();
        if view.conversation_id.is_some() && view.anchor_conversation_id.is_some() {
            return serde_json::to_value(&*view).ok();
        }
    }
    let id = id.to_owned();
    tokio::task::spawn_blocking(move || {
        let config = runtime.config.as_ref()?;
        let storage = config.data_directory.join(&id);
        let metadata = history::load_available(&runtime, &storage, &id).ok()??;
        if metadata.purpose != Some(Purpose::Manager) { return None; }
        Some(json!({"agentId":id,"runId":metadata.launch_run_id?,"conversationId":metadata.conversation_id,
            "name":metadata.launch.name,"zoneId":metadata.launch.zone_id,
            "model":metadata.launch.model,"thinking":metadata.launch.thinking,"status":"released","purpose":Purpose::Manager,"messages":[],"working":false}))
    }).await.ok().flatten()
}

pub(super) fn recover_metadata(runtime: &Runtime, storage: &Path, id: &str) -> Result<(history::StoredAgent, u64), Failure> {
    if !storage.join(DATABASE).is_file() { return Err(FailureCode::StorageIncomplete.failure()); }
    let path = storage.join(PENDING_METADATA);
    let (bytes, modified) = FileStore.with(std::slice::from_ref(&path), |files| -> io::Result<_> {
        Ok((files.read(&path)?, files.metadata(&path)?.modified()?))
    }).and_then(|result| result).map_err(|error| FailureCode::StorageIncomplete.io(error))?;
    let mut metadata: history::StoredAgent = serde_json::from_slice(&bytes).map_err(|_| FailureCode::StorageCorrupt.failure())?;
    if metadata.agent_id != id || metadata.purpose != Some(Purpose::Manager) || !Path::new(&metadata.cwd).is_absolute() {
        return Err(FailureCode::StorageIncomplete.failure());
    }
    history::validate_workflow(&metadata)?;
    let run_id = metadata.launch_run_id.as_deref().ok_or_else(|| FailureCode::StorageIncomplete.failure())?;
    let receipt = read_receipt(runtime, storage, id, run_id, id)?;
    metadata.conversation_id = receipt.conversation_id;
    metadata.anchor_conversation_id = Some(receipt.anchor_conversation_id);
    Ok((metadata, modified.duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64))
}

fn read_receipt(runtime: &Runtime, storage: &Path, id: &str, run_id: &str, launch: &str) -> Result<MapReceipt, Failure> {
    let config = runtime.config.as_ref().ok_or_else(|| FailureCode::StorageIncomplete.failure())?;
    let executable = resolve_node(&config.node).ok_or_else(|| FailureCode::NodeNotFound.failure())?;
    check_cli(&runtime.cli)?;
    let mut reader = WindowsOwnedRuntime::spawn(&executable, storage, &[runtime.cli.as_os_str(), OsStr::new("--map-launch")])
        .map_err(|error| FailureCode::NodeStartFailed.io(error))?;
    let result = (|| {
        let init = json!({"agentId":id,"runId":run_id,"database":storage.join(DATABASE),"launchId":launch,"commandId":1,"runtimeKind":RuntimeKind::Native});
        let bytes = encode_command(&init).map_err(|_| FailureCode::InvalidProtocol.failure())?;
        reader.stdin.take().expect("runtime stdin").write_all(&bytes).map_err(|error| FailureCode::InvalidProtocol.io(error))?;
        let stdout = reader.stdout.take().expect("runtime stdout");
        let frame = read_frame(&mut BufReader::new(stdout), &mut Vec::new())?;
        if frame.agent_id != id || frame.run_id != run_id { return Err(FailureCode::InvalidProtocol.failure()); }
        match frame.event {
            RuntimeEvent::MapLaunchResult { command_id: 1, launch_id, receipt: Some(receipt) } if launch_id == launch && receipt.matches(launch) => Ok(receipt),
            RuntimeEvent::MapLaunchResult { .. } => Err(FailureCode::StorageIncomplete.failure()),
            RuntimeEvent::Error { code } => Err(code.failure()),
            _ => Err(FailureCode::InvalidProtocol.failure()),
        }
    })();
    reader.release(EXIT_TIMEOUT).map_err(|error| FailureCode::ObservationFailed.io(error))?;
    result
}


