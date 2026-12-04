use thiserror::Error;
use uuid::Uuid;

use crate::evidence::EvidenceKind;
use crate::profile::CheckKind;
use crate::run::{CheckStatus, RunStatus};
use crate::session::SessionStatus;
use crate::task::TaskStatus;

pub type DomainResult<T> = Result<T, DomainError>;

/// Violations of domain rules. Infrastructure failures live in their own crates.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DomainError {
    #[error("project name must not be empty")]
    EmptyProjectName,

    #[error("project name must be at most {max} characters")]
    ProjectNameTooLong { max: usize },

    #[error("project root path must be absolute: {0}")]
    RootPathNotAbsolute(String),

    #[error("project root path must not contain `..` segments: {0}")]
    RootPathTraversal(String),

    #[error("task title must not be empty")]
    EmptyTaskTitle,

    #[error("task title must be at most {max} characters")]
    TaskTitleTooLong { max: usize },

    #[error("task description must be at most {max} characters")]
    TaskDescriptionTooLong { max: usize },

    #[error("acceptance criterion must not be empty")]
    EmptyCriterionDescription,

    #[error("acceptance criterion must be at most {max} characters")]
    CriterionDescriptionTooLong { max: usize },

    #[error("a task can have at most {max} acceptance criteria")]
    TooManyCriteria { max: usize },

    #[error("acceptance criterion {0} does not belong to this task")]
    CriterionNotFound(Uuid),

    #[error("a task needs at least one acceptance criterion to be active")]
    NoCriteria,

    #[error("a {0} task can no longer be edited")]
    TaskNotEditable(TaskStatus),

    #[error("cannot move a task from {from} to {to}")]
    InvalidTaskTransition { from: TaskStatus, to: TaskStatus },

    #[error("not a full Git object id: {0:?}")]
    InvalidObjectId(String),

    #[error("the task has no baseline commit, so there is nothing to compare against")]
    NoBaseline,

    #[error("invalid changed file: {0}")]
    InvalidChangedFile(String),

    #[error("agent sessions can only be added to an active task, not a {0} one")]
    TaskNotActive(TaskStatus),

    #[error("session working directory must be absolute: {0}")]
    WorkingDirectoryNotAbsolute(String),

    #[error("session working directory must not contain `..` segments: {0}")]
    WorkingDirectoryTraversal(String),

    #[error("agent session id must be at most {max} characters")]
    ExternalSessionIdTooLong { max: usize },

    #[error("cannot move an agent session from {from} to {to}")]
    InvalidSessionTransition {
        from: SessionStatus,
        to: SessionStatus,
    },

    #[error("agent session {session} does not belong to task {task}")]
    SessionNotInTask { session: Uuid, task: Uuid },

    #[error("worktree path must be absolute: {0}")]
    WorktreePathNotAbsolute(String),

    #[error("worktree path must not contain `..` segments: {0}")]
    WorktreePathTraversal(String),

    #[error("worktree branch must not be empty")]
    EmptyWorktreeBranch,

    #[error("profile name must not be empty")]
    EmptyProfileName,

    #[error("profile name must be at most {max} characters")]
    ProfileNameTooLong { max: usize },

    #[error("a profile can have at most {max} commands")]
    TooManyCommands { max: usize },

    #[error("command name must not be empty")]
    EmptyCommandName,

    #[error("command name must be at most {max} characters")]
    CommandNameTooLong { max: usize },

    #[error("{0} checks are built in and cannot be a profile command")]
    BuiltinCheckKind(CheckKind),

    #[error("command program must not be empty")]
    EmptyProgram,

    #[error(
        "invalid program {0:?}: use a name on PATH, an absolute path, or a relative path that stays inside the checkout"
    )]
    InvalidProgram(String),

    #[error("a command can have at most {max} arguments")]
    TooManyArguments { max: usize },

    #[error("argument {index} is too long or contains a line break or control character")]
    InvalidArgument { index: usize },

    #[error(
        "invalid working directory {0:?}: use a relative path inside the checkout, without `..`"
    )]
    InvalidWorkingDirectory(String),

    #[error("timeout must be between {min} and {max} seconds")]
    InvalidTimeout { min: u32, max: u32 },

    #[error("command {0} does not belong to this profile")]
    CommandNotFound(Uuid),

    #[error("command {0} changed since it was shown; review it again before approving")]
    ApprovalOutdated(Uuid),

    #[error("only an active or completed task can be verified, not a {0} one")]
    TaskNotVerifiable(TaskStatus),

    #[error("cannot move a verification run from {from} to {to}")]
    InvalidRunTransition { from: RunStatus, to: RunStatus },

    #[error("cannot move a verification check from {from} to {to}")]
    InvalidCheckTransition { from: CheckStatus, to: CheckStatus },

    #[error(
        "invalid evidence path {0:?}: it must be a plain relative path inside the evidence folder"
    )]
    InvalidEvidencePath(String),

    #[error("not a lowercase hexadecimal SHA-256: {0:?}")]
    InvalidSha256(String),

    #[error("{0} evidence cannot come from that source")]
    EvidenceSourceMismatch(EvidenceKind),

    #[error("{0} is not a built-in check; map a profile command instead")]
    NotABuiltinCheck(CheckKind),

    #[error("a criterion can be supported by at most {max} checks")]
    TooManyCheckTargets { max: usize },

    #[error("a {0} run cannot be reviewed yet; wait for it to finish")]
    RunNotFinished(RunStatus),

    #[error("a review needs a note saying what was checked")]
    EmptyReviewNote,

    #[error("a review note must be at most {max} characters")]
    ReviewNoteTooLong { max: usize },
}
