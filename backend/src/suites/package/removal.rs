use std::{
    io,
    path::{Path, PathBuf},
};

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::{SuiteError, Suites, is_link_like};
use crate::{files::FileAccess, tasks::Tasks};

#[derive(Serialize)]
struct Association {
    id: String,
    name: String,
    path: PathBuf,
    index: usize,
}

#[derive(Serialize)]
pub(crate) struct Removal {
    revision: String,
    removed: Vec<Association>,
    retained: Vec<Association>,
    unreadable: Vec<PathBuf>,
    #[serde(skip)]
    files: Vec<(&'static str, [u8; 32])>,
}

fn changed() -> SuiteError {
    SuiteError::conflict("suite-conflict", "包文件或关联 Task 已变化，请重新查看删除影响。")
}

fn version(access: &FileAccess, path: &Path, original: Option<&[u8]>) -> Result<Option<[u8; 32]>, SuiteError> {
    match access.symlink_metadata(path) {
        Ok(meta) if meta.is_file() && !is_link_like(&meta) => (),
        Ok(_) => return Err(SuiteError::invalid(format!("{} 必须是普通文件。", path.display()))),
        Err(e) if e.kind() == io::ErrorKind::NotFound && original.is_none() => return Ok(None),
        Err(e) => return Err(SuiteError::storage(e)),
    }
    let raw;
    let bytes = match original {
        Some(bytes) => bytes,
        None => {
            raw = access.read(path).map_err(SuiteError::storage)?;
            &raw
        }
    };
    Ok(Some(Sha256::digest(bytes).into()))
}

impl Suites {
    fn plan_removal(&self, access: &FileAccess, id: &str, tasks: &Tasks) -> Result<Removal, SuiteError> {
        let package = self.source(access, id)?;
        let dir = self.directory.join(id);
        let snapshot = tasks.read(access);
        let bundled = dir.join("tasks.json");
        let mut removed = Vec::new();
        let mut retained = Vec::new();
        for (path, index, task) in snapshot.all() {
            let group = if path == bundled {
                &mut removed
            } else if task.env.suite.as_deref() == Some(id) {
                &mut retained
            } else {
                continue;
            };
            group.push(Association { id: task.id.clone(), name: task.name.clone(), path: path.into(), index });
        }
        let unreadable = snapshot.unreadable().map(Path::to_owned).collect();
        let mut files = Vec::new();
        for name in ["tasks.json", "setup.toml", "setup.md"] {
            let path = dir.join(name);
            if let Some(hash) = version(access, &path, snapshot.original(&path))? {
                files.push((name, hash));
            }
        }
        // Keep suite.json until last so a partial failure leaves the package discoverable.
        for (part, text) in package.0 {
            files.push((part.name(), Sha256::digest(text.as_bytes()).into()));
        }
        let mut digest = Sha256::new();
        serde_json::to_writer(&mut digest, &(id, &files, &removed, &retained, &unreadable))
            .map_err(SuiteError::storage)?;
        let revision = format!("{:x}", digest.finalize());
        Ok(Removal { revision, removed, retained, unreadable, files })
    }

    pub(crate) fn removal(&self, id: &str, tasks: &Tasks) -> Result<Removal, SuiteError> {
        self.files
            .with(&[self.directory.clone(), tasks.storage_file().to_owned()], |access| {
                self.plan_removal(access, id, tasks)
            })
            .map_err(SuiteError::storage)?
    }

    pub(crate) fn delete(&self, id: &str, revision: &str, tasks: &Tasks) -> Result<(), SuiteError> {
        self.files
            .with(&[self.directory.clone(), tasks.storage_file().to_owned()], |access| {
                let plan = self.plan_removal(access, id, tasks)?;
                if plan.revision != revision {
                    return Err(changed());
                }
                let dir = self.directory.join(id);
                let mut deleted = Vec::new();
                for (name, expected) in plan.files {
                    let path = dir.join(name);
                    let remove = || {
                        access.check_directory_path(&dir).map_err(SuiteError::storage)?;
                        if version(access, &path, None)? != Some(expected) {
                            return Err(changed());
                        }
                        access.remove_file(&path).map_err(|e| SuiteError::storage(format!("{name}：{e}")))
                    };
                    if let Err(mut error) = remove() {
                        if !deleted.is_empty() {
                            error.message.push_str(&format!(" 已删除 {}，请重新加载。", deleted.join("、")));
                        }
                        return Err(error);
                    }
                    deleted.push(name);
                }
                match access.remove_empty_directory(&dir) {
                    Ok(()) => Ok(()),
                    Err(e) if e.kind() == io::ErrorKind::DirectoryNotEmpty => Ok(()),
                    Err(e) => Err(SuiteError::storage(format!("包文件已删除，但无法移除空目录：{e}"))),
                }
            })
            .map_err(SuiteError::storage)?
    }
}
