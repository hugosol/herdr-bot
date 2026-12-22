use std::{collections::BTreeMap, path::{Path, PathBuf}};

use anyhow::{Context, Result, bail};
use toml::{Table, Value};

use super::{Config, Diagnostic, view};
use crate::paths::{self, Roots, Setting};

const FIELDS: [(&str, &str); 5] = [
    ("listen_addr", "core.server.listen_addr"),
    ("agent_host", "core.agent_host"),
    ("pi_durable", "core.agent.pi-durable"),
    ("values", "core.values"),
    ("proxy", PROXY),
];
const PATH_GROUPS: [&str; 2] = ["core.roots", "core.agent.harnesses"];
const TOOLKIT: &str = "core.agent.toolkit";
const STREAMING: &str = "core.operations.streaming";
pub(crate) const AUTH_FILE: &str = "core.agent.pi-durable.auth_file";
pub(crate) const NATIVE_MODULE: &str = "core.agent.pi-durable.native_workflow.module";
const PROXY: &str = "core.server.proxy";
pub(crate) const UNSET: &str = "/*unset*/";
pub(crate) const API_URL: &str = "core.values.api_url";

pub(super) fn runtime_key(key: &str) -> bool {
    key.strip_prefix(API_URL).is_some_and(|tail| tail.is_empty() || tail.starts_with(['.', '[']))
}

pub(crate) fn core_path(key: &str) -> bool {
    matches!(key, TOOLKIT | STREAMING | NATIVE_MODULE) || PATH_GROUPS.iter().any(|group| {
        key.strip_prefix(group).is_some_and(|rest| rest.starts_with(['.', '[']))
    })
}

/// Check each source before merging so an override cannot hide a retired key.
pub(crate) fn parse(raw: &str) -> Result<Table> {
    let table: Table = toml::from_str(raw).map_err(|_| anyhow::anyhow!("配置 TOML 语法无效"))?;
    for key in ["core.node", "core.agent.pi-durable.node"] {
        let mut parts = key.split('.');
        if let Some(root) = table.get(parts.next().unwrap())
            && parts.try_fold(root, |value, name| value.get(name)).is_some()
        {
            bail!("配置键 {key} 已移除，指定 Node.js 时请使用 environment.core.node.executable");
        }
    }
    for key in ["operations.streaming", "roots.zone_parent", "agent.pi-durable.native_workflow.module", "server.proxy"] {
        if table.get("features").and_then(|v| key.split('.').try_fold(v, |v, part| v.get(part))).is_some() {
            bail!("配置键 features.{key} 已迁移到 core.{key}，请先离线迁移配置和引用");
        }
    }
    for key in [
        "data_directory",
        "sessions.history_file",
        "zones.registry_file",
        "scheduler.run_directory",
        "core.roots.suite_resources",
        "suites.generated_directory",
        "core.agent.pi-durable.data_directory",
    ] {
        let mut parts = key.split('.');
        if let Some(value) = table.get(parts.next().unwrap())
            && parts.try_fold(value, |value, name| value.get(name)).is_some()
        {
            bail!("配置键 {key} 已移除，请核对运行数据位置并仅使用 core.roots.data");
        }
    }
    Ok(table)
}

fn take(table: &mut Table, path: &str) -> Result<Option<Value>> {
    let Some((head, tail)) = path.split_once('.') else { return Ok(table.remove(path)); };
    let Some(value) = table.get_mut(head) else { return Ok(None); };
    let child = value.as_table_mut().with_context(|| format!("配置 {head} 必须是表"))?;
    let value = take(child, tail)?;
    if child.is_empty() { table.remove(head); }
    Ok(value)
}

fn put(table: &mut Table, path: &str, value: Value) {
    if let Some((head, tail)) = path.split_once('.') {
        let child = table.entry(head.to_owned()).or_insert_with(|| Value::Table(Table::new()));
        put(child.as_table_mut().expect("configuration groups are tables"), tail, value);
    } else if let Some(Value::Table(existing)) = table.get_mut(path)
        && let Value::Table(fields) = value
    {
        existing.extend(fields);
    } else {
        table.insert(path.to_owned(), value);
    }
}

pub(crate) fn feature(key: &str) -> bool {
    key == "features" || key.starts_with("features.") || key.starts_with("features[")
}

const GROUPS: &[&str] = &[
    "core", "features", "core.agent", "core.roots", "core.agent.harnesses", "core.server",
    "core.values", "core.agent_host", "core.agent.pi-durable", "core.operations",
];

pub(super) fn service_input(key: &str) -> bool {
    if binding_path(key) { return false; }
    GROUPS.contains(&key)
        || matches!(key, "core.server.listen_addr" | "core.roots.data" | "static_directory" | "local_file")
        || key.starts_with("core.agent_host.")
        || matches!(key.split('.').next(), Some("mdns" | "shutdown" | "sessions" | "tasks" | "suites" | "toolchain" | "git" | "scheduler" | "zones"))
}

fn binding_path(key: &str) -> bool {
    if key == "zones.create_parent_directory" { return true; }
    let Some(operation) = key.strip_prefix("operations.") else { return false; };
    matches!(operation.strip_prefix("app.").unwrap_or(operation),
        "start.script" | "start.working_directory" | "stop.script" | "stop.working_directory")
}

struct Input<'a> {
    value: &'a Value,
    sensitive: bool,
}

/// Index the merged TOML once. The original key determines the source of a
/// literal, even when another file references it through several aliases.
#[derive(Default)]
struct Inputs<'a>(BTreeMap<String, Input<'a>>);

impl<'a> Inputs<'a> {
    fn new(table: &'a Table) -> Self {
        let mut inputs = Self::default();
        for (name, value) in table {
            if name != "environment" {
                inputs.add(view::field_key("", name), value, view::sensitive_key(name));
            }
        }
        // Only product-owned executable fields are interpreted inside a host's
        // private settings. Other implementations own their strings verbatim.
        if let Some(hosts) = table.get("core").and_then(|v| v.get("agent_host"))
            .and_then(|v| v.get("implementations")).and_then(Value::as_table)
        {
            for (name, host) in hosts {
                let Some(config) = host.get("config").and_then(Value::as_table) else { continue; };
                let prefix = view::field_key("core.agent_host.implementations", name);
                let entry = inputs.resolve(&format!("{prefix}.entry"), &|_| Path::new("."));
                let Ok(Value::String(entry)) = entry.value else { continue; };
                if [super::APP_ENTRY, super::TUI_ENTRY, "agent-host/app.mts", "agent-host/tui.mts"]
                    .iter().any(|suffix| Path::new(&entry).ends_with(suffix))
                {
                    for field in super::HOST_COMMANDS {
                        if let Some(value) = config.get(field) {
                            inputs.add(format!("{prefix}.config.{field}"), value, true);
                        }
                    }
                }
            }
        }
        inputs
    }

    fn add(&mut self, key: String, value: &'a Value, sensitive: bool) {
        if key == API_URL || view::private_host_settings(&key) { return; }
        let sensitive = sensitive || value.as_str().is_some_and(view::credential_url);
        match value {
            Value::Table(table) => for (name, child) in table {
                self.add(view::field_key(&key, name), child, sensitive || view::sensitive_key(name));
            },
            Value::Array(items) => for (index, child) in items.iter().enumerate() {
                self.add(format!("{key}[{index}]"), child, sensitive);
            },
            _ => {}
        }
        self.0.insert(key, Input { value, sensitive });
    }

    fn resolve<'b>(&self, key: &str, base_for: &impl Fn(&str) -> &'b Path) -> Setting {
        let mut chain = Vec::new();
        let mut base = base_for(key);
        let mut sensitive = false;
        let value = self.follow(key, base_for, &mut base, &mut sensitive, &mut chain)
            .map_err(|error| format!("{}：{error}", chain.join(" → ")));
        // Only consumers needed to construct the service can block startup.
        // A referenced operation path is checked when that operation is used.
        let deferred = if binding_path(key) {
            chain.len() > 1
        } else {
            !service_input(key)
        };
        let unset = value.is_err() && self.0.get(key).and_then(|input| input.value.as_str()) == Some(UNSET);
        let chain = (chain.len() > 1 && value.is_ok()).then(|| chain.join(" → "));
        Setting { value, chain, base: base.to_owned(), sensitive, deferred, unset }
    }

    fn follow<'s, 'b>(&'s self, mut key: &'s str, base_for: &impl Fn(&str) -> &'b Path,
        base: &mut &'b Path, sensitive: &mut bool, chain: &mut Vec<&'s str>) -> Result<Value>
    {
        let mut suffixes = Vec::new();
        let mut needs_path = binding_path(key) || key == NATIVE_MODULE;
        let mut core = chain.iter().any(|ancestor| ancestor.starts_with("core."));
        let first = key;
        loop {
            if !chain.is_empty() && key.starts_with("core.agent_host.implementations") && key.contains(".config") {
                bail!("不能引用宿主私有配置");
            }
            let cyclic = chain.contains(&key);
            chain.push(key);
            if cyclic { bail!("循环引用"); }
            if core && feature(key) { bail!("核心配置不能依赖功能配置"); }
            core |= key.starts_with("core.");
            needs_path |= core_path(key);
            let input = self.0.get(key).context("缺少配置键")?;
            *sensitive |= input.sensitive;
            let source = key.match_indices('[').find_map(|(i, _)| {
                key.as_bytes().get(i + 1).is_some_and(u8::is_ascii_digit).then_some(&key[..i])
            }).unwrap_or(key);
            *base = base_for(source);
            let value = input.value;
            if let Some(text) = value.as_str() {
                if text == UNSET { bail!("未设置"); }
                if let Some((target, suffix)) = paths::expression(Path::new(text))? {
                    if !suffix.is_empty() { suffixes.push(suffix); }
                    key = target;
                    continue;
                }
            }
            if needs_path || !suffixes.is_empty() {
                let text = value.as_str().context("类型错误：需要路径字符串")?;
                let mut path = paths::path_value(text, base, false)?;
                for suffix in suffixes.into_iter().rev() {
                    path = paths::absolute(Path::new(suffix), &path)?;
                }
                return Ok(Value::String(path.to_string_lossy().into_owned()));
            }
            let depth = chain.len();
            let mut member = |child: String| -> Result<Value> {
                let (name, _) = self.0.get_key_value(&child).expect("indexed TOML member");
                let resolved = self.follow(name, base_for, &mut base_for(name), sensitive, chain)?;
                chain.truncate(depth);
                Ok(resolved)
            };
            return match value {
                Value::Array(items) => (0..items.len()).map(|i| member(format!("{key}[{i}]")))
                    .collect::<Result<Vec<_>>>().map(Value::Array),
                Value::Table(table) if first == key && depth > 1 => table.keys().map(|name| {
                    member(view::field_key(key, name)).map(|v| (name.clone(), v))
                }).collect::<Result<Table>>().map(Value::Table),
                Value::Table(_) => bail!("类型错误：需要配置值，不能引用配置表"),
                _ => Ok(value.clone()),
            };
        }
    }
}

pub(super) fn listen_addr(merged: &Table) -> Option<std::net::SocketAddr> {
    let setting = Inputs::new(merged).resolve("core.server.listen_addr", &|_| Path::new("."));
    setting.value.ok()?.as_str()?.parse().ok()
}

pub(super) fn resolve_path<'a>(merged: &Table, key: &str, fallback: &Path,
    base_for: impl Fn(&str) -> &'a Path) -> Result<PathBuf>
{
    let inputs = Inputs::new(merged);
    if !inputs.0.contains_key(key) {
        if let Some((group, _)) = key.split_once('.') && merged.get(group).is_some_and(|v| !v.is_table()) {
            bail!("配置 {group} 必须是表");
        }
        return paths::absolute(fallback, base_for(key));
    }
    let setting = inputs.resolve(key, &base_for);
    anyhow::ensure!(!setting.sensitive, "配置 {key} 是敏感值，不能作为公开路径");
    let value = setting.value.map_err(anyhow::Error::msg)?;
    paths::path_value(value.as_str().with_context(|| format!("配置 {key} 必须是路径字符串"))?, &setting.base, false)
}

fn diagnostic(key: &str, kind: &'static str, message: String) -> Diagnostic {
    if key.starts_with("core.agent_host.implementations.") && let Some((prefix, field)) = key.split_once(".config.")
        && !super::HOST_COMMANDS.contains(&field)
    {
        return Diagnostic { kind, key: format!("{prefix}.config"), message: "宿主私有配置无效".into(), sources: vec![], comparison: None };
    }
    Diagnostic { kind, key: key.to_owned(), message, sources: vec![], comparison: None }
}

fn validate(key: &str, value: &Value, base: &Path) -> Result<()> {
    let implementation = key.starts_with("core.agent_host.implementations");
    let command = implementation && key.contains(".config.") && key.rsplit('.').next().is_some_and(|field| super::HOST_COMMANDS.contains(&field));
    if command || (implementation && key.ends_with(".entry")) ||
        key == AUTH_FILE
    {
        paths::path_value(value.as_str().context("类型错误：需要路径字符串")?, base, command)?;
    }
    match key {
        _ if GROUPS.contains(&key) => bail!("配置必须是表"),
        "core.server.listen_addr" if !value.as_str().is_some_and(|v| v.parse::<std::net::SocketAddr>().is_ok()) =>
            bail!("监听地址必须是 IP:端口"),
        "core.agent_host.active" if !value.as_str().is_some_and(|v| !v.trim().is_empty()) => bail!("需要非空字符串"),
        PROXY if !value.as_str().is_some_and(super::valid_proxy_url) =>
            bail!("代理必须是无凭据的 http、socks5 或 socks5h 地址，且指定有效端口"),
        _ => {}
    }
    Ok(())
}

pub(super) fn snapshot<'a>(table: &mut Table, base_for: impl Fn(&str) -> &'a Path) -> (Roots, Vec<Diagnostic>) {
    if let Some(core) = table.entry("core").or_insert_with(|| Value::Table(Table::new())).as_table_mut()
        && let Some(roots) = core.entry("roots").or_insert_with(|| Value::Table(Table::new())).as_table_mut()
    {
        roots.entry("data").or_insert_with(|| Value::String(".data".into()));
    }
    let inputs = Inputs::new(table);
    let mut settings = BTreeMap::new();
    let mut diagnostics = Vec::new();
    for (key, input) in &inputs.0 {
        if input.value.is_table() && !core_path(key) && !matches!(key.as_str(), PROXY | NATIVE_MODULE | "core.server.listen_addr") { continue; }
        let mut setting = inputs.resolve(key, &base_for);
        if (binding_path(key) || key == NATIVE_MODULE) && setting.sensitive {
            let chain = setting.chain.as_deref().unwrap_or(key);
            setting.value = Err(format!("{chain}：不能将敏感值用作公开路径"));
        }
        if key == "core.agent_host.active" && setting.sensitive {
            setting.value = Err("不能用敏感值选择公开的宿主名称".into());
        }
        if let Ok(value) = &setting.value && let Err(error) = validate(key, value, &setting.base) {
            let chain = setting.chain.as_deref().unwrap_or(key);
            setting.value = Err(format!("{chain}：{error}"));
        }
        if let Err(reason) = &setting.value {
            let kind = match input.value.as_str() {
                Some(UNSET) => "unset",
                Some(s) if s.starts_with("${") => "dependency",
                _ => "error",
            };
            diagnostics.push(diagnostic(key, kind, reason.clone()));
        }
        settings.insert(key.clone(), setting);
    }
    let roots = Roots(settings.into(), Default::default());
    apply(table, "", &roots);
    (roots, diagnostics)
}

fn apply(table: &mut Table, prefix: &str, roots: &Roots) {
    table.retain(|name, value| {
        let key = view::field_key(prefix, name);
        if key == API_URL { return false; }
        if let Some(setting) = roots.0.get(&key) {
            match &setting.value {
                Ok(resolved) => *value = resolved.clone(),
                Err(_) => return binding_path(&key) || !setting.deferred,
            }
        } else if let Value::Table(children) = value {
            apply(children, &key, roots);
        }
        true
    });
}

pub(super) fn require_service(roots: &Roots, diagnostics: &[Diagnostic]) -> Result<()> {
    if let Some(problem) = diagnostics.iter().find(|d| !roots.0.get(&d.key).is_some_and(|s| s.deferred)) {
        bail!("配置 {} 无效：{}", problem.key, problem.message);
    }
    Ok(())
}

pub(super) fn diagnostics(merged: &Table) -> Vec<Diagnostic> {
    let mut table = merged.clone();
    let (_, mut issues) = snapshot(&mut table, |_| Path::new("."));
    if table.get("core").and_then(|v| v.get("server")).and_then(|v| v.get("listen_addr")).is_none() {
        issues.push(diagnostic("core.server.listen_addr", "required", "缺少监听地址".into()));
    }
    // The legacy host is migrated before strict loading and has its own checks.
    if let Some(core) = table.get_mut("core").and_then(Value::as_table_mut) {
        core.remove("herdr");
    }
    let config = match into_runtime(table) {
        Ok((runtime, _)) => deserialize(runtime),
        Err(error) => match error.downcast::<Diagnostic>() {
            Ok(issue) => Err(issue),
            Err(_) => return issues,
        },
    };
    match config {
        Err(mut issue) if !issues.iter().any(|d| d.key == issue.key) => {
            issue.kind = "required";
            issues.push(issue);
        }
        Ok(config) if !config.agent_host.implementations.contains_key(&config.agent_host.active) => {
            issues.push(diagnostic("core.agent_host.active", "error", "未注册选中的宿主实现".into()));
        }
        _ => {}
    }
    issues
}

pub(super) fn deserialize(table: Table) -> Result<Config, Diagnostic> {
    serde_path_to_error::deserialize(Value::Table(table)).map_err(|error| {
        let path = error.path().to_string();
        let message = error.inner().message();
        let mut key = path.trim_matches('.').to_owned();
        if let Some(field) = message.strip_prefix("missing field `").and_then(|s| s.split_once('`')) {
            key = view::field_key(&key, field.0);
        } else if let Some(field) = message.strip_prefix("unknown field `").and_then(|s| s.split_once('`')) {
            if !key.ends_with(field.0) { key = view::field_key(&key, field.0); }
        } else if let Some(field) = message.strip_suffix(" 配置无效").filter(|s| s.starts_with("core.agent_host.")) {
            key = field.to_owned();
        }
        for (name, full) in FIELDS {
            if key == name || key.strip_prefix(name).is_some_and(|tail| tail.starts_with('.')) {
                key.replace_range(..name.len(), full);
                break;
            }
        }
        diagnostic(&key, "error", "配置字段缺失、类型或值无效".into())
    })
}

fn take_extra(table: &mut Table) -> Result<Table> {
    let mut extra = Table::new();
    if let Some(value) = table.remove("environment") { extra.insert("environment".into(), value); }
    for key in PATH_GROUPS.into_iter().chain([TOOLKIT, STREAMING, NATIVE_MODULE]) {
        if let Some(value) = take(table, key)? {
            if PATH_GROUPS.contains(&key) {
                let entries = value.as_table().with_context(|| format!("配置 {key} 必须是表"))?;
                if entries.contains_key("") {
                    return Err(diagnostic(key, "error", "路径根名称不能为空".into()).into());
                }
            }
            put(&mut extra, key, value);
        }
    }
    if let Some(features) = table.remove("features") {
        extra.insert("features".into(), features);
    }
    Ok(extra)
}

pub(crate) fn load_roots(mut table: Table, base: &Path) -> Result<Roots> {
    let (roots, diagnostics) = snapshot(&mut table, |_| base);
    require_service(&roots, &diagnostics)?;
    take_extra(&mut table)?;
    take(&mut table, PROXY)?;
    if !table.is_empty() { bail!("路径配置包含未知字段"); }
    Ok(roots)
}

pub(super) fn into_runtime(mut table: Table) -> Result<(Table, Table)> {
    for key in FIELDS.iter().map(|(key, _)| *key).chain(std::iter::once("roots")) {
        if table.contains_key(key) { bail!("旧配置键 {key} 已移除，请使用 core / features 分组"); }
    }
    if let Some(value) = table.remove("toolchain") {
        let overrides = value.try_into().context("配置 toolchain 必须是表")?;
        let mut toolchain = super::product_toolchain().clone();
        super::merge_local(&mut toolchain, overrides, "toolchain", &mut Default::default());
        table.insert("toolchain".into(), Value::Table(toolchain));
    }
    let extra = take_extra(&mut table)?;
    for (field, key) in FIELDS {
        if let Some(value) = take(&mut table, key)? { table.insert(field.to_owned(), value); }
    }
    if let Some(mut remaining) = table.get("core") {
        let mut key = String::from("core");
        while let Some((name, child)) = remaining.as_table().and_then(|t| t.iter().next()) {
            key = view::field_key(&key, name);
            remaining = child;
        }
        return Err(diagnostic(&key, "error", "未知核心配置键，请检查拼写和层级。".into()).into());
    }
    Ok((table, extra))
}

pub(super) fn from_runtime(mut table: Table, extra: &Table, data_directory: Value) -> Table {
    table.extend(extra.clone());
    for (field, key) in FIELDS {
        if let Some(value) = table.remove(field) { put(&mut table, key, value); }
    }
    put(&mut table, "core.roots.data", data_directory);
    table
}
