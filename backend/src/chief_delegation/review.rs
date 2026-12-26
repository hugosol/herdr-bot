//! Native approvals carry the immutable proposal and a separate, complete operator selection.
use super::*;
use crate::{
    runs::{launch::{self, Checked}, preflight::{self, RunPreflightRequest}},
    scheduler::maps::{ResolvedFile, named_map},
};
use sha2::{Digest, Sha256};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
enum Selection {
    Task(TaskSelection),
    Map {
        map_file: String,
        expected_map_source: String,
        manager_task_id: String,
        #[serde(default, deserialize_with = "agents::present_value")]
        expected_manager_task: Option<Task>,
        dock: String,
        user_input: String,
        #[serde(default, deserialize_with = "named_map")]
        parameters: BTreeMap<String, String>,
        #[serde(default, deserialize_with = "object_array")]
        file_inputs: Vec<ResolvedFile>,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TaskSelection {
    task_id: String,
    expected_task: Task,
    #[serde(deserialize_with = "object_array")]
    file_inputs: Vec<ResolvedFile>,
    #[serde(deserialize_with = "object_array")]
    output_rule: Vec<OutputRule>,
    #[serde(default)]
    auto_complete: bool,
    #[serde(flatten)]
    options: agents::DelegatedOptions,
}

// Only these facts from the durable proposal are needed for revalidation. The
// other fields describe how to display the original request to the operator.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Original {
    bot_id: String,
    #[serde(flatten)]
    target: OriginalTarget,
    user_input: String,
    materials: Vec<Material>,
    #[serde(default)]
    files: Vec<Binding>,
    output_rule: Vec<OutputRule>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum OriginalTarget {
    Task { task_id: String },
    Map { map_file: String },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Approval {
    original: Original,
    selection: Selection,
    digest: String,
}

fn invalid(error: serde_json::Error) -> Error {
    rejected("console-parameter-invalid", format!("委派发起选项无效：{error}"))
}

fn stale() -> Error {
    rejected("launch-preview-stale", "Bot 目标、发起配置或材料地址已变化；请刷新后重新确认。")
}

pub(super) fn fingerprint(value: &impl Serialize) -> String {
    format!("{:x}", Sha256::digest(serde_json::to_vec(value).expect("serializable launch evidence")))
}

impl Original {
    fn bot(&self, state: &AppState, args: &NativeArguments) -> Result<Bot, Error> {
        if self.bot_id != args.bot_id || self.user_input != args.input || self.materials != args.materials
            || self.output_rule != args.output_rule || self.files.len() != self.materials.len()
            || self.files.iter().zip(&self.materials).any(|(file, source)| {
                file.id != source.id || file.dock_id.as_deref() != Some(source.dock_id.as_str())
            }) {
            return Err(stale());
        }
        visible_bot(state, &self.bot_id)
    }

    async fn bindings(&self, state: &AppState, selected: Vec<ResolvedFile>) -> Result<Vec<Binding>, Error> {
        let mut files = Vec::with_capacity(selected.len());
        for ResolvedFile { id, path } in selected {
            // Retaining a chief path, even under a different ID, retains its Dock boundary.
            // Replacements and additions come only from the operator and need no Dock.
            let retained = self.files.iter().zip(&self.materials)
                .find(|(file, _)| crate::docks::same_path(&file.path, &path));
            let dock_id = if let Some((_, source)) = retained {
                let fresh = chief_material(state, source).await?;
                if !crate::docks::same_path(&fresh, &path) { return Err(stale()); }
                Some(source.dock_id.clone())
            } else { None };
            files.push(Binding { id, path, dock_id });
        }
        Ok(files)
    }
}

pub(crate) async fn review_native(
    state: &AppState, agent_id: &str, args: NativeArguments, selection: Value, original: Value,
) -> Result<Value, Error> {
    let original: Original = serde_json::from_value(original).map_err(invalid)?;
    match serde_json::from_value(selection).map_err(invalid)? {
        Selection::Task(selected) => {
            let reviewed = selected.prepare(state, agent_id, &args, original, agents::new_agent_no()).await?;
            Ok(reviewed.plan())
        }
        Selection::Map {
            map_file, expected_map_source, manager_task_id, expected_manager_task, dock, user_input, parameters, file_inputs,
        } => {
            let bot = original.bot(state, &args)?;
            if !matches!(&original.target, OriginalTarget::Map { map_file: file } if file == &map_file)
                || bot.map_file.as_deref() != Some(map_file.as_str()) {
                return Err(stale());
            }
            let source = preflight::read_source(state, &map_file).await.map_err(Error::Preflight)?;
            if source != expected_map_source { return Err(stale()); }
            let files = original.bindings(state, file_inputs).await?;
            let options = RunPreflightRequest { manager_task_id, dock, user_input, parameters, file_inputs: Vec::new() };
            let checked = launch::inspect(state, &map_file, Some(source), &options, Some(files), &args.output_rule)
                .await.map_err(Error::Preflight)?;
            if expected_manager_task.as_ref().is_some_and(|expected| !checked.task.matches_launch_definition(expected)) {
                return Err(stale());
            }
            let digest = fingerprint(&(agent_id, &args, &bot, &checked.task, &options.dock, &checked.config,
                &checked.input, &checked.run.dock_bindings, &checked.run.map_source));
            let mut plan = map_plan(&bot, &options, checked, &args.output_rule, None, "operator", "operator")?;
            plan["digest"] = Value::String(digest);
            Ok(plan)
        }
    }
}

pub(super) fn map_plan(
    bot: &Bot, options: &RunPreflightRequest, checked: Checked, outputs: &[OutputRule],
    proposed: Option<&[Material]>, manager_source: &str, dock_source: &str,
) -> Result<Value, Error> {
    let Checked { config, input, run, task } = checked;
    let materials = match proposed { Some(original) => json!(original), None => json!(input.files) };
    let preview = serde_json::to_string_pretty(&json!({"userInput":input.input,"parameters":input.parameters,
        "materials":materials,"outputRule":outputs})).expect("business input serialization");
    let (provider, model_id) = config.model.split_once('/')
        .ok_or_else(|| rejected("invalid-model", "管理者模型必须为 provider/model。"))?;
    let message = format!("Bot：{}\n类型：Map型·发起流程\nMap：{}\n管理者 Task：{} ({})\n管理者执行位置：{} ({})\n\n业务输入：\n{preview}",
        escaped(&bot.name), escaped(&run.map.title), escaped(&task.name), escaped(&task.id), escaped(&options.dock), escaped(&config.cwd));
    let mut plan = json!({"kind":"map","title":"确认 Bot 委派启动","message":message,"map":bot.map_file,
        "delegation":{
            "kind":"map","botId":bot.id,"botName":bot.name,"mapFile":bot.map_file,"mapName":run.map.title,
            "managerTaskId":task.id,"managerTaskName":task.name,"managerSource":manager_source,
            "dockId":options.dock,"dockSource":dock_source,"cwd":config.cwd,
            "userInput":input.input,"materials":materials,"outputRule":outputs
        },
        "definition":crate::pi_durable::native::map_definition(run.map, &run.dock_bindings),"request":input.input,
        "dockId":options.dock,"managerTaskId":options.manager_task_id,
        "cwd":config.cwd,"model":{"provider":provider,"modelId":model_id},"instructions":config.prompt,"thinkingLevel":config.thinking});
    if !input.parameters.is_empty() { plan["parameters"] = json!(input.parameters); }
    if !input.files.is_empty() { plan["files"] = json!(input.files); }
    Ok(plan)
}

struct ReviewedTask {
    bot: Bot,
    prepared: agents::PreparedLaunch,
    files: Vec<Binding>,
    outputs: Vec<OutputRule>,
    auto_complete: bool,
    suite: Option<crate::suites::Suite>,
    digest: String,
}

impl TaskSelection {
    async fn prepare(
        self, state: &AppState, agent_id: &str, args: &NativeArguments, original: Original, agent_no: String,
    ) -> Result<ReviewedTask, Error> {
        let bot = original.bot(state, args)?;
        if !matches!(&original.target, OriginalTarget::Task { task_id } if task_id == &self.task_id)
            || bot.task_id.as_deref() != Some(self.task_id.as_str()) || args.manager_task_id.is_some() || !args.parameters.is_empty() {
            return Err(stale());
        }
        let task = state.tasks.get(&self.task_id).await.map_err(|error| match error {
            crate::tasks::TaskError::NotFound | crate::tasks::TaskError::Conflict(_) => stale(),
            other => Error::Task(other),
        })?;
        let expected = self.expected_task;
        if !task.matches_launch_definition(&expected) { return Err(stale()); }
        validate_outputs(&self.output_rule)?;
        let files = original.bindings(state, self.file_inputs).await?;
        let mut ids = std::collections::BTreeSet::new();
        for file in &files {
            if file.id.trim().is_empty() || !ids.insert(&file.id) {
                return Err(rejected("delegation-material-invalid", "材料 ID 必须非空且唯一。"));
            }
            preflight::check_input_file(&file.path).map_err(|error| rejected("delegation-material-invalid", error))?;
        }
        let mut prepared = self.options.prepare(state, task.into_launch(), agent_no).await.map_err(|error| match error {
            agents::Error::Task(error, _) => Error::Task(error),
            other => Error::Agent(other),
        })?;
        let task = &prepared.task;
        let suite = state.tasks.resolve_environment_suite(task.env.suite.as_deref(), task.harness).map_err(Error::Task)?;
        prepared.preset.env.suite_args = match &suite {
            Some(suite) => state.suites.review_environment(suite, state.tasks.roots(), prepared.dock.as_ref()),
            None => state.tasks.prepare_selected_environment(None, task.harness, prepared.dock.as_ref()),
        }.map_err(Error::Task)?;
        let fixed = state.prompts.task(&task.trigger.prompt, "", &[])
            .map_err(|error| rejected("prompt-dictionary-invalid", error.to_string()))?;
        let selected = &prepared.selection;
        // The display number and delegation ID are assigned at dispatch, not by the operator.
        let digest = fingerprint(&(
            agent_id, args, &bot, (&expected.harness, &expected.trigger, &expected.env),
            (&task.id, &task.name, task.task_type, task.harness, &task.trigger, &task.env),
            &prepared.preset, &suite, &prepared.dock, &selected.dock_id,
            (selected.send_initial_message, &selected.quick_title, &selected.input, &selected.skill_args),
            fixed, &files, &self.output_rule, self.auto_complete,
        ));
        Ok(ReviewedTask { bot, prepared, files, outputs: self.output_rule, auto_complete: self.auto_complete, suite, digest })
    }
}

impl ReviewedTask {
    fn plan(&self) -> Value {
        let agents::PreparedLaunch { task, selection, dock, .. } = &self.prepared;
        let delegation = json!({
            "kind":"task","botId":self.bot.id,"botName":self.bot.name,"taskId":task.id,"taskName":task.name,
            "dockId":selection.dock_id,"dockSource":"operator","cwd":dock,"userInput":selection.input,
            "quickTitle":selection.quick_title.as_deref().unwrap_or_default(),"harness":task.harness,"suite":task.env.suite,
            "model":task.trigger.model,"thinking":task.trigger.thinking,"skill":task.trigger.skill,"skillArgs":selection.skill_args,
            "materials":self.files,"files":self.files,"outputRule":self.outputs,"autoComplete":self.auto_complete
        });
        let message = serde_json::to_string_pretty(&delegation).expect("delegation serialization");
        json!({"kind":"task","title":"确认 Bot 委派启动","message":message,"delegation":delegation,"digest":self.digest})
    }
}

pub(super) async fn approved_task(
    state: &AppState, agent_id: &str, args: &NativeArguments, id: &str, review: Value,
) -> Result<(agents::PreparedLaunch, String, Vec<OutputRule>, bool), Error> {
    let Approval { original, selection, digest } = serde_json::from_value(review).map_err(invalid)?;
    let Selection::Task(selected) = selection else { return Err(stale()); };
    let reviewed = selected.prepare(state, agent_id, args, original, agents::new_agent_no()).await?;
    if reviewed.digest != digest { return Err(stale()); }
    let ReviewedTask { mut prepared, files, outputs, suite, auto_complete, .. } = reviewed;
    let selection = &prepared.selection;
    let prompt = state.prompts.chief_delegated_task(&prepared.task.trigger.prompt, &crate::prompts::ChiefDelegationContext {
        id, bot_id: &args.bot_id, chief_agent_id: agent_id, dock_id: &selection.dock_id,
        cwd: &prepared.dock, materials: &files, output_rule: &outputs,
    }, selection.input.as_deref().expect("delegated input")).map_err(|error| rejected("prompt-dictionary-invalid", error.to_string()))?;
    if suite.is_some() {
        prepared.preset.env.suite_args = state.tasks.prepare_selected_environment(
            suite.as_ref(), prepared.task.harness, prepared.dock.as_ref(),
        ).map_err(Error::Task)?;
    }
    Ok((prepared, prompt, outputs, auto_complete))
}
