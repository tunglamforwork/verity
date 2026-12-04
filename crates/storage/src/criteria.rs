use std::collections::HashMap;

use sqlx::{Row, SqlitePool, sqlite::SqliteRow};
use uuid::Uuid;
use verity_domain::{CheckKind, CheckTarget, CriterionReview, ReviewOutcome, VerificationMethod};

use crate::codec::{fmt_ts, parse_enum, parse_ts, parse_uuid};
use crate::database::Database;
use crate::error::{StorageError, StorageResult};

/// Which checks support each acceptance criterion, and reviewers'
/// decisions on criteria per run.
#[derive(Debug, Clone)]
pub struct CriterionRepository {
    pool: SqlitePool,
}

impl CriterionRepository {
    pub fn new(db: &Database) -> Self {
        Self {
            pool: db.pool().clone(),
        }
    }

    /// Replace a criterion's mapped checks with `targets`, in that order.
    pub async fn set_checks(
        &self,
        criterion_id: Uuid,
        targets: &[CheckTarget],
    ) -> StorageResult<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM criterion_checks WHERE criterion_id = ?1")
            .bind(criterion_id.to_string())
            .execute(&mut *tx)
            .await?;
        for (position, t) in targets.iter().enumerate() {
            let (command, builtin) = match t {
                CheckTarget::Command(id) => (Some(id.to_string()), None),
                CheckTarget::Builtin(kind) => (None, Some(kind.as_str())),
            };
            sqlx::query(
                "INSERT INTO criterion_checks (criterion_id, command_id, builtin, position) \
                 VALUES (?1, ?2, ?3, ?4)",
            )
            .bind(criterion_id.to_string())
            .bind(command)
            .bind(builtin)
            .bind(position as i64)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// The mapped checks of every criterion of a task that has any, in
    /// order.
    pub async fn checks_by_task(
        &self,
        task_id: Uuid,
    ) -> StorageResult<HashMap<Uuid, Vec<CheckTarget>>> {
        let rows = sqlx::query(
            "SELECT m.criterion_id, m.command_id, m.builtin \
             FROM criterion_checks m JOIN acceptance_criteria c ON c.id = m.criterion_id \
             WHERE c.task_id = ?1 ORDER BY m.criterion_id, m.position",
        )
        .bind(task_id.to_string())
        .fetch_all(&self.pool)
        .await?;
        let mut out: HashMap<Uuid, Vec<CheckTarget>> = HashMap::new();
        for row in &rows {
            let criterion = parse_uuid(row.try_get("criterion_id")?, "mapped criterion id")?;
            out.entry(criterion)
                .or_default()
                .push(target_from_row(row)?);
        }
        Ok(out)
    }

    pub async fn insert_review(&self, r: &CriterionReview) -> StorageResult<()> {
        sqlx::query(
            "INSERT INTO criterion_reviews (id, run_id, criterion_id, outcome, note, \
                 criterion_description, verification_method, reviewed_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )
        .bind(r.id.to_string())
        .bind(r.run_id.to_string())
        .bind(r.criterion_id.to_string())
        .bind(r.outcome.as_str())
        .bind(&r.note)
        .bind(&r.criterion_description)
        .bind(r.verification_method.as_str())
        .bind(fmt_ts(r.reviewed_at))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Every review of a run, oldest first.
    pub async fn reviews_by_run(&self, run_id: Uuid) -> StorageResult<Vec<CriterionReview>> {
        sqlx::query(
            "SELECT id, run_id, criterion_id, outcome, note, criterion_description, \
                    verification_method, reviewed_at \
             FROM criterion_reviews WHERE run_id = ?1 ORDER BY reviewed_at, rowid",
        )
        .bind(run_id.to_string())
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(review_from_row)
        .collect()
    }

    /// The review that counts for each criterion of a run: its latest.
    pub async fn latest_reviews(
        &self,
        run_id: Uuid,
    ) -> StorageResult<HashMap<Uuid, CriterionReview>> {
        Ok(self
            .reviews_by_run(run_id)
            .await?
            .into_iter()
            .map(|r| (r.criterion_id, r))
            .collect())
    }
}

fn target_from_row(row: &SqliteRow) -> StorageResult<CheckTarget> {
    let command: Option<String> = row.try_get("command_id")?;
    let builtin: Option<String> = row.try_get("builtin")?;
    match (command, builtin) {
        (Some(id), None) => Ok(CheckTarget::Command(parse_uuid(id, "mapped command id")?)),
        (None, Some(kind)) => {
            let kind = parse_enum(&kind, "mapped check kind", CheckKind::parse)?;
            Ok(CheckTarget::builtin(kind)?)
        }
        _ => Err(StorageError::CorruptData(
            "a criterion mapping names neither or both of a command and a built-in check".into(),
        )),
    }
}

fn review_from_row(row: &SqliteRow) -> StorageResult<CriterionReview> {
    let outcome: String = row.try_get("outcome")?;
    let method: String = row.try_get("verification_method")?;
    let note: String = row.try_get("note")?;
    if note.trim().is_empty() {
        return Err(StorageError::CorruptData("review without a note".into()));
    }
    Ok(CriterionReview {
        id: parse_uuid(row.try_get("id")?, "review id")?,
        run_id: parse_uuid(row.try_get("run_id")?, "review run id")?,
        criterion_id: parse_uuid(row.try_get("criterion_id")?, "review criterion id")?,
        outcome: parse_enum(&outcome, "review outcome", ReviewOutcome::parse)?,
        note,
        criterion_description: row.try_get("criterion_description")?,
        verification_method: parse_enum(&method, "verification method", VerificationMethod::parse)?,
        reviewed_at: parse_ts(&row.try_get::<String, _>("reviewed_at")?, "reviewed_at")?,
    })
}

#[cfg(test)]
mod tests {
    use verity_domain::{
        CommandDraft, CriterionDraft, IsolationMode, RunStatus, VerificationProfile,
        VerificationRun,
    };

    use super::*;
    use crate::runs::tests::plan;
    use crate::sessions::tests::{abs, fixture};
    use crate::{ProfileRepository, RunRepository, TaskRepository};

    fn draft(name: &str) -> CommandDraft {
        CommandDraft {
            id: None,
            name: name.into(),
            kind: verity_domain::CheckKind::Test,
            program: "pnpm".into(),
            args: vec![name.into()],
            working_dir: None,
            timeout_secs: 60,
        }
    }

    #[tokio::test]
    async fn mappings_round_trip_in_order_and_are_replaced_whole() {
        let f = fixture().await;
        let profiles = ProfileRepository::new(&f.db);
        let p =
            VerificationProfile::new(f.task.project_id, "p", vec![draft("a"), draft("b")]).unwrap();
        profiles.insert(&p).await.unwrap();
        let repo = CriterionRepository::new(&f.db);
        let c = f.task.criteria[0].id;
        let targets = vec![
            CheckTarget::Command(p.commands[1].id),
            CheckTarget::Builtin(verity_domain::CheckKind::GitDiff),
            CheckTarget::Command(p.commands[0].id),
        ];
        repo.set_checks(c, &targets).await.unwrap();
        assert_eq!(repo.checks_by_task(f.task.id).await.unwrap()[&c], targets);

        repo.set_checks(c, &targets[1..2]).await.unwrap();
        assert_eq!(
            repo.checks_by_task(f.task.id).await.unwrap()[&c],
            &targets[1..2]
        );
        repo.set_checks(c, &[]).await.unwrap();
        assert!(repo.checks_by_task(f.task.id).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn mappings_survive_profile_edits_but_not_removed_commands() {
        let f = fixture().await;
        let profiles = ProfileRepository::new(&f.db);
        let mut p =
            VerificationProfile::new(f.task.project_id, "p", vec![draft("a"), draft("b")]).unwrap();
        profiles.insert(&p).await.unwrap();
        let repo = CriterionRepository::new(&f.db);
        let c = f.task.criteria[0].id;
        let (a, b) = (p.commands[0].id, p.commands[1].id);
        repo.set_checks(c, &[CheckTarget::Command(a), CheckTarget::Command(b)])
            .await
            .unwrap();

        // Reorder and rename `b`, drop `a`, add `c`.
        let mut keep = draft("b renamed");
        keep.id = Some(b);
        p.update("p", vec![draft("c"), keep]).unwrap();
        profiles.save(&p).await.unwrap();
        assert_eq!(profiles.get(p.id).await.unwrap().unwrap(), p);
        assert_eq!(
            repo.checks_by_task(f.task.id).await.unwrap()[&c],
            [CheckTarget::Command(b)]
        );

        // Deleting the profile removes the rest.
        profiles.delete(p.id).await.unwrap();
        assert!(repo.checks_by_task(f.task.id).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn removing_a_criterion_removes_its_mapping_and_reviews() {
        let f = fixture().await;
        let repo = CriterionRepository::new(&f.db);
        let runs = RunRepository::new(&f.db);
        let mut task = f.task.clone();
        let c = task.criteria[0].clone();
        repo.set_checks(
            c.id,
            &[CheckTarget::Builtin(verity_domain::CheckKind::GitDiff)],
        )
        .await
        .unwrap();
        let mut run =
            VerificationRun::queue(&task, None, IsolationMode::Worktree, abs("repo"), plan())
                .unwrap();
        runs.insert(&run).await.unwrap();
        run.finish(RunStatus::Cancelled, None).unwrap();
        let review = CriterionReview::new(&run, &c, ReviewOutcome::Passed, "fine").unwrap();
        repo.insert_review(&review).await.unwrap();

        task.update(
            "t",
            "",
            vec![CriterionDraft::new(
                "replacement",
                VerificationMethod::Manual,
            )],
        )
        .unwrap();
        TaskRepository::new(&f.db).save(&task).await.unwrap();
        assert!(repo.checks_by_task(task.id).await.unwrap().is_empty());
        assert!(repo.reviews_by_run(run.id).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn the_latest_review_counts_and_history_is_kept() {
        let f = fixture().await;
        let repo = CriterionRepository::new(&f.db);
        let runs = RunRepository::new(&f.db);
        let c = f.task.criteria[0].clone();
        let mut run =
            VerificationRun::queue(&f.task, None, IsolationMode::Worktree, abs("repo"), plan())
                .unwrap();
        runs.insert(&run).await.unwrap();
        run.finish(RunStatus::Failed, Some("x".into())).unwrap();

        let first = CriterionReview::new(&run, &c, ReviewOutcome::Failed, "broken ü").unwrap();
        let mut second = CriterionReview::new(&run, &c, ReviewOutcome::Passed, "fixed").unwrap();
        // Same timestamp: insertion order decides.
        second.reviewed_at = first.reviewed_at;
        repo.insert_review(&first).await.unwrap();
        repo.insert_review(&second).await.unwrap();

        assert_eq!(
            repo.reviews_by_run(run.id).await.unwrap(),
            vec![first, second.clone()]
        );
        assert_eq!(repo.latest_reviews(run.id).await.unwrap()[&c.id], second);
    }

    #[tokio::test]
    async fn corrupt_rows_are_reported() {
        let f = fixture().await;
        let repo = CriterionRepository::new(&f.db);
        let runs = RunRepository::new(&f.db);
        let mut run =
            VerificationRun::queue(&f.task, None, IsolationMode::Worktree, abs("repo"), plan())
                .unwrap();
        runs.insert(&run).await.unwrap();
        run.finish(RunStatus::Cancelled, None).unwrap();
        let review =
            CriterionReview::new(&run, &f.task.criteria[0], ReviewOutcome::Passed, "ok").unwrap();
        repo.insert_review(&review).await.unwrap();
        sqlx::query("UPDATE criterion_reviews SET reviewed_at = 'yesterday'")
            .execute(f.db.pool())
            .await
            .unwrap();
        assert!(matches!(
            repo.reviews_by_run(run.id).await,
            Err(StorageError::CorruptData(_))
        ));
    }
}
