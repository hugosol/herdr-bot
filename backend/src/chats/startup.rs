//! Launch a new Chat or restore a selected native conversation. Business
//! persistence and public progress belong to the callers, not to the launch.

use std::{future::{Future, ready}, sync::Arc, time::Instant};

use crate::{
    herdr::{AgentTarget, HerdrError,
        herdr_host::{AgentHost, LaunchRequest, LaunchResult, StartError, Terminal},
        launch::{Launch, LaunchRole, Launches}},
    tasks::{Task, catalog::ResolvedPreset},
};

use super::{ChatLaunchEffect, history::{LaunchOptions, LaunchOrigin, RecordSelector, TaskLaunch}};

pub(crate) struct LaunchSelection<'a> {
    pub(crate) send_initial_message: bool,
    pub(crate) role: LaunchRole,
    pub(crate) zone_id: Option<&'a str>,
    pub(crate) chat_name_rule: Option<&'a str>,
    pub(crate) input: Option<String>,
    pub(crate) skill_args: Option<String>,
    pub(crate) retro: Option<RecordSelector>,
    pub(crate) origin: Option<LaunchOrigin>,
}

pub(crate) struct Destination<'a> {
    pub(crate) workspace: Option<&'a str>,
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
    let result = host.launch(LaunchRequest {
        workspace: destination.workspace, cwd: destination.cwd, title: destination.title,
        kind: destination.kind, args, bootstrap: launch.bootstrap(connect_bot_entrypoint),
        on_bound: Box::new(|proof| {
            launch.bind_proof(proof);
            match launch.target().as_ref().and_then(|target| target.terminal()) {
                Some(terminal) => Box::pin(progress(Progress::Tab(terminal))),
                None => Box::pin(ready(())),
            }
        }),
    }).await;
    match result {
        // Admission independently proves startup. Continue through the same
        // identity, liveness and readiness gates; never repeat the host call.
        Err((_, ChatLaunchEffect::Unknown)) if launch.recover_lost_receipt().await => Ok(ChatLaunchEffect::Started),
        other => other,
    }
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
    pub(crate) cwd: String,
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
        TaskStartError { kind, effect: launch.start_effect(effect), admitted: launch.admitted_session() }
    };
    let effect = start(host, &destination, &args, &launch, connect_bot, &mut progress).await
        .map_err(|(error, effect)| failed(TaskStartFailure::Start(error), effect))?;
    let deadline = launch.readiness_deadline();
    progress(Progress::Started(launch.start_effect(effect))).await;
    let (cwd, chat_id) = launch.admitted(deadline).await.map_err(|error| failed(TaskStartFailure::Admission(error), effect))?;
    Ok(StartedTask { launch, deadline, chat_id, cwd })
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
        if let Ok(stamp) = self.launch.admission_stamp(&self.chat_id) {
            self.launch.sessions().warn_initial_input(stamp, message).await;
        }
    }

    pub(crate) async fn submit_initial(&self, input: crate::sessions::input::Input<'_>) -> Result<crate::sessions::input::Receipt, crate::sessions::input::InputError> {
        let stamp = self.launch.admission_stamp(&self.chat_id).map_err(|_| crate::sessions::input::InputError::Unavailable)?;
        self.launch.sessions().send_initial(stamp, input).await
    }
}

pub(crate) struct RestoreError {
    pub(crate) kind: RestoreFailure,
    pub(crate) target: Option<Arc<dyn AgentTarget>>,
    pub(crate) effect: ChatLaunchEffect,
}

pub(crate) enum RestoreFailure {
    Start(StartError),
    Confirm(HerdrError),
    Focus(HerdrError),
}

pub(crate) struct Restored {
    pub(crate) target: Option<Arc<dyn AgentTarget>>,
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
        .map_err(|error| RestoreError {
            kind: RestoreFailure::Start(StartError::Tab(error)), target: None, effect: ChatLaunchEffect::NotStarted,
        })?;
    args.extend([if destination.kind == "omp" { "--resume" } else { "--session" }.into(), load.to_owned()]);
    let failed = |kind, effect| RestoreError {
        kind, target: launch.target(), effect: launch.start_effect(effect),
    };
    let effect = start(host, &destination, &args, &launch, &connect_bot_entrypoint, &mut |_| ready(())).await
        .map_err(|(error, effect)| failed(RestoreFailure::Start(error), effect))?;
    let native = launch.restored().await.map_err(|error| failed(RestoreFailure::Confirm(error), effect))?;
    let target = launch.target().filter(|target| target.supports_focus());
    if let Some(target) = &target {
        if let Err(error) = target.focus().await {
            if let Ok(stamp) = launch.admission_stamp(chat_id) {
                launch.sessions().warn_host_control(stamp, "会话已恢复，但终端定位失败。请手动切到原生终端继续。").await;
            }
            return Err(failed(RestoreFailure::Focus(error), ChatLaunchEffect::Started));
        }
    }
    Ok(Restored { target, actual_cwd: native.cwd, session_id: native.session_id, session_file: native.session_file })
}


