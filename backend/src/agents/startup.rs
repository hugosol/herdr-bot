//! Launch a new Agent or restore a selected native conversation. Business
//! persistence and public progress belong to the callers, not to the launch.

use std::{future::{Future, ready}, sync::Arc, time::Instant};

use crate::{
    herdr::{AgentTarget, HerdrError,
        herdr_host::{AgentHost, LaunchRequest, LaunchResult, StartError},
        launch::{Launch, LaunchRole, Launches}},
    tasks::{Task, catalog::ResolvedPreset},
};

use super::{HarnessStartOutcome, history::{LaunchOptions, LaunchOrigin, RecordSelector, TaskLaunch}};

pub(crate) struct LaunchSelection<'a> {
    pub(crate) events: Option<Arc<super::progress::NativeEvents>>,
    pub(crate) send_initial_message: bool,
    pub(crate) role: LaunchRole,
    pub(crate) dock_id: Option<&'a str>,
    pub(crate) quick_title: Option<String>,
    pub(crate) input: Option<String>,
    pub(crate) skill_args: Option<String>,
    pub(crate) retro: Option<RecordSelector>,
    pub(crate) origin: Option<LaunchOrigin>,
}

pub(crate) struct Destination<'a> {
    pub(crate) cwd: Option<&'a str>,
    pub(crate) title: &'a str,
    pub(crate) kind: &'static str,
}

async fn start(
    host: Arc<dyn AgentHost>, destination: &Destination<'_>, args: &[String], launch: &Launch,
    connect_argo_entrypoint: &str,
) -> LaunchResult {
    let result = host.launch(LaunchRequest {
        cwd: destination.cwd, title: destination.title,
        kind: destination.kind, args, bootstrap: launch.bootstrap(connect_argo_entrypoint),
        on_bound: Box::new(|proof| {
            launch.bind_proof(proof);
            Box::pin(ready(()))
        }),
    }).await;
    match result {
        // Admission independently proves startup. Continue through the same
        // identity, liveness and readiness gates; never repeat the host call.
        Err((_, HarnessStartOutcome::Unknown)) if launch.recover_lost_receipt().await => Ok(HarnessStartOutcome::Started),
        other => other,
    }
}

pub(crate) struct TaskStartError {
    pub(crate) kind: TaskStartFailure,
    pub(crate) admitted: Option<(String, String)>,
    pub(crate) effect: HarnessStartOutcome,
}

pub(crate) enum TaskStartFailure { Start(StartError), Admission(HerdrError) }

pub(crate) struct StartedTask {
    launch: Launch,
    deadline: Instant,
    agent_id: String,
    pub(crate) cwd: String,
}

pub(crate) async fn start_task<F: Future<Output = ()> + Send>(
    host: Arc<dyn AgentHost>, launches: &Arc<Launches>, destination: Destination<'_>, preset: &ResolvedPreset,
    task: &Task, selection: LaunchSelection<'_>, progress: impl FnOnce(HarnessStartOutcome) -> F + Send,
) -> Result<StartedTask, TaskStartError> {
    let connect_argo = preset.env.extensions.iter().find(|extension| extension.is_connect_argo())
        .and_then(|extension| extension.entrypoint.to_str())
        .ok_or_else(|| TaskStartError {
            kind: TaskStartFailure::Start(StartError::Tab(HerdrError::NotStarted("缺少可用的 connect-argo 固定入口".into()))),
            admitted: None,
            effect: HarnessStartOutcome::NotStarted,
        })?;
    let args = super::agent_launch_args(&preset.env, Some(&preset.trigger));
    let launch = launches.begin_task(destination.kind, destination.cwd, TaskLaunch {
        title: destination.title.to_owned(),
        task_id: task.id.clone(),
        options: LaunchOptions {
            send_initial_message: selection.send_initial_message,
            harness: task.harness,
            task_type: task.task_type,
            role: preset.role,
            trigger: task.trigger.clone(),
            provider_model: preset.trigger.provider_model.clone(),
            suite: task.env.suite.clone(),
            dock_id: selection.dock_id.map(str::to_owned),
            quick_title: selection.quick_title,
            input: selection.input,
            skill_args: selection.skill_args,
            retro: selection.retro,
            origin: selection.origin,
        },
    }, selection.role, preset.env.has_business_tools(), selection.events).map_err(|error| TaskStartError {
        kind: TaskStartFailure::Start(StartError::Tab(error)), admitted: None, effect: HarnessStartOutcome::NotStarted,
    })?;
    let failed = |kind, effect| {
        TaskStartError { kind, effect: launch.start_effect(effect), admitted: launch.admitted_session() }
    };
    let effect = start(host, &destination, &args, &launch, connect_argo).await
        .map_err(|(error, effect)| failed(TaskStartFailure::Start(error), effect))?;
    let deadline = launch.readiness_deadline();
    progress(launch.start_effect(effect)).await;
    let (cwd, agent_id) = launch.admitted(deadline).await.map_err(|error| failed(TaskStartFailure::Admission(error), effect))?;
    Ok(StartedTask { launch, deadline, agent_id, cwd })
}

impl StartedTask {
    pub(crate) fn agent_id(&self) -> &str { &self.agent_id }

    pub(crate) async fn require_admission(&self) -> Result<(), HerdrError> {
        self.launch.require_admission(&self.agent_id).await
    }

    pub(crate) async fn ready(&self) -> Result<(), HerdrError> {
        self.launch.ready(&self.agent_id, self.deadline).await
    }

    pub(crate) fn initial_input(&self) -> &str { self.launch.options().input.as_deref().unwrap_or_default() }

    pub(crate) fn skill_args(&self) -> &str { self.launch.options().skill_args.as_deref().unwrap_or_default() }

    pub(crate) async fn warn_initial_input(&self, message: &str) {
        if let Ok(stamp) = self.launch.admission_stamp(&self.agent_id) {
            self.launch.sessions().warn_initial_input(stamp, message).await;
        }
    }

    pub(crate) async fn submit_initial(&self, input: crate::sessions::input::Input<'_>) -> Result<crate::sessions::input::Receipt, crate::sessions::input::InputError> {
        let stamp = self.launch.admission_stamp(&self.agent_id).map_err(|_| crate::sessions::input::InputError::Unavailable)?;
        self.launch.sessions().send_initial(stamp, input).await
    }
}

pub(crate) struct RestoreError {
    pub(crate) kind: RestoreFailure,
    pub(crate) effect: HarnessStartOutcome,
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
    pub(crate) connect_argo_entrypoint: String,
}

pub(crate) async fn restore(
    host: Arc<dyn AgentHost>, launches: &Arc<Launches>, destination: Destination<'_>,
    agent_id: &str, id: &str, load: &str, RestoreEnvironment { mut args, connect_argo_entrypoint, business, chief }: RestoreEnvironment,
) -> Result<Restored, RestoreError> {
    let file = std::path::Path::new(load).is_absolute().then_some(load);
    let launch = launches.begin_restore(agent_id, destination.kind, destination.cwd, id, file, business, chief)
        .map_err(|error| RestoreError {
            kind: RestoreFailure::Start(StartError::Tab(error)), effect: HarnessStartOutcome::NotStarted,
        })?;
    args.extend([if destination.kind == "omp" { "--resume" } else { "--session" }.into(), load.to_owned()]);
    let failed = |kind, effect| RestoreError {
        kind, effect: launch.start_effect(effect),
    };
    let effect = start(host, &destination, &args, &launch, &connect_argo_entrypoint).await
        .map_err(|(error, effect)| failed(RestoreFailure::Start(error), effect))?;
    let native = launch.restored().await.map_err(|error| failed(RestoreFailure::Confirm(error), effect))?;
    let target = launch.target().filter(|target| target.supports_focus());
    if let Some(target) = &target {
        if let Err(error) = target.focus().await {
            if let Ok(stamp) = launch.admission_stamp(agent_id) {
                launch.sessions().warn_host_control(stamp, "会话已恢复，但终端定位失败。请手动切到原生终端继续。").await;
            }
            return Err(failed(RestoreFailure::Focus(error), HarnessStartOutcome::Started));
        }
    }
    Ok(Restored { target, actual_cwd: native.cwd, session_id: native.session_id, session_file: native.session_file })
}


