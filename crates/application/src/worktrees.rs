use std::path::PathBuf;

use uuid::Uuid;
use verity_domain::{DomainError, Project, Task, TaskWorktree};
use verity_git::{GitError, GitInspector, GitWorktrees, same_path};
use verity_storage::{ProjectRepository, TaskRepository, WorktreeRepository};

use crate::error::{ApplicationError, ApplicationResult};

/// A task's worktree plus whether its directory is still there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeStatus {
    pub worktree: TaskWorktree,
    /// Git no longer has the worktree, or its folder was deleted by hand.
    pub missing: bool,
}

/// One Git worktree per task, created from the task's baseline commit under
/// an app-owned folder (`worktrees_root`).
///
/// Working in a worktree keeps agent changes apart from the user's own
/// checkout, which is what makes attribution trustworthy. It is not a
/// sandbox: code run there can still reach the rest of the machine.
#[derive(Debug, Clone)]
pub struct WorktreeService<G> {
    worktrees: WorktreeRepository,
    tasks: TaskRepository,
    projects: ProjectRepository,
    git: G,
    worktrees_root: PathBuf,
}

impl<G: GitInspector + GitWorktrees> WorktreeService<G> {
    pub fn new(
        worktrees: WorktreeRepository,
        tasks: TaskRepository,
        projects: ProjectRepository,
        git: G,
        worktrees_root: PathBuf,
    ) -> Self {
        Self {
            worktrees,
            tasks,
            projects,
            git,
            worktrees_root,
        }
    }

    /// Create the task's worktree: check out its baseline commit on a new
    /// `verity/task-…` branch. The task must be active, have a baseline
    /// commit, and not have a worktree already.
    pub async fn create(&self, task_id: Uuid) -> ApplicationResult<TaskWorktree> {
        let task = self.task(task_id).await?;
        if self.worktrees.get(task_id).await?.is_some() {
            return Err(ApplicationError::WorktreeExists(task_id));
        }
        let project = self.project(task.project_id).await?;
        let plan = TaskWorktree::plan(&task, &self.worktrees_root)?;
        let commit = task
            .baseline
            .as_ref()
            .and_then(|b| b.commit.as_deref())
            .ok_or(DomainError::NoBaseline)?;

        tokio::fs::create_dir_all(&self.worktrees_root)
            .await
            .map_err(GitError::from)?;
        let created = self
            .git
            .worktree_add(&project.root_path, &plan.path, &plan.branch, commit)
            .await?;
        let worktree = TaskWorktree {
            path: created.path,
            ..plan
        };

        if let Err(err) = self.worktrees.insert(&worktree).await {
            // Do not leave a worktree behind that nothing knows about.
            if let Err(cleanup) = self
                .git
                .worktree_remove(&project.root_path, &worktree.path, true)
                .await
            {
                tracing::warn!(%cleanup, path = %worktree.path.display(), "could not clean up worktree");
            }
            return Err(err.into());
        }
        Ok(worktree)
    }

    /// The task's worktree, if it has one.
    pub async fn get(&self, task_id: Uuid) -> ApplicationResult<Option<TaskWorktree>> {
        self.task(task_id).await?;
        Ok(self.worktrees.get(task_id).await?)
    }

    /// Every task worktree with its project id, for starting file watchers.
    pub async fn all(&self) -> ApplicationResult<Vec<(Uuid, TaskWorktree)>> {
        Ok(self.worktrees.list_all().await?)
    }

    /// Worktrees of the project's tasks, newest first, each marked missing
    /// when Git no longer has it. Stale Git records are pruned first.
    pub async fn list(&self, project_id: Uuid) -> ApplicationResult<Vec<WorktreeStatus>> {
        let project = self.project(project_id).await?;
        let known = self.worktrees.list_by_project(project_id).await?;
        if known.is_empty() {
            return Ok(vec![]);
        }
        self.git.worktree_prune(&project.root_path).await?;
        let live = self.git.worktree_list(&project.root_path).await?;
        Ok(known
            .into_iter()
            .map(|worktree| {
                let missing = !live
                    .iter()
                    .any(|l| !l.is_main && !l.prunable && same_path(&l.path, &worktree.path));
                WorktreeStatus { worktree, missing }
            })
            .collect())
    }

    /// Delete the task's worktree folder and Verity's record of it. The
    /// branch, and so any commits made there, is kept.
    ///
    /// Refuses ([`GitError::WorktreeDirty`]) when the worktree has
    /// uncommitted or untracked changes, unless `force` is set.
    pub async fn remove(&self, task_id: Uuid, force: bool) -> ApplicationResult<TaskWorktree> {
        let task = self.task(task_id).await?;
        let worktree = self
            .worktrees
            .get(task_id)
            .await?
            .ok_or(ApplicationError::WorktreeNotFound(task_id))?;
        let project = self.project(task.project_id).await?;

        match self
            .git
            .worktree_remove(&project.root_path, &worktree.path, force)
            .await
        {
            // Already gone from Git (removed by hand): only our record is left.
            Ok(()) | Err(GitError::WorktreeNotFound(_)) => {}
            Err(err) => return Err(err.into()),
        }
        self.worktrees.delete(task_id).await?;
        Ok(worktree)
    }

    async fn task(&self, id: Uuid) -> ApplicationResult<Task> {
        self.tasks
            .get(id)
            .await?
            .ok_or(ApplicationError::TaskNotFound(id))
    }

    async fn project(&self, id: Uuid) -> ApplicationResult<Project> {
        self.projects
            .get(id)
            .await?
            .ok_or(ApplicationError::ProjectNotFound(id))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::process::Command;

    use tempfile::TempDir;
    use verity_domain::{CriterionDraft, TaskStatus, VerificationMethod};
    use verity_git::GitCli;
    use verity_storage::Database;

    use super::*;
    use crate::{ProjectService, TaskService};

    struct Fixture {
        _dir: TempDir,
        root: PathBuf,
        project: Project,
        tasks: TaskService<GitCli>,
        worktrees: WorktreeService<GitCli>,
    }

    fn git(cwd: &Path, args: &[&str]) {
        let out = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(cwd)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {out:?}");
    }

    async fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("app.db")).await.unwrap();
        let root = dir.path().join("repo ü");
        fs::create_dir(&root).unwrap();
        git(&root, &["init", "-q", "-b", "main"]);
        fs::write(root.join("a.txt"), "a\n").unwrap();
        git(&root, &["add", "--all"]);
        git(&root, &["commit", "-q", "-m", "base"]);

        let projects = ProjectRepository::new(&db);
        let project = ProjectService::new(projects.clone(), GitCli::new())
            .register(&root, None)
            .await
            .unwrap();
        Fixture {
            tasks: TaskService::new(TaskRepository::new(&db), projects.clone(), GitCli::new()),
            worktrees: WorktreeService::new(
                WorktreeRepository::new(&db),
                TaskRepository::new(&db),
                projects,
                GitCli::new(),
                dir.path().join("app data").join("worktrees"),
            ),
            _dir: dir,
            root,
            project,
        }
    }

    async fn task(f: &Fixture, start: bool) -> Task {
        let t = f
            .tasks
            .create(
                f.project.id,
                "t".into(),
                "".into(),
                vec![CriterionDraft::new("a", VerificationMethod::Automated)],
            )
            .await
            .unwrap();
        if start {
            f.tasks.start(t.id).await.unwrap()
        } else {
            t
        }
    }

    #[tokio::test]
    async fn create_checks_out_the_baseline_on_a_task_branch() {
        let f = fixture().await;
        let t = task(&f, true).await;
        // Work the user does after the task started stays out of the worktree.
        fs::write(f.root.join("later.txt"), "l\n").unwrap();

        let wt = f.worktrees.create(t.id).await.unwrap();

        assert!(wt.path.join("a.txt").exists());
        assert!(!wt.path.join("later.txt").exists());
        assert!(wt.branch.starts_with("verity/task-"));
        assert_eq!(f.worktrees.get(t.id).await.unwrap(), Some(wt.clone()));
        assert_eq!(
            f.worktrees.list(f.project.id).await.unwrap(),
            vec![WorktreeStatus {
                worktree: wt,
                missing: false
            }]
        );
    }

    #[tokio::test]
    async fn only_one_worktree_per_active_task() {
        let f = fixture().await;
        let draft = task(&f, false).await;
        assert!(matches!(
            f.worktrees.create(draft.id).await.unwrap_err(),
            ApplicationError::Domain(DomainError::TaskNotActive(TaskStatus::Draft))
        ));

        let t = task(&f, true).await;
        f.worktrees.create(t.id).await.unwrap();
        assert!(matches!(
            f.worktrees.create(t.id).await.unwrap_err(),
            ApplicationError::WorktreeExists(_)
        ));
    }

    #[tokio::test]
    async fn remove_refuses_unsaved_work_unless_forced() {
        let f = fixture().await;
        let t = task(&f, true).await;
        let wt = f.worktrees.create(t.id).await.unwrap();
        fs::write(wt.path.join("agent.txt"), "x\n").unwrap();

        assert!(matches!(
            f.worktrees.remove(t.id, false).await.unwrap_err(),
            ApplicationError::Git(GitError::WorktreeDirty(_))
        ));
        assert!(f.worktrees.get(t.id).await.unwrap().is_some());

        f.worktrees.remove(t.id, true).await.unwrap();
        assert!(!wt.path.exists());
        assert_eq!(f.worktrees.get(t.id).await.unwrap(), None);
        assert!(matches!(
            f.worktrees.remove(t.id, false).await.unwrap_err(),
            ApplicationError::WorktreeNotFound(_)
        ));
    }

    #[tokio::test]
    async fn a_folder_deleted_by_hand_is_reported_missing_and_can_be_removed() {
        let f = fixture().await;
        let t = task(&f, true).await;
        let wt = f.worktrees.create(t.id).await.unwrap();
        fs::remove_dir_all(&wt.path).unwrap();

        let listed = f.worktrees.list(f.project.id).await.unwrap();
        assert!(listed[0].missing);

        f.worktrees.remove(t.id, false).await.unwrap();
        assert!(f.worktrees.list(f.project.id).await.unwrap().is_empty());
    }
}
