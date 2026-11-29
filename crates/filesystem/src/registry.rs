use std::collections::HashMap;
use std::hash::Hash;
use std::path::Path;
use std::sync::Mutex;

use crate::FsResult;
use crate::watcher::{ChangeSummary, WatchOptions, Watcher};

/// The app's running watchers, keyed by whatever identifies a watched tree
/// (for example a project id plus a root).
///
/// Every watcher is stopped through here, so removal of a project or app
/// exit can stop exactly the right ones and wait for them.
pub struct WatcherRegistry<K> {
    options: WatchOptions,
    watchers: Mutex<HashMap<K, Watcher>>,
}

impl<K> std::fmt::Debug for WatcherRegistry<K> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WatcherRegistry").finish_non_exhaustive()
    }
}

impl<K: Eq + Hash + Clone> WatcherRegistry<K> {
    pub fn new(options: WatchOptions) -> Self {
        Self {
            options,
            watchers: Mutex::new(HashMap::new()),
        }
    }

    /// Watch `root` under `key`, replacing (and stopping) any watcher already
    /// registered under it. Must be called inside a Tokio runtime.
    pub async fn start(
        &self,
        key: K,
        root: &Path,
        on_change: impl Fn(ChangeSummary) + Send + Sync + 'static,
    ) -> FsResult<()> {
        let watcher = Watcher::start(root, self.options, on_change)?;
        let previous = self.lock().insert(key, watcher);
        if let Some(previous) = previous {
            previous.stop().await;
        }
        Ok(())
    }

    /// Stop the watcher under `key`. Returns whether there was one.
    pub async fn stop(&self, key: &K) -> bool {
        let watcher = self.lock().remove(key);
        match watcher {
            Some(w) => {
                w.stop().await;
                true
            }
            None => false,
        }
    }

    /// Stop every watcher whose key matches. Returns how many stopped.
    pub async fn stop_where(&self, matches: impl Fn(&K) -> bool) -> usize {
        let stopped: Vec<Watcher> = {
            let mut map = self.lock();
            let keys: Vec<K> = map.keys().filter(|k| matches(k)).cloned().collect();
            keys.iter().filter_map(|k| map.remove(k)).collect()
        };
        let count = stopped.len();
        for w in stopped {
            w.stop().await;
        }
        count
    }

    /// Stop everything, for app exit.
    pub async fn stop_all(&self) -> usize {
        self.stop_where(|_| true).await
    }

    pub fn is_watching(&self, key: &K) -> bool {
        self.lock().contains_key(key)
    }

    pub fn len(&self) -> usize {
        self.lock().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<K, Watcher>> {
        // A panic while holding the lock cannot leave the map inconsistent
        // (every operation is a single insert or remove), so keep going.
        self.watchers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}
