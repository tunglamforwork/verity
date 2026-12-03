use std::collections::BTreeMap;

use sqlx::{Row, SqlitePool, sqlite::SqliteRow};
use uuid::Uuid;
use verity_domain::{Evidence, EvidenceKind, EvidenceSource};

use crate::codec::{fmt_ts, parse_enum, parse_ts, parse_uuid};
use crate::database::Database;
use crate::error::{StorageError, StorageResult};

// A macro rather than a `const`, so `concat!` keeps every query a literal.
macro_rules! columns {
    () => {
        "id, task_id, run_id, check_id, change_set_id, kind, storage_path, sha256, size_bytes, \
         metadata, captured_at"
    };
}

/// Records of stored evidence files. Rows are written once and never
/// updated: the hash is what the file had when it was captured.
#[derive(Debug, Clone)]
pub struct EvidenceRepository {
    pool: SqlitePool,
}

impl EvidenceRepository {
    pub fn new(db: &Database) -> Self {
        Self {
            pool: db.pool().clone(),
        }
    }

    pub async fn insert(&self, e: &Evidence) -> StorageResult<()> {
        let metadata = serde_json::to_string(&e.metadata)
            .map_err(|err| StorageError::CorruptData(format!("evidence metadata: {err}")))?;
        let size = i64::try_from(e.size_bytes)
            .map_err(|_| StorageError::CorruptData(format!("evidence size {}", e.size_bytes)))?;
        sqlx::query(
            "INSERT INTO evidence (id, task_id, run_id, check_id, change_set_id, kind, \
                 storage_path, sha256, size_bytes, metadata, captured_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        )
        .bind(e.id.to_string())
        .bind(e.task_id.to_string())
        .bind(e.source.run_id().map(|id| id.to_string()))
        .bind(e.source.check_id().map(|id| id.to_string()))
        .bind(e.source.change_set_id().map(|id| id.to_string()))
        .bind(e.kind.as_str())
        .bind(&e.storage_path)
        .bind(&e.sha256)
        .bind(size)
        .bind(metadata)
        .bind(fmt_ts(e.captured_at))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn get(&self, id: Uuid) -> StorageResult<Option<Evidence>> {
        sqlx::query(concat!(
            "SELECT ",
            columns!(),
            " FROM evidence WHERE id = ?1"
        ))
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?
        .as_ref()
        .map(from_row)
        .transpose()
    }

    /// Everything a run produced (its checks' files and its manifest), in
    /// capture order.
    pub async fn list_by_run(&self, run_id: Uuid) -> StorageResult<Vec<Evidence>> {
        sqlx::query(concat!(
            "SELECT ",
            columns!(),
            " FROM evidence WHERE run_id = ?1 ORDER BY captured_at, storage_path"
        ))
        .bind(run_id.to_string())
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(from_row)
        .collect()
    }

    pub async fn list_by_change_set(&self, change_set_id: Uuid) -> StorageResult<Vec<Evidence>> {
        sqlx::query(concat!(
            "SELECT ",
            columns!(),
            " FROM evidence WHERE change_set_id = ?1 ORDER BY captured_at, storage_path"
        ))
        .bind(change_set_id.to_string())
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(from_row)
        .collect()
    }
}

fn from_row(row: &SqliteRow) -> StorageResult<Evidence> {
    let opt_uuid = |col: &str| -> StorageResult<Option<Uuid>> {
        row.try_get::<Option<String>, _>(col)?
            .map(|s| parse_uuid(s, col))
            .transpose()
    };
    let (run, check, change_set) = (
        opt_uuid("run_id")?,
        opt_uuid("check_id")?,
        opt_uuid("change_set_id")?,
    );
    let source = match (run, check, change_set) {
        (Some(run_id), Some(check_id), None) => EvidenceSource::Check { run_id, check_id },
        (Some(run_id), None, None) => EvidenceSource::Run { run_id },
        (None, None, Some(change_set_id)) => EvidenceSource::ChangeSet { change_set_id },
        _ => return Err(StorageError::CorruptData("evidence source".into())),
    };
    let kind: String = row.try_get("kind")?;
    let size: i64 = row.try_get("size_bytes")?;
    let metadata: String = row.try_get("metadata")?;
    let metadata: BTreeMap<String, String> = serde_json::from_str(&metadata)
        .map_err(|e| StorageError::CorruptData(format!("evidence metadata: {e}")))?;
    Ok(Evidence::from_parts(
        parse_uuid(row.try_get("id")?, "evidence id")?,
        parse_uuid(row.try_get("task_id")?, "evidence task id")?,
        source,
        parse_enum(&kind, "evidence kind", EvidenceKind::parse)?,
        row.try_get("storage_path")?,
        row.try_get("sha256")?,
        u64::try_from(size).map_err(|_| StorageError::CorruptData(format!("size {size}")))?,
        metadata,
        parse_ts(&row.try_get::<String, _>("captured_at")?, "captured_at")?,
    )?)
}

#[cfg(test)]
mod tests {
    use verity_domain::{ChangeSet, IsolationMode, VerificationRun};

    use super::*;
    use crate::runs::tests::plan;
    use crate::sessions::tests::{fixture, session};
    use crate::{ChangeSetRepository, RunRepository, SessionRepository};

    const HASH: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
    const TREE: &str = "89abcdef0123456789abcdef0123456789abcdef";

    fn evidence(task: Uuid, source: EvidenceSource, kind: EvidenceKind, path: &str) -> Evidence {
        let metadata = BTreeMap::from([("program".to_owned(), "pnpm ü".to_owned())]);
        Evidence::capture(task, source, kind, path.into(), HASH.into(), 5, metadata).unwrap()
    }

    #[tokio::test]
    async fn evidence_round_trips_for_every_source() {
        let f = fixture().await;
        let run = VerificationRun::queue(
            &f.task,
            None,
            IsolationMode::CurrentDirectory,
            crate::sessions::tests::abs("repo"),
            plan(),
        )
        .unwrap();
        RunRepository::new(&f.db).insert(&run).await.unwrap();
        let s = session(&f.task);
        SessionRepository::new(&f.db).insert(&s).await.unwrap();
        let cs = ChangeSet::capture(&f.task, &s, TREE.into(), vec![]).unwrap();
        ChangeSetRepository::new(&f.db).insert(&cs).await.unwrap();

        let repo = EvidenceRepository::new(&f.db);
        let check = evidence(
            f.task.id,
            EvidenceSource::Check {
                run_id: run.id,
                check_id: run.checks[0].id,
            },
            EvidenceKind::GitDiff,
            "t/r/01-git-diff.patch",
        );
        let manifest = evidence(
            f.task.id,
            EvidenceSource::Run { run_id: run.id },
            EvidenceKind::Manifest,
            "t/r/manifest.json",
        );
        let patch = evidence(
            f.task.id,
            EvidenceSource::ChangeSet {
                change_set_id: cs.id,
            },
            EvidenceKind::ChangeSetPatch,
            "t/change-sets/x.patch",
        );
        for e in [&check, &manifest, &patch] {
            repo.insert(e).await.unwrap();
        }

        assert_eq!(repo.get(check.id).await.unwrap().as_ref(), Some(&check));
        assert_eq!(repo.get(Uuid::new_v4()).await.unwrap(), None);
        let by_run = repo.list_by_run(run.id).await.unwrap();
        assert_eq!(by_run.len(), 2);
        assert!(by_run.contains(&check) && by_run.contains(&manifest));
        assert_eq!(repo.list_by_change_set(cs.id).await.unwrap(), vec![patch]);
    }

    #[tokio::test]
    async fn a_storage_path_is_used_once_and_sources_must_exist() {
        let f = fixture().await;
        let repo = EvidenceRepository::new(&f.db);
        let missing_run = evidence(
            f.task.id,
            EvidenceSource::Run {
                run_id: Uuid::new_v4(),
            },
            EvidenceKind::Manifest,
            "a/manifest.json",
        );
        assert!(matches!(
            repo.insert(&missing_run).await.unwrap_err(),
            StorageError::Database(_)
        ));

        let run = VerificationRun::queue(
            &f.task,
            None,
            IsolationMode::CurrentDirectory,
            crate::sessions::tests::abs("repo"),
            plan(),
        )
        .unwrap();
        RunRepository::new(&f.db).insert(&run).await.unwrap();
        let first = evidence(
            f.task.id,
            EvidenceSource::Run { run_id: run.id },
            EvidenceKind::Manifest,
            "a/manifest.json",
        );
        repo.insert(&first).await.unwrap();
        let again = evidence(
            f.task.id,
            EvidenceSource::Run { run_id: run.id },
            EvidenceKind::Manifest,
            "a/manifest.json",
        );
        assert!(repo.insert(&again).await.is_err());
    }

    #[tokio::test]
    async fn corrupt_rows_are_reported_not_panicked() {
        let f = fixture().await;
        let run = VerificationRun::queue(
            &f.task,
            None,
            IsolationMode::CurrentDirectory,
            crate::sessions::tests::abs("repo"),
            plan(),
        )
        .unwrap();
        RunRepository::new(&f.db).insert(&run).await.unwrap();
        let repo = EvidenceRepository::new(&f.db);
        let e = evidence(
            f.task.id,
            EvidenceSource::Run { run_id: run.id },
            EvidenceKind::Manifest,
            "a/manifest.json",
        );
        repo.insert(&e).await.unwrap();

        sqlx::query("UPDATE evidence SET storage_path = '../escape'")
            .execute(f.db.pool())
            .await
            .unwrap();
        assert!(matches!(
            repo.get(e.id).await.unwrap_err(),
            StorageError::Domain(_)
        ));
        sqlx::query("UPDATE evidence SET storage_path = 'a/b', metadata = 'nope'")
            .execute(f.db.pool())
            .await
            .unwrap();
        assert!(matches!(
            repo.get(e.id).await.unwrap_err(),
            StorageError::CorruptData(_)
        ));
    }
}
