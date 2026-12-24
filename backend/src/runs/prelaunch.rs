use super::*;

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
enum PreparationKind { Prepared }

#[derive(Clone, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub(crate) enum Origin {
    Scheduler,
    Trigger { trigger_id: String },
    Chief { delegation_id: String },
    Child { parent: ParentExecution },
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Preparation<Options = preflight::RunPreflightRequest> {
    kind: PreparationKind,
    origin: Origin,
    pub(super) id: String,
    map: String,
    created_at: u64,
    launch_options: Options,
}

pub(super) fn create_run_directory(access: &crate::files::FileAccess, directory: &std::path::Path) -> Result<(), String> {
    let root = directory.parent().expect("Run storage root");
    for ancestor in root.ancestors() {
        match access.symlink_metadata(ancestor) {
            Ok(metadata) if metadata.is_dir() && !crate::docks::browse::is_link_like(&metadata) => {},
            Ok(_) => return Err(format!("Run 目录不能经过链接或非目录：{}", ancestor.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {},
            Err(e) => return Err(e.to_string()),
        }
    }
    access.create_dir_all(root).map_err(|e| e.to_string())?;
    access.create_dir(directory).map_err(|e| e.to_string())
}

pub(crate) async fn prepare(state: &AppState, map: String, launch_options: preflight::RunPreflightRequest, id: String, origin: Origin) -> Result<Preparation, RunError> {
    let source = preflight::read_source(state, &map).await.map_err(RunError::Preflight)?;
    prepare_copy(state, map, launch_options, id, origin, source.into_bytes()).await.map_err(|message| preparation_error(&message))
}

pub(crate) async fn prepare_copy(state: &AppState, map: String, launch_options: preflight::RunPreflightRequest, id: String, origin: Origin, source: Vec<u8>) -> Result<Preparation, String> {
    let preparation = Preparation {
        kind: PreparationKind::Prepared, origin, id, map, launch_options,
        created_at: SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64,
    };
    let record = serde_json::to_vec_pretty(&preparation).map_err(|cause| cause.to_string())?;
    let path = Runs::paths(state, &preparation.id)[0].clone();
    let directory = path.parent().expect("Run directory").to_path_buf();
    let map_path = Runs::map_path(state, &preparation.id);
    state.runs.files.with_async(&[directory.clone()], move |access| Box::pin(async move {
        self::create_run_directory(access, &directory)?;
        if let Err(cause) = access.create(&map_path, &source).and_then(|()| access.create(&path, &record)) {
            let cleanup = access.remove_dir_all(&directory);
            return Err(match cleanup {
                Ok(()) => cause.to_string(),
                Err(cleanup) => format!("{cause}；无法清理未完成的 Run 目录：{cleanup}"),
            });
        }
        Ok(())
    })).await.map_err(|cause| cause.to_string())??;
    Ok(preparation)
}

async fn read_prepared(state: &AppState, id: &str) -> Result<Preparation<serde_json::Value>, RunError> {
    match state.runs.read_saved(state, id).await {
        Ok(SavedRun::Prepared(preparation)) => Ok(preparation),
        Ok(SavedRun::Execution(_)) => Err(RunError::Conflict(serde_json::json!({
            "code":"run-already-started", "message":"Run 已正式启动，不能再修改或重新启动。"
        }))),
        Err(message) => Err(error(FailureKind::Failed, "run-read-failed", &message)),
    }
}

pub(super) async fn manual_preparation(state: &AppState, id: &str) -> Result<(String, preflight::RunPreflightRequest), RunError> {
    let preparation = read_prepared(state, id).await?;
    if !matches!(preparation.origin, Origin::Scheduler) { return Err(automatic_conflict()); }
    if consumed_durable(state, id) {
        return Err(RunError::Conflict(serde_json::json!({"code":"run-already-started","message":"此预启动副本已提交给 durable manager。"})));
    }
    // History scans can read old preparations. Only a new submission needs current launch options.
    let options = serde_json::from_value(preparation.launch_options).map_err(|error| RunError::PreparedRejected {
        id: preparation.id, failure: preflight::PreflightFailure::one("run-input-invalid", "run-input", error.to_string()),
    })?;
    Ok((preparation.map, options))
}

pub(super) fn consumed_durable(state: &AppState, id: &str) -> bool { durable_marker(state, id).is_file() }

fn durable_marker(state: &AppState, id: &str) -> PathBuf { state.run_directory.join(id).join("durable-launch.json") }

pub(super) async fn consume_durable(state: &AppState, id: &str, launch_id: &str) -> Result<(), RunError> {
    let path = state.run_directory.join(id).join("durable-launch.json");
    let value = serde_json::to_vec(&serde_json::json!({"launchId":launch_id})).expect("serializable launch identity");
    state.runs.files.with(std::slice::from_ref(&path), |files| files.create(&path, &value)).and_then(|result| result)
        .map_err(|e| preparation_error(&e.to_string()))
}


async fn check_current(state: &AppState, preparation: &Preparation) -> Result<launch::Checked, preflight::PreflightFailure> {
    let source = state.runs.read_map_source(&Runs::map_path(state, &preparation.id)).await
        .map_err(|message| preflight::PreflightFailure::unreadable(&preparation.map, message))?;
    launch::inspect(state, &preparation.map, Some(source), &preparation.launch_options, None, &[]).await
}

pub(super) async fn start_trigger(state: &AppState, preparation: Preparation) -> Result<RootLaunch, RunError> {
    let state = state.clone();
    tokio::spawn(async move {
        let id = preparation.id.clone();
        let lock = state.runs.operations.lock().await.entry(id.clone()).or_default().clone();
        let operation = lock.lock().await;
        let checked = check_current(&state, &preparation).await
            .map_err(|failure| RunError::PreparedRejected { id, failure })?;
        let title = checked.manager_title(&crate::agents::new_agent_no());
        let launch::Checked { config, input, .. } = checked;
        let map = preparation.map;
        let dock = preparation.launch_options.dock;
        let task = checked.task;
        let agent_id = crate::agent_host::secure_id()
            .map_err(|cause| super::error(FailureKind::Failed, "console-trigger-id", &cause.to_string()))?;
        let start = crate::pi_durable::SchedulerMap::Native {
            manager: config, map, definition: crate::pi_durable::native::map_definition(checked.run.map, &checked.run.dock_bindings),
            input, quick_title: None,
        };
        drop(operation);
        let receipt = crate::pi_durable::start_map(&state, &agent_id, title, &task, &dock, start).await;
        let outcome = receipt.map(|_| ()).ok_or(map_launch::Error::Unknown {
            effect: crate::agent_host::HarnessStartOutcome::NotStarted,
        });
        Ok(RootLaunch { id: agent_id, outcome })
    }).await.map_err(|cause| error(FailureKind::Failed, "run-start-interrupted", &cause.to_string()))?
}

fn automatic_conflict() -> RunError {
    RunError::Conflict(serde_json::json!({"code":"automatic-run-preparation","message":"此 Run 由自动入口预启动，只能在原入口发起，不能在 Workflow 修改或正式启动。"}))
}

pub(crate) fn preparation_error(message: &str) -> RunError {
    error(FailureKind::Failed, "run-prepare-failed", message)
}
