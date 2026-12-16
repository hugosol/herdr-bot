//! Startup-only translation of the former deployment setting. No host runs
//! under the file lease. A failed write leaves the original bytes recoverable.
use super::{APP_ENTRY, AgentHostConfig, DIRECT_ENTRY, HostImplementation, TUI_ENTRY};
use serde::{Deserialize, de::{self, Deserializer}};
use crate::files::FileStore;
use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};
use toml::{Table, Value};

// Upgrade archives leave config.toml untouched, and may leave the old files on disk.
// Only migrate the three former built-in registrations, never a custom entry.
pub(super) fn upgrade_entries(host: &mut AgentHostConfig) {
    for (name, old, new) in [
        ("direct", "agent-host/direct.mts", DIRECT_ENTRY),
        ("app", "agent-host/app.mts", APP_ENTRY),
        ("tui", "agent-host/tui.mts", TUI_ENTRY),
    ] {
        if let Some(implementation) = host.implementations.get_mut(name)
            && implementation.entry.ends_with(old)
        {
            // Preserve the slash after a root expression even on Windows.
            implementation.entry.set_file_name(new.strip_prefix("agent-host/").unwrap());
        }
    }
}

pub(super) struct Source<'a> {
    pub path: &'a Path,
    pub original: &'a str,
    pub table: Table,
}

impl Source<'_> {
    fn core(&self) -> Option<&Table> { self.table.get("core")?.as_table() }
    fn has(&self, key: &str) -> bool { self.core().is_some_and(|core| core.contains_key(key)) }
}

pub(super) struct Change<'a> {
    path: &'a Path,
    original: &'a str,
    replacement: String,
}

pub(super) fn prepare<'a>(main: &mut Source<'a>, mut local: Option<&mut Source<'a>>) -> Result<Vec<Change<'a>>> {
    let sources = || std::iter::once(&*main).chain(local.as_deref());
    if !sources().any(|s| s.has("herdr")) { return Ok(Vec::new()); }
    let explicit = sources().any(|s| s.has("agent_host"));
    let shared_node = sources().filter_map(Source::core).any(|core| core.contains_key("node") ||
        core.get("chat").and_then(|v| v.get("pi-durable")).is_some_and(|v| v.get("node").is_some()));
    let project = sources().filter_map(Source::core).any(|core| core.get("roots").is_some_and(|v| v.get("project").is_some()));
    let destination = local.as_deref().filter(|s| s.has("herdr")).map_or(main.path, |s| s.path);
    let base = main.path.parent().context("配置文件没有父目录")?;
    let mut legacy = Table::new();
    for source in sources().filter(|s| s.has("herdr")) {
        let settings = source.table["core"]["herdr"].as_table().context("core.herdr 必须是表")?;
        for (key, value) in settings {
            let mut value = value.clone();
            // A split deployment moves main-file overrides into the local
            // registry. Keep bare PATH names and root expressions portable.
            if source.path != destination && key.ends_with("executable") && let Some(path) = value.as_str()
                && path.contains(['/', '\\']) && !path.starts_with("${") && !Path::new(path).is_absolute() {
                value = Value::try_from(crate::paths::Roots::default().command(Path::new(path), base)?)?;
            }
            legacy.insert(key.clone(), value);
        }
    }
    let legacy: HerdrConfig = Value::Table(legacy).try_into().context("core.herdr 配置无效")?;
    let mut changes = Vec::new();
    // Publish the complete registry first. If the second write fails, the
    // explicit selection wins at the next start; never import stale settings.
    for source in local.take().into_iter().chain(std::iter::once(main)).filter(|s| s.has("herdr")) {
        let core = source.table.get_mut("core").unwrap().as_table_mut().unwrap();
        core.remove("herdr");
        if !explicit && source.path == destination {
            if !shared_node { core.insert("node".into(), "node".into()); }
            let implementation = |path: &str, config: Table| {
                let entry = if project { format!("${{core.roots.project}}/{path}").into() }
                    else { base.join(path) };
                HostImplementation { entry, config }
            };
            let workspace = Value::String(legacy.workspace_name.clone());
            let registry = AgentHostConfig {
                active: match legacy.backend { HerdrBackend::App => "app", HerdrBackend::Tui => "tui" }.into(),
                implementations: [
                    ("direct".into(), implementation(DIRECT_ENTRY, Table::new())),
                    ("app".into(), implementation(APP_ENTRY, Table::from_iter([
                        ("workspace_name".into(), workspace.clone()),
                        ("app_executable".into(), Value::try_from(&legacy.app_executable)?),
                        ("core_executable".into(), Value::try_from(&legacy.core_executable)?),
                    ]))),
                    ("tui".into(), implementation(TUI_ENTRY, Table::from_iter([
                        ("workspace_name".into(), workspace),
                        ("executable".into(), Value::try_from(&legacy.executable)?),
                    ]))),
                ].into(),
            };
            core.insert("agent_host".into(), Value::try_from(registry)?);
        }
        if core.is_empty() { source.table.remove("core"); }
        changes.push(Change { path: source.path, original: source.original, replacement: toml::to_string_pretty(&source.table)? });
    }
    Ok(changes)
}

pub(super) fn publish(changes: &[Change<'_>], sources: &[(&Path, &str)]) -> Result<()> {
    if changes.is_empty() { return Ok(()); }
    let backup = |path: &Path| path.with_added_extension("pre-agent-host");
    let paths: Vec<PathBuf> = sources.iter().map(|(path, _)| path.to_path_buf())
        .chain(changes.iter().map(|c| backup(c.path))).collect();
    FileStore.with(&paths, |files| -> Result<()> {
        for &(path, raw) in sources {
            ensure!(files.read(path)? == raw.as_bytes(), "迁移前配置已改变：{}", path.display());
        }
        for change in changes {
            let path = change.path;
            files.check_directory_path(path.parent().unwrap())?;
            ensure!(!crate::zones::browse::is_link_like(&files.symlink_metadata(path)?), "拒绝迁移链接：{}", path.display());
            let copy = backup(path);
            if files.try_exists(&copy)? {
                ensure!(!crate::zones::browse::is_link_like(&files.symlink_metadata(&copy)?) && files.read(&copy)? == change.original.as_bytes(),
                    "旧配置备份冲突：{}", copy.display());
            } else {
                files.create(&copy, change.original.as_bytes()).with_context(|| format!("无法备份 {}", path.display()))?;
            }
        }
        for change in changes {
            files.replace(change.path, change.replacement.as_bytes()).with_context(|| format!("无法迁移 {}", change.path.display()))?;
        }
        Ok(())
    })?
}

/// Herdr 控制设置（`[core.herdr]` 段）。
///
/// 优先匹配工作目录名，未命中时按 `workspace_name` 精确查找唯一的默认容器。
/// `executable` 是生产调用 `herdr` CLI 的路径，缺省按 `PATH` 查找；它不改变目标 Workspace 的归属。
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct HerdrConfig {
    /// 目标 Herdr Workspace 的显示名，必须显式配置且非空白。
    #[serde(deserialize_with = "workspace_name")]
    workspace_name: String,
    /// 省略时使用 TUI；未知值由 TOML 解析拒绝。
    #[serde(default)]
    backend: HerdrBackend,
    /// TUI CLI 可执行文件；缺省按 PATH 查找 `herdr`。
    #[serde(default = "herdr_executable_by_default")]
    executable: PathBuf,
    /// App 控制 CLI；缺省按 PATH 查找 `herdr-app`。
    #[serde(default = "app_executable_by_default")]
    app_executable: PathBuf,
    /// App 配套的 core CLI；缺省按 PATH 查找 `hc`。
    #[serde(default = "core_executable_by_default")]
    core_executable: PathBuf,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum HerdrBackend {
    #[default]
    Tui,
    App,
}

fn workspace_name<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let name = String::deserialize(deserializer)?;
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(de::Error::custom("[core.herdr] workspace_name 不能为空或纯空白"));
    }
    Ok(if trimmed.len() == name.len() { name } else { trimmed.to_owned() })
}

fn herdr_executable_by_default() -> PathBuf {
    PathBuf::from("herdr")
}

fn app_executable_by_default() -> PathBuf {
    PathBuf::from("herdr-app")
}

fn core_executable_by_default() -> PathBuf {
    PathBuf::from("hc")
}
