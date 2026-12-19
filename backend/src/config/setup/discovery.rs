use std::{io, path::Path};

use toml::Table;

use super::Diagnostic;
use crate::{
    files::{FileAccess, FileStore},
    suites::valid_id,
    zones::browse::is_link_like,
};

pub(super) fn read(main_dir: &Path, suites: Option<&Path>, report: &mut Vec<Diagnostic>) -> Vec<(String, Table)> {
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
    files: &mut Vec<(String, Table)>,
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
            let line =
                error.span().map(|span| raw.as_bytes()[..span.start].iter().filter(|&&b| b == b'\n').count() + 1);
            let location = line.map(|n| format!("第 {n} 行")).unwrap_or_default();
            return problem(report, &path, format!("配置声明{location} TOML 格式错误，已忽略整份文件。"));
        }
    };
    if table.iter().any(|(name, value)| !value.is_table() || !(name == "features" || root && name == "core")) {
        let allowed = if root { "core 和 features" } else { "features" };
        return problem(report, &path, format!("只允许声明 {allowed} 表，已忽略整份文件。"));
    }
    files.push((path.to_string_lossy().into_owned(), table));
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
