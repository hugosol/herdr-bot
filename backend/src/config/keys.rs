use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use toml::{Table, Value};

const FIELDS: [(&str, &str); 6] = [
    ("listen_addr", "core.server.listen_addr"),
    ("node", "core.node"),
    ("agent_host", "core.agent_host"),
    ("pi_durable", "core.chat.pi-durable"),
    ("values", "core.values"),
    ("proxy", "features.server.proxy"),
];
const PATH_GROUPS: [&str; 8] = [
    "core.roots", "core.chat.agents", "features.suite.skills", "features.suite.mcp", "features.suite.lsp",
    "features.suite.dap", "features.suite.extensions", "features.suite.repositories",
];
const PATH_FIELDS: [&str; 3] = [
    "core.chat.toolkit", "core.operations.streaming", "features.cleanup.temp",
];

/// Check each source before merging so an override cannot hide a retired key.
pub(crate) fn parse(raw: &str) -> Result<Table> {
    let table: Table = toml::from_str(raw)?;
    for key in [
        "data_directory",
        "sessions.history_file",
        "zones.registry_file",
        "scheduler.run_directory",
        "core.roots.suite_resources",
        "suites.generated_directory",
        "core.chat.pi-durable.data_directory",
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
    } else {
        table.insert(path.to_owned(), value);
    }
}

pub(crate) fn take_paths(table: &mut Table) -> Result<BTreeMap<String, PathBuf>> {
    let mut paths = BTreeMap::new();
    for group in PATH_GROUPS {
        if let Some(value) = take(table, group)? {
            let entries: BTreeMap<String, PathBuf> = value.try_into()
                .with_context(|| format!("配置 {group} 必须是路径名称与字符串的表"))?;
            for (name, path) in entries {
                if name.is_empty() { bail!("路径根名称不能为空"); }
                paths.insert(format!("{group}.{name}"), path);
            }
        }
    }
    for key in PATH_FIELDS {
        if let Some(value) = take(table, key)? {
            paths.insert(key.to_owned(), value.try_into().with_context(|| format!("配置 {key} 必须是路径字符串"))?);
        }
    }
    Ok(paths)
}

pub(super) fn into_runtime(mut table: Table) -> Result<(Table, BTreeMap<String, PathBuf>)> {
    for key in FIELDS.iter().map(|(key, _)| *key).chain(std::iter::once("roots")) {
        if table.contains_key(key) { bail!("旧配置键 {key} 已移除，请使用 core / features 分组"); }
    }
    if let Some(value) = table.remove("toolchain") {
        let overrides = value.try_into().context("配置 toolchain 必须是表")?;
        let mut toolchain = super::product_toolchain().clone();
        super::merge_local(&mut toolchain, overrides, "toolchain", &mut Default::default());
        table.insert("toolchain".into(), Value::Table(toolchain));
    }
    let paths = take_paths(&mut table)?;
    for (field, key) in FIELDS {
        if let Some(value) = take(&mut table, key)? { table.insert(field.to_owned(), value); }
    }
    for group in ["core", "features"] {
        if table.contains_key(group) { bail!("配置 {group} 含未知字段"); }
    }
    if let Some(node) = table.get("node").cloned()
        && let Some(Value::Table(durable)) = table.get_mut("pi_durable")
    {
        if durable.contains_key("node") {
            bail!("配置 core.node 后请移除 core.chat.pi-durable.node，避免选择两个 Node 运行时");
        }
        durable.insert("node".into(), node);
    }
    Ok((table, paths))
}

pub(super) fn source_key(key: &str) -> String {
    for group in PATH_GROUPS {
        if let Some(name) = key.strip_prefix(group).and_then(|tail| tail.strip_prefix('.')) {
            return super::view::field_key(group, name);
        }
    }
    key.to_owned()
}

pub(super) fn from_runtime(mut table: Table, data_directory: Value) -> Table {
    if table.contains_key("node") && let Some(Value::Table(durable)) = table.get_mut("pi_durable") {
        durable.remove("node");
    }
    for (field, key) in FIELDS {
        if let Some(value) = table.remove(field) { put(&mut table, key, value); }
    }
    if let Some(Value::Table(paths)) = table.remove("roots") {
        for (key, value) in paths {
            if let Some((group, name)) = PATH_GROUPS.iter().find_map(|group|
                key.strip_prefix(group).and_then(|tail| tail.strip_prefix('.')).map(|name| (*group, name))) {
                let mut entries = match take(&mut table, group).expect("configuration groups are tables") {
                    Some(Value::Table(entries)) => entries,
                    None => Table::new(),
                    _ => unreachable!("configuration path groups are tables"),
                };
                entries.insert(name.to_owned(), value);
                put(&mut table, group, Value::Table(entries));
            } else {
                put(&mut table, &key, value);
            }
        }
    }
    put(&mut table, "core.roots.data", data_directory);
    table
}
