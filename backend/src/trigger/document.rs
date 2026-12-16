use std::{collections::{BTreeMap, btree_map::Entry}, io::{self, ErrorKind}, path::Path};

use serde::{Deserialize, Serialize};
use serde_json::{Value, value::RawValue};
use sha2::{Digest, Sha256};

use crate::{AppState, files::{FileStore, PublishMode}};

use super::{Action, ActionError, DefinitionError, IdentifiedDefinition, Rule};

pub(crate) enum Error {
    Read(io::Error),
    File(serde_json::Error),
    Write(io::Error),
    Invalid { code: &'static str, message: String },
    Conflict,
    Unavailable,
}

impl Error {
    fn invalid(code: &'static str, message: impl Into<String>) -> Self {
        Self::Invalid { code, message: message.into() }
    }
}

#[derive(Serialize)]
pub(crate) struct DefinitionList {
    revision: String,
    items: Vec<DefinitionItem>,
}

#[derive(Serialize)]
struct DefinitionItem {
    index: usize,
    definition: Value,
    error: Option<&'static str>,
    #[serde(rename = "latestChatLaunches", skip_serializing_if = "Vec::is_empty")]
    launches: Vec<crate::chats::ChatCreationView>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Save {
    revision: String,
    index: Option<usize>,
    definition: Box<RawValue>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ValidateAction {
    action: Box<RawValue>,
}

fn read_bytes(result: io::Result<Vec<u8>>) -> Result<Option<Vec<u8>>, Error> {
    match result {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(Error::Read(error)),
    }
}

fn revision(bytes: Option<&[u8]>) -> String {
    match bytes {
        Some(bytes) => format!("{:x}", Sha256::digest(bytes)),
        None => "missing".to_owned(),
    }
}

fn entries(bytes: Option<&[u8]>) -> Result<Vec<&RawValue>, Error> {
    serde_json::from_slice(bytes.unwrap_or(b"[]")).map_err(Error::File)
}

fn parse_entries(raw: &[&RawValue], revision: String, mut rules: Option<&mut Vec<(String, Rule)>>) -> Result<DefinitionList, Error> {
    let mut items: Vec<DefinitionItem> = Vec::with_capacity(raw.len());
    let mut identities = BTreeMap::new();
    for (index, raw) in raw.iter().enumerate() {
        let definition = serde_json::from_str(raw.get()).map_err(Error::File)?;
        // Validate raw JSON first. Value collapses duplicate fields.
        let error = match IdentifiedDefinition::parse(raw) {
            Some(IdentifiedDefinition { id, rule }) => match identities.entry(id.clone()) {
                Entry::Vacant(entry) => {
                    entry.insert(index);
                    match rule {
                        Ok(rule) => {
                            if let Some(rules) = rules.as_deref_mut() { rules.push((id, rule)); }
                            None
                        }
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
        items.push(DefinitionItem { index, definition, error, launches: Vec::new() });
    }
    Ok(DefinitionList { revision, items })
}

fn migrate_action(action: &mut Value) -> bool {
    if action["type"] != "call_bot" { return false; }
    let mut changed = crate::chats::placement_migration::remove_placement(action);
    if let Some(snapshot) = action.get_mut("task_launch") {
        changed |= crate::chats::placement_migration::remove_placement(snapshot);
    }
    changed
}

fn startup_bytes(path: &Path) -> Result<Option<Vec<u8>>, Error> {
    FileStore::default().with(&[path.to_path_buf()], |access| {
        let Some(bytes) = read_bytes(access.read(path))? else { return Ok(None); };
        // Never round-trip unrelated (possibly invalid) definitions through Value:
        // normal validation must still see duplicate fields and original inputs.
        let mut replacements = BTreeMap::new();
        let mut raw = entries(Some(&bytes))?;
        for (index, entry) in raw.iter().enumerate() {
            let mut definition: Value = serde_json::from_str(entry.get()).map_err(Error::File)?;
            let mut changed = definition.get_mut("action").is_some_and(migrate_action);
            if let Some(fallbacks) = definition.get_mut("fallbacks").and_then(Value::as_array_mut) {
                for fallback in fallbacks {
                    changed |= fallback.get_mut("action").is_some_and(migrate_action);
                }
            }
            if changed && crate::chats::placement_migration::check_keys(entry).is_ok() {
                replacements.insert(index, serde_json::value::to_raw_value(&definition).map_err(Error::File)?);
            }
        }
        if replacements.is_empty() { return Ok(Some(bytes)); }
        for (&index, replacement) in &replacements { raw[index] = replacement; }
        let output = serde_json::to_vec_pretty(&raw).map_err(Error::File)?;
        access.replace(path, &output).map_err(Error::Write)?;
        Ok(Some(output))
    }).map_err(Error::Read)?
}

pub(super) fn load_startup(path: &Path) -> Vec<(String, Rule)> {
    let result = (|| {
        let bytes = startup_bytes(path)?;
        let mut rules = BTreeMap::new();
        for (index, raw) in entries(bytes.as_deref())?.into_iter().enumerate() {
            let Some(IdentifiedDefinition { id, rule }) = IdentifiedDefinition::parse(raw) else {
                eprintln!("[trigger] definition={} identity-invalid", index + 1);
                continue;
            };
            let rule = match rule {
                Ok(rule) => Some(rule),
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
                Entry::Vacant(entry) => { entry.insert(rule); }
            }
        }
        Ok(rules.into_iter().filter_map(|(id, rule)| rule.map(|rule| (id, rule))).collect())
    })();
    match result {
        Ok(rules) => return rules,
        Err(Error::Read(error)) => eprintln!("[trigger] definitions-read-failed: {error}"),
        Err(Error::File(error)) => eprintln!("[trigger] definitions-invalid line={} column={}", error.line(), error.column()),
        Err(Error::Write(error)) => eprintln!("[trigger] placement migration failed: {error}"),
        Err(_) => unreachable!("startup only reads or migrates definitions"),
    }
    Vec::new()
}

pub(crate) async fn list(state: &AppState) -> Result<DefinitionList, Error> {
    let path = state.triggers.path.clone();
    let list = tokio::task::spawn_blocking(move || {
        let bytes = read_bytes(FileStore::default().read(path))?;
        let bytes = bytes.as_deref();
        parse_entries(&entries(bytes)?, revision(bytes), None)
    }).await.map_err(|error| Error::Read(io::Error::other(error)))??;
    Ok(with_launches(state, list).await)
}

async fn with_launches(state: &AppState, mut list: DefinitionList) -> DefinitionList {
    for item in &mut list.items {
        if item.error.is_some() { continue; }
        let Some(id) = item.definition["id"].as_str() else { continue; };
        let ids = state.triggers.latest_chat_launches.lock().await.get(id).cloned();
        if let Some(ids) = ids {
            for creation in ids.iter() {
                if let Some(view) = state.chat_creations.get(creation).await { item.launches.push(view); }
            }
        }
    }
    list
}

pub(crate) async fn validate_action(state: &AppState, input: ValidateAction) -> Result<(), Error> {
    let action: Action = serde_json::from_str(input.action.get())
        .map_err(|error| Error::invalid("definition-invalid", format!("Trigger 动作格式无效：{error}")))?;
    action.validate().map_err(|code| Error::invalid(code, format!("Trigger 动作无效：{code}")))?;
    action.validate_launch(state, false).await.map_err(|error| Error::invalid(error.code, error.message))
}

pub(crate) async fn save(state: AppState, input: Save) -> Result<DefinitionList, Error> {
    update(state, Some(input)).await
}

pub(crate) async fn reload(state: AppState) -> Result<DefinitionList, Error> {
    update(state, None).await
}

async fn update(state: AppState, save: Option<Save>) -> Result<DefinitionList, Error> {
    // After acceptance a dropped HTTP request cannot separate publication from activation.
    tokio::spawn(async move {
        let _edit = state.triggers.edit.lock().await;
        if !state.triggers.is_running() { return Err(Error::Unavailable); }
        let path = &state.triggers.path;
        let bytes = read_bytes(FileStore::default().read(path))?;
        let bytes = bytes.as_deref();
        let current = revision(bytes);
        if save.as_ref().is_some_and(|input| input.revision != current) { return Err(Error::Conflict); }
        let mut raw = entries(bytes)?;
        let edited_action = if let Some(input) = &save {
            if let Some(index) = input.index {
                let before = raw.get_mut(index)
                    .ok_or_else(|| Error::invalid("trigger-index-invalid", "找不到此 Trigger 规则。"))?;
                let changed = check_edit(before, &input.definition)?;
                *before = &input.definition;
                changed.then_some(index)
            } else {
                let index = raw.len();
                raw.push(&input.definition);
                Some(index)
            }
        } else {
            None
        };
        let mut rules = Vec::with_capacity(raw.len());
        let mut list = parse_entries(&raw, current, Some(&mut rules))?;
        if let Some((index, code)) = list.items.iter().find_map(|item| item.error.map(|code| (item.index, code))) {
            return Err(Error::invalid(code, format!("Trigger 第 {} 条规则无效：{code}", index + 1)));
        }
        for (rule_index, (id, rule)) in rules.iter().enumerate() {
            let actions = std::iter::once(&rule.actions.initial).chain(rule.actions.fallbacks.iter().map(|fallback| &fallback.action));
            for (index, action) in actions.enumerate() {
                let edited = index == 0 && edited_action == Some(rule_index);
                action.validate_launch(&state, edited).await.map_err(|ActionError { code, message }| Error::invalid(code,
                    format!("Trigger {id} 的第 {} 个动作无效：{message}", index + 1)))?;
            }
        }
        let check = |observed: Option<&[u8]>| (observed == bytes).then_some(()).ok_or(Error::Conflict);
        if save.is_some() {
            let mut output = serde_json::to_vec_pretty(&raw).map_err(Error::File)?;
            output.push(b'\n');
            FileStore::default().with(std::slice::from_ref(path), |access| {
                if let Some(parent) = path.parent() { access.create_dir_all(parent).map_err(Error::Write)?; }
                access.publish_checked(path, &output, PublishMode::Replace,
                    |access| check(read_bytes(access.read(path))?.as_deref()), Error::Write)
            }).map_err(Error::Write)??;
            list.revision = revision(Some(&output));
        } else {
            check(read_bytes(FileStore::default().read(path))?.as_deref())?;
        }
        state.triggers.replace(rules).await?;
        Ok(with_launches(&state, list).await)
    }).await.map_err(|_| Error::Unavailable)?
}

fn check_edit(before: &RawValue, after: &RawValue) -> Result<bool, Error> {
    if !IdentifiedDefinition::parse(before).is_some_and(|definition| definition.rule.is_ok()) {
        return Err(Error::invalid("trigger-edit-read-only", "不能编辑无效的 Trigger 规则。"));
    }
    let before: Value = serde_json::from_str(before.get()).map_err(Error::File)?;
    let after: Value = serde_json::from_str(after.get()).map_err(Error::File)?;
    let original_action = &before["action"];
    let updated_action = &after["action"];
    if before["id"] != after["id"] || before["fallbacks"] != after["fallbacks"] {
        return Err(Error::invalid("trigger-edit-read-only", "规则 ID 和降级链不能修改。"));
    }
    Ok(original_action != updated_action)
}
