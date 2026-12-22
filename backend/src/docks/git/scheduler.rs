//! 读取共享服务级额度；写操作只竞争实际工作树的独占资格，不排队。
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::task::{self, JoinError};

use super::WorktreeKey;

pub(super) const READ_PARALLELISM: usize = 8;

pub struct GitScheduler {
    read_slots: Arc<Semaphore>,
    repositories: Mutex<HashMap<WorktreeKey, Arc<Semaphore>>>,
}

impl Default for GitScheduler {
    fn default() -> Self {
        Self {
            read_slots: Arc::new(Semaphore::new(READ_PARALLELISM)),
            repositories: Mutex::default(),
        }
    }
}

impl GitScheduler {
    /// 等待额度时不占用阻塞线程。请求断开后，已启动的读取仍持有额度直到退出。
    pub(super) async fn read<T: Send + 'static>(
        &self,
        load: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, JoinError> {
        let permit = Arc::clone(&self.read_slots)
            .acquire_owned()
            .await
            .expect("Git 读取信号量不会关闭");
        task::spawn_blocking(move || {
            let _permit = permit;
            load()
        })
        .await
    }

    /// root 已通过 worktree_root 核对，路径别名不能绕过同一份写资格。
    pub(super) fn try_write(&self, key: &WorktreeKey) -> Option<WritePermit> {
        let mut repositories = self.repositories.lock().unwrap_or_else(|p| p.into_inner());
        let slot = repositories
            .entry(key.clone())
            .or_insert_with(|| Arc::new(Semaphore::new(1)));
        Arc::clone(slot).try_acquire_owned().ok().map(WritePermit)
    }
}

pub(super) struct WritePermit(OwnedSemaphorePermit);

pub(super) trait WriteOutcome {
    fn termination_unconfirmed(&self) -> bool;
}

impl WritePermit {
    pub(super) fn finish<T: WriteOutcome>(self, outcome: T) -> T {
        // 未确认进程树退出时，本实例不再允许该工作树写入。
        if outcome.termination_unconfirmed() {
            self.0.forget();
        }
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::oneshot;

    #[tokio::test]
    async fn disconnect_does_not_release_a_running_read_slot() {
        let scheduler = Arc::new(GitScheduler::default());
        let _other_reads = scheduler
            .read_slots
            .acquire_many(READ_PARALLELISM as u32 - 1)
            .await
            .unwrap();
        let (started, running) = oneshot::channel();
        let (release, wait) = oneshot::channel();
        let reader = Arc::clone(&scheduler);
        let request = task::spawn(async move {
            reader
                .read(move || {
                    started.send(()).unwrap();
                    let _ = wait.blocking_recv();
                })
                .await
        });
        running.await.unwrap();
        request.abort();
        assert!(request.await.unwrap_err().is_cancelled());
        assert_eq!(scheduler.read_slots.available_permits(), 0);
        let _write = scheduler
            .try_write(&WorktreeKey::registered("repo"))
            .expect("读取额度耗尽不阻塞写入");
        assert!(
            scheduler
                .try_write(&WorktreeKey::registered("other"))
                .is_some()
        );
        release.send(()).unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(5), scheduler.read(|| ()))
            .await
            .expect("后台读取完成后必须归还额度")
            .unwrap();
    }
}
