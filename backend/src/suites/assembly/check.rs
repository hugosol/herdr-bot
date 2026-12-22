//! Explicit diagnostics only. Never enumerate a skill collection or execute a command.
use std::{env, fs, io, path::Path};
use crate::{paths::Roots, suites::Inspection, tasks::Harness};
use super::{Source, Suite};

impl Suite {
    pub(in crate::suites) fn warnings(&self, directory: &Path, roots: &Roots, inspection: Inspection) -> Vec<String> {
        let check = inspection != Inspection::References;
        let mut warnings = Vec::new();
        let base = directory.join(self.id());
        for (source, entries) in self.sources() {
            let label = match source {
                Source::Skill => "skills",
                Source::Extension => "extensions",
                Source::Prompt => "prompts",
            };
            let file_only = matches!(source, Source::Extension) && self.harness() == Harness::Pi;
            for entry in entries {
                match source.resolve(entry, roots, &base, None) {
                    Ok(None) => continue,
                    Err(error) => warnings.push(format!("{label}「{entry}」：{error}")),
                    Ok(Some(_)) if !check => continue,
                    Ok(Some(path)) => if let Err(error) = readable(&path, file_only) {
                        warnings.push(format!("{label}「{entry}」{}：{error}", path.display()));
                    },
                }
            }
        }
        for document in self.documents() {
            for field in document.fields() {
                let problem = match field.resolve(roots, &base) {
                    Err(error) => error.to_string(),
                    Ok(_) if !check || (field.environment.is_some() && inspection == Inspection::Resources) => continue,
                    Ok(path) if field.key == "command" => {
                        if command_available(&path) { continue; }
                        format!("未找到可执行程序：{}", path.display())
                    }
                    Ok(path) => match fs::read_dir(&path) {
                        Ok(_) => continue,
                        Err(error) => format!("{}：{error}", path.display()),
                    },
                };
                warnings.push(format!("{} {}.{}「{}」：{problem}", document.file, field.id, field.key, field.text));
            }
        }
        warnings
    }
}

fn readable(path: &Path, file_only: bool) -> io::Result<()> {
    let metadata = fs::metadata(path)?;
    if metadata.is_file() { return fs::File::open(path).map(drop); }
    if !file_only && metadata.is_dir() { return fs::read_dir(path).map(drop); }
    Err(io::Error::other(if file_only { "需要具体文件入口" } else { "需要文件或目录" }))
}

fn command_available(path: &Path) -> bool {
    if path.is_absolute() { return executable(path); }
    env::var_os("PATH").is_some_and(|dirs| {
        env::split_paths(&dirs).filter(|dir| dir.is_absolute()).any(|dir| executable(&dir.join(path)))
    })
}

#[cfg(windows)]
fn executable(path: &Path) -> bool {
    let extensions = env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
    extensions.split(';').filter_map(|ext| ext.strip_prefix('.')).any(|ext| {
        if path.extension().and_then(|suffix| suffix.to_str()).is_some_and(|suffix| suffix.eq_ignore_ascii_case(ext)) {
            return path.is_file();
        }
        let mut candidate = path.as_os_str().to_owned();
        candidate.push(".");
        candidate.push(ext);
        Path::new(&candidate).is_file()
    })
}

#[cfg(unix)]
fn executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
}
