//! 新建 dock：在配置的父目录下创建一个直接子目录、初始化 Git，再交给登记列表。
//!
//! 创建与 Git 初始化是两个已经产生外部效果的步骤，不能假装成一个可回滚事务：任何后续失败都保留
//! 已经创建的目录，并在错误里说明失败阶段与完整路径。只有登记持久化成功后，调用方才返回成功。

use crate::files::{FileAccess, FileStore};
use std::io;
use std::path::{Path, PathBuf};

use crate::docks::browse;
use crate::docks::git::{self, runner::GitCommand};

/// 创建 Dock 时的明确失败类别。
#[derive(Debug)]
pub enum CreateDockError {
    ParentNotAbsolute(PathBuf),
    ParentNotFound(PathBuf),
    ParentNotDirectory(PathBuf),
    ParentInaccessible { path: PathBuf, error: io::Error },
    NameRequired,
    InvalidName(String),
    AlreadyExists { path: PathBuf },
    CreateFailed { path: PathBuf, error: io::Error },
    GitInitFailed { path: PathBuf, reason: String },
    FinalizeFailed { path: PathBuf, error: io::Error },
}

impl CreateDockError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::ParentNotAbsolute(_) => "create-parent-not-absolute",
            Self::ParentNotFound(_) => "create-parent-not-found",
            Self::ParentNotDirectory(_) => "create-parent-not-a-directory",
            Self::ParentInaccessible { .. } => "create-parent-inaccessible",
            Self::NameRequired => "name-required",
            Self::InvalidName(_) => "invalid-name",
            Self::AlreadyExists { .. } => "name-already-exists",
            Self::CreateFailed { .. } => "create-directory-failed",
            Self::GitInitFailed { .. } => "git-init-failed",
            Self::FinalizeFailed { .. } => "create-finalize-failed",
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::ParentNotAbsolute(path) => {
                format!("配置的 Dock 创建父目录不是绝对路径：{}。", path.display())
            }
            Self::ParentNotFound(path) => format!(
                "配置的 Dock 创建父目录不存在：{}。不会自动创建父目录。",
                path.display()
            ),
            Self::ParentNotDirectory(path) => {
                format!("配置的 Dock 创建父目录不是目录：{}。", path.display())
            }
            Self::ParentInaccessible { path, error } => format!(
                "无法访问配置的 Dock 创建父目录：{}；{error}。",
                path.display()
            ),
            Self::NameRequired => "请填写新 Dock 的名称。".to_string(),
            Self::InvalidName(reason) => format!("新 Dock 名称不可接受：{reason}"),
            Self::AlreadyExists { path } => {
                format!("目标目录已存在，未覆盖、未复用：{}。", path.display())
            }
            Self::CreateFailed { path, error } => format!(
                "创建 Dock 目录失败，目录未创建或未完成：{}；{error}。",
                path.display()
            ),
            Self::GitInitFailed { path, reason } => format!(
                "git init 失败，已创建的目录保留：{}；{reason}",
                path.display()
            ),
            Self::FinalizeFailed { path, error } => format!(
                "目录与 Git 初始化已完成，但无法确认目标路径，目录保留：{}；{error}。",
                path.display()
            ),
        }
    }
}

/// 在配置父目录下创建直接子目录并执行 `git init`。
///
/// 只创建一格名称：名称里的路径分隔符、`..`、Windows 设备名和会被文件系统静默改写的尾随点／空格
/// 都在写盘前拒绝。目标已存在时绝不覆盖；Git 初始化失败时也不删除已创建目录。
pub(super) fn create_and_init(
    parent: &Path,
    name: &str,
    command: GitCommand<'_>,
) -> Result<PathBuf, CreateDockError> {
    let store = FileStore::default();
    let target = with_target(parent, name, |files, target| {
        match files.create_dir(&target) {
            Ok(()) => Ok(target),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                Err(CreateDockError::AlreadyExists { path: target })
            }
            Err(error) => Err(CreateDockError::CreateFailed { path: target, error }),
        }
    })?;

    let initialized = command.run(&target, &["init"]).map_err(|error| {
        CreateDockError::GitInitFailed {
            path: target.clone(),
            reason: error.message(),
        }
    })?;
    if !initialized.status.success() {
        let reason = git::command_failed("git init", &initialized).message();
        return Err(CreateDockError::GitInitFailed {
            path: target,
            reason,
        });
    }

    store.with(std::slice::from_ref(&target), |files| files.canonicalize(&target))
        .and_then(|result| result)
        .map_err(|error| CreateDockError::FinalizeFailed { path: target, error })
}

pub(super) fn worktree_target(parent: &Path, name: &str) -> Result<PathBuf, CreateDockError> {
    with_target(parent, name, |files, path| match files.symlink_metadata(&path) {
        Ok(_) => Err(CreateDockError::AlreadyExists { path }),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(path),
        Err(error) => Err(CreateDockError::ParentInaccessible { path, error }),
    })
}

fn with_target(
    parent: &Path,
    name: &str,
    prepare: impl FnOnce(&FileAccess, PathBuf) -> Result<PathBuf, CreateDockError>,
) -> Result<PathBuf, CreateDockError> {
    if !parent.is_absolute() {
        return Err(CreateDockError::ParentNotAbsolute(parent.to_path_buf()));
    }
    let inaccessible = |error| CreateDockError::ParentInaccessible { path: parent.to_path_buf(), error };
    FileStore::default().with(&[parent.to_path_buf()], |files| {
        validate_parent(files, parent)?;
        let name = validate_name(name)?;
        let root = files.canonicalize(parent).map_err(inaccessible)?;
        prepare(files, root.join(name))
    }).map_err(inaccessible)?
}

fn validate_parent(files: &FileAccess, parent: &Path) -> Result<(), CreateDockError> {
    let metadata = files.metadata(parent).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => CreateDockError::ParentNotFound(parent.to_path_buf()),
        _ => CreateDockError::ParentInaccessible {
            path: parent.to_path_buf(),
            error,
        },
    })?;
    if !metadata.is_dir() {
        return Err(CreateDockError::ParentNotDirectory(parent.to_path_buf()));
    }
    Ok(())
}

fn validate_name(input: &str) -> Result<String, CreateDockError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(CreateDockError::NameRequired);
    }
    if trimmed.contains(['/', '\\']) {
        return Err(CreateDockError::InvalidName(
            "名称只能是配置父目录下的一个直接子目录，不能包含路径分隔符。".to_string(),
        ));
    }
    let normalized = browse::normalize_relative(trimmed)
        .map_err(|error| CreateDockError::InvalidName(error.message()))?;
    if normalized.is_empty() || normalized.contains('/') {
        return Err(CreateDockError::InvalidName(
            "名称必须是一个非空的直接子目录。".to_string(),
        ));
    }
    Ok(normalized)
}
