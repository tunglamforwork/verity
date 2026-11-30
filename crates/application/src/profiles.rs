use uuid::Uuid;
use verity_domain::{CommandDraft, Project, VerificationProfile};
use verity_storage::{ProfileRepository, ProjectRepository};
use verity_verification::Suggestion;

use crate::error::{ApplicationError, ApplicationResult};

/// A project's verification profiles and the user's approval of their
/// commands. Nothing here runs a command.
#[derive(Debug, Clone)]
pub struct ProfileService {
    profiles: ProfileRepository,
    projects: ProjectRepository,
}

impl ProfileService {
    pub fn new(profiles: ProfileRepository, projects: ProjectRepository) -> Self {
        Self { profiles, projects }
    }

    pub async fn create(
        &self,
        project_id: Uuid,
        name: String,
        commands: Vec<CommandDraft>,
    ) -> ApplicationResult<VerificationProfile> {
        self.project(project_id).await?;
        let profile = VerificationProfile::new(project_id, name, commands)?;
        self.profiles.insert(&profile).await?;
        Ok(profile)
    }

    /// Replace the name and commands. Approvals survive only for commands
    /// whose program, arguments and working directory are unchanged.
    pub async fn update(
        &self,
        profile_id: Uuid,
        name: String,
        commands: Vec<CommandDraft>,
    ) -> ApplicationResult<VerificationProfile> {
        let mut profile = self.get(profile_id).await?;
        profile.update(name, commands)?;
        self.profiles.save(&profile).await?;
        Ok(profile)
    }

    pub async fn delete(&self, profile_id: Uuid) -> ApplicationResult<()> {
        if !self.profiles.delete(profile_id).await? {
            return Err(ApplicationError::ProfileNotFound(profile_id));
        }
        Ok(())
    }

    pub async fn get(&self, profile_id: Uuid) -> ApplicationResult<VerificationProfile> {
        self.profiles
            .get(profile_id)
            .await?
            .ok_or(ApplicationError::ProfileNotFound(profile_id))
    }

    pub async fn list(&self, project_id: Uuid) -> ApplicationResult<Vec<VerificationProfile>> {
        self.project(project_id).await?;
        Ok(self.profiles.list_by_project(project_id).await?)
    }

    /// Approve commands exactly as the user reviewed them: each is named by
    /// id with the hash shown next to its program and arguments. If any of
    /// them changed since, nothing is approved.
    pub async fn approve(
        &self,
        profile_id: Uuid,
        approvals: &[(Uuid, String)],
    ) -> ApplicationResult<VerificationProfile> {
        let mut profile = self.get(profile_id).await?;
        for (command_id, hash) in approvals {
            profile.approve(*command_id, hash)?;
        }
        self.profiles.save(&profile).await?;
        Ok(profile)
    }

    /// Commands proposed from the project's `package.json` and
    /// `Cargo.toml`. Read only; nothing is saved or run.
    pub async fn suggest(&self, project_id: Uuid) -> ApplicationResult<Suggestion> {
        let project = self.project(project_id).await?;
        let root = project.root_path.clone();
        tokio::task::spawn_blocking(move || verity_verification::suggest(&root))
            .await
            .map_err(|e| ApplicationError::Internal(format!("profile detection failed: {e}")))
    }

    async fn project(&self, id: Uuid) -> ApplicationResult<Project> {
        self.projects
            .get(id)
            .await?
            .ok_or(ApplicationError::ProjectNotFound(id))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use verity_domain::{CheckKind, DomainError};
    use verity_git::GitCli;
    use verity_storage::{Database, StorageError};

    use super::*;
    use crate::ProjectService;
    use crate::sessions::tests::new_repo;

    fn draft(args: &[&str]) -> CommandDraft {
        CommandDraft {
            id: None,
            name: "Tests".into(),
            kind: CheckKind::Test,
            program: "pnpm".into(),
            args: args.iter().map(|s| (*s).to_owned()).collect(),
            working_dir: None,
            timeout_secs: 600,
        }
    }

    async fn fixture() -> (tempfile::TempDir, ProfileService, Project) {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("app.db")).await.unwrap();
        let root = new_repo(dir.path(), "repo");
        fs::write(
            root.join("package.json"),
            r#"{"scripts":{"test":"vitest"}}"#,
        )
        .unwrap();
        let projects = ProjectRepository::new(&db);
        let project = ProjectService::new(projects.clone(), GitCli::new())
            .register(&root, None)
            .await
            .unwrap();
        (
            dir,
            ProfileService::new(ProfileRepository::new(&db), projects),
            project,
        )
    }

    #[tokio::test]
    async fn create_approve_and_edit() {
        let (_dir, svc, project) = fixture().await;
        let p = svc
            .create(project.id, "Default".into(), vec![draft(&["test"])])
            .await
            .unwrap();
        assert_eq!(p.unapproved().len(), 1);

        let c = &p.commands[0];
        let p = svc.approve(p.id, &[(c.id, c.hash())]).await.unwrap();
        assert!(p.unapproved().is_empty());
        assert!(svc.get(p.id).await.unwrap().unapproved().is_empty());

        // An edit that changes the arguments needs approval again.
        let mut edit = draft(&["test", "--coverage"]);
        edit.id = Some(p.commands[0].id);
        let p = svc
            .update(p.id, "Default".into(), vec![edit])
            .await
            .unwrap();
        assert_eq!(p.unapproved().len(), 1);
        assert_eq!(svc.list(project.id).await.unwrap(), vec![p]);
    }

    #[tokio::test]
    async fn approving_a_command_that_changed_since_review_fails_whole() {
        let (_dir, svc, project) = fixture().await;
        let p = svc
            .create(project.id, "p".into(), vec![draft(&["a"]), draft(&["b"])])
            .await
            .unwrap();
        let ok = (p.commands[0].id, p.commands[0].hash());
        let stale = (p.commands[1].id, "f".repeat(64));
        assert!(matches!(
            svc.approve(p.id, &[ok, stale]).await.unwrap_err(),
            ApplicationError::Domain(DomainError::ApprovalOutdated(_))
        ));
        assert_eq!(svc.get(p.id).await.unwrap().unapproved().len(), 2);
    }

    #[tokio::test]
    async fn unknown_ids_and_duplicates_are_reported() {
        let (_dir, svc, project) = fixture().await;
        let missing = Uuid::new_v4();
        assert!(matches!(
            svc.list(missing).await.unwrap_err(),
            ApplicationError::ProjectNotFound(_)
        ));
        assert!(matches!(
            svc.delete(missing).await.unwrap_err(),
            ApplicationError::ProfileNotFound(_)
        ));
        svc.create(project.id, "p".into(), vec![]).await.unwrap();
        assert!(matches!(
            svc.create(project.id, "P".into(), vec![])
                .await
                .unwrap_err(),
            ApplicationError::Storage(StorageError::DuplicateProfile(_))
        ));
    }

    #[tokio::test]
    async fn suggestions_come_from_the_project_root_and_are_not_saved() {
        let (_dir, svc, project) = fixture().await;
        let s = svc.suggest(project.id).await.unwrap();
        assert_eq!(s.commands.len(), 1);
        assert_eq!(s.commands[0].args, ["run", "test"]);
        assert!(svc.list(project.id).await.unwrap().is_empty());
    }
}
