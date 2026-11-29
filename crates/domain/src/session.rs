use std::fmt;
use std::path::{Component, Path, PathBuf};

use chrono::{DateTime, SubsecRound, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{DomainError, DomainResult};
use crate::task::{Task, TaskStatus};

const MAX_EXTERNAL_ID_LEN: usize = 200;

/// The coding agent a session belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentType {
    ClaudeCode,
    OpenCode,
    /// Any other agent, or a session the user associated by hand.
    Other,
}

impl AgentType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude_code",
            Self::OpenCode => "open_code",
            Self::Other => "other",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "claude_code" => Some(Self::ClaudeCode),
            "open_code" => Some(Self::OpenCode),
            "other" => Some(Self::Other),
            _ => None,
        }
    }
}

/// Session lifecycle: `Running`, then exactly one terminal status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    Running,
    Completed,
    Failed,
    /// Ended without a clean stop, for example because the app exited.
    Interrupted,
}

impl SessionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Interrupted => "interrupted",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "running" => Some(Self::Running),
            "completed" => Some(Self::Completed),
            "failed" => Some(Self::Failed),
            "interrupted" => Some(Self::Interrupted),
            _ => None,
        }
    }
}

impl fmt::Display for SessionStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// How sure Verity is that the changes in a session's working directory are
/// the agent's. Shown in the UI so it is never implied to be stronger.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttributionConfidence {
    /// The session works in the task's own worktree, which nobody else
    /// edits. (Still not a sandbox: a person could edit it by hand.)
    High,
    /// The session works in the project's main checkout, where the user and
    /// other tools edit too.
    Low,
}

impl AttributionConfidence {
    /// `High` only for the task's isolated worktree.
    pub fn for_location(in_task_worktree: bool) -> Self {
        if in_task_worktree {
            Self::High
        } else {
            Self::Low
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::High => "high",
            Self::Low => "low",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "high" => Some(Self::High),
            "low" => Some(Self::Low),
            _ => None,
        }
    }
}

/// How a session came to be associated with its task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum SessionOrigin {
    /// Verity found the agent's running process and linked it. `pid` came
    /// from Verity's own process scan, never from the UI, and is used only
    /// to notice when that process exits.
    Detected { pid: u32 },
    /// The user linked a working directory by hand.
    Manual,
}

impl SessionOrigin {
    pub fn kind(self) -> &'static str {
        match self {
            Self::Detected { .. } => "detected",
            Self::Manual => "manual",
        }
    }

    pub fn pid(self) -> Option<u32> {
        match self {
            Self::Detected { pid } => Some(pid),
            Self::Manual => None,
        }
    }

    /// Rebuild from the stored kind and pid; `None` if they disagree.
    pub fn parse(kind: &str, pid: Option<u32>) -> Option<Self> {
        match (kind, pid) {
            ("detected", Some(pid)) => Some(Self::Detected { pid }),
            ("manual", None) => Some(Self::Manual),
            _ => None,
        }
    }
}

/// One stretch of agent work on a task, in one working directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSession {
    pub id: Uuid,
    pub task_id: Uuid,
    pub agent_type: AgentType,
    /// Where the agent works: the project root or a worktree of it. The
    /// application layer checks it belongs to the task's repository.
    pub working_directory: PathBuf,
    /// The agent's own session identifier, when it exposes one.
    pub external_id: Option<String>,
    pub status: SessionStatus,
    pub attribution: AttributionConfidence,
    pub origin: SessionOrigin,
    pub started_at: DateTime<Utc>,
    pub ended_at: Option<DateTime<Utc>>,
}

impl AgentSession {
    /// Open a running, manually linked session with low attribution
    /// confidence. Only an active task can gain a session.
    pub fn start(
        task: &Task,
        agent_type: AgentType,
        working_directory: PathBuf,
        external_id: Option<String>,
    ) -> DomainResult<Self> {
        Self::begin(
            task,
            agent_type,
            working_directory,
            external_id,
            AttributionConfidence::Low,
            SessionOrigin::Manual,
        )
    }

    /// Open a running session with an explicit attribution and origin.
    pub fn begin(
        task: &Task,
        agent_type: AgentType,
        working_directory: PathBuf,
        external_id: Option<String>,
        attribution: AttributionConfidence,
        origin: SessionOrigin,
    ) -> DomainResult<Self> {
        if task.status != TaskStatus::Active {
            return Err(DomainError::TaskNotActive(task.status));
        }
        Self::from_parts(
            Uuid::new_v4(),
            task.id,
            agent_type,
            working_directory,
            external_id,
            SessionStatus::Running,
            attribution,
            origin,
            Utc::now().trunc_subsecs(6),
            None,
        )
    }

    /// Rebuild a session from persisted values, re-checking the invariants.
    #[allow(clippy::too_many_arguments)]
    pub fn from_parts(
        id: Uuid,
        task_id: Uuid,
        agent_type: AgentType,
        working_directory: PathBuf,
        external_id: Option<String>,
        status: SessionStatus,
        attribution: AttributionConfidence,
        origin: SessionOrigin,
        started_at: DateTime<Utc>,
        ended_at: Option<DateTime<Utc>>,
    ) -> DomainResult<Self> {
        validate_working_directory(&working_directory)?;
        let external_id = external_id
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        if external_id
            .as_ref()
            .is_some_and(|s| s.chars().count() > MAX_EXTERNAL_ID_LEN)
        {
            return Err(DomainError::ExternalSessionIdTooLong {
                max: MAX_EXTERNAL_ID_LEN,
            });
        }
        Ok(Self {
            id,
            task_id,
            agent_type,
            working_directory,
            external_id,
            status,
            attribution,
            origin,
            started_at,
            ended_at,
        })
    }

    /// `Running → Completed | Failed | Interrupted`, recording the end time.
    pub fn finish(&mut self, status: SessionStatus) -> DomainResult<()> {
        if self.status != SessionStatus::Running || status == SessionStatus::Running {
            return Err(DomainError::InvalidSessionTransition {
                from: self.status,
                to: status,
            });
        }
        self.status = status;
        // Never before the start, even if the clock moves backwards.
        self.ended_at = Some(Utc::now().trunc_subsecs(6).max(self.started_at));
        Ok(())
    }
}

fn validate_working_directory(path: &Path) -> DomainResult<()> {
    let display = || path.display().to_string();
    if !path.is_absolute() {
        return Err(DomainError::WorkingDirectoryNotAbsolute(display()));
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(DomainError::WorkingDirectoryTraversal(display()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::change_set::Baseline;
    use crate::criterion::{CriterionDraft, VerificationMethod};

    fn dir(name: &str) -> PathBuf {
        if cfg!(windows) {
            format!("C:\\repos\\{name}").into()
        } else {
            format!("/repos/{name}").into()
        }
    }

    fn task() -> Task {
        Task::new(
            Uuid::new_v4(),
            "t",
            "",
            vec![CriterionDraft::new("a", VerificationMethod::Automated)],
        )
        .unwrap()
    }

    fn active_task() -> Task {
        let mut t = task();
        t.start(Baseline::default()).unwrap();
        t
    }

    #[test]
    fn start_opens_a_running_session_for_an_active_task() {
        let t = active_task();
        let s = AgentSession::start(&t, AgentType::ClaudeCode, dir("v"), Some("  abc  ".into()))
            .unwrap();
        assert_eq!(s.task_id, t.id);
        assert_eq!(s.status, SessionStatus::Running);
        assert_eq!(s.external_id.as_deref(), Some("abc"));
        assert!(s.ended_at.is_none());
    }

    #[test]
    fn only_active_tasks_gain_sessions() {
        let mut t = task();
        assert_eq!(
            AgentSession::start(&t, AgentType::Other, dir("v"), None).unwrap_err(),
            DomainError::TaskNotActive(TaskStatus::Draft)
        );
        t.start(Baseline::default()).unwrap();
        t.complete().unwrap();
        assert_eq!(
            AgentSession::start(&t, AgentType::Other, dir("v"), None).unwrap_err(),
            DomainError::TaskNotActive(TaskStatus::Completed)
        );
    }

    #[test]
    fn working_directory_must_be_absolute_without_traversal() {
        let t = active_task();
        assert!(matches!(
            AgentSession::start(&t, AgentType::Other, "relative".into(), None),
            Err(DomainError::WorkingDirectoryNotAbsolute(_))
        ));
        assert!(matches!(
            AgentSession::start(&t, AgentType::Other, dir("v").join("..").join("x"), None),
            Err(DomainError::WorkingDirectoryTraversal(_))
        ));
    }

    #[test]
    fn external_id_is_bounded_and_blank_means_none() {
        let t = active_task();
        assert_eq!(
            AgentSession::start(&t, AgentType::Other, dir("v"), Some("x".repeat(201))).unwrap_err(),
            DomainError::ExternalSessionIdTooLong { max: 200 }
        );
        let s = AgentSession::start(&t, AgentType::Other, dir("v"), Some("   ".into())).unwrap();
        assert_eq!(s.external_id, None);
    }

    #[test]
    fn finish_is_one_way() {
        let t = active_task();
        let mut s = AgentSession::start(&t, AgentType::OpenCode, dir("v"), None).unwrap();
        assert_eq!(
            s.finish(SessionStatus::Running).unwrap_err(),
            DomainError::InvalidSessionTransition {
                from: SessionStatus::Running,
                to: SessionStatus::Running
            }
        );
        s.finish(SessionStatus::Interrupted).unwrap();
        assert_eq!(s.status, SessionStatus::Interrupted);
        assert!(s.ended_at.unwrap() >= s.started_at);
        assert!(matches!(
            s.finish(SessionStatus::Completed),
            Err(DomainError::InvalidSessionTransition { .. })
        ));
    }

    #[test]
    fn manual_start_is_low_confidence_and_begin_keeps_what_it_is_given() {
        let t = active_task();
        let manual = AgentSession::start(&t, AgentType::Other, dir("v"), None).unwrap();
        assert_eq!(manual.attribution, AttributionConfidence::Low);
        assert_eq!(manual.origin, SessionOrigin::Manual);

        let detected = AgentSession::begin(
            &t,
            AgentType::ClaudeCode,
            dir("wt"),
            None,
            AttributionConfidence::for_location(true),
            SessionOrigin::Detected { pid: 42 },
        )
        .unwrap();
        assert_eq!(detected.attribution, AttributionConfidence::High);
        assert_eq!(detected.origin.pid(), Some(42));
        assert_eq!(
            AttributionConfidence::for_location(false),
            AttributionConfidence::Low
        );
    }

    #[test]
    fn origin_round_trips_and_rejects_inconsistent_rows() {
        for o in [SessionOrigin::Manual, SessionOrigin::Detected { pid: 7 }] {
            assert_eq!(SessionOrigin::parse(o.kind(), o.pid()), Some(o));
        }
        assert_eq!(SessionOrigin::parse("detected", None), None);
        assert_eq!(SessionOrigin::parse("manual", Some(1)), None);
        assert_eq!(SessionOrigin::parse("bogus", None), None);
        for a in [AttributionConfidence::High, AttributionConfidence::Low] {
            assert_eq!(AttributionConfidence::parse(a.as_str()), Some(a));
        }
        assert_eq!(AttributionConfidence::parse("medium"), None);
    }

    #[test]
    fn enum_strings_round_trip() {
        for a in [AgentType::ClaudeCode, AgentType::OpenCode, AgentType::Other] {
            assert_eq!(AgentType::parse(a.as_str()), Some(a));
        }
        for s in [
            SessionStatus::Running,
            SessionStatus::Completed,
            SessionStatus::Failed,
            SessionStatus::Interrupted,
        ] {
            assert_eq!(SessionStatus::parse(s.as_str()), Some(s));
        }
        assert_eq!(AgentType::parse("nope"), None);
        assert_eq!(SessionStatus::parse("nope"), None);
    }
}
