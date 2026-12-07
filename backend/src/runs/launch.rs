//! Approval binds one invocation, not the future definitions its nodes reference.
use super::{preflight::{self, DefinitionRoot, PreflightFailure, RunPreflight, RunPreflightRequest}, prelaunch, *};
use crate::{scheduler::maps::{MapParameterFormat, OutputRule, ResolvedFile, WorkflowMap}, tasks::{Agent, Task, catalog::{ExecutionRole, ResolvedPreset}}};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub(crate) const PREVIEW_MS: u64 = 120_000;

#[derive(Clone, Copy)]
pub(crate) enum Scope { Scheduler, ChiefNative, ChiefDurable, ParentNative, ParentDurable, Trigger }

#[derive(Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ManagerConfig {
    pub(crate) cwd: String,
    pub(crate) model: String,
    pub(crate) thinking: String,
    pub(crate) prompt: String,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct DurableInput {
    pub(crate) input: String,
    #[serde(default)]
    pub(crate) parameters: BTreeMap<String, Value>,
    #[serde(default)]
    pub(crate) files: Vec<Binding>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Binding {
    pub(crate) id: String,
    pub(crate) path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) zone_id: Option<String>,
}
impl Binding {
    pub(crate) fn resolved(&self) -> ResolvedFile { ResolvedFile { id: self.id.clone(), path: self.path.clone() } }
}

pub(crate) enum Manager {
    Native(ResolvedPreset),
    Durable { config: ManagerConfig, input: DurableInput },
}

pub(crate) struct Checked {
    pub(crate) run: RunPreflight,
    pub(crate) task: Task,
    pub(crate) manager: Manager,
    pub(crate) parameters: BTreeMap<String, Value>,
}

fn issue(code: &'static str, target: &'static str, message: impl ToString) -> PreflightFailure {
    PreflightFailure::one(code, target, message.to_string())
}

fn unsupported_native_run_input() -> PreflightFailure {
    issue("native-run-input-unsupported", "run-input", "原生 durable Map 不支持 Run 文件输入。")
}

pub(crate) fn native_map_inputs(map: &WorkflowMap) -> Result<(), PreflightFailure> {
    if map.input_files().iter().any(|file| file.required)
        || map.nodes.values().any(|node| node.0.input_rule.iter().any(|rule| matches!(rule, crate::scheduler::maps::InputRule::Run { .. }))) {
        return Err(unsupported_native_run_input());
    }
    Ok(())
}

fn native_named_map_inputs(map: &WorkflowMap, named: Option<&DurableInput>) -> Result<(), PreflightFailure> {
    if map.input_files().iter().any(|file| file.required && file.parameters.is_none())
        || map.nodes.values().any(|node| node.0.input_rule.iter().any(|rule| matches!(
            rule, crate::scheduler::maps::InputRule::Run { run_file_ref, .. } if map.parameter_format(run_file_ref).is_none()))) {
        return Err(unsupported_native_run_input());
    }
    if let Some(named) = named {
        let missing = map.input_files().iter()
            .filter(|file| file.required && file.parameters.is_some() && !named.parameters.contains_key(&file.id))
            .map(|file| file.id.clone())
            .collect::<Vec<_>>();
        if !missing.is_empty() {
            return Err(issue("needs-input", "run-input", format!("缺少 Map 参数：{}。", missing.join("、"))));
        }
    }
    Ok(())
}

pub(crate) async fn source(state: &AppState, map: &str) -> Result<String, PreflightFailure> {
    String::from_utf8(preflight::read_source(state, map).await?).map_err(|error| issue("map-read-failed", "map", error))
}

pub(crate) async fn inspect(
    state: &AppState, map: &str, copy: Option<String>, options: &RunPreflightRequest,
    scope: Scope, named: Option<DurableInput>, output: &[OutputRule],
) -> Result<Checked, PreflightFailure> {
    let task = state.tasks.get(&options.manager_task_id).await.map_err(|e| issue(e.code(), "manager", e.message()))?;
    let durable = task.agent == Agent::PiDurable;
    let compatible = match scope {
        Scope::Scheduler => true,
        Scope::ChiefNative | Scope::ParentNative | Scope::Trigger => !durable,
        Scope::ChiefDurable | Scope::ParentDurable => durable,
    };
    if !compatible {
        return Err(issue("manager-runtime-incompatible", "manager", format!("此发起入口不能使用 {} manager Task。", task.agent.label())));
    }
    let (root, source) = match copy {
        Some(source) => (DefinitionRoot::Copy { source_name: map }, source),
        None => (DefinitionRoot::Shared(map), source(state, map).await?),
    };
    let native_invocation = durable && matches!(scope, Scope::Scheduler | Scope::ChiefDurable) && crate::pi_durable::native_map_runtime(state);
    let native_scheduler = native_invocation && matches!(scope, Scope::Scheduler);
    if native_invocation && !native_scheduler && (!options.file_inputs.is_empty() || options.github_exploration.is_some()) {
        return Err(unsupported_native_run_input());
    }
    let run = preflight::check_source(state, root, source, options, durable).await?;
    if native_scheduler {
        use crate::scheduler::maps::InputRule;
        let map = &run.map;
        if map.input_files().iter().any(|file| file.required && file.parameters.is_none())
            || options.file_inputs.iter().any(|file| map.parameter_format(&file.id).is_none())
            || options.github_exploration.is_some() && !matches!(map.parameter_format(preflight::GitHubExploration::CLONE), Some(MapParameterFormat::Json))
            || map.nodes.values().any(|node| node.0.input_rule.iter().any(|rule|
                matches!(rule, InputRule::Run { run_file_ref, .. } if map.parameter_format(run_file_ref).is_none()))) {
            return Err(unsupported_native_run_input());
        }
    } else if native_invocation { native_named_map_inputs(&run.map, named.as_ref())?; }
    validate_output(&run.map, output)?;
    let parameters = match &named {
        Some(_) => BTreeMap::new(),
        None => parameters_from_files(&run.map, &options.file_inputs)?,
    };
    let manager = if durable {
        crate::pi_durable::check_map_runtime(state).map_err(|message| issue("durable-workflow-not-configured", "manager", message))?;
        let mut input = named.unwrap_or_else(|| DurableInput {
            input: options.user_input.clone(), parameters: parameters.clone(),
            files: options.file_inputs.iter().filter(|file| !parameters.contains_key(&file.id))
                .map(|file| Binding { id: file.id.clone(), path: file.path.clone(), zone_id: None }).collect(),
        });
        if let Some(github) = &options.github_exploration {
            input.parameters.insert(preflight::GitHubExploration::CLONE.into(), json!({
                "github_url": github.github_url,
                "parent_directory": github.parent_directory,
            }));
        }
        validate_input(&run.map, &input)?;
        for file in run.map.input_files() {
            let Some(schema) = &file.schema else { continue };
            let Some(value) = input.parameters.get(&file.id) else { continue };
            let issues = crate::scheduler::maps::validate_parameter_value(schema, value);
            if !issues.is_empty() {
                let missing = issues.iter()
                    .filter(|issue| issue.kind == crate::scheduler::maps::MapParameterIssueKind::Missing)
                    .map(|issue| issue.path.clone())
                    .collect::<Vec<_>>();
                if !missing.is_empty() {
                    return Err(issue("needs-input", "run-input", format!("参数 {} 缺少必填字段：{}。", file.id, missing.join("、"))));
                }
                let detail = issues.iter().map(|issue| if issue.path.is_empty() {
                    issue.message.clone()
                } else {
                    format!("{}：{}", issue.path, issue.message)
                }).collect::<Vec<_>>().join("；");
                return Err(issue("run-parameter-invalid", "run-input", format!("参数 {} 无效：{}", file.id, detail)));
            }
        }
        if native_scheduler && let Some(clone) = input.parameters.get(preflight::GitHubExploration::CLONE)
            && !clone.as_object().is_some_and(|fields| fields.len() == 2
                && preflight::GitHubExploration::FIELDS.iter().all(|key|
                    fields.get(*key).and_then(Value::as_str).is_some_and(|text| !text.trim().is_empty()))) {
            return Err(issue("run-parameter-invalid", "run-input", "clone_request 必须包含非空 github_url 和 parent_directory，且不接受其他字段。"));
        }
        let config = durable_manager(state, &task, run.zone_bindings[&options.zone].clone())?;
        Manager::Durable { config, input }
    } else {
        let scope = match scope {
            Scope::ChiefNative => crate::tasks::catalog::ExtensionScope::from(ExecutionRole::Manager).with_chief_report(),
            Scope::ParentNative => ExecutionRole::NestedManager.into(),
            _ => ExecutionRole::Manager.into(),
        };
        Manager::Native(preflight::native_preset(state, &task, scope)?)
    };
    Ok(Checked { run, task, manager, parameters })
}

pub(crate) fn durable_manager(state: &AppState, task: &Task, cwd: String) -> Result<ManagerConfig, PreflightFailure> {
    if task.env.suite.is_some() || task.trigger.skill.is_some() {
        return Err(issue("durable-options-unsupported", "manager", "durable manager 不支持 Suite 或初始 Skill。"));
    }
    let trigger = state.tasks.catalog().and_then(|catalog| catalog.resolve_trigger(task)).map_err(|e| issue(e.code(), "manager", e.message()))?;
    let model = trigger.provider_model.ok_or_else(|| issue("invalid-model", "manager", "durable manager 必须选择明确的模型。"))?;
    let thinking = trigger.thinking.unwrap_or_else(|| "off".into());
    if !crate::pi_durable::supported_thinking(&thinking) {
        return Err(issue("unsupported-durable-thinking", "manager", "durable manager 不支持该思考级别。"));
    }
    let prompt = state.prompts.task(&task.trigger.prompt, None, "", &[]).map_err(|e| issue("prompt-dictionary-invalid", "manager", e))?;
    Ok(ManagerConfig { cwd, model, thinking, prompt })
}

fn parameters_from_files(map: &WorkflowMap, bindings: &[ResolvedFile]) -> Result<BTreeMap<String, Value>, PreflightFailure> {
    let mut parameters = BTreeMap::new();
    for binding in bindings {
        let Some(format) = map.parameter_format(&binding.id) else { continue; };
        let invalid = |message: String| issue("run-parameter-invalid", "run-input", format!("{}: {message}", binding.id));
        let bytes = std::fs::read(&binding.path).map_err(|e| invalid(e.to_string()))?;
        let value = match format {
            MapParameterFormat::Json => serde_json::from_slice(&bytes).map_err(|e| invalid(e.to_string()))?,
            MapParameterFormat::Text => Value::String(String::from_utf8(bytes).map_err(|e| invalid(e.to_string()))?),
        };
        parameters.insert(binding.id.clone(), value);
    }
    Ok(parameters)
}

fn validate_input(map: &WorkflowMap, input: &DurableInput) -> Result<(), PreflightFailure> {
    let declared = map.input_files();
    for file in declared {
        let parameter = input.parameters.get(&file.id);
        let path = input.files.iter().any(|entry| entry.id == file.id);
        let valid = match file.parameters {
            Some(MapParameterFormat::Json) => (parameter.is_some() || !file.required) && !path,
            Some(MapParameterFormat::Text) => parameter.map_or(!file.required, Value::is_string) && !path,
            None => (!file.required || path) && parameter.is_none(),
        };
        if !valid { return Err(issue("run-input-invalid", "run-input", format!("无效或缺少 Map 输入 {}。", file.id))); }
    }
    let mut used = std::collections::BTreeSet::new();
    for id in input.parameters.keys().chain(input.files.iter().map(|f| &f.id)) {
        if !used.insert(id) || !declared.iter().any(|file| &file.id == id) {
            return Err(issue("run-input-undeclared", "run-input", format!("Map 输入 {id} 未声明或重复。")));
        }
    }
    Ok(())
}

fn validate_output(map: &WorkflowMap, output: &[OutputRule]) -> Result<(), PreflightFailure> {
    let mut used = std::collections::BTreeSet::new();
    for rule in output {
        if !used.insert(&rule.id) || !map.map_output_rule.as_ref().is_some_and(|declared| declared.files.iter().any(|f| f.id == rule.id)) {
            return Err(issue("undeclared-output", "map", format!("Map 输出 {} 未声明或重复。", rule.id)));
        }
    }
    Ok(())
}

impl Checked {
    pub(crate) fn evidence(&self, options: &RunPreflightRequest) -> Value {
        let manager = match &self.manager {
            Manager::Native(preset) => json!({"agent":self.task.agent,"args":crate::chats::agent_launch_args(&preset.env, Some(&preset.trigger))}),
            Manager::Durable { config, input } => json!({"agent":self.task.agent,"config":config,"input":input}),
        };
        json!({"manager":manager,"task":self.task,"zone":self.run.zone_bindings[&options.zone],"options":options,
            "parameters":self.parameters,"map":self.run.map,"source":self.run.map_source})
    }

    pub(crate) fn display(&self, options: &RunPreflightRequest, map: &str, output: &[OutputRule]) -> Value {
        let (request, parameters): (Value, &BTreeMap<String, Value>) = match &self.manager {
            Manager::Native(_) => (json!(options.file_inputs), &self.parameters),
            Manager::Durable { input, .. } => (json!(input.files), &input.parameters),
        };
        json!({"map":map,"mapTitle":self.run.map.title,"managerTaskId":self.task.id,"manager":self.task.name,"agent":self.task.agent,
            "zoneId":options.zone,"cwd":self.run.zone_bindings[&options.zone],"businessInput":options.user_input,
            "parameters":parameters,"materials":request,"githubExploration":options.github_exploration,"outputRequirements":output,
            "mapOutputs":self.run.map.map_output_rule})
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Selection { Shared { map: String, options: RunPreflightRequest }, Prepared { run_id: String } }

#[derive(Deserialize, Serialize)]
#[serde(tag = "stage", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Receipt {
    Preview { selection: Selection, digest: String, epoch: String, deadline: u64 },
    Submitted { target: Target, run_id: String },
    Accepted { result: Value },
    Rejected { rejection: Rejection, payload: Value },
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
enum Rejection { Invalid, Conflict, Failed }
impl Rejection {
    fn error(self, payload: Value) -> RunError {
        match self { Self::Invalid => RunError::Invalid(payload), Self::Conflict => RunError::Conflict(payload), Self::Failed => RunError::Failed(payload) }
    }
}

fn record_rejection(state: &AppState, id: &str, error: RunError) -> RunError {
    let (rejection, payload) = match error {
        RunError::Preflight(failure) => (Rejection::Invalid, failure.into_payload()),
        RunError::PreparedRejected { id, failure } => {
            let mut payload = failure.into_payload();
            payload["runId"] = id.into();
            (Rejection::Invalid, payload)
        }
        RunError::Conflict(payload) => (Rejection::Conflict, payload),
        RunError::Invalid(payload) => (Rejection::Invalid, payload),
        RunError::Failed(payload) => (Rejection::Failed, payload),
        other => return other,
    };
    let receipt = Receipt::Rejected { rejection, payload };
    if let Err(error) = save(state, id, &receipt) { return error; }
    let Receipt::Rejected { rejection, payload } = receipt else { unreachable!() };
    rejection.error(payload)
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
enum Target { Native, Durable }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Preview { preview_id: String, title: String, message: String, expires_at: u64 }

pub(crate) fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64 }
fn epoch(state: &AppState) -> &(String, tokio::time::Instant) {
    state.runs.launch_epoch.get_or_init(|| (crate::chats::new_creation_id(), tokio::time::Instant::now()))
}
fn journal(state: &AppState, id: &str) -> PathBuf {
    let mut directory = state.run_directory.as_os_str().to_os_string();
    directory.push(".launches");
    PathBuf::from(directory).join(format!("{id}.json"))
}
fn journal_error(e: impl ToString) -> RunError { error(FailureKind::Failed, "launch-storage", &e.to_string()) }
fn missing() -> RunError { RunError::Conflict(json!({"code":"launch-preview-missing","message":"发起预览不存在或已停用。"})) }
fn unknown(id: &str) -> RunError { RunError::Conflict(json!({"code":"launch-unknown","previewId":id,"message":"尚未确认本次发起是否已接纳。只能查询同一次发起。"})) }
fn pending(id: &str) -> RunError { RunError::Conflict(json!({"code":"launch-pending","previewId":id,"message":"本次发起尚未接纳。"})) }
fn expired(id: &str) -> RunError { RunError::Conflict(json!({"code":"launch-preview-expired","previewId":id,"message":"发起预览已过期，请重新预览。"})) }

fn save(state: &AppState, id: &str, record: &Receipt) -> Result<(), RunError> {
    let path = journal(state, id);
    let bytes = serde_json::to_vec(record).map_err(journal_error)?;
    state.runs.files.with(std::slice::from_ref(&path), |files| {
        files.create_dir_all(path.parent().expect("launch journal parent"))?;
        files.replace(&path, &bytes)
    }).and_then(|result| result).map_err(journal_error)
}

fn load(state: &AppState, id: &str) -> Result<Receipt, RunError> {
    if !valid_preview_id(id) { return Err(missing()); }
    let path = journal(state, id);
    let bytes = state.runs.files.with(std::slice::from_ref(&path), |files| files.read(&path)).and_then(|result| result)
        .map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { missing() } else { journal_error(e) })?;
    serde_json::from_slice(&bytes).map_err(journal_error)
}

fn valid_preview_id(id: &str) -> bool { id.len() == 32 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) }
fn digest(checked: &Checked, options: &RunPreflightRequest) -> String {
    format!("{:x}", Sha256::digest(serde_json::to_vec(&checked.evidence(options)).expect("serializable approval")))
}

async fn selection(state: &AppState, submitted: &Selection) -> Result<(String, RunPreflightRequest, Checked), RunError> {
    let (map, options, copy) = match submitted {
        Selection::Shared { map, options } => (map.clone(), options.clone(), None),
        Selection::Prepared { run_id } => {
            let prepared = prelaunch::manual_preparation(state, run_id).await?;
            let path = Runs::map_path(state, run_id);
            let source = state.runs.read_map_source(&path).await.map_err(|message| RunError::Preflight(issue("map-read-failed", "map", message)))?;
            (prepared.map, prepared.launch_options, Some(source))
        }
    };
    let checked = inspect(state, &map, copy, &options, Scope::Scheduler, None, &[]).await.map_err(|failure| match submitted {
        Selection::Shared { .. } => RunError::Preflight(failure),
        Selection::Prepared { run_id } => RunError::PreparedRejected { id: run_id.clone(), failure },
    })?;
    Ok((map, options, checked))
}

async fn preview(state: &AppState, submitted: Selection) -> Result<Preview, RunError> {
    let (map, options, checked) = selection(state, &submitted).await?;
    let preview_id = crate::herdr::secure_id().map_err(journal_error)?;
    let expires_at = now() + PREVIEW_MS;
    let title = checked.run.naming.manager_title();
    let message = serde_json::to_string_pretty(&checked.display(&options, &map, &[])).expect("serializable preview");
    let (boot_id, started) = epoch(state);
    let deadline = started.elapsed().as_millis() as u64 + PREVIEW_MS;
    save(state, &preview_id, &Receipt::Preview { selection: submitted, digest: digest(&checked, &options), epoch: boot_id.clone(), deadline })?;
    Ok(Preview { preview_id, title, message, expires_at })
}

pub(crate) async fn preview_shared(state: &AppState, map: String, options: RunPreflightRequest) -> Result<Preview, RunError> {
    preview(state, Selection::Shared { map, options }).await
}
pub(crate) async fn preview_prepared(state: &AppState, run_id: String) -> Result<Preview, RunError> {
    preview(state, Selection::Prepared { run_id }).await
}

async fn outcome(state: &AppState, id: &str, record: Receipt) -> Result<Value, RunError> {
    match record {
        Receipt::Preview { epoch: preview_boot, deadline, .. } => {
            let (boot_id, started) = epoch(state);
            Err(if &preview_boot == boot_id && deadline > started.elapsed().as_millis() as u64 { pending(id) } else { expired(id) })
        }
        Receipt::Accepted { result } => Ok(result),
        Receipt::Rejected { rejection, payload } => Err(rejection.error(payload)),
        Receipt::Submitted { target: Target::Native, run_id } => {
            if matches!(state.runs.read_saved(state, &run_id).await, Ok(SavedRun::Execution(_))) { Ok(json!({"kind":"native","runId":run_id})) }
            else { Err(unknown(id)) }
        }
        Receipt::Submitted { target: Target::Durable, .. } => crate::pi_durable::map_receipt(state, id).await
            .map(|chat| json!({"kind":"durable","chat":chat})).ok_or_else(|| unknown(id)),
    }
}

pub(crate) async fn receipt(state: &AppState, id: &str) -> Result<Value, RunError> {
    outcome(state, id, load(state, id)?).await
}

pub(crate) async fn commit(state: AppState, id: String, approved: bool) -> Result<Value, RunError> {
    if !valid_preview_id(&id) { return Err(missing()); }
    tokio::spawn(async move {
        let lock = state.runs.operations.lock().await.entry(format!("preview:{id}")).or_default().clone();
        let _operation = lock.lock().await;
        let record = load(&state, &id)?;
        let Receipt::Preview { selection: submitted, digest: approved_digest, epoch: preview_boot, deadline } = record else {
            return outcome(&state, &id, record).await;
        };
        let (boot_id, started) = epoch(&state);
        if &preview_boot != boot_id || deadline <= started.elapsed().as_millis() as u64 {
            return Err(expired(&id));
        }
        if !approved {
            let payload = json!({"code":"launch-not-approved","previewId":id,"message":"本次发起已拒绝；重新发起需要新预览。"});
            return Err(record_rejection(&state, &id, RunError::Conflict(payload)));
        }
        let run_id = match &submitted { Selection::Shared { .. } => id.clone(), Selection::Prepared { run_id } => run_id.clone() };
        let lock = state.runs.operations.lock().await.entry(run_id.clone()).or_default().clone();
        let operation = lock.lock().await;
        let (map, options, checked) = selection(&state, &submitted).await.map_err(|error| record_rejection(&state, &id, error))?;
        if digest(&checked, &options) != approved_digest {
            let payload = json!({"code":"launch-preview-stale","previewId":id,"message":"发起参数已变化，请重新预览。"});
            return Err(record_rejection(&state, &id, RunError::Conflict(payload)));
        }
        let target = match &checked.manager { Manager::Native(_) => Target::Native, Manager::Durable { .. } => Target::Durable };
        let submitted_record = Receipt::Submitted { target, run_id: run_id.clone() };
        let deliberate_copy = matches!(submitted, Selection::Prepared { .. });
        save(&state, &id, &submitted_record)?;
        let result = match checked.manager {
            Manager::Native(preset) => {
                let prepared = if deliberate_copy { prelaunch::manual_preparation(&state, &run_id).await? } else {
                    prelaunch::prepare_copy(&state, map, options, run_id.clone(), prelaunch::Origin::Scheduler,
                        checked.run.map_source.as_bytes().to_owned()).await
                        .map_err(|message| record_rejection(&state, &id, prelaunch::preparation_error(&message)))?
                };
                prelaunch::commit_native(&state, prepared, checked.run, checked.task, preset, None, operation).await
                    .map_err(|error| record_rejection(&state, &id, error))?;
                json!({"kind":"native","runId":run_id})
            }
            Manager::Durable { config, input } => {
                let title = checked.run.naming.manager_title();
                use crate::pi_durable::SchedulerMap;
                let start = if crate::pi_durable::native_map_runtime(&state) {
                    SchedulerMap::Native { manager: config, map, definition: checked.run.map, input }
                } else {
                    let plan = crate::pi_durable::workflow::scheduler_plan(&state, &id, &map, checked.run.map, &options.zone, config, input)
                        .map_err(|e| record_rejection(&state, &id, journal_error(e.message)))?;
                    SchedulerMap::Legacy(plan)
                };
                if deliberate_copy {
                    prelaunch::consume_durable(&state, &run_id, &id).await.map_err(|error| record_rejection(&state, &id, error))?;
                }
                drop(operation);
                let chat = crate::pi_durable::start_map(&state, &id, &title, &checked.task, &options.zone, start).await
                    .ok_or_else(|| unknown(&id))?;
                json!({"kind":"durable","chat":chat})
            }
        };
        if save(&state, &id, &Receipt::Accepted { result: result.clone() }).is_err() {
            eprintln!("[herdr-bot] cannot cache accepted Map launch receipt {id}");
        }
        Ok(result)
    }).await.map_err(journal_error)?
}
