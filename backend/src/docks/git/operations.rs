//! Dock Git operations own repository observation and command lifetimes.
use std::sync::Arc;
use futures_util::{StreamExt, TryStreamExt, stream};
use tokio::sync::oneshot;
use crate::{AppState, docks};
use super::{self as git, WorktreeKey, commit, scheduler::READ_PARALLELISM, sync};

#[derive(Debug, Clone, Copy)]
pub(crate) enum Operation { Overview, Status, Diff, Commit, Check, Sync }

pub(crate) enum Error {
    Registry(docks::DockError),
    Lookup(docks::LookupError),
    Git(git::GitError),
    Diff(git::DiffError),
    TaskFailed(Operation),
    CommitResultUnavailable,
    SyncResultUnavailable,
    EmptyMessage,
    ReviewRequired,
}

pub(crate) async fn overview(state: &AppState, offset: Option<usize>) -> Result<Vec<git::DockSummary>, Error> {
    let docks = state.docks.list().await.map_err(Error::Registry)?;
    let (start, limit) = match offset {
        Some(start) => (start, READ_PARALLELISM),
        None => (0, docks.len()),
    };
    if start == 0 {
        state.dock_watch.reconcile(&docks).await;
    }
    let batch = docks.into_iter().skip(start).take(limit);
    let timeout = state.git_timeout;
    // 慢仓库不阻止后续条目开始读取；响应仍按登记顺序返回。
    let mut summaries = stream::iter(batch.enumerate())
        .map(|(index, dock)| {
            let sync_state = Arc::clone(&state.sync_state);
            state.git_scheduler.read(move || {
                (index, git::summarize(dock.path, timeout, &sync_state))
            })
        })
        .buffer_unordered(READ_PARALLELISM)
        .try_collect::<Vec<_>>()
        .await
        .map_err(|_| Error::TaskFailed(Operation::Overview))?;
    summaries.sort_unstable_by_key(|(index, _)| *index);
    Ok(summaries.into_iter().map(|(_, summary)| summary).collect())
}

pub(crate) async fn status(state: &AppState, dock: &str, refresh: bool) -> Result<git::GitStatus, Error> {
    let registered = docks::registered_dock(state, dock).await.map_err(Error::Lookup)?;
    let timeout = state.git_timeout;
    let sync_state = Arc::clone(&state.sync_state);
    state.git_scheduler.read(move || sync_state.cached_status(&registered, timeout, refresh))
        .await.map_err(|_| Error::TaskFailed(Operation::Status))?.map_err(Error::Git)
}

async fn review<T: Send + 'static>(
    state: &AppState,
    dock: &str,
    read: impl FnOnce(&str, git::GitCommand<'_>) -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    let registered = docks::registered_dock(state, dock).await.map_err(Error::Lookup)?;
    let timeout = state.git_timeout;
    let sync_state = Arc::clone(&state.sync_state);
    state.git_scheduler.read(move || {
        let mut command = sync_state.command(timeout);
        command.local_review = true;
        read(&registered, command)
    }).await.map_err(|_| Error::TaskFailed(Operation::Diff))?
}

pub(crate) async fn history(
    state: &AppState, dock: &str, branch: Option<String>, query: String, offset: usize,
) -> Result<git::history::History, Error> {
    review(state, dock, move |root, command| {
        git::history::history(root, branch.as_deref(), &query, offset, command).map_err(Error::Git)
    }).await
}

pub(crate) async fn revision(
    state: &AppState, dock: &str, id: String,
) -> Result<git::history::Revision, Error> {
    review(state, dock, move |root, command| {
        git::history::revision(root, &id, command).map_err(Error::Git)
    }).await
}

pub(crate) async fn records(
    state: &AppState, dock: &str, range: git::history::RecordRange, offset: usize,
) -> Result<git::history::Records, Error> {
    review(state, dock, move |root, command| {
        git::history::records(root, range, offset, command).map_err(Error::Git)
    }).await
}

pub(crate) async fn compare(
    state: &AppState, dock: &str, range: git::Revisions,
) -> Result<git::comparison::Comparison, Error> {
    review(state, dock, move |root, command| {
        git::comparison::compare(root, &range.source, &range.target, command).map_err(Error::Git)
    }).await
}

pub(crate) async fn diff(
    state: &AppState, dock: &str, path: String, old_path: Option<String>, range: Option<git::Revisions>,
) -> Result<git::ChangeDiff, Error> {
    let limit = state.preview_limit_bytes;
    review(state, dock, move |root, command| {
        git::change_diff(root, &path, old_path.as_deref(), range.as_ref(), limit, command).map_err(Error::Diff)
    }).await
}

pub(crate) async fn commit(state: AppState, dock: &str, message: String, review_token: String) -> Result<(String, commit::CommitOutcome), Error> {
    if message.trim().is_empty() { return Err(Error::EmptyMessage); }
    if review_token.trim().is_empty() { return Err(Error::ReviewRequired); }
    let registered = docks::registered_dock(&state, dock).await.map_err(Error::Lookup)?;
    let timeout = state.git_timeout;
    let scheduler = Arc::clone(&state.git_scheduler);
    let sync_state = Arc::clone(&state.sync_state);
    let response_dock = registered.clone();
    let (sender, receiver) = oneshot::channel();
    tokio::spawn(async move {
        let operation_dock = registered.clone();
        let outcome = tokio::task::spawn_blocking(move || {
            commit::execute(
                &registered,
                &message,
                &review_token,
                timeout,
                &scheduler,
                &sync_state,
            )
        })
        .await;
        let key = WorktreeKey::registered(&operation_dock);
        state.dock_watch.notify(&key);
        if matches!(&outcome, Ok(commit::CommitOutcome::Committed { .. })) {
            let background_state = state.clone();
            tokio::spawn(async move {
                let check_dock = operation_dock;
                let sync_state = Arc::clone(&background_state.sync_state);
                let scheduler = Arc::clone(&background_state.git_scheduler);
                let result = tokio::task::spawn_blocking(move || {
                    sync::check_background(&check_dock, timeout, &scheduler, &sync_state)
                })
                .await;
                let error = match result {
                    Ok(sync::CheckOutcome::Checked(_)) => None,
                    Ok(sync::CheckOutcome::NoUpstream) => Some("当前分支没有配置 upstream，无法检查远端；本功能不会自动发布分支或配置 upstream。".to_string()),
                    Ok(sync::CheckOutcome::Blocked(reason)) => Some(reason),
                    Ok(sync::CheckOutcome::Failed(error)) => Some(error.message()),
                    Ok(sync::CheckOutcome::Busy) => Some("仓库已有 Git 写操作，提交后的远端检查未执行。".to_string()),
                    Ok(sync::CheckOutcome::NotRepository) => Some("提交后的目录不再是 Git 工作树根，无法检查远端。".to_string()),
                    Err(_) => Some("提交后的远端检查任务异常结束，无法确认远端状态。".to_string()),
                };
                if error.is_some() {
                    background_state.sync_state.invalidate(&key);
                }
                background_state
                    .sync_state
                    .finish_remote_check(&key, error);
                background_state.dock_watch.notify(&key);
            });
        }
        let response = outcome.map(|outcome| (response_dock, outcome)).map_err(|_| Error::TaskFailed(Operation::Commit));
        // 连接已经断开时接收端不存在，结果丢弃；已经开始的提交不会被取消或重放。
        let _ = sender.send(response);
    });

    receiver.await.map_err(|_| Error::CommitResultUnavailable)?
}

pub(crate) async fn check(state: &AppState, dock: &str) -> Result<sync::CheckOutcome, Error> {
    let registered = docks::registered_dock(state, dock).await.map_err(Error::Lookup)?;
    let timeout = state.git_timeout;
    let scheduler = Arc::clone(&state.git_scheduler);
    let sync_state = Arc::clone(&state.sync_state);
    let key = WorktreeKey::registered(&registered);
    let outcome = tokio::task::spawn_blocking(move || sync::check(&registered, timeout, &scheduler, &sync_state)).await;
    state.dock_watch.notify(&key);
    outcome.map_err(|_| Error::TaskFailed(Operation::Check))
}

pub(crate) async fn sync(state: AppState, dock: &str) -> Result<(String, sync::SyncOutcome), Error> {
    let registered = docks::registered_dock(&state, dock).await.map_err(Error::Lookup)?;
    let timeout = state.git_timeout;
    let scheduler = Arc::clone(&state.git_scheduler);
    let sync_state = Arc::clone(&state.sync_state);
    let response_dock = registered.clone();
    let (sender, receiver) = oneshot::channel();
    tokio::spawn(async move {
        let outcome = tokio::task::spawn_blocking(move || {
            sync::execute(&registered, timeout, &scheduler, &sync_state)
        })
        .await;
        state.dock_watch.notify(&WorktreeKey::registered(&response_dock));
        let response = outcome.map(|outcome| (response_dock, outcome)).map_err(|_| Error::TaskFailed(Operation::Sync));
        let _ = sender.send(response);
    });

    receiver.await.map_err(|_| Error::SyncResultUnavailable)?
}
