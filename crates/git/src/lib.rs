//! Git status, diffs, commits, branches and worktree lifecycle (Git CLI).
//!
//! Operations go through the [`GitInspector`] trait so the Git CLI
//! implementation ([`GitCli`]) can be replaced later (for example by `git2`).

mod cli;
mod error;
mod info;

use std::future::Future;
use std::path::Path;

pub use cli::GitCli;
pub use error::{GitError, GitResult};
pub use info::RepoInfo;

/// Read-only inspection of a local Git repository.
pub trait GitInspector: Send + Sync {
    /// The version string reported by Git (for example `2.56.1.windows.1`).
    /// Fails with [`GitError::NotInstalled`] when Git is not available.
    fn version(&self) -> impl Future<Output = GitResult<String>> + Send;

    /// Inspect the repository containing `path`.
    ///
    /// `path` may be the repository root or any directory inside its work tree.
    /// Fails with [`GitError::NotARepository`] when it is not inside one.
    fn inspect(&self, path: &Path) -> impl Future<Output = GitResult<RepoInfo>> + Send;
}
