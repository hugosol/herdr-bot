use std::{
    io,
    path::{Component, Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use herdr_bot::files::{FileAccess, PublishMode};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub(super) struct Copy<'a> {
    pub root: &'a Path,
    pub backup: &'a Path,
    pub access: &'a FileAccess,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Version {
    path: PathBuf,
    before: Option<String>,
    after: String,
}

pub(super) struct Change {
    pub path: PathBuf,
    pub before: Option<Vec<u8>>,
    pub after: Vec<u8>,
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn checked(access: &FileAccess, path: &Path, directory: bool) -> Result<bool> {
    access.check_directory_path(if directory { path } else { path.parent().context("文件没有父目录")? })?;
    let meta = match access.symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e).with_context(|| path.display().to_string()),
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(meta.file_attributes() & 0x400 == 0, "拒绝重解析点 {}", path.display());
    }
    ensure!(if directory { meta.is_dir() } else { meta.is_file() }, "拒绝链接或异常文件类型 {}", path.display());
    Ok(true)
}

pub(super) fn location(path: &Path) -> Result<()> {
    ensure!(
        path.is_absolute() && path.file_name().is_some() && !path.components().any(|c| c == Component::ParentDir),
        "必须指定不含 .. 的绝对目录"
    );
    Ok(())
}

impl Copy<'_> {
    pub fn directory(&self, path: &Path) -> Result<bool> {
        checked(self.access, path, true)
    }

    pub fn read(&self, path: &Path) -> Result<Option<Vec<u8>>> {
        if !checked(self.access, path, false)? {
            return Ok(None);
        }
        Ok(Some(self.access.read(path).with_context(|| path.display().to_string())?))
    }

    fn backup_bytes(&self, file: &str) -> Result<Vec<u8>> {
        self.read(&self.backup.join(file))?.with_context(|| format!("备份缺少 {file}"))
    }

    fn publish(&self, relative: &Path, expected: Option<&[u8]>, next: Option<&[u8]>) -> Result<()> {
        let path = self.root.join(relative);
        let check = |_: &FileAccess| {
            ensure!(self.read(&path)?.as_deref() == expected, "文件已变化：{}", relative.display());
            Ok(())
        };
        if let Some(bytes) = next {
            let mode = if expected.is_some() { PublishMode::Replace } else { PublishMode::Create };
            self.access.publish_checked(&path, bytes, mode, check, anyhow::Error::from)?;
        } else {
            check(self.access)?;
            self.access.remove_file(&path)?;
        }
        Ok(())
    }

    pub fn plan(&self, changes: &[Change], apply: Option<&str>) -> Result<()> {
        let versions: Vec<_> = changes
            .iter()
            .map(|c| Version {
                path: c.path.clone(),
                before: c.before.as_deref().map(digest),
                after: digest(&c.after),
            })
            .collect();
        let manifest = serde_json::to_vec_pretty(&versions)?;
        let revision = digest(&manifest);
        println!("备份目录：{}", self.backup.display());
        for (index, v) in versions.iter().enumerate() {
            let action = if v.before.is_some() {
                format!("备份为 {index}.original")
            } else {
                "新增，回退时移除".into()
            };
            println!("{}  {action}", v.path.display());
        }
        if self.directory(self.backup)? {
            ensure!(changes.is_empty(), "备份目录已存在，禁止覆盖。若上次未完成，请先核对并回退");
            self.recover(apply, false)?;
        }
        if changes.is_empty() {
            println!("无需变更");
            return Ok(());
        }
        println!("revision: {revision}");
        let Some(reviewed) = apply else { return Ok(()) };
        ensure!(reviewed == revision, "计划已变化，请重新预览");
        self.access.create_dir(self.backup).context("需要全新的备份目录")?;
        for (index, change) in changes.iter().enumerate() {
            if let Some(bytes) = &change.before {
                self.access.create(self.backup.join(format!("{index}.original")), bytes)?;
            }
        }
        self.access.create(self.backup.join("manifest.json"), &manifest)?;
        for change in changes {
            self.publish(&change.path, change.before.as_deref(), Some(&change.after))
                .with_context(|| format!("应用 {} 失败，保持停服，核对备份并回退", change.path.display()))?;
        }
        println!("已应用 {} 个文件", changes.len());
        Ok(())
    }

    pub fn recover(&self, reviewed: Option<&str>, restore: bool) -> Result<()> {
        let manifest = self.backup_bytes("manifest.json")?;
        if let Some(token) = reviewed {
            ensure!(digest(&manifest) == token, "备份清单与确认的版本不符");
        }
        let versions: Vec<Version> = serde_json::from_slice(&manifest).context("备份清单无效")?;
        let mut pending = Vec::new();
        for (index, version) in versions.iter().enumerate() {
            let path = &version.path;
            ensure!(super::managed(path), "备份清单包含非迁移文件");
            let original = if let Some(hash) = &version.before {
                let bytes = self.backup_bytes(&format!("{index}.original"))?;
                ensure!(digest(&bytes) == *hash, "备份已变化：{}", path.display());
                Some(bytes)
            } else {
                None
            };
            let current = self.read(&self.root.join(path))?;
            if restore && current == original {
                continue;
            }
            let Some(current) = current.filter(|bytes| digest(bytes) == version.after) else {
                bail!("迁移后的目标已变化，拒绝覆盖：{}", path.display());
            };
            if restore {
                pending.push((path, current, original));
            }
        }
        for (path, current, original) in pending.into_iter().rev() {
            self.publish(path, Some(&current), original.as_deref())?;
            println!("已还原 {}", path.display());
        }
        Ok(())
    }
}
