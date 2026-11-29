//! Application state: the database and the use-case handles built on it.

use std::path::Path;

use tauri::{App, Manager};
use verity_git::GitCli;
use verity_storage::{
    Database, ProjectRepository, StorageError, TaskRepository, WorktreeRepository,
};

use crate::ipc::{Projects, Tasks, Worktrees};

/// Use-case handles shared by every command. Each is registered separately so
/// a command asks Tauri for only the service it needs.
pub struct Services {
    projects: Projects,
    tasks: Tasks,
    worktrees: Worktrees,
}

impl Services {
    /// Open (creating and migrating if needed) `<dir>/verity.db` and build the
    /// services on it. Task worktrees live in `<dir>/worktrees`.
    pub async fn open(dir: &Path) -> Result<Self, StorageError> {
        let db_path = dir.join("verity.db");
        let db = Database::open(&db_path).await?;
        tracing::info!(path = %db_path.display(), "database ready");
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
        })
    }

    pub fn manage(self, app: &App) {
        app.manage(self.projects);
        app.manage(self.tasks);
        app.manage(self.worktrees);
    }
}
