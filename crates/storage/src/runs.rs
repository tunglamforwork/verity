use std::path::PathBuf;

use sqlx::{Row, SqlitePool, sqlite::SqliteRow};
use uuid::Uuid;
use verity_domain::{
    CheckCommand, CheckKind, CheckOutput, CheckStatus, IsolationMode, RunStatus, VerificationCheck,
    VerificationRun,
};

use crate::codec::{fmt_ts, parse_enum, parse_opt_ts, parse_ts, parse_uuid, path_to_str};
use crate::database::Database;
use crate::error::{StorageError, StorageResult};
use crate::profiles::{decode_args, encode_args};

/// Verification runs and their checks. Written as they progress, so a run
/// in progress can be read back at any point.
#[derive(Debug, Clone)]
pub struct RunRepository {
    pool: SqlitePool,
}

impl RunRepository {
    pub fn new(db: &Database) -> Self {
        Self {
            pool: db.pool().clone(),
        }
    }

    /// Insert a new run and all its checks in one transaction.
    pub async fn insert(&self, run: &VerificationRun) -> StorageResult<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "INSERT INTO verification_runs (id, task_id, profile_id, profile_name, isolation_mode, \
                 working_directory, status, error, created_at, started_at, finished_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        )
        .bind(run.id.to_string())
        .bind(run.task_id.to_string())
        .bind(run.profile_id.map(|id| id.to_string()))
        .bind(&run.profile_name)
        .bind(run.isolation_mode.as_str())
        .bind(path_to_str(&run.working_directory)?)
        .bind(run.status.as_str())
        .bind(run.error.as_deref())
        .bind(fmt_ts(run.created_at))
        .bind(run.started_at.map(fmt_ts))
        .bind(run.finished_at.map(fmt_ts))
        .execute(&mut *tx)
        .await?;
        for c in &run.checks {
            let cmd = c.command.as_ref();
            sqlx::query(
                "INSERT INTO verification_checks (id, run_id, position, name, kind, program, args, \
                     working_dir, timeout_secs, command_hash, status, command_id) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            )
            .bind(c.id.to_string())
            .bind(run.id.to_string())
            .bind(i64::from(c.position))
            .bind(&c.name)
            .bind(c.kind.as_str())
            .bind(cmd.map(|x| x.program.as_str()))
            .bind(cmd.map(|x| encode_args(&x.args)).transpose()?)
            .bind(cmd.map(|x| path_to_str(&x.working_dir)).transpose()?)
            .bind(cmd.map(|x| i64::from(x.timeout_secs)))
            .bind(cmd.map(|x| x.hash.as_str()))
            .bind(c.status.as_str())
            .bind(cmd.and_then(|x| x.command_id).map(|id| id.to_string()))
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Write back the run's own status fields and every check that
    /// changed status (used when a run starts or ends).
    pub async fn save(&self, run: &VerificationRun) -> StorageResult<()> {
        let mut tx = self.pool.begin().await?;
        let updated = sqlx::query(
            "UPDATE verification_runs SET status = ?2, error = ?3, started_at = ?4, finished_at = ?5 \
             WHERE id = ?1",
        )
        .bind(run.id.to_string())
        .bind(run.status.as_str())
        .bind(run.error.as_deref())
        .bind(run.started_at.map(fmt_ts))
        .bind(run.finished_at.map(fmt_ts))
        .execute(&mut *tx)
        .await?;
        if updated.rows_affected() == 0 {
            return Err(StorageError::RunNotFound(run.id));
        }
        for c in &run.checks {
            write_check(&mut tx, c).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Write back one check: its status, result and retained output.
    pub async fn save_check(&self, check: &VerificationCheck) -> StorageResult<()> {
        let mut conn = self.pool.acquire().await?;
        write_check(&mut conn, check).await
    }

    /// A run with every check and its retained output.
    pub async fn get(&self, id: Uuid) -> StorageResult<Option<VerificationRun>> {
        let Some(row) = sqlx::query(
            "SELECT id, task_id, profile_id, profile_name, isolation_mode, working_directory, \
                    status, error, created_at, started_at, finished_at \
             FROM verification_runs WHERE id = ?1",
        )
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?
        else {
            return Ok(None);
        };
        let checks = sqlx::query(
            "SELECT id, run_id, position, name, kind, program, args, working_dir, timeout_secs, \
                    command_hash, command_id, status, exit_code, message, stdout, stderr, stdout_bytes, \
                    stderr_bytes, output_truncated, started_at, finished_at \
             FROM verification_checks WHERE run_id = ?1 ORDER BY position",
        )
        .bind(id.to_string())
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(|r| check_from_row(r, true))
        .collect::<StorageResult<Vec<_>>>()?;
        run_from_row(&row, checks).map(Some)
    }

    /// A task's runs, newest first, with their checks but not their output.
    pub async fn list_by_task(&self, task_id: Uuid) -> StorageResult<Vec<VerificationRun>> {
        let rows = sqlx::query(
            "SELECT id, task_id, profile_id, profile_name, isolation_mode, working_directory, \
                    status, error, created_at, started_at, finished_at \
             FROM verification_runs WHERE task_id = ?1 ORDER BY created_at DESC, id",
        )
        .bind(task_id.to_string())
        .fetch_all(&self.pool)
        .await?;
        let checks = sqlx::query(
            "SELECT c.id, c.run_id, c.position, c.name, c.kind, c.program, c.args, c.working_dir, \
                    c.timeout_secs, c.command_hash, c.command_id, c.status, c.exit_code, c.message, \
                    c.started_at, c.finished_at \
             FROM verification_checks c JOIN verification_runs r ON r.id = c.run_id \
             WHERE r.task_id = ?1 ORDER BY c.run_id, c.position",
        )
        .bind(task_id.to_string())
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(|r| check_from_row(r, false))
        .collect::<StorageResult<Vec<_>>>()?;
        rows.iter()
            .map(|row| {
                let id = parse_uuid(row.try_get("id")?, "run id")?;
                let mine = checks.iter().filter(|c| c.run_id == id).cloned().collect();
                run_from_row(row, mine)
            })
            .collect()
    }

    /// Runs that are queued or running, oldest first.
    pub async fn list_active(&self) -> StorageResult<Vec<VerificationRun>> {
        let ids: Vec<String> = sqlx::query_scalar(
            "SELECT id FROM verification_runs WHERE status IN ('queued', 'running') \
             ORDER BY created_at, id",
        )
        .fetch_all(&self.pool)
        .await?;
        let mut out = Vec::new();
        for id in ids {
            if let Some(run) = self.get(parse_uuid(id, "run id")?).await? {
                out.push(run);
            }
        }
        Ok(out)
    }
}

async fn write_check(
    conn: &mut sqlx::SqliteConnection,
    c: &VerificationCheck,
) -> StorageResult<()> {
    let out = c.output.clone().unwrap_or_default();
    sqlx::query(
        "UPDATE verification_checks SET status = ?2, exit_code = ?3, message = ?4, stdout = ?5, \
             stderr = ?6, stdout_bytes = ?7, stderr_bytes = ?8, output_truncated = ?9, \
             started_at = ?10, finished_at = ?11 \
         WHERE id = ?1",
    )
    .bind(c.id.to_string())
    .bind(c.status.as_str())
    .bind(c.exit_code)
    .bind(c.message.as_deref())
    .bind(&out.stdout)
    .bind(&out.stderr)
    .bind(i64::try_from(out.stdout_bytes).unwrap_or(i64::MAX))
    .bind(i64::try_from(out.stderr_bytes).unwrap_or(i64::MAX))
    .bind(out.truncated)
    .bind(c.started_at.map(fmt_ts))
    .bind(c.finished_at.map(fmt_ts))
    .execute(&mut *conn)
    .await?;
    Ok(())
}

fn run_from_row(row: &SqliteRow, checks: Vec<VerificationCheck>) -> StorageResult<VerificationRun> {
    let status: String = row.try_get("status")?;
    let mode: String = row.try_get("isolation_mode")?;
    Ok(VerificationRun {
        id: parse_uuid(row.try_get("id")?, "run id")?,
        task_id: parse_uuid(row.try_get("task_id")?, "run task id")?,
        profile_id: row
            .try_get::<Option<String>, _>("profile_id")?
            .map(|s| parse_uuid(s, "run profile id"))
            .transpose()?,
        profile_name: row.try_get("profile_name")?,
        isolation_mode: parse_enum(&mode, "isolation mode", IsolationMode::parse)?,
        working_directory: PathBuf::from(row.try_get::<String, _>("working_directory")?),
        status: parse_enum(&status, "run status", RunStatus::parse)?,
        error: row.try_get("error")?,
        created_at: parse_ts(&row.try_get::<String, _>("created_at")?, "created_at")?,
        started_at: parse_opt_ts(row.try_get("started_at")?, "started_at")?,
        finished_at: parse_opt_ts(row.try_get("finished_at")?, "finished_at")?,
        checks,
    })
}

fn check_from_row(row: &SqliteRow, with_output: bool) -> StorageResult<VerificationCheck> {
    let kind: String = row.try_get("kind")?;
    let status: String = row.try_get("status")?;
    let program: Option<String> = row.try_get("program")?;
    let command = match program {
        None => None,
        Some(program) => {
            let corrupt = || StorageError::CorruptData("check command is half recorded".into());
            let args: String = row
                .try_get::<Option<String>, _>("args")?
                .ok_or_else(corrupt)?;
            let dir: String = row
                .try_get::<Option<String>, _>("working_dir")?
                .ok_or_else(corrupt)?;
            let timeout: i64 = row
                .try_get::<Option<i64>, _>("timeout_secs")?
                .ok_or_else(corrupt)?;
            Some(CheckCommand {
                program,
                args: decode_args(&args)?,
                working_dir: PathBuf::from(dir),
                timeout_secs: u32::try_from(timeout)
                    .map_err(|_| StorageError::CorruptData(format!("timeout {timeout}")))?,
                hash: row
                    .try_get::<Option<String>, _>("command_hash")?
                    .ok_or_else(corrupt)?,
                command_id: row
                    .try_get::<Option<String>, _>("command_id")?
                    .map(|s| parse_uuid(s, "check command id"))
                    .transpose()?,
            })
        }
    };
    let output = if with_output {
        let bytes = |col: &str| -> StorageResult<u64> {
            let n: i64 = row.try_get(col)?;
            u64::try_from(n).map_err(|_| StorageError::CorruptData(format!("{col} {n}")))
        };
        Some(CheckOutput {
            stdout: row.try_get("stdout")?,
            stderr: row.try_get("stderr")?,
            stdout_bytes: bytes("stdout_bytes")?,
            stderr_bytes: bytes("stderr_bytes")?,
            truncated: row.try_get("output_truncated")?,
        })
    } else {
        None
    };
    let position: i64 = row.try_get("position")?;
    Ok(VerificationCheck {
        id: parse_uuid(row.try_get("id")?, "check id")?,
        run_id: parse_uuid(row.try_get("run_id")?, "check run id")?,
        position: u32::try_from(position)
            .map_err(|_| StorageError::CorruptData(format!("position {position}")))?,
        name: row.try_get("name")?,
        kind: parse_enum(&kind, "check kind", CheckKind::parse)?,
        command,
        status: parse_enum(&status, "check status", CheckStatus::parse)?,
        exit_code: row.try_get("exit_code")?,
        message: row.try_get("message")?,
        output,
        started_at: parse_opt_ts(row.try_get("started_at")?, "started_at")?,
        finished_at: parse_opt_ts(row.try_get("finished_at")?, "finished_at")?,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use verity_domain::{CheckResult, PlannedCheck};

    use super::*;
    use crate::sessions::tests::{abs, fixture};

    pub(crate) fn plan() -> Vec<PlannedCheck> {
        vec![
            PlannedCheck {
                name: "Git diff".into(),
                kind: CheckKind::GitDiff,
                command: None,
            },
            PlannedCheck {
                name: "Tests ü".into(),
                kind: CheckKind::Test,
                command: Some(CheckCommand {
                    program: "pnpm".into(),
                    args: vec!["run".into(), "test".into(), "a b".into()],
                    working_dir: abs("repo"),
                    timeout_secs: 600,
                    hash: "ab".repeat(32),
                    command_id: Some(Uuid::from_u128(7)),
                }),
            },
        ]
    }

    #[tokio::test]
    async fn runs_are_written_as_they_progress_and_read_back() {
        let f = fixture().await;
        let repo = RunRepository::new(&f.db);
        let mut run = VerificationRun::queue(
            &f.task,
            None,
            IsolationMode::CurrentDirectory,
            abs("repo"),
            plan(),
        )
        .unwrap();
        repo.insert(&run).await.unwrap();
        let mut stored = run.clone();
        stored
            .checks
            .iter_mut()
            .for_each(|c| c.output = Some(CheckOutput::default()));
        assert_eq!(repo.get(run.id).await.unwrap().unwrap(), stored);
        assert_eq!(repo.list_active().await.unwrap().len(), 1);

        run.start().unwrap();
        repo.save(&run).await.unwrap();
        run.checks[0].start().unwrap();
        repo.save_check(&run.checks[0]).await.unwrap();
        // Mid-run state is readable.
        let mid = repo.get(run.id).await.unwrap().unwrap();
        assert_eq!(mid.status, RunStatus::Running);
        assert_eq!(mid.checks[0].status, CheckStatus::Running);

        run.checks[0]
            .complete(CheckResult {
                status: CheckStatus::Failed,
                exit_code: Some(2),
                message: Some("exited with code 2".into()),
                output: CheckOutput {
                    stdout: "out é".into(),
                    stderr: "err".into(),
                    stdout_bytes: 7,
                    stderr_bytes: 3,
                    truncated: true,
                },
            })
            .unwrap();
        repo.save_check(&run.checks[0]).await.unwrap();
        run.finish(RunStatus::Cancelled, Some("cancelled".into()))
            .unwrap();
        repo.save(&run).await.unwrap();

        let back = repo.get(run.id).await.unwrap().unwrap();
        let mut expected = run.clone();
        expected.checks[1].output = Some(CheckOutput::default());
        assert_eq!(back, expected);
        assert!(repo.list_active().await.unwrap().is_empty());

        let listed = repo.list_by_task(f.task.id).await.unwrap();
        assert_eq!(listed.len(), 1);
        assert!(listed[0].checks.iter().all(|c| c.output.is_none()));
        assert_eq!(listed[0].checks[0].status, CheckStatus::Failed);
    }

    #[tokio::test]
    async fn saving_an_unknown_run_fails() {
        let f = fixture().await;
        let repo = RunRepository::new(&f.db);
        let run = VerificationRun::queue(&f.task, None, IsolationMode::Worktree, abs("r"), vec![])
            .unwrap();
        assert!(matches!(
            repo.save(&run).await,
            Err(StorageError::RunNotFound(_))
        ));
    }

    #[tokio::test]
    async fn corrupt_rows_are_reported_not_panicked_on() {
        let f = fixture().await;
        let repo = RunRepository::new(&f.db);
        let run = VerificationRun::queue(&f.task, None, IsolationMode::Worktree, abs("r"), plan())
            .unwrap();
        repo.insert(&run).await.unwrap();
        // Bypass the CHECK constraint the way an older or edited file might.
        sqlx::query("PRAGMA ignore_check_constraints = ON")
            .execute(f.db.pool())
            .await
            .unwrap();
        sqlx::query("UPDATE verification_checks SET args = '{' WHERE program IS NOT NULL")
            .execute(f.db.pool())
            .await
            .unwrap();
        assert!(matches!(
            repo.get(run.id).await,
            Err(StorageError::CorruptData(_))
        ));
    }
}
