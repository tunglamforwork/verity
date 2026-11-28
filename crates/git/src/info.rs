use std::path::PathBuf;

/// A snapshot of a repository's identity and state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoInfo {
    /// Top level of the work tree, with platform-native separators.
    pub root: PathBuf,
    /// Checked-out branch, or `None` when HEAD is detached.
    pub current_branch: Option<String>,
    /// Best guess at the project's default branch: the remote's HEAD, else a
    /// local `main` or `master`, else the current branch.
    pub default_branch: Option<String>,
    /// Full commit id of HEAD, or `None` in a repository with no commits yet.
    pub head_commit: Option<String>,
    /// True when there are staged, unstaged or untracked (non-ignored) changes.
    pub is_dirty: bool,
}
