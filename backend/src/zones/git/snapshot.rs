//! 单次工作树观察。写操作不能复用页面缓存，也不能跨 fetch、pull 或 push 复用快照。
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::time::Duration;

use super::runner::GitRunner;
use super::sync::{self, SyncFacts, SyncState, UpstreamRef};
use super::{ChangeKind, GitChange, GitError, command_failed};

#[derive(Clone, Copy)]
pub(super) enum Inspection {
    Summary,
    Status,
    CommitReview,
    SyncPreflight,
}

impl Inspection {
    fn needs_counts(self) -> bool {
        matches!(self, Self::Summary | Self::Status)
    }

    fn needs_review(self) -> bool {
        matches!(self, Self::Status | Self::CommitReview)
    }
}

#[derive(Debug, Hash, PartialEq, Eq)]
pub(super) enum Head {
    Unborn { branch: String },
    Attached { branch: String, oid: String },
    Detached { oid: String },
}

impl Head {
    pub(super) fn detached(&self) -> bool {
        matches!(self, Self::Detached { .. })
    }

    pub(super) fn into_branch(self) -> Option<String> {
        match self {
            Self::Unborn { branch } | Self::Attached { branch, .. } => Some(branch),
            Self::Detached { .. } => None,
        }
    }
}

#[derive(Default)]
pub(super) struct Tracking {
    pub upstream: Option<UpstreamRef>,
    pub divergence: Option<(u64, u64)>,
}

impl Tracking {
    pub(super) fn facts(
        self,
        root: &Path,
        timeout: Duration,
        state: &SyncState,
    ) -> Result<SyncFacts, GitError> {
        let Some(upstream) = self.upstream else {
            return Ok(SyncFacts::default());
        };
        // V2 没有提供跟踪引用的 OID，仍需据此确认最近一次检查是否有效。
        let oid = sync::remote_tracking_oid(root, &upstream, timeout)?;
        let (ahead, behind) = self.divergence.filter(|_| oid.is_some()).unzip();
        Ok(sync::facts_from_parts(
            root,
            Some(upstream),
            oid,
            ahead,
            behind,
            state,
        ))
    }
}

pub(super) struct GitSnapshot {
    pub head: Head,
    pub tracking: Tracking,
    pub pending_count: usize,
    pub conflict: bool,
    pub changes: Vec<GitChange>,
    local_records: DefaultHasher,
}

impl GitSnapshot {
    pub(super) fn read(
        root: &Path,
        timeout: Duration,
        purpose: Inspection,
    ) -> Result<Self, GitError> {
        let output = GitRunner::run(
            root,
            &[
                "status",
                "--porcelain=v2",
                "--branch",
                "-z",
                if purpose.needs_counts() {
                    "--ahead-behind"
                } else {
                    "--no-ahead-behind"
                },
                "--untracked-files=all",
                "--ignored=no",
                "--ignore-submodules=dirty",
            ],
            timeout,
        )?;
        if !output.status.success() {
            return Err(command_failed("git status", &output));
        }
        parse_status_v2(&output.stdout, purpose)
    }

    /// 取得独占资格后重新核对登记根，防止在另一棵工作树上执行写操作。
    pub(super) fn for_write(
        registered_root: &str,
        root: &Path,
        timeout: Duration,
        purpose: Inspection,
    ) -> Result<(Self, Option<String>), GitError> {
        if super::worktree_root(registered_root, timeout)?.as_deref() != Some(root) {
            return Err(GitError::ZoneUnavailable(
                "Git 工作树根已变化，请重新确认操作目标。".to_string(),
            ));
        }
        let snapshot = Self::read(root, timeout, purpose)?;
        let blocked =
            super::blocked_reason(root, snapshot.conflict, snapshot.head.detached(), timeout)?;
        Ok((snapshot, blocked))
    }

    /// 只绑定本地 HEAD、变更记录、完整索引和最终内容；远端检查不能使审查失效。
    pub(super) fn review_token(&self, root: &Path, timeout: Duration) -> Result<String, GitError> {
        let mut hasher = self.local_records.clone();
        self.head.hash(&mut hasher);
        let index = GitRunner::run(root, &["ls-files", "--stage", "-z"], timeout)?;
        if !index.status.success() {
            return Err(command_failed("git ls-files --stage", &index));
        }
        index.stdout.hash(&mut hasher);
        for change in &self.changes {
            super::hash_pending_content(root, &change.path, &mut hasher, timeout)?;
        }
        Ok(format!("{:016x}", hasher.finish()))
    }
}

fn invalid(detail: &str) -> GitError {
    GitError::Failed(format!("无法解析 Git porcelain v2 状态：{detail}。"))
}

pub(super) fn parse_status_v2(output: &[u8], purpose: Inspection) -> Result<GitSnapshot, GitError> {
    let output = output
        .strip_suffix(&[0])
        .ok_or_else(|| invalid("缺少记录结束符"))?;
    let mut branch = None;
    let mut oid = None;
    let mut tracking = Tracking::default();
    let mut changes = Vec::new();
    let mut pending_count = 0;
    let mut conflict = false;
    let mut local_records = DefaultHasher::new();
    let mut fields = output.split(|byte| *byte == 0);
    while let Some(field) = fields.next() {
        if let Some(header) = field.strip_prefix(b"# ") {
            let header = String::from_utf8_lossy(header);
            if let Some(value) = header.strip_prefix("branch.head ") {
                branch = Some(value.to_string());
            } else if let Some(value) = header.strip_prefix("branch.oid ") {
                oid = Some(value.to_string());
            } else if let Some(value) = header.strip_prefix("branch.upstream ") {
                if !matches!(purpose, Inspection::CommitReview) {
                    tracking.upstream = sync::upstream_ref(value);
                }
            } else if let Some(value) = header.strip_prefix("branch.ab ") {
                // --no-ahead-behind 允许 Git 返回 +? -?，写前检查不使用这两个数。
                if purpose.needs_counts() {
                    let counts = value
                        .strip_prefix('+')
                        .and_then(|s| s.split_once(" -"))
                        .and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))
                        .ok_or_else(|| invalid("ahead/behind 计数无效"))?;
                    tracking.divergence = Some(counts);
                }
            }
            continue;
        }

        let [tag, b' ', rest @ ..] = field else {
            return Err(invalid("记录格式无效"));
        };
        // -z 下重命名和复制均占两个字段；旧路径即使以 '# ' 开头也不是头部。
        let original = match tag {
            b'2' => Some(
                fields
                    .next()
                    .filter(|p| !p.is_empty())
                    .ok_or_else(|| invalid("缺少旧路径"))?,
            ),
            b'1' | b'u' | b'?' => None,
            b'!' => continue,
            _ => return Err(invalid("未知记录类型")),
        };
        pending_count += 1;
        conflict |= *tag == b'u';
        if !purpose.needs_review() {
            continue;
        }
        let (kind, path) = match *tag {
            b'?' => (ChangeKind::Added, rest),
            _ => {
                let [x, y, b' ', metadata @ ..] = rest else {
                    return Err(invalid("缺少 XY 状态"));
                };
                // XY 之后依次为子模块状态、模式、对象 ID、可选相似度；路径自身可以包含空格。
                let columns = match *tag {
                    b'1' => 6,
                    b'2' => 7,
                    _ => 8,
                };
                let path = metadata
                    .splitn(columns + 1, |b| *b == b' ')
                    .nth(columns)
                    .ok_or_else(|| invalid("缺少路径字段"))?;
                let kind = match (*tag, *x, *y) {
                    (b'u', _, _) => ChangeKind::Conflicted,
                    (_, b'D', _) | (_, _, b'D') => ChangeKind::Deleted,
                    (_, b'R', _) => ChangeKind::Renamed,
                    (_, b'A' | b'C', _) => ChangeKind::Added,
                    _ => ChangeKind::Modified,
                };
                (kind, path)
            }
        };
        if path.is_empty() {
            return Err(invalid("变更路径为空"));
        }
        field.hash(&mut local_records);
        original.hash(&mut local_records);
        changes.push(GitChange {
            path: String::from_utf8_lossy(path).into_owned(),
            old_path: original
                .filter(|_| rest.starts_with(b"R"))
                .map(|p| String::from_utf8_lossy(p).into_owned()),
            kind,
        });
    }

    let branch = branch
        .filter(|s| !s.is_empty())
        .ok_or_else(|| invalid("缺少 branch.head"))?;
    let oid = oid
        .filter(|s| !s.is_empty())
        .ok_or_else(|| invalid("缺少 branch.oid"))?;
    let head = if oid == "(initial)" {
        tracking.divergence = None;
        Head::Unborn { branch }
    } else if branch == "(detached)" {
        tracking = Tracking::default();
        Head::Detached { oid }
    } else {
        Head::Attached { branch, oid }
    };
    Ok(GitSnapshot {
        head,
        tracking,
        pending_count,
        conflict,
        changes,
        local_records,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_consumes_the_source_without_treating_it_as_a_header_or_rename() {
        let status = parse_status_v2(
            b"# branch.oid (initial)\0# branch.head main\0\
              2 C. N... 100644 100644 100644 aaaaaaa aaaaaaa C100  copy with spaces\0# branch.head other\0\
              ? next file\0",
            Inspection::Status,
        ).unwrap();
        assert_eq!(status.head.into_branch().as_deref(), Some("main"));
        assert_eq!(status.pending_count, 2);
        assert_eq!(status.changes[0].kind, ChangeKind::Added);
        assert_eq!(status.changes[0].path, " copy with spaces");
        assert_eq!(status.changes[0].old_path, None);
        assert_eq!(status.changes[1].path, "next file");
    }

    #[test]
    fn truncated_rename_is_never_a_valid_review_or_preflight() {
        let output = b"# branch.oid 1111111111111111111111111111111111111111\0# branch.head dev\0\
                       2 R. N... 100644 100644 100644 aaaaaaa aaaaaaa R100 new.txt\0";
        for purpose in [
            Inspection::Summary,
            Inspection::Status,
            Inspection::CommitReview,
            Inspection::SyncPreflight,
        ] {
            assert!(parse_status_v2(output, purpose).is_err());
        }
    }
}
