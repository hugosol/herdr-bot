//! Completion-based, single-flight local Git status cache, keyed by actual worktree root.
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use super::WorktreeKey;
use crate::docks::git::{GitError, GitStatus, GitSummary};

type SharedResult<T> = Result<Arc<T>, GitError>;

struct Entry<T> {
    generation: u64,
    value: Option<(Instant, Arc<T>)>,
    flight: Option<Arc<Flight<T>>>,
}

impl<T> Default for Entry<T> {
    fn default() -> Self {
        Self {
            generation: 0,
            value: None,
            flight: None,
        }
    }
}

struct Flight<T> {
    result: Mutex<Option<SharedResult<T>>>,
    completed: Condvar,
}

impl<T> Default for Flight<T> {
    fn default() -> Self {
        Self {
            result: Mutex::new(None),
            completed: Condvar::new(),
        }
    }
}

struct SharedCache<T> {
    ttl: Duration,
    entries: Mutex<HashMap<WorktreeKey, Entry<T>>>,
}

impl<T: Clone> SharedCache<T> {
    fn new(ttl: Duration) -> Self {
        Self {
            ttl,
            entries: Mutex::new(HashMap::new()),
        }
    }

    fn invalidate(&self, key: &WorktreeKey) {
        let mut entries = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        let Some(entry) = entries.get_mut(key) else {
            return;
        };
        entry.generation = entry.generation.wrapping_add(1);
        // Existing callers reject this generation and join the replacement load.
        entry.flight = None;
        let stale = entry.value.take();
        drop(entries);
        drop(stale);
    }

    fn read(
        &self,
        key: &WorktreeKey,
        force: bool,
        mut load: impl FnMut() -> Result<T, GitError>,
    ) -> Result<T, GitError> {
        let mut force = force;
        loop {
            let (flight, generation, owner) = {
                let mut entries = self.entries.lock().unwrap_or_else(|p| p.into_inner());
                let entry = entries.entry(key.clone()).or_default();
                if let Some(flight) = &entry.flight {
                    (Arc::clone(flight), entry.generation, false)
                } else if !force
                    && entry
                        .value
                        .as_ref()
                        .is_some_and(|(at, _)| at.elapsed() < self.ttl)
                {
                    let value = Arc::clone(&entry.value.as_ref().unwrap().1);
                    drop(entries);
                    return Ok((*value).clone());
                } else {
                    let flight = Arc::new(Flight::default());
                    entry.flight = Some(Arc::clone(&flight));
                    (flight, entry.generation, true)
                }
            };
            let result = if owner {
                let result = load().map(Arc::new);
                let value = result
                    .as_ref()
                    .ok()
                    .map(|value| (Instant::now(), Arc::clone(value)));
                let previous = {
                    let mut entries = self.entries.lock().unwrap_or_else(|p| p.into_inner());
                    let entry = entries.get_mut(key).unwrap();
                    if entry.generation == generation {
                        entry.flight = None;
                        std::mem::replace(&mut entry.value, value)
                    } else {
                        None
                    }
                };
                *flight.result.lock().unwrap_or_else(|p| p.into_inner()) = Some(result.clone());
                flight.completed.notify_all();
                drop(previous);
                result
            } else {
                let mut result = flight.result.lock().unwrap_or_else(|p| p.into_inner());
                while result.is_none() {
                    result = flight
                        .completed
                        .wait(result)
                        .unwrap_or_else(|p| p.into_inner());
                }
                result.as_ref().unwrap().clone()
            };
            let current = self.entries.lock().unwrap_or_else(|p| p.into_inner())[key].generation;
            if current != generation {
                force = false;
                continue;
            }
            return result.map(|value| (*value).clone());
        }
    }
}

/// 完整 Git 状态缓存；详情与提交审查使用。
pub struct StatusCache {
    inner: SharedCache<GitStatus>,
}

impl StatusCache {
    pub fn new(ttl: Duration) -> Self {
        Self {
            inner: SharedCache::new(ttl),
        }
    }

    pub fn invalidate(&self, key: &WorktreeKey) {
        self.inner.invalidate(key);
    }

    pub fn read(
        &self,
        key: &WorktreeKey,
        path: &str,
        force: bool,
        load: impl FnMut() -> Result<GitStatus, GitError>,
    ) -> Result<GitStatus, GitError> {
        self.inner.read(key, force, load).map(|mut status| {
            if status.dock != path {
                path.clone_into(&mut status.dock);
            }
            status
        })
    }
}

/// 首页摘要缓存；不保存审查标识与提交流程原因。
pub struct SummaryCache {
    inner: SharedCache<GitSummary>,
}

impl SummaryCache {
    pub fn new(ttl: Duration) -> Self {
        Self {
            inner: SharedCache::new(ttl),
        }
    }

    pub fn invalidate(&self, key: &WorktreeKey) {
        self.inner.invalidate(key);
    }

    pub fn read(
        &self,
        key: &WorktreeKey,
        force: bool,
        load: impl FnMut() -> Result<GitSummary, GitError>,
    ) -> Result<GitSummary, GitError> {
        self.inner.read(key, force, load)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;

    fn status(branch: &str) -> GitStatus {
        GitStatus {
            dock: "loader registration".to_string(),
            repository: true,
            branch: Some(branch.to_string()),
            head: None,
            detached: false,
            changes: Arc::default(),
            conflict: false,
            pending_count: 0,
            review_token: Some(branch.to_string()),
            blocked_reason: None,
            sync: crate::docks::git::sync::SyncFacts::default(),
        }
    }

    #[test]
    fn completion_ttl_reads_do_not_renew_and_force_bypasses_fresh_value() {
        let cache = StatusCache::new(Duration::from_secs(10));
        let calls = AtomicUsize::new(0);
        let load = || {
            calls.fetch_add(1, Ordering::SeqCst);
            Ok(status("main"))
        };
        assert_eq!(
            cache
                .read(
                    &WorktreeKey::registered("cache-dock"),
                    "cache-dock",
                    false,
                    load
                )
                .unwrap()
                .dock,
            "cache-dock"
        );
        let completed = cache.inner.entries.lock().unwrap()[&WorktreeKey::registered("cache-dock")]
            .value
            .as_ref()
            .unwrap()
            .0;
        cache
            .read(
                &WorktreeKey::registered("cache-dock"),
                "cache-dock",
                false,
                load,
            )
            .unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            cache.inner.entries.lock().unwrap()[&WorktreeKey::registered("cache-dock")]
                .value
                .as_ref()
                .unwrap()
                .0,
            completed
        );
        cache
            .read(
                &WorktreeKey::registered("cache-dock"),
                "cache-dock",
                true,
                load,
            )
            .unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        cache
            .inner
            .entries
            .lock()
            .unwrap()
            .get_mut(&WorktreeKey::registered("cache-dock"))
            .unwrap()
            .value
            .as_mut()
            .unwrap()
            .0 = Instant::now() - Duration::from_secs(11);
        cache
            .read(
                &WorktreeKey::registered("cache-dock"),
                "cache-dock",
                false,
                load,
            )
            .unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn errors_are_not_cached_as_fresh_success() {
        let cache = StatusCache::new(Duration::from_secs(10));
        assert!(
            cache
                .read(
                    &WorktreeKey::registered("error-dock"),
                    "error-dock",
                    false,
                    || Err(GitError::Failed("unavailable".into()))
                )
                .is_err()
        );
        assert_eq!(
            cache
                .read(
                    &WorktreeKey::registered("error-dock"),
                    "error-dock",
                    false,
                    || Ok(status("recovered"))
                )
                .unwrap()
                .branch
                .as_deref(),
            Some("recovered")
        );
    }

    #[test]
    fn invalidation_rejects_inflight_results_and_uses_replacement() {
        let cache = Arc::new(StatusCache::new(Duration::from_secs(10)));
        let (started_tx, started_rx) = mpsc::channel();
        let (finish_tx, finish_rx) = mpsc::channel();
        let worker_cache = Arc::clone(&cache);
        let worker = std::thread::spawn(move || {
            worker_cache
                .read(
                    &WorktreeKey::registered("race-dock"),
                    "race-dock",
                    false,
                    || {
                        started_tx.send(()).unwrap();
                        finish_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                        Ok(status("stale"))
                    },
                )
                .unwrap()
        });
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        cache.invalidate(&WorktreeKey::registered("race-dock"));
        assert_eq!(
            cache
                .read(
                    &WorktreeKey::registered("race-dock"),
                    "race-dock",
                    false,
                    || Ok(status("fresh"))
                )
                .unwrap()
                .branch
                .as_deref(),
            Some("fresh")
        );
        finish_tx.send(()).unwrap();
        assert_eq!(worker.join().unwrap().branch.as_deref(), Some("fresh"));
    }

    #[test]
    fn concurrent_failure_is_shared_but_the_next_read_retries() {
        let cache = Arc::new(StatusCache::new(Duration::from_secs(10)));
        let (started_tx, started_rx) = mpsc::channel();
        let (finish_tx, finish_rx) = mpsc::channel();
        let owner_cache = Arc::clone(&cache);
        let owner = std::thread::spawn(move || {
            owner_cache.read(
                &WorktreeKey::registered("failure-flight"),
                "failure-flight",
                false,
                || {
                    started_tx.send(()).unwrap();
                    finish_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                    Err(GitError::Failed("shared failure".into()))
                },
            )
        });
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let follower_cache = Arc::clone(&cache);
        let follower = std::thread::spawn(move || {
            follower_cache.read(
                &WorktreeKey::registered("failure-flight"),
                "failure-flight",
                true,
                || panic!("failure must also be shared"),
            )
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            assert!(Instant::now() < deadline, "follower did not join");
            let joined = {
                let entries = cache.inner.entries.lock().unwrap();
                Arc::strong_count(
                    entries[&WorktreeKey::registered("failure-flight")]
                        .flight
                        .as_ref()
                        .unwrap(),
                ) >= 3
            };
            if joined {
                break;
            }
            std::thread::yield_now();
        }
        finish_tx.send(()).unwrap();
        assert_eq!(
            owner.join().unwrap().unwrap_err().message(),
            "shared failure"
        );
        assert_eq!(
            follower.join().unwrap().unwrap_err().message(),
            "shared failure"
        );
        assert_eq!(
            cache
                .read(
                    &WorktreeKey::registered("failure-flight"),
                    "failure-flight",
                    false,
                    || Ok(status("retry"))
                )
                .unwrap()
                .branch
                .as_deref(),
            Some("retry")
        );
    }

    #[test]
    fn forced_and_ordinary_overlapping_reads_share_a_single_flight() {
        let cache = Arc::new(StatusCache::new(Duration::from_secs(10)));
        let (started_tx, started_rx) = mpsc::channel();
        let (finish_tx, finish_rx) = mpsc::channel();
        let owner_cache = Arc::clone(&cache);
        let owner = std::thread::spawn(move || {
            owner_cache
                .read(
                    &WorktreeKey::registered("flight-dock"),
                    "flight-dock",
                    true,
                    || {
                        started_tx.send(()).unwrap();
                        finish_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                        Ok(status("shared"))
                    },
                )
                .unwrap()
        });
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let follower_cache = Arc::clone(&cache);
        let follower = std::thread::spawn(move || {
            follower_cache
                .read(
                    &WorktreeKey::registered("flight-dock"),
                    "flight-dock",
                    true,
                    || panic!("overlapping force must share the flight"),
                )
                .unwrap()
        });
        let ordinary_cache = Arc::clone(&cache);
        let ordinary = std::thread::spawn(move || {
            ordinary_cache
                .read(
                    &WorktreeKey::registered("flight-dock"),
                    "flight-dock",
                    false,
                    || panic!("ordinary reads must share the flight"),
                )
                .unwrap()
        });
        // The flight itself is reference counted; wait for both followers, not for a timing guess.
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            assert!(
                Instant::now() < deadline,
                "followers did not join the existing flight"
            );
            let joined = {
                let entries = cache.inner.entries.lock().unwrap();
                Arc::strong_count(
                    entries[&WorktreeKey::registered("flight-dock")]
                        .flight
                        .as_ref()
                        .unwrap(),
                ) >= 4
            };
            if joined {
                break;
            }
            std::thread::yield_now();
        }
        finish_tx.send(()).unwrap();
        assert_eq!(owner.join().unwrap().branch.as_deref(), Some("shared"));
        assert_eq!(follower.join().unwrap().branch.as_deref(), Some("shared"));
        assert_eq!(ordinary.join().unwrap().branch.as_deref(), Some("shared"));
    }

    #[test]
    fn summary_cache_caches_and_invalidates() {
        let cache = SummaryCache::new(Duration::from_secs(10));
        let calls = AtomicUsize::new(0);
        let load = || {
            calls.fetch_add(1, Ordering::SeqCst);
            Ok(GitSummary {
                repository: true,
                linked_worktree: false,
                branch: Some("main".to_string()),
                detached: false,
                pending_count: 0,
                conflict: false,
                sync: Default::default(),
            })
        };
        assert_eq!(
            cache
                .read(&WorktreeKey::registered("summary-dock"), false, load)
                .unwrap()
                .branch
                .as_deref(),
            Some("main")
        );
        cache
            .read(&WorktreeKey::registered("summary-dock"), false, load)
            .unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        cache.invalidate(&WorktreeKey::registered("summary-dock"));
        cache
            .read(&WorktreeKey::registered("summary-dock"), false, load)
            .unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }
}
