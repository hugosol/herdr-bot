//! Startup-owned Trigger definitions and action diagnostics. This module does not own Chat execution.
use std::{collections::{BTreeMap, btree_map::Entry}, io::ErrorKind, path::Path};

use serde::Deserialize;
use serde_json::value::RawValue;

use crate::{AppState, chats::{self, ChatLaunchEffect, messaging}, files::FileStore, scheduler::bots};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Definition {
    id: String,
    enabled: bool,
    condition: Condition,
    action: Action,
    fallbacks: Vec<serde::de::IgnoredAny>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Condition {
    Startup,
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

impl Definition {
    fn validate(&self) -> Result<(), &'static str> {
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
        Ok(())
    }
}

fn load(path: &Path) -> BTreeMap<String, Option<Action>> {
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
                    Ok(()) => match rule.condition {
                        Condition::Startup => rule.enabled.then_some(rule.action),
                    },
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

/// Load one snapshot and dispatch enabled startup rules, once from the production entry point.
/// The application and its listener must already be initialized; neither page access nor a
/// file change enters this path. `FileStore::read` releases its lease before dispatch.
pub fn start(state: AppState, config_directory: &Path) {
    let path = config_directory.join("meta-data").join("triggers.json");
    for (id, action) in load(&path) {
        if let Some(action) = action {
            tokio::spawn(execute(state.clone(), id, action));
        }
    }
}

struct ActionDiagnostic<'a> {
    rule: &'a str,
    condition: &'a str,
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

async fn execute(state: AppState, id: String, action: Action) {
    let (bot_id, zone_id, input, file_inputs) = match action {
        Action::CallBot { bot_id, zone_id, input, file_inputs } => (bot_id, zone_id, input, file_inputs),
        Action::SendMessage { target, input } => {
            let (target_kind, identity) = match &target {
                messaging::Target::Chat { chat_id } => ("chat_id", chat_id.as_str()),
                messaging::Target::CurrentChief => ("recipient", "current_chief"),
            };
            let (outcome, reason, fallback) = match messaging::send(&state, &target, &input).await {
                Ok(()) => ("message-submitted", "-", "-"),
                Err(error) => {
                    let (outcome, reason) = error.diagnostic();
                    let fallback = error.fallback_candidate().map_or("-", messaging::MessageFallback::name);
                    (outcome, reason, fallback)
                }
            };
            eprintln!("[trigger] rule={id} condition=startup action=1 {target_kind}={identity:?} outcome={outcome} reason={reason} fallback_candidate={fallback}");
            return;
        }
    };
    let diagnostic = ActionDiagnostic {
        rule: &id, condition: "startup", ordinal: 1, target_kind: "bot_id", target: &bot_id,
    };
    let bot = match bots::resolve_bot(&state.bot_directory, &bot_id) {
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
        files.push(crate::scheduler::maps::ResolvedFile { id: file.id, path });
    }
    let launch = match chats::create_bot_chat(state, task_id, zone_id, input, files).await {
        Ok(launch) => launch,
        Err(_) => return diagnostic.record("chat-preparation-rejected", ChatLaunchEffect::NotStarted, None),
    };
    let creation_id = launch.view.id.clone();
    match launch.finish().await {
        Ok(()) => diagnostic.record("chat-launch-confirmed", ChatLaunchEffect::Started, Some(&creation_id)),
        Err(error) => diagnostic.record("chat-launch-failed", error.effect(), Some(&creation_id)),
    }
}
