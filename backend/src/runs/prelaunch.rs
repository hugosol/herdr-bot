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
pub(crate) struct Preparation {
    kind: PreparationKind,
    origin: Origin,
    pub(super) id: String,
    pub(super) map: String,
    created_at: u64,
    pub(super) launch_options: preflight::RunPreflightRequest,
}

impl Preparation {
    pub(crate) fn view(&self, state: &AppState) -> serde_json::Value {
        serde_json::json!({"id":self.id,"kind":"prepared","managed":false,"preparation":{
            "id":self.id,"map":self.map,"createdAt":self.created_at,
            "mapPath":Runs::map_path(state, &self.id),"launchOptions":self.launch_options,
            "mode":if matches!(self.origin, Origin::Scheduler) { "manual" } else { "automatic" }, "origin":self.origin,
        }})
    }

    pub(super) fn into_execution(self, checked: preflight::RunPreflight) -> (Run, String) {
        let input = &self.launch_options;
        let run = Run {
            id: self.id, map: self.map, created_at: self.created_at,
            name: Some(checked.naming.manager_title()), naming: Some(checked.naming),
            manager_task_id: input.manager_task_id.clone(), manager_zone_id: Some(input.zone.clone()),
            parent: match &self.origin { Origin::Child { parent } => Some(parent.clone()), _ => None },
            origin: self.origin,
            zone: checked.zone_bindings[&input.zone].clone(), zone_bindings: checked.zone_bindings,
            workspace_name: checked.workspace_name,
            map_input: MapInput { run_input: input.user_input.clone(), files: input.file_inputs.clone() },
            launch_options: Some(self.launch_options), map_output: MapOutput::default(), inputs_ready: false,
            manager: None, status: "running".into(), finished: None,
            nodes: checked.map.nodes.into_keys().map(|id| (id, NodeState {
                status: "pending".into(), execution: None, failure: None, completion: None,
                auto_close_failure: None, previous_executions: Vec::new(),
            })).collect(),
        };
        (run, checked.map_source)
    }
}

pub(crate) async fn prepare(state: &AppState, map: String, launch_options: preflight::RunPreflightRequest, id: String, origin: Origin) -> Result<Preparation, RunError> {
    let source = preflight::read_source(state, &map).await.map_err(RunError::Preflight)?;
    prepare_copy(state, map, launch_options, id, origin, source).await.map_err(|message| preparation_error(&message))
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
        startup::create_run_directory(access, &directory)?;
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

async fn read_prepared(state: &AppState, id: &str) -> Result<Preparation, RunError> {
    match state.runs.read_saved(state, id).await {
        Ok(SavedRun::Prepared(preparation)) => Ok(preparation),
        Ok(SavedRun::Execution(_)) => Err(RunError::Conflict(serde_json::json!({
            "code":"run-already-started", "message":"Run 已正式启动，不能再修改或重新启动。"
        }))),
        Err(message) => Err(error(FailureKind::Failed, "run-read-failed", &message)),
    }
}

pub(crate) async fn save_options(state: &AppState, id: &str, launch_options: preflight::RunPreflightRequest) -> RunResult {
    let lock = state.runs.operations.lock().await.entry(id.to_owned()).or_default().clone();
    let _operation = lock.lock().await;
    let mut preparation = manual_preparation(state, id).await?;
    preparation.launch_options = launch_options;
    let failed = |message: &str| error(FailureKind::Failed, "run-prepare-save-failed", message);
    let record = serde_json::to_vec_pretty(&preparation).map_err(|cause| failed(&cause.to_string()))?;
    let path = Runs::paths(state, id)[0].clone();
    state.runs.files.with_async(&[path.clone()], move |access| Box::pin(async move {
        access.replace(&path, &record)
    })).await.and_then(|result| result).map_err(|cause| failed(&cause.to_string()))?;
    Ok(RunOutcome::Value(preparation.view(state)))
}

pub(super) async fn manual_preparation(state: &AppState, id: &str) -> Result<Preparation, RunError> {
    let preparation = read_prepared(state, id).await?;
    if !matches!(preparation.origin, Origin::Scheduler) { return Err(automatic_conflict()); }
    if consumed_durable(state, id) {
        return Err(RunError::Conflict(serde_json::json!({"code":"run-already-started","message":"此预启动副本已提交给 durable manager。"})));
    }
    Ok(preparation)
}

pub(super) fn consumed_durable(state: &AppState, id: &str) -> bool { durable_marker(state, id).is_file() }

fn durable_marker(state: &AppState, id: &str) -> PathBuf { state.run_directory.join(id).join("durable-launch.json") }

pub(super) async fn consume_durable(state: &AppState, id: &str, launch_id: &str) -> Result<(), RunError> {
    let path = state.run_directory.join(id).join("durable-launch.json");
    let value = serde_json::to_vec(&serde_json::json!({"launchId":launch_id})).expect("serializable launch identity");
    state.runs.files.with(std::slice::from_ref(&path), |files| files.create(&path, &value)).and_then(|result| result)
        .map_err(|e| preparation_error(&e.to_string()))
}

pub(crate) async fn validate(state: &AppState, id: &str) -> RunResult {
    let preparation = manual_preparation(state, id).await?;
    let checked = check_current(state, &preparation, launch::Scope::Scheduler).await
        .map_err(|failure| RunError::PreparedRejected { id: id.to_owned(), failure })?;
    Ok(RunOutcome::Value(serde_json::json!(checked.run)))
}

pub(super) async fn check_current(state: &AppState, preparation: &Preparation, scope: launch::Scope) -> Result<launch::Checked, preflight::PreflightFailure> {
    let source = state.runs.read_map_source(&Runs::map_path(state, &preparation.id)).await
        .map_err(|message| preflight::PreflightFailure::map("run-map-read-failed", message))?;
    launch::inspect(state, &preparation.map, Some(source), &preparation.launch_options, scope, None, &[]).await
}

pub(crate) fn manager_preview_context<'a>(state: &'a AppState, id: &'a str, zone: &str, input: &'a MapInput) -> crate::prompts::ManagerContext<'a> {
    crate::prompts::ManagerContext { id, map: Runs::frozen_map_path(state, id), files: Runs::prompt_files(state, id, zone), input }
}

pub(super) async fn commit_native(
    state: &AppState, preparation: Preparation, checked: preflight::RunPreflight, task: crate::tasks::Task,
    preset: crate::tasks::catalog::ResolvedPreset, delegation: Option<crate::chief_delegation::Launch>,
    operation: tokio::sync::MutexGuard<'_, ()>,
) -> Result<RootLaunch, RunError> {
    let (run, source) = preparation.into_execution(checked);
    if let Err(message) = freeze(state, &run, source).await {
        if let Some(launch) = delegation {
            launch.fail_before_run("run-freeze-failed", &message).map_err(|cause|
                error(FailureKind::Failed, "delegation-save-failed", &format!("{message}；委派失败状态无法保存：{cause}")))?;
        }
        return Err(error(FailureKind::Failed, "run-freeze-failed", &message));
    }
    state.runs.active.lock().await.insert(run.id.clone(), None);
    drop(operation);
    Ok(run_root(state, run, task, preset, delegation).await)
}

pub(crate) async fn commit_chief(
    state: &AppState, preparation: Preparation, checked: launch::Checked, delegation: crate::chief_delegation::Launch,
) -> Result<RootLaunch, RunError> {
    let state = state.clone();
    tokio::spawn(async move {
        let lock = state.runs.operations.lock().await.entry(preparation.id.clone()).or_default().clone();
        let operation = lock.lock().await;
        let launch::Manager::Native(preset) = checked.manager else { unreachable!("native chief scope") };
        commit_native(&state, preparation, checked.run, checked.task, preset, Some(delegation), operation).await
    }).await.map_err(|cause| error(FailureKind::Failed, "run-start-interrupted", &cause.to_string()))?
}

pub(super) async fn start_trigger(state: &AppState, preparation: Preparation) -> Result<RootLaunch, RunError> {
    let state = state.clone();
    tokio::spawn(async move {
        let id = preparation.id.clone();
        let lock = state.runs.operations.lock().await.entry(id.clone()).or_default().clone();
        let operation = lock.lock().await;
        let checked = check_current(&state, &preparation, launch::Scope::Trigger).await
            .map_err(|failure| RunError::PreparedRejected { id: id.clone(), failure })?;
        match checked.manager {
            launch::Manager::Native(preset) => commit_native(&state, preparation, checked.run, checked.task, preset, None, operation).await,
            launch::Manager::Durable { config, input } => {
                let title = checked.run.naming.manager_title();
                let map = preparation.map.clone();
                let zone = preparation.launch_options.zone.clone();
                let task = checked.task;
                let chat_id = crate::herdr::secure_id()
                    .map_err(|cause| super::error(FailureKind::Failed, "durable-trigger-id", &cause.to_string()))?;
                let start = if crate::pi_durable::native_map_runtime(&state) {
                    crate::pi_durable::SchedulerMap::Native { manager: config, map: map.clone(), definition: checked.run.map, input }
                } else {
                    let plan = crate::pi_durable::workflow::scheduler_plan(&state, &chat_id, &map, checked.run.map, &zone, config, input)
                        .map_err(|failure| super::error(FailureKind::Failed, failure.code, &failure.message))?;
                    crate::pi_durable::SchedulerMap::Legacy(plan)
                };
                drop(operation);
                let receipt = crate::pi_durable::start_map(&state, &chat_id, &title, &task, &zone, start).await;
                let outcome = receipt.map(|_| ()).ok_or(map_launch::Error::Unknown {
                    effect: crate::herdr::AgentLaunchEffect::NotStarted,
                    cause: map_launch::Cause::Internal("durable trigger start failed".into()),
                });
                Ok(RootLaunch { id: chat_id, outcome })
            }
        }
    }).await.map_err(|cause| error(FailureKind::Failed, "run-start-interrupted", &cause.to_string()))?
}

pub(super) async fn freeze(state: &AppState, run: &Run, source: String) -> Result<(), String> {
    let paths = Runs::paths(state, &run.id);
    let directory = paths[0].parent().expect("Run directory").to_path_buf();
    let frozen = run.definition_path(state);
    let record = serde_json::to_vec_pretty(run).map_err(|e| e.to_string())?;
    state.runs.files.with_async(&[directory], move |access| Box::pin(async move {
        // run.json is the only handoff. Leftover files from a failed handoff are
        // still uncommitted and are replaced only while the Run is prepared.
        access.replace(&frozen, source.as_bytes())?;
        access.replace(&paths[1], b"")?;
        access.replace(&paths[2], b"")?;
        access.replace(&paths[0], &record)
    })).await.and_then(|result| result).map_err(|cause| cause.to_string())
}

fn automatic_conflict() -> RunError {
    RunError::Conflict(serde_json::json!({"code":"automatic-run-preparation","message":"此 Run 由自动入口预启动，只能在原入口发起，不能在 Workflow 修改或正式启动。"}))
}

pub(crate) fn preparation_error(message: &str) -> RunError {
    error(FailureKind::Failed, "run-prepare-failed", message)
}
