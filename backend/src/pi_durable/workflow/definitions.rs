use super::*;
use crate::{
    runs::{launch::{self, Binding, Manager, ManagerConfig, Scope}, preflight::RunPreflightRequest},
    scheduler::{self, bots, maps::{InputRule, MapParameterFormat, WorkflowMap}},
    tasks::{Task, TaskType, catalog::{ExecutionRole, ExtensionScope, ResolvedPreset}},
};
pub(crate) use crate::runs::launch::DurableInput as WorkflowInput;

#[derive(Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Origin { Chief, Scheduler, Parent }

#[derive(Clone, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(super) enum Target {
    Map { file: String, map: Value, manager: ManagerConfig },
    Chat { task: Task, preset: ResolvedPreset, prompt: String, title: String },
    Script { script: String, prepared: crate::runs::scripts::PreparedScript },
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct NodeOwner { pub(super) call_id: String, pub(super) node_id: String, pub(super) conversation_id: u64 }

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Plan {
    pub(super) id: String,
    pub(super) root: String,
    pub(super) origin: Origin,
    pub(super) bot_id: Option<String>,
    pub(super) bot_title: String,
    pub(super) parent: Option<NodeOwner>,
    pub(super) target: Target,
    pub(super) request: WorkflowInput,
    pub(super) background: Option<String>,
    pub(super) text_parameters: std::collections::BTreeSet<String>,
    pub(super) zone_id: String,
    pub(super) cwd: String,
    pub(super) material_zone: String,
    pub(super) output_rule: Vec<OutputRule>,
    pub(super) auto_approved: bool,
    pub(super) end_node: bool,
    pub(super) grant: Option<Grant>,
    approval: Option<MapApproval>,
    pub(super) preview_run: Option<String>,
}

#[derive(Clone, Deserialize, Serialize)]
struct MapApproval { manager_task_id: String, evidence: Value, display: Value }

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Grant { pub(super) run_id: String, pub(super) claim_id: String, pub(super) confirmation_id: String }

impl Plan {
    pub(super) fn kind(&self) -> &'static str {
        match self.target { Target::Map { .. } => "map", Target::Chat { .. } if self.origin == Origin::Chief => "task", Target::Chat { .. } => "chat", Target::Script { .. } => "script" }
    }

    fn map(&self) -> Result<WorkflowMap> {
        let Target::Map { map, .. } = &self.target else { return Err(invalid("expected a Map plan")); };
        serde_json::from_value(map.clone()).map_err(invalid)
    }

    pub(super) fn public_output_rule(&self) -> Result<Vec<OutputRule>> {
        Ok(self.map()?.map_output_rule.into_iter().flat_map(|rule| rule.files).map(|file| OutputRule { id: file.id }).collect())
    }

    pub(super) fn reply(&self) -> Value {
        let mut value = json!({"planId":self.id,"kind":self.kind(),"origin":self.origin,"request":self.request,
            "outputRule":self.output_rule,"autoApproved":self.auto_approved,"endNode":self.end_node});
        if let Some(bot) = &self.bot_id { value["botId"] = json!(bot); }
        if let Target::Map { map, manager, .. } = &self.target {
            value["map"] = map.clone();
            value["manager"] = json!(manager);
            if let Some(background) = &self.background { value["background"] = json!(background); }
        }
        value
    }

    pub(super) fn confirmation(&self) -> Value {
        let mut value = self.approval.as_ref().map_or_else(|| json!({"request":self.request,"zoneId":self.zone_id,"cwd":self.cwd,"outputRule":self.output_rule}), |approval| approval.display.clone());
        value["planId"] = json!(self.id);
        value["botId"] = json!(self.bot_id);
        value["botTitle"] = json!(self.bot_title);
        value
    }

    pub(super) async fn revalidate(&self, state: &AppState, chat: &Chat) -> Result<()> {
        let Some(approval) = &self.approval else { return Ok(()); };
        let fresh = chief_plan(state, chat, self.id.clone(), self.bot_id.clone().expect("chief Bot"), self.request.clone(),
            Some(self.zone_id.clone()), Some(approval.manager_task_id.clone()), self.output_rule.clone()).await?;
        if fresh.approval.as_ref().is_none_or(|fresh| fresh.evidence != approval.evidence) {
            return Err(conflict("Map launch changed; request a new preview"));
        }
        Ok(())
    }
}

async fn native_target(state: &AppState, id: &str, title: String, role: ExecutionRole, direct: bool) -> Result<Target> {
    let task = state.tasks.get(id).await.map_err(|e| invalid(e.message()))?;
    if task.task_type != TaskType::Normal { return Err(invalid("Task role does not match the Bot target")); }
    task.agent.require_herdr().map_err(|e| invalid(e.message()))?;
    let catalog = state.tasks.catalog().map_err(|e| invalid(e.message()))?;
    let prompt = state.prompts.task(&task.trigger.prompt, None, "", &[]).map_err(invalid)?;
    let scope = ExtensionScope::from(role);
    let mut preset = catalog.resolve_for_scope(&task, if direct { scope.with_chief_report() } else { scope })
        .map_err(|e| invalid(e.message()))?;
    crate::herdr::native_status::select_host(&state.herdr, &mut preset.env);
    preset.env.check_entrypoints().map_err(invalid)?;
    preset.env.suite_args = state.tasks.prepare_environment(&task).map_err(|e| invalid(e.message()))?;
    Ok(Target::Chat { task, preset, prompt, title })
}

fn checked_ids(ids: impl IntoIterator<Item = impl AsRef<str>>) -> Result<()> {
    let mut used = std::collections::BTreeSet::new();
    for id in ids {
        let id = id.as_ref();
        if id.trim().is_empty() || !used.insert(id.to_owned()) { return Err(invalid("input/output IDs must be non-empty and unique")); }
    }
    Ok(())
}

fn map_options(task_id: &str, zone: &str, request: &WorkflowInput) -> RunPreflightRequest {
    RunPreflightRequest { manager_task_id: task_id.to_owned(), zone: zone.to_owned(), user_input: request.input.clone(),
        file_inputs: request.files.iter().map(Binding::resolved).collect(), github_exploration: None }
}

pub(super) async fn chief_plan(state: &AppState, chat: &Chat, id: String, bot_id: String, mut request: WorkflowInput, zone_id: Option<String>, manager_task_id: Option<String>, output_rule: Vec<OutputRule>) -> Result<Plan> {
    if request.input.trim().is_empty() { return Err(invalid("chief delegation requires business input")); }
    checked_ids(request.parameters.keys().chain(request.files.iter().map(|f| &f.id)))?;
    checked_ids(output_rule.iter().map(|rule| &rule.id))?;
    for binding in &mut request.files {
        let zone_id = binding.zone_id.as_deref().ok_or_else(|| invalid("chief input file requires a registered zone"))?;
        let root = scheduler::registered_dispatch_root(state, zone_id).await.map_err(invalid)?;
        binding.path = crate::zones::browse::checked_file(&root, &binding.path).map_err(|e| invalid(e.message()))?;
        crate::runs::preflight::check_input_file(&binding.path).map_err(invalid)?;
    }
    let zone_id = zone_id.unwrap_or_else(|| chat.launch.zone_id.clone());
    let cwd = scheduler::registered_dispatch_root(state, &zone_id).await.map_err(invalid)?;
    let bot = bots::resolve_bot(&state.bot_directory, &bot_id).map_err(|e| invalid(e.message))?;
    if !bot.visible { return Err(denied("Bot is not visible to chief")); }
    let mut approval = None;
    let target = if let Some(file) = &bot.map_file {
        let manager_task_id = manager_task_id.ok_or_else(|| invalid("Map Bot requires managerTaskId"))?;
        let options = map_options(&manager_task_id, &zone_id, &request);
        let checked = launch::inspect(state, file, None, &options, Scope::ChiefDurable, Some(request.clone()), &output_rule).await.map_err(preflight)?;
        let evidence = json!({"launch":checked.evidence(&options),"bot":bot,"outputRule":output_rule});
        let display = checked.display(&options, file, &output_rule);
        approval = Some(MapApproval { manager_task_id, evidence, display });
        let Manager::Durable { config: manager, .. } = checked.manager else { unreachable!("durable chief scope") };
        Target::Map { file: file.clone(), map: json!(checked.run.map), manager }
    } else {
        if manager_task_id.is_some() { return Err(invalid("only a Map Bot accepts a manager Task")); }
        if let Some(script) = bot.script {
            let prepared = crate::runs::scripts::prepare_script(state, &script).map_err(invalid)?;
            Target::Script { script, prepared }
        } else {
            let id = bot.task_id.as_deref().ok_or_else(|| invalid("Bot has no execution target"))?;
            native_target(state, id, bot.name.clone(), ExecutionRole::Standalone, true).await?
        }
    };
    Ok(Plan { root: chat.id.clone(), id, origin: Origin::Chief, bot_id: Some(bot_id), bot_title: bot.name, parent: None,
        target, request, background: None, text_parameters: Default::default(), zone_id, material_zone: cwd.clone(), cwd,
        output_rule, auto_approved: true, end_node: false, grant: None, approval, preview_run: Some(chat.run_id.clone()) })
}

pub(super) fn scheduler_plan(id: &str, file: &str, map: WorkflowMap, zone: &str, manager: ManagerConfig, request: WorkflowInput) -> Plan {
    let cwd = manager.cwd.clone();
    let output_rule = map.map_output_rule.as_ref().into_iter().flat_map(|rule| &rule.files).map(|file| OutputRule { id: file.id.clone() }).collect();
    Plan { id: id.to_owned(), root: id.to_owned(), origin: Origin::Scheduler, bot_id: None, bot_title: map.title.clone(), parent: None,
        target: Target::Map { file: file.to_owned(), map: json!(map), manager }, request, background: None,
        text_parameters: Default::default(), zone_id: zone.to_owned(), material_zone: cwd.clone(), cwd, output_rule,
        auto_approved: true, end_node: false, grant: None, approval: None, preview_run: None }
}

pub(super) async fn node_plan(state: &AppState, map_plan: Plan, parent: NodeOwner, mut request: WorkflowInput, selected_zone: Option<String>) -> Result<Plan> {
    let map = map_plan.map()?;
    let node = &map.nodes.get(&parent.node_id).ok_or_else(|| invalid("node is absent from frozen Map"))?.0;
    checked_ids(request.parameters.keys().chain(request.files.iter().map(|f| &f.id)))?;
    for binding in &request.files { crate::runs::preflight::check_input_file(&binding.path).map_err(invalid)?; }
    for rule in &node.input_rule {
        if let InputRule::File { id, path, zone_id } = rule {
            if request.parameters.contains_key(id) || request.files.iter().any(|binding| &binding.id == id) { return Err(invalid("static input cannot be overridden")); }
            let (source_id, root) = match zone_id {
                Some(id) => (id, scheduler::registered_dispatch_root(state, id).await.map_err(invalid)?),
                None => (&map_plan.zone_id, map_plan.cwd.clone()),
            };
            let path = crate::zones::browse::checked_file(&root, path).map_err(|e| invalid(e.message()))?;
            request.files.push(Binding { id: id.clone(), path, zone_id: Some(source_id.clone()) });
        }
    }
    let (zone_id, cwd) = if let Some(id) = node.zone.fixed() {
        if selected_zone.as_deref().is_some_and(|selected| selected != id) { return Err(invalid("fixed zone cannot be overridden")); }
        (id.to_owned(), scheduler::registered_dispatch_root(state, id).await.map_err(invalid)?)
    } else if let Some(id) = node.zone.input_id() {
        if selected_zone.is_some() { return Err(invalid("input-selected zone cannot be overridden")); }
        let binding = request.files.iter().find(|binding| binding.id == id).ok_or_else(|| invalid("dynamic zone input is missing"))?;
        scheduler::input_dispatch_zone(state, &binding.resolved()).await.map_err(invalid)?
    } else {
        let id = selected_zone.ok_or_else(|| invalid("dynamic node requires a registered zone"))?;
        let root = scheduler::registered_dispatch_root(state, &id).await.map_err(invalid)?;
        (id, root)
    };
    if request.input.is_empty() { request.input.clone_from(&node.input); }
    let bot = bots::resolve_bot(&state.bot_directory, &node.bot_id).map_err(|e| invalid(e.message))?;
    let target = if let Some(script) = &bot.script {
        if node.end_node || !node.auto_approved || node.auto_close || node.manager_task_id.is_some() { return Err(invalid("invalid script node policy")); }
        Target::Script { script: script.clone(), prepared: crate::runs::scripts::prepare_script(state, script).map_err(invalid)? }
    } else if let Some(file) = &bot.map_file {
        if node.end_node { return Err(invalid("nested Map cannot be an end node")); }
        let id = node.manager_task_id.as_deref().ok_or_else(|| invalid("nested Map requires a manager Task"))?;
        let options = map_options(id, &zone_id, &request);
        let checked = launch::inspect(state, file, None, &options, Scope::ParentDurable, Some(request.clone()), &node.output_rule).await.map_err(preflight)?;
        crate::scheduler::maps::check_child_interface(&checked.run.map, file, &node.input_rule, &node.output_rule).map_err(|e| invalid(e.message))?;
        let Manager::Durable { config: manager, .. } = checked.manager else { unreachable!("durable child scope") };
        Target::Map { file: file.clone(), map: json!(checked.run.map), manager }
    } else {
        if node.manager_task_id.is_some() { return Err(invalid("Task Bot cannot specify a manager")); }
        let id = bot.task_id.as_deref().ok_or_else(|| invalid("node Bot has no execution target"))?;
        let role = if node.end_node { ExecutionRole::Standalone } else { ExecutionRole::Node };
        native_target(state, id, node.title.clone(), role, false).await?
    };
    let mut background = map_plan.background.unwrap_or_default();
    if !map_plan.request.input.is_empty() {
        use std::fmt::Write as _;
        if !background.is_empty() { background.push_str("\n\n"); }
        write!(background, "Map {} request:\n{}", parent.call_id, map_plan.request.input).expect("formatting into a String");
    }
    let background = (!background.is_empty()).then_some(background);
    let text_parameters = node.input_rule.iter().filter_map(|rule| match rule {
        InputRule::Run { id, run_file_ref } if map.input_files().iter().any(|file| file.id == *run_file_ref
            && matches!(file.parameters, Some(MapParameterFormat::Text))) => Some(id.clone()),
        _ => None,
    }).collect();
    Ok(Plan { id: identity()?, root: map_plan.root, origin: Origin::Parent, bot_id: Some(bot.id), bot_title: bot.name,
        parent: Some(parent), target, request, background, text_parameters, zone_id, cwd, material_zone: map_plan.cwd,
        output_rule: node.output_rule.clone(), auto_approved: node.auto_approved, end_node: node.end_node, grant: None, approval: None, preview_run: None })
}

pub(super) async fn visible_bots(state: &AppState) -> Result<Value> {
    let catalog = bots::list_bots(state.clone()).await.map_err(|e| invalid(e.message))?;
    Ok(json!({"bots":catalog.bots.into_iter().filter(|bot| bot.visible).filter_map(|bot| {
        let kind = if bot.map_file.is_some() { "map" } else if bot.task_id.is_some() { "task" } else if bot.script.is_some() { "script" } else { return None; };
        let mut value = json!(bot);
        value["kind"] = kind.into();
        value["title"] = bot.name.into();
        Some(value)
    }).collect::<Vec<_>>() }))
}
