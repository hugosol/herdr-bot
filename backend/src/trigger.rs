//! Trigger definitions, background dispatch, and action diagnostics.
mod clock;
pub(crate) mod document;
mod runtime;

use std::{borrow::Cow, collections::BTreeMap, fmt};

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::{AppState, agents::{self, HarnessStartOutcome, messaging}, runs::{self, preflight::RunPreflightRequest, scripts}, scheduler::{JsonObject, bots, maps::{self, ResolvedFile}, object_array}, time_rules::{TimeRule, TimeRuleError}};

pub use clock::{Clock, ClockSample};
pub use runtime::{start, start_with_clock};
pub(crate) use runtime::Runtime;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Definition<'a> {
    id: String,
    #[serde(rename = "name", default, borrow)]
    _name: Cow<'a, str>,
    enabled: bool,
    #[serde(borrow)]
    condition: &'a RawValue,
    action: JsonObject<Action>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Condition<'a> {
    Startup {},
    Once { #[serde(borrow)] at: Cow<'a, str> },
    Cron {
        #[serde(borrow)] expression: Cow<'a, str>,
        #[serde(borrow)] time_zone: Cow<'a, str>,
    },
}

enum Timing {
    Startup,
    Scheduled { kind: &'static str, rule: TimeRule },
}

impl Timing {
    fn parse(raw: &RawValue) -> Result<Self, &'static str> {
        let JsonObject(condition) = serde_json::from_str(raw.get()).map_err(|_| "invalid-condition-fields")?;
        match condition {
            Condition::Startup {} => Ok(Self::Startup),
            Condition::Once { at } => {
                let at = DateTime::parse_from_rfc3339(&at).map_err(|_| "expected-rfc3339-time")?;
                Ok(Self::Scheduled { kind: "once", rule: TimeRule::once(at.to_utc()) })
            }
            Condition::Cron { expression, time_zone } => {
                let rule = TimeRule::cron(&expression, &time_zone).map_err(|error| match error {
                    TimeRuleError::CronFieldCount => "expected-five-cron-fields",
                    TimeRuleError::InvalidCron(_) => "invalid-cron-expression",
                    TimeRuleError::InvalidTimeZone => "expected-iana-time-zone",
                })?;
                Ok(Self::Scheduled { kind: "cron", rule })
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
    CallBot(CallBot),
    SendMessage { input: String },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CallBot {
    bot_id: String,
    snapshot: JsonObject<Snapshot>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Snapshot {
    Task {
        task_id: String,
        launch: JsonObject<TaskLaunchSnapshot>,
        dock_id: String,
        input: String,
        #[serde(deserialize_with = "object_array")]
        file_inputs: Vec<FileInput>,
    },
    Map {
        map_file: String,
        manager_task_id: String,
        dock_id: String,
        input: String,
        #[serde(deserialize_with = "object_array")]
        file_inputs: Vec<FileInput>,
        #[serde(default, deserialize_with = "maps::named_map")]
        parameters: BTreeMap<String, String>,
    },
    Script {
        script: String,
        dock_id: String,
        input: String,
        #[serde(deserialize_with = "object_array")]
        file_inputs: Vec<FileInput>,
    },
}

#[derive(Deserialize)]
#[serde(untagged)]
enum TaskLaunchSnapshot {
    #[cfg(windows)]
    Durable(crate::pi_durable::BotLaunchSnapshot),
    Herdr(agents::AgentLaunchSnapshot),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileInput {
    id: String,
    dock_id: String,
    #[serde(deserialize_with = "parse_file_path")]
    path: crate::docks::browse::RelativeFile,
}

fn parse_file_path<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<crate::docks::browse::RelativeFile, D::Error> {
    let path = Cow::<str>::deserialize(deserializer)?;
    crate::docks::browse::RelativeFile::parse(&path).map_err(|error| serde::de::Error::custom(error.code()))
}

struct Rule {
    enabled: bool,
    timing: Timing,
    action: Action,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

impl Snapshot {
    fn validate(&self) -> Result<(), &'static str> {
        let (dock, files) = match self {
            Self::Task { task_id, dock_id, file_inputs, .. } => {
                if task_id.trim().is_empty() { return Err("task-id-required"); }
                (dock_id, file_inputs)
            }
            Self::Map { map_file, manager_task_id, dock_id, file_inputs, .. } => {
                if !maps::valid_map_file(map_file) { return Err("map-file-invalid"); }
                if manager_task_id.trim().is_empty() { return Err("manager-task-id-required"); }
                (dock_id, file_inputs)
            }
            Self::Script { script, dock_id, file_inputs, .. } => {
                if !maps::valid_relative_file(script) || std::path::Path::new(script).extension().is_none_or(|ext| ext != "ts") {
                    return Err("script-binding-rejected");
                }
                (dock_id, file_inputs)
            }
        };
        if dock.trim().is_empty() { return Err("dock-id-required"); }
        let mut ids = std::collections::HashSet::with_capacity(files.len());
        for file in files {
            if file.id.is_empty() || file.id.trim() != file.id || !ids.insert(file.id.as_str())
                || (!matches!(self, Self::Map { .. }) && !valid_id(&file.id)) {
                return Err("file-input-id-invalid");
            }
            if file.dock_id.trim().is_empty() { return Err("file-input-binding-required"); }
        }
        Ok(())
    }
}

impl Definition<'_> {
    fn initialize(self) -> (String, Result<Rule, &'static str>) {
        let Self { id, enabled, condition, action: JsonObject(action), .. } = self;
        let rule = (|| {
            let timing = Timing::parse(condition)?;
            match &action {
                Action::CallBot(call) => {
                    if call.bot_id.trim().is_empty() { return Err("bot-id-required"); }
                    call.snapshot.0.validate()?;
                }
                Action::SendMessage { input } => {
                    if matches!(timing, Timing::Startup) { return Err("startup-message-not-allowed"); }
                    #[cfg(windows)]
                    if input.len() > crate::pi_durable::MAX_INPUT { return Err("invalid-console-input"); }
                }
            }
            Ok(Rule { enabled, timing, action })
        })();
        (id, rule)
    }
}

enum DefinitionError {
    Invalid(serde_json::Error),
    Rejected(&'static str),
}

struct IdentifiedDefinition {
    id: String,
    rule: Result<Rule, DefinitionError>,
}

impl IdentifiedDefinition {
    fn id(raw: &RawValue) -> Option<String> {
        #[derive(Deserialize)]
        struct Identity { id: String }
        let JsonObject(Identity { id }) = serde_json::from_str(raw.get()).ok()?;
        Some(id)
    }

    fn parse(raw: &RawValue) -> Option<Self> {
        match serde_json::from_str::<JsonObject<Definition>>(raw.get()) {
            Ok(JsonObject(definition)) if valid_id(&definition.id) => {
                let (id, rule) = definition.initialize();
                Some(Self { id, rule: rule.map_err(DefinitionError::Rejected) })
            }
            Ok(_) => None,
            Err(error) => {
                let id = Self::id(raw)?;
                valid_id(&id).then_some(Self { id, rule: Err(DefinitionError::Invalid(error)) })
            }
        }
    }
}

#[derive(serde::Serialize)]
pub(crate) struct ActionError {
    code: &'static str,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    issues: Option<runs::preflight::PreflightFailure>,
}

impl ActionError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), issues: None }
    }
}

impl From<agents::AgentPreparationError> for ActionError {
    fn from(error: agents::AgentPreparationError) -> Self {
        use agents::Error;
        match error.0 {
            Error::Invalid(code, message) | Error::Internal(code, message) => Self::new(code, message),
            Error::Task(error, _) => Self::new(error.code(), error.message()),
            Error::Dock(error) => Self::new(error.code(), error.message()),
            Error::Browse(error) => Self::new(error.code(), error.message()),
            _ => Self::new("agent-preparation-rejected", "无法准备 Trigger Agent。"),
        }
    }
}

impl From<runs::preflight::PreflightFailure> for ActionError {
    fn from(failure: runs::preflight::PreflightFailure) -> Self {
        let code = if failure.has_code("durable-workflow-not-configured") {
            "durable-workflow-not-configured"
        } else {
            "run-preflight-rejected"
        };
        Self { code, message: failure.message(), issues: Some(failure) }
    }
}

enum PreparedCall<'a> {
    Task(agents::BotAgent, &'a agents::AgentLaunchSnapshot),
    #[cfg(windows)]
    Durable(crate::pi_durable::PreparedLaunch),
    Map(String, RunPreflightRequest),
    Script { script: String, dock: String, input: String, files: Vec<ResolvedFile> },
}

async fn resolve_files(state: &AppState, inputs: &[FileInput], for_map: bool) -> Result<Vec<ResolvedFile>, ActionError> {
    let mut files = Vec::with_capacity(inputs.len());
    for file in inputs {
        let root = state.docks.resolve(file.dock_id.trim()).await
            .map_err(|error| ActionError::new(error.code(), error.message()))?;
        let path = file.path.resolve(&root).map_err(|error| ActionError::new(error.code(), error.message()))?;
        // Map preflight checks each binding against the Map's declared public inputs.
        if !for_map {
            runs::preflight::check_input_file(&path).map_err(|message| ActionError::new("file-input-unreadable", message))?;
        }
        files.push(ResolvedFile { id: file.id.clone(), path });
    }
    Ok(files)
}

impl CallBot {
    async fn prepare(&self, state: &AppState) -> Result<PreparedCall<'_>, ActionError> {
        // The Bot identity must still resolve, but its binding belongs to future configurations.
        bots::resolve_bot(&state.bot_directory, &self.bot_id)
            .map_err(|error| ActionError::new(error.code, error.message))?;
        match &self.snapshot.0 {
            Snapshot::Map { map_file, manager_task_id, dock_id, input, file_inputs, parameters } => {
                let files = resolve_files(state, file_inputs, true).await?;
                Ok(PreparedCall::Map(map_file.clone(), RunPreflightRequest {
                    manager_task_id: manager_task_id.clone(), dock: dock_id.clone(), user_input: input.clone(),
                    file_inputs: files, parameters: parameters.clone(),
                }))
            }
            Snapshot::Script { script, dock_id, input, file_inputs } => {
                let files = resolve_files(state, file_inputs, false).await?;
                let dock = state.docks.resolve(dock_id.trim()).await
                    .map_err(|error| ActionError::new(error.code(), error.message()))?;
                crate::docks::browse::checked_root(&dock).map_err(|error| ActionError::new(error.code(), error.message()))?;
                Ok(PreparedCall::Script { script: script.clone(), dock, input: input.clone(), files })
            }
            Snapshot::Task { task_id, launch: JsonObject(launch), dock_id, input, file_inputs } => {
                let send = match launch {
                    TaskLaunchSnapshot::Herdr(options) => options.send_initial_message,
                    #[cfg(windows)]
                    TaskLaunchSnapshot::Durable(options) => options.send_initial_message,
                };
                let files = if send { resolve_files(state, file_inputs, false).await? } else { Vec::new() };
                let task = state.tasks.get(task_id).await.map_err(|error| ActionError::new(error.code(), error.message()))?;
                let input = if send { input.clone() } else { String::new() };
                let agent = agents::BotAgent { task, dock: dock_id.clone(), input, files };
                match launch {
                    TaskLaunchSnapshot::Herdr(options) if agent.task.harness != crate::tasks::Harness::PiDurable => {
                        Ok(PreparedCall::Task(agent, options))
                    }
                    #[cfg(windows)]
                    TaskLaunchSnapshot::Durable(options) if agent.task.harness == crate::tasks::Harness::PiDurable => {
                        Ok(PreparedCall::Durable(crate::pi_durable::prepare_bot(state, agent, options).await?))
                    }
                    _ => Err(ActionError::new("task-launch-harness-mismatch", "Task 发起选项必须与目标 Task 的发起类型匹配。")),
                }
            }
        }
    }
}

impl Action {
    async fn validate_launch(&self, state: &AppState) -> Result<(), ActionError> {
        let Self::CallBot(call) = self else { return Ok(()); };
        match call.prepare(state).await? {
            PreparedCall::Task(agent, snapshot) => agent.validate(state, snapshot).await.map_err(Into::into),
            #[cfg(windows)]
            PreparedCall::Durable(launch) => crate::pi_durable::validate_bot_runtime(state, &launch).map_err(Into::into),
            PreparedCall::Map(map, input) => runs::validate_map_start(state, &map, &input).await.map_err(Into::into),
            PreparedCall::Script { script, .. } => scripts::validate_binding(state, &script)
                .map_err(|message| ActionError::new("script-binding-rejected", message)),
        }
    }
}

#[derive(Clone, Copy)]
enum Invocation {
    Startup,
    Scheduled { kind: &'static str, at: DateTime<Utc> },
}

impl fmt::Display for Invocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Startup => f.write_str("startup"),
            Self::Scheduled { kind, at } => write!(f, "{kind} scheduled_for={at:?}"),
        }
    }
}

struct BotDiagnostic<'a> {
    rule: &'a str,
    condition: Invocation,
    bot_id: &'a str,
}

impl fmt::Display for BotDiagnostic<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[trigger] rule={} condition={} bot_id={:?}", self.rule, self.condition, self.bot_id)
    }
}

impl BotDiagnostic<'_> {
    fn map_result(&self, result: Result<runs::RootLaunch, runs::RunError>) {
        let (run, outcome, effect, reason) = match &result {
            Ok(launch) => match &launch.outcome {
                Ok(()) => (launch.id.as_str(), "map-manager-launch-confirmed", HarnessStartOutcome::Started, "-"),
                Err(error) => (launch.id.as_str(), "map-launch-failed", error.effect(), error.code()),
            },
            Err(error) => {
                let (run, reason) = match error {
                    runs::RunError::PreparedRejected { id, failure } if failure.has_code("durable-workflow-not-configured") => (id.as_str(), "durable-workflow-not-configured"),
                    runs::RunError::PreparedRejected { id, .. } => (id.as_str(), "run-preflight-rejected"),
                    runs::RunError::Preflight(error) if error.has_code("durable-workflow-not-configured") => ("-", "durable-workflow-not-configured"),
                    runs::RunError::Preflight(_) => ("-", "run-preflight-rejected"),
                    _ => ("-", "run-preparation-failed"),
                };
                (run, "map-preparation-rejected", HarnessStartOutcome::NotStarted, reason)
            }
        };
        eprintln!("{self} outcome={outcome} launch_effect={effect:?} domain=map reason={reason} run={run}");
    }

    fn agent(&self, outcome: &str, effect: HarnessStartOutcome, launch_id: Option<&str>, reason: &str) {
        eprintln!("{self} outcome={outcome} launch_effect={effect:?} domain=agent reason={reason} launch={}", launch_id.unwrap_or("-"));
    }
}

async fn execute(state: AppState, id: &str, action: &Action, condition: Invocation) {
    match action {
        Action::CallBot(call) => {
            let diagnostic = BotDiagnostic { rule: id, condition, bot_id: &call.bot_id };
            execute_bot(&state, call, diagnostic).await
        }
        Action::SendMessage { input } => {
            let (outcome, reason) = match messaging::send(&state, input).await {
                Ok(()) => ("message-submitted", "-"),
                Err(error) => error.diagnostic(),
            };
            eprintln!("[trigger] rule={id} condition={condition} recipient=\"current_chief\" outcome={outcome} domain=agent reason={reason}");
        }
    }
}

async fn execute_bot(state: &AppState, call: &CallBot, diagnostic: BotDiagnostic<'_>) {
    use HarnessStartOutcome::{NotStarted, Started};
    match call.prepare(state).await {
        Err(error) => diagnostic.agent(error.code, NotStarted, None, "-"),
        Ok(PreparedCall::Task(agent, snapshot)) => match agent.launch(state.clone(), snapshot).await {
            Ok(mut launch) => {
                let id = std::mem::take(&mut launch.view.launch_id);
                match launch.finish().await {
                    Ok(()) => diagnostic.agent("agent-launch-confirmed", Started, Some(&id), "-"),
                    Err(error) => diagnostic.agent("agent-launch-failed", error.effect(), Some(&id), error.diagnostic_code()),
                }
            }
            Err(error) => diagnostic.agent("agent-preparation-rejected", NotStarted, None, ActionError::from(error).code),
        },
        #[cfg(windows)]
        Ok(PreparedCall::Durable(launch)) => match crate::pi_durable::launch_bot(state, launch).await {
            Ok(id) => diagnostic.agent("agent-launch-confirmed", Started, Some(&id), "-"),
            Err(error) => diagnostic.agent("agent-launch-failed", error.effect, error.agent_id.as_deref(), error.reason),
        },
        Ok(PreparedCall::Map(map, input)) => diagnostic.map_result(runs::start_map(state, map, input, diagnostic.rule).await),
        Ok(PreparedCall::Script { script, dock, input, files }) => {
            execute_script(state, diagnostic, script, dock, input, files).await;
        }
    }
}

async fn execute_script(
    state: &AppState, diagnostic: BotDiagnostic<'_>,
    script: String, dock: String, input: String, files: Vec<ResolvedFile>,
) {
    let (pid, execution) = match scripts::launch_standalone(state.clone(), script, dock, input, files).await {
        Ok(started) => started,
        Err(error) => {
            use scripts::ScriptLaunchError;
            let (outcome, effect, reason, pid, exit) = match &error {
                ScriptLaunchError::BindingRejected(_) => ("script-binding-rejected", "NotStarted", "binding-rejected", None, None),
                ScriptLaunchError::Unknown { failure, pid, exit } => ("script-start-unknown", "Unknown",
                    failure["code"].as_str().unwrap_or("execution-failed"), *pid, *exit),
            };
            let exit_code = exit.and_then(|status| status.code());
            eprintln!("{diagnostic} outcome={outcome} launch_effect={effect} reason={reason} pid={pid:?} exit={exit:?} exit_code={exit_code:?}");
            return;
        }
    };
    eprintln!("{diagnostic} outcome=script-started launch_effect=Started pid={pid}");
    let diagnostic = diagnostic.to_string();
    tokio::spawn(async move {
        let (outcome, exit) = match execution.await {
            Ok(result) => (result.terminal_outcome(), result.exit),
            Err(_) => ("script-result-unknown", None),
        };
        eprintln!("{diagnostic} outcome={outcome} pid={pid} exit={exit:?}");
    });
}
