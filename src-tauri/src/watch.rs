//! File watchers for project roots and task worktrees, reported to the UI as
//! `project:changes_detected` events.
//!
//! A change event is a hint that something moved, used to refresh views. It
//! is never evidence: change sets come from Git.

use std::path::{Path, PathBuf};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use uuid::Uuid;
use verity_filesystem::{ChangeSummary, WatchOptions, WatcherRegistry};

use crate::ipc::{Projects, Worktrees};

/// Emitted after a burst of file changes under a watched tree.
pub const CHANGES_DETECTED: &str = "project:changes_detected";

/// Every event name the backend emits. Mirrored in `src/lib/types.ts` and
/// checked against `contract/events.json`.
#[cfg(test)]
pub const EVENTS: [&str; 1] = [CHANGES_DETECTED];

/// One watched tree: a project root, or a worktree of one of its tasks.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WatchKey {
    pub project_id: Uuid,
    pub root: PathBuf,
}

pub type Watchers = WatcherRegistry<WatchKey>;

pub fn registry() -> Watchers {
    WatcherRegistry::new(WatchOptions::default())
}

/// Payload of `project:changes_detected`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangesDetectedEvent {
    pub project_id: Uuid,
    /// The watched folder: the project root or a task worktree.
    pub root: String,
    /// Relative, `/`-separated, sorted; capped, see `truncated`.
    pub paths: Vec<String>,
    /// Distinct changed paths, including any left out of `paths`.
    pub total_changed: usize,
    /// Not every change is listed (too many, or events were dropped).
    pub truncated: bool,
}

impl ChangesDetectedEvent {
    pub fn new(project_id: Uuid, s: ChangeSummary) -> Self {
        Self {
            project_id,
            root: s.root.display().to_string(),
            paths: s.paths,
            total_changed: s.total,
            truncated: s.truncated,
        }
    }
}

/// Start (or restart) watching `root` for `project_id`. A failure is logged,
/// not returned: the app works without live hints.
pub async fn watch(app: &AppHandle, project_id: Uuid, root: &Path) {
    let emitter = app.clone();
    let key = WatchKey {
        project_id,
        root: root.to_path_buf(),
    };
    let started = app
        .state::<Watchers>()
        .start(key, root, move |summary| {
            let event = ChangesDetectedEvent::new(project_id, summary);
            tracing::debug!(root = %event.root, total = event.total_changed, "changes detected");
            if let Err(err) = emitter.emit(CHANGES_DETECTED, event) {
                tracing::warn!(%err, "could not emit change event");
            }
        })
        .await;
    match started {
        Ok(()) => tracing::debug!(root = %root.display(), "watching"),
        Err(err) => tracing::warn!(%err, "file watcher not started"),
    }
}

pub async fn unwatch(app: &AppHandle, project_id: Uuid, root: &Path) {
    let key = WatchKey {
        project_id,
        root: root.to_path_buf(),
    };
    app.state::<Watchers>().stop(&key).await;
}

/// Watch every registered project root and task worktree. Run at startup.
pub async fn watch_all(app: &AppHandle) {
    match app.state::<Projects>().list().await {
        Ok(projects) => {
            for p in projects {
                watch(app, p.id, &p.root_path).await;
            }
        }
        Err(err) => tracing::warn!(%err, "could not list projects to watch"),
    }
    match app.state::<Worktrees>().all().await {
        Ok(worktrees) => {
            for (project_id, wt) in worktrees {
                watch(app, project_id, &wt.path).await;
            }
        }
        Err(err) => tracing::warn!(%err, "could not list worktrees to watch"),
    }
    let watching = app.state::<Watchers>().len();
    tracing::info!(watching, "file watchers started");
}

/// Stop everything on app exit, so no watcher thread outlives the window.
pub fn stop_all_blocking(app: &AppHandle) {
    let stopped = tauri::async_runtime::block_on(app.state::<Watchers>().stop_all());
    tracing::info!(stopped, "file watchers stopped");
}
