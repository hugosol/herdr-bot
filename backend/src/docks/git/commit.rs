//! 经审查复核的整仓提交：暂存全部符合 Git 规则的最终变更，再创建一次本地提交。
//!
//! 写入语义：
//! - 确认后的第一步是用当前事实重新计算审查标识，并与页面展示的那份比较；分支、HEAD、索引、
//!   待提交集合或完整内容任何一处变化都会拒绝当次提交。
//! - 复核通过后 `git add --all` 暂存整仓最终变化（已跟踪变更 + 未被忽略的未跟踪文件），已有部分
//!   暂存不会缩小范围，被忽略的未跟踪文件不会被强加。
//! - 暂存后 `git commit` 只创建本地提交，不 push、不改配置、不打开编辑器；任何一步失败都立即停止，
//!   且不撤销已经成功的步骤。
//! - 同一实际仓库的写操作由仓库身份（规范化后的工作树根）串行化；路径别名不能绕过它。发起请求的
//!   连接断开不影响已接受的执行，资格保留到执行确认结束。命令超时且终止未确认时，资格继续保持，
//!   不允许后续写操作重叠。

use std::path::Path;
use std::time::Duration;

use super::WorktreeKey;
use super::runner::GitCommand;
use super::scheduler::{GitScheduler, WriteOutcome};
use super::snapshot::{GitSnapshot, Inspection};
use crate::docks::git::{self, GitError, command_failed};

/// 一次提交请求的归宿；页面根据它区分“已提交”“审查失效”“被阻塞”和“执行失败/超时”。
#[derive(Debug)]
pub enum CommitOutcome {
    Committed {
        commit: String,
        branch: Option<String>,
        message: String,
    },
    /// 仓库不是 Git 工作树根；普通目录没有可执行的 Commit。
    NotRepository,
    /// 同一仓库已有写操作在执行；本次请求没有被接受，也不会排队补做。
    Busy,
    /// 仓库级阻塞（detached HEAD、冲突、未完成流程）。
    Blocked(String),
    /// 页面展示的审查版本已经与当前事实不一致；本次提交没有发生。
    ReviewInvalid(String),
    /// 复核通过但没有可提交的变更。
    NothingToCommit,
    /// Git 命令失败或超时；保留已成功的步骤与 Git 输出。
    Failed(GitError),
}

/// 执行一次整仓提交。调用方负责先确认 message 非空。
///
/// 本函数是阻塞的（同步 Git 进程），应放在 `spawn_blocking` 中运行。拿不到资格时立即返回
/// `Busy`，不等待、不排队。
pub fn execute(
    registered_root: &str,
    message: &str,
    review_token: &str,
    timeout: Duration,
    scheduler: &GitScheduler,
    sync_state: &crate::docks::git::sync::SyncState,
) -> CommitOutcome {
    let key = WorktreeKey::registered(registered_root);
    sync_state.invalidate(&key);
    let command = sync_state.command(timeout);
    let root = match git::worktree_root(registered_root, command) {
        Ok(Some(root)) => root,
        Ok(None) => return CommitOutcome::NotRepository,
        Err(error) => return CommitOutcome::Failed(error),
    };
    let Some(permit) = scheduler.try_write(&key) else {
        return CommitOutcome::Busy;
    };

    if sync_state.remote_checking(&key) {
        return CommitOutcome::Busy;
    }
    sync_state.invalidate(&key);
    let outcome = execute_locked(&root, registered_root, message, review_token, command);
    if matches!(&outcome, CommitOutcome::Committed { .. }) {
        sync_state.begin_remote_check(&key);
    }
    sync_state.invalidate(&key);
    permit.finish(outcome)
}

impl WriteOutcome for CommitOutcome {
    fn termination_unconfirmed(&self) -> bool {
        matches!(self, Self::Failed(error) if error.termination_unconfirmed())
    }
}

fn execute_locked(
    root: &Path,
    registered_root: &str,
    message: &str,
    review_token: &str,
    command: GitCommand<'_>,
) -> CommitOutcome {
    let snapshot =
        match GitSnapshot::for_write(registered_root, root, command, Inspection::CommitReview) {
            Ok((_, Some(reason))) => return CommitOutcome::Blocked(reason),
            Ok((snapshot, None)) => snapshot,
            Err(error) => return CommitOutcome::Failed(error),
        };
    match snapshot.review_token(root, command) {
        Ok(current) if current == review_token => {}
        Ok(_) => {
            return CommitOutcome::ReviewInvalid(
                "审查版本已失效：分支、HEAD、索引、待提交集合或内容已变化；本次没有提交，请重新审查。"
                    .to_string(),
            );
        }
        Err(error) => return CommitOutcome::Failed(error),
    }
    if snapshot.changes.is_empty() {
        return CommitOutcome::NothingToCommit;
    }
    let branch = snapshot.head.into_branch();

    let staged = match command.run(root, &["add", "--all"]) {
        Ok(output) => output,
        Err(error) => return CommitOutcome::Failed(error),
    };
    if !staged.status.success() {
        return CommitOutcome::Failed(command_failed("git add --all", &staged));
    }

    let committed = match command.run(root, &["commit", "-m", message]) {
        Ok(output) => output,
        Err(error) => return CommitOutcome::Failed(error),
    };
    if !committed.status.success() {
        return CommitOutcome::Failed(command_failed("git commit", &committed));
    }

    match git::head_oid(root, command) {
        Ok(Some(commit)) => CommitOutcome::Committed {
            commit,
            branch,
            message: message.to_string(),
        },
        Ok(None) => CommitOutcome::Failed(GitError::Failed(
            "Git 报告提交成功，但没有取得新的 HEAD 提交标识，无法确认提交结果。".to_string(),
        )),
        Err(error) => CommitOutcome::Failed(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timed_out(confirmed: bool) -> CommitOutcome {
        CommitOutcome::Failed(GitError::TimedOut {
            command: "git commit".to_string(),
            timeout: Duration::from_secs(1),
            output: String::new(),
            confirmed,
        })
    }

    #[tokio::test]
    async fn unconfirmed_termination_keeps_the_repository_qualification() {
        let scheduler = GitScheduler::default();
        let permit = scheduler
            .try_write(&WorktreeKey::registered("repo"))
            .expect("初始资格必须可用");

        let outcome = permit.finish(timed_out(false));
        assert!(
            matches!(&outcome, CommitOutcome::Failed(error) if error.termination_unconfirmed())
        );
        assert!(
            scheduler
                .try_write(&WorktreeKey::registered("repo"))
                .is_none(),
            "终止未确认时，后续写操作不能取得仓库资格"
        );
    }

    #[tokio::test]
    async fn confirmed_or_ordinary_failures_release_the_repository_qualification() {
        for outcome in [
            timed_out(true),
            CommitOutcome::Failed(GitError::Failed("hook rejected".to_string())),
            CommitOutcome::Blocked("merge in progress".to_string()),
            CommitOutcome::ReviewInvalid("stale".to_string()),
            CommitOutcome::NothingToCommit,
        ] {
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
