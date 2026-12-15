use std::{collections::BTreeMap, path::{Path, PathBuf}, sync::Arc};

use serde::Serialize;
use serde_json::Value;

use super::Config;
use crate::tasks::Tasks;

pub(crate) struct StartupView {
    pub(crate) effective: Vec<ConfigFile>,
    pub(crate) source: Arc<[ConfigFile]>,
}

#[derive(Debug, Serialize)]
pub(crate) struct ConfigFile {
    path: PathBuf,
    entries: Vec<Entry>,
    error: Option<&'static str>,
}

#[derive(Debug, Serialize)]
struct Entry {
    key: String,
    value: Value,
}

impl StartupView {
    pub(crate) fn capture(config: &Config) -> (Self, BTreeMap<String, String>) {
        let effective = serde_json::to_value(config.to_document().expect("validated config serializes as TOML"))
            .expect("validated config serializes as JSON");
        let main_path = config.source.files.first().map(|file| file.path.as_path());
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
            } else if main_path.is_some() {
                main.push(entry(key, value, sensitive));
            }
        });
        let effective = [(main_path, main), (config.local_file.as_deref(), local)]
            .into_iter().filter_map(|(path, entries)| path.map(|path| ConfigFile::valid(path, entries))).collect();
        (Self { effective, source: Arc::clone(&config.source.files) }, prompts)
    }
}

impl ConfigFile {
    fn valid(path: &Path, entries: Vec<Entry>) -> Self {
        Self { path: path.to_path_buf(), entries, error: None }
    }

    pub(super) fn from_source(path: &Path, table: &toml::Table) -> Self {
        let mut entries = Vec::new();
        flatten_source_fields(table, "", false, &mut entries);
        Self::valid(path, entries)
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
            Err(_) => Self::task_options_error(path),
        }
    }

    pub(crate) fn task_options_source(tasks: &Tasks) -> Self {
        let path = tasks.metadata_file();
        match tasks.catalog_source() {
            Ok(table) => Self::from_source(path, &table),
            Err(_) => Self::task_options_error(path),
        }
    }

    fn task_options_error(path: &Path) -> Self {
        // Parser diagnostics can quote arbitrary file contents.
        Self {
            path: path.to_path_buf(),
            entries: Vec::new(),
            error: Some("无法读取 Task 选项配置，或配置内容无效。"),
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

// A trusted implementation chooses its own setting names; key heuristics
// cannot tell which values or nested names it considers private.
fn private_host_settings(key: &str) -> bool {
    key.starts_with("core.agent_host.implementations") && key.ends_with(".config")
}

fn flatten(
    value: Value,
    key: String,
    array_key: Option<&str>,
    sensitive: bool,
    push: &mut impl FnMut(String, Value, Option<&str>, bool),
) {
    if private_host_settings(&key) {
        push(key, redacted(), array_key, true);
        return;
    }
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

fn flatten_source_fields(table: &toml::Table, parent: &str, sensitive: bool, entries: &mut Vec<Entry>) {
    for (name, value) in table {
        flatten_source(value, field_key(parent, name), sensitive || sensitive_key(name), entries);
    }
}

fn flatten_source(value: &toml::Value, key: String, sensitive: bool, entries: &mut Vec<Entry>) {
    use toml::Value as Toml;

    if private_host_settings(&key) {
        entries.push(Entry { key, value: redacted() });
        return;
    }
    let value = match value {
        Toml::Table(table) if !table.is_empty() => {
            return flatten_source_fields(table, &key, sensitive, entries);
        }
        Toml::Array(items) if !items.is_empty() => {
            for (index, item) in items.iter().enumerate() {
                flatten_source(item, format!("{key}[{index}]"), sensitive, entries);
            }
            return;
        }
        Toml::Table(_) => Value::Object(Default::default()),
        Toml::Array(_) => Value::Array(Vec::new()),
        _ if sensitive || value.as_str().is_some_and(credential_url) => redacted(),
        Toml::String(text) => Value::String(text.clone()),
        Toml::Integer(number) => Value::from(*number),
        Toml::Float(number) => serde_json::Number::from_f64(*number)
            .map_or_else(|| Value::String(number.to_string()), Value::Number),
        Toml::Boolean(flag) => Value::Bool(*flag),
        Toml::Datetime(datetime) => Value::String(datetime.to_string()),
    };
    entries.push(Entry { key, value });
}

fn redacted() -> Value {
    Value::String("[redacted]".into())
}

fn entry(key: String, value: Value, sensitive: bool) -> Entry {
    let value = if sensitive && matches!(&value, Value::String(_) | Value::Number(_) | Value::Bool(_)) {
        redacted()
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

