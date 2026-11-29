//! Events the backend emits, and their payloads.
//!
//! Mirrored in `src/lib/types.ts` and checked against `contract/events.json`.

use serde::Serialize;
use tauri::{AppHandle, Emitter};
use uuid::Uuid;
use verity_domain::{AgentSession, SessionStatus};
use verity_filesystem::ChangeSummary;

/// Emitted after a burst of file changes under a watched tree.
pub const CHANGES_DETECTED: &str = "project:changes_detected";

/// Emitted when a session starts, stops, or its agent process exits.
pub const SESSION_UPDATED: &str = "agent:session_updated";

#[cfg(test)]
pub const EVENTS: [&str; 2] = [CHANGES_DETECTED, SESSION_UPDATED];

/// Payload of `project:changes_detected`. A hint to refresh views, never
/// evidence: change sets come from Git.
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

/// Payload of `agent:session_updated`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionUpdatedEvent {
    pub session_id: Uuid,
    pub task_id: Uuid,
    pub status: SessionStatus,
}

pub fn session_updated(app: &AppHandle, session: &AgentSession) {
    let event = SessionUpdatedEvent {
        session_id: session.id,
        task_id: session.task_id,
        status: session.status,
    };
    if let Err(err) = app.emit(SESSION_UPDATED, event) {
        tracing::warn!(%err, "could not emit session event");
    }
}
