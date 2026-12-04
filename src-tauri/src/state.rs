//! Application state: the database and the use-case handles built on it.

use std::path::Path;
use std::sync::Arc;

use tauri::{App, Manager};
use verity_agents::Agents;
use verity_application::{EvidenceService, VerificationEvents};
use verity_evidence::EvidenceStore;
use verity_git::GitCli;
use verity_process_runner::ProcessRunner;
use verity_storage::{
    ChangeSetRepository, CriterionRepository, Database, EvidenceRepository, ProfileRepository,
    ProjectRepository, RunRepository, SessionRepository, StorageError, TaskRepository,
    WorktreeRepository,
};

use crate::ipc::{
    AgentSessions, Criteria, Profiles, Projects, Sessions, Tasks, Verifications, Worktrees,
};

/// Use-case handles shared by every command. Each is registered separately so
/// a command asks Tauri for only the service it needs.
pub struct Services {
    projects: Projects,
    tasks: Tasks,
    worktrees: Worktrees,
    sessions: Sessions,
    agents: AgentSessions,
    profiles: Profiles,
    verifications: Verifications,
    criteria: Criteria,
}

impl Services {
    /// Open (creating and migrating if needed) `<dir>/verity.db` and build the
    /// services on it. Task worktrees live in `<dir>/worktrees`, evidence in
    /// `<dir>/evidence`. Run
    /// progress goes to `events`.
    pub async fn open(
        dir: &Path,
        events: Arc<dyn VerificationEvents>,
    ) -> Result<Self, StorageError> {
        let db_path = dir.join("verity.db");
        let db = Database::open(&db_path).await?;
        tracing::info!(path = %db_path.display(), "database ready");
        let evidence = EvidenceService::new(
            EvidenceRepository::new(&db),
            EvidenceStore::new(dir.join("evidence")),
        );
        let sessions = Sessions::new(
            SessionRepository::new(&db),
            ChangeSetRepository::new(&db),
            TaskRepository::new(&db),
            ProjectRepository::new(&db),
            WorktreeRepository::new(&db),
            GitCli::new(),
            evidence.clone(),
        );
        let criteria = Criteria::new(
            CriterionRepository::new(&db),
            TaskRepository::new(&db),
            ProfileRepository::new(&db),
            RunRepository::new(&db),
            evidence.clone(),
        );
        Ok(Self {
            criteria,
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
            profiles: Profiles::new(ProfileRepository::new(&db), ProjectRepository::new(&db)),
            // The runner refuses to start anything while Verity is elevated.
            verifications: Verifications::new(
                RunRepository::new(&db),
                ProfileRepository::new(&db),
                TaskRepository::new(&db),
                ProjectRepository::new(&db),
                WorktreeRepository::new(&db),
                GitCli::new(),
                ProcessRunner::new(),
                events,
                evidence,
            ),
        })
    }

    pub fn manage(self, app: &App) {
        app.manage(self.projects);
        app.manage(self.tasks);
        app.manage(self.worktrees);
        app.manage(self.sessions);
        app.manage(self.agents);
        app.manage(self.profiles);
        app.manage(self.verifications);
        app.manage(self.criteria);
    }
}
