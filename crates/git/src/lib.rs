//! Git status, diffs, commits, branches and worktree lifecycle (Git CLI).
//!
//! Operations go through the [`GitInspector`] and [`GitWorktrees`] traits so
//! the Git CLI implementation ([`GitCli`]) can be replaced later (for example
//! by `git2`).

mod changes;
mod cli;
mod error;
mod info;
mod worktree;

use std::future::Future;
use std::path::Path;

pub use changes::{ChangeSnapshot, FileChange, FileChangeKind};
pub use cli::GitCli;
pub use error::{GitError, GitResult};
pub use info::RepoInfo;
pub use worktree::WorktreeInfo;

/// Inspection of a local Git repository.
///
/// Nothing here changes the work tree, the index, refs or config. Only
/// [`GitInspector::snapshot`] writes anything: blob and tree objects into the
/// object database, the same way `git stash` does. Unreferenced objects are
/// removed by Git's normal garbage collection.
pub trait GitInspector: Send + Sync {
    /// The version string reported by Git (for example `2.56.1.windows.1`).
    /// Fails with [`GitError::NotInstalled`] when Git is not available.
    fn version(&self) -> impl Future<Output = GitResult<String>> + Send;

    /// Inspect the repository containing `path`.
    ///
    /// `path` may be the repository root or any directory inside its work tree.
    /// Fails with [`GitError::NotARepository`] when it is not inside one.
    fn inspect(&self, path: &Path) -> impl Future<Output = GitResult<RepoInfo>> + Send;

    /// Record the work tree at `root` and compare it with `base`.
    ///
    /// Includes committed, staged, unstaged and untracked (non-ignored)
    /// changes. Uses a temporary index, so the user's index is never touched.
    /// `base` is a full commit id, or `None` to compare with an empty tree
    /// (a repository with no commits). Anything that is not a full
    /// hexadecimal object id fails with [`GitError::InvalidObjectId`].
    fn snapshot(
        &self,
        root: &Path,
        base: Option<&str>,
    ) -> impl Future<Output = GitResult<ChangeSnapshot>> + Send;

    /// The unified patch from `base` (as in [`GitInspector::snapshot`]) to the
    /// snapshot `tree`. Binary files appear as `Binary files ... differ`.
    fn diff(
        &self,
        root: &Path,
        base: Option<&str>,
        tree: &str,
    ) -> impl Future<Output = GitResult<String>> + Send;
}

/// Linked worktrees of a repository (`git worktree`).
///
/// Unlike [`GitInspector`] these change the repository: they add and remove
/// worktree directories, their administrative files, and branches.
pub trait GitWorktrees: Send + Sync {
    /// Check out `base` (a full commit id) into a new directory `path`, on a
    /// new branch `branch`. `path` must not exist yet. `branch` is checked
    /// against a conservative pattern ([`GitError::InvalidBranchName`]).
    fn worktree_add(
        &self,
        repo: &Path,
        path: &Path,
        branch: &str,
        base: &str,
    ) -> impl Future<Output = GitResult<WorktreeInfo>> + Send;

    /// Every worktree of the repository at `repo`, the main one first.
    fn worktree_list(
        &self,
        repo: &Path,
    ) -> impl Future<Output = GitResult<Vec<WorktreeInfo>>> + Send;

    /// Delete the linked worktree at `path`. Its branch, and any commits on
    /// it, are kept.
    ///
    /// Refuses with [`GitError::WorktreeDirty`] when the worktree has
    /// modified, staged or untracked files, unless `force` is set. Never
    /// removes the main work tree ([`GitError::WorktreeNotFound`]). A
    /// worktree whose directory is already gone is pruned instead.
    fn worktree_remove(
        &self,
        repo: &Path,
        path: &Path,
        force: bool,
    ) -> impl Future<Output = GitResult<()>> + Send;

    /// Drop Git's records of worktrees whose directories no longer exist.
    fn worktree_prune(&self, repo: &Path) -> impl Future<Output = GitResult<()>> + Send;
}

/// Compare two paths the way the filesystem does: case-insensitively on
/// Windows, and ignoring separator style.
pub fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| -> String {
        let s: std::path::PathBuf = p.components().collect();
        let s = s.to_string_lossy().into_owned();
        if cfg!(windows) { s.to_lowercase() } else { s }
    };
    norm(a) == norm(b)
}
