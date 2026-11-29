use std::collections::HashMap;

use sqlx::{Row, SqlitePool, sqlite::SqliteRow};
use uuid::Uuid;
use verity_domain::{ChangeKind, ChangeSet, ChangedFile};

use crate::codec::{fmt_ts, parse_enum, parse_ts, parse_uuid};
use crate::database::Database;
use crate::error::{StorageError, StorageResult};

/// Persists captured change sets with their changed files. Change sets are
/// immutable once written: a new capture is a new change set.
#[derive(Debug, Clone)]
pub struct ChangeSetRepository {
    pool: SqlitePool,
}

impl ChangeSetRepository {
    pub fn new(db: &Database) -> Self {
        Self {
            pool: db.pool().clone(),
        }
    }

    /// Insert a change set and all its files in one transaction.
    pub async fn insert(&self, change_set: &ChangeSet) -> StorageResult<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "INSERT INTO change_sets (id, session_id, base_commit, snapshot_tree, captured_at) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )
        .bind(change_set.id.to_string())
        .bind(change_set.session_id.to_string())
        .bind(change_set.base_commit.as_deref())
        .bind(&change_set.snapshot_tree)
        .bind(fmt_ts(change_set.captured_at))
        .execute(&mut *tx)
        .await?;
        for file in &change_set.files {
            sqlx::query(
                "INSERT INTO changed_files \
                     (change_set_id, path, old_path, kind, additions, deletions) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )
            .bind(change_set.id.to_string())
            .bind(&file.path)
            .bind(file.old_path.as_deref())
            .bind(file.kind.as_str())
            .bind(file.additions.map(to_i64).transpose()?)
            .bind(file.deletions.map(to_i64).transpose()?)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn get(&self, id: Uuid) -> StorageResult<Option<ChangeSet>> {
        let Some(row) = sqlx::query(
            "SELECT id, session_id, base_commit, snapshot_tree, captured_at \
             FROM change_sets WHERE id = ?1",
        )
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?
        else {
            return Ok(None);
        };
        let files = sqlx::query(
            "SELECT change_set_id, path, old_path, kind, additions, deletions \
             FROM changed_files WHERE change_set_id = ?1",
        )
        .bind(id.to_string())
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(|r| file_from_row(r).map(|(_, f)| f))
        .collect::<StorageResult<Vec<_>>>()?;
        change_set_from_row(&row, files).map(Some)
    }

    /// A session's change sets, most recent capture first.
    pub async fn list_by_session(&self, session_id: Uuid) -> StorageResult<Vec<ChangeSet>> {
        let rows = sqlx::query(
            "SELECT id, session_id, base_commit, snapshot_tree, captured_at \
             FROM change_sets WHERE session_id = ?1 ORDER BY captured_at DESC, id",
        )
        .bind(session_id.to_string())
        .fetch_all(&self.pool)
        .await?;
        let file_rows = sqlx::query(
            "SELECT f.change_set_id, f.path, f.old_path, f.kind, f.additions, f.deletions \
             FROM changed_files f JOIN change_sets c ON c.id = f.change_set_id \
             WHERE c.session_id = ?1",
        )
        .bind(session_id.to_string())
        .fetch_all(&self.pool)
        .await?;
        let mut by_set: HashMap<Uuid, Vec<ChangedFile>> = HashMap::new();
        for row in &file_rows {
            let (set, file) = file_from_row(row)?;
            by_set.entry(set).or_default().push(file);
        }
        rows.iter()
            .map(|row| {
                let id = parse_uuid(row.try_get("id")?, "change set id")?;
                change_set_from_row(row, by_set.remove(&id).unwrap_or_default())
            })
            .collect()
    }
}

fn to_i64(n: u64) -> StorageResult<i64> {
    i64::try_from(n).map_err(|_| StorageError::CorruptData(format!("line count {n} too large")))
}

fn to_u64(n: Option<i64>, what: &str) -> StorageResult<Option<u64>> {
    n.map(|n| u64::try_from(n).map_err(|_| StorageError::CorruptData(format!("{what} `{n}`"))))
        .transpose()
}

fn change_set_from_row(row: &SqliteRow, files: Vec<ChangedFile>) -> StorageResult<ChangeSet> {
    Ok(ChangeSet::from_parts(
        parse_uuid(row.try_get("id")?, "change set id")?,
        parse_uuid(row.try_get("session_id")?, "change set session id")?,
        row.try_get("base_commit")?,
        row.try_get("snapshot_tree")?,
        // `from_parts` sorts by path.
        files,
        parse_ts(&row.try_get::<String, _>("captured_at")?, "captured_at")?,
    )?)
}

fn file_from_row(row: &SqliteRow) -> StorageResult<(Uuid, ChangedFile)> {
    let kind: String = row.try_get("kind")?;
    Ok((
        parse_uuid(row.try_get("change_set_id")?, "changed file change set id")?,
        ChangedFile {
            path: row.try_get("path")?,
            old_path: row.try_get("old_path")?,
            kind: parse_enum(&kind, "change kind", ChangeKind::parse)?,
            additions: to_u64(row.try_get("additions")?, "additions")?,
            deletions: to_u64(row.try_get("deletions")?, "deletions")?,
        },
    ))
}

#[cfg(test)]
mod tests {
    use verity_domain::Task;

    use super::*;
    use crate::SessionRepository;
    use crate::sessions::tests::{fixture, session};

    const TREE: &str = "89abcdef0123456789abcdef0123456789abcdef";

    fn file(path: &str, kind: ChangeKind, old: Option<&str>, counts: Option<u64>) -> ChangedFile {
        ChangedFile {
            path: path.into(),
            old_path: old.map(Into::into),
            kind,
            additions: counts,
            deletions: counts,
        }
    }

    fn change_set(task: &Task, session_id: Uuid, files: Vec<ChangedFile>) -> ChangeSet {
        let mut s = session(task);
        s.id = session_id;
        ChangeSet::capture(task, &s, TREE.into(), files).unwrap()
    }

    #[tokio::test]
    async fn insert_then_get_round_trips_with_files() {
        let f = fixture().await;
        let s = session(&f.task);
        SessionRepository::new(&f.db).insert(&s).await.unwrap();
        let repo = ChangeSetRepository::new(&f.db);
        let cs = change_set(
            &f.task,
            s.id,
            vec![
                file("src/naïve ü.rs", ChangeKind::Modified, None, Some(3)),
                file("b.rs", ChangeKind::Renamed, Some("a.rs"), Some(0)),
                file("img.png", ChangeKind::Added, None, None),
            ],
        );
        repo.insert(&cs).await.unwrap();

        assert_eq!(repo.get(cs.id).await.unwrap(), Some(cs));
        assert_eq!(repo.get(Uuid::new_v4()).await.unwrap(), None);
    }

    #[tokio::test]
    async fn list_by_session_is_scoped_and_newest_first() {
        let f = fixture().await;
        let sessions = SessionRepository::new(&f.db);
        let (s1, s2) = (session(&f.task), session(&f.task));
        sessions.insert(&s1).await.unwrap();
        sessions.insert(&s2).await.unwrap();
        let repo = ChangeSetRepository::new(&f.db);

        let mut older = change_set(
            &f.task,
            s1.id,
            vec![file("a", ChangeKind::Added, None, Some(1))],
        );
        older.captured_at -= chrono::Duration::seconds(60);
        let newer = change_set(&f.task, s1.id, vec![]);
        let other = change_set(
            &f.task,
            s2.id,
            vec![file("z", ChangeKind::Deleted, None, Some(2))],
        );
        for cs in [&older, &newer, &other] {
            repo.insert(cs).await.unwrap();
        }

        assert_eq!(
            repo.list_by_session(s1.id).await.unwrap(),
            vec![newer, older]
        );
        assert_eq!(repo.list_by_session(s2.id).await.unwrap(), vec![other]);
    }

    #[tokio::test]
    async fn insert_is_all_or_nothing() {
        let f = fixture().await;
        let s = session(&f.task);
        SessionRepository::new(&f.db).insert(&s).await.unwrap();
        let repo = ChangeSetRepository::new(&f.db);
        let mut cs = change_set(
            &f.task,
            s.id,
            vec![file("a", ChangeKind::Added, None, Some(1))],
        );
        // Bypass the domain's duplicate check to force a primary-key failure
        // on the second file row.
        cs.files.push(cs.files[0].clone());

        assert!(repo.insert(&cs).await.is_err());
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM change_sets")
            .fetch_one(f.db.pool())
            .await
            .unwrap();
        assert_eq!(count, 0);
    }

    #[tokio::test]
    async fn insert_requires_an_existing_session() {
        let f = fixture().await;
        let cs = change_set(&f.task, Uuid::new_v4(), vec![]);
        assert!(matches!(
            ChangeSetRepository::new(&f.db)
                .insert(&cs)
                .await
                .unwrap_err(),
            StorageError::Database(_)
        ));
    }

    #[tokio::test]
    async fn corrupt_rows_are_reported_not_panicked() {
        let f = fixture().await;
        let s = session(&f.task);
        SessionRepository::new(&f.db).insert(&s).await.unwrap();
        let repo = ChangeSetRepository::new(&f.db);
        let cs = change_set(
            &f.task,
            s.id,
            vec![file("a", ChangeKind::Added, None, Some(1))],
        );
        repo.insert(&cs).await.unwrap();

        sqlx::query("UPDATE changed_files SET path = '../escape'")
            .execute(f.db.pool())
            .await
            .unwrap();
        assert!(matches!(
            repo.get(cs.id).await.unwrap_err(),
            StorageError::Domain(_)
        ));
    }
}
