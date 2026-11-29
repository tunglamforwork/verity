use std::path::{Component, Path, PathBuf};

use chrono::{DateTime, SubsecRound, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{DomainError, DomainResult};
use crate::task::{Task, TaskStatus};

/// Hex digits of the task id used in worktree folder and branch names. Short
/// keeps Windows paths well under `MAX_PATH`; 12 digits (48 bits) make a
/// collision between two tasks practically impossible, and creating a
/// worktree fails rather than reuse a folder that already exists.
const SHORT_ID_LEN: usize = 12;

/// The Git worktree Verity created for a task: a separate checkout of the
/// task's baseline on its own branch, so agent work does not mix with the
/// user's. This reduces interference; it is not a security sandbox.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskWorktree {
    pub task_id: Uuid,
    /// Absolute path of the worktree directory.
    pub path: PathBuf,
    /// The branch checked out in it, created from the task's baseline.
    pub branch: String,
    pub created_at: DateTime<Utc>,
}

impl TaskWorktree {
    /// Where the worktree for `task` goes under `worktrees_root`, and the
    /// branch it gets. Only an active task with a baseline commit can have
    /// one: the worktree checks that commit out.
    pub fn plan(task: &Task, worktrees_root: &Path) -> DomainResult<Self> {
        if task.status != TaskStatus::Active {
            return Err(DomainError::TaskNotActive(task.status));
        }
        if task
            .baseline
            .as_ref()
            .and_then(|b| b.commit.as_ref())
            .is_none()
        {
            return Err(DomainError::NoBaseline);
        }
        let short = &task.id.simple().to_string()[..SHORT_ID_LEN];
        Self::from_parts(
            task.id,
            worktrees_root.join(short),
            format!("verity/task-{short}"),
            Utc::now().trunc_subsecs(6),
        )
    }

    /// Rebuild a worktree record from persisted values, re-checking it.
    pub fn from_parts(
        task_id: Uuid,
        path: PathBuf,
        branch: String,
        created_at: DateTime<Utc>,
    ) -> DomainResult<Self> {
        let display = || path.display().to_string();
        if !path.is_absolute() {
            return Err(DomainError::WorktreePathNotAbsolute(display()));
        }
        if path.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err(DomainError::WorktreePathTraversal(display()));
        }
        if branch.trim().is_empty() {
            return Err(DomainError::EmptyWorktreeBranch);
        }
        Ok(Self {
            task_id,
            path,
            branch,
            created_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::change_set::Baseline;
    use crate::criterion::{CriterionDraft, VerificationMethod};

    const OID: &str = "0123456789abcdef0123456789abcdef01234567";

    fn root() -> PathBuf {
        if cfg!(windows) {
            r"C:\Verity\worktrees".into()
        } else {
            "/verity/worktrees".into()
        }
    }

    fn task() -> Task {
        Task::new(
            Uuid::new_v4(),
            "t",
            "",
            vec![CriterionDraft::new("a", VerificationMethod::Automated)],
        )
        .unwrap()
    }

    #[test]
    fn plan_names_the_folder_and_branch_after_the_task() {
        let mut t = task();
        t.start(Baseline::new(Some(OID.into()), false).unwrap())
            .unwrap();
        let wt = TaskWorktree::plan(&t, &root()).unwrap();
        let short = &t.id.simple().to_string()[..12];
        assert_eq!(wt.path, root().join(short));
        assert_eq!(wt.branch, format!("verity/task-{short}"));
        assert_eq!(wt.task_id, t.id);
    }

    #[test]
    fn plan_needs_an_active_task_with_a_baseline_commit() {
        let mut t = task();
        assert_eq!(
            TaskWorktree::plan(&t, &root()).unwrap_err(),
            DomainError::TaskNotActive(TaskStatus::Draft)
        );
        // An empty repository has no commit to check out.
        t.start(Baseline::default()).unwrap();
        assert_eq!(
            TaskWorktree::plan(&t, &root()).unwrap_err(),
            DomainError::NoBaseline
        );
    }

    #[test]
    fn stored_values_are_rechecked() {
        let id = Uuid::new_v4();
        let now = Utc::now();
        assert!(matches!(
            TaskWorktree::from_parts(id, "rel".into(), "b".into(), now),
            Err(DomainError::WorktreePathNotAbsolute(_))
        ));
        assert!(matches!(
            TaskWorktree::from_parts(id, root().join("..").join("x"), "b".into(), now),
            Err(DomainError::WorktreePathTraversal(_))
        ));
        assert_eq!(
            TaskWorktree::from_parts(id, root(), " ".into(), now).unwrap_err(),
            DomainError::EmptyWorktreeBranch
        );
    }
}
