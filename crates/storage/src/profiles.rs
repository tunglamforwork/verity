use std::collections::HashSet;

use sqlx::{Row, SqliteConnection, SqlitePool, sqlite::SqliteRow};
use uuid::Uuid;
use verity_domain::{Approval, CheckKind, ProfileCommand, VerificationProfile};

use crate::codec::{fmt_ts, parse_enum, parse_opt_ts, parse_ts, parse_uuid};
use crate::database::Database;
use crate::error::{StorageError, StorageResult};

/// Persists the `VerificationProfile` aggregate: a profile row with its
/// commands, written together.
#[derive(Debug, Clone)]
pub struct ProfileRepository {
    pool: SqlitePool,
}

impl ProfileRepository {
    pub fn new(db: &Database) -> Self {
        Self {
            pool: db.pool().clone(),
        }
    }

    /// Insert a new profile and its commands in one transaction. Fails with
    /// `DuplicateProfile` when the project already has one by that name
    /// (compared case-insensitively).
    pub async fn insert(&self, profile: &VerificationProfile) -> StorageResult<()> {
        let mut tx = self.pool.begin().await?;
        let inserted = sqlx::query(
            "INSERT INTO verification_profiles (id, project_id, name, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )
        .bind(profile.id.to_string())
        .bind(profile.project_id.to_string())
        .bind(&profile.name)
        .bind(fmt_ts(profile.created_at))
        .bind(fmt_ts(profile.updated_at))
        .execute(&mut *tx)
        .await;
        duplicate_name(inserted, profile)?;
        write_commands(&mut tx, profile).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Write back an existing profile: its name and its full command list
    /// (ids are kept; kept commands are updated in place, so what refers to
    /// them survives). Fails with `ProfileNotFound` if it was never stored.
    pub async fn save(&self, profile: &VerificationProfile) -> StorageResult<()> {
        let mut tx = self.pool.begin().await?;
        let updated = sqlx::query(
            "UPDATE verification_profiles SET name = ?2, updated_at = ?3 WHERE id = ?1",
        )
        .bind(profile.id.to_string())
        .bind(&profile.name)
        .bind(fmt_ts(profile.updated_at))
        .execute(&mut *tx)
        .await;
        if duplicate_name(updated, profile)?.rows_affected() == 0 {
            return Err(StorageError::ProfileNotFound(profile.id));
        }
        // Update kept commands in place rather than deleting and reinserting
        // them: criteria map to command ids, and a delete would cascade.
        let kept: HashSet<String> = profile.commands.iter().map(|c| c.id.to_string()).collect();
        let stored: Vec<String> =
            sqlx::query_scalar("SELECT id FROM profile_commands WHERE profile_id = ?1")
                .bind(profile.id.to_string())
                .fetch_all(&mut *tx)
                .await?;
        for id in stored.iter().filter(|id| !kept.contains(*id)) {
            sqlx::query("DELETE FROM profile_commands WHERE id = ?1")
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        // Move kept commands out of the way of `UNIQUE (profile_id, position)`
        // before writing their new positions.
        sqlx::query("UPDATE profile_commands SET position = -1 - position WHERE profile_id = ?1")
            .bind(profile.id.to_string())
            .execute(&mut *tx)
            .await?;
        write_commands(&mut tx, profile).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn get(&self, id: Uuid) -> StorageResult<Option<VerificationProfile>> {
        let Some(row) = sqlx::query(
            "SELECT id, project_id, name, created_at, updated_at \
             FROM verification_profiles WHERE id = ?1",
        )
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?
        else {
            return Ok(None);
        };
        let commands = sqlx::query(
            "SELECT id, profile_id, name, kind, program, args, working_dir, timeout_secs, \
                    approved_hash, approved_at \
             FROM profile_commands WHERE profile_id = ?1 ORDER BY position",
        )
        .bind(id.to_string())
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(command_from_row)
        .collect::<StorageResult<Vec<_>>>()?;
        profile_from_row(&row, commands).map(Some)
    }

    /// A project's profiles by name.
    pub async fn list_by_project(
        &self,
        project_id: Uuid,
    ) -> StorageResult<Vec<VerificationProfile>> {
        let ids: Vec<String> = sqlx::query_scalar(
            "SELECT id FROM verification_profiles WHERE project_id = ?1 ORDER BY name, id",
        )
        .bind(project_id.to_string())
        .fetch_all(&self.pool)
        .await?;
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(p) = self.get(parse_uuid(id, "profile id")?).await? {
                out.push(p);
            }
        }
        Ok(out)
    }

    /// Returns whether a profile was deleted. Runs made from it keep its
    /// name and their own copy of each command.
    pub async fn delete(&self, id: Uuid) -> StorageResult<bool> {
        let result = sqlx::query("DELETE FROM verification_profiles WHERE id = ?1")
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected() > 0)
    }
}

fn duplicate_name(
    result: Result<sqlx::sqlite::SqliteQueryResult, sqlx::Error>,
    profile: &VerificationProfile,
) -> StorageResult<sqlx::sqlite::SqliteQueryResult> {
    match result {
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => {
            Err(StorageError::DuplicateProfile(profile.name.clone()))
        }
        other => Ok(other?),
    }
}

async fn write_commands(
    tx: &mut SqliteConnection,
    profile: &VerificationProfile,
) -> StorageResult<()> {
    for (position, c) in profile.commands.iter().enumerate() {
        sqlx::query(
            "INSERT INTO profile_commands (id, profile_id, position, name, kind, program, args, \
                                           working_dir, timeout_secs, approved_hash, approved_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)              ON CONFLICT (id) DO UPDATE SET                  position = excluded.position, name = excluded.name, kind = excluded.kind,                  program = excluded.program, args = excluded.args,                  working_dir = excluded.working_dir, timeout_secs = excluded.timeout_secs,                  approved_hash = excluded.approved_hash, approved_at = excluded.approved_at",
        )
        .bind(c.id.to_string())
        .bind(profile.id.to_string())
        .bind(position as i64)
        .bind(&c.name)
        .bind(c.kind.as_str())
        .bind(&c.program)
        .bind(encode_args(&c.args)?)
        .bind(c.working_dir.as_deref())
        .bind(i64::from(c.timeout_secs))
        .bind(c.approval.as_ref().map(|a| a.hash.as_str()))
        .bind(c.approval.as_ref().map(|a| fmt_ts(a.approved_at)))
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

pub(crate) fn encode_args(args: &[String]) -> StorageResult<String> {
    serde_json::to_string(args).map_err(|e| StorageError::CorruptData(format!("args: {e}")))
}

pub(crate) fn decode_args(raw: &str) -> StorageResult<Vec<String>> {
    serde_json::from_str(raw).map_err(|e| StorageError::CorruptData(format!("args `{raw}`: {e}")))
}

fn command_from_row(row: &SqliteRow) -> StorageResult<ProfileCommand> {
    let kind: String = row.try_get("kind")?;
    let hash: Option<String> = row.try_get("approved_hash")?;
    let approved_at = parse_opt_ts(row.try_get("approved_at")?, "approved_at")?;
    let approval = match (hash, approved_at) {
        (Some(hash), Some(approved_at)) => Some(Approval { hash, approved_at }),
        (None, None) => None,
        _ => return Err(StorageError::CorruptData("half-recorded approval".into())),
    };
    let timeout: i64 = row.try_get("timeout_secs")?;
    let kind = parse_enum(&kind, "command kind", CheckKind::parse)?;
    if kind.is_builtin() {
        return Err(StorageError::CorruptData(format!(
            "profile command of kind {kind}"
        )));
    }
    Ok(ProfileCommand {
        id: parse_uuid(row.try_get("id")?, "command id")?,
        name: row.try_get("name")?,
        kind,
        program: row.try_get("program")?,
        args: decode_args(&row.try_get::<String, _>("args")?)?,
        working_dir: row.try_get("working_dir")?,
        timeout_secs: u32::try_from(timeout)
            .map_err(|_| StorageError::CorruptData(format!("timeout {timeout}")))?,
        approval,
    })
}

fn profile_from_row(
    row: &SqliteRow,
    commands: Vec<ProfileCommand>,
) -> StorageResult<VerificationProfile> {
    Ok(VerificationProfile {
        id: parse_uuid(row.try_get("id")?, "profile id")?,
        project_id: parse_uuid(row.try_get("project_id")?, "profile project id")?,
        name: row.try_get("name")?,
        commands,
        created_at: parse_ts(&row.try_get::<String, _>("created_at")?, "created_at")?,
        updated_at: parse_ts(&row.try_get::<String, _>("updated_at")?, "updated_at")?,
    })
}

#[cfg(test)]
mod tests {
    use verity_domain::{CommandDraft, Project};

    use super::*;
    use crate::ProjectRepository;
    use crate::sessions::tests::{abs, fixture};

    fn draft(name: &str, args: &[&str]) -> CommandDraft {
        CommandDraft {
            id: None,
            name: name.into(),
            kind: CheckKind::Test,
            program: "pnpm".into(),
            args: args.iter().map(|s| (*s).to_owned()).collect(),
            working_dir: Some("web ü".into()),
            timeout_secs: 900,
        }
    }

    #[tokio::test]
    async fn profiles_round_trip_with_commands_in_order_and_approvals() {
        let f = fixture().await;
        let repo = ProfileRepository::new(&f.db);
        let mut p = VerificationProfile::new(
            f.task.project_id,
            "Default",
            vec![
                draft("Tests", &["test", "--", "a b"]),
                draft("Lint", &["lint"]),
            ],
        )
        .unwrap();
        let (id, hash) = (p.commands[1].id, p.commands[1].hash());
        p.approve(id, &hash).unwrap();
        repo.insert(&p).await.unwrap();

        let back = repo.get(p.id).await.unwrap().unwrap();
        assert_eq!(back, p);
        assert!(back.commands[1].is_approved());
        assert!(!back.commands[0].is_approved());
        assert_eq!(repo.list_by_project(p.project_id).await.unwrap(), vec![p]);
    }

    #[tokio::test]
    async fn save_replaces_commands_keeping_ids() {
        let f = fixture().await;
        let repo = ProfileRepository::new(&f.db);
        let mut p = VerificationProfile::new(
            f.task.project_id,
            "p",
            vec![draft("a", &[]), draft("b", &[])],
        )
        .unwrap();
        repo.insert(&p).await.unwrap();

        let mut keep = draft("b renamed", &[]);
        keep.id = Some(p.commands[1].id);
        p.update("p2", vec![keep, draft("c", &["x"])]).unwrap();
        repo.save(&p).await.unwrap();
        assert_eq!(repo.get(p.id).await.unwrap().unwrap(), p);

        let ghost = VerificationProfile::new(f.task.project_id, "ghost", vec![]).unwrap();
        assert!(matches!(
            repo.save(&ghost).await,
            Err(StorageError::ProfileNotFound(_))
        ));
    }

    #[tokio::test]
    async fn names_are_unique_per_project_ignoring_case() {
        let f = fixture().await;
        let repo = ProfileRepository::new(&f.db);
        repo.insert(&VerificationProfile::new(f.task.project_id, "Default", vec![]).unwrap())
            .await
            .unwrap();
        let clash = VerificationProfile::new(f.task.project_id, "default", vec![]).unwrap();
        assert!(matches!(
            repo.insert(&clash).await,
            Err(StorageError::DuplicateProfile(_))
        ));

        let other = Project::new("other", abs("other"), None).unwrap();
        ProjectRepository::new(&f.db).insert(&other).await.unwrap();
        repo.insert(&VerificationProfile::new(other.id, "Default", vec![]).unwrap())
            .await
            .unwrap();
        assert_eq!(repo.list_by_project(other.id).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn delete_removes_commands_too() {
        let f = fixture().await;
        let repo = ProfileRepository::new(&f.db);
        let p = VerificationProfile::new(f.task.project_id, "p", vec![draft("a", &[])]).unwrap();
        repo.insert(&p).await.unwrap();
        assert!(repo.delete(p.id).await.unwrap());
        assert!(!repo.delete(p.id).await.unwrap());
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM profile_commands")
            .fetch_one(f.db.pool())
            .await
            .unwrap();
        assert_eq!(left, 0);
    }

    #[tokio::test]
    async fn corrupt_rows_are_reported_not_panicked_on() {
        let f = fixture().await;
        let repo = ProfileRepository::new(&f.db);
        let p = VerificationProfile::new(f.task.project_id, "p", vec![draft("a", &[])]).unwrap();
        repo.insert(&p).await.unwrap();
        sqlx::query("UPDATE profile_commands SET args = 'not json'")
            .execute(f.db.pool())
            .await
            .unwrap();
        assert!(matches!(
            repo.get(p.id).await,
            Err(StorageError::CorruptData(_))
        ));
    }
}
