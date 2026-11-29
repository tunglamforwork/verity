use std::path::PathBuf;

use thiserror::Error;
use uuid::Uuid;
use verity_domain::DomainError;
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

    #[error("task {0} already has a worktree")]
    WorktreeExists(Uuid),

    #[error("task {0} has no worktree")]
    WorktreeNotFound(Uuid),

    /// A directory that is not inside the task's registered repository.
    #[error("not inside the task's project repository or its worktree: {}", .0.display())]
    OutsideProject(PathBuf),

    #[error(transparent)]
    Domain(#[from] DomainError),

    #[error(transparent)]
    Git(#[from] GitError),

    #[error(transparent)]
    Storage(#[from] StorageError),
}
