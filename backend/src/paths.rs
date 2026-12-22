//! Startup snapshot shared by service paths, Task options and Suite assembly.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use serde::{Serialize, Serializer, ser::SerializeMap};

use crate::{config::keys, files::FileStore};

#[derive(Debug)]
pub(crate) struct Setting {
    pub value: Result<toml::Value, String>,
    pub chain: Option<String>,
    pub base: PathBuf,
    pub sensitive: bool,
    pub deferred: bool,
    pub unset: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Roots(pub(crate) Arc<BTreeMap<String, Setting>>, pub(crate) Arc<crate::environment::Catalog>);

// pi-argonauts-paths prints only path inputs, never the private service configuration.
impl Serialize for Roots {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        for (name, setting) in self.0.iter() {
            if !setting.sensitive && (keys::core_path(name) || keys::feature(name))
                && let Ok(toml::Value::String(text)) = &setting.value
                && let Ok(path) = path_value(text, &setting.base, false)
            {
                map.serialize_entry(name, &path)?;
            }
        }
        map.end()
    }
}

impl Roots {
    pub fn load(path: &Path) -> Result<Self> {
        Self::load_file(path, None)
    }

    pub fn load_with_suites(path: &Path, directory: &Path) -> Result<Self> {
        Self::load_file(path, Some(directory))
    }

    fn load_file(path: &Path, suites: Option<&Path>) -> Result<Self> {
        let path = absolute(path, &std::env::current_dir()?)?;
        let raw = FileStore::default().read_to_string(&path)
            .with_context(|| format!("读取路径根配置失败：{}", path.display()))?;
        let mut table = keys::parse(&raw).with_context(|| format!("解析路径根配置失败：{}", path.display()))?;
        let base = path.parent().context("路径根配置没有父目录")?;
        let overrides = table.remove("environment");
        let mut roots = keys::load_roots(table, base).with_context(|| format!("路径根配置 {}", path.display()))?;
        if let Some(directory) = suites {
            let mut diagnostics = Vec::new();
            let files = crate::config::setup::read(base, Some(directory), &mut diagnostics);
            if let Some(error) = diagnostics.first() { bail!("{error}"); }
            roots.1 = crate::environment::Catalog::build(&files, &roots, overrides.as_ref(), base).into();
        }
        Ok(roots)
    }

    pub(crate) fn environment_entry(&self, key: &str) -> Result<Option<PathBuf>> {
        self.1.entry(key)
    }

    pub(crate) fn environment_command(&self, suite_id: &str, key: &str) -> Result<PathBuf> {
        self.1.command(suite_id, key)
    }

    pub(crate) fn base<'a>(&'a self, key: &str, fallback: &'a Path) -> &'a Path {
        self.0.get(key).map_or(fallback, |setting| &setting.base)
    }

    pub(crate) fn sensitive(&self, key: &str) -> bool {
        self.0.get(key).is_some_and(|setting| setting.sensitive)
    }

    pub fn resolve(&self, value: &Path, base: &Path) -> Result<PathBuf> {
        self.path(value, base, false)
    }

    /// Bare executables retain PATH lookup, including after a whole-value reference.
    pub fn command(&self, value: &Path, base: &Path) -> Result<PathBuf> {
        self.path(value, base, true)
    }

    fn path(&self, value: &Path, base: &Path, command: bool) -> Result<PathBuf> {
        let Some((name, suffix)) = expression(value)? else {
            return path_value(value.to_str().context("路径必须是 UTF-8")?, base, command);
        };
        let setting = self.0.get(name).with_context(|| format!("缺少配置键：{name}"))?;
        let value = setting.value.as_ref().map_err(|reason| anyhow::anyhow!("{reason}"))?;
        if setting.sensitive { bail!("配置 {name} 是敏感值，不能作为公开路径"); }
        let chain = setting.chain.as_deref().unwrap_or(name);
        let text = value.as_str().with_context(|| format!("配置 {chain} 类型错误：需要路径字符串"))?;
        let path = path_value(text, &setting.base, command && suffix.is_empty())
            .map_err(|error| anyhow::anyhow!("配置 {chain}：{error}"))?;
        if suffix.is_empty() { Ok(path) } else { absolute(Path::new(suffix), &path) }
    }
}

pub(crate) fn path_value(text: &str, base: &Path, command: bool) -> Result<PathBuf> {
    if text.trim().is_empty() { bail!("路径不能为空或纯空白"); }
    if text == keys::UNSET { bail!("路径未设置"); }
    let value = Path::new(text);
    if command && !text.contains(['/', '\\'])
        && matches!(value.components().next(), Some(Component::Normal(_)))
    {
        return Ok(value.to_path_buf());
    }
    absolute(value, base)
}

/// Expressions occupy only the path prefix, followed by an optional `/relative` suffix.
pub(crate) fn expression(value: &Path) -> Result<Option<(&str, &str)>> {
    let text = value.to_str().context("路径必须是 UTF-8")?;
    if let Some(rest) = text.strip_prefix("${") {
        let (name, tail) = rest.split_once('}').context("非法配置表达式：缺少 }")?;
        if name.is_empty() || name.contains(['$', '{', '}']) || name.contains("://") {
            bail!("非法配置表达式：键名称无效");
        }
        let suffix = if tail.is_empty() { "" } else {
            tail.strip_prefix('/').filter(|s| !s.is_empty()).context("配置表达式后只能附加 /relative 路径")?
        };
        if suffix.contains("${") || Path::new(suffix).has_root()
            || matches!(Path::new(suffix).components().next(), Some(Component::Prefix(_)))
        { bail!("非法配置表达式：只能在路径前缀引用一个键"); }
        return Ok(Some((name, suffix)));
    }
    if text.contains("${") { bail!("非法配置表达式：只能在前缀使用 ${{配置键}}"); }
    Ok(None)
}

pub(crate) fn absolute(value: &Path, base: &Path) -> Result<PathBuf> {
    if !value.is_absolute()
        && matches!(value.components().next(), Some(Component::Prefix(_)))
    {
        bail!("不支持驱动器相对路径（必须使用绝对路径或普通相对路径）");
    }
    let joined = if value.is_absolute() { value.to_path_buf() } else { base.join(value) };
    let absolute = std::path::absolute(joined)?;
    // Lexical normalization does not require the destination to exist or follow links.
    let mut result = PathBuf::new();
    for part in absolute.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => { result.pop(); }
            part => result.push(part.as_os_str()),
        }
    }
    Ok(result)
}
