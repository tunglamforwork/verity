use std::path::PathBuf;

use sqlx::{Row, SqlitePool, sqlite::SqliteRow};
use uuid::Uuid;
use verity_domain::{AgentSession, AgentType, AttributionConfidence, SessionOrigin, SessionStatus};

use crate::codec::{fmt_ts, parse_enum, parse_opt_ts, parse_ts, parse_uuid, path_to_str};
use crate::database::Database;
use crate::error::{StorageError, StorageResult};

#[derive(Debug, Clone)]
pub struct SessionRepository {
    pool: SqlitePool,
}

impl SessionRepository {
    pub fn new(db: &Database) -> Self {
        Self {
            pool: db.pool().clone(),
        }
    }

    pub async fn insert(&self, session: &AgentSession) -> StorageResult<()> {
        sqlx::query(
            "INSERT INTO agent_sessions (id, task_id, agent_type, working_directory, \
                                         external_id, status, attribution, origin, pid, \
                                         started_at, ended_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        )
        .bind(session.id.to_string())
        .bind(session.task_id.to_string())
        .bind(session.agent_type.as_str())
        .bind(path_to_str(&session.working_directory)?)
        .bind(session.external_id.as_deref())
        .bind(session.status.as_str())
        .bind(session.attribution.as_str())
        .bind(session.origin.kind())
        .bind(session.origin.pid().map(i64::from))
        .bind(fmt_ts(session.started_at))
        .bind(session.ended_at.map(fmt_ts))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Write back the mutable part of a session: its status and end time.
    pub async fn save(&self, session: &AgentSession) -> StorageResult<()> {
        let result = sqlx::query(
            "UPDATE agent_sessions SET status = ?2, ended_at = ?3, external_id = ?4 \
             WHERE id = ?1",
        )
        .bind(session.id.to_string())
        .bind(session.status.as_str())
        .bind(session.ended_at.map(fmt_ts))
        .bind(session.external_id.as_deref())
        .execute(&self.pool)
        .await?;
        if result.rows_affected() == 0 {
            return Err(StorageError::SessionNotFound(session.id));
        }
        Ok(())
    }

    pub async fn get(&self, id: Uuid) -> StorageResult<Option<AgentSession>> {
        sqlx::query(
            "SELECT id, task_id, agent_type, working_directory, external_id, status, \
                    attribution, origin, pid, started_at, ended_at \
             FROM agent_sessions WHERE id = ?1",
        )
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?
        .as_ref()
        .map(session_from_row)
        .transpose()
    }

    /// A task's sessions, most recently started first.
    pub async fn list_by_task(&self, task_id: Uuid) -> StorageResult<Vec<AgentSession>> {
        sqlx::query(
            "SELECT id, task_id, agent_type, working_directory, external_id, status, \
                    attribution, origin, pid, started_at, ended_at \
             FROM agent_sessions WHERE task_id = ?1 ORDER BY started_at DESC, id",
        )
        .bind(task_id.to_string())
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(session_from_row)
        .collect()
    }

    /// Every running session across all tasks, oldest first.
    pub async fn list_running(&self) -> StorageResult<Vec<AgentSession>> {
        sqlx::query(
            "SELECT id, task_id, agent_type, working_directory, external_id, status, \
                    attribution, origin, pid, started_at, ended_at \
             FROM agent_sessions WHERE status = 'running' ORDER BY started_at, id",
        )
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(session_from_row)
        .collect()
    }
}

fn session_from_row(row: &SqliteRow) -> StorageResult<AgentSession> {
    let agent_type: String = row.try_get("agent_type")?;
    let status: String = row.try_get("status")?;
    let attribution: String = row.try_get("attribution")?;
    let origin_kind: String = row.try_get("origin")?;
    let pid = row
        .try_get::<Option<i64>, _>("pid")?
        .map(|p| u32::try_from(p).map_err(|_| StorageError::CorruptData(format!("pid {p}"))))
        .transpose()?;
    let origin = SessionOrigin::parse(&origin_kind, pid).ok_or_else(|| {
        StorageError::CorruptData(format!("session origin {origin_kind:?} with pid {pid:?}"))
    })?;
    Ok(AgentSession::from_parts(
        parse_uuid(row.try_get("id")?, "session id")?,
        parse_uuid(row.try_get("task_id")?, "session task id")?,
        parse_enum(&agent_type, "agent type", AgentType::parse)?,
        PathBuf::from(row.try_get::<String, _>("working_directory")?),
        row.try_get("external_id")?,
        parse_enum(&status, "session status", SessionStatus::parse)?,
        parse_enum(&attribution, "attribution", AttributionConfidence::parse)?,
        origin,
        parse_ts(&row.try_get::<String, _>("started_at")?, "started_at")?,
        parse_opt_ts(row.try_get("ended_at")?, "ended_at")?,
    )?)
}

#[cfg(test)]
pub(crate) mod tests {
    use tempfile::TempDir;
    use verity_domain::{Baseline, CriterionDraft, Project, Task, VerificationMethod};

    use super::*;
    use crate::{ProjectRepository, TaskRepository};

    pub(crate) struct Fixture {
        pub _dir: TempDir,
        pub db: Database,
        pub task: Task,
        pub sessions: SessionRepository,
    }

    pub(crate) fn abs(name: &str) -> PathBuf {
        if cfg!(windows) {
            format!("C:\\repos\\{name}").into()
        } else {
            format!("/repos/{name}").into()
        }
    }

    /// A database holding one project with one active task.
    pub(crate) async fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("app.db")).await.unwrap();
        let project = Project::new("verity", abs("verity"), None).unwrap();
        ProjectRepository::new(&db).insert(&project).await.unwrap();
        let mut task = Task::new(
            project.id,
            "t",
            "",
            vec![CriterionDraft::new("a", VerificationMethod::Automated)],
        )
        .unwrap();
        task.start(Baseline::default()).unwrap();
        TaskRepository::new(&db).insert(&task).await.unwrap();
        Fixture {
            sessions: SessionRepository::new(&db),
            _dir: dir,
            db,
            task,
        }
    }

    pub(crate) fn session(task: &Task) -> AgentSession {
        AgentSession::start(
            task,
            AgentType::ClaudeCode,
            abs("verity wt ü"),
            Some("ext-1".into()),
        )
        .unwrap()
    }

    #[tokio::test]
    async fn insert_get_and_finish_round_trip() {
        let f = fixture().await;
        let mut s = session(&f.task);
        f.sessions.insert(&s).await.unwrap();
        assert_eq!(f.sessions.get(s.id).await.unwrap(), Some(s.clone()));

        s.finish(SessionStatus::Completed).unwrap();
        f.sessions.save(&s).await.unwrap();
        assert_eq!(f.sessions.get(s.id).await.unwrap(), Some(s));
    }

    #[tokio::test]
    async fn detected_origin_and_attribution_round_trip_and_running_are_listed() {
        let f = fixture().await;
        let detected = AgentSession::begin(
            &f.task,
            AgentType::OpenCode,
            abs("wt"),
            None,
            AttributionConfidence::High,
            SessionOrigin::Detected { pid: 4242 },
        )
        .unwrap();
        let mut done = session(&f.task);
        f.sessions.insert(&detected).await.unwrap();
        f.sessions.insert(&done).await.unwrap();
        done.finish(SessionStatus::Completed).unwrap();
        f.sessions.save(&done).await.unwrap();

        assert_eq!(
            f.sessions.get(detected.id).await.unwrap(),
            Some(detected.clone())
        );
        assert_eq!(f.sessions.list_running().await.unwrap(), vec![detected]);
    }

    #[tokio::test]
    async fn list_is_scoped_to_the_task_newest_first() {
        let f = fixture().await;
        let mut older = session(&f.task);
        older.started_at -= chrono::Duration::seconds(60);
        let newer = session(&f.task);
        f.sessions.insert(&older).await.unwrap();
        f.sessions.insert(&newer).await.unwrap();

        assert_eq!(
            f.sessions.list_by_task(f.task.id).await.unwrap(),
            vec![newer, older]
        );
        assert!(
            f.sessions
                .list_by_task(Uuid::new_v4())
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn insert_requires_an_existing_task_and_save_an_existing_session() {
        let f = fixture().await;
        let mut orphan = session(&f.task);
        orphan.task_id = Uuid::new_v4();
        assert!(matches!(
            f.sessions.insert(&orphan).await.unwrap_err(),
            StorageError::Database(_)
        ));
        let ghost = session(&f.task);
        assert!(matches!(
            f.sessions.save(&ghost).await.unwrap_err(),
            StorageError::SessionNotFound(id) if id == ghost.id
        ));
    }

    #[tokio::test]
    async fn corrupt_agent_type_is_reported_not_panicked() {
        let f = fixture().await;
        let s = session(&f.task);
        f.sessions.insert(&s).await.unwrap();
        let mut conn = f.db.pool().acquire().await.unwrap();
        sqlx::query("PRAGMA ignore_check_constraints = ON")
            .execute(&mut *conn)
            .await
            .unwrap();
        sqlx::query("UPDATE agent_sessions SET agent_type = 'bogus' WHERE id = ?1")
            .bind(s.id.to_string())
            .execute(&mut *conn)
            .await
            .unwrap();
        drop(conn);

        assert!(matches!(
            f.sessions.get(s.id).await.unwrap_err(),
            StorageError::CorruptData(_)
        ));
    }
}
