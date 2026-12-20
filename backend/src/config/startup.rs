use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::Serialize;
use toml::Table;

use super::{
    Config, ConfigFile, FileStore, Roots, SuitesConfig, keys, merge_local, setup, static_directory_by_default,
};

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Diagnostic {
    pub kind: &'static str,
    pub key: String,
    pub message: String,
    pub sources: Vec<(String, String)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) comparison: Option<Box<super::view::Comparison>>,
}

impl std::fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "配置 {} 无效：{}", self.key, self.message)
    }
}

impl std::error::Error for Diagnostic {}

impl Diagnostic {
    fn problem(key: &str, message: &str, source: &Path) -> Self {
        Self {
            kind: "error",
            key: key.into(),
            message: message.into(),
            sources: vec![(source.display().to_string(), String::new())],
            comparison: None,
        }
    }
}

#[derive(Debug)]
pub struct NodeStartupError(pub &'static str);

impl std::fmt::Display for NodeStartupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(self.0) }
}
impl std::error::Error for NodeStartupError {}

#[derive(Debug)]
pub enum Startup {
    Normal(Box<Config>),
    ConfigOnly(ConfigOnly),
}

#[derive(Debug)]
pub struct ConfigOnly {
    pub listen_addr: SocketAddr,
    pub(crate) static_directory: PathBuf,
    pub(crate) files: std::sync::Arc<[ConfigFile]>,
    pub(crate) task_file: Option<PathBuf>,
    pub(crate) suite_directory: Option<PathBuf>,
    pub(crate) roots: Roots,
    pub(crate) diagnostics: Vec<Diagnostic>,
}

pub(super) fn locations(path: &Path, raw: &str) -> Result<(PathBuf, Table, Option<PathBuf>)> {
    let source = Roots::default().resolve(path, &std::env::current_dir()?)?;
    source.to_str().context("配置文件路径必须是 UTF-8")?;
    let base = source.parent().context("配置文件没有父目录")?;
    let main = keys::parse(raw)?;
    let local_file = main
        .get("local_file")
        .map(|value| {
            let path = value.as_str().context("local_file 必须是路径字符串")?;
            Roots::default().resolve(Path::new(path), base).context("解析 local_file 失败")
        })
        .transpose()?;
    Ok((source, main, local_file))
}

fn core(key: &str) -> bool {
    key == "core" || key.starts_with("core.") || key.starts_with("core[")
}

fn declared_value_present(table: &Table, key: &str) -> bool {
    fn contains(table: &Table, parent: &str, key: &str) -> bool {
        table.iter().any(|(name, value)| {
            let path = super::view::field_key(parent, name);
            if let Some(nested) = value.as_table() {
                key.starts_with(&path) && contains(nested, &path, key)
            } else {
                path == key && value.as_str() != Some(keys::UNSET)
            }
        })
    }
    contains(table, "", key)
}

fn extend_report(report: &mut Vec<Diagnostic>, mut runtime: Vec<Diagnostic>) {
    if runtime.iter().any(|item| item.kind == "unset") {
        let suppressed: BTreeSet<_> = report
            .iter()
            .filter(|item| matches!(item.kind, "conflict" | "unset"))
            .map(|item| item.key.as_str())
            .collect();
        runtime.retain(|item| item.kind != "unset" || !suppressed.contains(item.key.as_str()));
    }
    report.append(&mut runtime);
}

pub(super) struct Deployment<'a> {
    pub source: &'a Path,
    pub main: &'a Table,
    pub local: Option<&'a Path>,
}

impl Deployment<'_> {
    pub(super) fn suites(&self, original: Option<&str>) -> Result<PathBuf> {
        let base = self.source.parent().unwrap();
        let mut merged = self.main.clone();
        let mut local_keys = BTreeSet::new();
        if let Some(raw) = original
            && let Ok(overrides) = keys::parse(raw)
        {
            merge_local(&mut merged, overrides, "", &mut local_keys);
        }
        let local_base = self.local.and_then(Path::parent).unwrap_or(base);
        keys::resolve_path(&merged, "suites.directory", &SuitesConfig::default().directory, |key| {
            if local_keys.contains(key) { local_base } else { base }
        })
    }

    fn restricted(&self, local: Option<&Table>, mut diagnostics: Vec<Diagnostic>, manifests: &[setup::Manifest]) -> Result<Startup> {
        // Never take a static directory from a rejected local configuration.
        let base = self.source.parent().unwrap();
        let static_directory =
            keys::resolve_path(self.main, "static_directory", &static_directory_by_default(), |_| base)
                .context("无法定位 Config 页面")?;
        let page = static_directory.join("index.html");
        anyhow::ensure!(page.is_file(), "未找到 Config 页面：{}", page.display());
        let mut merged = self.main.clone();
        let mut local_keys = BTreeSet::new();
        if let Some(table) = local {
            merge_local(&mut merged, table.clone(), "", &mut local_keys);
        }
        let local_base = self.local.and_then(Path::parent).unwrap_or(base);
        let mut location =
            |key: &str, fallback: &Path| {
                keys::resolve_path(&merged, key, fallback, |field| {
                    if local_keys.contains(field) { local_base } else { base }
                })
                .map_err(|_| {
                    let source = if local_keys.contains(key) { self.local.unwrap() } else { self.source };
                    diagnostics.push(Diagnostic::problem(key, "无法定位 Task 来源，诊断不完整。", source));
                })
                .ok()
            };
        let task_file = location("tasks.storage_file", &super::storage_file_by_default());
        let suite_directory = location("suites.directory", &SuitesConfig::default().directory);
        let mut listen_addr = keys::listen_addr(&merged)
            .or_else(|| keys::listen_addr(self.main))
            .context("仅配置模式缺少可用的 core.server.listen_addr")?;
        listen_addr.set_ip(if listen_addr.is_ipv6() {
            IpAddr::V6(Ipv6Addr::LOCALHOST)
        } else {
            IpAddr::V4(Ipv4Addr::LOCALHOST)
        });
        if let Some(table) = local {
            super::view::compare_local(&mut diagnostics, table);
        }
        let mut files = vec![ConfigFile::from_source(self.source, self.main)];
        if let Some(path) = self.local {
            files.push(match local {
                Some(table) => ConfigFile::from_source(path, table),
                None => ConfigFile::local_error(path),
            });
        }
        super::view::mark_problems(&mut diagnostics);
        for problem in &mut diagnostics {
            if (core(&problem.key) || problem.key == "local_file")
                && matches!(problem.kind, "error" | "unset" | "dependency")
            {
                problem.kind = "required";
            }
        }
        let (mut roots, _) = keys::snapshot(&mut merged, |key| if local_keys.contains(key) { local_base } else { base });
        roots.1 = crate::environment::Catalog::build(manifests, &roots, merged.get("environment"), local_base).into();
        Ok(Startup::ConfigOnly(ConfigOnly {
            roots,
            listen_addr,
            static_directory,
            files: files.into(),
            diagnostics,
            task_file,
            suite_directory,
        }))
    }
}

fn node_problem(error: &anyhow::Error) -> Diagnostic {
    Diagnostic {
        kind: "required", key: "environment.core.node".into(),
        message: format!("{error:#}。请检查 Node.js 入口和运行能力，修正后重启。"),
        sources: Vec::new(), comparison: None,
    }
}

impl Config {
    pub fn node_failure_page(&self, error: anyhow::Error) -> Result<ConfigOnly> {
        if !error.is::<NodeStartupError>() || !self.static_directory.join("index.html").is_file() {
            return Err(error);
        }
        let mut listen_addr: SocketAddr = self.listen_addr.parse()?;
        listen_addr.set_ip(if listen_addr.is_ipv6() { IpAddr::V6(Ipv6Addr::LOCALHOST) } else { IpAddr::V4(Ipv4Addr::LOCALHOST) });
        let mut diagnostics = self.source.diagnostics.clone();
        diagnostics.push(node_problem(&error));
        Ok(ConfigOnly {
            listen_addr, static_directory: self.static_directory.clone(), files: self.source.files.clone(),
            task_file: Some(self.tasks.storage_file.clone()), suite_directory: Some(self.suites.directory.clone()),
            roots: self.roots.clone(), diagnostics,
        })
    }

    pub fn load_for_startup(path: &Path) -> Result<Startup> {
        let raw =
            FileStore.read_to_string(path).with_context(|| format!("读取配置文件失败：{}", path.display()))?;
        let (source, main, local_file) =
            locations(path, &raw).with_context(|| format!("解析配置文件失败：{}", path.display()))?;
        let deployment = Deployment { source: &source, main: &main, local: local_file.as_deref() };
        let mut report = Vec::new();
        let manifests;
        let local_raw = if let Some(local) = &local_file {
            let original = match FileStore.read_to_string(local) {
                Ok(raw) => Some(raw),
                Err(error) if error.kind() == ErrorKind::NotFound => None,
                Err(_) => {
                    return deployment.restricted(
                        None,
                        vec![Diagnostic::problem("local_file", "本机配置不可读，未写入。请检查文件权限。", local)],
                        &setup::read(source.parent().unwrap(), deployment.suites(None).ok().as_deref(), &mut report),
                    );
                }
            };
            let suites = match deployment.suites(original.as_deref()) {
                Ok(directory) => Some(directory),
                Err(_) => {
                    report.push(Diagnostic::problem(
                        "suites.directory",
                        "无法定位 Suite 目录，声明发现不完整。",
                        &source,
                    ));
                    None
                }
            };
            manifests = setup::read(source.parent().unwrap(), suites.as_deref(), &mut report);
            match setup::apply(
                &manifests,
                local,
                original.as_deref(),
                &mut report,
            ) {
                Ok(published) => Some(published),
                Err(error) if error.is::<setup::InvalidLocal>() => {
                    report.push(Diagnostic::problem("local_file", "本机 TOML 格式错误，未修改文件。", local));
                    return deployment.restricted(None, report, &manifests);
                }
                Err(_) => {
                    report.push(Diagnostic::problem(
                        "local_file",
                        "本机配置写入失败或已被修改，请重新读取后再启动。",
                        local,
                    ));
                    // A concurrent writer might have changed both the values and their validity.
                    let Ok(current) = FileStore.read_to_string(local) else {
                        return deployment.restricted(None, report, &manifests);
                    };
                    let Ok(actual) = keys::parse(&current) else {
                        return deployment.restricted(None, report, &manifests);
                    };
                    if report.iter().any(|item| {
                        item.kind == "source" && core(&item.key) && !declared_value_present(&actual, &item.key)
                    }) {
                        return deployment.restricted(Some(&actual), report, &manifests);
                    }
                    Some(current)
                }
            }
        } else {
            manifests = setup::read(source.parent().unwrap(), deployment.suites(None).ok().as_deref(), &mut report);
            None
        };

        let parsed = Self::parse_sources(&raw, &source, main.clone(), local_file.clone(), local_raw.as_deref(), &manifests, Some(&mut report));
        match parsed {
            Ok(mut config) => {
                if main.contains_key("static_directory") || config.source.local_keys.contains("static_directory") {
                    let page = config.static_directory.join("index.html");
                    anyhow::ensure!(page.is_file(), "未找到打包页面：{}", page.display());
                }
                extend_report(&mut report, std::mem::take(&mut config.source.diagnostics));
                config.source.diagnostics = report;
                Ok(Startup::Normal(Box::new(config)))
            }
            Err(error) => {
                let local = local_raw.as_deref().map(keys::parse).transpose()?;
                if error.is::<NodeStartupError>() {
                    report.push(node_problem(&error));
                    return deployment.restricted(local.as_ref(), report, &manifests);
                }
                let mut merged = main.clone();
                if let Some(table) = &local {
                    merge_local(&mut merged, table.clone(), "", &mut BTreeSet::new());
                }
                let issues = keys::diagnostics(&merged);
                if !issues.iter().any(|item| core(&item.key)) {
                    return Err(error).with_context(|| format!("解析配置文件失败：{}", path.display()));
                }
                extend_report(&mut report, issues);
                deployment.restricted(local.as_ref(), report, &manifests)
            }
        }
    }
}
