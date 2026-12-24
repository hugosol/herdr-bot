use super::{DockError, RegisteredDock, check_available, contains_path, create, display_path, git, occupancy, same_path};
use crate::AppState;

pub(crate) enum Action {
    Create { branch: String },
    Delete { confirmed_path: String },
}

pub(crate) enum Error {
    Registry(DockError),
    Create(super::CreationError),
    Git(git::GitError),
    Blocked(String),
    Registration { path: String, error: DockError },
    Unregistration { path: String, error: DockError },
    TaskFailed,
}

pub(crate) async fn apply(state: &AppState, id: String, action: Action) -> Result<Vec<RegisteredDock>, Error> {
    let state = state.clone();
    // 请求断开后仍须持有绑定资格，完成 Git 操作后的登记与监听更新。
    tokio::spawn(async move {
        let guard = state.docks.bindings.lock().await;
        let mut docks = state.docks.list().await.map_err(Error::Registry)?;
        let index = docks.iter().position(|dock| dock.id == id).ok_or(Error::Registry(DockError::NotRegistered))?;
        let dock = docks.swap_remove(index);
        if let Action::Delete { confirmed_path } = &action {
            if !same_path(confirmed_path, &dock.path) {
                return Err(Error::Blocked("Dock 绑定已变化，请刷新列表并重新确认目录。".into()));
            }
            if let Some(child) = docks.iter().find(|other| contains_path(&dock.path, &other.path)) {
                return Err(Error::Blocked(format!("工作树内还有 Dock {}，请先取消登记或改绑。", child.id)));
            }
            if occupancy::in_use(&state, &dock).await {
                return Err(Error::Blocked("有 Agent 正在使用该工作树，请先结束相关 Agent。".into()));
            }
        }
        let registry = state.docks.clone();
        let updated = tokio::task::spawn_blocking(move || {
            let command = state.sync_state.command(state.git_timeout);
            match action {
                Action::Create { branch } => {
                    let parent = state.create_parent_directory.map_err(|reason| Error::Create(super::CreationError::NotConfigured(reason)))?;
                    let prefix = dock.id.trim_end_matches(['/', '\\']);
                    let id = format!("{prefix}-{}", branch.replace('/', "-"));
                    let name = id.rsplit(['/', '\\']).next().unwrap();
                    let target = create::worktree_target(&parent, name)
                        .map_err(|error| Error::Create(super::CreationError::Create(error)))?;
                    let path = display_path(&target);
                    check_available(&docks, &id, &path).map_err(Error::Registry)?;
                    git::add_worktree(&dock.path, std::path::Path::new(&path), &branch, command, &state.git_scheduler)
                        .map_err(Error::Git)?;
                    state.sync_state.invalidate(&git::WorktreeKey::registered(&path));
                    registry.insert(id, &path, Some(&dock)).map_err(|error| Error::Registration { path, error })
                }
                Action::Delete { .. } => {
                    git::remove_worktree(&dock.path, command, &state.git_scheduler).map_err(Error::Git)?;
                    state.sync_state.invalidate(&git::WorktreeKey::registered(&dock.path));
                    registry.remove(&dock.id).map_err(|error| Error::Unregistration { path: dock.path, error })
                }
            }
        }).await.map_err(|_| Error::TaskFailed)??;
        drop(guard);
        state.dock_watch.reconcile(&updated).await;
        Ok(updated)
    }).await.map_err(|_| Error::TaskFailed)?
}
