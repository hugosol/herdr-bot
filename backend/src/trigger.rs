//! Trigger definitions, background dispatch, and action diagnostics.
mod clock;

use std::{borrow::Cow, collections::{BTreeMap, btree_map::Entry}, fmt, io::ErrorKind, path::Path, sync::Arc, time::Duration};

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::{AppState, chats::{self, ChatLaunchEffect, messaging}, files::FileStore, scheduler::bots, time_rules::{TimeRule, TimeRuleError, TimeSchedule}};

pub use clock::{Clock, ClockSample};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Definition<'a> {
    id: String,
    enabled: bool,
    #[serde(borrow)]
    condition: &'a RawValue,
    action: Action,
    fallbacks: Vec<serde::de::IgnoredAny>,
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
    path: String,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

impl Definition<'_> {
    fn validate(&self) -> Result<Timing, &'static str> {
        if !self.fallbacks.is_empty() {
            return Err("fallbacks-not-supported");
        }
        match &self.action {
            Action::CallBot { bot_id, zone_id, file_inputs, .. } => {
                if bot_id.trim().is_empty() { return Err("bot-id-required"); }
                if zone_id.trim().is_empty() { return Err("zone-id-required"); }
                let mut ids = std::collections::HashSet::with_capacity(file_inputs.len());
                for file in file_inputs {
                    if !valid_id(&file.id) || !ids.insert(file.id.as_str()) {
                        return Err("file-input-id-invalid");
                    }
                    if file.zone_id.trim().is_empty() || file.path.trim().is_empty() {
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
        Timing::parse(self.condition)
    }
}

fn load(path: &Path) -> BTreeMap<String, Option<(Timing, Action)>> {
    let bytes = match FileStore::default().read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound => return BTreeMap::new(),
        Err(error) => {
            eprintln!("[trigger] definitions-read-failed: {error}");
            return BTreeMap::new();
        }
    };
    let raw: Vec<&RawValue> = match serde_json::from_slice(&bytes) {
        Ok(raw) => raw,
        Err(error) => {
            eprintln!("[trigger] definitions-invalid line={} column={}", error.line(), error.column());
            return BTreeMap::new();
        }
    };
    #[derive(Deserialize)]
    struct Identity { id: String }

    let mut rules = BTreeMap::new();
    for (index, raw) in raw.into_iter().enumerate() {
        let (id, action) = match serde_json::from_str::<Definition>(raw.get()) {
            Ok(rule) if valid_id(&rule.id) => {
                let action = match rule.validate() {
                    Err(code) => {
                        eprintln!("[trigger] rule={} definition-rejected code={code}", rule.id);
                        None
                    }
                    Ok(timing) => rule.enabled.then_some((timing, rule.action)),
                };
                (rule.id, action)
            }
            Err(error) => {
                let Ok(Identity { id }) = serde_json::from_str(raw.get()) else {
                    eprintln!("[trigger] definition={} identity-invalid", index + 1);
                    continue;
                };
                if !valid_id(&id) {
                    eprintln!("[trigger] definition={} identity-invalid", index + 1);
                    continue;
                }
                eprintln!("[trigger] rule={id} definition-invalid line={} column={}", error.line(), error.column());
                (id, None)
            }
            Ok(_) => {
                eprintln!("[trigger] definition={} identity-invalid", index + 1);
                continue;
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
    rules
}

/// Load one snapshot after the application and its listener are initialized.
/// Neither page access nor a file change enters this path. The file store releases
/// its lease before any dispatch.
pub fn start(state: AppState, config_directory: &Path) {
    start_with_clock(state, config_directory, clock::SystemClock);
}

/// Run the same backend wiring with a supplied clock and timer.
pub fn start_with_clock(state: AppState, config_directory: &Path, clock: impl Clock) {
    let path = config_directory.join("meta-data").join("triggers.json");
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
    definition: Arc<(String, Action)>,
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
    fn record(&self, outcome: &str, effect: ChatLaunchEffect, creation_id: Option<&str>) {
        // Only identities, stable outcome codes and the domain effect are logged.
        // Host replies and input/path payloads can contain credentials.
        eprintln!("[trigger] rule={} condition={} action={} {}={:?} outcome={outcome} launch_effect={effect:?} creation={}",
            self.rule, self.condition, self.ordinal, self.target_kind, self.target, creation_id.unwrap_or("-"));
    }
}

async fn execute(state: AppState, id: &str, action: &Action, condition: Invocation) {
    let (bot_id, zone_id, input, file_inputs) = match action {
        Action::CallBot { bot_id, zone_id, input, file_inputs } => (bot_id, zone_id, input, file_inputs),
        Action::SendMessage { target, input } => {
            let (target_kind, identity) = match target {
                messaging::Target::Chat { chat_id } => ("chat_id", chat_id.as_str()),
                messaging::Target::CurrentChief => ("recipient", "current_chief"),
            };
            let (outcome, reason, fallback) = match messaging::send(&state, target, input).await {
                Ok(()) => ("message-submitted", "-", "-"),
                Err(error) => {
                    let (outcome, reason) = error.diagnostic();
                    let fallback = error.fallback_candidate().map_or("-", messaging::MessageFallback::name);
                    (outcome, reason, fallback)
                }
            };
            eprintln!("[trigger] rule={id} condition={condition} action=1 {target_kind}={identity:?} outcome={outcome} reason={reason} fallback_candidate={fallback}");
            return;
        }
    };
    let diagnostic = ActionDiagnostic {
        rule: id, condition, ordinal: 1, target_kind: "bot_id", target: bot_id,
    };
    let bot = match bots::resolve_bot(&state.bot_directory, bot_id) {
        Ok(bot) => bot,
        Err(error) => return diagnostic.record(error.code, ChatLaunchEffect::NotStarted, None),
    };
    let Some(task_id) = bot.task_id.filter(|id| !id.trim().is_empty()) else {
        return diagnostic.record("task-bot-required", ChatLaunchEffect::NotStarted, None);
    };
    let mut files = Vec::with_capacity(file_inputs.len());
    for file in file_inputs {
        let root = match state.zones.resolve(file.zone_id.trim()).await {
            Ok(root) => root,
            Err(error) => return diagnostic.record(error.code(), ChatLaunchEffect::NotStarted, None),
        };
        let path = match crate::zones::browse::checked_file(&root, &file.path) {
            Ok(path) => path,
            Err(error) => return diagnostic.record(error.code(), ChatLaunchEffect::NotStarted, None),
        };
        if crate::runs::preflight::check_input_file(&path).is_err() {
            return diagnostic.record("file-input-unreadable", ChatLaunchEffect::NotStarted, None);
        }
        files.push(crate::scheduler::maps::ResolvedFile { id: file.id.clone(), path });
    }
    let launch = match chats::create_bot_chat(state, task_id, zone_id.clone(), input.clone(), files).await {
        Ok(launch) => launch,
        Err(_) => return diagnostic.record("chat-preparation-rejected", ChatLaunchEffect::NotStarted, None),
    };
    let creation_id = launch.view.id.clone();
    match launch.finish().await {
        Ok(()) => diagnostic.record("chat-launch-confirmed", ChatLaunchEffect::Started, Some(&creation_id)),
        Err(error) => diagnostic.record("chat-launch-failed", error.effect(), Some(&creation_id)),
    }
}
