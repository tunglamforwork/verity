use uuid::Uuid;
use verity_domain::{Baseline, CriterionDraft, DomainResult, Project, Task};
use verity_git::GitInspector;
use verity_storage::{ProjectRepository, TaskRepository};

use crate::error::{ApplicationError, ApplicationResult};

/// Creates tasks with acceptance criteria and moves them through their
/// lifecycle. Business rules live on [`Task`]; this layer loads, applies and
/// persists.
#[derive(Debug, Clone)]
pub struct TaskService<G> {
    tasks: TaskRepository,
    projects: ProjectRepository,
    git: G,
}

impl<G: GitInspector> TaskService<G> {
    pub fn new(tasks: TaskRepository, projects: ProjectRepository, git: G) -> Self {
        Self {
            tasks,
            projects,
            git,
        }
    }

    /// Create a draft task in a registered project.
    pub async fn create(
        &self,
        project_id: Uuid,
        title: String,
        description: String,
        criteria: Vec<CriterionDraft>,
    ) -> ApplicationResult<Task> {
        self.require_project(project_id).await?;
        let task = Task::new(project_id, title, description, criteria)?;
        self.tasks.insert(&task).await?;
        Ok(task)
    }

    /// A project's tasks, most recently updated first.
    pub async fn list(&self, project_id: Uuid) -> ApplicationResult<Vec<Task>> {
        self.require_project(project_id).await?;
        Ok(self.tasks.list_by_project(project_id).await?)
    }

    pub async fn get(&self, id: Uuid) -> ApplicationResult<Task> {
        self.tasks
            .get(id)
            .await?
            .ok_or(ApplicationError::TaskNotFound(id))
    }

    /// Replace a task's title, description and criteria. See [`Task::update`]
    /// for how `criteria` is reconciled with the stored list.
    pub async fn update(
        &self,
        id: Uuid,
        title: String,
        description: String,
        criteria: Vec<CriterionDraft>,
    ) -> ApplicationResult<Task> {
        self.mutate(id, |t| t.update(title, description, criteria))
            .await
    }

    /// `Draft → Active`, recording the project's current HEAD and whether
    /// its work tree was already dirty as the task's baseline. Fails if the
    /// repository cannot be read, since there would be nothing to measure the
    /// task's changes against.
    pub async fn start(&self, id: Uuid) -> ApplicationResult<Task> {
        let mut task = self.get(id).await?;
        let project = self.require_project(task.project_id).await?;
        let info = self.git.inspect(&project.root_path).await?;
        task.start(Baseline::new(info.head_commit, info.is_dirty)?)?;
        self.tasks.save(&task).await?;
        Ok(task)
    }

    /// `Active → Completed`.
    pub async fn complete(&self, id: Uuid) -> ApplicationResult<Task> {
        self.mutate(id, Task::complete).await
    }

    /// Any open status `→ Archived`.
    pub async fn archive(&self, id: Uuid) -> ApplicationResult<Task> {
        self.mutate(id, Task::archive).await
    }

    async fn mutate(
        &self,
        id: Uuid,
        change: impl FnOnce(&mut Task) -> DomainResult<()>,
    ) -> ApplicationResult<Task> {
        let mut task = self.get(id).await?;
        change(&mut task)?;
        self.tasks.save(&task).await?;
        Ok(task)
    }

    async fn require_project(&self, id: Uuid) -> ApplicationResult<Project> {
        self.projects
            .get(id)
            .await?
            .ok_or(ApplicationError::ProjectNotFound(id))
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::process::Command;

    use tempfile::TempDir;
    use verity_domain::{CriterionStatus, DomainError, TaskStatus, VerificationMethod::Automated};
    use verity_git::{GitCli, GitError};
    use verity_storage::Database;

    use super::*;
    use crate::ProjectService;

    fn git(cwd: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(cwd)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    /// A task service over a fresh database and a registered repository with
    /// one commit. The temp dir holds both.
    async fn service() -> (TempDir, TaskService<GitCli>, Project) {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("app.db")).await.unwrap();
        let root = dir.path().join("repo");
        std::fs::create_dir(&root).unwrap();
        git(&root, &["init", "-q", "-b", "main"]);
        git(&root, &["commit", "-q", "--allow-empty", "-m", "init"]);
        let projects = ProjectRepository::new(&db);
        let project = ProjectService::new(projects.clone(), GitCli::new())
            .register(&root, None)
            .await
            .unwrap();
        (
            dir,
            TaskService::new(TaskRepository::new(&db), projects, GitCli::new()),
            project,
        )
    }

    fn criteria(texts: &[&str]) -> Vec<CriterionDraft> {
        texts
            .iter()
            .map(|t| CriterionDraft::new(*t, Automated))
            .collect()
    }

    #[tokio::test]
    async fn create_persists_a_draft_with_criteria() {
        let (_dir, svc, project) = service().await;

        let task = svc
            .create(
                project.id,
                "Add login".into(),
                "".into(),
                criteria(&["a", "b"]),
            )
            .await
            .unwrap();

        assert_eq!(task.status, TaskStatus::Draft);
        assert_eq!(svc.get(task.id).await.unwrap(), task);
        assert_eq!(svc.list(project.id).await.unwrap(), vec![task]);
    }

    #[tokio::test]
    async fn create_rejects_unknown_project_and_invalid_input_without_saving() {
        let (_dir, svc, project) = service().await;

        assert!(matches!(
            svc.create(Uuid::new_v4(), "t".into(), "".into(), vec![])
                .await
                .unwrap_err(),
            ApplicationError::ProjectNotFound(_)
        ));
        assert!(matches!(
            svc.create(project.id, "  ".into(), "".into(), vec![])
                .await
                .unwrap_err(),
            ApplicationError::Domain(DomainError::EmptyTaskTitle)
        ));
        assert!(svc.list(project.id).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn list_for_unknown_project_is_not_found() {
        let (_dir, svc, _) = service().await;
        assert!(matches!(
            svc.list(Uuid::new_v4()).await.unwrap_err(),
            ApplicationError::ProjectNotFound(_)
        ));
    }

    #[tokio::test]
    async fn get_unknown_task_is_not_found() {
        let (_dir, svc, _) = service().await;
        assert!(matches!(
            svc.get(Uuid::new_v4()).await.unwrap_err(),
            ApplicationError::TaskNotFound(_)
        ));
    }

    #[tokio::test]
    async fn lifecycle_is_persisted_at_each_step() {
        let (_dir, svc, project) = service().await;
        let task = svc
            .create(project.id, "t".into(), "".into(), criteria(&["a"]))
            .await
            .unwrap();

        let started = svc.start(task.id).await.unwrap();
        assert_eq!(svc.get(task.id).await.unwrap(), started);
        assert_eq!(started.status, TaskStatus::Active);

        let done = svc.complete(task.id).await.unwrap();
        assert_eq!(svc.get(task.id).await.unwrap(), done);
        assert_eq!(done.status, TaskStatus::Completed);

        let archived = svc.archive(task.id).await.unwrap();
        assert_eq!(svc.get(task.id).await.unwrap().status, TaskStatus::Archived);
        assert!(archived.updated_at >= done.updated_at);
    }

    #[tokio::test]
    async fn start_records_head_and_dirty_state_as_the_baseline() {
        let (_dir, svc, project) = service().await;
        let head = git(&project.root_path, &["rev-parse", "HEAD"]);
        let clean = svc
            .create(project.id, "t".into(), "".into(), criteria(&["a"]))
            .await
            .unwrap();
        let dirty = svc
            .create(project.id, "t".into(), "".into(), criteria(&["a"]))
            .await
            .unwrap();

        let clean = svc.start(clean.id).await.unwrap();
        std::fs::write(project.root_path.join("wip.txt"), "x").unwrap();
        let dirty = svc.start(dirty.id).await.unwrap();

        assert_eq!(
            clean.baseline,
            Some(Baseline::new(Some(head.clone()), false).unwrap())
        );
        assert_eq!(
            dirty.baseline,
            Some(Baseline::new(Some(head), true).unwrap())
        );
        assert_eq!(svc.get(dirty.id).await.unwrap(), dirty);
    }

    #[tokio::test]
    async fn start_in_a_repository_without_commits_has_no_baseline_commit() {
        let (dir, svc, _) = service().await;
        let fresh = dir.path().join("fresh");
        std::fs::create_dir(&fresh).unwrap();
        git(&fresh, &["init", "-q", "-b", "main"]);
        let project = ProjectService::new(svc.projects.clone(), GitCli::new())
            .register(&fresh, None)
            .await
            .unwrap();
        let task = svc
            .create(project.id, "t".into(), "".into(), criteria(&["a"]))
            .await
            .unwrap();

        let started = svc.start(task.id).await.unwrap();

        assert_eq!(started.baseline, Some(Baseline::new(None, false).unwrap()));
    }

    #[tokio::test]
    async fn start_fails_without_a_readable_repository_and_saves_nothing() {
        let (_dir, svc, project) = service().await;
        let task = svc
            .create(project.id, "t".into(), "".into(), criteria(&["a"]))
            .await
            .unwrap();
        std::fs::remove_dir_all(&project.root_path).unwrap();

        assert!(matches!(
            svc.start(task.id).await.unwrap_err(),
            ApplicationError::Git(GitError::PathNotFound(_))
        ));
        assert_eq!(svc.get(task.id).await.unwrap(), task);
    }

    #[tokio::test]
    async fn rejected_transition_leaves_the_stored_task_untouched() {
        let (_dir, svc, project) = service().await;
        let draft = svc
            .create(project.id, "t".into(), "".into(), vec![])
            .await
            .unwrap();

        // No criteria: cannot start. Draft: cannot complete.
        assert!(matches!(
            svc.start(draft.id).await.unwrap_err(),
            ApplicationError::Domain(DomainError::NoCriteria)
        ));
        assert!(matches!(
            svc.complete(draft.id).await.unwrap_err(),
            ApplicationError::Domain(DomainError::InvalidTaskTransition { .. })
        ));
        assert_eq!(svc.get(draft.id).await.unwrap(), draft);
    }

    #[tokio::test]
    async fn update_keeps_criterion_ids_and_resets_edited_status() {
        let (_dir, svc, project) = service().await;
        let task = svc
            .create(project.id, "t".into(), "".into(), criteria(&["a", "b"]))
            .await
            .unwrap();
        let (a, b) = (task.criteria[0].clone(), task.criteria[1].clone());

        let updated = svc
            .update(
                task.id,
                "renamed".into(),
                "more".into(),
                vec![
                    CriterionDraft {
                        id: Some(b.id),
                        description: "b".into(),
                        verification_method: Automated,
                    },
                    CriterionDraft {
                        id: Some(a.id),
                        description: "a reworded".into(),
                        verification_method: Automated,
                    },
                ],
            )
            .await
            .unwrap();

        assert_eq!(svc.get(task.id).await.unwrap(), updated);
        assert_eq!(updated.criteria[0].id, b.id);
        assert_eq!(updated.criteria[1].id, a.id);
        assert_eq!(updated.criteria[1].status, CriterionStatus::Unverified);
    }

    #[tokio::test]
    async fn update_of_a_completed_task_is_rejected() {
        let (_dir, svc, project) = service().await;
        let task = svc
            .create(project.id, "t".into(), "".into(), criteria(&["a"]))
            .await
            .unwrap();
        svc.start(task.id).await.unwrap();
        let done = svc.complete(task.id).await.unwrap();

        let err = svc
            .update(task.id, "new".into(), "".into(), vec![])
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            ApplicationError::Domain(DomainError::TaskNotEditable(TaskStatus::Completed))
        ));
        assert_eq!(svc.get(task.id).await.unwrap(), done);
    }

    #[tokio::test]
    async fn operations_on_unknown_task_are_not_found() {
        let (_dir, svc, _) = service().await;
        let id = Uuid::new_v4();
        for result in [
            svc.start(id).await,
            svc.complete(id).await,
            svc.archive(id).await,
            svc.update(id, "t".into(), "".into(), vec![]).await,
        ] {
            assert!(matches!(result, Err(ApplicationError::TaskNotFound(_))));
        }
    }
}
