use std::collections::{HashMap, HashSet};

use sqlx::{Row, SqliteConnection, SqlitePool, sqlite::SqliteRow};
use uuid::Uuid;
use verity_domain::{
    AcceptanceCriterion, Baseline, CriterionStatus, Task, TaskStatus, VerificationMethod,
};

use crate::codec::{fmt_ts, parse_enum, parse_opt_ts, parse_ts, parse_uuid};
use crate::database::Database;
use crate::error::{StorageError, StorageResult};

/// Persists the `Task` aggregate: a task row together with its criteria.
#[derive(Debug, Clone)]
pub struct TaskRepository {
    pool: SqlitePool,
}

impl TaskRepository {
    pub fn new(db: &Database) -> Self {
        Self {
            pool: db.pool().clone(),
        }
    }

    /// Insert a new task and its criteria in one transaction.
    pub async fn insert(&self, task: &Task) -> StorageResult<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "INSERT INTO tasks (id, project_id, title, description, status, \
                                created_at, updated_at, started_at, completed_at, \
                                baseline_commit, baseline_dirty) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        )
        .bind(task.id.to_string())
        .bind(task.project_id.to_string())
        .bind(&task.title)
        .bind(&task.description)
        .bind(task.status.as_str())
        .bind(fmt_ts(task.created_at))
        .bind(fmt_ts(task.updated_at))
        .bind(task.started_at.map(fmt_ts))
        .bind(task.completed_at.map(fmt_ts))
        .bind(baseline_commit(task))
        .bind(baseline_dirty(task))
        .execute(&mut *tx)
        .await?;
        write_criteria(&mut tx, task).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Write back an existing task: its fields, and its criteria — inserting
    /// new ones, updating kept ones in place (ids are stable) and deleting
    /// removed ones. Fails with `TaskNotFound` if the task was never inserted.
    pub async fn save(&self, task: &Task) -> StorageResult<()> {
        let mut tx = self.pool.begin().await?;
        let result = sqlx::query(
            "UPDATE tasks SET title = ?2, description = ?3, status = ?4, \
                              updated_at = ?5, started_at = ?6, completed_at = ?7, \
                              baseline_commit = ?8, baseline_dirty = ?9 \
             WHERE id = ?1",
        )
        .bind(task.id.to_string())
        .bind(&task.title)
        .bind(&task.description)
        .bind(task.status.as_str())
        .bind(fmt_ts(task.updated_at))
        .bind(task.started_at.map(fmt_ts))
        .bind(task.completed_at.map(fmt_ts))
        .bind(baseline_commit(task))
        .bind(baseline_dirty(task))
        .execute(&mut *tx)
        .await?;
        if result.rows_affected() == 0 {
            return Err(StorageError::TaskNotFound(task.id));
        }

        let kept: HashSet<String> = task.criteria.iter().map(|c| c.id.to_string()).collect();
        let stored: Vec<String> =
            sqlx::query_scalar("SELECT id FROM acceptance_criteria WHERE task_id = ?1")
                .bind(task.id.to_string())
                .fetch_all(&mut *tx)
                .await?;
        for id in stored.iter().filter(|id| !kept.contains(*id)) {
            sqlx::query("DELETE FROM acceptance_criteria WHERE id = ?1")
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        write_criteria(&mut tx, task).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn get(&self, id: Uuid) -> StorageResult<Option<Task>> {
        let Some(row) = sqlx::query(
            "SELECT id, project_id, title, description, status, \
                    created_at, updated_at, started_at, completed_at, \
                    baseline_commit, baseline_dirty \
             FROM tasks WHERE id = ?1",
        )
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?
        else {
            return Ok(None);
        };
        let criteria = sqlx::query(
            "SELECT id, task_id, description, verification_method, status \
             FROM acceptance_criteria WHERE task_id = ?1 ORDER BY position",
        )
        .bind(id.to_string())
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(criterion_from_row)
        .collect::<StorageResult<Vec<_>>>()?;
        task_from_row(&row, criteria).map(Some)
    }

    /// A project's tasks, most recently updated first.
    pub async fn list_by_project(&self, project_id: Uuid) -> StorageResult<Vec<Task>> {
        let task_rows = sqlx::query(
            "SELECT id, project_id, title, description, status, \
                    created_at, updated_at, started_at, completed_at, \
                    baseline_commit, baseline_dirty \
             FROM tasks WHERE project_id = ?1 ORDER BY updated_at DESC, id",
        )
        .bind(project_id.to_string())
        .fetch_all(&self.pool)
        .await?;

        // One query for every criterion in the project, grouped by task.
        let criterion_rows = sqlx::query(
            "SELECT c.id, c.task_id, c.description, c.verification_method, c.status \
             FROM acceptance_criteria c JOIN tasks t ON t.id = c.task_id \
             WHERE t.project_id = ?1 ORDER BY c.task_id, c.position",
        )
        .bind(project_id.to_string())
        .fetch_all(&self.pool)
        .await?;
        let mut by_task: HashMap<Uuid, Vec<AcceptanceCriterion>> = HashMap::new();
        for row in &criterion_rows {
            let c = criterion_from_row(row)?;
            by_task.entry(c.task_id).or_default().push(c);
        }

        task_rows
            .iter()
            .map(|row| {
                let id = parse_uuid(row.try_get("id")?, "task id")?;
                task_from_row(row, by_task.remove(&id).unwrap_or_default())
            })
            .collect()
    }
}

/// Upsert every criterion of `task` at its current position.
async fn write_criteria(conn: &mut SqliteConnection, task: &Task) -> StorageResult<()> {
    for (position, c) in task.criteria.iter().enumerate() {
        sqlx::query(
            "INSERT INTO acceptance_criteria \
                 (id, task_id, position, description, verification_method, status) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
             ON CONFLICT (id) DO UPDATE SET \
                 position = excluded.position, \
                 description = excluded.description, \
                 verification_method = excluded.verification_method, \
                 status = excluded.status",
        )
        .bind(c.id.to_string())
        .bind(c.task_id.to_string())
        .bind(position as i64)
        .bind(&c.description)
        .bind(c.verification_method.as_str())
        .bind(c.status.as_str())
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

fn baseline_commit(task: &Task) -> Option<&str> {
    task.baseline.as_ref().and_then(|b| b.commit.as_deref())
}

/// `NULL` means "no baseline recorded", so it doubles as the presence flag.
fn baseline_dirty(task: &Task) -> Option<bool> {
    task.baseline.as_ref().map(|b| b.was_dirty)
}

fn task_from_row(row: &SqliteRow, criteria: Vec<AcceptanceCriterion>) -> StorageResult<Task> {
    let status: String = row.try_get("status")?;
    let status = parse_enum(&status, "task status", TaskStatus::parse)?;
    let baseline_commit: Option<String> = row.try_get("baseline_commit")?;
    let baseline = match (
        row.try_get::<Option<bool>, _>("baseline_dirty")?,
        baseline_commit,
    ) {
        (Some(was_dirty), commit) => Some(Baseline { commit, was_dirty }),
        (None, None) => None,
        (None, Some(commit)) => {
            return Err(StorageError::CorruptData(format!(
                "baseline commit `{commit}` without a dirty flag"
            )));
        }
    };

    Ok(Task::from_parts(
        parse_uuid(row.try_get("id")?, "task id")?,
        parse_uuid(row.try_get("project_id")?, "task project id")?,
        row.try_get("title")?,
        row.try_get("description")?,
        status,
        criteria,
        parse_ts(&row.try_get::<String, _>("created_at")?, "created_at")?,
        parse_ts(&row.try_get::<String, _>("updated_at")?, "updated_at")?,
        parse_opt_ts(row.try_get("started_at")?, "started_at")?,
        parse_opt_ts(row.try_get("completed_at")?, "completed_at")?,
        baseline,
    )?)
}

fn criterion_from_row(row: &SqliteRow) -> StorageResult<AcceptanceCriterion> {
    let method: String = row.try_get("verification_method")?;
    let status: String = row.try_get("status")?;
    Ok(AcceptanceCriterion {
        id: parse_uuid(row.try_get("id")?, "criterion id")?,
        task_id: parse_uuid(row.try_get("task_id")?, "criterion task id")?,
        description: row.try_get("description")?,
        verification_method: VerificationMethod::parse(&method)
            .ok_or_else(|| StorageError::CorruptData(format!("verification method `{method}`")))?,
        status: CriterionStatus::parse(&status)
            .ok_or_else(|| StorageError::CorruptData(format!("criterion status `{status}`")))?,
    })
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;
    use verity_domain::{CriterionDraft, Project};

    use super::*;
    use crate::ProjectRepository;

    struct Fixture {
        _dir: TempDir,
        db: Database,
        tasks: TaskRepository,
        project: Project,
    }

    async fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("app.db")).await.unwrap();
        let project = project("verity");
        ProjectRepository::new(&db).insert(&project).await.unwrap();
        Fixture {
            tasks: TaskRepository::new(&db),
            _dir: dir,
            db,
            project,
        }
    }

    fn project(name: &str) -> Project {
        let root = if cfg!(windows) {
            format!("C:\\repos\\{name}")
        } else {
            format!("/repos/{name}")
        };
        Project::new(name, root, None).unwrap()
    }

    fn task(project: &Project, title: &str, criteria: &[&str]) -> Task {
        Task::new(
            project.id,
            title,
            "desc",
            criteria
                .iter()
                .map(|c| CriterionDraft::new(*c, VerificationMethod::Automated))
                .collect(),
        )
        .unwrap()
    }

    #[tokio::test]
    async fn insert_then_get_round_trips_the_whole_aggregate() {
        let f = fixture().await;
        let mut t = task(&f.project, "Add login", &["a", "b", "c"]);
        t.criteria[1].verification_method = VerificationMethod::Manual;
        t.start(Baseline::default()).unwrap();
        f.tasks.insert(&t).await.unwrap();

        assert_eq!(f.tasks.get(t.id).await.unwrap(), Some(t));
    }

    #[tokio::test]
    async fn baselines_round_trip_including_an_empty_repository() {
        let f = fixture().await;
        for baseline in [
            Baseline::new(
                Some("0123456789abcdef0123456789abcdef01234567".into()),
                true,
            )
            .unwrap(),
            Baseline::new(None, false).unwrap(),
        ] {
            let mut t = task(&f.project, "t", &["a"]);
            f.tasks.insert(&t).await.unwrap();
            assert_eq!(f.tasks.get(t.id).await.unwrap().unwrap().baseline, None);

            t.start(baseline.clone()).unwrap();
            f.tasks.save(&t).await.unwrap();
            let loaded = f.tasks.get(t.id).await.unwrap().unwrap();
            assert_eq!(loaded.baseline, Some(baseline));
            assert_eq!(loaded, t);
        }
    }

    #[tokio::test]
    async fn get_missing_returns_none() {
        let f = fixture().await;
        assert!(f.tasks.get(Uuid::new_v4()).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn insert_requires_an_existing_project() {
        let f = fixture().await;
        let orphan = task(&project("elsewhere"), "t", &["a"]);
        assert!(matches!(
            f.tasks.insert(&orphan).await.unwrap_err(),
            StorageError::Database(_)
        ));
    }

    #[tokio::test]
    async fn save_applies_edits_keeping_ids_and_order() {
        let f = fixture().await;
        let mut t = task(&f.project, "t", &["a", "b", "c"]);
        f.tasks.insert(&t).await.unwrap();
        let (a, c) = (t.criteria[0].clone(), t.criteria[2].clone());

        let keep = |c: &AcceptanceCriterion| CriterionDraft {
            id: Some(c.id),
            description: c.description.clone(),
            verification_method: c.verification_method,
        };
        t.update(
            "renamed",
            "d2",
            vec![
                keep(&c),
                CriterionDraft::new("new", VerificationMethod::EvidenceRequired),
                keep(&a),
            ],
        )
        .unwrap();
        f.tasks.save(&t).await.unwrap();

        let loaded = f.tasks.get(t.id).await.unwrap().unwrap();
        assert_eq!(loaded, t);
        assert_eq!(loaded.criteria[0].id, c.id);
        assert_eq!(loaded.criteria[2].id, a.id);
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM acceptance_criteria")
            .fetch_one(f.db.pool())
            .await
            .unwrap();
        assert_eq!(count, 3, "the removed criterion must be deleted");
    }

    #[tokio::test]
    async fn save_persists_lifecycle_changes_and_criterion_status() {
        let f = fixture().await;
        let mut t = task(&f.project, "t", &["a"]);
        f.tasks.insert(&t).await.unwrap();

        t.start(Baseline::default()).unwrap();
        t.criteria[0].status = CriterionStatus::Inconclusive;
        f.tasks.save(&t).await.unwrap();
        assert_eq!(f.tasks.get(t.id).await.unwrap(), Some(t.clone()));

        t.complete().unwrap();
        f.tasks.save(&t).await.unwrap();
        let loaded = f.tasks.get(t.id).await.unwrap().unwrap();
        assert_eq!(loaded.status, TaskStatus::Completed);
        assert_eq!(loaded.completed_at, t.completed_at);
    }

    #[tokio::test]
    async fn save_unknown_task_fails_without_writing() {
        let f = fixture().await;
        let t = task(&f.project, "ghost", &["a"]);
        assert!(matches!(
            f.tasks.save(&t).await.unwrap_err(),
            StorageError::TaskNotFound(id) if id == t.id
        ));
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM acceptance_criteria")
            .fetch_one(f.db.pool())
            .await
            .unwrap();
        assert_eq!(count, 0);
    }

    #[tokio::test]
    async fn list_is_scoped_to_project_newest_update_first_with_criteria() {
        let f = fixture().await;
        let other = project("other");
        ProjectRepository::new(&f.db).insert(&other).await.unwrap();

        let mut older = task(&f.project, "older", &["x", "y"]);
        older.updated_at -= chrono::Duration::seconds(60);
        let newer = task(&f.project, "newer", &["z"]);
        let foreign = task(&other, "foreign", &["q"]);
        for t in [&older, &newer, &foreign] {
            f.tasks.insert(t).await.unwrap();
        }

        let listed = f.tasks.list_by_project(f.project.id).await.unwrap();
        assert_eq!(listed, vec![newer, older]);
        assert_eq!(listed[1].criteria.len(), 2);
    }

    #[tokio::test]
    async fn list_for_project_without_tasks_is_empty() {
        let f = fixture().await;
        assert!(
            f.tasks
                .list_by_project(f.project.id)
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn data_survives_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.db");
        let p = project("verity");
        let t = task(&p, "persisted", &["a", "b"]);

        let db = Database::open(&path).await.unwrap();
        ProjectRepository::new(&db).insert(&p).await.unwrap();
        TaskRepository::new(&db).insert(&t).await.unwrap();
        db.close().await;

        let db = Database::open(&path).await.unwrap();
        assert_eq!(TaskRepository::new(&db).get(t.id).await.unwrap(), Some(t));
    }

    #[tokio::test]
    async fn corrupt_status_is_reported_not_panicked() {
        let f = fixture().await;
        let t = task(&f.project, "t", &["a"]);
        f.tasks.insert(&t).await.unwrap();
        // The CHECK constraint blocks bad values; bypass it on one connection
        // to simulate a database edited outside the app.
        let mut conn = f.db.pool().acquire().await.unwrap();
        sqlx::query("PRAGMA ignore_check_constraints = ON")
            .execute(&mut *conn)
            .await
            .unwrap();
        sqlx::query("UPDATE tasks SET status = 'bogus' WHERE id = ?1")
            .bind(t.id.to_string())
            .execute(&mut *conn)
            .await
            .unwrap();
        drop(conn);

        assert!(matches!(
            f.tasks.get(t.id).await.unwrap_err(),
            StorageError::CorruptData(_)
        ));
    }
}
