use std::path::Path;

use uuid::Uuid;
use verity_domain::Project;
use verity_git::{GitInspector, RepoInfo};
use verity_storage::ProjectRepository;

use crate::error::{ApplicationError, ApplicationResult};

/// Registers local Git repositories and reports their current state.
#[derive(Debug, Clone)]
pub struct ProjectService<G> {
    projects: ProjectRepository,
    git: G,
}

impl<G: GitInspector> ProjectService<G> {
    pub fn new(projects: ProjectRepository, git: G) -> Self {
        Self { projects, git }
    }

    /// Register the Git repository containing `path`.
    ///
    /// The stored root is the work tree's top level as reported by Git, so
    /// picking a subfolder registers the whole repository. When `name` is
    /// `None` or blank, the root folder's name is used.
    pub async fn register(&self, path: &Path, name: Option<String>) -> ApplicationResult<Project> {
        let info = self.git.inspect(path).await?;

        let name = name
            .map(|n| n.trim().to_owned())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| folder_name(&info.root));

        let project = Project::new(name, info.root, info.default_branch)?;
        self.projects.insert(&project).await?;
        Ok(project)
    }

    /// All registered projects, newest first.
    pub async fn list(&self) -> ApplicationResult<Vec<Project>> {
        Ok(self.projects.list().await?)
    }

    pub async fn get(&self, id: Uuid) -> ApplicationResult<Project> {
        self.projects
            .get(id)
            .await?
            .ok_or(ApplicationError::ProjectNotFound(id))
    }

    /// Live repository state for a registered project. Fails when the folder
    /// has been moved or is no longer a repository.
    pub async fn status(&self, id: Uuid) -> ApplicationResult<(Project, RepoInfo)> {
        let project = self.get(id).await?;
        let info = self.git.inspect(&project.root_path).await?;
        Ok((project, info))
    }
}

fn folder_name(root: &Path) -> String {
    root.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        // Drive roots such as `C:\` have no file name.
        .unwrap_or_else(|| root.display().to_string())
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use tempfile::TempDir;
    use verity_git::{GitCli, GitError};
    use verity_storage::{Database, StorageError};

    use super::*;

    async fn service() -> (TempDir, ProjectService<GitCli>) {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("app.db")).await.unwrap();
        let service = ProjectService::new(ProjectRepository::new(&db), GitCli::new());
        (dir, service)
    }

    fn git(cwd: &Path, args: &[&str]) {
        let out = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(args)
            .current_dir(cwd)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {out:?}");
    }

    fn repo(name: &str) -> (TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(name);
        std::fs::create_dir(&root).unwrap();
        git(&root, &["init", "-b", "main"]);
        git(&root, &["commit", "--allow-empty", "-m", "init"]);
        (dir, root)
    }

    #[tokio::test]
    async fn register_uses_folder_name_and_detects_branch() {
        let (_db, svc) = service().await;
        let (_repo, root) = repo("my-repo");

        let project = svc.register(&root, None).await.unwrap();

        assert_eq!(project.name, "my-repo");
        assert_eq!(project.default_branch.as_deref(), Some("main"));
        assert_eq!(svc.list().await.unwrap(), vec![project]);
    }

    #[tokio::test]
    async fn register_from_subfolder_stores_repo_root() {
        let (_db, svc) = service().await;
        let (_repo, root) = repo("outer");
        let sub = root.join("a").join("b");
        std::fs::create_dir_all(&sub).unwrap();

        let from_root = svc.register(&sub, Some("  Named  ".into())).await.unwrap();

        assert_eq!(from_root.name, "Named");
        assert!(from_root.root_path.ends_with("outer"));
    }

    #[tokio::test]
    async fn register_rejects_non_repository() {
        let (_db, svc) = service().await;
        let plain = tempfile::tempdir().unwrap();

        let err = svc.register(plain.path(), None).await.unwrap_err();

        assert!(matches!(
            err,
            ApplicationError::Git(GitError::NotARepository(_))
        ));
        assert!(svc.list().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn register_twice_is_a_duplicate_even_via_subfolder() {
        let (_db, svc) = service().await;
        let (_repo, root) = repo("dup");
        let sub = root.join("sub");
        std::fs::create_dir(&sub).unwrap();
        svc.register(&root, None).await.unwrap();

        let err = svc.register(&sub, None).await.unwrap_err();

        assert!(matches!(
            err,
            ApplicationError::Storage(StorageError::DuplicateProject(_))
        ));
    }

    #[tokio::test]
    async fn status_reflects_working_tree_changes() {
        let (_db, svc) = service().await;
        let (_repo, root) = repo("dirty");
        let project = svc.register(&root, None).await.unwrap();

        assert!(!svc.status(project.id).await.unwrap().1.is_dirty);
        std::fs::write(root.join("new.txt"), "x").unwrap();
        assert!(svc.status(project.id).await.unwrap().1.is_dirty);
    }

    #[tokio::test]
    async fn status_fails_when_folder_is_gone_and_unknown_id_is_not_found() {
        let (_db, svc) = service().await;
        let (repo_dir, root) = repo("gone");
        let project = svc.register(&root, None).await.unwrap();
        drop(repo_dir); // deletes the folder

        assert!(matches!(
            svc.status(project.id).await.unwrap_err(),
            ApplicationError::Git(GitError::PathNotFound(_))
        ));
        assert!(matches!(
            svc.get(Uuid::new_v4()).await.unwrap_err(),
            ApplicationError::ProjectNotFound(_)
        ));
    }
}
