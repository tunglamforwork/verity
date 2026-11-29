use thiserror::Error;
use uuid::Uuid;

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
}
