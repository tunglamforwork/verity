use std::path::PathBuf;

use thiserror::Error;
use uuid::Uuid;
use verity_domain::{AgentType, DomainError};
use verity_git::GitError;
use verity_storage::StorageError;

pub type ApplicationResult<T> = Result<T, ApplicationError>;

#[derive(Debug, Error)]
pub enum ApplicationError {
    #[error("project not found: {0}")]
    ProjectNotFound(Uuid),

    #[error("task not found: {0}")]
    TaskNotFound(Uuid),

    #[error("agent session not found: {0}")]
    SessionNotFound(Uuid),

    #[error("change set not found: {0}")]
    ChangeSetNotFound(Uuid),

    #[error("verification profile not found: {0}")]
    ProfileNotFound(Uuid),

    #[error("verification run not found: {0}")]
    RunNotFound(Uuid),

    #[error("the task already has a verification run in progress ({0})")]
    RunInProgress(Uuid),

    #[error("verification run {0} has already finished")]
    RunFinished(Uuid),

    /// Profile commands that were never approved, or changed since.
    #[error("{} command(s) of this profile need your approval before they can run", commands.len())]
    ApprovalRequired {
        profile_id: Uuid,
        commands: Vec<Uuid>,
    },

    #[error(
        "Verity is running as administrator. Checks never run elevated:          restart Verity without \"Run as administrator\""
    )]
    Elevated,

    #[error(transparent)]
    Path(#[from] verity_verification::PathError),

    /// A criterion was mapped to a command that is in no verification
    /// profile of the task's project.
    #[error("command {0} is not part of any verification profile of this project")]
    CheckTargetNotFound(Uuid),

    #[error("task {0} already has a worktree")]
    WorktreeExists(Uuid),

    #[error("task {0} has no worktree")]
    WorktreeNotFound(Uuid),

    /// The process was not found by Verity's own scan (it exited, or the
    /// pid never was that agent).
    #[error("no running {} session with process id {pid}", agent_type.as_str())]
    AgentNotDetected { agent_type: AgentType, pid: u32 },

    #[error("that agent process is already linked to session {0}")]
    AlreadyLinked(Uuid),

    /// A directory that is not inside the task's registered repository.
    #[error("not inside the task's project repository or its worktree: {}", .0.display())]
    OutsideProject(PathBuf),

    /// A failure with no domain meaning (a background task panicked).
    #[error("{0}")]
    Internal(String),

    #[error(transparent)]
    Domain(#[from] DomainError),

    #[error(transparent)]
    Git(#[from] GitError),

    #[error(transparent)]
    Storage(#[from] StorageError),

    #[error(transparent)]
    Evidence(#[from] verity_evidence::EvidenceError),
}
