use std::{collections::BTreeMap, path::{Path, PathBuf}};

use serde::Serialize;
use serde_json::Value;

use super::Config;
use crate::tasks::Tasks;

pub(crate) struct StartupView {
    pub(crate) files: Vec<ConfigFile>,
}

#[derive(Serialize)]
pub(crate) struct ConfigFile {
    path: PathBuf,
    entries: Vec<Entry>,
    error: Option<&'static str>,
}

#[derive(Serialize)]
struct Entry {
    key: String,
    value: Value,
}

impl StartupView {
    pub(crate) fn capture(config: &Config) -> (Self, BTreeMap<String, String>) {
        let effective = serde_json::to_value(config).expect("validated config serializes as JSON");
        let mut main = Vec::new();
        let mut local = Vec::new();
        let mut prompts = BTreeMap::new();
        flatten(effective, String::new(), None, false, &mut |key, value, array_key, sensitive| {
            if !sensitive {
                let scalar = match &value {
                    Value::String(text) => Some(text.clone()),
                    Value::Bool(_) | Value::Number(_) => Some(value.to_string()),
                    _ => None,
                };
                if let Some(text) = scalar {
                    prompts.insert(key.clone(), text);
                }
            }
            if config.source.local_keys.contains(array_key.unwrap_or(&key)) {
                local.push(entry(key, value, sensitive));
            } else if config.source.main_file.is_some() {
                main.push(entry(key, value, sensitive));
            }
        });
        let files = [(config.source.main_file.as_deref(), main), (config.local_file.as_deref(), local)]
            .into_iter().filter_map(|(path, entries)| path.map(|path| ConfigFile::valid(path, entries))).collect();
        (Self { files }, prompts)
    }
}

impl ConfigFile {
    fn valid(path: &Path, entries: Vec<Entry>) -> Self {
        Self { path: path.to_path_buf(), entries, error: None }
    }

    pub(crate) fn task_options(tasks: &Tasks) -> Self {
        let path = tasks.metadata_file();
        match tasks.catalog() {
            Ok(catalog) => {
                let effective = serde_json::to_value(catalog).expect("validated Task options serialize as JSON");
                let mut entries = Vec::new();
                flatten(effective, String::new(), None, false, &mut |key, value, _, sensitive| {
                    entries.push(entry(key, value, sensitive));
                });
                Self::valid(path, entries)
            }
            // Parser diagnostics can quote arbitrary file contents.
            Err(_) => Self {
                path: path.to_path_buf(),
                entries: Vec::new(),
                error: Some("无法读取 Task 选项配置，或配置内容无效。"),
            },
        }
    }
}

pub(super) fn field_key(parent: &str, name: &str) -> String {
    if !name.is_empty() && name.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-')) {
        if parent.is_empty() { name.to_owned() } else { format!("{parent}.{name}") }
    } else {
        let mut quoted = serde_json::to_string(name).expect("string serializes as JSON");
        if quoted.contains('}') {
            quoted = quoted.replace('}', "\\u007d");
        }
        format!("{parent}[{quoted}]")
    }
}

fn flatten(
    value: Value,
    key: String,
    array_key: Option<&str>,
    sensitive: bool,
    push: &mut impl FnMut(String, Value, Option<&str>, bool),
) {
    match value {
        Value::Object(fields) if !fields.is_empty() => {
            for (name, value) in fields {
                let sensitive = sensitive || sensitive_key(&name);
                flatten(value, field_key(&key, &name), array_key, sensitive, push);
            }
        }
        Value::Array(items) if !items.is_empty() => {
            for (index, item) in items.into_iter().enumerate() {
                flatten(item, format!("{key}[{index}]"), array_key.or(Some(&key)), sensitive, push);
            }
        }
        value => {
            let sensitive = sensitive || value.as_str().is_some_and(credential_url);
            push(key, value, array_key, sensitive);
        }
    }
}

fn entry(key: String, value: Value, sensitive: bool) -> Entry {
    let value = if sensitive && matches!(&value, Value::String(_) | Value::Number(_) | Value::Bool(_)) {
        Value::String("[redacted]".into())
    } else {
        value
    };
    Entry { key, value }
}

fn sensitive_key(key: &str) -> bool {
    let normalized = key.bytes().filter(u8::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase() as char).collect::<String>();
    ["password", "passwd", "passphrase", "secret", "token", "credential", "authorization",
     "authentication", "apikey", "privatekey", "accesskey", "bearer", "cookie"]
        .into_iter().any(|part| normalized.contains(part))
        || normalized == "auth"
}

fn credential_url(text: &str) -> bool {
    let Some((_, after_scheme)) = text.split_once("://") else { return false };
    let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or_default();
    authority.contains('@') || after_scheme.split_once('?').is_some_and(|(_, query)| {
        query.split(['&', '#']).filter_map(|part| part.split_once('='))
            .any(|(key, _)| key.eq_ignore_ascii_case("key") || sensitive_key(key))
    })
}

