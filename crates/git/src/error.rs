use std::path::PathBuf;
use std::time::Duration;

use thiserror::Error;

pub type GitResult<T> = Result<T, GitError>;

#[derive(Debug, Error)]
pub enum GitError {
    #[error("Git is not installed or not on PATH")]
    NotInstalled,

    #[error("path does not exist or is not a directory: {}", .0.display())]
    PathNotFound(PathBuf),

    #[error("not a Git repository: {}", .0.display())]
    NotARepository(PathBuf),

    /// Ids are checked before they reach the command line, so a stored value
    /// can never be read by Git as an option or a revision expression.
    #[error("not a full Git object id: {0:?}")]
    InvalidObjectId(String),

    /// Checked before it reaches the command line, like object ids.
    #[error("not an acceptable branch name: {0:?}")]
    InvalidBranchName(String),

    #[error("a file or folder already exists at {}", .0.display())]
    WorktreePathExists(PathBuf),

    #[error("no linked worktree at {}", .0.display())]
    WorktreeNotFound(PathBuf),

    /// Removing it would lose work; pass `force` to remove it anyway.
    #[error("the worktree at {} has uncommitted or untracked changes", .0.display())]
    WorktreeDirty(PathBuf),

    #[error("`git {command}` timed out after {timeout:?}")]
    Timeout { command: String, timeout: Duration },

    #[error("`git {command}` failed (exit code {code:?}): {stderr}")]
    CommandFailed {
        command: String,
        code: Option<i32>,
        stderr: String,
    },

    #[error("unexpected output from `git {command}`: {detail}")]
    InvalidOutput { command: String, detail: String },

    #[error("failed to run Git: {0}")]
    Io(#[from] std::io::Error),
}
