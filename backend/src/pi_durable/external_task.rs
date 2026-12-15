use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{
    AppState,
    herdr::herdr_host::StartError,
    chats::startup::{self, Destination, LaunchSelection, StartedTask, TaskStartFailure},
    herdr::{launch::LaunchRole, placement::Scenario},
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    skill_args: Option<String>,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
pub(super) enum Purpose { Node, EndNode }

#[derive(Deserialize, Serialize)]
pub(super) struct Work {
    purpose: Purpose,
    instructions: String,
    skill: Option<String>,
    skill_args: Option<String>,
}

impl Work {
    pub(super) async fn submit(&self, state: &AppState, chat_id: &str) -> Result<(), String> {
        use crate::sessions::input::{Input, InputError, Receipt, Recipient};
        let recipient = match self.purpose {
            Purpose::EndNode => Recipient::Chat(chat_id),
            Purpose::Node => Recipient::Business(chat_id),
        };
        let input = match self.skill.as_deref() {
            Some(name) => Input::Skill { name, args: self.skill_args.as_deref().unwrap_or_default(), instructions: &self.instructions },
            None => Input::Text(&self.instructions),
        };
        match state.sessions.send_current(recipient, input).await {
            Ok(Receipt::Submitted) => Ok(()),
            Ok(Receipt::Rejected { reason }) => Err(format!("Node Chat started; work input rejected: {reason}")),
            Err(InputError::Unavailable) => Err("Node Chat started; no current input receiver, work not submitted".into()),
            Err(InputError::Rejected) => Err("Node Chat started; invalid work input, not submitted".into()),
            Ok(Receipt::Unknown) | Err(InputError::Unknown) => Err("Node Chat started; work input outcome unknown, not repeated".into()),
        }
    }
}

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
    pub(super) chat_id: Option<String>,
}

impl PreparedTask {
    pub(super) async fn resolve(state: &AppState, id: &str, title: String, skill_args: Option<String>, purpose: Purpose) -> Result<Self, String> {
        let task = state.tasks.get(id).await.map_err(|e| e.message())?;
        if task.task_type != TaskType::Normal { return Err("Task role does not match the Bot target".into()); }
        task.agent.require_herdr().map_err(|e| e.message())?;
        let catalog = state.tasks.catalog().map_err(|e| e.message())?;
        let prompt = state.prompts.task(&task.trigger.prompt, "", &[]).map_err(|error| error.to_string())?;
        let scope = match purpose {
            Purpose::Node => ExtensionScope::from(ExecutionRole::Node),
            Purpose::EndNode => ExtensionScope::from(ExecutionRole::Standalone),
        };
        let mut preset = catalog.resolve_for_scope(&task, scope).map_err(|e| e.message())?;
        crate::herdr::native_status::select_host(&state.herdr, &mut preset.env);
        preset.env.check_entrypoints()?;
        preset.env.suite_args = state.tasks.prepare_environment(&task).map_err(|e| e.message())?;
        if skill_args.is_some() && preset.trigger.native_skill.is_none() {
            return Err("skill_args requires an initial Skill on the node Task".into());
        }
        Ok(Self { task, preset, prompt, title, skill_args })
    }

    fn text(&self, purpose: Purpose, background: Option<&str>, request: &DurableInput, output_rule: &[OutputRule]) -> String {
        let note = match purpose {
            Purpose::Node => "You are a workflow node. Use node context, approve according to the frozen mode, then report results and declared output files.",
            Purpose::EndNode => "This is the end node. Do not use node approval or report.",
        };
        let files = request.files.iter().map(|entry| entry.resolved()).collect::<Vec<_>>();
        let input = json!({"title":self.title,"background":background,"input":request.input,"parameters":request.parameters,"files":files,"outputRule":output_rule});
        format!("{}\n\n{note}\n\n{}", self.prompt, serde_json::to_string_pretty(&input).expect("JSON business input"))
    }

    pub(super) async fn start(self, state: &AppState, input: Input<'_>) -> Result<(StartedTask, Work), StartFailure> {
        let before = |message| StartFailure { message, chat_id: None };
        let Input { purpose, zone_id, cwd, background, request, output_rule } = input;
        let scenario = match purpose {
            Purpose::Node | Purpose::EndNode => Scenario::Chat { cwd, workspace_name: state.herdr.workspace_name() },
        };
        crate::zones::browse::checked_root(cwd).map_err(|e| before(e.message()))?;
        self.preset.env.check_entrypoints().map_err(before)?;
        let mapping = scenario.directory(&state.herdr).await.map_err(|e| before(e.message()))?;
        let workspace = mapping.workspace(&state.herdr).await.map_err(|e| before(e.message()))?.workspace;
        let (workspace_id, workspace_name) = workspace.map(|w| (Some(w.id), w.label)).unwrap_or_default();
        let text = self.text(purpose, background, request, output_rule);
        let name = crate::chats::render_chat_name(&self.task.chat_name, cwd, &self.task, &crate::chats::new_chat_no());
        let started = startup::start_task(state.herdr.agent_host(), &state.launches,
            Destination { workspace: workspace_id.as_deref(), cwd: Some(cwd), title: &name, kind: self.task.agent.label() }, &self.preset, &self.task,
            LaunchSelection { role: match purpose { Purpose::Node => LaunchRole::Business, Purpose::EndNode => LaunchRole::Standalone },
                zone_id: Some(zone_id), workspace_name,
                workspace_target: None, chat_name_rule: Some(&self.task.chat_name), input: Some(request.input.clone()), retro: None,
                send_initial_message: true, skill_args: self.skill_args.clone(), origin: None },
            |_| std::future::ready(())).await.map_err(|error| {
                let herdr = match error.kind { TaskStartFailure::Start(StartError::Tab(e) | StartError::Agent(e)) | TaskStartFailure::Admission(e) => e };
                StartFailure { message: herdr.message(), chat_id: error.admitted.map(|(chat_id, _)| chat_id) }
            })?;
        Ok((started, Work { purpose, instructions: text, skill: self.preset.trigger.native_skill, skill_args: self.skill_args }))
    }
}
