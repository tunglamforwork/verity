use thiserror::Error;
use uuid::Uuid;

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
}
