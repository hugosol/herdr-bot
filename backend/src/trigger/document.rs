use std::{collections::{BTreeMap, btree_map::Entry}, io::{self, ErrorKind}, path::Path};

use serde::{Deserialize, Serialize};
use serde_json::{Value, value::RawValue};
use sha2::{Digest, Sha256};

use crate::{AppState, files::{FileStore, PublishMode}};

use super::{ActionError, DefinitionError, IdentifiedDefinition, Rule};

pub(crate) enum Error {
    Read(io::Error),
    File(serde_json::Error),
    Write(io::Error),
    Invalid(ActionError),
    Conflict,
    Unavailable,
}

impl Error {
    fn invalid(code: &'static str, message: impl Into<String>) -> Self {
        Self::Invalid(ActionError::new(code, message))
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
pub(crate) struct Delete {
    revision: String,
    index: usize,
}

pub(crate) enum Update {
    Save(Save),
    Delete(Delete),
    Reload,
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
        items.push(DefinitionItem { index, definition, error });
    }
    Ok(DefinitionList { revision, items })
}

pub(super) fn load_startup(path: &Path) -> Vec<(String, Rule)> {
    let result = (|| {
        let bytes = read_bytes(FileStore::default().read(path))?;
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
        Err(_) => unreachable!("startup only reads definitions"),
    }
    Vec::new()
}

pub(crate) async fn list(state: &AppState) -> Result<DefinitionList, Error> {
    let path = state.triggers.path.clone();
    tokio::task::spawn_blocking(move || {
        let bytes = read_bytes(FileStore::default().read(path))?;
        let bytes = bytes.as_deref();
        parse_entries(&entries(bytes)?, revision(bytes), None)
    }).await.map_err(|error| Error::Read(io::Error::other(error)))?
}

impl Update {
    fn apply<'a>(&'a self, raw: &mut Vec<&'a RawValue>) -> Result<(), Error> {
        let invalid_index = || Error::invalid("trigger-index-invalid", "找不到此 Trigger 规则。");
        match self {
            Self::Save(Save { index: Some(index), definition, .. }) => {
                let before = raw.get_mut(*index).ok_or_else(invalid_index)?;
                let Some(original) = IdentifiedDefinition::parse(before).filter(|entry| entry.rule.is_ok()) else {
                    return Err(Error::invalid("trigger-edit-read-only", format!("不能编辑第 {} 条无效的 Trigger 规则。", index + 1)));
                };
                if IdentifiedDefinition::id(definition).is_some_and(|id| id != original.id) {
                    return Err(Error::invalid("trigger-edit-read-only", format!("Trigger {} 的规则 ID 不能修改。", original.id)));
                }
                *before = definition;
            }
            Self::Save(Save { index: None, definition, .. }) => raw.push(definition),
            Self::Delete(input) => {
                if input.index >= raw.len() { return Err(invalid_index()); }
                raw.remove(input.index);
            }
            Self::Reload => {}
        }
        Ok(())
    }
}

pub(crate) async fn update(state: AppState, update: Update) -> Result<DefinitionList, Error> {
    // After acceptance a dropped HTTP request cannot separate publication from activation.
    tokio::spawn(async move {
        let _edit = state.triggers.edit.lock().await;
        if !state.triggers.is_running() { return Err(Error::Unavailable); }
        let path = &state.triggers.path;
        let bytes = read_bytes(FileStore::default().read(path))?;
        let bytes = bytes.as_deref();
        let current = revision(bytes);
        let expected = match &update {
            Update::Save(input) => Some(&input.revision),
            Update::Delete(input) => Some(&input.revision),
            Update::Reload => None,
        };
        if expected.is_some_and(|revision| revision != &current) { return Err(Error::Conflict); }
        let mut raw = entries(bytes)?;
        update.apply(&mut raw)?;
        let mut rules = Vec::with_capacity(raw.len());
        let mut list = parse_entries(&raw, current, Some(&mut rules))?;
        for item in &list.items {
            if let Some(code) = item.error {
                let id = item.definition["id"].as_str().filter(|id| super::valid_id(id)).unwrap_or_default();
                return Err(Error::invalid(code, format!("Trigger 第 {} 条规则 {id} 无效：{code}", item.index + 1)));
            }
        }
        for (id, rule) in &rules {
            rule.action.validate_launch(&state).await.map_err(|mut error| {
                error.message = format!("Trigger {id} 的动作无效：{}", error.message);
                Error::Invalid(error)
            })?;
        }
        let check = |observed: Option<&[u8]>| (observed == bytes).then_some(()).ok_or(Error::Conflict);
        if expected.is_some() {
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
        Ok(list)
    }).await.map_err(|_| Error::Unavailable)?
}
