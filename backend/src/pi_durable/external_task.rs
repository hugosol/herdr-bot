use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{
    AppState,
    chats::startup::{self, Destination, LaunchSelection, StartError, StartedTask, TaskStartFailure},
    herdr::{AgentLaunchEffect, launch::LaunchRole, placement::Scenario},
    runs::launch::DurableInput,
    scheduler::maps::OutputRule,
    tasks::{Task, TaskType, catalog::{ExecutionRole, ExtensionScope, ResolvedPreset}},
};

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct PreparedTask {
    task: Task,
    preset: ResolvedPreset,
    prompt: String,
    title: String,
}

#[derive(Clone, Copy)]
pub(super) enum Purpose { Delegated, Node, EndNode }

pub(super) struct Input<'a> {
    pub(super) purpose: Purpose,
    pub(super) zone_id: &'a str,
    pub(super) cwd: &'a str,
    pub(super) background: Option<&'a str>,
    pub(super) request: &'a DurableInput,
    pub(super) output_rule: &'a [OutputRule],
}

pub(super) struct StartFailure {
    pub(super) message: String,
    pub(super) started_or_unknown: bool,
    pub(super) chat_id: Option<String>,
}

impl PreparedTask {
    pub(super) async fn resolve(state: &AppState, id: &str, title: String, purpose: Purpose) -> Result<Self, String> {
        let task = state.tasks.get(id).await.map_err(|e| e.message())?;
        if task.task_type != TaskType::Normal { return Err("Task role does not match the Bot target".into()); }
        task.agent.require_herdr().map_err(|e| e.message())?;
        let catalog = state.tasks.catalog().map_err(|e| e.message())?;
        let prompt = state.prompts.task(&task.trigger.prompt, None, "", &[]).map_err(|error| error.to_string())?;
        let scope = match purpose {
            Purpose::Delegated => ExtensionScope::from(ExecutionRole::Standalone).with_chief_report(),
            Purpose::Node => ExtensionScope::from(ExecutionRole::Node),
            Purpose::EndNode => ExtensionScope::from(ExecutionRole::Standalone),
        };
        let mut preset = catalog.resolve_for_scope(&task, scope).map_err(|e| e.message())?;
        crate::herdr::native_status::select_host(&state.herdr, &mut preset.env);
        preset.env.check_entrypoints()?;
        preset.env.suite_args = state.tasks.prepare_environment(&task).map_err(|e| e.message())?;
        Ok(Self { task, preset, prompt, title })
    }

    /// The exact work input a node Chat receives, rebuilt identically when it is submitted later.
    pub(super) fn text(&self, purpose: Purpose, background: Option<&str>, request: &DurableInput, output_rule: &[OutputRule]) -> String {
        let note = match purpose {
            Purpose::Delegated => "You are directly delegated by the chief. Use chief-report to hand off results.",
            Purpose::Node => "You are a workflow node. Use node context, approve according to the frozen mode, then report results and declared output files.",
            Purpose::EndNode => "This is the end node. Do not use node approval or report.",
        };
        let files = request.files.iter().map(|entry| entry.resolved()).collect::<Vec<_>>();
        let input = json!({"title":self.title,"background":background,"input":request.input,"parameters":request.parameters,"files":files,"outputRule":output_rule});
        let text = format!("{}\n\n{note}\n\n{}", self.prompt, serde_json::to_string_pretty(&input).expect("JSON business input"));
        if let Some(skill) = &self.preset.trigger.native_skill { format!("/skill:{skill}\n{text}") } else { text }
    }

    pub(super) async fn start<'a>(&self, state: &'a AppState, input: Input<'_>) -> Result<(StartedTask<'a>, String), StartFailure> {
        let before = |message| StartFailure { message, started_or_unknown: false, chat_id: None };
        let Input { purpose, zone_id, cwd, background, request, output_rule } = input;
        let scenario = match purpose {
            Purpose::Delegated => Scenario::ChiefDelegatedTask { cwd },
            Purpose::Node | Purpose::EndNode => Scenario::Chat { cwd, workspace_name: state.herdr.workspace_name() },
        };
        crate::zones::browse::checked_root(cwd).map_err(|e| before(e.message()))?;
        self.preset.env.check_entrypoints().map_err(before)?;
        let mapping = scenario.directory(&state.herdr).await.map_err(|e| before(e.message()))?;
        let workspace = mapping.workspace(&state.herdr).await.map_err(|e| before(e.message()))?.workspace;
        let text = self.text(purpose, background, request, output_rule);
        let name = crate::chats::render_chat_name(&self.task.chat_name, cwd, &self.task, &crate::chats::new_chat_no());
        let started = startup::start_task(&state.herdr, &state.launches,
            Destination { workspace: &workspace.id, cwd: Some(cwd), title: &name, kind: self.task.agent.label() }, &self.preset, &self.task,
            LaunchSelection { role: LaunchRole::Business, zone_id: Some(zone_id), workspace_name: workspace.label,
                workspace_target: None, chat_name_rule: Some(&self.task.chat_name), input: Some(request.input.clone()), retro: None,
                origin: None },
            |_| std::future::ready(())).await.map_err(|error| {
                let herdr = match error.kind { TaskStartFailure::Start(StartError::Tab(e) | StartError::Agent { error: e, .. }) | TaskStartFailure::Admission(e) => e };
                StartFailure { message: herdr.message(), started_or_unknown: error.effect != AgentLaunchEffect::NotStarted,
                    chat_id: error.admitted.map(|(chat_id, _)| chat_id) }
            })?;
        Ok((started, text))
    }
}
