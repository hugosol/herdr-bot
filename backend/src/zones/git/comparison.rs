//! 变更视图的只读比较。直接比较两端，不经过共同祖先，也不累加中间提交的变更。
use std::collections::HashSet;
use std::fs;
use std::path::Path;

use serde::Serialize;

use super::{
    ChangeKind, GitChange, GitCommand, GitError, command_failed, history, worktree_root,
};
use crate::zones::browse;

#[derive(Serialize)]
pub(crate) struct Comparison {
    changes: Vec<GitChange>,
    head: Option<String>,
}

pub(super) struct Resolved {
    /// 仅根提交的源为空树。
    pub(super) source: Option<String>,
    /// 只有目标允许选工作树，此时不传第二个提交给 git diff。
    pub(super) target: Option<String>,
    head: Option<String>,
}

pub(super) fn resolve(
    root: &Path,
    source: &str,
    target: &str,
    command: GitCommand<'_>,
) -> Result<Resolved, GitError> {
    if source == "empty" {
        return Ok(Resolved {
            source: None,
            target: Some(history::root_commit(root, target, command)?),
            head: None,
        });
    }
    let from = history::resolve_revision(root, source, command)?;
    let to = match target {
        "worktree" => None,
        _ if target == source => Some(from.clone()),
        _ => Some(history::resolve_revision(root, target, command)?),
    };
    let head = match (source, target) {
        ("HEAD", _) => Some(from.clone()),
        (_, "HEAD") => to.clone(),
        _ => None,
    };
    Ok(Resolved { source: Some(from), target: to, head })
}

pub(crate) fn compare(
    registered_root: &str,
    source: &str,
    target: &str,
    command: GitCommand<'_>,
) -> Result<Comparison, GitError> {
    let root = worktree_root(registered_root, command)?.ok_or_else(|| {
        GitError::Failed("该 zone 不是 Git 工作树根，没有可审查的本地提交差异。".into())
    })?;
    let Resolved { source, target, head } = resolve(&root, source, target, command)?;
    if target == source {
        return Ok(Comparison {
            changes: Vec::new(),
            head,
        });
    }

    let mut args = if let Some(oid) = source.as_deref() {
        // 禁止 diff 自动刷新索引。保留原始模式与完整 blob ID，用于核对工作树的最终内容。
        vec![
            "-c", "diff.autoRefreshIndex=false", "diff", "--raw", "--no-abbrev", "-z",
            "--find-renames", "--no-ext-diff", "--no-textconv", "--ignore-submodules=dirty", oid,
        ]
    } else {
        // Git 按本仓库的对象格式比较空树，不必写入空树对象。
        vec!["diff-tree", "--root", "--no-commit-id", "-r", "--raw", "--no-abbrev", "-z"]
    };
    args.extend(target.as_deref());
    args.push("--");
    let diff = command.run(&root, &args)?;
    if !diff.status.success() {
        return Err(command_failed("git diff --raw", &diff));
    }
    let others = if target.is_none() {
        let files = command.run(&root, &["ls-files", "--others", "--exclude-standard", "-z"])?;
        if !files.status.success() {
            return Err(command_failed("git ls-files --others", &files));
        }
        files.stdout
    } else {
        Vec::new()
    };
    let mut untracked: HashSet<_> = fields(&others)?.collect();
    let mut records = fields(&diff.stdout)?;
    let mut changes = Vec::new();
    let mut check = Vec::new();
    while let Some(header) = records.next() {
        let entry = Entry::parse(header)?;
        let path = records.next().ok_or_else(invalid_output)?;
        let renamed = entry.kind == ChangeKind::Renamed;
        let destination = if renamed {
            records.next().ok_or_else(invalid_output)?
        } else {
            path
        };

        // 从索引删除、又在原路径放回的文件仍存在于工作树。若 Git 已将删除配成改名，
        // 原路径需单独核对，新路径则是新增，不能再报告一项改名。
        if (renamed || entry.kind == ChangeKind::Deleted) && untracked.remove(path) {
            let metadata = fs::symlink_metadata(root.join(path))
                .map_err(|e| GitError::Failed(format!("无法检查工作树文件 {path}：{e}")))?;
            if entry.old_mode.starts_with("100") && metadata.is_file() && !browse::is_link_like(&metadata) {
                check.push((path, entry.old_oid));
            } else {
                changes.push(change(path, ChangeKind::Modified));
            }
            if renamed {
                changes.push(change(destination, ChangeKind::Added));
            }
        } else if entry.check_content {
            // 未暂存内容没有 blob ID。仅索引不同、最终文件已还原时不应列出差异。
            check.push((path, entry.old_oid));
        } else {
            changes.push(GitChange {
                path: destination.into(),
                old_path: renamed.then(|| path.into()),
                kind: entry.kind,
            });
        }
    }
    if !check.is_empty() {
        append_modified(&root, &check, &mut changes, command)?;
    }
    changes.extend(untracked.into_iter().map(|path| change(path, ChangeKind::Added)));
    if target.is_none() {
        changes.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    }
    Ok(Comparison { changes, head })
}

fn change(path: &str, kind: ChangeKind) -> GitChange {
    GitChange { path: path.into(), old_path: None, kind }
}

fn invalid_output() -> GitError {
    GitError::Failed("无法解析 Git 返回的文件差异记录。".into())
}

fn fields(bytes: &[u8]) -> Result<impl Iterator<Item = &str>, GitError> {
    let text = std::str::from_utf8(bytes).map_err(|_| invalid_output())?;
    if !text.is_empty() && !text.ends_with('\0') {
        return Err(invalid_output());
    }
    Ok(text.split_terminator('\0'))
}

struct Entry<'a> {
    kind: ChangeKind,
    old_mode: &'a str,
    old_oid: &'a str,
    check_content: bool,
}

impl<'a> Entry<'a> {
    fn parse(header: &'a str) -> Result<Self, GitError> {
        let mut parts = header.strip_prefix(':').ok_or_else(invalid_output)?.split_ascii_whitespace();
        let old_mode = parts.next().ok_or_else(invalid_output)?;
        let mode = parts.next().ok_or_else(invalid_output)?;
        let old_oid = parts.next().ok_or_else(invalid_output)?;
        let oid = parts.next().ok_or_else(invalid_output)?;
        let kind = match parts.next().ok_or_else(invalid_output)? {
            "A" => ChangeKind::Added,
            "D" => ChangeKind::Deleted,
            "M" | "T" => ChangeKind::Modified,
            status if status.starts_with('R') => ChangeKind::Renamed,
            "U" => ChangeKind::Conflicted,
            _ => return Err(invalid_output()),
        };
        let check_content = kind == ChangeKind::Modified && old_mode == mode
            && mode.starts_with("100") && oid.bytes().all(|b| b == b'0');
        Ok(Self { kind, old_mode, old_oid, check_content })
    }
}

/// hash-object 不带 -w，不写入对象库，且与 Git 一样按路径应用换行转换等规则。
fn append_modified(
    root: &Path,
    mut files: &[(&str, &str)],
    changes: &mut Vec<GitChange>,
    command: GitCommand<'_>,
) -> Result<(), GitError> {
    let registered = super::zones::display_path(root);
    let mut args = vec!["hash-object", "--"];
    while !files.is_empty() {
        // 分批传路径，给 Windows 命令行的程序名、工作树根和引号留出空间。
        let mut size = 0;
        for &(path, _) in files {
            size += path.len() + 3;
            if size > 24_000 && args.len() > 2 {
                break;
            }
            browse::checked_file(&registered, path)
                .map_err(|error| GitError::Failed(error.message()))?;
            args.push(path);
        }
        let output = command.run(root, &args)?;
        if !output.status.success() {
            return Err(command_failed("git hash-object", &output));
        }
        let (batch, remaining) = files.split_at(args.len() - 2);
        let mut hashes = std::str::from_utf8(&output.stdout)
            .map_err(|_| invalid_output())?
            .lines();
        for &(path, old_oid) in batch {
            if hashes.next().ok_or_else(invalid_output)? != old_oid {
                changes.push(change(path, ChangeKind::Modified));
            }
        }
        files = remaining;
        args.truncate(2);
    }
    Ok(())
}
