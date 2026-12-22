use std::{io, path::Path};

use toml::Table;

use super::{Diagnostic, Manifest};
use crate::{
    environment::core_reference,
    files::{FileAccess, FileStore},
    suites::valid_id,
    docks::browse::is_link_like,
};

pub(crate) fn read(main_dir: &Path, suites: Option<&Path>, report: &mut Vec<Diagnostic>) -> Vec<Manifest> {
    let mut files = Vec::new();
    let root = FileStore
        .with(&[main_dir.to_path_buf()], |access| {
            access.check_directory_path(main_dir)?;
            manifest(access, main_dir, true, &mut files, report);
            Ok(())
        })
        .and_then(|result| result);
    if let Err(error) = root {
        problem(report, main_dir, format!("部署根配置声明发现不完整：{error}"));
    }
    let Some(directory) = suites else { return files };
    let packages = FileStore
        .with(&[directory.to_path_buf()], |access| {
            access.check_directory_path(directory)?;
            let mut entries = access.read_dir(directory)?;
            entries.sort_by_cached_key(|entry| entry.file_name());
            for entry in entries {
                let path = entry.path();
                match access.symlink_metadata(&path) {
                    Ok(meta) if is_link_like(&meta) => {
                        problem(report, &path, "Suite 目录不能是链接或重解析点。");
                        continue;
                    }
                    Ok(meta) if !meta.is_dir() => continue,
                    Ok(_) => {}
                    Err(error) => {
                        problem(report, &path, format!("Suite 配置声明发现不完整：{error}"));
                        continue;
                    }
                }
                if !entry.file_name().to_str().is_some_and(|id| valid_id(id).is_ok()) {
                    problem(report, &path, "Suite ID 无效，未读取配置声明。");
                    continue;
                }
                manifest(access, &path, false, &mut files, report);
            }
            Ok(())
        })
        .and_then(|result| result);
    if let Err(error) = packages {
        problem(report, directory, format!("Suite 配置声明发现不完整：{error}"));
    }
    files
}

fn manifest(
    access: &FileAccess,
    directory: &Path,
    root: bool,
    files: &mut Vec<Manifest>,
    report: &mut Vec<Diagnostic>,
) {
    let path = directory.join("setup.toml");
    match access.symlink_metadata(&path) {
        Ok(meta) if meta.is_file() && !is_link_like(&meta) => {}
        Ok(_) => return problem(report, &path, "配置声明必须是普通文件，不能是链接或重解析点。"),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return,
        Err(error) => return problem(report, &path, format!("无法检查配置声明：{error}")),
    }
    let raw = match access.read_to_string(&path) {
        Ok(raw) => raw,
        Err(error) => return problem(report, &path, format!("无法读取配置声明：{error}")),
    };
    let table = match toml::from_str::<Table>(&raw) {
        Ok(table) => table,
        Err(error) => {
            let line = error.span().map(|span| raw.as_bytes()[..span.start].iter().filter(|&&b| b == b'\n').count() + 1);
            let location = line.map(|n| format!("第 {n} 行")).unwrap_or_default();
            return problem(report, &path, format!("配置声明{location} TOML 格式错误，已忽略整份文件。"));
        }
    };
    let suite = (!root).then(|| directory.file_name().unwrap().to_string_lossy().into_owned());
    let file = Manifest::parse(path, suite, table);
    for error in &file.errors {
        problem(report, &file.path, error);
    }
    files.push(file);
}

impl Manifest {
    pub(crate) fn parse(path: std::path::PathBuf, suite: Option<String>, mut table: Table) -> Self {
        let mut file = Self {
            path, suite, requirements: Default::default(), dependencies: Default::default(), errors: Vec::new(),
        };
        if let Some(value) = table.remove("dependencies") {
            match value.try_into::<std::collections::BTreeSet<String>>() {
                Ok(keys) if file.suite.is_some() && keys.iter().all(|k| core_reference(k)) => file.dependencies = keys,
                _ => file.errors.push("只有 Suite 可以在顶层用 dependencies 引用 core 依赖".into()),
            }
        }
        if table.keys().any(|key| !matches!(key.as_str(), "core" | "features")) {
            file.errors.push("请离线迁移 setup.toml，依赖声明只允许 core 和 features 分组，已忽略整份文件。".into());
            return file;
        }
        for (scope, value) in table {
            let toml::Value::Table(group) = value else {
                file.errors.push(format!("{scope} 必须是表"));
                continue;
            };
            file.group(&scope, &scope, group);
        }
        file
    }

    fn group(&mut self, scope: &str, prefix: &str, group: Table) {
        for (name, item) in group {
            let key = format!("{prefix}.{name}");
            if name.contains('.') || !crate::environment::valid_key(&name) {
                self.errors.push(format!("依赖键 {key} 无效"));
                continue;
            }
            if scope == "core" && self.suite.is_some() {
                self.errors.push(format!("Suite 只能声明 features，不能声明 {key} 或设置 required = true"));
                continue;
            }
            let toml::Value::Table(fields) = item else {
                self.errors.push(format!("依赖 {key} 必须是表"));
                continue;
            };
            if !fields.is_empty() && fields.iter().all(|(k, v)| {
                v.is_table() && !matches!(k.as_str(), "config" | "executable" | "dependencies" | "required")
            }) {
                self.group(scope, &key, fields);
                continue;
            }
            match requirement(scope, fields) {
                Ok(declaration) => { self.requirements.insert(key, declaration); }
                Err(error) => self.errors.push(format!("依赖 {key}：{error}")),
            }
        }
    }
}

fn requirement(scope: &str, fields: Table) -> Result<super::Requirement, &'static str> {
    if fields.get("required").is_some_and(|v| !v.is_bool()) {
        return Err("required 必须是布尔值");
    }
    let declaration = toml::Value::Table(fields).try_into::<super::Requirement>()
        .map_err(|_| "只允许 config、executable、required 和 dependencies，请检查字段类型")?;
    if declaration.required && scope != "core" {
        return Err("只有部署根的 core 可以声明 required = true");
    }
    if !declaration.dependencies.is_empty() && (scope != "core" || !declaration.dependencies.iter().all(|k| core_reference(k))) {
        return Err("dependencies 仅允许核心依赖引用其他核心依赖");
    }
    if declaration.config.iter().any(|(k, v)| k != scope || !v.is_table()) {
        return Err("config 下必须使用同一分组的完整配置键（core 或 features）");
    }
    if declaration.executable.is_none() && declaration.config.is_empty() {
        return Err("至少需要 config 或 executable");
    }
    Ok(declaration)
}

fn problem(report: &mut Vec<Diagnostic>, path: &Path, message: impl Into<String>) {
    report.push(Diagnostic {
        kind: "error",
        key: String::new(),
        message: message.into(),
        sources: vec![(path.to_string_lossy().into_owned(), String::new())],
        comparison: None,
    });
}
