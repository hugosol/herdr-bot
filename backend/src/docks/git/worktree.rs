//! 关联工作树由 Git 管理。删除时重新核对登记根和 Git 的登记，不信任首页缓存。
use crate::files::FileStore;
use std::path::Path;

use super::scheduler::{GitScheduler, WriteOutcome};
use super::{GitCommand, GitError, WorktreeKey, command_failed, head_oid, worktree_root};
use crate::docks;

impl WriteOutcome for Result<(), GitError> {
    fn termination_unconfirmed(&self) -> bool {
        self.as_ref().is_err_and(GitError::termination_unconfirmed)
    }
}

fn with_write(
    registered_root: &str,
    command: GitCommand<'_>,
    scheduler: &GitScheduler,
    write: impl FnOnce(&Path) -> Result<(), GitError>,
) -> Result<(), GitError> {
    let root = worktree_root(registered_root, command)?
        .ok_or_else(|| GitError::Failed("Dock 不是 Git 工作树根目录。".into()))?;
    let permit = scheduler
        .try_write(&WorktreeKey::registered(registered_root))
        .ok_or_else(|| GitError::Failed("该工作树已有 Git 写操作正在执行。".into()))?;
    permit.finish(write(&root))
}

pub(crate) fn add_worktree(
    source: &str,
    target: &Path,
    branch: &str,
    command: GitCommand<'_>,
    scheduler: &GitScheduler,
) -> Result<(), GitError> {
    with_write(source, command, scheduler, |root| {
        // --branch 会展开 @{-1} 等简写。只接受 Git 按原文确认的分支名。
        let checked = command.run_checked(root, &["check-ref-format", "--branch", branch])?;
        if branch == "@" || checked.stdout.strip_suffix(b"\n") != Some(branch.as_bytes()) {
            return Err(GitError::Failed("请输入新分支的完整名称，不能使用 Git 简写。".into()));
        }
        let reference = format!("refs/heads/{branch}");
        let existing = command.run(root, &["show-ref", "--verify", "--quiet", &reference])?;
        match existing.status.code() {
            Some(0) => return Err(GitError::Failed(format!("本地分支 {branch} 已存在。"))),
            Some(1) => {}
            _ => return Err(command_failed("git show-ref --verify", &existing)),
        }
        let head = head_oid(root, command)?
            .ok_or_else(|| GitError::Failed("来源 Dock 尚无提交，无法创建关联工作树。".into()))?;

        // Git 本身允许复用空目录。原子创建，避免接管检查后才出现的目录。
        FileStore::default().with(&[target.to_path_buf()], |files| {
            files.check_directory_path(target)?;
            files.create_dir(target)
        }).flatten().map_err(|error| {
            GitError::Failed(format!("无法创建工作树目录 {}：{error}", target.display()))
        })?;
        command.run_checked(
            root,
            &[
                "worktree", "add", "--no-track", "-b", branch, "--", &docks::display_path(target),
                &head,
            ],
        )?;
        Ok(())
    })
}

pub(super) fn is_linked(root: &Path, command: GitCommand<'_>) -> Result<bool, GitError> {
    // 普通主工作树无需再启动 Git。子模块和独立 git-dir 也使用 .git 文件，不能据此认定。
    if !root.join(".git").is_file() {
        return Ok(false);
    }
    let list = command.run_checked(root, &["worktree", "list", "--porcelain", "-z"])?;
    let records = std::str::from_utf8(&list.stdout)
        .map_err(|_| GitError::Failed("无法解析 Git 工作树列表中的路径。".into()))?;
    let path = docks::display_path(root);
    // 第一项始终是主工作树或裸仓库。
    Ok(records.split("\0\0").skip(1).any(|record| {
        record.split('\0').next().and_then(|line| line.strip_prefix("worktree "))
            .is_some_and(|linked| docks::same_path(linked, &path))
    }))
}

pub(crate) fn remove_worktree(
    root: &str,
    command: GitCommand<'_>,
    scheduler: &GitScheduler,
) -> Result<(), GitError> {
    with_write(root, command, scheduler, |directory| {
        if !is_linked(directory, command)? {
            return Err(GitError::Failed("只能删除 Git 关联工作树，不能删除主工作树或普通目录。".into()));
        }
        let status = command.run_checked(
            directory,
            &[
                "status", "--porcelain=v1", "-z", "--untracked-files=normal", "--ignored=no",
                "--ignore-submodules=none",
            ],
        )?;
        if !status.stdout.is_empty() {
            return Err(GitError::Failed("工作树有未提交的变更或未跟踪的文件，不能删除。".into()));
        }

        // Windows 不能删除进程的当前目录。从共享 Git 目录执行，让 Git 再次检查锁和变更。
        let common = command.run_checked(
            directory,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )?;
        let common = std::str::from_utf8(&common.stdout)
            .map_err(|_| GitError::Failed("无法解析 Git 共享目录。".into()))?
            .trim_end_matches(['\r', '\n']);
        if !Path::new(common).is_absolute() {
            return Err(GitError::Failed("Git 未返回共享目录的绝对路径。".into()));
        }
        command.run_checked(
            Path::new(common),
            &[
                "--git-dir", common, "-c", "status.showUntrackedFiles=normal",
                "worktree", "remove", "--", root,
            ],
        )?;
        Ok(())
    })
}
