use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, bail, ensure};
use toml_edit::{DocumentMut, Item, Key, Table, value};

use super::{Edits, Kind, equal};

// Check all supplied sources, including files that need no changes. The runtime
// merges the values themselves; only their ownership must be unambiguous here.
#[derive(Default)]
pub(super) struct Declarations {
    owners: BTreeMap<Vec<String>, String>,
    executables: BTreeMap<String, toml::Value>,
}

impl Declarations {
    pub(super) fn collect(&mut self, doc: toml::Table, kind: Kind) -> Result<()> {
        for (scope, group) in doc {
            if scope == "dependencies" && kind == Kind::SuiteSetup { continue; }
            check_scope(&scope, kind)?;
            self.dependencies(&scope, group)?;
        }
        Ok(())
    }

    fn dependencies(&mut self, prefix: &str, group: toml::Value) -> Result<()> {
        let toml::Value::Table(group) = group else { bail!("{prefix} 必须是依赖表") };
        for (name, item) in group {
            match name.as_str() {
                "config" if prefix.contains('.') => self.settings(prefix, &mut Vec::new(), item)?,
                "executable" if prefix.contains('.') => {
                    if let Some(existing) = self.executables.get(prefix) {
                        ensure!(*existing == item, "{prefix} 的 executable 声明冲突");
                    } else {
                        self.executables.insert(prefix.into(), item);
                    }
                }
                "dependencies" | "required" if prefix.contains('.') && !item.is_table() => {}
                _ => self.dependencies(&format!("{prefix}.{name}"), item)?,
            }
        }
        Ok(())
    }

    fn settings(&mut self, owner: &str, path: &mut Vec<String>, item: toml::Value) -> Result<()> {
        if let toml::Value::Table(fields) = item {
            for (name, child) in fields {
                path.push(name);
                self.settings(owner, path, child)?;
                path.pop();
            }
        } else if let Some(existing) = self.owners.get(path) {
            ensure!(existing == owner, "配置 {} 的归属冲突：{existing} 与 {owner}", path.join("."));
        } else {
            self.owners.insert(path.clone(), owner.into());
        }
        Ok(())
    }
}

fn check_scope(name: &str, kind: Kind) -> Result<()> {
    ensure!(name == "features" || name == "core" && kind == Kind::RootSetup,
        "不允许声明 {name}，只有部署根可声明 core");
    Ok(())
}

// Path expressions only identify an owner for settings declared by this
// source. A reference to someone else's setting does not claim that setting.
type References = BTreeMap<String, BTreeSet<String>>;

fn owner<'a>(key: &'a str, references: &'a References) -> Result<&'a str> {
    Ok(match key {
        "core.chat.toolkit" => "core.toolkit",
        "core.chat.agents.pi" => "core.pi",
        "core.chat.agents.omp" => "core.omp",
        "core.chat.pi-durable.auth_file" | "core.chat.pi-durable.native_workflow.module" => "core.pi-durable",
        "core.server.proxy" => "core.proxy",
        "core.operations.streaming" => "core.streaming",
        "core.roots.zone_parent" => "core.zone_parent",
        _ => match references.get(key) {
            None => key,
            Some(owners) => {
                ensure!(owners.len() == 1, "多个程序入口引用配置 {key}，请先明确其归属");
                owners.first().unwrap()
            }
        },
    })
}

fn section<'a>(table: &'a mut Table, path: &str, dotted: bool) -> Result<&'a mut Table> {
    path.split('.').try_fold(table, |table, part| {
        table.entry(part).or_insert_with(|| {
            let mut child = Table::new();
            child.set_implicit(true);
            child.set_dotted(dotted);
            Item::Table(child)
        }).as_table_mut().context("依赖键与声明字段冲突")
    })
}

fn dependency<'a>(output: &'a mut Table, name: &str, required: bool) -> Result<&'a mut Table> {
    let table = section(output, name, false)?;
    if matches!(name, "core.node" | "core.pi" | "core.toolkit") || required && name != "core.omp" {
        ensure!(name.starts_with("core."), "{name} 不能声明 required = true");
        table.entry("required").or_insert_with(|| value(true));
    }
    Ok(table)
}

// Before environment checks, setup files were plain configuration trees.
fn has_dependency_fields(item: &Item, depth: usize) -> bool {
    item.as_table_like().is_some_and(|fields| fields.iter().any(|(name, item)| {
        depth >= 2 && matches!(name, "config" | "executable" | "dependencies" | "required")
            || has_dependency_fields(item, depth + 1)
    }))
}

impl Edits {
    pub(super) fn setup(&mut self, doc: &mut DocumentMut, kind: Kind) -> Result<()> {
        let (config, environment) = if doc.contains_key("config") || doc.contains_key("environment") {
            ensure!(doc.iter().all(|(name, _)| matches!(name, "config" | "environment")),
                "不能混用新旧 setup.toml 声明");
            (doc.remove("config"), doc.remove("environment"))
        } else if doc.is_empty() || doc.contains_key("dependencies") || has_dependency_fields(doc.as_item(), 0) {
            return Ok(());
        } else {
            (Some(Item::Table(std::mem::take(doc.as_table_mut()))), None)
        };
        self.changed = true;
        let mut references = References::new();
        if let Some(env) = environment {
            let mut fields = self.fields(env)?;
            self.rename(&mut fields, "requires", "dependencies")?;
            if let Some((key, dependencies)) = fields.remove_entry("dependencies") {
                ensure!(kind == Kind::SuiteSetup && dependencies.is_array(), "只有 Suite 可声明顶层 dependencies 数组");
                doc.insert_formatted(&key, dependencies);
            }
            for (scope, group) in fields {
                check_scope(&scope, kind)?;
                self.environment(doc.as_table_mut(), &mut references, &scope, group)?;
            }
        }
        if let Some(mut config) = config {
            ensure!(kind != Kind::SuiteSetup || config.get("core").is_none(), "Suite 不能声明 config.core");
            self.move_keys(&mut config, kind)?;
            for (scope, group) in self.fields(config)? {
                check_scope(&scope, kind)?;
                self.config(doc.as_table_mut(), &references, &scope, group)?;
            }
        }
        Ok(())
    }

    fn fields(&mut self, item: Item) -> Result<Table> {
        if let Some(value) = item.as_value() { self.retain_comments(value.decor()); }
        let table = item.into_table().ok().context("声明必须是表")?;
        self.retain_comments(table.decor());
        Ok(table)
    }

    fn rename(&mut self, fields: &mut Table, from: &str, to: &str) -> Result<()> {
        if let Some((key, item)) = fields.remove_entry(from) {
            if let Some(existing) = fields.get(to) {
                ensure!(equal(&item, existing)?, "环境声明 {from} 与 {to} 冲突");
                self.discard(&key, &item);
            } else {
                fields.insert_formatted(&Key::new(to).with_leaf_decor(key.leaf_decor().clone()), item);
            }
        }
        Ok(())
    }

    fn required(&mut self, table: &mut Table) -> Result<bool> {
        let Some((key, flag)) = table.remove_entry("required") else { return Ok(false) };
        self.discard(&key, &flag);
        flag.as_bool().context("required 必须是布尔值")
    }

    fn environment(&mut self, output: &mut Table, refs: &mut References, name: &str, item: Item) -> Result<()> {
        let mut fields = self.fields(item)?;
        if !name.contains('.') || !fields.is_empty() && fields.iter().all(|(_, v)| v.is_table_like()) {
            for (part, child) in fields {
                ensure!(!part.contains('.'), "依赖键须使用原生点号层级");
                self.environment(output, refs, &format!("{name}.{part}"), child)?;
            }
            return Ok(());
        }
        self.rename(&mut fields, "requires", "dependencies")?;
        self.rename(&mut fields, "probe", "check_params")?;
        let dep = dependency(output, name, self.required(&mut fields)?)?;
        if let Some((key, dependencies)) = fields.remove_entry("dependencies") {
            ensure!(dependencies.is_array(), "{name}.dependencies 必须是数组");
            dep.insert_formatted(&key, dependencies);
        }
        let mut executable = Table::new();
        if let Some((key, path)) = fields.remove_entry("path") {
            let entry = path.as_str().context("环境声明 path 必须是字符串")?;
            if let Some((setting, _)) = entry.strip_prefix("${").and_then(|rest| rest.split_once('}')) {
                refs.entry(setting.into()).or_default().insert(name.into());
            }
            executable.insert("type", value("file"));
            executable.insert_formatted(&Key::new("entry").with_leaf_decor(key.leaf_decor().clone()), path);
        } else {
            executable.insert("type", value("command"));
            executable.insert("command", value(name.rsplit('.').next().unwrap()));
        }
        for field in ["check_params", "expect_pattern"] {
            if let Some((key, item)) = fields.remove_entry(field) {
                executable.insert_formatted(&key, item);
            }
        }
        ensure!(fields.is_empty(), "{name} 含有无法迁移的环境声明字段");
        dep.insert("executable", Item::Table(executable));
        Ok(())
    }

    fn config(&mut self, output: &mut Table, refs: &References, parent: &str, item: Item) -> Result<()> {
        let mut fields = self.fields(item)?;
        for (key, item) in fields.iter_mut() {
            let mut field = std::mem::take(item);
            let name = key.get();
            ensure!(!name.contains('.'), "配置键须使用原生点号层级");
            let path = format!("{parent}.{name}");
            let mut required = false;
            if let Some(children) = field.as_table_like() {
                let inline = field.is_inline_table() && !children.is_dotted();
                let flagged = children.contains_key("required");
                let wrapped = children.contains_key("value");
                if flagged && wrapped || inline && (flagged || wrapped) {
                    let mut wrapper = self.fields(field)?;
                    required = self.required(&mut wrapper)?;
                    let (inner_key, inner) = wrapper.remove_entry("value").context("配置声明缺少 value")?;
                    ensure!(wrapper.is_empty() && !inner.is_table_like(), "配置声明 {path} 结构冲突");
                    self.retain_comments(inner_key.leaf_decor());
                    field = inner;
                } else {
                    self.retain_comments(key.leaf_decor());
                    self.config(output, refs, &path, field)?;
                    continue;
                }
            }
            let dep = dependency(output, owner(&path, refs)?, required)?;
            let config = section(dep, "config", false)?;
            let target = section(config, parent, true)?;
            let key = Key::new(name).with_leaf_decor(key.leaf_decor().clone());
            ensure!(target.insert_formatted(&key, field).is_none(), "配置 {path} 重复");
        }
        Ok(())
    }
}
