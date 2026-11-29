//! Application state: the database and the use-case handles built on it.

use std::path::Path;

use tauri::{App, Manager};
use verity_agents::Agents;
use verity_git::GitCli;
use verity_storage::{
    ChangeSetRepository, Database, ProjectRepository, SessionRepository, StorageError,
    TaskRepository, WorktreeRepository,
};

use crate::ipc::{AgentSessions, Projects, Sessions, Tasks, Worktrees};

/// Use-case handles shared by every command. Each is registered separately so
/// a command asks Tauri for only the service it needs.
pub struct Services {
    projects: Projects,
    tasks: Tasks,
    worktrees: Worktrees,
    sessions: Sessions,
    agents: AgentSessions,
}

impl Services {
    /// Open (creating and migrating if needed) `<dir>/verity.db` and build the
    /// services on it. Task worktrees live in `<dir>/worktrees`.
    pub async fn open(dir: &Path) -> Result<Self, StorageError> {
        let db_path = dir.join("verity.db");
        let db = Database::open(&db_path).await?;
        tracing::info!(path = %db_path.display(), "database ready");
        let sessions = Sessions::new(
            SessionRepository::new(&db),
            ChangeSetRepository::new(&db),
            TaskRepository::new(&db),
            ProjectRepository::new(&db),
            WorktreeRepository::new(&db),
            GitCli::new(),
        );
        Ok(Self {
            projects: Projects::new(ProjectRepository::new(&db), GitCli::new()),
            tasks: Tasks::new(
                TaskRepository::new(&db),
                ProjectRepository::new(&db),
                GitCli::new(),
            ),
            worktrees: Worktrees::new(
                WorktreeRepository::new(&db),
                TaskRepository::new(&db),
                ProjectRepository::new(&db),
                GitCli::new(),
                dir.join("worktrees"),
            ),
            agents: AgentSessions::new(sessions.clone(), Agents::for_current_user()),
            sessions,
        })
    }

    pub fn manage(self, app: &App) {
        app.manage(self.projects);
        app.manage(self.tasks);
        app.manage(self.worktrees);
        app.manage(self.sessions);
        app.manage(self.agents);
    }
}
