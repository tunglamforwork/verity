//! OpenCode: scan for `opencode` processes, then look up the session id.
//!
//! OpenCode keeps no per-process registry, so the process scan is the source
//! of truth for "running" and for the working directory. The session id is
//! looked up, best effort, in OpenCode's database
//! (`$XDG_DATA_HOME/opencode/opencode.db`, by default
//! `~/.local/share/opencode/opencode.db`), opened read-only. Only the
//! `session` table's `id`, `directory` and `time_updated` columns are read;
//! the database also holds account credentials, which Verity never queries.

use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Duration;

use chrono::{DateTime, Utc};
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, Row};
use verity_domain::AgentType;

use crate::process::{self, ProcessInfo};
use crate::{AgentAdapter, AgentResult, DetectedSession, home_dir, same_dir};

/// Recent sessions considered when matching a process to its session.
const RECENT_SESSIONS: i64 = 500;

/// A session last touched this long before its process started is an older
/// session in the same folder, not this one.
const SESSION_SLACK_MS: i64 = 60_000;

#[derive(Debug, Clone)]
pub struct OpenCodeAdapter {
    database: Option<PathBuf>,
}

/// One row of OpenCode's `session` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SessionRow {
    pub id: String,
    pub directory: String,
    /// Milliseconds since the epoch.
    pub time_updated: i64,
}

impl OpenCodeAdapter {
    /// Look session ids up in `database`, or never when `None`.
    pub fn new(database: Option<PathBuf>) -> Self {
        Self { database }
    }

    pub fn for_current_user() -> Self {
        let data_home = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| home_dir().map(|h| h.join(".local").join("share")));
        Self::new(data_home.map(|d| d.join("opencode").join("opencode.db")))
    }

    async fn recent_sessions(&self) -> Vec<SessionRow> {
        let Some(db) = self.database.as_deref().filter(|p| p.is_file()) else {
            return vec![];
        };
        match read_sessions(db).await {
            Ok(rows) => rows,
            Err(err) => {
                tracing::debug!(%err, "could not read OpenCode sessions");
                vec![]
            }
        }
    }
}

impl AgentAdapter for OpenCodeAdapter {
    fn agent_type(&self) -> AgentType {
        AgentType::OpenCode
    }

    async fn detect(&self) -> AgentResult<Vec<DetectedSession>> {
        let running = tokio::task::spawn_blocking(|| {
            process::list(None, |name| process::name_stem_is(name, "opencode"), true)
        })
        .await??;
        if running.is_empty() {
            return Ok(vec![]);
        }
        let sessions = self.recent_sessions().await;
        Ok(match_processes(running, &sessions))
    }
}

async fn read_sessions(db: &Path) -> Result<Vec<SessionRow>, sqlx::Error> {
    let mut conn = SqliteConnectOptions::from_str("sqlite:")?
        .filename(db)
        .read_only(true)
        .busy_timeout(Duration::from_secs(1))
        .connect()
        .await?;
    let rows = sqlx::query(
        "SELECT id, directory, time_updated FROM session \
         WHERE parent_id IS NULL AND time_archived IS NULL \
         ORDER BY time_updated DESC LIMIT ?1",
    )
    .bind(RECENT_SESSIONS)
    .fetch_all(&mut conn)
    .await?;
    rows.iter()
        .map(|r| {
            Ok(SessionRow {
                id: r.try_get("id")?,
                directory: r.try_get("directory")?,
                time_updated: r.try_get("time_updated")?,
            })
        })
        .collect()
}

/// One session per working directory: OpenCode may run several processes
/// (a UI and a server) for one session, so keep the oldest per folder.
pub(crate) fn match_processes(
    mut running: Vec<ProcessInfo>,
    sessions: &[SessionRow],
) -> Vec<DetectedSession> {
    running.sort_by_key(|p| (p.started_at, p.pid));
    let mut found: Vec<DetectedSession> = Vec::new();
    for p in running {
        let Some(cwd) = p.cwd.filter(|c| c.is_absolute()) else {
            continue;
        };
        if found.iter().any(|f| same_dir(&f.working_directory, &cwd)) {
            continue;
        }
        let external_id = pick_session(sessions, &cwd, p.started_at);
        found.push(DetectedSession {
            agent_type: AgentType::OpenCode,
            pid: p.pid,
            working_directory: cwd,
            external_id,
            started_at: Some(p.started_at),
        });
    }
    found
}

/// The most recently updated session in `cwd` that was active after the
/// process started.
pub(crate) fn pick_session(
    sessions: &[SessionRow],
    cwd: &Path,
    process_started: DateTime<Utc>,
) -> Option<String> {
    let since = process_started.timestamp_millis() - SESSION_SLACK_MS;
    sessions
        .iter()
        .filter(|s| s.time_updated >= since && same_dir(Path::new(&s.directory), cwd))
        .max_by_key(|s| s.time_updated)
        .map(|s| s.id.clone())
}

#[cfg(test)]
mod tests {
    use chrono::Duration as ChronoDuration;

    use super::*;

    fn abs(name: &str) -> PathBuf {
        if cfg!(windows) {
            format!(r"D:\work\{name}").into()
        } else {
            format!("/work/{name}").into()
        }
    }

    fn proc(pid: u32, cwd: Option<PathBuf>, started_at: DateTime<Utc>) -> ProcessInfo {
        ProcessInfo {
            pid,
            name: "opencode.exe".into(),
            cwd,
            started_at,
        }
    }

    fn row(id: &str, dir: &Path, at: DateTime<Utc>) -> SessionRow {
        // OpenCode stores forward slashes.
        SessionRow {
            id: id.into(),
            directory: dir.to_string_lossy().replace('\\', "/"),
            time_updated: at.timestamp_millis(),
        }
    }

    #[test]
    fn one_session_per_folder_with_the_session_active_since_start() {
        let now = Utc::now();
        let started = now - ChronoDuration::minutes(10);
        let running = vec![
            proc(20, Some(abs("repo")), started + ChronoDuration::seconds(1)), // child
            proc(10, Some(abs("repo")), started),                              // parent
            proc(30, None, started),                                           // unreadable
            proc(40, Some(abs("other")), started),
        ];
        let sessions = [
            row("ses_old", &abs("repo"), started - ChronoDuration::days(1)),
            row("ses_now", &abs("repo"), now),
            row("ses_mid", &abs("repo"), now - ChronoDuration::minutes(5)),
            row("ses_elsewhere", &abs("third"), now),
        ];

        let found = match_processes(running, &sessions);

        assert_eq!(found.len(), 2);
        let repo = found.iter().find(|f| f.pid == 10).expect("parent kept");
        assert_eq!(repo.external_id.as_deref(), Some("ses_now"));
        let other = found.iter().find(|f| f.pid == 40).unwrap();
        assert_eq!(other.external_id, None, "no session in that folder");
    }

    #[test]
    fn a_session_from_before_the_process_started_is_not_picked() {
        let now = Utc::now();
        let sessions = [row("ses_old", &abs("repo"), now - ChronoDuration::hours(2))];
        assert_eq!(pick_session(&sessions, &abs("repo"), now), None);
    }

    #[tokio::test]
    async fn reads_only_session_rows_from_a_read_only_database() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("opencode.db");
        let mut conn = SqliteConnectOptions::from_str("sqlite:")
            .unwrap()
            .filename(&path)
            .create_if_missing(true)
            .connect()
            .await
            .unwrap();
        sqlx::query(
            "CREATE TABLE session (id TEXT PRIMARY KEY, parent_id TEXT, directory TEXT NOT NULL, \
             time_updated INTEGER NOT NULL, time_archived INTEGER)",
        )
        .execute(&mut conn)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO session VALUES ('ses_a', NULL, 'D:/w/r', 2000, NULL), \
             ('ses_child', 'ses_a', 'D:/w/r', 3000, NULL), \
             ('ses_archived', NULL, 'D:/w/r', 4000, 1)",
        )
        .execute(&mut conn)
        .await
        .unwrap();
        drop(conn);

        let rows = OpenCodeAdapter::new(Some(path.clone()))
            .recent_sessions()
            .await;
        assert_eq!(
            rows,
            vec![SessionRow {
                id: "ses_a".into(),
                directory: "D:/w/r".into(),
                time_updated: 2000
            }]
        );
        assert!(
            OpenCodeAdapter::new(Some(dir.path().join("missing.db")))
                .recent_sessions()
                .await
                .is_empty()
        );
    }

    #[tokio::test]
    async fn detect_runs_against_the_real_process_table() {
        // No assertion on what is found: OpenCode may or may not be running
        // on the machine. This proves the scan itself works.
        OpenCodeAdapter::new(None).detect().await.unwrap();
    }
}
