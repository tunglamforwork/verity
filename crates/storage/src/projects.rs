use std::path::{Path, PathBuf};

use chrono::{DateTime, SecondsFormat, Utc};
use sqlx::{Row, SqlitePool, sqlite::SqliteRow};
use uuid::Uuid;
use verity_domain::Project;

use crate::database::Database;
use crate::error::{StorageError, StorageResult};

#[derive(Debug, Clone)]
pub struct ProjectRepository {
    pool: SqlitePool,
}

impl ProjectRepository {
    pub fn new(db: &Database) -> Self {
        Self {
            pool: db.pool().clone(),
        }
    }

    /// Insert a project. Fails with `DuplicateProject` if the root path is
    /// already registered (compared case-insensitively).
    pub async fn insert(&self, project: &Project) -> StorageResult<()> {
        let result = sqlx::query(
            "INSERT INTO projects (id, name, root_path, default_branch, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )
        .bind(project.id.to_string())
        .bind(&project.name)
        .bind(path_to_str(&project.root_path)?)
        .bind(project.default_branch.as_deref())
        .bind(
            project
                .created_at
                .to_rfc3339_opts(SecondsFormat::Micros, true),
        )
        .execute(&self.pool)
        .await;

        match result {
            Ok(_) => Ok(()),
            Err(sqlx::Error::Database(e)) if e.is_unique_violation() => Err(
                StorageError::DuplicateProject(project.root_path.display().to_string()),
            ),
            Err(e) => Err(e.into()),
        }
    }

    pub async fn get(&self, id: Uuid) -> StorageResult<Option<Project>> {
        let row = sqlx::query(
            "SELECT id, name, root_path, default_branch, created_at FROM projects WHERE id = ?1",
        )
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(project_from_row).transpose()
    }

    pub async fn find_by_root_path(&self, root_path: &Path) -> StorageResult<Option<Project>> {
        let row = sqlx::query(
            "SELECT id, name, root_path, default_branch, created_at              FROM projects WHERE root_path = ?1",
        )
        .bind(path_to_str(root_path)?)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(project_from_row).transpose()
    }

    /// All projects, newest first.
    pub async fn list(&self) -> StorageResult<Vec<Project>> {
        let rows = sqlx::query(
            "SELECT id, name, root_path, default_branch, created_at              FROM projects ORDER BY created_at DESC, id",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(project_from_row).collect()
    }
}

fn path_to_str(path: &Path) -> StorageResult<&str> {
    path.to_str().ok_or_else(|| {
        StorageError::CorruptData(format!("path is not valid UTF-8: {}", path.display()))
    })
}

fn project_from_row(row: &SqliteRow) -> StorageResult<Project> {
    let id: String = row.try_get("id")?;
    let created_at: String = row.try_get("created_at")?;

    let id = Uuid::parse_str(&id)
        .map_err(|e| StorageError::CorruptData(format!("project id `{id}`: {e}")))?;
    let created_at = DateTime::parse_from_rfc3339(&created_at)
        .map_err(|e| StorageError::CorruptData(format!("created_at `{created_at}`: {e}")))?
        .with_timezone(&Utc);

    Ok(Project::from_parts(
        id,
        row.try_get("name")?,
        PathBuf::from(row.try_get::<String, _>("root_path")?),
        row.try_get("default_branch")?,
        created_at,
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    async fn repo() -> (TempDir, Database, ProjectRepository) {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("app.db")).await.unwrap();
        let repo = ProjectRepository::new(&db);
        (dir, db, repo)
    }

    fn project(name: &str, path: &str) -> Project {
        let root = if cfg!(windows) {
            format!("C:\\repos\\{path}")
        } else {
            format!("/repos/{path}")
        };
        Project::new(name, root, Some("main".into())).unwrap()
    }

    #[tokio::test]
    async fn insert_then_get_round_trips() {
        let (_dir, _db, repo) = repo().await;
        let p = project("verity", "verity");
        repo.insert(&p).await.unwrap();

        let loaded = repo.get(p.id).await.unwrap().unwrap();
        // RFC3339 with micros truncates sub-microsecond precision.
        assert_eq!(loaded.id, p.id);
        assert_eq!(loaded.name, p.name);
        assert_eq!(loaded.root_path, p.root_path);
        assert_eq!(loaded.default_branch, p.default_branch);
        assert_eq!(
            loaded.created_at.timestamp_micros(),
            p.created_at.timestamp_micros()
        );
    }

    #[tokio::test]
    async fn get_missing_returns_none() {
        let (_dir, _db, repo) = repo().await;
        assert!(repo.get(Uuid::new_v4()).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn duplicate_root_path_is_rejected() {
        let (_dir, _db, repo) = repo().await;
        repo.insert(&project("a", "same")).await.unwrap();
        let err = repo.insert(&project("b", "same")).await.unwrap_err();
        assert!(matches!(err, StorageError::DuplicateProject(_)));
    }

    #[tokio::test]
    async fn duplicate_root_path_ignores_case() {
        let (_dir, _db, repo) = repo().await;
        repo.insert(&project("a", "Verity")).await.unwrap();
        let err = repo.insert(&project("b", "verity")).await.unwrap_err();
        assert!(matches!(err, StorageError::DuplicateProject(_)));
    }

    #[tokio::test]
    async fn find_by_root_path_matches_case_insensitively() {
        let (_dir, _db, repo) = repo().await;
        let p = project("a", "Verity");
        repo.insert(&p).await.unwrap();

        let found = repo
            .find_by_root_path(&project("x", "verity").root_path)
            .await
            .unwrap();
        assert_eq!(found.map(|f| f.id), Some(p.id));
    }

    #[tokio::test]
    async fn list_returns_newest_first() {
        let (_dir, _db, repo) = repo().await;
        let mut older = project("older", "older");
        older.created_at -= chrono::Duration::seconds(60);
        let newer = project("newer", "newer");
        repo.insert(&older).await.unwrap();
        repo.insert(&newer).await.unwrap();

        let names: Vec<_> = repo
            .list()
            .await
            .unwrap()
            .into_iter()
            .map(|p| p.name)
            .collect();
        assert_eq!(names, ["newer", "older"]);
    }

    #[tokio::test]
    async fn data_survives_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.db");
        let p = project("verity", "verity");

        let db = Database::open(&path).await.unwrap();
        ProjectRepository::new(&db).insert(&p).await.unwrap();
        db.close().await;

        let db = Database::open(&path).await.unwrap();
        let loaded = ProjectRepository::new(&db).get(p.id).await.unwrap();
        assert_eq!(loaded.map(|l| l.id), Some(p.id));
    }
}
