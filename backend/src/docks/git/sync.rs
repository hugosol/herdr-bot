//! 按当前分支既有 upstream 与 Git 配置的远端同步。
//!
//! 同步语义（S2）：
//! - 显式检查、Sync 与本应用确认成功的提交后检查才执行真实的 `git fetch <upstream.remote>`。
//!   提交回执不等待网络；后台检查独立存活，期间拒绝其他 Commit/Sync，不自动重试或发布分支。
//!   普通状态读取共享完成时刻起算的本地状态缓存，绝不隐式 fetch；临时检查反馈在读取时叠加。
//! - `execute` 先重新核对登记根、当前分支、upstream 与干净工作树，再按 fetch → pull → 按需 push 的顺序
//!   执行。pull 不附加 repository、refspec 或 merge/rebase/ff-only 策略，因此完全遵循仓库已有配置；
//!   没有待推送提交时不执行无意义的 push。不 stash、不隐式 commit、不强推、不修改配置。
//! - 任一步失败立即停止后续步骤，并保留 Git 原始诊断；已经成功的步骤不会被自动撤销，也不宣称事务回滚。
//! - 与 Commit 共用同一份仓库写操作资格：同一实际仓库的 Sync/Sync、Commit/Sync 与路径别名都不会重叠。
//!   连接断开不取消已接受的同步；命令超时且终止未确认时继续持有资格。
//! - 每条命令都使用 `[git] command_timeout_seconds`；需要交互的凭据、编辑器或签名条件只会明确失败或超时，
//!   不打开终端/网页凭据流程。
//! - 只处理登记根自身的工作树，不递归嵌套仓库或子模块内部；fetch/pull/push 的 Git 语义本身也不会改写
//!   嵌套仓库的内容。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex as StdMutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;

use super::WorktreeKey;
use super::runner::GitCommand;
use super::scheduler::{GitScheduler, WriteOutcome};
use super::snapshot::{GitSnapshot, Inspection};
use crate::docks;
use crate::docks::git::{self, GitError, GitStatus, command_failed};

/// 当前分支已有的 upstream；`short` 是 Git 的简短写法（如 `upstream/feature`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpstreamRef {
    pub remote: String,
    pub branch: String,
    pub short: String,
}

/// 一个 Dock 的远端同步事实。
///
/// `ahead`/`behind` 来自最近已知的本地远端跟踪引用；`remoteCheckedAt` 是本实例最后一次成功 fetch 的
/// 时刻（Unix 毫秒），为 `null` 时页面必须显示“远端尚未检查”，不能把旧引用当成实时状态。
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncFacts {
    pub upstream: Option<UpstreamRef>,
    pub ahead: Option<u64>,
    pub behind: Option<u64>,
    pub remote_checked_at: Option<u64>,
    /// 本实例已接受的提交后远端检查仍在执行；不能用来替代本地已知 ahead/behind。
    pub remote_checking: bool,
    /// 最近检查失败的诊断；失败不清空本地远端跟踪引用的计数。
    pub remote_check_error: Option<String>,
}

/// 一次成功检查的记录：时间与当时观察到的远端跟踪引用。
///
/// 只凭路径与 upstream 记忆检查时间会在仓库被外部替换后说谎；把观察到的引用一起记下，
/// 当前引用与它不一致时（外部 fetch、仓库替换）必须重新显示“尚未检查”。
struct CheckRecord {
    checked_at: u64,
    tracking_oid: String,
}

/// 本实例成功检查远端的记录；按实际仓库、upstream 与观察到的远端引用区分。
pub struct SyncState {
    program: Result<PathBuf, GitError>,
    checks: StdMutex<HashMap<String, CheckRecord>>,
    remote: StdMutex<HashMap<WorktreeKey, (bool, Option<String>)>>,
    pub(crate) cache: crate::docks::git::status_cache::StatusCache,
    pub(crate) summary_cache: crate::docks::git::status_cache::SummaryCache,
}

impl Default for SyncState {
    fn default() -> Self {
        Self::with_ttl(Duration::from_secs(10))
    }
}

impl SyncState {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn configured(config: &crate::Config) -> Self {
        Self::from_entry(config.git.status_cache_ttl_seconds.duration(), config.roots.environment_entry("core.git"))
    }

    pub fn with_ttl(ttl: Duration) -> Self {
        Self::from_entry(ttl, Ok(None))
    }

    fn from_entry(ttl: Duration, entry: anyhow::Result<Option<PathBuf>>) -> Self {
        Self {
            program: entry.map(|path| path.unwrap_or_else(|| "git".into()))
                .map_err(|error| GitError::GitUnavailable(error.to_string())),
            checks: StdMutex::new(HashMap::new()),
            remote: StdMutex::new(HashMap::new()),
            cache: crate::docks::git::status_cache::StatusCache::new(ttl),
            summary_cache: crate::docks::git::status_cache::SummaryCache::new(ttl),
        }
    }

    pub(crate) fn command(&self, timeout: Duration) -> GitCommand<'_> {
        GitCommand { program: self.program.as_deref(), timeout, local_review: false }
    }

    pub(crate) fn remote_checking(&self, key: &WorktreeKey) -> bool {
        self.remote
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(key)
            .is_some_and(|value| value.0)
    }

    pub(crate) fn begin_remote_check(&self, key: &WorktreeKey) {
        self.remote
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(key.clone(), (true, None));
    }

    pub(crate) fn finish_remote_check(&self, key: &WorktreeKey, error: Option<String>) {
        self.remote
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(key.clone(), (false, error));
        // Transient feedback is overlaid at read time; do not discard successful local facts.
    }

    pub(crate) fn overlay(&self, key: &WorktreeKey, facts: &mut SyncFacts) {
        if let Some((checking, error)) = self
            .remote
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(key)
        {
            facts.remote_checking = *checking;
            facts.remote_check_error = error.clone();
        }
    }

    pub fn cached_status(
        &self,
        path: &str,
        timeout: Duration,
        force: bool,
    ) -> Result<GitStatus, GitError> {
        self.status_for_key(&WorktreeKey::resolve(path), path, timeout, force)
    }

    fn status_for_key(
        &self,
        key: &WorktreeKey,
        path: &str,
        timeout: Duration,
        force: bool,
    ) -> Result<GitStatus, GitError> {
        let mut status = self
            .cache
            .read(key, path, force, || git::status(path, timeout, self))?;
        self.overlay(key, &mut status.sync);
        Ok(status)
    }

    /// 同一份身份同时失效详情和首页摘要，避免在缓存锁内访问文件系统。
    pub(crate) fn invalidate(&self, key: &WorktreeKey) {
        self.cache.invalidate(key);
        self.summary_cache.invalidate(key);
    }

    pub(crate) fn cached_summary(
        &self,
        path: &str,
        timeout: Duration,
    ) -> Result<crate::docks::git::GitSummary, GitError> {
        let key = WorktreeKey::resolve(path);
        let mut summary = self
            .summary_cache
            .read(&key, false, || git::summary(path, timeout, self))?;
        self.overlay(&key, &mut summary.sync);
        Ok(summary)
    }

    fn record(&self, root: &Path, upstream: &UpstreamRef, tracking_oid: String) -> u64 {
        let key = check_key(root, upstream);
        let checked_at = now_millis();
        let record = CheckRecord {
            checked_at,
            tracking_oid,
        };
        self.checks
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(key, record);
        checked_at
    }

    fn checked_at(&self, root: &Path, upstream: &UpstreamRef, tracking_oid: &str) -> Option<u64> {
        let key = check_key(root, upstream);
        self.checks
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&key)
            .filter(|record| record.tracking_oid == tracking_oid)
            .map(|record| record.checked_at)
    }
}

fn check_key(root: &Path, upstream: &UpstreamRef) -> String {
    format!(
        "{}\0{}",
        docks::path_key(&docks::display_path(root)),
        upstream.short
    )
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

/// 用已经读到的事实组装同步状态；首页摘要与完整状态共用这份判定。
pub(crate) fn facts_from_parts(
    root: &Path,
    upstream: Option<UpstreamRef>,
    tracking_oid: Option<String>,
    ahead: Option<u64>,
    behind: Option<u64>,
    state: &SyncState,
) -> SyncFacts {
    let remote_checked_at = match (&upstream, tracking_oid.as_deref()) {
        (Some(upstream), Some(oid)) => state.checked_at(root, upstream, oid),
        _ => None,
    };
    SyncFacts {
        upstream,
        ahead,
        behind,
        remote_checked_at,
        remote_checking: false,
        remote_check_error: None,
    }
}

/// 读取当前分支配置的 upstream；没有配置时返回 `None`。
fn resolve_upstream(
    root: &Path,
    branch: &str,
    command: GitCommand<'_>,
) -> Result<Option<UpstreamRef>, GitError> {
    let output = command.run(
        root,
        &[
            "for-each-ref",
            "--format=%(upstream:short)",
            &format!("refs/heads/{branch}"),
        ],
    )?;
    if !output.status.success() {
        return Err(command_failed("git for-each-ref", &output));
    }
    let short = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if short.is_empty() {
        return Ok(None);
    }
    // upstream 可能是本地分支（没有远程部分）；本功能的远端同步只处理远端跟踪分支。
    Ok(upstream_ref(&short))
}

/// 解析 Git 的简短 upstream 名称；没有远程部分时返回 `None`。
pub(crate) fn upstream_ref(short: &str) -> Option<UpstreamRef> {
    let (remote, branch) = short.split_once('/')?;
    if remote.is_empty() || branch.is_empty() {
        return None;
    }
    Some(UpstreamRef {
        remote: remote.to_string(),
        branch: branch.to_string(),
        short: short.to_string(),
    })
}

pub(crate) fn remote_tracking_oid(
    root: &Path,
    upstream: &UpstreamRef,
    command: GitCommand<'_>,
) -> Result<Option<String>, GitError> {
    let reference = format!("refs/remotes/{}", upstream.short);
    let output = command.run(
        root,
        &["rev-parse", "--verify", "--quiet", &reference],
    )?;
    if output.status.success() {
        let oid = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if oid.is_empty() {
            return Err(GitError::Failed(
                "Git 没有给出远端跟踪引用标识，无法确认远端状态。".to_string(),
            ));
        }
        return Ok(Some(oid));
    }
    if output.status.code() == Some(1) {
        return Ok(None);
    }
    Err(command_failed("git rev-parse --verify upstream", &output))
}

/// 一次写操作结束后重新核对同步目标。计数和检查时间都绑定到这一对提交，
/// 不在 rev-list 中再次解析可能已被外部进程推进的引用。
struct SyncRefs {
    head: String,
    tracking: String,
}

impl SyncRefs {
    fn read(
        root: &Path,
        branch: &str,
        upstream: &UpstreamRef,
        command: GitCommand<'_>,
    ) -> Result<Self, GitError> {
        let local = format!("refs/heads/{branch}");
        let remote = format!("refs/remotes/{}", upstream.short);
        let output = command.run(
            root,
            &[
                "for-each-ref",
                "--format=%(refname)%09%(objectname)%09%(HEAD)%09%(upstream)",
                &local,
                &remote,
            ],
        )?;
        if !output.status.success() {
            return Err(command_failed("git for-each-ref", &output));
        }

        // for-each-ref 的路径模式也能匹配子路径，只接收完整引用名。
        let text = String::from_utf8_lossy(&output.stdout);
        let mut head = None;
        let mut tracking = None;
        for line in text.lines() {
            let mut fields = line.split('\t');
            let (Some(name), Some(oid), Some(current), Some(target)) =
                (fields.next(), fields.next(), fields.next(), fields.next())
            else {
                return Err(GitError::Failed(
                    "无法解析 Git 的同步引用记录。".to_string(),
                ));
            };
            if name == local && current == "*" && target == remote {
                head = Some(oid);
            } else if name == remote {
                tracking = Some(oid);
            }
        }
        let head = head.ok_or_else(|| {
            GitError::Failed("同步期间当前分支或 upstream 已改变，已停止同步。".to_string())
        })?;
        Ok(Self {
            head: head.to_owned(),
            tracking: tracking.ok_or_else(missing_tracking_ref)?.to_owned(),
        })
    }

    fn ahead_behind(&self, root: &Path, command: GitCommand<'_>) -> Result<(u64, u64), GitError> {
        if self.head == self.tracking {
            return Ok((0, 0));
        }
        let range = format!("{}...{}", self.head, self.tracking);
        let output = command.run(
            root,
            &["rev-list", "--left-right", "--count", &range],
        )?;
        if !output.status.success() {
            return Err(command_failed("git rev-list --left-right --count", &output));
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let mut fields = text.split_whitespace();
        let ahead = fields.next().and_then(|field| field.parse::<u64>().ok());
        let behind = fields.next().and_then(|field| field.parse::<u64>().ok());
        match (ahead, behind) {
            (Some(ahead), Some(behind)) if fields.next().is_none() => Ok((ahead, behind)),
            _ => Err(GitError::Failed(
                "无法解析 Git 给出的 ahead/behind 数量。".to_string(),
            )),
        }
    }
}

fn missing_tracking_ref() -> GitError {
    GitError::Failed("远端检查没有留下可确认的跟踪引用，无法确认远端状态。".to_string())
}

/// 一次远端检查的归宿。
pub enum CheckOutcome {
    Checked(GitStatus),
    NotRepository,
    Busy,
    Blocked(String),
    NoUpstream,
    Failed(GitError),
}

/// 主动检查远端：真实 fetch 当前分支 upstream 的远端，成功后记录检查时间。
///
/// 检查不要求工作树干净（它不触碰工作树），但要求登记根是 Git 工作树根且当前分支有远端 upstream。
/// 与 Commit/Sync 共用同一份仓库写操作资格，因此不会与它们的引用写入重叠。
pub fn check(
    registered_root: &str,
    timeout: Duration,
    scheduler: &GitScheduler,
    state: &SyncState,
) -> CheckOutcome {
    check_impl(registered_root, timeout, scheduler, state, false)
}

pub(crate) fn check_background(
    registered_root: &str,
    timeout: Duration,
    scheduler: &GitScheduler,
    state: &SyncState,
) -> CheckOutcome {
    check_impl(registered_root, timeout, scheduler, state, true)
}

fn check_impl(
    registered_root: &str,
    timeout: Duration,
    scheduler: &GitScheduler,
    state: &SyncState,
    background: bool,
) -> CheckOutcome {
    let key = WorktreeKey::registered(registered_root);
    state.invalidate(&key);
    let command = state.command(timeout);
    let root = match git::worktree_root(registered_root, command) {
        Ok(Some(root)) => root,
        Ok(None) => return CheckOutcome::NotRepository,
        Err(error) => return CheckOutcome::Failed(error),
    };
    let Some(permit) = scheduler.try_write(&key) else {
        return CheckOutcome::Busy;
    };

    if !background && state.remote_checking(&key) {
        return CheckOutcome::Busy;
    }
    state.invalidate(&key);
    let mut outcome = check_locked(registered_root, &key, &root, command, state);
    if !background {
        let error = match &outcome {
            CheckOutcome::Checked(_) => None,
            CheckOutcome::Failed(error) => Some(error.message()),
            CheckOutcome::Blocked(reason) => Some(reason.clone()),
            CheckOutcome::NoUpstream => Some(
                "当前分支没有配置 upstream，无法检查远端；本功能不会自动发布分支或配置 upstream。"
                    .to_string(),
            ),
            CheckOutcome::NotRepository | CheckOutcome::Busy => None,
        };
        state.finish_remote_check(&key, error);
        if let CheckOutcome::Checked(status) = &mut outcome {
            state.overlay(&key, &mut status.sync);
        }
    }
    if !matches!(&outcome, CheckOutcome::Checked(_)) {
        state.invalidate(&key);
    }
    permit.finish(outcome)
}

fn check_locked(
    registered_root: &str,
    key: &WorktreeKey,
    root: &Path,
    command: GitCommand<'_>,
    state: &SyncState,
) -> CheckOutcome {
    let (branch, detached) = match git::current_branch(root, command) {
        Ok(current) => current,
        Err(error) => return CheckOutcome::Failed(error),
    };
    let Some(branch) = branch else {
        debug_assert!(detached);
        return CheckOutcome::Blocked(
            "当前处于 detached HEAD：无法确定 upstream，远端检查不可用。".to_string(),
        );
    };
    if detached {
        return CheckOutcome::Blocked(
            "当前处于 detached HEAD：无法确定 upstream，远端检查不可用。".to_string(),
        );
    }
    let upstream = match resolve_upstream(root, &branch, command) {
        Ok(Some(upstream)) => upstream,
        Ok(None) => return CheckOutcome::NoUpstream,
        Err(error) => return CheckOutcome::Failed(error),
    };

    if let Err(error) = fetch(root, &upstream, command) {
        return CheckOutcome::Failed(error);
    }
    match remote_tracking_oid(root, &upstream, command) {
        Ok(Some(oid)) => state.record(root, &upstream, oid),
        Ok(None) => return CheckOutcome::Failed(missing_tracking_ref()),
        Err(error) => return CheckOutcome::Failed(error),
    };

    state.invalidate(key);
    match state.status_for_key(key, registered_root, command.timeout, true) {
        Ok(status) => CheckOutcome::Checked(status),
        Err(error) => CheckOutcome::Failed(error),
    }
}

/// 一次同步执行的归宿。
pub enum SyncOutcome {
    Synced(SyncAccepted),
    NotRepository,
    /// 同一仓库已有写操作在执行；本次请求没有被接受，也不排队补做。
    Busy,
    /// detached HEAD、冲突或未完成流程；需要用户在外部处理。
    Blocked(String),
    /// 工作树有未提交变更；Sync 不 stash、不隐式提交。
    Dirty,
    /// 当前分支没有远端 upstream；本功能不会配置 upstream 或发布分支。
    NoUpstream,
    /// Git 命令失败或超时；保留已完成步骤与 Git 输出。
    Failed {
        step: &'static str,
        error: GitError,
        completed: Vec<&'static str>,
    },
}

/// 一次成功同步的回执。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncAccepted {
    pub dock: String,
    pub outcome: &'static str,
    pub branch: String,
    pub upstream: UpstreamRef,
    /// 同步后的已知待推送数量；成功同步后通常为 0。
    pub ahead: u64,
    /// 同步后的已知待拉取数量；成功同步后通常为 0。
    pub behind: u64,
    pub remote_checked_at: u64,
    /// 本次 pull 整合的远端提交数（fetch 后、pull 前的 behind）。
    pub pulled: u64,
    /// 本次 push 推送到远端的提交数；没有待推送时不执行 push，也为 0。
    pub pushed: u64,
    pub steps: Vec<StepReport>,
}

/// 已执行或按需跳过的同步步骤。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepReport {
    pub step: &'static str,
    pub outcome: &'static str,
}

/// 执行一次按既有 upstream 与 Git 配置的同步。
///
/// 调用方负责先确认请求来自已登记的 dock。本函数是阻塞的（同步 Git 进程），应在
/// `spawn_blocking` 中运行；拿不到仓库资格时立即返回 `Busy`，不等待、不排队。
pub fn execute(
    registered_root: &str,
    timeout: Duration,
    scheduler: &GitScheduler,
    state: &SyncState,
) -> SyncOutcome {
    let key = WorktreeKey::registered(registered_root);
    state.invalidate(&key);
    let command = state.command(timeout);
    let root = match git::worktree_root(registered_root, command) {
        Ok(Some(root)) => root,
        Ok(None) => return SyncOutcome::NotRepository,
        Err(error) => {
            return SyncOutcome::Failed {
                step: "dock",
                error,
                completed: Vec::new(),
            };
        }
    };
    let Some(permit) = scheduler.try_write(&key) else {
        return SyncOutcome::Busy;
    };

    if state.remote_checking(&key) {
        return SyncOutcome::Busy;
    }
    state.invalidate(&key);
    let outcome = execute_locked(registered_root, &root, command, state);
    state.invalidate(&key);
    permit.finish(outcome)
}

fn execute_locked(
    registered_root: &str,
    root: &Path,
    command: GitCommand<'_>,
    state: &SyncState,
) -> SyncOutcome {
    // 执行时重新核对当前分支、工作树与阻塞状态；页面展示的内容不能替代这次检查。
    let snapshot =
        match GitSnapshot::for_write(registered_root, root, command, Inspection::SyncPreflight) {
            Ok((_, Some(reason))) => return SyncOutcome::Blocked(reason),
            Ok((snapshot, None)) => snapshot,
            Err(error) => {
                return SyncOutcome::Failed {
                    step: "status",
                    error,
                    completed: Vec::new(),
                };
            }
        };
    if snapshot.pending_count != 0 {
        return SyncOutcome::Dirty;
    }
    let Some(branch) = snapshot.head.into_branch() else {
        return SyncOutcome::Blocked(
            "当前处于 detached HEAD：Sync 不可用；请在外部工具检出分支后再试。".to_string(),
        );
    };
    let Some(upstream) = snapshot.tracking.upstream else {
        return SyncOutcome::NoUpstream;
    };

    let read_refs = || SyncRefs::read(root, &branch, &upstream, command);
    let mut completed = Vec::with_capacity(3);

    // 1. fetch 成功且跟踪引用可读就记录检查，即使后续 pull 失败也保留该事实。
    let after_fetch = match fetch(root, &upstream, command).and_then(|()| read_refs()) {
        Ok(refs) => refs,
        Err(error) => {
            return SyncOutcome::Failed {
                step: "fetch",
                error,
                completed,
            };
        }
    };
    completed.push("fetch");
    let counts = after_fetch.ahead_behind(root, command);
    state.record(root, &upstream, after_fetch.tracking);
    let pulled = match counts {
        Ok((_, behind)) => behind,
        Err(error) => {
            return SyncOutcome::Failed {
                step: "fetch",
                error,
                completed,
            };
        }
    };

    // 2. 遵守仓库已有 pull 配置；不附加 strategy、不 stash、不隐式提交。
    if let Err(error) = run_command(root, &["pull"], command) {
        return SyncOutcome::Failed {
            step: "pull",
            error,
            completed,
        };
    }
    completed.push("pull");
    let observe = || {
        let refs = read_refs()?;
        let (ahead, behind) = refs.ahead_behind(root, command)?;
        Ok((ahead, behind, refs.tracking))
    };
    let after_pull = match observe() {
        Ok(observation) => observation,
        Err(error) => {
            return SyncOutcome::Failed {
                step: "pull",
                error,
                completed,
            };
        }
    };

    // 3. 跳过 push 时没有新的写入，pull 后的观察就是最终状态。
    let (pushed, _, _) = after_pull;
    let (ahead, behind, tracking) = if pushed > 0 {
        if let Err(error) = run_command(root, &["push"], command) {
            return SyncOutcome::Failed {
                step: "push",
                error,
                completed,
            };
        }
        completed.push("push");
        match observe() {
            Ok(observation) => observation,
            Err(error) => {
                return SyncOutcome::Failed {
                    step: "push",
                    error,
                    completed,
                };
            }
        }
    } else {
        after_pull
    };
    let remote_checked_at = state.record(root, &upstream, tracking);

    let mut steps: Vec<StepReport> = completed
        .iter()
        .map(|step| StepReport {
            step,
            outcome: "completed",
        })
        .collect();
    if pushed == 0 {
        steps.push(StepReport {
            step: "push",
            outcome: "skipped",
        });
    }

    SyncOutcome::Synced(SyncAccepted {
        dock: registered_root.to_string(),
        outcome: "synced",
        branch,
        upstream,
        ahead,
        behind,
        remote_checked_at,
        pulled,
        pushed,
        steps,
    })
}

fn fetch(root: &Path, upstream: &UpstreamRef, command: GitCommand<'_>) -> Result<(), GitError> {
    run_command(root, &["fetch", &upstream.remote], command)
}

/// 运行一条同步命令；输出只在失败时保留，避免把成功输出伪装成页面事实。
fn run_command(root: &Path, args: &[&str], command: GitCommand<'_>) -> Result<(), GitError> {
    let output = command.run(root, args)?;
    if output.status.success() {
        Ok(())
    } else {
        Err(command_failed(&format!("git {}", args.join(" ")), &output))
    }
}

impl WriteOutcome for CheckOutcome {
    fn termination_unconfirmed(&self) -> bool {
        matches!(self, Self::Failed(error) if error.termination_unconfirmed())
    }
}

impl WriteOutcome for SyncOutcome {
    fn termination_unconfirmed(&self) -> bool {
        matches!(self, Self::Failed { error, .. } if error.termination_unconfirmed())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timed_out(confirmed: bool) -> SyncOutcome {
        SyncOutcome::Failed {
            step: "push",
            error: GitError::TimedOut {
                command: "git push".to_string(),
                timeout: Duration::from_secs(1),
                output: String::new(),
                confirmed,
            },
            completed: vec!["fetch", "pull"],
        }
    }

    #[test]
    fn unconfirmed_termination_keeps_the_repository_qualification() {
        let scheduler = GitScheduler::default();
        let permit = scheduler
            .try_write(&WorktreeKey::registered("repo"))
            .expect("初始资格必须可用");

        let outcome = permit.finish(timed_out(false));
        assert!(
            matches!(&outcome, SyncOutcome::Failed { error, .. } if error.termination_unconfirmed())
        );
        assert!(
            scheduler
                .try_write(&WorktreeKey::registered("repo"))
                .is_none(),
            "终止未确认时，后续写操作不能取得仓库资格"
        );
    }

    #[test]
    fn confirmed_termination_and_ordinary_results_release_the_repository_qualification() {
        let outcomes = [
            timed_out(true),
            SyncOutcome::Failed {
                step: "fetch",
                error: GitError::Failed("network failed".to_string()),
                completed: Vec::new(),
            },
            SyncOutcome::Blocked("merge in progress".to_string()),
            SyncOutcome::Dirty,
            SyncOutcome::NoUpstream,
            SyncOutcome::Busy,
            SyncOutcome::NotRepository,
        ];
        for outcome in outcomes {
            let scheduler = GitScheduler::default();
            let permit = scheduler
                .try_write(&WorktreeKey::registered("repo"))
                .expect("初始资格必须可用");
            let _ = permit.finish(outcome);
            assert!(
                scheduler
                    .try_write(&WorktreeKey::registered("repo"))
                    .is_some(),
                "已确认终止或普通结果必须释放仓库资格"
            );
        }
    }
}
