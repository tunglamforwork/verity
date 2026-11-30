//! Events the backend emits, and their payloads.
//!
//! Mirrored in `src/lib/types.ts` and checked against `contract/events.json`.

use serde::Serialize;
use tauri::{AppHandle, Emitter};
use uuid::Uuid;
use verity_application::VerificationEvents;
use verity_domain::{
    AgentSession, CheckStatus, RunStatus, SessionStatus, VerificationCheck, VerificationRun,
};
use verity_filesystem::ChangeSummary;
use verity_verification::{LogChunk, Stream};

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

// ---------------------------------------------------------------------------
// Verification
// ---------------------------------------------------------------------------

pub const VERIFICATION_STARTED: &str = "verification:started";
pub const VERIFICATION_PROGRESS: &str = "verification:progress";
pub const VERIFICATION_CHECK_STARTED: &str = "verification:check_started";
pub const VERIFICATION_CHECK_COMPLETED: &str = "verification:check_completed";
/// Batched: at most one event per flush (every 100 ms, or sooner for a
/// full 64 KiB batch), and each check streams at most 2 MiB live.
pub const VERIFICATION_LOG: &str = "verification:log";
pub const VERIFICATION_COMPLETED: &str = "verification:completed";
pub const VERIFICATION_FAILED: &str = "verification:failed";

#[cfg(test)]
pub const VERIFICATION_EVENTS: [&str; 7] = [
    VERIFICATION_STARTED,
    VERIFICATION_PROGRESS,
    VERIFICATION_CHECK_STARTED,
    VERIFICATION_CHECK_COMPLETED,
    VERIFICATION_LOG,
    VERIFICATION_COMPLETED,
    VERIFICATION_FAILED,
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerificationStartedEvent {
    pub verification_run_id: Uuid,
    pub task_id: Uuid,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerificationProgressEvent {
    pub verification_run_id: Uuid,
    pub current_step: String,
    pub completed_steps: usize,
    pub total_steps: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckStartedEvent {
    pub verification_run_id: Uuid,
    pub check_id: Uuid,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckCompletedEvent {
    pub verification_run_id: Uuid,
    pub check_id: Uuid,
    pub name: String,
    pub status: CheckStatus,
    pub exit_code: Option<i32>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamDto {
    Stdout,
    Stderr,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogChunkDto {
    pub check_id: Uuid,
    pub stream: StreamDto,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerificationLogEvent {
    pub verification_run_id: Uuid,
    /// In arrival order; consecutive output of one check and stream is
    /// merged.
    pub chunks: Vec<LogChunkDto>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerificationCompletedEvent {
    pub verification_run_id: Uuid,
    pub task_id: Uuid,
    /// `completed` or `cancelled`.
    pub status: RunStatus,
    pub passed: usize,
    pub failed: usize,
    pub timed_out: usize,
    pub skipped: usize,
    pub cancelled: usize,
}

impl VerificationCompletedEvent {
    pub fn new(run: &VerificationRun) -> Self {
        Self {
            verification_run_id: run.id,
            task_id: run.task_id,
            status: run.status,
            passed: run.count(CheckStatus::Passed),
            failed: run.count(CheckStatus::Failed),
            timed_out: run.count(CheckStatus::TimedOut),
            skipped: run.count(CheckStatus::Skipped),
            cancelled: run.count(CheckStatus::Cancelled),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerificationFailedEvent {
    pub verification_run_id: Uuid,
    pub task_id: Uuid,
    pub error: String,
}

/// Sends a run's progress to the webview as `verification:*` events.
pub struct TauriVerificationEvents {
    app: AppHandle,
}

impl TauriVerificationEvents {
    pub fn new(app: AppHandle) -> Self {
        Self { app }
    }

    fn emit<T: Serialize + Clone>(&self, name: &str, payload: T) {
        if let Err(err) = self.app.emit(name, payload) {
            tracing::warn!(%err, event = name, "could not emit verification event");
        }
    }
}

impl VerificationEvents for TauriVerificationEvents {
    fn started(&self, run: &VerificationRun) {
        self.emit(
            VERIFICATION_STARTED,
            VerificationStartedEvent {
                verification_run_id: run.id,
                task_id: run.task_id,
            },
        );
    }

    fn progress(&self, run_id: Uuid, step: &str, completed: usize, total: usize) {
        self.emit(
            VERIFICATION_PROGRESS,
            VerificationProgressEvent {
                verification_run_id: run_id,
                current_step: step.to_owned(),
                completed_steps: completed,
                total_steps: total,
            },
        );
    }

    fn check_started(&self, run_id: Uuid, check: &VerificationCheck) {
        self.emit(
            VERIFICATION_CHECK_STARTED,
            CheckStartedEvent {
                verification_run_id: run_id,
                check_id: check.id,
                name: check.name.clone(),
            },
        );
    }

    fn check_completed(&self, run_id: Uuid, check: &VerificationCheck) {
        self.emit(
            VERIFICATION_CHECK_COMPLETED,
            CheckCompletedEvent {
                verification_run_id: run_id,
                check_id: check.id,
                name: check.name.clone(),
                status: check.status,
                exit_code: check.exit_code,
                message: check.message.clone(),
            },
        );
    }

    fn log(&self, run_id: Uuid, chunks: Vec<LogChunk>) {
        let chunks = chunks
            .into_iter()
            .map(|c| LogChunkDto {
                check_id: c.check_id,
                stream: match c.stream {
                    Stream::Stdout => StreamDto::Stdout,
                    Stream::Stderr => StreamDto::Stderr,
                },
                text: c.text,
            })
            .collect();
        self.emit(
            VERIFICATION_LOG,
            VerificationLogEvent {
                verification_run_id: run_id,
                chunks,
            },
        );
    }

    fn completed(&self, run: &VerificationRun) {
        self.emit(VERIFICATION_COMPLETED, VerificationCompletedEvent::new(run));
    }

    fn failed(&self, run: &VerificationRun, error: &str) {
        self.emit(
            VERIFICATION_FAILED,
            VerificationFailedEvent {
                verification_run_id: run.id,
                task_id: run.task_id,
                error: error.to_owned(),
            },
        );
    }
}
