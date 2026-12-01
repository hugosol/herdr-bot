//! Trigger definitions, background dispatch, and action diagnostics.
mod clock;

use std::{borrow::Cow, collections::{BTreeMap, btree_map::Entry}, fmt, io::ErrorKind, path::Path, sync::Arc, time::Duration};

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::{AppState, chats::{self, ChatLaunchEffect, ChatLaunchFallback, messaging}, files::FileStore, runs::{self, map_launch}, scheduler::bots, time_rules::{TimeRule, TimeRuleError, TimeSchedule}};

pub use clock::{Clock, ClockSample};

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
    CallBot {
        bot_id: String,
        manager_task_id: Option<String>,
        zone_id: String,
        input: String,
        file_inputs: Vec<FileInput>,
    },
    SendMessage {
        target: messaging::Target,
        input: String,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileInput {
    id: String,
    zone_id: String,
    #[serde(deserialize_with = "parse_file_path")]
    path: crate::zones::browse::RelativeFile,
}

fn parse_file_path<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<crate::zones::browse::RelativeFile, D::Error> {
    let path = Cow::<str>::deserialize(deserializer)?;
    crate::zones::browse::RelativeFile::parse(&path).map_err(|error| serde::de::Error::custom(error.code()))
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
    ChatLaunch(ChatLaunchFallback),
    MapLaunch(map_launch::Fallback),
    Message(messaging::MessageFallback),
    Script(crate::runs::scripts::ScriptFallback),
}

impl MatchDefinition {
    fn parse(&self) -> Result<FallbackMatch, &'static str> {
        match self.domain.as_str() {
            "chat" => ChatLaunchFallback::parse(&self.error).map(FallbackMatch::ChatLaunch)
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

type Rule = (Timing, ActionChain);

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

impl Action {
    fn validate(&self) -> Result<(), &'static str> {
        match self {
            Action::CallBot { bot_id, manager_task_id, zone_id, file_inputs, .. } => {
                if bot_id.trim().is_empty() { return Err("bot-id-required"); }
                if manager_task_id.as_deref().is_some_and(|id| id.trim().is_empty()) { return Err("manager-task-id-empty"); }
                if zone_id.trim().is_empty() { return Err("zone-id-required"); }
                let mut ids = std::collections::HashSet::with_capacity(file_inputs.len());
                for file in file_inputs {
                    if !valid_id(&file.id) || !ids.insert(file.id.as_str()) {
                        return Err("file-input-id-invalid");
                    }
                    if file.zone_id.trim().is_empty() {
                        return Err("file-input-binding-required");
                    }
                }
            }
            Action::SendMessage { target, .. } => {
                if let messaging::Target::Chat { chat_id } = target && chat_id.trim().is_empty() {
                    return Err("chat-id-required");
                }
            }
        }
        Ok(())
    }
}

impl Definition<'_> {
    fn initialize(self) -> (String, Result<Option<Rule>, &'static str>) {
        let Self { id, enabled, condition, action, fallbacks } = self;
        let rule = (|| {
            let timing = Timing::parse(condition)?;
            action.validate()?;
            let fallbacks = fallbacks.into_iter().map(|item| {
                let on = item.on.parse()?;
                item.action.validate()?;
                Ok(Fallback { on, action: item.action })
            }).collect::<Result<_, &'static str>>()?;
            Ok(enabled.then_some((timing, ActionChain { initial: action, fallbacks })))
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
    rule: Result<Option<Rule>, DefinitionError>,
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

pub(crate) enum DefinitionFileError {
    Read(std::io::Error),
    Invalid(serde_json::Error),
}

pub(crate) fn definitions_path(config_directory: &Path) -> std::path::PathBuf {
    config_directory.join("meta-data").join("triggers.json")
}

fn read_definitions<T>(
    path: &Path,
    parse: impl FnOnce(Vec<&RawValue>) -> Result<T, serde_json::Error>,
) -> Result<T, DefinitionFileError> {
    let bytes = match FileStore::default().read(path) {
        Ok(bytes) => Cow::Owned(bytes),
        Err(error) if error.kind() == ErrorKind::NotFound => Cow::Borrowed(b"[]".as_slice()),
        Err(error) => return Err(DefinitionFileError::Read(error)),
    };
    let entries = serde_json::from_slice(&bytes).map_err(DefinitionFileError::Invalid)?;
    parse(entries).map_err(DefinitionFileError::Invalid)
}

#[derive(serde::Serialize)]
pub(crate) struct DefinitionList {
    items: Vec<DefinitionItem>,
}

#[derive(serde::Serialize)]
struct DefinitionItem {
    index: usize,
    definition: serde_json::Value,
    error: Option<&'static str>,
}

pub(crate) fn list_definitions(path: &Path) -> Result<DefinitionList, DefinitionFileError> {
    read_definitions(path, |raw| {
        let mut items: Vec<DefinitionItem> = Vec::with_capacity(raw.len());
        let mut identities = BTreeMap::new();
        for (index, raw) in raw.into_iter().enumerate() {
            let definition = serde_json::from_str(raw.get())?;
            // Validate the original JSON. Value would collapse duplicate fields.
            let error = match IdentifiedDefinition::parse(raw) {
                Some(IdentifiedDefinition { id, rule }) => match identities.entry(id) {
                    Entry::Vacant(entry) => {
                        entry.insert(index);
                        match rule {
                            Ok(_) => None,
                            Err(DefinitionError::Invalid(_)) => Some("definition-invalid"),
                            Err(DefinitionError::Rejected(code)) => Some(code),
                        }
                    }
                    Entry::Occupied(entry) => {
                        let error = Some("duplicate-identity");
                        items[*entry.get()].error = error;
                        error
                    }
                },
                None => Some("identity-invalid"),
            };
            items.push(DefinitionItem { index, definition, error });
        }
        Ok(DefinitionList { items })
    })
}

fn load(path: &Path) -> BTreeMap<String, Option<Rule>> {
    let rules = read_definitions(path, |raw| {
        let mut rules = BTreeMap::new();
        for (index, raw) in raw.into_iter().enumerate() {
            let Some(IdentifiedDefinition { id, rule }) = IdentifiedDefinition::parse(raw) else {
                eprintln!("[trigger] definition={} identity-invalid", index + 1);
                continue;
            };
            let action = match rule {
                Ok(action) => action,
                Err(DefinitionError::Invalid(error)) => {
                    eprintln!("[trigger] rule={id} definition-invalid line={} column={}", error.line(), error.column());
                    None
                }
                Err(DefinitionError::Rejected(code)) => {
                    eprintln!("[trigger] rule={id} definition-rejected code={code}");
                    None
                }
            };
            match rules.entry(id) {
                Entry::Occupied(mut duplicate) => {
                    eprintln!("[trigger] rule={} duplicate-identity", duplicate.key());
                    duplicate.insert(None);
                }
                Entry::Vacant(entry) => { entry.insert(action); }
            }
        }
        Ok(rules)
    });
    match rules {
        Ok(rules) => return rules,
        Err(DefinitionFileError::Read(error)) => eprintln!("[trigger] definitions-read-failed: {error}"),
        Err(DefinitionFileError::Invalid(error)) => {
            eprintln!("[trigger] definitions-invalid line={} column={}", error.line(), error.column());
        }
    }
    BTreeMap::new()
}

/// Load one snapshot after the application and its listener are initialized.
/// Neither page access nor a file change enters this path. The file store releases
/// its lease before any dispatch.
pub fn start(state: AppState, config_directory: &Path) {
    start_with_clock(state, config_directory, clock::SystemClock);
}

/// Run the same backend wiring with a supplied clock and timer.
pub fn start_with_clock(state: AppState, config_directory: &Path, clock: impl Clock) {
    let path = definitions_path(config_directory);
    let mut initial = None;
    let mut schedules = Vec::new();
    for (id, rule) in load(&path) {
        let Some((timing, action)) = rule else { continue; };
        match timing {
            Timing::Startup => {
                let state = state.clone();
                tokio::spawn(async move { execute(state, &id, &action, Invocation::Startup).await });
            }
            Timing::Scheduled { kind, rule } => {
                let schedule = rule.schedule(initial.get_or_insert_with(|| clock.sample()).wall);
                if schedule.next_deadline().is_some() {
                    schedules.push(Scheduled { kind, schedule, definition: Arc::new((id, action)) });
                }
            }
        }
    }
    if !schedules.is_empty() {
        tokio::spawn(run_schedules(state, schedules, clock, initial.unwrap()));
    }
}

struct Scheduled {
    kind: &'static str,
    schedule: TimeSchedule,
    definition: Arc<(String, ActionChain)>,
}

async fn run_schedules(state: AppState, mut schedules: Vec<Scheduled>, mut clock: impl Clock, mut previous: ClockSample) {
    // Recheck absolute time while waiting for a distant occurrence. This is a
    // clock observation interval, not a grace period for missed occurrences.
    const CLOCK_PROBE: Duration = Duration::from_secs(1);
    while let Some(next) = schedules.iter().filter_map(|entry| entry.schedule.next_deadline()).min() {
        let delay = (next - previous.wall).to_std().unwrap_or_default();
        clock.sleep(delay.min(CLOCK_PROBE)).await;
        let now = clock.sample();
        let continuous = now.follows(previous);
        previous = now;
        schedules.retain_mut(|entry| {
            let Some(deadline) = entry.schedule.next_deadline() else { return false; };
            let signal = if continuous {
                entry.schedule.wake(deadline, now.wall)
            } else {
                entry.schedule.observe(now.wall)
            };
            if let Some(signal) = signal {
                let state = state.clone();
                let definition = Arc::clone(&entry.definition);
                let invocation = Invocation::Scheduled { kind: entry.kind, at: signal.scheduled_for };
                tokio::spawn(async move { execute(state, &definition.0, &definition.1, invocation).await });
            }
            entry.schedule.next_deadline().is_some()
        });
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
                Ok(()) => (launch.id.as_str(), "map-manager-launch-confirmed", ChatLaunchEffect::Started, "-", None),
                Err(error) => (launch.id.as_str(), "map-launch-failed", error.effect(), error.code(), error.fallback_candidate()),
            },
            Err(error) => {
                let reason = match error {
                    runs::RunError::Preflight(_) => "run-preflight-rejected",
                    runs::RunError::Task(error) => error.code(),
                    _ => "run-preparation-failed",
                };
                ("-", "map-preparation-rejected", ChatLaunchEffect::NotStarted, reason, None)
            }
        };
        let name = candidate.map_or("-", map_launch::Fallback::name);
        eprintln!("[trigger] rule={} condition={} action={} {}={:?} outcome={outcome} launch_effect={effect:?} domain=map reason={reason} fallback_candidate={name} run={run}",
            self.rule, self.condition, self.ordinal, self.target_kind, self.target);
        candidate.map(FallbackMatch::MapLaunch)
    }

    fn stop(&self, outcome: &str, effect: ChatLaunchEffect, creation_id: Option<&str>) -> Option<FallbackMatch> {
        self.record(outcome, effect, creation_id, None, "-");
        None
    }

    fn record(&self, outcome: &str, effect: ChatLaunchEffect, creation_id: Option<&str>, candidate: Option<ChatLaunchFallback>, reason: &str) {
        let name = candidate.map_or("-", ChatLaunchFallback::name);
        // Only identities, stable outcome codes and the domain effect are logged.
        // Host replies and input/path payloads can contain credentials.
        eprintln!("[trigger] rule={} condition={} action={} {}={:?} outcome={outcome} launch_effect={effect:?} domain=chat reason={reason} fallback_candidate={name} creation={}",
            self.rule, self.condition, self.ordinal, self.target_kind, self.target, creation_id.unwrap_or("-"));
    }
}

async fn execute(state: AppState, id: &str, chain: &ActionChain, condition: Invocation) {
    let mut action = &chain.initial;
    let mut remaining = chain.fallbacks.iter();
    for ordinal in 1.. {
        let candidate = execute_action(&state, id, action, condition, ordinal).await;
        let reason = match (candidate, remaining.next()) {
            (None, _) => "no-eligible-error",
            (Some(_), None) => "list-exhausted",
            (Some(error), Some(next)) if error == next.on => {
                action = &next.action;
                continue;
            }
            (Some(_), Some(_)) => "next-error-mismatch",
        };
        eprintln!("[trigger] rule={id} condition={condition} action={ordinal} stop={reason}");
        return;
    }
}

async fn execute_action(
    state: &AppState, id: &str, action: &Action, condition: Invocation, ordinal: usize,
) -> Option<FallbackMatch> {
    let (bot_id, manager_task_id, zone_id, input, file_inputs) = match action {
        Action::CallBot { bot_id, manager_task_id, zone_id, input, file_inputs } => (bot_id, manager_task_id, zone_id, input, file_inputs),
        Action::SendMessage { target, input } => {
            let (target_kind, identity) = match target {
                messaging::Target::Chat { chat_id } => ("chat_id", chat_id.as_str()),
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
            eprintln!("[trigger] rule={id} condition={condition} action={ordinal} {target_kind}={identity:?} outcome={outcome} domain=chat reason={reason} fallback_candidate={name}");
            return candidate.map(FallbackMatch::Message);
        }
    };
    let diagnostic = ActionDiagnostic {
        rule: id, condition, ordinal, target_kind: "bot_id", target: bot_id,
    };
    let bot = match bots::resolve_bot(&state.bot_directory, bot_id) {
        Ok(bot) => bot,
        Err(error) => return diagnostic.stop(error.code, ChatLaunchEffect::NotStarted, None),
    };
    if bot.map_file.is_some() != manager_task_id.is_some() {
        let reason = if bot.map_file.is_some() { "manager-task-id-required" } else { "manager-task-id-not-applicable" };
        return diagnostic.stop(reason, ChatLaunchEffect::NotStarted, None);
    }
    let mut files = Vec::with_capacity(file_inputs.len());
    for file in file_inputs {
        let root = match state.zones.resolve(file.zone_id.trim()).await {
            Ok(root) => root,
            Err(error) => return diagnostic.stop(error.code(), ChatLaunchEffect::NotStarted, None),
        };
        let path = match file.path.resolve(&root) {
            Ok(path) => path,
            Err(error) => return diagnostic.stop(error.code(), ChatLaunchEffect::NotStarted, None),
        };
        if bot.map_file.is_none() && runs::preflight::check_input_file(&path).is_err() {
            return diagnostic.stop("file-input-unreadable", ChatLaunchEffect::NotStarted, None);
        }
        files.push(crate::scheduler::maps::ResolvedFile { id: file.id.clone(), path });
    }
    if let (Some(map), Some(manager_task_id)) = (bot.map_file, manager_task_id) {
        let request = runs::preflight::RunPreflightRequest {
            manager_task_id: manager_task_id.clone(), zone: zone_id.clone(), user_input: input.clone(),
            file_inputs: files, github_exploration: None,
        };
        return diagnostic.map_result(runs::start_map(state, map, request).await);
    }

    if let Some(script) = bot.script {
        let zone = match state.zones.resolve(zone_id.trim()).await {
            Ok(zone) => zone,
            Err(error) => return diagnostic.stop(error.code(), ChatLaunchEffect::NotStarted, None),
        };
        if let Err(error) = crate::zones::browse::checked_root(&zone) {
            return diagnostic.stop(error.code(), ChatLaunchEffect::NotStarted, None);
        }
        let (pid, execution) = match crate::runs::scripts::launch_standalone(state.clone(), script, zone, input.clone(), files).await {
            Ok(started) => started,
            Err(error) => {
                use crate::runs::scripts::ScriptLaunchError;
                let candidate = error.fallback_candidate();
                let (outcome, effect, reason, pid, exit) = match &error {
                    ScriptLaunchError::BindingRejected(_) => ("script-binding-rejected", "NotStarted", "-", None, None),
                    // No start receipt means no user result was accepted. Only
                    // the runner's stable reason is safe to log, never its raw detail.
                    ScriptLaunchError::Unknown { failure, pid, exit } => ("script-start-unknown", "Unknown",
                        failure["code"].as_str().unwrap_or("execution-failed"), *pid, *exit),
                };
                let name = candidate.map_or("-", crate::runs::scripts::ScriptFallback::name);
                let exit_code = exit.and_then(|status| status.code());
                eprintln!("[trigger] rule={id} condition={condition} action={ordinal} bot_id={bot_id:?} outcome={outcome} launch_effect={effect} fallback_candidate={name} reason={reason} pid={pid:?} exit={exit:?} exit_code={exit_code:?}");
                return candidate.map(FallbackMatch::Script);
            }
        };
        eprintln!("[trigger] rule={id} condition={condition} action={ordinal} bot_id={bot_id:?} outcome=script-started launch_effect=Started fallback_candidate=- pid={pid}");
        let target = bot_id.clone();
        let rule = id.to_owned();
        tokio::spawn(async move {
            let (outcome, exit) = match execution.await {
                Ok(result) => (result.terminal_outcome(), result.exit),
                Err(_) => ("script-result-unknown", None),
            };
            eprintln!("[trigger] rule={rule} condition={condition} action={ordinal} bot_id={target:?} outcome={outcome} pid={pid} exit={exit:?}");
        });
        return None;
    }
    let Some(task_id) = bot.task_id.filter(|id| !id.trim().is_empty()) else {
        return diagnostic.stop("task-bot-required", ChatLaunchEffect::NotStarted, None);
    };
    let launch = match chats::create_bot_chat(state.clone(), task_id, zone_id.clone(), input.clone(), files).await {
        Ok(launch) => launch,
        Err(_) => return diagnostic.stop("chat-preparation-rejected", ChatLaunchEffect::NotStarted, None),
    };
    let creation_id = launch.view.id.clone();
    match launch.finish().await {
        Ok(()) => diagnostic.stop("chat-launch-confirmed", ChatLaunchEffect::Started, Some(&creation_id)),
        Err(error) => {
            let candidate = error.fallback_candidate();
            diagnostic.record("chat-launch-failed", error.effect(), Some(&creation_id), candidate, error.diagnostic_code());
            candidate.map(FallbackMatch::ChatLaunch)
        }
    }
}
