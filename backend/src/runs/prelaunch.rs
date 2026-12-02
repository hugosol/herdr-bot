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
    map: String,
    created_at: u64,
    launch_options: preflight::RunPreflightRequest,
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
            parent: match self.origin { Origin::Child { parent } => Some(parent), _ => None },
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
    let mut preparation = read_prepared(state, id).await?;
    if !matches!(preparation.origin, Origin::Scheduler) { return Err(automatic_conflict()); }
    preparation.launch_options = launch_options;
    let failed = |message: &str| error(FailureKind::Failed, "run-prepare-save-failed", message);
    let record = serde_json::to_vec_pretty(&preparation).map_err(|cause| failed(&cause.to_string()))?;
    let path = Runs::paths(state, id)[0].clone();
    state.runs.files.with_async(&[path.clone()], move |access| Box::pin(async move {
        access.replace(&path, &record)
    })).await.and_then(|result| result).map_err(|cause| failed(&cause.to_string()))?;
    Ok(RunOutcome::Value(preparation.view(state)))
}

pub(crate) async fn validate(state: &AppState, id: &str) -> RunResult {
    let preparation = read_prepared(state, id).await?;
    let (checked, _, _) = check_current(state, &preparation, None).await.map_err(RunError::Preflight)?;
    Ok(RunOutcome::Value(serde_json::json!(checked)))
}

pub(super) async fn check_current(state: &AppState, preparation: &Preparation, approved_source: Option<&str>) -> Result<(
    preflight::RunPreflight, crate::tasks::Task, crate::tasks::catalog::ResolvedPreset,
), preflight::PreflightFailure> {
    use crate::tasks::catalog::{ExecutionRole, ExtensionScope};
    let source = state.runs.read_map_source(&Runs::map_path(state, &preparation.id)).await
        .map_err(|message| preflight::PreflightFailure::map("run-map-read-failed", message))?;
    if approved_source.is_some_and(|approved| approved != source) {
        return Err(preflight::PreflightFailure::map("delegation-map-changed", "Run Map 已与获确认的委派定义不同。本次未启动，请重新预览委派。".into()));
    }
    let root = preflight::DefinitionRoot::Copy { source_name: &preparation.map };
    let checked = preflight::check_source(state, root, source, &preparation.launch_options).await?;
    let scope = match preparation.origin {
        Origin::Chief { .. } => ExtensionScope::from(ExecutionRole::Manager).with_chief_report(),
        Origin::Child { .. } => ExecutionRole::NestedManager.into(),
        _ => ExecutionRole::Manager.into(),
    };
    let (task, preset) = preflight::manager_preset(state, &preparation.launch_options.manager_task_id, scope).await?;
    Ok((checked, task, preset))
}

pub(crate) fn manager_preview_context<'a>(state: &'a AppState, id: &'a str, zone: &str, input: &'a MapInput) -> crate::prompts::ManagerContext<'a> {
    crate::prompts::ManagerContext { id, map: Runs::frozen_map_path(state, id), files: Runs::prompt_files(state, id, zone), input }
}

pub(crate) enum AutomaticStart {
    Trigger,
    Chief {
        launch: crate::chief_delegation::Launch,
        approved_source: String,
        task: crate::tasks::Task,
        cwd: String,
        args: Vec<String>,
    },
}

pub(crate) async fn start(state: &AppState, id: String, authority: Option<AutomaticStart>) -> Result<RootLaunch, RunError> {
    let state = state.clone();
    // Own the transition and launch together even when the HTTP caller disconnects.
    tokio::spawn(async move {
        let lock = state.runs.operations.lock().await.entry(id.clone()).or_default().clone();
        let operation = lock.lock().await;
        let preparation = read_prepared(&state, &id).await?;
        let approved_source = match (&preparation.origin, &authority) {
            (Origin::Scheduler, None) | (Origin::Trigger { .. }, Some(AutomaticStart::Trigger)) => None,
            (Origin::Chief { delegation_id }, Some(AutomaticStart::Chief { launch, approved_source, .. })) if delegation_id == &launch.id => Some(approved_source.as_str()),
            _ => return Err(automatic_conflict()),
        };
        let admission = async {
            let (checked, task, preset) = check_current(&state, &preparation, approved_source).await
                .map_err(|failure| RunError::PreparedRejected { id: id.clone(), failure })?;
            if let Some(AutomaticStart::Chief { task: approved, cwd, args, .. }) = &authority
                && (approved != &task || cwd != &checked.zone_bindings[&preparation.launch_options.zone]
                    || *args != crate::chats::agent_launch_args(&preset.env, Some(&preset.trigger)))
            {
                let failure = preflight::PreflightFailure::map("delegation-launch-changed", "管理者 Task、zone 或发起配置已变化；本次未启动，请重新预览委派。".into());
                return Err(RunError::PreparedRejected { id: id.clone(), failure });
            }
            let (run, source) = preparation.into_execution(checked);
            freeze(&state, &run, source).await.map_err(|message| error(FailureKind::Failed, "run-freeze-failed", &message))?;
            Ok::<_, RunError>((run, task, preset))
        }.await;
        let delegation = match authority { Some(AutomaticStart::Chief { launch, .. }) => Some(launch), _ => None };
        let (run, task, preset) = match admission {
            Ok(admitted) => admitted,
            Err(error) => {
                if let Some(launch) = delegation {
                    let (code, message) = match &error {
                        RunError::PreparedRejected { failure, .. } => ("run-preflight-rejected", failure.message()),
                        RunError::Failed(value) => ("run-freeze-failed", value["message"].as_str().expect("freeze error message").to_owned()),
                        _ => unreachable!("only admission or record persistence can fail here"),
                    };
                    launch.fail_before_run(code, &message).map_err(|cause|
                        super::error(FailureKind::Failed, "delegation-save-failed", &format!("{message}；委派失败状态无法保存：{cause}")))?;
                }
                return Err(error);
            }
        };
        state.runs.active.lock().await.insert(id, None);
        drop(operation);
        Ok(run_root(&state, run, task, preset, delegation).await)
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
