use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher as _};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep_until};
use tokio_util::sync::CancellationToken;

use crate::filter::PathFilter;
use crate::{FsError, FsResult};

/// Events buffered between the OS watcher thread and the debounce task.
/// When full, further events are dropped and the next summary is marked
/// truncated, so a storm (a dependency install) cannot grow memory.
const CHANNEL_CAPACITY: usize = 4_096;

/// Timing and size limits for a watcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WatchOptions {
    /// Report once no event has arrived for this long.
    pub quiet: Duration,
    /// Report at the latest this long after the first event of a burst,
    /// even if events keep coming.
    pub max_delay: Duration,
    /// At most this many paths per summary; the rest are only counted.
    pub max_paths: usize,
}

impl Default for WatchOptions {
    fn default() -> Self {
        Self {
            quiet: Duration::from_millis(400),
            max_delay: Duration::from_secs(2),
            max_paths: 200,
        }
    }
}

/// What changed under a watched root during one burst of activity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeSummary {
    /// The watched root, as it was passed to [`Watcher::start`].
    pub root: PathBuf,
    /// Changed paths relative to the root, `/`-separated, sorted, at most
    /// [`WatchOptions::max_paths`] of them.
    pub paths: Vec<String>,
    /// Distinct changed paths seen, including those left out of `paths`.
    pub total: usize,
    /// Some changes are not listed: more than `max_paths`, or events were
    /// dropped (buffer full, or the OS reported an overflow).
    pub truncated: bool,
}

/// Watches one directory tree until stopped or dropped.
///
/// Dropping a `Watcher` stops OS notifications at once; [`Watcher::stop`]
/// also waits for the debounce task to finish, so no summary is delivered
/// after it returns.
pub struct Watcher {
    root: PathBuf,
    cancel: CancellationToken,
    task: Option<JoinHandle<()>>,
    // Dropping it ends OS notifications.
    _os: RecommendedWatcher,
}

impl std::fmt::Debug for Watcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Watcher").field("root", &self.root).finish()
    }
}

impl Watcher {
    /// Start watching `root` recursively. `on_change` is called from a Tokio
    /// task with each summary. Must be called inside a Tokio runtime.
    pub fn start(
        root: &Path,
        options: WatchOptions,
        on_change: impl Fn(ChangeSummary) + Send + Sync + 'static,
    ) -> FsResult<Self> {
        if !root.is_dir() {
            return Err(FsError::NotADirectory(root.to_path_buf()));
        }
        let (tx, rx) = mpsc::channel::<Vec<PathBuf>>(CHANNEL_CAPACITY);
        let dropped = Arc::new(AtomicBool::new(false));

        let dropped_in_handler = dropped.clone();
        let mut os = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            let event = match res {
                Ok(e) => e,
                Err(_) => {
                    dropped_in_handler.store(true, Ordering::Relaxed);
                    return;
                }
            };
            if event.need_rescan() {
                dropped_in_handler.store(true, Ordering::Relaxed);
            }
            if matches!(event.kind, EventKind::Access(_)) || event.paths.is_empty() {
                return;
            }
            if tx.try_send(event.paths).is_err() {
                dropped_in_handler.store(true, Ordering::Relaxed);
            }
        })
        .map_err(|source| FsError::Watch {
            path: root.to_path_buf(),
            source,
        })?;
        os.watch(root, RecursiveMode::Recursive)
            .map_err(|source| FsError::Watch {
                path: root.to_path_buf(),
                source,
            })?;

        let cancel = CancellationToken::new();
        let task = tokio::spawn(debounce(
            root.to_path_buf(),
            options,
            rx,
            dropped,
            cancel.clone(),
            on_change,
        ));
        Ok(Self {
            root: root.to_path_buf(),
            cancel,
            task: Some(task),
            _os: os,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Stop watching and wait until no further summary can be delivered.
    /// Changes still waiting for their quiet period are discarded.
    pub async fn stop(mut self) {
        self.cancel.cancel();
        if let Some(task) = self.task.take() {
            let _ = task.await;
        }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

async fn debounce(
    root: PathBuf,
    options: WatchOptions,
    mut rx: mpsc::Receiver<Vec<PathBuf>>,
    dropped: Arc<AtomicBool>,
    cancel: CancellationToken,
    on_change: impl Fn(ChangeSummary),
) {
    let gitignore = root.join(".gitignore");
    let mut filter = PathFilter::new(&root);
    loop {
        // Wait for the first event of a burst.
        let first = tokio::select! {
            _ = cancel.cancelled() => return,
            batch = rx.recv() => match batch {
                Some(batch) => batch,
                None => return,
            },
        };
        let mut pending = Vec::new();
        pending.extend(first);
        let deadline = Instant::now() + options.max_delay;
        loop {
            let wake = (Instant::now() + options.quiet).min(deadline);
            tokio::select! {
                _ = cancel.cancelled() => return,
                _ = sleep_until(wake) => break,
                batch = rx.recv() => match batch {
                    Some(batch) => pending.extend(batch),
                    None => break,
                },
            }
            if Instant::now() >= deadline {
                break;
            }
        }

        // Pick up edits to the ignore rules before filtering this burst.
        if pending.iter().any(|p| p == &gitignore) {
            filter = PathFilter::new(&root);
        }
        let truncated_by_drop = dropped.swap(false, Ordering::Relaxed);
        if let Some(summary) = summarize(&root, &filter, pending, truncated_by_drop, &options) {
            on_change(summary);
        }
    }
}

/// Filter, deduplicate and cap one burst. `None` when nothing is left and no
/// events were dropped.
fn summarize(
    root: &Path,
    filter: &PathFilter,
    paths: Vec<PathBuf>,
    dropped: bool,
    options: &WatchOptions,
) -> Option<ChangeSummary> {
    let changed: BTreeSet<String> = paths
        .iter()
        .filter_map(|p| {
            let rel = p.strip_prefix(root).ok()?;
            if filter.is_ignored(rel, p.is_dir()) {
                return None;
            }
            // `/`-separated, like Git paths. Non-UTF-8 names are rare enough
            // on Windows to show lossily in a hint.
            Some(
                rel.components()
                    .map(|c| c.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/"),
            )
        })
        .collect();
    if changed.is_empty() && !dropped {
        return None;
    }
    let total = changed.len();
    Some(ChangeSummary {
        root: root.to_path_buf(),
        paths: changed.into_iter().take(options.max_paths).collect(),
        total,
        truncated: dropped || total > options.max_paths,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(max_paths: usize) -> WatchOptions {
        WatchOptions {
            max_paths,
            ..WatchOptions::default()
        }
    }

    #[test]
    fn summarize_filters_dedupes_sorts_and_caps() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let filter = PathFilter::new(root);
        let paths = vec![
            root.join("b.txt"),
            root.join("src").join("a.rs"),
            root.join("b.txt"),
            root.join("node_modules").join("x.js"),
            PathBuf::from("elsewhere/outside.txt"),
            root.join("c ü.txt"),
        ];

        let s = summarize(root, &filter, paths.clone(), false, &opts(10)).unwrap();
        assert_eq!(s.paths, ["b.txt", "c ü.txt", "src/a.rs"]);
        assert_eq!(s.total, 3);
        assert!(!s.truncated);

        let capped = summarize(root, &filter, paths, false, &opts(2)).unwrap();
        assert_eq!(capped.paths.len(), 2);
        assert_eq!(capped.total, 3);
        assert!(capped.truncated);
    }

    #[test]
    fn only_ignored_paths_produce_nothing_unless_events_were_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let filter = PathFilter::new(dir.path());
        let noise = vec![dir.path().join(".git").join("index")];
        assert_eq!(
            summarize(dir.path(), &filter, noise.clone(), false, &opts(10)),
            None
        );
        let s = summarize(dir.path(), &filter, noise, true, &opts(10)).unwrap();
        assert!(s.paths.is_empty() && s.truncated);
    }
}
