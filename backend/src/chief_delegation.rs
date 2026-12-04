//! Chief Bot delegation: preview facts, launch real Chats/Runs, and persist
//! provenance before sending business input. No synthetic workflow identities.
use crate::{
    AppState,
    chats::{self, ChatCreationView},
    files::FileStore,
    scheduler::{maps::OutputRule, object_array},
    tasks::{Task, TaskType, catalog::{ExecutionRole, ExtensionScope, ResolvedPreset}},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io,
    path::PathBuf,
    sync::{Arc, Mutex},
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Material {
    id: String,
    zone_id: String,
    path: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct DispatchRequest {
    chat_id: String,
    bot_id: String,
    zone_id: String,
    input: String,
    #[serde(default)]
    materials: Vec<Material>,
    #[serde(default, deserialize_with = "object_array", skip_serializing_if = "Vec::is_empty")]
    output_rule: Vec<OutputRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    manager_task_id: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BusinessInputs {
    user_input: String,
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    parameters: serde_json::Map<String, Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    materials: Vec<Material>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    output_rule: Vec<OutputRule>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Facts {
    request: DispatchRequest,
    bot: Value,
    task: Task,
    cwd: String,
    name: String,
    materials: Vec<Material>,
    prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    map: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    business_inputs: Option<BusinessInputs>,
}
struct Prepared {
    facts: Facts,
    preset: ResolvedPreset,
    chat_no: String,
    run: Option<MapPreview>,
    material_contents: Vec<Vec<u8>>,
}
struct MapPreview {
    file: String,
    source: String,
    title: String,
    options: crate::runs::preflight::RunPreflightRequest,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Record {
    pub(crate) id: String,
    facts: Facts,
    creation: ChatCreationView,
    #[serde(skip_serializing_if = "Option::is_none")]
    chat_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) run_id: Option<String>,
}

impl Record {
    pub(crate) fn source_task_id(&self) -> &str { &self.facts.task.id }

    pub(crate) fn output_rule(&self) -> &[OutputRule] {
        &self.facts.request.output_rule
    }
}

pub(crate) struct Delegations {
    file: PathBuf,
    files: FileStore,
    previews: Mutex<HashMap<String, (Prepared, crate::sessions::AgentStamp, String)>>,
}
impl Delegations {
    pub fn new(file: PathBuf) -> Self {
        Self {
            file,
            files: FileStore,
            previews: Mutex::new(HashMap::new()),
        }
    }
    fn access<T>(
        &self,
        write: bool,
        action: impl FnOnce(&mut Vec<Record>) -> io::Result<T>,
    ) -> io::Result<T> {
        self.files
            .with(std::slice::from_ref(&self.file), |access| {
                let mut records = match access.read(&self.file) {
                    Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other)?,
                    Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
                    Err(error) => return Err(error),
                };
                let result = action(&mut records)?;
                if write {
                    if let Some(parent) = self.file.parent() {
                        access.create_dir_all(parent)?;
                    }
                    access.replace(
                        &self.file,
                        &serde_json::to_vec_pretty(&records).map_err(io::Error::other)?,
                    )?;
                }
                Ok(result)
            })?
    }
    fn insert(&self, record: Record) -> io::Result<()> {
        self.access(true, |records| {
            records.push(record);
            Ok(())
        })
    }
    pub(crate) fn sender(&self, chat_id: &str) -> io::Result<Option<Record>> {
        self.access(false, |records| {
            let mut matches = records.iter().enumerate().filter(|(_, record)| record.chat_id.as_deref() == Some(chat_id));
            let index = matches.next().map(|(index, _)| index);
            if matches.next().is_some() {
                return Err(io::Error::other("native Chat has ambiguous delegation provenance"));
            }
            Ok(index.map(|index| records.swap_remove(index)))
        })
    }
    pub fn bind(&self, id: &str, chat_id: &str) -> io::Result<()> {
        self.access(true, |records| {
            if records
                .iter()
                .any(|r| r.id != id && r.chat_id.as_deref() == Some(chat_id))
            {
                return Err(io::Error::other(
                    "native Chat already belongs to another delegation",
                ));
            }
            let record = records
                .iter_mut()
                .find(|r| r.id == id)
                .ok_or_else(|| io::Error::other("delegation missing"))?;
            if record
                .chat_id
                .as_deref()
                .is_some_and(|old| old != chat_id)
            {
                return Err(io::Error::other("delegation identity changed"));
            }
            record.chat_id = Some(chat_id.into());
            record.creation.chat_id.clone_from(&record.chat_id);
            Ok(())
        })
    }
    fn finish(&self, mut creation: ChatCreationView) -> io::Result<()> {
        self.access(true, |records| {
            let record = records
                .iter_mut()
                .find(|r| r.id == creation.id)
                .ok_or_else(|| io::Error::other("delegation missing"))?;
            creation.chat_id.clone_from(&record.chat_id);
            record.creation = creation;
            Ok(())
        })
    }
}

pub(crate) struct Launch {
    pub store: Arc<Delegations>,
    pub id: String,
    pub prompt: String,
    pub name: String,
}
impl Launch {
    pub(crate) fn fail_before_run(&self, code: &str, message: &str) -> io::Result<()> {
        self.store.access(true, |records| {
            let record = records.iter_mut().find(|record| record.id == self.id)
                .ok_or_else(|| io::Error::other("delegation missing"))?;
            record.creation.stage = chats::Stage::Failed;
            record.creation.agent_start_outcome = Some(chats::ChatLaunchEffect::NotStarted);
            record.creation.input_outcome = Some(chats::UnconfirmedInput::NotSubmitted);
            record.creation.failure = Some(chats::Failure {
                stage: chats::FailureStage::Start, code: code.to_owned(), message: message.to_owned(),
            });
            Ok(())
        })
    }

    pub fn finish_run(&self, run: &crate::runs::Run, effects: &crate::runs::Effects, failure: Option<chats::Failure>) -> io::Result<()> {
        use crate::{chats::UnconfirmedInput, runs::InputOutcome};
        let mut view = ChatCreationView::starting(self.id.clone(), self.name.clone(), run.zone.clone(), run.manager_task_id.clone());
        view.stage = if failure.is_some() { chats::Stage::Failed } else { chats::Stage::Succeeded };
        view.tab_id = effects.tab_id.clone();
        view.pane_id = effects.pane_id.clone();
        view.agent_name = effects.agent_name.clone();
        view.agent_start_outcome = effects.agent_start_outcome;
        view.input_submitted = effects.input_submitted;
        if failure.is_some() {
            view.input_outcome = match effects.input_outcome {
                Some(InputOutcome::Unknown) => Some(UnconfirmedInput::Unknown),
                Some(InputOutcome::Submitted) => None,
                Some(InputOutcome::Rejected) | None => Some(UnconfirmedInput::NotSubmitted),
            };
        }
        view.failure = failure;
        self.store.finish(view)
    }
}

pub(crate) enum Error {
    Conflict(&'static str, String), Storage(io::Error), Chief(crate::chief::Error), Chat(chats::Error),
    Task(crate::tasks::TaskError), Directory(crate::scheduler::DirectoryError),
    Preflight(crate::runs::preflight::PreflightFailure), Stale(Box<Error>), Run(crate::runs::RunError), NotFound,
}
pub(crate) enum Outcome { Created(ChatCreationView), Run(crate::runs::RunOutcome) }
fn rejected(code: &'static str, message: impl Into<String>) -> Error { Error::Conflict(code, message.into()) }
async fn resolve(
    state: &AppState,
    request: DispatchRequest,
    id: &str,
    chat_no: &str,
) -> Result<Prepared, Error> {
    if request.input.trim().is_empty() {
        return Err(rejected(
            "delegation-input-required",
            "必须明确本次业务输入。",
        ));
    }
    let mut output_ids = std::collections::BTreeSet::new();
    for rule in &request.output_rule {
        if rule.id.trim().is_empty() || !output_ids.insert(rule.id.as_str()) {
            return Err(rejected("invalid-output-id", "输出 ID 必须非空且不得重复。"));
        }
    }
    let cwd = chats::chat_zone(state, &request.zone_id).await.map_err(Error::Chat)?;
    let bot = crate::scheduler::bots::resolve_bot(&state.bot_directory, &request.bot_id).map_err(Error::Directory)?;
    if !bot.visible {
        return Err(rejected("delegation-bot-hidden", "该 Bot 未向 chief 开放。"));
    }
    let (task_id, map_file) = match (bot.task_id.as_deref(), bot.map_file.as_deref()) {
        (Some(id), None) if !id.trim().is_empty() => {
            if request.manager_task_id.is_some() {
                return Err(rejected("delegation-manager-unexpected", "Task 型 Bot 不接受 manager Task。"));
            }
            (id, None)
        }
        (None, Some(file)) if !file.trim().is_empty() => {
            let manager = request.manager_task_id.as_deref().filter(|id| !id.trim().is_empty())
                .ok_or_else(|| rejected("delegation-manager-required", "Map 型 Bot 必须明确指定 manager Task。"))?;
            (manager, Some(file))
        }
        _ => return Err(Error::Directory(crate::scheduler::DirectoryError {
            code: "bot-target-required",
            message: "Bot 必须具有明确的 Task 或 Map 目标。".into(),
        })),
    };
    let bot = serde_json::to_value(&bot).expect("Bot serialization");
    let task = state
        .tasks
        .get(task_id)
        .await
        .map_err(Error::Task)?;
    task.agent.require_herdr().map_err(Error::Task)?;
    if task.task_type != if map_file.is_some() { TaskType::Manager } else { TaskType::Normal } {
        return Err(rejected(
            "delegation-task-role",
            "Task 型 Bot 必须使用普通 Task；Map 型 Bot 必须明确使用 manager Task。",
        ));
    }
    state
        .tasks
        .validate_suite(&task)
        .map_err(Error::Task)?;
    let mut preset = state
        .tasks
        .catalog()
        .and_then(|catalog| catalog.resolve_for_scope(&task,
            ExtensionScope::from(ExecutionRole::from(task.task_type)).with_chief_report()))
        .map_err(Error::Task)?;
    crate::herdr::native_status::select_host(&state.herdr, &mut preset.env);
    preset
        .env
        .check_entrypoints()
        .map_err(|error| rejected("extension-entrypoint-invalid", error))?;
    let mut materials = Vec::with_capacity(request.materials.len());
    for material in &request.materials {
        if material.id.trim().is_empty() || materials.iter().any(|m: &Material| m.id == material.id)
        {
            return Err(rejected(
                "delegation-material-invalid",
                "材料 ID 必须非空且唯一。",
            ));
        }
        let root = chats::chat_zone(state, &material.zone_id).await.map_err(Error::Chat)?;
        let path = crate::zones::browse::checked_file(&root, &material.path)
            .map_err(|error| Error::Chat(chats::Error::Browse(error)))?;
        crate::runs::preflight::check_input_file(&path)
            .map_err(|error| rejected("delegation-material-invalid", error))?;
        materials.push(Material {
            id: material.id.clone(),
            zone_id: material.zone_id.clone(),
            path,
        });
    }
    let mut business_inputs = BusinessInputs {
        user_input: request.input.clone(),
        parameters: serde_json::Map::new(),
        materials: Vec::new(),
        output_rule: request.output_rule.clone(),
    };
    let mut material_contents = Vec::new();
    let run = if let Some(file) = map_file {
        use crate::scheduler::maps::MapParameterFormat;

        let input = crate::runs::preflight::RunPreflightRequest {
            manager_task_id: task.id.clone(), zone: request.zone_id.clone(), user_input: request.input.clone(),
            file_inputs: materials.iter().map(|m| crate::scheduler::maps::ResolvedFile { id: m.id.clone(), path: m.path.clone() }).collect(),
            github_exploration: None,
        };
        let checked = crate::runs::preflight::check_run_preflight(state, file, &input).await.map_err(Error::Preflight)?;
        let public = checked.map.map_output_rule.as_ref().map_or(&[][..], |rule| rule.files.as_slice());
        if let Some(unknown) = request.output_rule.iter().find(|rule| !public.iter().any(|file| file.id == rule.id)) {
            return Err(rejected("undeclared-output", format!("Map 未声明本次委派所需的公开文件输出 {}。", unknown.id)));
        }
        let declarations = checked.map.input_files();
        if let Some(missing) = declarations.iter().find(|declared| declared.required && declared.parameters.is_some()
            && !materials.iter().any(|material| material.id == declared.id))
        {
            return Err(rejected("delegation-parameter-required", format!("缺少必需的参数文件 {}。", missing.id)));
        }
        for (material, supplied) in materials.iter().zip(&request.materials) {
            let format = declarations.iter().find(|declared| declared.id == material.id).and_then(|declared| declared.parameters);
            let contents = std::fs::read(&material.path).map_err(|error| {
                rejected("delegation-material-invalid", format!("材料 {} 无法读取：{error}", material.id))
            })?;
            let value = match format {
                Some(MapParameterFormat::Json) => {
                    let value = serde_json::from_slice(&contents).map_err(|error| {
                        rejected("delegation-parameter-invalid", format!("参数文件 {} 必须是有效的 JSON：{error}", material.id))
                    })?;
                    material_contents.push(contents);
                    value
                }
                Some(MapParameterFormat::Text) => Value::String(String::from_utf8(contents).map_err(|error| {
                    rejected("delegation-parameter-invalid", format!("参数文件 {} 必须是 UTF-8 文本：{error}", material.id))
                })?),
                None => {
                    material_contents.push(contents);
                    business_inputs.materials.push(supplied.clone());
                    continue;
                }
            };
            business_inputs.parameters.insert(material.id.clone(), value);
        }
        state.tasks.validate_environment(&task).map_err(Error::Task)?;
        Some(MapPreview { file: file.to_owned(), source: checked.map_source, title: checked.naming.manager_title(), options: input })
    } else {
        business_inputs.materials.clone_from(&request.materials);
        None
    };
    let name = run.as_ref().map(|prepared| prepared.title.clone())
        .unwrap_or_else(|| chats::render_chat_name(&task.chat_name, &cwd, &task, chat_no));
    if name.trim().is_empty() || name.contains(['\n', '\r']) {
        return Err(rejected("chat-name-required", "命名规则必须生成有效单行名称。"));
    }
    let map = if let Some(file) = map_file {
        let closure = crate::scheduler::delegation_map_definition(state, file, &request.zone_id).map_err(Error::Directory)?;
        let mut tasks = std::collections::BTreeMap::new();
        let prompts = &state.prompts;
        let mut bot_meaning = std::collections::BTreeMap::new();
        for (key, field) in [
            ("when", crate::prompts::Field::BotWhen),
            ("description", crate::prompts::Field::BotDescription),
            ("input_rule", crate::prompts::Field::BotInputRule),
            ("output_rule", crate::prompts::Field::BotOutputRule),
        ] {
            bot_meaning.insert(key, prompts.render(field, bot[key].as_str().expect("validated Bot guidance"))
                .map_err(|error| rejected("prompt-dictionary-invalid", error.to_string()))?);
        }
        for id in closure.task_ids {
            let task = state.tasks.get(&id).await.map_err(Error::Task)?;
            let mut preset = state.tasks.catalog().and_then(|catalog| catalog.resolve(&task)).map_err(Error::Task)?;
            crate::herdr::native_status::select_host(&state.herdr, &mut preset.env);
            let (fixed, instructions) = prompts.task_definition(&task.trigger.prompt)
                .map_err(|error| rejected("prompt-dictionary-invalid", error.to_string()))?;
            tasks.insert(id, json!({"task":task,"renderedPrompt":fixed,"promptInstructions":instructions,"launchArgs":chats::agent_launch_args(&preset.env, Some(&preset.trigger))}));
        }
        let mut bindings = std::collections::BTreeMap::new();
        for id in closure.zone_ids {
            bindings.insert(id.clone(), chats::chat_zone(state, &id).await.map_err(Error::Chat)?);
        }
        let mut direct_materials = Vec::new();
        for (zone, relative) in closure.files {
            let path = crate::zones::browse::checked_file(&bindings[&zone], &relative).map_err(|error| Error::Chat(chats::Error::Browse(error)))?;
            direct_materials.push(json!({"zoneId":zone,"path":path}));
            material_contents.push(std::fs::read(&path).map_err(|e| rejected("delegation-material-invalid", e.to_string()))?);
        }
        Some(json!({"file":file,"definitions":closure.definitions,"rootBotMeaning":bot_meaning,"tasks":tasks,"zoneBindings":bindings,"directMaterials":direct_materials}))
    } else { None };
    let fixed = &task.trigger.prompt;
    let skill = preset.trigger.native_skill.as_deref();
    let prompt = if let Some(prepared) = &run {
        let input = crate::runs::MapInput { run_input: request.input.clone(), files: prepared.options.file_inputs.clone() };
        let context = crate::runs::prelaunch::manager_preview_context(state, id, &cwd, &input);
        state.prompts.manager(fixed, skill, &context, Some(&request.output_rule))
    } else {
        state.prompts.chief_delegated_task(fixed, skill, &crate::prompts::ChiefDelegationContext {
            id,
            bot_id: &request.bot_id,
            chief_chat_id: &request.chat_id,
            zone_id: &request.zone_id,
            cwd: &cwd,
            materials: &materials,
            output_rule: &request.output_rule,
        }, &request.input)
    }.map_err(|error| rejected("prompt-dictionary-invalid", error.to_string()))?;
    Ok(Prepared {
        facts: Facts {
            request,
            bot,
            task,
            cwd,
            name,
            materials,
            prompt,
            map,
            business_inputs: Some(business_inputs),
        },
        run,
        material_contents,
        preset,
        chat_no: chat_no.to_owned(),
    })
}

pub(crate) async fn preview(state: &AppState, input: DispatchRequest) -> Result<Value, Error> {
    let claim = crate::chief::qualify(state, &input.chat_id).await.map_err(Error::Chief)?;
    let id = chats::new_creation_id();
    let prepared = match resolve(&state, input, &id, &chats::new_chat_no()).await {
        Ok(prepared) => prepared,
        Err(error) => return Err(error),
    };
    let chat_id = &prepared.facts.request.chat_id;
    let _membership = state.authorize_agent(chat_id).await.map_err(|error| Error::Chief(crate::chief::Error::Authentication(error)))?;
    if state.chief.qualify(chat_id).map_err(Error::Chief)?.claim_id != claim.claim_id {
        return Err(Error::Chief(crate::chief::Error::NotCurrent));
    }
    let response = json!({"previewId":id,"facts":prepared.facts});
    state
        .delegations
        .previews
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(id, (prepared, state.caller().stamp, claim.claim_id));
    Ok(response)
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct CommitRequest {
    chat_id: String,
    preview_id: String,
}
pub(crate) async fn commit(state: AppState, input: CommitRequest) -> Result<Outcome, Error> {
    let claim_id = crate::chief::qualify(&state, &input.chat_id).await.map_err(Error::Chief)?.claim_id;
    let mut prepared = {
        let mut previews = state.delegations.previews.lock().unwrap_or_else(|error| error.into_inner());
        let Some((prepared, stamp, owner_claim)) = previews.get(&input.preview_id) else {
            return Err(rejected("delegation-preview-missing", "预览不存在或已使用；请重新核实并确认。"));
        };
        if *stamp != state.caller().stamp || *owner_claim != claim_id || prepared.facts.request.chat_id != input.chat_id {
            return Err(rejected("chief-not-current", "预览不属于当前接入、原生会话和 chief claim。"));
        }
        previews.remove(&input.preview_id).expect("qualified preview").0
    };
    let fresh = match resolve(
        &state,
        prepared.facts.request.clone(),
        &input.preview_id,
        &prepared.chat_no,
    )
    .await
    {
        Ok(fresh) => fresh,
        Err(error) => {
            return Err(Error::Stale(Box::new(error)));
        }
    };
    let approved_args = chats::agent_launch_args(&prepared.preset.env, Some(&prepared.preset.trigger));
    if fresh.facts != prepared.facts
        || fresh.material_contents != prepared.material_contents
        || fresh.run.as_ref().map(|map| &map.source) != prepared.run.as_ref().map(|map| &map.source)
        || chats::agent_launch_args(&fresh.preset.env, Some(&fresh.preset.trigger)) != approved_args
    {
        return Err(rejected(
            "delegation-preview-stale",
            "目标、Task、zone、材料地址或完整输入已变化；本次未发起，请重新预览并确认。",
        ));
    }
    use crate::runs::prelaunch;
    if prepared.run.is_none() {
        prepared.preset.env.suite_args = state.tasks.prepare_environment(&prepared.facts.task).map_err(Error::Task)?;
    }
    let view = ChatCreationView::starting(
        input.preview_id.clone(),
        prepared.facts.name.clone(),
        prepared.facts.cwd.clone(),
        prepared.facts.task.id.clone(),
    );
    {
        let _membership = state.authorize_agent(&input.chat_id).await.map_err(|error| Error::Chief(crate::chief::Error::Authentication(error)))?;
        state.chief.authorize(&input.chat_id, |claim| {
            if claim.claim_id != claim_id { return Err(crate::chief::Error::NotCurrent); }
            Ok(state.delegations.insert(Record {
                id: input.preview_id.clone(), facts: prepared.facts.clone(), creation: view.clone(), chat_id: None,
                run_id: prepared.run.as_ref().map(|_| input.preview_id.clone()),
            }))
        }).map_err(Error::Chief)?.map_err(Error::Storage)?;
    }
    if let Some(map) = prepared.run {
        let launch = Launch { store: Arc::clone(&state.delegations), id: input.preview_id.clone(),
            prompt: prepared.facts.prompt, name: prepared.facts.name };
        if let Err(message) = prelaunch::prepare_copy(&state, map.file, map.options, input.preview_id.clone(),
            prelaunch::Origin::Chief { delegation_id: input.preview_id.clone() }, map.source.into_bytes()).await
        {
            launch.fail_before_run("run-prepare-failed", &message).map_err(Error::Storage)?;
            return Err(Error::Run(prelaunch::preparation_error(&message)));
        }
        let authority = prelaunch::AutomaticStart::Chief {
            launch, approved_source: fresh.run.expect("confirmed Map preview").source,
            task: prepared.facts.task, cwd: prepared.facts.cwd, args: approved_args,
        };
        let started = prelaunch::start(&state, input.preview_id, Some(authority)).await.map_err(Error::Run)?;
        return started.readback(&state).await.map(Outcome::Run).map_err(Error::Run);
    }
    let job = state.chat_creations.insert(view.clone()).await;
    let store = Arc::clone(&state.delegations);
    tokio::spawn(async move {
        let launch = Launch {
            store: Arc::clone(&store),
            id: input.preview_id,
            prompt: prepared.facts.prompt,
            name: prepared.facts.name.clone(),
        };
        let _ = chats::run_creation(
            Arc::clone(&state.herdr),
            Arc::clone(&state.launches),
            state.prompts.clone(),
            Arc::clone(&job),
            prepared.facts.task,
            prepared.preset,
            crate::herdr::placement::Scenario::ChiefDelegatedTask { cwd: &prepared.facts.cwd },
            chats::CreationSelection {
                zone_id: prepared.facts.request.zone_id,
                workspace_target: None,
                input: None,
                file_inputs: Vec::new(),
                retro_input: None,
                retro: None,
            },
            &state.chief,
            Some(launch),
        )
        .await;
        let final_view = job.lock().await.clone();
        if let Err(error) = store.finish(final_view) {
            let mut view = job.lock().await;
            let previous = view.failure.clone();
            view.stage = chats::Stage::Failed;
            view.failure = Some(chats::Failure {
                stage: chats::FailureStage::Submit,
                code: "delegation-storage-failed".into(),
                message: format!(
                    "启动现场保留，但最终委派状态未保存：{error}；先前失败：{previous:?}。不要重试业务启动。"
                ),
            });
        }
    });
    Ok(Outcome::Created(view))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SenderQuery { chat_id: String }
pub(crate) fn list(state: &AppState, query: SenderQuery) -> Result<Value, Error> {
    let records = state.delegations.access(false, |records| {
        Ok(records.iter().filter(|r| r.chat_id.as_deref() == Some(&query.chat_id)).cloned().collect::<Vec<_>>())
    }).map_err(Error::Storage)?;
    Ok(json!({"delegations":records}))
}
pub(crate) fn get(state: &AppState, id: &str) -> Result<Record, Error> {
    state.delegations.access(false, |records| Ok(records.iter().find(|r| r.id == id).cloned()))
        .map_err(Error::Storage)?.ok_or(Error::NotFound)
}
