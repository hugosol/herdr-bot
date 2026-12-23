//! Trigger definitions, background dispatch, and action diagnostics.
mod clock;
pub(crate) mod document;
mod runtime;

use std::{borrow::Cow, collections::BTreeMap, fmt};

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::{AppState, agents::{self, HarnessStartOutcome, AgentLaunchFallback, messaging}, runs::{self, map_launch, preflight::RunPreflightRequest, scripts}, scheduler::{bots, maps::ResolvedFile}, time_rules::{TimeRule, TimeRuleError}};

pub use clock::{Clock, ClockSample};
pub use runtime::{start, start_with_clock};
pub(crate) use runtime::Runtime;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Definition<'a> {
    id: String,
    enabled: bool,
    #[serde(borrow)]
    condition: &'a RawValue,
    action: Action,
    fallbacks: Vec<FallbackDefinition>,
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
        let condition = serde_json::from_str(raw.get()).map_err(|_| "invalid-condition-fields")?;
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
    SendMessage {
        target: messaging::Target,
        input: String,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CallBot {
    bot_id: String,
    manager_task_id: Option<String>,
    #[serde(default)]
    dock_id: String,
    input: String,
    file_inputs: Vec<FileInput>,
    task_launch: Option<TaskLaunchSnapshot>,
    #[serde(default, deserialize_with = "crate::scheduler::maps::named_map")]
    parameters: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum TaskLaunchSnapshot {
    #[cfg(windows)]
    Chief(crate::pi_durable::ChiefLaunchSnapshot),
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FallbackDefinition {
    on: MatchDefinition,
    action: Action,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MatchDefinition {
    domain: String,
    error: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FallbackMatch {
    AgentLaunch(AgentLaunchFallback),
    MapLaunch(map_launch::Fallback),
    Message(messaging::MessageFallback),
    Script(crate::runs::scripts::ScriptFallback),
}

impl MatchDefinition {
    fn parse(&self) -> Result<FallbackMatch, &'static str> {
        match self.domain.as_str() {
            "agent" => AgentLaunchFallback::parse(&self.error).map(FallbackMatch::AgentLaunch)
                .or_else(|| messaging::MessageFallback::parse(&self.error).map(FallbackMatch::Message))
                .ok_or("fallback-error-not-allowed"),
            "map" => map_launch::Fallback::parse(&self.error).map(FallbackMatch::MapLaunch).ok_or("fallback-error-not-allowed"),
            "script" => crate::runs::scripts::ScriptFallback::parse(&self.error).map(FallbackMatch::Script)
                .ok_or("fallback-error-not-allowed"),
            _ => Err("fallback-domain-not-allowed"),
        }
    }
}

struct Fallback {
    on: FallbackMatch,
    action: Action,
}

struct ActionChain {
    initial: Action,
    fallbacks: Vec<Fallback>,
}

struct Rule {
    enabled: bool,
    timing: Timing,
    actions: ActionChain,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

impl Action {
    fn validate(&self) -> Result<(), &'static str> {
        match self {
            Action::CallBot(CallBot { bot_id, manager_task_id, file_inputs, .. }) => {
                if bot_id.trim().is_empty() { return Err("bot-id-required"); }
                if manager_task_id.as_deref().is_some_and(|id| id.trim().is_empty()) { return Err("manager-task-id-empty"); }
                let mut ids = std::collections::HashSet::with_capacity(file_inputs.len());
                for file in file_inputs {
                    if file.id.is_empty() || file.id.trim() != file.id || !ids.insert(file.id.as_str()) {
                        return Err("file-input-id-invalid");
                    }
                    if file.dock_id.trim().is_empty() {
                        return Err("file-input-binding-required");
                    }
                }
            }
            Action::SendMessage { target, .. } => {
                if let messaging::Target::Agent { agent_id } = target && agent_id.trim().is_empty() {
                    return Err("agent-id-required");
                }
            }
        }
        Ok(())
    }
}

impl Definition<'_> {
    fn initialize(self) -> (String, Result<Rule, &'static str>) {
        let Self { id, enabled, condition, action, fallbacks } = self;
        let rule = (|| {
            let timing = Timing::parse(condition)?;
            action.validate()?;
            let fallbacks = fallbacks.into_iter().map(|item| {
                let on = item.on.parse()?;
                item.action.validate()?;
                Ok(Fallback { on, action: item.action })
            }).collect::<Result<_, &'static str>>()?;
            Ok(Rule { enabled, timing, actions: ActionChain { initial: action, fallbacks } })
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
    fn parse(raw: &RawValue) -> Option<Self> {
        #[derive(Deserialize)]
        struct Identity { id: String }

        match serde_json::from_str::<Definition>(raw.get()) {
            Ok(definition) if valid_id(&definition.id) => {
                let (id, rule) = definition.initialize();
                Some(Self { id, rule: rule.map_err(DefinitionError::Rejected) })
            }
            Ok(_) => None,
            Err(error) => {
                let Identity { id } = serde_json::from_str(raw.get()).ok()?;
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
    Task(agents::BotAgent, Option<&'a agents::AgentLaunchSnapshot>),
    #[cfg(windows)]
    Chief(crate::pi_durable::PreparedLaunch),
    Map(String, RunPreflightRequest),
    Script { script: String, dock: String, input: String, files: Vec<ResolvedFile> },
}

impl CallBot {
    async fn prepare(&self, state: &AppState, edited: bool) -> Result<PreparedCall<'_>, ActionError> {
        let bot = bots::resolve_bot(&state.bot_directory, &self.bot_id)
            .map_err(|error| ActionError::new(error.code, error.message))?;
        let mut manager_task_id = self.manager_task_id.as_deref();
        let mut dock = self.dock_id.as_str();
        let defaults;
        if let Some(map) = &bot.map_file {
            if manager_task_id.is_none() || dock.trim().is_empty() {
                defaults = crate::scheduler::maps::launch_defaults(state, map).await
                    .map_err(|error| runs::preflight::PreflightFailure::source(map, error))?;
                manager_task_id = manager_task_id.or(defaults.0.as_deref());
                if dock.trim().is_empty() { dock = defaults.1.as_deref().unwrap_or_default(); }
            }
            if manager_task_id.is_none() {
                return Err(ActionError::new("manager-task-id-required", "Map 型 Bot 必须选择管理者 Task。"));
            }
        }
        if dock.trim().is_empty() {
            return Err(ActionError::new("dock-id-required", "请选择已登记的 dock。"));
        }
        if bot.map_file.is_none() && manager_task_id.is_some() {
            return Err(ActionError::new("manager-task-id-not-applicable", "只有 Map 型 Bot 接受管理者 Task。"));
        }
        if self.task_launch.is_some() && bot.task_id.is_none() {
            return Err(ActionError::new("task-launch-not-applicable", "只有 Task 型 Bot 接受 Agent 发起选项。"));
        }
        if bot.map_file.is_none() && self.file_inputs.iter().any(|file| !valid_id(&file.id)) {
            return Err(ActionError::new("file-input-id-invalid", "文件输入 ID 无效。"));
        }
        if !self.parameters.is_empty() && bot.map_file.is_none() {
            return Err(ActionError::new("parameters-unsupported", "只有 Map 型 Bot 接受命名参数。"));
        }
        let send_initial_message = match &self.task_launch {
            Some(TaskLaunchSnapshot::Herdr(snapshot)) => snapshot.send_initial_message,
            #[cfg(windows)]
            Some(TaskLaunchSnapshot::Chief(snapshot)) => snapshot.send_initial_message,
            None => true,
        };
        let inputs = if send_initial_message { self.file_inputs.as_slice() } else { &[] };
        let mut files = Vec::with_capacity(inputs.len());
        for file in inputs {
            let root = state.docks.resolve(file.dock_id.trim()).await
                .map_err(|error| ActionError::new(error.code(), error.message()))?;
            let path = file.path.resolve(&root).map_err(|error| ActionError::new(error.code(), error.message()))?;
            if bot.map_file.is_none() {
                runs::preflight::check_input_file(&path).map_err(|message| ActionError::new("file-input-unreadable", message))?;
            }
            files.push(ResolvedFile { id: file.id.clone(), path });
        }
        if let (Some(map), Some(manager_task_id)) = (bot.map_file, manager_task_id) {
            return Ok(PreparedCall::Map(map, RunPreflightRequest {
                manager_task_id: manager_task_id.to_owned(), dock: dock.to_owned(), user_input: self.input.clone(),
                file_inputs: files, parameters: self.parameters.clone(),
            }));
        }
        if let Some(script) = bot.script {
            let dock = state.docks.resolve(self.dock_id.trim()).await
                .map_err(|error| ActionError::new(error.code(), error.message()))?;
            crate::docks::browse::checked_root(&dock).map_err(|error| ActionError::new(error.code(), error.message()))?;
            return Ok(PreparedCall::Script { script, dock, input: self.input.clone(), files });
        }
        let task_id = bot.task_id.filter(|id| !id.trim().is_empty())
            .ok_or_else(|| ActionError::new("task-bot-required", "Bot 缺少有效的 Task、Map 或脚本目标。"))?;
        if edited && self.task_launch.is_none() {
            return Err(ActionError::new("task-launch-required", "修改 Task 型 Bot 的动作时必须保存完整的发起选项。"));
        }
        use crate::tasks::{Harness, TaskType};
        let task = state.tasks.get(&task_id).await.map_err(|error| ActionError::new(error.code(), error.message()))?;
        let native_chief = task.task_type == TaskType::Chief && task.harness == Harness::PiDurable;
        let input = if send_initial_message { self.input.clone() } else { String::new() };
        let agent = agents::BotAgent { task, dock: self.dock_id.clone(), input, files };
        let snapshot_mismatch = || ActionError::new("task-launch-harness-mismatch", "Task 发起选项必须与目标 Task 的发起类型匹配。");
        match self.task_launch.as_ref() {
            #[cfg(windows)]
            Some(TaskLaunchSnapshot::Chief(snapshot)) if native_chief => crate::pi_durable::prepare_chief_bot(state, agent, Some(snapshot)).await
                .map(PreparedCall::Chief).map_err(Into::into),
            #[cfg(windows)]
            None if native_chief => crate::pi_durable::prepare_chief_bot(state, agent, None).await
                .map(PreparedCall::Chief).map_err(Into::into),
            Some(TaskLaunchSnapshot::Herdr(snapshot)) if !native_chief => Ok(PreparedCall::Task(agent, Some(snapshot))),
            None if !native_chief => Ok(PreparedCall::Task(agent, None)),
            _ => Err(snapshot_mismatch()),
        }
    }
}

impl Action {
    async fn validate_launch(&self, state: &AppState, edited: bool) -> Result<(), ActionError> {
        let call = match self {
            Self::CallBot(call) => call,
            Self::SendMessage { target, .. } => return target.validate(state)
                .map_err(|error| ActionError::new(error.code(), error.message())),
        };
        match call.prepare(state, edited).await? {
            PreparedCall::Task(agent, snapshot) => agent.validate(state, snapshot).await.map_err(Into::into),
            #[cfg(windows)]
            PreparedCall::Chief(_) => crate::pi_durable::validate_chief_runtime(state).map_err(Into::into),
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

struct ActionDiagnostic<'a> {
    rule: &'a str,
    condition: Invocation,
    ordinal: usize,
    target_kind: &'a str,
    target: &'a str,
}

impl ActionDiagnostic<'_> {
    fn map_result(&self, result: Result<runs::RootLaunch, runs::RunError>) -> Option<FallbackMatch> {
        let (run, outcome, effect, reason, candidate) = match &result {
            Ok(launch) => match &launch.outcome {
                Ok(()) => (launch.id.as_str(), "map-manager-launch-confirmed", HarnessStartOutcome::Started, "-", None),
                Err(error) => (launch.id.as_str(), "map-launch-failed", error.effect(), error.code(), error.fallback_candidate()),
            },
            Err(error) => {
                let (run, reason) = match error {
                    runs::RunError::PreparedRejected { id, failure } if failure.has_code("durable-workflow-not-configured") => (id.as_str(), "durable-workflow-not-configured"),
                    runs::RunError::PreparedRejected { id, .. } => (id.as_str(), "run-preflight-rejected"),
                    runs::RunError::Preflight(error) if error.has_code("durable-workflow-not-configured") => ("-", "durable-workflow-not-configured"),
                    runs::RunError::Preflight(_) => ("-", "run-preflight-rejected"),
                    _ => ("-", "run-preparation-failed"),
                };
                (run, "map-preparation-rejected", HarnessStartOutcome::NotStarted, reason, None)
            }
        };
        let name = candidate.map_or("-", map_launch::Fallback::name);
        eprintln!("[trigger] rule={} condition={} action={} {}={:?} outcome={outcome} launch_effect={effect:?} domain=map reason={reason} fallback_candidate={name} run={run}",
            self.rule, self.condition, self.ordinal, self.target_kind, self.target);
        candidate.map(FallbackMatch::MapLaunch)
    }

    fn stop(&self, outcome: &str, effect: HarnessStartOutcome, launch_id: Option<&str>) -> Option<FallbackMatch> {
        self.record(outcome, effect, launch_id, None, "-");
        None
    }

    fn record(&self, outcome: &str, effect: HarnessStartOutcome, launch_id: Option<&str>, candidate: Option<AgentLaunchFallback>, reason: &str) {
        let name = candidate.map_or("-", AgentLaunchFallback::name);
        // Only identities, stable outcome codes and the domain effect are logged.
        // Host replies and input/path payloads can contain credentials.
        eprintln!("[trigger] rule={} condition={} action={} {}={:?} outcome={outcome} launch_effect={effect:?} domain=agent reason={reason} fallback_candidate={name} launch={}",
            self.rule, self.condition, self.ordinal, self.target_kind, self.target, launch_id.unwrap_or("-"));
    }
}

async fn execute(state: AppState, id: &str, chain: &ActionChain, condition: Invocation) {
    let mut action = &chain.initial;
    let mut remaining = chain.fallbacks.iter();
    let mut launches = Vec::new();
    for ordinal in 1.. {
        let candidate = execute_action(&state, id, action, condition, ordinal, &mut launches).await;
        let reason = match (candidate, remaining.next()) {
            (None, _) => "no-eligible-error",
            (Some(_), None) => "list-exhausted",
            (Some(error), Some(next)) if error == next.on => {
                action = &next.action;
                continue;
            }
            (Some(_), Some(_)) => "next-error-mismatch",
        };
        let mut latest = state.triggers.latest_agent_launches.lock().await;
        if launches.is_empty() { latest.remove(id); }
        else { latest.insert(id.to_owned(), launches.into()); }
        drop(latest);
        eprintln!("[trigger] rule={id} condition={condition} action={ordinal} stop={reason}");
        return;
    }
}

async fn execute_action(
    state: &AppState, id: &str, action: &Action, condition: Invocation, ordinal: usize, launches: &mut Vec<String>,
) -> Option<FallbackMatch> {
    let call = match action {
        Action::CallBot(call) => call,
        Action::SendMessage { target, input } => {
            let (target_kind, identity) = match target {
                messaging::Target::Agent { agent_id } => ("agent_id", agent_id.as_str()),
                messaging::Target::CurrentChief => ("recipient", "current_chief"),
            };
            let (outcome, reason, candidate) = match messaging::send(state, target, input).await {
                Ok(()) => ("message-submitted", "-", None),
                Err(error) => {
                    let (outcome, reason) = error.diagnostic();
                    (outcome, reason, error.fallback_candidate())
                }
            };
            let name = candidate.map_or("-", messaging::MessageFallback::name);
            eprintln!("[trigger] rule={id} condition={condition} action={ordinal} {target_kind}={identity:?} outcome={outcome} domain=agent reason={reason} fallback_candidate={name}");
            return candidate.map(FallbackMatch::Message);
        }
    };
    let bot_id = &call.bot_id;
    let diagnostic = ActionDiagnostic {
        rule: id, condition, ordinal, target_kind: "bot_id", target: bot_id,
    };
    let prepared = match call.prepare(state, false).await {
        Ok(prepared) => prepared,
        Err(error) => return diagnostic.stop(error.code, HarnessStartOutcome::NotStarted, None),
    };
    let (agent, snapshot) = match prepared {
        PreparedCall::Task(agent, snapshot) => (agent, snapshot),
        #[cfg(windows)]
        PreparedCall::Chief(launch) => return match crate::pi_durable::launch_chief_bot(state, launch).await {
            Ok(agent_id) => diagnostic.stop("agent-launch-confirmed", HarnessStartOutcome::Started, Some(&agent_id)),
            Err(error) => {
                diagnostic.record("agent-launch-failed", error.effect, error.agent_id.as_deref(), error.fallback, error.reason);
                error.fallback.map(FallbackMatch::AgentLaunch)
            }
        },
        PreparedCall::Map(map, input) => return diagnostic.map_result(runs::start_map(state, map, input, id).await),
        PreparedCall::Script { script, dock, input, files } => {
            return execute_script(state, diagnostic, script, dock, input, files).await;
        }
    };
    let launch = match agent.launch(state.clone(), snapshot).await {
        Ok(launch) => launch,
        Err(error) => {
            let error = ActionError::from(error);
            diagnostic.record("agent-preparation-rejected", HarnessStartOutcome::NotStarted, None, None,
                if error.code == "durable-execution-unsupported" { error.code } else { "-" });
            return None;
        }
    };
    launches.push(launch.view.launch_id.clone());
    let launch_id = launches.last().unwrap();
    match launch.finish().await {
        Ok(()) => diagnostic.stop("agent-launch-confirmed", HarnessStartOutcome::Started, Some(launch_id)),
        Err(error) => {
            let candidate = error.fallback_candidate();
            diagnostic.record("agent-launch-failed", error.effect(), Some(launch_id), candidate, error.diagnostic_code());
            candidate.map(FallbackMatch::AgentLaunch)
        }
    }
}

async fn execute_script(
    state: &AppState, diagnostic: ActionDiagnostic<'_>,
    script: String, dock: String, input: String, files: Vec<ResolvedFile>,
) -> Option<FallbackMatch> {
    let ActionDiagnostic { rule: id, condition, ordinal, target: bot_id, .. } = diagnostic;
    let (pid, execution) = match scripts::launch_standalone(state.clone(), script, dock, input, files).await {
        Ok(started) => started,
        Err(error) => {
            use scripts::ScriptLaunchError;
            let candidate = error.fallback_candidate();
            let (outcome, effect, reason, pid, exit) = match &error {
                ScriptLaunchError::BindingRejected(_) => ("script-binding-rejected", "NotStarted", "-", None, None),
                ScriptLaunchError::Unknown { failure, pid, exit } => ("script-start-unknown", "Unknown",
                    failure["code"].as_str().unwrap_or("execution-failed"), *pid, *exit),
            };
            let name = candidate.map_or("-", scripts::ScriptFallback::name);
            let exit_code = exit.and_then(|status| status.code());
            eprintln!("[trigger] rule={id} condition={condition} action={ordinal} bot_id={bot_id:?} outcome={outcome} launch_effect={effect} fallback_candidate={name} reason={reason} pid={pid:?} exit={exit:?} exit_code={exit_code:?}");
            return candidate.map(FallbackMatch::Script);
        }
    };
    eprintln!("[trigger] rule={id} condition={condition} action={ordinal} bot_id={bot_id:?} outcome=script-started launch_effect=Started fallback_candidate=- pid={pid}");
    let target = bot_id.to_owned();
    let rule = id.to_owned();
    tokio::spawn(async move {
        let (outcome, exit) = match execution.await {
            Ok(result) => (result.terminal_outcome(), result.exit),
            Err(_) => ("script-result-unknown", None),
        };
        eprintln!("[trigger] rule={rule} condition={condition} action={ordinal} bot_id={target:?} outcome={outcome} pid={pid} exit={exit:?}");
    });
    None
}
