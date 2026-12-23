//! Git Dock 状态：当前分支与待提交变更。
//!
//! 状态与概览只做**只读查询**：检测登记根自身是否是一个 Git 工作树根，读取当前分支，并用 Git 自己的
//! 结果列出待提交变更。它不暂存、不提交、不修改配置，也不会为了展示而改变索引；`git status` 只以
//! `--no-optional-locks` 运行，避免可选的索引缓存刷新。
//!
//! 待提交集合遵循 Git 原生规则：已跟踪文件的修改、删除（含已暂存与未暂存），以及未被忽略的未跟踪
//! 文件。被忽略的未跟踪文件不出现在这里；已经跟踪、后来才匹配忽略规则的文件仍然出现。重命名采用
//! Git 当前比较结果：未暂存的文件系统改名保持「删除 + 新增」，暂存后由 Git 决定是否识别为一项
//! 重命名——本模块不自行配对，也不通过暂存来制造可显示的结果。
//!
//! 失败语义：登记目录消失、Git 不可用或 Git 命令失败都是明确错误，不会被当成「没有变更」的干净
//! 状态；只有登记根确实不是工作树根时，才返回 `repository: false` 的普通目录结果。冲突只来自 Git
//! 的未合并文件条目，普通命令失败与单纯 ahead/behind 不会被标记为冲突。

pub mod commit;
pub(crate) mod comparison;
pub(crate) mod history;
pub(crate) mod operations;
pub(crate) mod runner;
pub mod scheduler;
mod snapshot;
pub(crate) mod status_cache;
pub mod sync;
#[cfg(windows)]
mod windows_job;
mod worktree;

pub(crate) use worktree::{add_worktree, remove_worktree};

use std::collections::HashSet;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;

use crate::docks;
use crate::docks::browse;
use crate::docks::git::runner::GitCommand;
use crate::docks::git::snapshot::{GitSnapshot, Inspection};
use crate::docks::git::sync::{SyncFacts, SyncState};

/// 本机工作树身份，不是 Dock ID。登记和写入校验都要求路径与真实根一致。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct WorktreeKey(Arc<str>);

impl WorktreeKey {
    pub(crate) fn registered(path: &str) -> Self {
        Self(docks::path_key(path).into())
    }

    /// 在读取边界重新解析路径，不把别名解析结果永久绑定到登记项。
    fn resolve(path: &str) -> Self {
        match fs::canonicalize(path) {
            Ok(root) => Self::registered(&docks::display_path(&root)),
            Err(_) => Self::registered(path),
        }
    }
}

/// 变更视图与工作树状态共用的文件变更类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ChangeKind {
    Added,
    Modified,
    Deleted,
    Renamed,
    Conflicted,
}

/// 一项文件变更。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitChange {
    /// 当前路径（重命名时是新路径），相对 Dock 根，使用 `/` 分隔。
    pub path: String,
    /// Git 已识别的重命名旧路径；其它类别没有这个字段。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    pub kind: ChangeKind,
}

/// 一个 Dock 的 Git 状态。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitStatus {
    pub dock: String,
    /// 登记根自身是否是一个 Git 工作树根。
    pub repository: bool,
    /// 当前分支名；detached HEAD 时为 `null`。
    pub branch: Option<String>,
    pub head: Option<String>,
    pub detached: bool,
    pub changes: Arc<[GitChange]>,
    /// Git 是否报告了未解决的冲突文件。
    pub conflict: bool,
    /// 待提交变更项数：一项变更计一次；目录与 diff 行数不参与。
    pub pending_count: usize,
    /// 本次展示的审查版本标识；提交请求必须带回同一个标识，才能证明提交针对的是这份审查。
    ///
    /// 标识由分支、HEAD、索引、待提交路径与完整内容共同决定，不受预览上限影响。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review_token: Option<String>,
    /// 页面与直接请求都必须阻止普通 Commit 的仓库级原因；没有阻塞时为 `None`。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked_reason: Option<String>,
    /// 当前分支既有 upstream 与最近已知的 ahead/behind；状态读取本身不访问网络。
    pub sync: SyncFacts,
}

/// 登记列表中一个 Dock 的角标概览。
///
/// `pending_count` 只在能够确认是 Git 仓库时出现：普通目录没有 Git 待提交角标，
/// 读取失败则给出 `error`，两者都不会被伪装成「0 项待提交」。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DockSummary {
    pub path: String,
    pub repository: bool,
    pub linked_worktree: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_count: Option<usize>,
    pub conflict: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sync: Option<SyncFacts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// 首页概览需要的 Git 事实；不包含审查标识与提交流程原因。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitSummary {
    pub repository: bool,
    pub linked_worktree: bool,
    pub branch: Option<String>,
    pub detached: bool,
    pub pending_count: usize,
    pub conflict: bool,
    pub sync: SyncFacts,
}

/// 单个 Dock 的失败只影响它自己的概览条目。
fn summarize(path: String, timeout: Duration, sync_state: &SyncState) -> DockSummary {
    match sync_state.cached_summary(&path, timeout) {
        Ok(summary) => DockSummary {
            path,
            repository: summary.repository,
            linked_worktree: summary.linked_worktree,
            branch: summary.branch,
            pending_count: summary.repository.then_some(summary.pending_count),
            conflict: summary.conflict,
            sync: summary.repository.then_some(summary.sync),
            error: None,
        },
        Err(error) => DockSummary {
            path,
            repository: false,
            linked_worktree: false,
            branch: None,
            pending_count: None,
            conflict: false,
            sync: None,
            error: Some(error.message()),
        },
    }
}

/// Git 状态查询的明确失败类别。
#[derive(Debug, Clone)]
pub enum GitError {
    /// 登记根已消失、不可访问或不再是原来的目录。
    DockUnavailable(String),
    /// 找不到 `git` 可执行文件。
    GitUnavailable(String),
    InvalidRevision(String),
    /// Git 命令失败；保留 Git 返回的诊断，不伪装成干净状态。
    Failed(String),
    /// Git 启动失败，且未能确认已创建的进程树终止。
    TerminationUnconfirmed(String),
    /// Git 命令超过本功能配置的执行时限；`confirmed` 表示是否已确认命令及其派生进程结束。
    ///
    /// 这是本功能取消的命令，不是 Git 自己给出的退出结果；`output` 保留取消前已有的输出。
    TimedOut {
        command: String,
        timeout: Duration,
        output: String,
        confirmed: bool,
    },
}

impl GitError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::DockUnavailable(_) => "dock-unavailable",
            Self::GitUnavailable(_) => "git-unavailable",
            Self::InvalidRevision(_) => "invalid-revision",
            Self::Failed(_) | Self::TerminationUnconfirmed(_) => "git-command-failed",
            Self::TimedOut { .. } => "git-timeout",
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::DockUnavailable(reason) => reason.clone(),
            Self::GitUnavailable(reason) => reason.clone(),
            Self::InvalidRevision(reason) | Self::Failed(reason) => reason.clone(),
            Self::TerminationUnconfirmed(reason) => {
                format!("{reason}；终止尚未确认，在该仓库上的后续写操作不会被允许重叠执行。")
            }
            Self::TimedOut {
                command,
                timeout,
                output,
                confirmed,
            } => {
                let termination = if *confirmed {
                    "已停止本次执行。".to_string()
                } else {
                    "终止尚未确认；在该仓库上的后续写操作不会被允许重叠执行。".to_string()
                };
                let existing = if output.trim().is_empty() {
                    "取消前没有收到 Git 输出。".to_string()
                } else {
                    format!("取消前已有的输出：{}", output.trim())
                };
                format!(
                    "{command} 超过本功能配置的 {} 秒执行上限，{termination}{existing}",
                    timeout.as_secs()
                )
            }
        }
    }

    /// 尚未确认 Git 进程树已停止；调用方必须保持仓库资格。
    pub fn termination_unconfirmed(&self) -> bool {
        matches!(
            self,
            Self::TerminationUnconfirmed(_)
                | Self::TimedOut {
                    confirmed: false,
                    ..
                }
        )
    }
}

/// 读取一个已登记 Dock 的 Git 状态。
///
/// 先重新核对登记根（边界与只读语义与浏览一致），再判断它是否是一个工作树根；普通目录返回
/// `repository: false`，不会运行 `git status`，也就不会把父仓库的变更误当成该 Dock 的变更。
pub fn status(
    registered_root: &str,
    timeout: Duration,
    sync_state: &SyncState,
) -> Result<GitStatus, GitError> {
    let command = sync_state.command(timeout);
    let Some(root) = worktree_root(registered_root, command)? else {
        return Ok(plain_dock(registered_root));
    };

    let snapshot = GitSnapshot::read(&root, command, Inspection::Status)?;
    let detached = snapshot.head.detached();
    let review_token = snapshot.review_token(&root, command)?;
    let blocked_reason = blocked_reason(&root, snapshot.conflict, detached, command)?;
    let sync = snapshot.tracking.facts(&root, command, sync_state)?;
    let (branch, head) = match snapshot.head {
        snapshot::Head::Unborn { branch } => (Some(branch), None),
        snapshot::Head::Attached { branch, oid } => (Some(branch), Some(oid)),
        snapshot::Head::Detached { oid } => (None, Some(oid)),
    };
    Ok(GitStatus {
        dock: registered_root.to_string(),
        repository: true,
        branch,
        head,
        detached,
        pending_count: snapshot.pending_count,
        conflict: snapshot.conflict,
        changes: snapshot.changes.into(),
        review_token: Some(review_token),
        blocked_reason,
        sync,
    })
}

/// 读取一个 Dock 的首页摘要：待提交计数、分支与远端同步事实。
///
/// 与完整状态共用工作树根边界和 Git 错误语义，但不计算审查标识与提交流程原因，
/// 也不读取待提交文件的完整内容。
pub(crate) fn summary(
    registered_root: &str,
    timeout: Duration,
    sync_state: &SyncState,
) -> Result<GitSummary, GitError> {
    let command = sync_state.command(timeout);
    let Some(root) = worktree_root(registered_root, command)? else {
        return Ok(plain_summary());
    };
    let snapshot = GitSnapshot::read(&root, command, Inspection::Summary)?;
    Ok(GitSummary {
        repository: true,
        linked_worktree: worktree::is_linked(&root, command)?,
        detached: snapshot.head.detached(),
        branch: snapshot.head.into_branch(),
        pending_count: snapshot.pending_count,
        conflict: snapshot.conflict,
        sync: snapshot.tracking.facts(&root, command, sync_state)?,
    })
}

fn plain_summary() -> GitSummary {
    GitSummary {
        repository: false,
        linked_worktree: false,
        branch: None,
        detached: false,
        pending_count: 0,
        conflict: false,
        sync: SyncFacts::default(),
    }
}

fn plain_dock(registered_root: &str) -> GitStatus {
    GitStatus {
        dock: registered_root.to_string(),
        repository: false,
        branch: None,
        head: None,
        detached: false,
        changes: Arc::default(),
        conflict: false,
        pending_count: 0,
        review_token: None,
        blocked_reason: None,
        sync: SyncFacts::default(),
    }
}

/// 登记根自身是否是一个 Git 工作树根；是则返回核对过边界的根，否则返回 `None`。
///
/// 与状态查询共用同一份判断：登记根是父仓库的子目录、或自身没有 Git 元数据时都按普通目录
/// 处理，不会聚合父仓库或其它仓库的 Git 事实。根被替换、消失或无法访问是明确错误。
pub(crate) fn worktree_root(
    registered_root: &str,
    command: GitCommand<'_>,
) -> Result<Option<PathBuf>, GitError> {
    let root = browse::checked_root(registered_root)
        .map_err(|error| GitError::DockUnavailable(error.message()))?;

    let git_entry = root.join(".git");
    match fs::symlink_metadata(&git_entry) {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(GitError::Failed(format!(
                "无法访问 Dock 的 Git 元数据：{error}"
            )));
        }
    }

    let top_level = command.run(&root, &["rev-parse", "--show-toplevel"])?;
    if !top_level.status.success() {
        return Err(command_failed("git rev-parse --show-toplevel", &top_level));
    }
    let top_level = String::from_utf8_lossy(&top_level.stdout)
        .trim()
        .to_string();
    if top_level.is_empty() || !docks::same_path(&top_level, &docks::display_path(&root)) {
        // 登记根不是仓库的工作树根：不把父仓库或其它仓库的变更聚合进来。
        return Ok(None);
    }
    Ok(Some(root))
}

/// 读取当前工作树根下被 Git 忽略的未跟踪路径。
///
/// 使用 Git 自己的 `ls-files --others --ignored --exclude-standard --directory -z`：
/// 因此仓库与嵌套 `.gitignore`、`.git/info/exclude` 和全局 excludes 都由 Git 解释，调用方不解析规则。
/// `--directory` 会直接给出可整棵跳过的 ignored 目录；包含 tracked 文件的目录不会被误报为可跳过。
/// 普通目录返回 `None`，不运行任何 Git 命令。
pub(crate) fn ignored_paths(
    registered_root: &str,
    command: GitCommand<'_>,
) -> Result<Option<HashSet<String>>, GitError> {
    let Some(root) = worktree_root(registered_root, command)? else {
        return Ok(None);
    };
    let output = command.run(
        &root,
        &[
            "ls-files",
            "--others",
            "--ignored",
            "--exclude-standard",
            "--directory",
            "-z",
        ],
    )?;
    if !output.status.success() {
        return Err(command_failed(
            "git ls-files --others --ignored --exclude-standard --directory -z",
            &output,
        ));
    }

    let mut paths = HashSet::new();
    for raw in output.stdout.split(|byte| *byte == 0) {
        if raw.is_empty() {
            continue;
        }
        let value = String::from_utf8_lossy(raw);
        let path = value.trim_end_matches('/').replace('\\', "/");
        if !path.is_empty() {
            paths.insert(path);
        }
    }
    Ok(Some(paths))
}

/// 当前分支名；detached HEAD 用 `detached: true` 表示，而不是编造一个分支名。
pub(crate) fn current_branch(
    root: &Path,
    command: GitCommand<'_>,
) -> Result<(Option<String>, bool), GitError> {
    let output = command.run(
        root,
        &["symbolic-ref", "--short", "--quiet", "HEAD"],
    )?;
    if output.status.success() {
        let name = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if name.is_empty() {
            return Err(GitError::Failed(
                "Git 没有给出当前分支名，无法确认操作目标。".to_string(),
            ));
        }
        return Ok((Some(name), false));
    }
    // `--quiet` 让 detached HEAD 以退出码 1 结束且不打印提示；其它失败必须明确报出。
    if output.status.code() == Some(1) {
        return Ok((None, true));
    }
    Err(command_failed("git symbolic-ref", &output))
}

/// 变更审查 diff 的一侧。
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum DiffSide {
    /// 这一侧没有该路径：新增文件的旧侧、删除文件的新侧，或尚未首次提交的 HEAD。
    Absent,
    /// 完整文本内容；只有不超过预览上限时才会返回。
    Text { content: String, size: u64 },
    /// 不是可识别的文本；不返回内容。
    Binary { reason: String, size: u64 },
    /// 超过预览上限；没有加载完整内容。
    TooLarge {
        reason: String,
        size: u64,
        limit: u64,
    },
}

/// 两侧均为提交内容，或以工作树最终内容为新侧。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeDiff {
    pub dock: String,
    /// 变更的新路径；重命名时是新路径，删除时是原路径。
    pub path: String,
    /// Git 已识别重命名的旧路径；其它类别没有这个字段。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    pub old: DiffSide,
    pub new: DiffSide,
    /// 两侧是否都可用于渲染完整 diff；任一侧二进制或超限时为 `false`。
    pub complete: bool,
}

/// diff 读取的明确失败：路径边界沿用浏览错误类别，Git 失败保留 Git 诊断。
#[derive(Debug)]
pub enum DiffError {
    Browse(browse::BrowseError),
    Git(GitError),
}

impl DiffError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Browse(error) => error.code(),
            Self::Git(error) => error.code(),
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::Browse(error) => error.message(),
            Self::Git(error) => error.message(),
        }
    }
}

impl From<browse::BrowseError> for DiffError {
    fn from(error: browse::BrowseError) -> Self {
        Self::Browse(error)
    }
}

impl From<GitError> for DiffError {
    fn from(error: GitError) -> Self {
        Self::Git(error)
    }
}

/// 先校验两侧路径并核对登记根。提交内容只读 Git 对象，工作树内容沿用文件浏览的边界检查。
///
/// 只读（P13）：`git ls-tree` / `git cat-file` 不写索引、不暂存、不改文件。
/// 限额（P44）：新旧两侧各自在读取完整内容之前应用同一个预览上限。
pub(crate) fn change_diff(
    registered_root: &str,
    path: &str,
    old_path: Option<&str>,
    revisions: Option<&Revisions>,
    preview_limit: u64,
    command: GitCommand<'_>,
) -> Result<ChangeDiff, DiffError> {
    // 路径写法先于任何读取被校验；旧路径同样不能借历史内容绕过根边界。
    let new_relative = browse::normalize_relative(path)?;
    if new_relative.is_empty() {
        return Err(browse::BrowseError::NotAFile.into());
    }
    let old_relative = old_path.map(browse::normalize_relative).transpose()?;
    if old_relative.as_deref() == Some("") {
        return Err(browse::BrowseError::NotAFile.into());
    }

    let Some(root) = worktree_root(registered_root, command)? else {
        return Err(DiffError::Git(GitError::Failed(
            "该 Dock 不是 Git 工作树根，没有可审查的本地提交差异。".to_string(),
        )));
    };

    let (source, target) = match revisions {
        Some(range) => {
            let pair = comparison::resolve(&root, &range.source, &range.target, command)?;
            if let Some(expected) = &range.expected_head {
                let actual = if range.source == "HEAD" { pair.source.as_ref() } else { pair.target.as_ref() };
                if actual != Some(expected) {
                    return Err(GitError::InvalidRevision("HEAD 已变化，请刷新比较结果。".into()).into());
                }
            }
            (pair.source, pair.target)
        }
        None => (head_oid(&root, command)?, None),
    };
    let old = commit_side(
        &root,
        source.as_deref(),
        old_relative.as_deref().unwrap_or(&new_relative),
        preview_limit,
        command,
    )?;
    let new = match target.as_deref() {
        Some(oid) => commit_side(&root, Some(oid), &new_relative, preview_limit, command)?,
        None => worktree_side(registered_root, &new_relative, preview_limit)?,
    };

    if matches!((&old, &new), (DiffSide::Absent, DiffSide::Absent)) {
        // 两侧都没有内容：变更已经过期或被外部还原，不能伪造一份空 diff。
        return Err(browse::BrowseError::PathNotFound.into());
    }

    let complete = matches!(old, DiffSide::Absent | DiffSide::Text { .. })
        && matches!(new, DiffSide::Absent | DiffSide::Text { .. });

    Ok(ChangeDiff {
        dock: registered_root.to_string(),
        path: new_relative,
        old_path: old_relative,
        old,
        new,
        complete,
    })
}

pub(crate) struct Revisions {
    pub source: String,
    pub target: String,
    pub expected_head: Option<String>,
}

fn commit_side(
    root: &Path,
    revision: Option<&str>,
    path: &str,
    preview_limit: u64,
    command: GitCommand<'_>,
) -> Result<DiffSide, DiffError> {
    let Some(oid) = revision else {
        return Ok(DiffSide::Absent);
    };

    let listing = command.run(root, &["--literal-pathspecs", "ls-tree", "-l", "-z", oid, "--", path])?;
    if !listing.status.success() {
        return Err(command_failed("git ls-tree", &listing).into());
    }
    let (oid, size) = match ls_tree_entry(&listing.stdout, path)? {
        None => return Ok(DiffSide::Absent),
        Some(TreeEntry::Other(kind)) => {
            return Ok(DiffSide::Binary {
                reason: format!("该路径在 Git 中不是普通文件内容（{kind}），无法进行文本 diff。"),
                size: 0,
            });
        }
        Some(TreeEntry::Blob { oid, size }) => (oid, size),
    };
    if size > preview_limit {
        return Ok(DiffSide::TooLarge {
            reason: format!(
                "提交内容大小 {size} 字节，超过预览上限 {preview_limit} 字节；未加载完整内容。"
            ),
            size,
            limit: preview_limit,
        });
    }

    let blob = command.run(root, &["cat-file", "blob", oid])?;
    if !blob.status.success() {
        return Err(command_failed("git cat-file blob", &blob).into());
    }
    let bytes = blob.stdout;
    let actual_size = bytes.len() as u64;
    if actual_size > preview_limit {
        return Ok(DiffSide::TooLarge {
            reason: format!(
                "提交内容大小 {actual_size} 字节，超过预览上限 {preview_limit} 字节；未加载完整内容。"
            ),
            size: actual_size,
            limit: preview_limit,
        });
    }
    match browse::classify_text(&bytes) {
        Ok(content) => Ok(DiffSide::Text {
            content,
            size: actual_size,
        }),
        Err(reason) => Ok(DiffSide::Binary {
            reason: reason.to_string(),
            size: actual_size,
        }),
    }
}

/// 最终本地文件一侧的内容；路径不存在表示该侧被删除，而不是读取失败。
fn worktree_side(
    registered_root: &str,
    path: &str,
    preview_limit: u64,
) -> Result<DiffSide, DiffError> {
    match browse::read_file(registered_root, path, preview_limit) {
        Ok(view) => Ok(match view.preview {
            browse::Preview::Text { content } => DiffSide::Text {
                content,
                size: view.size,
            },
            browse::Preview::Binary { reason } => DiffSide::Binary {
                reason,
                size: view.size,
            },
            browse::Preview::TooLarge {
                reason,
                size,
                limit,
            } => DiffSide::TooLarge {
                reason,
                size,
                limit,
            },
        }),
        Err(browse::BrowseError::PathNotFound) => Ok(DiffSide::Absent),
        Err(error) => Err(DiffError::Browse(error)),
    }
}

enum TreeEntry<'a> {
    Blob { oid: &'a str, size: u64 },
    Other(&'a str),
}

/// ls-tree -l -z 的大小字段右对齐；仅解析制表符之前的头部，保留路径中的空白。
fn ls_tree_entry<'a>(output: &'a [u8], expected: &str) -> Result<Option<TreeEntry<'a>>, GitError> {
    let invalid =
        || GitError::Failed("无法解析 Git 的树对象记录：头部形状不符合 ls-tree。".to_string());
    for record in output
        .split(|byte| *byte == 0)
        .filter(|record| !record.is_empty())
    {
        let tab = record
            .iter()
            .position(|byte| *byte == b'\t')
            .ok_or_else(invalid)?;
        if &record[tab + 1..] != expected.as_bytes() {
            continue;
        }
        let header = std::str::from_utf8(&record[..tab]).map_err(|_| invalid())?;
        let mut parts = header.split_ascii_whitespace();
        let (Some(_mode), Some(kind), Some(oid), Some(size), None) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) else {
            return Err(invalid());
        };
        return match (kind, size) {
            ("blob", size) => {
                let size = size.parse().map_err(|_| {
                    GitError::Failed("无法解析 Git 对象大小：返回内容不是整数。".to_string())
                })?;
                Ok(Some(TreeEntry::Blob { oid, size }))
            }
            ("tree" | "commit", "-") => Ok(Some(TreeEntry::Other(kind))),
            _ => Err(invalid()),
        };
    }
    Ok(None)
}

/// 当前 HEAD 提交标识；仓库尚无首次提交时为 `None`。
pub(crate) fn head_oid(root: &Path, command: GitCommand<'_>) -> Result<Option<String>, GitError> {
    let verify = command.run(root, &["rev-parse", "--verify", "--quiet", "HEAD"])?;
    if !verify.status.success() {
        if verify.status.code() == Some(1) {
            return Ok(None);
        }
        return Err(command_failed("git rev-parse --verify HEAD", &verify));
    }
    let oid = String::from_utf8_lossy(&verify.stdout).trim().to_string();
    if oid.is_empty() {
        return Err(GitError::Failed(
            "Git 没有给出 HEAD 提交标识，无法确认审查版本。".to_string(),
        ));
    }
    Ok(Some(oid))
}

/// 把待提交路径的最终内容写入审查哈希；不跟随链接，也不递归嵌套仓库内部。
fn hash_pending_content(
    root: &Path,
    relative: &str,
    hasher: &mut DefaultHasher,
    command: GitCommand<'_>,
) -> Result<(), GitError> {
    let relative = relative.trim_end_matches('/');
    hasher.write(b"path\0");
    let full = root.join(relative);
    let metadata = match fs::symlink_metadata(&full) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            hasher.write(b"absent");
            return Ok(());
        }
        Err(error) => {
            return Err(GitError::Failed(format!(
                "无法读取待提交路径 {relative}：{error}"
            )));
        }
    };

    if metadata.file_type().is_symlink() {
        let target = fs::read_link(&full).map_err(|error| {
            GitError::Failed(format!("无法读取链接 {relative} 的目标：{error}"))
        })?;
        hasher.write(b"link");
        target.as_os_str().hash(hasher);
        return Ok(());
    }

    if metadata.is_dir() {
        if fs::symlink_metadata(full.join(".git")).is_ok() {
            hasher.write(b"gitlink");
            let head = command.run(
                &full,
                &["rev-parse", "--verify", "--quiet", "HEAD"],
            )?;
            if head.status.success() {
                hasher.write(&head.stdout);
            } else if head.status.code() == Some(1) {
                hasher.write(b"unborn");
            } else {
                return Err(command_failed(
                    "git rev-parse --verify HEAD（嵌套仓库）",
                    &head,
                ));
            }
            return Ok(());
        }
        // `git status -uall` 不会把普通目录作为待提交项；这里只记录空目录事实，不递归。
        hasher.write(b"directory");
        return Ok(());
    }

    hasher.write(b"file");
    let mut file = fs::File::open(&full)
        .map_err(|error| GitError::Failed(format!("无法读取待提交文件 {relative}：{error}")))?;
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(|error| {
            GitError::Failed(format!("读取待提交文件 {relative} 失败：{error}"))
        })?;
        if read == 0 {
            break;
        }
        hasher.write(&buffer[..read]);
    }
    Ok(())
}

/// 普通 Commit 的仓库级阻塞原因：detached HEAD、未解决冲突、未完成的 Git 流程。
///
/// 普通命令失败与单纯分支分叉不进入这里。冲突解决但流程尚未结束时仍由流程标记阻塞。
fn blocked_reason(
    root: &Path,
    conflict: bool,
    detached: bool,
    command: GitCommand<'_>,
) -> Result<Option<String>, GitError> {
    let mut reasons = Vec::new();
    if detached {
        reasons.push(
            "当前处于 detached HEAD：普通 Commit 不可用；请在外部工具检出分支后再试。".to_string(),
        );
    }
    if conflict {
        reasons.push("存在未解决的冲突文件：请在外部工具解决冲突后再试。".to_string());
    }

    let git_dir = command.run(root, &["rev-parse", "--absolute-git-dir"])?;
    if !git_dir.status.success() {
        return Err(command_failed("git rev-parse --absolute-git-dir", &git_dir));
    }
    let git_dir = PathBuf::from(String::from_utf8_lossy(&git_dir.stdout).trim().to_string());
    for (marker, label) in [
        ("MERGE_HEAD", "merge"),
        ("rebase-merge", "rebase"),
        ("rebase-apply", "rebase/am"),
        ("CHERRY_PICK_HEAD", "cherry-pick"),
        ("REVERT_HEAD", "revert"),
        ("sequencer", "多步提交"),
    ] {
        match fs::symlink_metadata(git_dir.join(marker)) {
            Ok(_) => reasons.push(format!(
                "存在未完成的 {label} 流程：请在外部工具完成或撤销后再试。"
            )),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(GitError::Failed(format!(
                    "无法确认 Git 流程状态（{marker}）：{error}"
                )));
            }
        }
    }

    Ok((!reasons.is_empty()).then(|| reasons.join("；")))
}

pub(crate) fn command_failed(command: &str, output: &Output) -> GitError {
    let detail = output_text(&output.stdout, &output.stderr);
    let detail = if detail.is_empty() {
        format!("退出码 {:?}", output.status.code())
    } else {
        detail
    };
    GitError::Failed(format!("{command} 失败：{detail}"))
}

/// 把 Git 的输出按纯文本合并；stdout 与 stderr 都保留，便于页面显示已发生的事实。
pub(crate) fn output_text(stdout: &[u8], stderr: &[u8]) -> String {
    let stdout = String::from_utf8_lossy(stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(stderr).trim().to_string();
    match (stdout.is_empty(), stderr.is_empty()) {
        (true, true) => String::new(),
        (true, false) => stderr,
        (false, true) => stdout,
        (false, false) => format!("{stdout}\n{stderr}"),
    }
}

#[cfg(test)]
mod tests {
    use super::snapshot::{Head, parse_status_v2};
    use super::*;

    #[test]
    fn parses_changes_renames_and_conflicts() {
        let parsed = parse_status_v2(
            b"# branch.oid 1111111111111111111111111111111111111111\0# branch.head dev\0\
              1 .M N... 100644 100644 100644 aaaaaaa aaaaaaa tracked.txt\0\
              2 R. N... 100644 100644 100644 bbbbbbb bbbbbbb R100 new.txt\0old.txt\0\
              ? added.txt\0\
              1 .D N... 100644 100644 000000 ccccccc ccccccc gone.txt\0\
              u UU N... 100644 100644 100644 100644 ddddddd eeeeeee fffffff conflict.txt\0",
            Inspection::Status,
        )
        .expect("解析成功");
        assert_eq!(
            parsed.changes,
            vec![
                GitChange {
                    path: "tracked.txt".to_string(),
                    old_path: None,
                    kind: ChangeKind::Modified,
                },
                GitChange {
                    path: "new.txt".to_string(),
                    old_path: Some("old.txt".to_string()),
                    kind: ChangeKind::Renamed,
                },
                GitChange {
                    path: "added.txt".to_string(),
                    old_path: None,
                    kind: ChangeKind::Added,
                },
                GitChange {
                    path: "gone.txt".to_string(),
                    old_path: None,
                    kind: ChangeKind::Deleted,
                },
                GitChange {
                    path: "conflict.txt".to_string(),
                    old_path: None,
                    kind: ChangeKind::Conflicted,
                },
            ]
        );
    }

    #[test]
    fn parses_status_v2_branch_counts_renames_and_conflicts() {
        let parsed = parse_status_v2(
            b"# branch.oid 1111111111111111111111111111111111111111\0\
              # branch.head dev\0\
              # branch.upstream origin/dev\0\
              # branch.ab +18 -2\0\
              1 .M N... 100644 100644 100644 aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa tracked.txt\0\
              2 R. N... 100644 100644 100644 bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb R100 renamed.txt\0old.txt\0\
              u UU N... 100644 100644 100644 100644 cccccccccccccccccccccccccccccccccccccccc dddddddddddddddddddddddddddddddddddddddd eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee conflict.txt\0\
              ? untracked.txt\0",
            Inspection::Summary,
        )
        .expect("解析成功");
        assert_eq!(
            parsed.head,
            Head::Attached {
                branch: "dev".into(),
                oid: "1".repeat(40)
            }
        );
        assert_eq!(parsed.tracking.upstream.unwrap().short, "origin/dev");
        assert_eq!(parsed.tracking.divergence, Some((18, 2)));
        assert_eq!(parsed.pending_count, 4);
        assert!(parsed.conflict);
    }

    #[test]
    fn parses_status_v2_unborn_detached_and_missing_upstream() {
        let unborn = parse_status_v2(
            b"# branch.oid (initial)\0# branch.head fresh\0",
            Inspection::Summary,
        )
        .expect("unborn 解析成功");
        assert_eq!(
            unborn.head,
            Head::Unborn {
                branch: "fresh".into()
            }
        );
        assert!(unborn.tracking.upstream.is_none());
        assert_eq!(unborn.tracking.divergence, None);
        assert_eq!(unborn.pending_count, 0);
        assert!(!unborn.conflict);

        let detached = parse_status_v2(
            b"# branch.oid 2222222222222222222222222222222222222222\0# branch.head (detached)\0",
            Inspection::Summary,
        )
        .expect("detached 解析成功");
        assert_eq!(
            detached.head,
            Head::Detached {
                oid: "2".repeat(40)
            }
        );
        assert!(detached.tracking.upstream.is_none());
    }

    #[test]
    fn rejects_status_v2_without_branch_head() {
        assert!(parse_status_v2(b"? untracked.txt\0", Inspection::Summary).is_err());
        assert!(
            parse_status_v2(
                b"# branch.oid 3333333333333333333333333333333333333333\0",
                Inspection::Summary
            )
            .is_err()
        );
    }
}
