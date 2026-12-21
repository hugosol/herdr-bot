use std::{collections::BTreeMap, path::{Path, PathBuf}, sync::Arc};

use serde::Serialize;
use serde_json::Value;

use super::{Config, Diagnostic};

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
enum Resolution {
    Effective,
    Unset,
    Dependency,
    Invalid,
    Inactive,
    Missing,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Comparison {
    local_file: Arc<str>,
    local: Option<String>,
    effective: Option<String>,
    state: Resolution,
    required: bool,
    overridden: bool,
    conflict: bool,
}

impl Comparison {
    pub(super) fn new(local_file: Arc<str>, required: bool, overridden: bool, conflict: bool) -> Self {
        Self { local_file, local: None, effective: None, state: Resolution::Missing, required, overridden, conflict }
    }
}

// Match before flattening: an array is one declaration, and a quoted key may contain dots.
fn compare_values(report: &mut [Diagnostic], table: &toml::Table, config: Option<&Config>) {
    fn visit(
        table: &toml::Table, parent: &str, pending: &mut BTreeMap<&str, &mut Comparison>, config: Option<&Config>,
    ) {
        for (name, value) in table {
            if pending.is_empty() { break; }
            let key = field_key(parent, name);
            if let Some(item) = pending.remove(key.as_str()) {
                if let Some(config) = config {
                    if !value.is_table() && config.feature_error(&key).is_none()
                        && !matches!(item.state, Resolution::Unset | Resolution::Dependency | Resolution::Invalid)
                    {
                        item.effective = Some(if config.roots.sensitive(&key) {
                            "[redacted]".into()
                        } else {
                            safe_value(&key, value)
                        });
                        item.state = Resolution::Effective;
                    }
                } else {
                    item.local = Some(safe_value(&key, value));
                    item.state = if value.as_str() == Some(super::keys::UNSET) {
                        Resolution::Unset
                    } else if value.is_table() {
                        Resolution::Invalid
                    } else {
                        Resolution::Inactive
                    };
                }
            }
            if let Some(children) = value.as_table() {
                visit(children, &key, pending, config);
            }
        }
    }
    let mut pending: BTreeMap<_, _> = report.iter_mut().filter_map(|d| {
        d.comparison.as_deref_mut().map(|item| (d.key.as_str(), item))
    }).collect();
    visit(table, "", &mut pending, config);
}

pub(super) fn compare_local(report: &mut [Diagnostic], table: &toml::Table) {
    compare_values(report, table, None);
}

pub(super) fn mark_problems(report: &mut [Diagnostic]) {
    let mut sources: BTreeMap<_, _> = BTreeMap::new();
    let mut problems = Vec::new();
    for item in report {
        if let Some(comparison) = item.comparison.as_deref_mut() {
            sources.insert(item.key.as_str(), comparison);
        } else {
            let state = match item.kind {
                "unset" => Resolution::Unset,
                "dependency" => Resolution::Dependency,
                "error" | "required" => Resolution::Invalid,
                _ => continue,
            };
            problems.push((item.key.as_str(), state));
        }
    }
    for (key, state) in problems {
        if let Some(item) = sources.get_mut(key) { item.state = state; }
    }
}
use crate::tasks::Tasks;

pub(crate) struct StartupView {
    pub(crate) effective: Vec<ConfigFile>,
    pub(crate) source: Arc<[ConfigFile]>,
    pub(crate) diagnostics: Vec<super::Diagnostic>,
}

#[derive(Debug)]
pub(crate) struct ConfigFile {
    path: PathBuf,
    entries: Vec<Entry>,
    error: Option<&'static str>,
}

#[derive(Debug, Serialize)]
struct Entry<K = String, V = Value> {
    key: K,
    value: V,
}

struct Entries<'a> {
    startup: &'a [Entry],
    origin: Option<&'a str>,
}

impl Serialize for Entries<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeSeq;

        let mut seq = serializer.serialize_seq(Some(self.startup.len() + usize::from(self.origin.is_some())))?;
        for entry in self.startup {
            seq.serialize_element(entry)?;
        }
        if let Some(origin) = self.origin {
            seq.serialize_element(&Entry { key: super::keys::API_URL, value: origin })?;
        }
        seq.end()
    }
}

impl StartupView {
    pub(crate) fn capture(config: &Config) -> (Self, BTreeMap<String, Result<String, String>>) {
        let document = config.to_document().expect("validated config serializes as TOML");
        let mut diagnostics = config.source.diagnostics.clone();
        mark_problems(&mut diagnostics);
        compare_values(&mut diagnostics, &document, Some(config));
        let effective = serde_json::to_value(document).expect("validated config serializes as JSON");
        let main_path = config.source.files.first().map_or(config.base_directory.as_path(), |file| file.path.as_path());
        let mut main = Vec::new();
        let mut local = Vec::new();
        let mut prompts = BTreeMap::new();
        for problem in &config.source.diagnostics {
            if matches!(problem.kind, "unset" | "dependency" | "error") {
                prompts.insert(problem.key.clone(), Err(problem.message.clone()));
            }
        }
        flatten(effective, String::new(), None, false, &mut |key, value, array_key, sensitive| {
            if key == "core.values" || super::keys::runtime_key(&key) || config.feature_error(&key).is_some() { return; }
            let sensitive = sensitive || config.roots.sensitive(&key) || array_key.is_some_and(|k| config.roots.sensitive(k));
            if !sensitive {
                let scalar = match &value {
                    Value::String(text) => Some(text.clone()),
                    Value::Bool(_) | Value::Number(_) => Some(value.to_string()),
                    _ => None,
                };
                if let Some(text) = scalar {
                    prompts.insert(key.clone(), Ok(text));
                }
            }
            if config.source.local_keys.contains(array_key.unwrap_or(&key)) {
                local.push(entry(key, value, sensitive));
            } else {
                main.push(entry(key, value, sensitive));
            }
        });
        let mut effective = vec![ConfigFile::valid(main_path, main)];
        if let Some(path) = &config.local_file {
            effective.push(ConfigFile::valid(path, local));
        }
        (Self {
            effective,
            source: Arc::clone(&config.source.files),
            diagnostics,
        }, prompts)
    }
}

impl ConfigFile {
    pub(crate) fn readback<'a>(&'a self, origin: Option<&'a str>) -> impl Serialize + 'a {
        #[derive(Serialize)]
        struct File<'a> {
            path: &'a Path,
            entries: Entries<'a>,
            error: Option<&'static str>,
        }
        File { path: &self.path, entries: Entries { startup: &self.entries, origin }, error: self.error }
    }

    fn valid(path: &Path, entries: Vec<Entry>) -> Self {
        Self { path: path.to_path_buf(), entries, error: None }
    }

    pub(super) fn local_error(path: &Path) -> Self {
        Self { path: path.to_path_buf(), entries: Vec::new(), error: Some("无法读取本机配置，或配置内容无效。") }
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
pub(super) fn private_host_settings(key: &str) -> bool {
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

pub(super) fn safe_value(key: &str, value: &toml::Value) -> String {
    // An aggregate can carry credentials at any depth. Do not expose a partial diff.
    fn hidden(value: &toml::Value) -> bool {
        match value {
            toml::Value::Table(fields) => fields.iter().any(|(key, v)| sensitive_key(key) || hidden(v)),
            toml::Value::Array(items) => items.iter().any(hidden),
            toml::Value::String(text) => credential_url(text),
            _ => false,
        }
    }
    if key.split(['.', '[', ']', '"']).any(sensitive_key)
        || value.is_table() && (matches!(key, "core" | "core.agent_host") || key.starts_with("core.agent_host.implementations"))
        || key.starts_with("core.agent_host.implementations") && key.contains(".config")
        || hidden(value)
    {
        "[redacted]".into()
    } else {
        value.to_string()
    }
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

pub(super) fn sensitive_key(key: &str) -> bool {
    let normalized = key.bytes().filter(u8::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase() as char).collect::<String>();
    ["password", "passwd", "passphrase", "secret", "token", "credential", "authorization",
     "authentication", "apikey", "privatekey", "accesskey", "bearer", "cookie"]
        .into_iter().any(|part| normalized.contains(part))
        || normalized == "auth"
}

pub(super) fn credential_url(text: &str) -> bool {
    let Some((_, after_scheme)) = text.split_once("://") else { return false };
    let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or_default();
    authority.contains('@') || after_scheme.split_once('?').is_some_and(|(_, query)| {
        query.split(['&', '#']).filter_map(|part| part.split_once('='))
            .any(|(key, _)| key.eq_ignore_ascii_case("key") || sensitive_key(key))
    })
}

