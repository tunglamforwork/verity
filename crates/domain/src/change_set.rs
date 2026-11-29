use chrono::{DateTime, SubsecRound, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{DomainError, DomainResult};
use crate::session::AgentSession;
use crate::task::Task;

/// Longest repository-relative path accepted in a change set.
const MAX_PATH_LEN: usize = 4_096;

/// Check that `id` is a full SHA-1 or SHA-256 object id in hexadecimal.
///
/// Ids are handed back to Git later, so only this exact shape is accepted:
/// no abbreviations, ref names or revision expressions.
pub fn validate_object_id(id: &str) -> DomainResult<()> {
    if matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(DomainError::InvalidObjectId(id.to_owned()))
    }
}

/// The repository state a task's changes are measured against, recorded when
/// the task starts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Baseline {
    /// HEAD when the task started, or `None` if the repository had no commits.
    pub commit: Option<String>,
    /// The work tree already had uncommitted changes when the task started.
    /// Those changes then show up in every change set for the task, so the
    /// UI must say they may predate the agent's work.
    pub was_dirty: bool,
}

impl Baseline {
    pub fn new(commit: Option<String>, was_dirty: bool) -> DomainResult<Self> {
        if let Some(id) = &commit {
            validate_object_id(id)?;
        }
        Ok(Self { commit, was_dirty })
    }
}

/// How a path differs from the baseline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Added,
    Modified,
    Deleted,
    Renamed,
    Copied,
    /// The kind of entry changed, for example a file became a symlink.
    TypeChanged,
}

impl ChangeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Added => "added",
            Self::Modified => "modified",
            Self::Deleted => "deleted",
            Self::Renamed => "renamed",
            Self::Copied => "copied",
            Self::TypeChanged => "type_changed",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "added" => Some(Self::Added),
            "modified" => Some(Self::Modified),
            "deleted" => Some(Self::Deleted),
            "renamed" => Some(Self::Renamed),
            "copied" => Some(Self::Copied),
            "type_changed" => Some(Self::TypeChanged),
            _ => None,
        }
    }

    /// Renames and copies, and only they, name a previous path.
    fn has_old_path(self) -> bool {
        matches!(self, Self::Renamed | Self::Copied)
    }
}

/// One changed path in a change set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangedFile {
    /// Relative to the repository root, `/`-separated, as Git reports it.
    pub path: String,
    /// The previous path, for renames and copies only.
    pub old_path: Option<String>,
    pub kind: ChangeKind,
    /// Added and removed lines, or `None` for binary files.
    pub additions: Option<u64>,
    pub deletions: Option<u64>,
}

impl ChangedFile {
    fn validate(&self) -> DomainResult<()> {
        let invalid = |why: &str| Err(DomainError::InvalidChangedFile(format!("{why}: {self:?}")));
        if !is_relative_path(&self.path) {
            return invalid("path must be a non-empty relative path without `..`");
        }
        match (&self.old_path, self.kind.has_old_path()) {
            (Some(old), true) if !is_relative_path(old) => {
                invalid("old path must be a non-empty relative path without `..`")
            }
            (None, true) => invalid("renames and copies need the old path"),
            (Some(_), false) => invalid("only renames and copies have an old path"),
            _ => Ok(()),
        }
    }
}

fn is_relative_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= MAX_PATH_LEN
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.contains(':')
        && path.split('/').all(|seg| !seg.is_empty() && seg != "..")
}

/// The changes found in a session's working directory at one moment,
/// measured against the task's baseline.
///
/// `snapshot_tree` names a Git tree recording the whole work tree at capture
/// time, so the exact patch can be rebuilt later even after the files move
/// on. The tree lives in the repository's object database and is not
/// referenced by any branch, so long-lived evidence must copy the patch out
/// (Phase 5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeSet {
    pub id: Uuid,
    pub session_id: Uuid,
    /// The task's baseline commit; `None` means the empty repository.
    pub base_commit: Option<String>,
    pub snapshot_tree: String,
    /// Sorted by path.
    pub files: Vec<ChangedFile>,
    pub captured_at: DateTime<Utc>,
}

impl ChangeSet {
    /// Record a capture for `session`, measured against `task`'s baseline.
    ///
    /// Fails if the session belongs to another task or the task has no
    /// baseline (it never started, or started before baselines existed).
    pub fn capture(
        task: &Task,
        session: &AgentSession,
        snapshot_tree: String,
        files: Vec<ChangedFile>,
    ) -> DomainResult<Self> {
        if session.task_id != task.id {
            return Err(DomainError::SessionNotInTask {
                session: session.id,
                task: task.id,
            });
        }
        let baseline = task.baseline.as_ref().ok_or(DomainError::NoBaseline)?;
        Self::from_parts(
            Uuid::new_v4(),
            session.id,
            baseline.commit.clone(),
            snapshot_tree,
            files,
            Utc::now().trunc_subsecs(6),
        )
    }

    /// Rebuild a change set from persisted values, re-checking the invariants.
    pub fn from_parts(
        id: Uuid,
        session_id: Uuid,
        base_commit: Option<String>,
        snapshot_tree: String,
        mut files: Vec<ChangedFile>,
        captured_at: DateTime<Utc>,
    ) -> DomainResult<Self> {
        if let Some(base) = &base_commit {
            validate_object_id(base)?;
        }
        validate_object_id(&snapshot_tree)?;
        for file in &files {
            file.validate()?;
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
        if let Some(pair) = files.windows(2).find(|w| w[0].path == w[1].path) {
            return Err(DomainError::InvalidChangedFile(format!(
                "path listed twice: {}",
                pair[0].path
            )));
        }
        Ok(Self {
            id,
            session_id,
            base_commit,
            snapshot_tree,
            files,
            captured_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::criterion::{CriterionDraft, VerificationMethod};
    use crate::session::AgentType;

    const OID: &str = "0123456789abcdef0123456789abcdef01234567";
    const TREE: &str = "89abcdef0123456789abcdef0123456789abcdef";

    fn working_dir() -> PathBuf {
        if cfg!(windows) {
            "C:\\repos\\verity".into()
        } else {
            "/repos/verity".into()
        }
    }

    fn started_task() -> Task {
        let mut t = Task::new(
            Uuid::new_v4(),
            "t",
            "",
            vec![CriterionDraft::new("a", VerificationMethod::Automated)],
        )
        .unwrap();
        t.start(Baseline::new(Some(OID.into()), true).unwrap())
            .unwrap();
        t
    }

    fn file(path: &str, kind: ChangeKind, old: Option<&str>) -> ChangedFile {
        ChangedFile {
            path: path.into(),
            old_path: old.map(Into::into),
            kind,
            additions: Some(1),
            deletions: None,
        }
    }

    #[test]
    fn object_ids_must_be_full_hex() {
        assert!(validate_object_id(OID).is_ok());
        assert!(validate_object_id(&"F".repeat(64)).is_ok());
        for bad in ["", "HEAD", "-x", &OID[..7], &OID.replace('a', "z")] {
            assert_eq!(
                validate_object_id(bad),
                Err(DomainError::InvalidObjectId(bad.to_owned()))
            );
        }
        assert!(Baseline::new(Some("main".into()), false).is_err());
        assert!(Baseline::new(None, false).is_ok());
    }

    #[test]
    fn capture_uses_the_task_baseline_and_sorts_files() {
        let task = started_task();
        let session =
            AgentSession::start(&task, AgentType::ClaudeCode, working_dir(), None).unwrap();

        let cs = ChangeSet::capture(
            &task,
            &session,
            TREE.into(),
            vec![
                file("z.rs", ChangeKind::Added, None),
                file("a/b.rs", ChangeKind::Renamed, Some("a/old.rs")),
            ],
        )
        .unwrap();

        assert_eq!(cs.base_commit.as_deref(), Some(OID));
        assert_eq!(cs.session_id, session.id);
        assert_eq!(cs.files[0].path, "a/b.rs");
    }

    #[test]
    fn capture_requires_a_baseline() {
        let task = started_task();
        let session = AgentSession::start(&task, AgentType::Other, working_dir(), None).unwrap();
        let mut legacy = task.clone();
        legacy.baseline = None;
        assert_eq!(
            ChangeSet::capture(&legacy, &session, TREE.into(), vec![]).unwrap_err(),
            DomainError::NoBaseline
        );
    }

    #[test]
    fn capture_rejects_a_session_of_another_task() {
        let task = started_task();
        let other = started_task();
        let session = AgentSession::start(&other, AgentType::Other, working_dir(), None).unwrap();
        assert!(matches!(
            ChangeSet::capture(&task, &session, TREE.into(), vec![]).unwrap_err(),
            DomainError::SessionNotInTask { .. }
        ));
    }

    #[test]
    fn invalid_ids_and_files_are_rejected() {
        let rebuild = |base: Option<&str>, tree: &str, files| {
            ChangeSet::from_parts(
                Uuid::new_v4(),
                Uuid::new_v4(),
                base.map(Into::into),
                tree.into(),
                files,
                Utc::now(),
            )
        };
        assert!(rebuild(None, TREE, vec![]).is_ok());
        assert!(matches!(
            rebuild(Some("HEAD"), TREE, vec![]),
            Err(DomainError::InvalidObjectId(_))
        ));
        assert!(matches!(
            rebuild(None, "abc", vec![]),
            Err(DomainError::InvalidObjectId(_))
        ));

        for bad in [
            file("", ChangeKind::Added, None),
            file("../escape", ChangeKind::Added, None),
            file("a/../../b", ChangeKind::Added, None),
            file("/abs", ChangeKind::Added, None),
            file("C:/abs", ChangeKind::Added, None),
            file("a\\b", ChangeKind::Added, None),
            file("a//b", ChangeKind::Added, None),
            file("new", ChangeKind::Renamed, None),
            file("new", ChangeKind::Copied, Some("../old")),
            file("same", ChangeKind::Modified, Some("old")),
        ] {
            assert!(
                matches!(
                    rebuild(None, TREE, vec![bad.clone()]),
                    Err(DomainError::InvalidChangedFile(_))
                ),
                "{bad:?}"
            );
        }
        let twice = vec![
            file("a", ChangeKind::Added, None),
            file("a", ChangeKind::Modified, None),
        ];
        assert!(matches!(
            rebuild(None, TREE, twice),
            Err(DomainError::InvalidChangedFile(_))
        ));
    }

    #[test]
    fn non_ascii_paths_are_fine() {
        let cs = ChangeSet::from_parts(
            Uuid::new_v4(),
            Uuid::new_v4(),
            None,
            TREE.into(),
            vec![file("dir with space/naïve ü.txt", ChangeKind::Added, None)],
            Utc::now(),
        );
        assert!(cs.is_ok());
    }

    #[test]
    fn change_kind_strings_round_trip() {
        for k in [
            ChangeKind::Added,
            ChangeKind::Modified,
            ChangeKind::Deleted,
            ChangeKind::Renamed,
            ChangeKind::Copied,
            ChangeKind::TypeChanged,
        ] {
            assert_eq!(ChangeKind::parse(k.as_str()), Some(k));
        }
        assert_eq!(ChangeKind::parse("nope"), None);
    }
}
