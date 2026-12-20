use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use regex::Regex;
use serde::Deserialize;
use toml::{Table, Value};

use crate::{config::setup::Manifest, paths::Roots};

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Declaration {
    path: Option<String>,
    pub probe: Option<Vec<String>>,
    pub expect_pattern: Option<String>,
    #[serde(default)]
    pub requires: BTreeSet<String>,
}

#[derive(Debug)]
pub(super) struct Dependency {
    pub sources: BTreeSet<String>,
    pub declaration: Declaration,
    pub pattern: Option<Regex>,
    pub entry: PathBuf,
    pub error: Option<String>,
    pub check_error: Option<String>,
}

#[derive(Default, Debug)]
pub(crate) struct Catalog {
    pub(super) dependencies: BTreeMap<String, Dependency>,
    pub(super) suites: BTreeMap<String, Requirements>,
    pub(super) errors: Vec<String>,
}

#[derive(Default, Debug)]
pub(super) struct Requirements {
    pub keys: BTreeSet<String>,
    pub settings: Vec<String>,
    pub errors: Vec<String>,
}

fn visit(table: &Table, prefix: &str, f: &mut impl FnMut(String, &Table)) {
    for (name, item) in table {
        let key = format!("{prefix}.{name}");
        if let Some(children) = item.as_table() {
            if children.is_empty() || children.values().any(|v| !v.is_table()) {
                f(key, children);
            } else {
                visit(children, &key, f);
            }
        }
    }
}

pub(crate) fn valid_key(key: &str) -> bool {
    key.split('.').all(|part| {
        !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    })
}

fn core_reference(key: &str) -> bool {
    key.starts_with("core.") && valid_key(key)
}

fn resolve(roots: &Roots, path: &str, base: &Path, name: &str) -> Result<PathBuf> {
    let path = roots.resolve(Path::new(path), base)?;
    let file = path.file_name().and_then(|s| s.to_str()).context("需要程序文件名")?;
    let matched = file.eq_ignore_ascii_case(name)
        || (file.rsplit_once('.').is_some_and(|(stem, extension)| {
            stem.eq_ignore_ascii_case(name)
                && ["exe", "com", "cmd", "bat"].iter().any(|ext| extension.eq_ignore_ascii_case(ext))
        }));
    ensure!(matched, "程序文件名须与命令 {name} 一致");
    Ok(path)
}

impl Catalog {
    pub(crate) fn build(
        files: &[Manifest],
        roots: &Roots,
        overrides: Option<&Value>,
        local_dir: &Path,
    ) -> Self {
        let mut catalog = Self::default();
        for file in files {
            let source = file.suite.as_deref().unwrap_or("产品");
            if let Some(id) = &file.suite {
                let group = catalog.suites.entry(id.clone()).or_default();
                for (key, _) in roots.0.iter().filter(|(_, value)| value.value.is_err()) {
                    let mut path = key.split('.');
                    if file
                        .config
                        .get(path.next().unwrap())
                        .and_then(|v| path.try_fold(v, |v, k| v.get(k)))
                        .is_some()
                    {
                        group.settings.push(key.clone());
                    }
                }
            }
            for (section, value) in &file.environment {
                if section == "requires" && file.suite.is_some() {
                    let group = catalog.suites.get_mut(source).unwrap();
                    match value.clone().try_into::<BTreeSet<String>>() {
                        Ok(keys) if keys.iter().all(|k| core_reference(k)) => group.keys.extend(keys),
                        _ => group.errors.push("environment.requires 只能引用核心环境依赖".into()),
                    }
                    continue;
                }
                if !(section == "features" || section == "core" && file.suite.is_none()) || !value.is_table()
                {
                    if let Some(table) = value.as_table().filter(|t| !t.is_empty()) {
                        for name in table.keys() {
                            catalog.error(file, format!("不允许声明 environment.{section}.{name}"));
                        }
                    } else {
                        catalog.error(file, format!("不允许声明 environment.{section}"));
                    }
                    continue;
                }
                let table = value.as_table().unwrap();
                for (name, _) in table.iter().filter(|(_, v)| !v.is_table()) {
                    catalog.error(file, format!("environment.{section}.{name} 必须是表"));
                }
                visit(table, section, &mut |key, fields| {
                    if let Some(id) = &file.suite {
                        catalog.suites.get_mut(id).unwrap().keys.insert(key.clone());
                    }
                    let name = key.rsplit('.').next().unwrap();
                    let parsed = Value::Table(fields.clone()).try_into::<Declaration>();
                    let mut error = None;
                    let declaration = parsed.unwrap_or_else(|_| {
                        error = Some("环境声明字段或类型无效".to_owned());
                        Declaration::default()
                    });
                    if !valid_key(&key)
                        || (!declaration.requires.is_empty() && section != "core")
                        || !declaration.requires.iter().all(|k| core_reference(k))
                        || declaration.probe.iter().flatten().any(|arg| arg.contains('\0'))
                    {
                        error = Some("环境依赖键、参数或 requires 无效".into());
                    }
                    if let Some(existing) = catalog.dependencies.get_mut(&key) {
                        existing.sources.insert(source.to_owned());
                        if error.is_some() || existing.declaration != declaration {
                            existing.error = Some("环境声明冲突，检测方式不一致".into());
                        }
                        return;
                    }
                    let mut check_error = None;
                    let pattern = declaration.expect_pattern.as_ref().and_then(|pattern| {
                        if declaration.probe.is_none() {
                            check_error = Some("expect_pattern 必须与 probe 一起使用".into());
                            return None;
                        }
                        Regex::new(pattern)
                            .map_err(|_| check_error = Some("expect_pattern 正则表达式无效".into()))
                            .ok()
                    });
                    let entry = PathBuf::from(name);
                    catalog.dependencies.insert(
                        key,
                        Dependency {
                            sources: BTreeSet::from([source.to_owned()]),
                            declaration,
                            pattern,
                            entry,
                            error,
                            check_error,
                        },
                    );
                });
            }
        }
        let mut paths = BTreeMap::new();
        if let Some(overrides) = overrides {
            if let Some(table) = overrides.as_table() {
                for (section, group) in table {
                    if let Some(entries) =
                        group.as_table().filter(|_| matches!(section.as_str(), "core" | "features"))
                    {
                        visit(entries, section, &mut |key, fields| {
                            paths.insert(
                                key,
                                (fields.len() == 1)
                                    .then(|| fields.get("path")?.as_str())
                                    .flatten()
                                    .map(str::to_owned),
                            );
                        });
                        for (key, _) in entries.iter().filter(|(_, value)| !value.is_table()) {
                            paths.insert(format!("{section}.{key}"), None);
                        }
                    } else {
                        catalog.errors.push(format!("environment.{section} 覆盖无效"));
                    }
                }
            } else {
                catalog.errors.push("environment 覆盖必须是表".into());
            }
        }
        // A standalone service configuration can omit the product manifest.
        if !catalog.dependencies.contains_key("core.node")
            && !files.iter().any(|f| f.suite.is_none() && f.environment.contains_key("core"))
        {
            catalog.dependencies.insert(
                "core.node".into(),
                Dependency {
                    sources: BTreeSet::from(["产品".into()]),
                    declaration: Declaration::default(),
                    pattern: None,
                    entry: "node".into(),
                    error: None,
                    check_error: None,
                },
            );
        }
        for (key, dependency) in &mut catalog.dependencies {
            let name = key.rsplit('.').next().unwrap();
            let path = match paths.remove(key) {
                Some(Some(path)) => Some((path, local_dir)),
                Some(None) => {
                    dependency.error = Some("本机只允许覆盖 path 字符串".into());
                    continue;
                }
                None => dependency.declaration.path.clone().map(|path| {
                    let base = files
                        .iter()
                        .find(|file| dependency.sources.contains(file.suite.as_deref().unwrap_or("产品")))
                        .and_then(|file| file.path.parent())
                        .unwrap_or(local_dir);
                    (path, base)
                }),
            };
            if let Some((path, base)) = path {
                match resolve(roots, &path, base, name) {
                    Ok(entry) => dependency.entry = entry,
                    Err(reason) => dependency.error = Some(reason.to_string()),
                }
            }
        }
        for key in paths.keys() {
            catalog.errors.push(format!("environment.{key}：没有对应的依赖声明，未采用本机覆盖"));
        }
        catalog.validate_graph();
        catalog
    }

    fn error(&mut self, file: &Manifest, message: String) {
        if let Some(id) = &file.suite {
            self.suites.get_mut(id).unwrap().errors.push(message.clone());
        }
        self.errors.push(format!("{}：{message}", file.path.display()));
    }

    fn validate_graph(&mut self) {
        let mut pending = BTreeMap::new();
        let mut consumers: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        let mut ready = Vec::new();
        for (key, dep) in &self.dependencies {
            let needs = &dep.declaration.requires;
            if needs.is_empty() {
                ready.push(key.as_str());
            } else {
                pending.insert(key.as_str(), needs.len());
            }
            for prior in needs {
                consumers.entry(prior).or_default().push(key);
            }
        }
        while let Some(done) = ready.pop() {
            for next in consumers.remove(done).unwrap_or_default() {
                let count = pending.get_mut(next).unwrap();
                *count -= 1;
                if *count == 0 {
                    pending.remove(next);
                    ready.push(next);
                }
            }
        }
        let invalid: Vec<_> = pending.into_keys().map(str::to_owned).collect();
        for key in invalid {
            let missing = self.dependencies[&key]
                .declaration
                .requires
                .iter()
                .find(|k| !self.dependencies.contains_key(*k));
            let reason = missing
                .map(|k| format!("依赖 {k} 未声明"))
                .unwrap_or_else(|| "循环引用或间接依赖未声明".into());
            self.dependencies.get_mut(&key).unwrap().check_error.get_or_insert(reason);
        }
    }

    pub(crate) fn entry(&self, key: &str) -> Result<Option<PathBuf>> {
        let Some(dep) = self.dependencies.get(key) else { return Ok(None) };
        if let Some(error) = &dep.error {
            anyhow::bail!("environment.{key}：{error}");
        }
        Ok(Some(dep.entry.clone()))
    }

    pub(crate) fn command(&self, suite: &str, key: &str) -> Result<PathBuf> {
        if !core_reference(key) {
            ensure!(
                self.dependencies.get(key).is_some_and(|d| d.sources.contains(suite)),
                "Suite {suite} 必须自行声明 environment.{key}"
            );
        }
        self.entry(key)?.with_context(|| format!("未声明 environment.{key}"))
    }
}
