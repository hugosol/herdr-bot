//! Launch a new Chat or restore a selected native conversation. Business
//! persistence and public progress belong to the callers, not to the launch.

use std::{future::{Future, ready}, sync::Arc, time::Instant};

use crate::{
    herdr::{AgentTarget, HerdrError, NativeSession,
        herdr_host::{AgentHost, LaunchRequest, LaunchResult, StartError, Terminal},
        launch::{Launch, LaunchRole, Launches}, placement::WorkspaceTarget},
    tasks::{Task, catalog::ResolvedPreset},
};

use super::{ChatLaunchEffect, history::{LaunchOptions, LaunchOrigin, RecordSelector, TaskLaunch}};

pub(crate) struct LaunchSelection<'a> {
    pub(crate) send_initial_message: bool,
    pub(crate) role: LaunchRole,
    pub(crate) zone_id: Option<&'a str>,
    pub(crate) workspace_name: String,
    pub(crate) workspace_target: Option<WorkspaceTarget>,
    pub(crate) chat_name_rule: Option<&'a str>,
    pub(crate) input: Option<String>,
    pub(crate) skill_args: Option<String>,
    pub(crate) retro: Option<RecordSelector>,
    pub(crate) origin: Option<LaunchOrigin>,
}

pub(crate) struct Destination<'a> {
    pub(crate) workspace: &'a str,
    pub(crate) cwd: Option<&'a str>,
    pub(crate) title: &'a str,
    pub(crate) kind: &'static str,
}

pub(crate) enum Progress<'a> {
    Tab(Terminal<'a>),
    /// The host returned; waiting for native identity and Chat admission.
    Started(ChatLaunchEffect),
}

async fn start<F: Future<Output = ()> + Send>(
    host: Arc<dyn AgentHost>, destination: &Destination<'_>, args: &[String], launch: &Launch,
    connect_bot_entrypoint: &str, progress: &mut (impl FnMut(Progress<'_>) -> F + Send),
) -> LaunchResult {
    host.launch(LaunchRequest {
        workspace: Some(destination.workspace), cwd: destination.cwd, title: destination.title,
        kind: destination.kind, args, bootstrap: launch.bootstrap(connect_bot_entrypoint),
        on_target: &mut |target| {
            launch.bind_target(Arc::clone(target));
            match target.terminal() {
                Some(terminal) => Box::pin(progress(Progress::Tab(terminal))),
                None => Box::pin(ready(())),
            }
        },
    }).await
}

pub(crate) struct TaskStartError {
    pub(crate) kind: TaskStartFailure,
    pub(crate) admitted: Option<(String, String)>,
    pub(crate) effect: ChatLaunchEffect,
}

pub(crate) enum TaskStartFailure { Start(StartError), Admission(HerdrError) }

pub(crate) struct StartedTask {
    launch: Launch,
    deadline: Instant,
    chat_id: String,
    pub(crate) target: Arc<dyn AgentTarget>,
    pub(crate) identity: NativeSession,
}

pub(crate) async fn start_task<F: Future<Output = ()> + Send>(
    host: Arc<dyn AgentHost>, launches: &Arc<Launches>, destination: Destination<'_>, preset: &ResolvedPreset,
    task: &Task, selection: LaunchSelection<'_>, mut progress: impl FnMut(Progress<'_>) -> F + Send,
) -> Result<StartedTask, TaskStartError> {
    let connect_bot = preset.env.extensions.iter().find(|extension| extension.is_connect_bot())
        .and_then(|extension| extension.entrypoint.to_str())
        .ok_or_else(|| TaskStartError {
            kind: TaskStartFailure::Start(StartError::Tab(HerdrError::NotStarted("缺少可用的 connect-bot 固定入口".into()))),
            admitted: None,
            effect: ChatLaunchEffect::NotStarted,
        })?;
    let args = super::agent_launch_args(&preset.env, Some(&preset.trigger));
    let launch = launches.begin_task(destination.kind, destination.cwd, TaskLaunch {
        title: destination.title.to_owned(),
        workspace: destination.workspace.to_owned(),
        task_id: task.id.clone(),
        options: LaunchOptions {
            send_initial_message: selection.send_initial_message,
            agent: task.agent,
            task_type: task.task_type,
            role: preset.role,
            trigger: task.trigger.clone(),
            provider_model: preset.trigger.provider_model.clone(),
            suite: task.env.suite.clone(),
            zone_id: selection.zone_id.map(str::to_owned),
            workspace_name: selection.workspace_name,
            workspace_target: selection.workspace_target,
            chat_name_rule: selection.chat_name_rule.map(str::to_owned),
            input: selection.input,
            skill_args: selection.skill_args,
            retro: selection.retro,
            origin: selection.origin,
        },
    }, selection.role, preset.env.has_business_tools()).map_err(|error| TaskStartError {
        kind: TaskStartFailure::Start(StartError::Tab(error)), admitted: None, effect: ChatLaunchEffect::NotStarted,
    })?;
    let failed = |kind, effect| {
        let (verified_start, admitted) = launch.start_evidence();
        // A verified native owner is proof even before Chat admission.
        let effect = if verified_start { ChatLaunchEffect::Started } else { effect };
        TaskStartError { kind, effect, admitted }
    };
    let (target, effect) = start(host, &destination, &args, &launch, connect_bot, &mut progress).await
        .map_err(|(error, effect)| failed(TaskStartFailure::Start(error), effect))?;
    let deadline = launch.readiness_deadline();
    progress(Progress::Started(effect)).await;
    let (identity, chat_id) = launch.admitted(deadline).await.map_err(|error| failed(TaskStartFailure::Admission(error), effect))?;
    Ok(StartedTask { launch, deadline, chat_id, target, identity })
}

impl StartedTask {
    pub(crate) fn chat_id(&self) -> &str { &self.chat_id }

    pub(crate) async fn require_admission(&self) -> Result<(), HerdrError> {
        self.launch.require_admission(&self.chat_id).await
    }

    pub(crate) async fn ready(&self) -> Result<(), HerdrError> {
        self.launch.ready(&self.chat_id, self.deadline).await
    }

    pub(crate) fn initial_input(&self) -> &str { self.launch.options().input.as_deref().unwrap_or_default() }

    pub(crate) fn skill_args(&self) -> &str { self.launch.options().skill_args.as_deref().unwrap_or_default() }

    pub(crate) async fn warn_initial_input(&self, message: &str) {
        self.launch.warn_initial_input(message).await;
    }

    pub(crate) async fn submit_initial(&self, input: crate::sessions::input::Input<'_>) -> Result<crate::sessions::input::Receipt, crate::sessions::input::InputError> {
        self.launch.submit_initial(self.target.as_ref(), input).await
    }
}

pub(crate) enum RestoreError {
    Start { error: StartError, effect: ChatLaunchEffect },
    Unconfirmed { target: Arc<dyn AgentTarget>, detail: String },
    Confirm { target: Arc<dyn AgentTarget>, error: HerdrError },
    Focus { target: Arc<dyn AgentTarget>, error: HerdrError },
}

pub(crate) struct Restored {
    pub(crate) target: Arc<dyn AgentTarget>,
    pub(crate) actual_cwd: String,
    pub(crate) session_id: String,
    pub(crate) session_file: Option<String>,
}

pub(crate) struct RestoreEnvironment {
    pub(crate) business: bool,
    pub(crate) chief: bool,
    pub(crate) args: Vec<String>,
    pub(crate) connect_bot_entrypoint: String,
}

pub(crate) async fn restore(
    host: Arc<dyn AgentHost>, launches: &Arc<Launches>, destination: Destination<'_>,
    chat_id: &str, id: &str, load: &str, RestoreEnvironment { mut args, connect_bot_entrypoint, business, chief }: RestoreEnvironment,
) -> Result<Restored, RestoreError> {
    let file = std::path::Path::new(load).is_absolute().then_some(load);
    let launch = launches.begin_restore(chat_id, destination.kind, destination.cwd, id, file, business, chief)
        .map_err(|error| RestoreError::Start { error: StartError::Tab(error), effect: ChatLaunchEffect::NotStarted })?;
    args.extend([if destination.kind == "omp" { "--resume" } else { "--session" }.into(), load.to_owned()]);
    let (target, _) = start(host, &destination, &args, &launch, &connect_bot_entrypoint, &mut |_| ready(())).await
        .map_err(|(error, effect)| RestoreError::Start { error, effect })?;
    let native = match launch.restored().await {
        Ok(native) => native,
        Err(error @ HerdrError::Timeout(_)) => return Err(RestoreError::Unconfirmed { target, detail: error.message() }),
        Err(error) => return Err(RestoreError::Confirm { target, error }),
    };
    target.focus().await.map_err(|error| RestoreError::Focus { target: target.clone(), error })?;
    Ok(Restored { target, actual_cwd: native.cwd, session_id: native.session_id, session_file: native.session_file })
}


