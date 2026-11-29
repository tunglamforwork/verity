use std::path::PathBuf;

use sqlx::{Row, SqlitePool, sqlite::SqliteRow};
use uuid::Uuid;
use verity_domain::TaskWorktree;

use crate::codec::{fmt_ts, parse_ts, parse_uuid, path_to_str};
use crate::database::Database;
use crate::error::StorageResult;

/// The worktree Verity created for each task (at most one per task).
#[derive(Debug, Clone)]
pub struct WorktreeRepository {
    pool: SqlitePool,
}

impl WorktreeRepository {
    pub fn new(db: &Database) -> Self {
        Self {
            pool: db.pool().clone(),
        }
    }

    /// Fails if the task already has a worktree or the path is taken.
    pub async fn insert(&self, wt: &TaskWorktree) -> StorageResult<()> {
        sqlx::query(
            "INSERT INTO task_worktrees (task_id, path, branch, created_at) \
             VALUES (?1, ?2, ?3, ?4)",
        )
        .bind(wt.task_id.to_string())
        .bind(path_to_str(&wt.path)?)
        .bind(&wt.branch)
        .bind(fmt_ts(wt.created_at))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn get(&self, task_id: Uuid) -> StorageResult<Option<TaskWorktree>> {
        sqlx::query(
            "SELECT task_id, path, branch, created_at FROM task_worktrees WHERE task_id = ?1",
        )
        .bind(task_id.to_string())
        .fetch_optional(&self.pool)
        .await?
        .as_ref()
        .map(worktree_from_row)
        .transpose()
    }

    /// Worktrees of every task in a project, newest first.
    pub async fn list_by_project(&self, project_id: Uuid) -> StorageResult<Vec<TaskWorktree>> {
        sqlx::query(
            "SELECT w.task_id, w.path, w.branch, w.created_at \
             FROM task_worktrees w JOIN tasks t ON t.id = w.task_id \
             WHERE t.project_id = ?1 ORDER BY w.created_at DESC, w.task_id",
        )
        .bind(project_id.to_string())
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(worktree_from_row)
        .collect()
    }

    /// Every worktree Verity knows about with its task's project id, for
    /// starting file watchers.
    pub async fn list_all(&self) -> StorageResult<Vec<(Uuid, TaskWorktree)>> {
        sqlx::query(
            "SELECT t.project_id, w.task_id, w.path, w.branch, w.created_at \
             FROM task_worktrees w JOIN tasks t ON t.id = w.task_id \
             ORDER BY w.created_at DESC, w.task_id",
        )
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(|row| {
            Ok((
                parse_uuid(row.try_get("project_id")?, "worktree project id")?,
                worktree_from_row(row)?,
            ))
        })
        .collect()
    }

    /// Returns whether a row was deleted.
    pub async fn delete(&self, task_id: Uuid) -> StorageResult<bool> {
        let result = sqlx::query("DELETE FROM task_worktrees WHERE task_id = ?1")
            .bind(task_id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected() > 0)
    }
}

fn worktree_from_row(row: &SqliteRow) -> StorageResult<TaskWorktree> {
    Ok(TaskWorktree::from_parts(
        parse_uuid(row.try_get("task_id")?, "worktree task id")?,
        PathBuf::from(row.try_get::<String, _>("path")?),
        row.try_get("branch")?,
        parse_ts(&row.try_get::<String, _>("created_at")?, "created_at")?,
    )?)
}

#[cfg(test)]
mod tests {
    use verity_domain::{Baseline, CriterionDraft, Project, Task, VerificationMethod};

    use super::*;
    use crate::sessions::tests::{abs, fixture};
    use crate::{ProjectRepository, StorageError, TaskRepository};

    const OID: &str = "0123456789abcdef0123456789abcdef01234567";

    fn started(project_id: Uuid) -> Task {
        let mut t = Task::new(
            project_id,
            "t",
            "",
            vec![CriterionDraft::new("a", VerificationMethod::Automated)],
        )
        .unwrap();
        t.start(Baseline::new(Some(OID.into()), false).unwrap())
            .unwrap();
        t
    }

    #[tokio::test]
    async fn insert_get_list_and_delete() {
        let f = fixture().await;
        let repo = WorktreeRepository::new(&f.db);
        let tasks = TaskRepository::new(&f.db);
        let task = started(f.task.project_id);
        tasks.insert(&task).await.unwrap();

        let wt = TaskWorktree::plan(&task, &abs("wt ü")).unwrap();
        repo.insert(&wt).await.unwrap();
        assert_eq!(repo.get(task.id).await.unwrap(), Some(wt.clone()));
        assert_eq!(
            repo.list_by_project(task.project_id).await.unwrap(),
            vec![wt.clone()]
        );
        assert_eq!(repo.list_all().await.unwrap(), vec![(task.project_id, wt)]);

        assert!(repo.delete(task.id).await.unwrap());
        assert!(!repo.delete(task.id).await.unwrap());
        assert_eq!(repo.get(task.id).await.unwrap(), None);
    }

    #[tokio::test]
    async fn one_worktree_per_task_and_per_path() {
        let f = fixture().await;
        let repo = WorktreeRepository::new(&f.db);
        let tasks = TaskRepository::new(&f.db);
        let (a, b) = (started(f.task.project_id), started(f.task.project_id));
        tasks.insert(&a).await.unwrap();
        tasks.insert(&b).await.unwrap();

        let wt = TaskWorktree::plan(&a, &abs("wt")).unwrap();
        repo.insert(&wt).await.unwrap();
        let mut again = wt.clone();
        again.path = abs("elsewhere");
        assert!(matches!(
            repo.insert(&again).await,
            Err(StorageError::Database(_))
        ));

        // Paths compare case-insensitively.
        let mut same_path = TaskWorktree::plan(&b, &abs("wt")).unwrap();
        same_path.path = PathBuf::from(wt.path.to_string_lossy().to_uppercase());
        assert!(matches!(
            repo.insert(&same_path).await,
            Err(StorageError::Database(_))
        ));
    }

    #[tokio::test]
    async fn list_is_scoped_to_the_project() {
        let f = fixture().await;
        let repo = WorktreeRepository::new(&f.db);
        let other = Project::new("other", abs("other"), None).unwrap();
        ProjectRepository::new(&f.db).insert(&other).await.unwrap();
        let task = started(other.id);
        TaskRepository::new(&f.db).insert(&task).await.unwrap();
        repo.insert(&TaskWorktree::plan(&task, &abs("wt")).unwrap())
            .await
            .unwrap();

        assert!(
            repo.list_by_project(f.task.project_id)
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(repo.list_by_project(other.id).await.unwrap().len(), 1);
    }
}
