/// How a path differs between the baseline and the snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileChangeKind {
    Added,
    Modified,
    Deleted,
    Renamed,
    Copied,
    /// The kind of entry changed, for example a file became a symlink.
    TypeChanged,
}

/// One changed path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    /// Path relative to the repository root, with `/` separators as Git prints it.
    pub path: String,
    /// The previous path, for renames and copies.
    pub old_path: Option<String>,
    pub kind: FileChangeKind,
    /// Added and removed lines, or `None` for binary files.
    pub additions: Option<u64>,
    pub deletions: Option<u64>,
}

/// The full state of a working tree compared with a baseline commit.
///
/// Covers committed, staged, unstaged and untracked (non-ignored) changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeSnapshot {
    /// The commit compared against, or `None` when the baseline is the empty
    /// repository (no commits yet).
    pub base_commit: Option<String>,
    /// Id of a tree object recording the whole working tree at capture time.
    /// Pass it to [`crate::GitInspector::diff`] to rebuild the patch.
    pub tree: String,
    /// Changed paths, sorted by path.
    pub files: Vec<FileChange>,
}
