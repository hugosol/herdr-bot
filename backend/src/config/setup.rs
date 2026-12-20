//! Collect every declaration before deciding which local keys can be written.
mod discovery;
pub(crate) use discovery::read;

pub(crate) struct Manifest {
    pub path: std::path::PathBuf,
    pub suite: Option<String>,
    pub config: toml::Table,
    pub environment: toml::Table,
}
mod edit;
#[cfg(test)]
mod tests;

use std::{collections::BTreeMap, fmt, io, path::Path};

use anyhow::{Context, Result};
use toml::{Table, Value};

use super::{
    Diagnostic,
    view::{Comparison, field_key, safe_value},
};
use crate::{
    files::{FileStore, PublishMode},
    zones::browse::is_link_like,
};

#[derive(Debug)]
pub(super) struct InvalidLocal;

impl fmt::Display for InvalidLocal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("本机配置 TOML 格式错误，未写入。")
    }
}
impl std::error::Error for InvalidLocal {}

type Source<'a> = (&'a str, &'a Value);
type Declarations<'a> = BTreeMap<Vec<&'a str>, Vec<Source<'a>>>;

struct Change<'a> {
    path: Vec<&'a str>,
    key: String,
    value: &'a Value,
    fill: bool,
}

#[cfg(test)]
fn compile(
    main_dir: &Path,
    suites: Option<&Path>,
    local_path: &Path,
    original: Option<&str>,
    report: &mut Vec<Diagnostic>,
) -> Result<String> {
    let files = read(main_dir, suites, report);
    apply(&files, local_path, original, report)
}

pub(super) fn apply(files: &[Manifest], local_path: &Path, original: Option<&str>, report: &mut Vec<Diagnostic>) -> Result<String> {
    let mut declarations = Declarations::new();
    for file in files {
        collect(file.path.to_str().unwrap(), &file.config, &mut Vec::new(), &mut declarations);
    }
    let raw = original.unwrap_or_default();
    let local = toml::from_str::<Table>(raw).map(Value::Table).map_err(|_| InvalidLocal);
    let file = local_path.to_string_lossy();
    let changes = plan(declarations, &file, local.as_ref().ok(), report);
    local?;
    if changes.is_empty() {
        return Ok(raw.to_owned());
    }

    let result = edit::apply(raw, &changes)?;
    publish(local_path, original, &result).context("本机配置发布失败，请重新读取文件。")?;
    for change in changes {
        let (kind, message) =
            if change.fill { ("filled", "已填入初始值。") } else { ("added", "已新增本机配置。") };
        let source = [(&*file, change.value)];
        report.push(diagnostic(kind, &change.key, message, &source));
        if unset(change.value) {
            report.push(diagnostic("unset", &change.key, "请填写本机配置。", &source));
        }
    }
    Ok(result)
}

fn collect<'a>(file: &'a str, table: &'a Table, path: &mut Vec<&'a str>, declarations: &mut Declarations<'a>) {
    for (name, value) in table {
        path.push(name);
        declarations.entry(path.clone()).or_default().push((file, value));
        if let Value::Table(children) = value {
            collect(file, children, path, declarations);
        }
        path.pop();
    }
}

fn diagnostic(kind: &'static str, key: &str, message: &str, sources: &[Source<'_>]) -> Diagnostic {
    Diagnostic {
        kind,
        key: key.into(),
        message: message.into(),
        sources: sources.iter().map(|(file, value)| ((*file).into(), safe_value(key, value))).collect(),
        comparison: None,
    }
}

fn unset(value: &Value) -> bool {
    value.as_str() == Some(super::keys::UNSET)
}

// TOML permits NaN even inside arrays of tables. IEEE equality alone would
// make two identical declarations conflict and flag every subsequent restart.
fn equal(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Float(a), Value::Float(b)) => a == b || (a.is_nan() && b.is_nan()),
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(x, y)| equal(x, y)),
        (Value::Table(a), Value::Table(b)) => {
            a.len() == b.len() && a.iter().all(|(k, x)| b.get(k).is_some_and(|y| equal(x, y)))
        }
        _ => left == right,
    }
}

fn plan<'a>(
    declarations: Declarations<'a>,
    local_file: &str,
    local: Option<&Value>,
    report: &mut Vec<Diagnostic>,
) -> Vec<Change<'a>> {
    let mut changes = Vec::new();
    // Raw segment ordering keeps every descendant adjacent to its parent,
    // including quoted names that contain dots or look like array indexes.
    let mut blocked: Option<(Vec<&str>, bool)> = None;
    let file: std::sync::Arc<str> = local_file.into();
    for (path, sources) in declarations {
        let key = path.iter().fold(String::new(), |parent, name| field_key(&parent, name));
        if super::keys::runtime_key(&key) {
            continue;
        }
        let table = sources.iter().any(|(_, value)| value.is_table());
        let leaf = sources.iter().any(|(_, value)| !value.is_table());
        let ancestor = blocked.as_ref().filter(|(prefix, _)| path.starts_with(prefix));
        let skipped = ancestor.is_some();
        let mut actual = sources.iter().map(|(_, value)| *value).filter(|value| !unset(value));
        let initial = actual.next().unwrap_or(sources[0].1);
        let differing = !table && actual.any(|value| !equal(initial, value));
        let current = local.and_then(|root| path.iter().try_fold(root, |value, name| value.get(*name)));
        if leaf {
            let conflict = table || differing || ancestor.is_some_and(|(_, conflict)| *conflict);
            let overridden = !conflict && current.is_some_and(|value| {
                !value.is_table() && !unset(value) && !equal(initial, value)
            });
            let mut source = diagnostic("source", &key, "配置声明来源。", &sources);
            source.comparison = Some(Box::new(Comparison::new(file.clone(), overridden, conflict)));
            report.push(source);
        }
        if table && leaf {
            report.push(diagnostic("conflict", &key, "配置声明冲突：同一键同时声明为表和值。", &sources));
            if !skipped {
                blocked = Some((path, true));
            }
            continue;
        }
        if differing {
            report.push(diagnostic("conflict", &key, "配置声明冲突：初始值不同。", &sources));
            continue;
        }
        if skipped {
            continue;
        }
        if local.is_none() { continue; }
        if let Some(value) = current
            && table != value.is_table()
        {
            let mut error =
                diagnostic("error", &key, "本机配置的表和值结构与声明不兼容，已保留原结构。", &sources);
            error.sources.push((local_file.into(), safe_value(&key, value)));
            report.push(error);
            blocked = Some((path, false));
            continue;
        }
        if table {
            continue;
        }
        match current {
            Some(value) if !unset(value) => {
                if !unset(initial) && !equal(initial, value) {
                    let mut info = diagnostic("override", &key, "本机配置已覆盖声明的初始值。", &sources);
                    info.sources.push((local_file.into(), safe_value(&key, value)));
                    report.push(info);
                }
            }
            Some(value) if unset(initial) => {
                report.push(diagnostic("unset", &key, "请填写本机配置。", &[(local_file, value)]));
            }
            _ => changes.push(Change { path, key, value: initial, fill: current.is_some() }),
        }
    }
    changes
}

fn publish(path: &Path, original: Option<&str>, result: &str) -> io::Result<()> {
    let directory = path.parent().ok_or_else(|| io::Error::other("本机配置路径无效。"))?;
    FileStore.with(&[path.to_path_buf()], |access| {
        access.check_directory_path(directory)?;
        let mode = if original.is_some() {
            PublishMode::Replace
        } else {
            access.create_dir_all(directory)?;
            PublishMode::Create
        };
        access.publish_checked(
            path,
            result.as_bytes(),
            mode,
            |access| {
                access.check_directory_path(directory)?;
                match access.symlink_metadata(path) {
                    Ok(meta) if meta.is_file() && !is_link_like(&meta) => {
                        if let Some(raw) = original
                            && access.read(path)? == raw.as_bytes()
                        {
                            return Ok(());
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::NotFound && original.is_none() => return Ok(()),
                    Err(e) => return Err(e),
                    Ok(_) => {}
                }
                Err(io::Error::other("本机配置已更改，不能覆盖。"))
            },
            |e| e,
        )
    })?
}
