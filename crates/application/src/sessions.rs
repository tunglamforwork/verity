use std::path::{Path, PathBuf};

use uuid::Uuid;
use verity_domain::{
    AgentSession, AgentType, AttributionConfidence, ChangeKind, ChangeSet, ChangedFile,
    DomainError, Project, SessionOrigin, SessionStatus, Task,
};
use verity_git::same_path;
use verity_git::{FileChange, FileChangeKind, GitInspector};
use verity_storage::{
    ChangeSetRepository, ProjectRepository, SessionRepository, TaskRepository, WorktreeRepository,
};

use crate::error::{ApplicationError, ApplicationResult};
use crate::evidence::EvidenceService;

/// Agent sessions on a task and the change sets captured from them.
///
/// Every change set is measured against the task's baseline (recorded by
/// [`crate::TaskService::start`]) and covers committed, staged, unstaged and
/// untracked changes in the session's working directory.
#[derive(Debug, Clone)]
pub struct SessionService<G> {
    sessions: SessionRepository,
    change_sets: ChangeSetRepository,
    tasks: TaskRepository,
    projects: ProjectRepository,
    worktrees: WorktreeRepository,
    git: G,
    evidence: EvidenceService,
}

impl<G: GitInspector> SessionService<G> {
    pub fn new(
        sessions: SessionRepository,
        change_sets: ChangeSetRepository,
        tasks: TaskRepository,
        projects: ProjectRepository,
        worktrees: WorktreeRepository,
        git: G,
        evidence: EvidenceService,
    ) -> Self {
        Self {
            sessions,
            change_sets,
            tasks,
            projects,
            worktrees,
            git,
            evidence,
        }
    }

    /// Open a running session for an active task, linked by hand.
    ///
    /// `working_directory` may be anywhere inside the task's repository or
    /// the task's worktree; the work tree's top level is stored. Anything
    /// else (another repository, another task's worktree) is rejected.
    /// Attribution is `High` in the task's worktree and `Low` elsewhere.
    pub async fn start(
        &self,
        task_id: Uuid,
        agent_type: AgentType,
        working_directory: &Path,
        external_id: Option<String>,
    ) -> ApplicationResult<AgentSession> {
        self.open(
            task_id,
            agent_type,
            working_directory,
            external_id,
            SessionOrigin::Manual,
        )
        .await
    }

    /// Open a running session with the given origin. See [`Self::start`].
    pub(crate) async fn open(
        &self,
        task_id: Uuid,
        agent_type: AgentType,
        working_directory: &Path,
        external_id: Option<String>,
        origin: SessionOrigin,
    ) -> ApplicationResult<AgentSession> {
        let task = self.task(task_id).await?;
        let place = self.locate(&task, working_directory).await?;

        let session = AgentSession::begin(
            &task,
            agent_type,
            place.root,
            external_id,
            AttributionConfidence::for_location(place.in_task_worktree),
            origin,
        )?;
        self.sessions.insert(&session).await?;
        Ok(session)
    }

    /// Where a hand-linked session works when the user names no folder: the
    /// task's worktree if it has one, else the project root.
    pub async fn default_directory(&self, task_id: Uuid) -> ApplicationResult<PathBuf> {
        let task = self.task(task_id).await?;
        if let Some(wt) = self.worktrees.get(task.id).await? {
            return Ok(wt.path);
        }
        Ok(self.project(task.project_id).await?.root_path)
    }

    /// Running sessions of every task, oldest first.
    pub async fn running(&self) -> ApplicationResult<Vec<AgentSession>> {
        Ok(self.sessions.list_running().await?)
    }

    /// `Running → Completed | Failed | Interrupted`.
    pub async fn finish(
        &self,
        session_id: Uuid,
        status: SessionStatus,
    ) -> ApplicationResult<AgentSession> {
        let mut session = self.get(session_id).await?;
        session.finish(status)?;
        self.sessions.save(&session).await?;
        Ok(session)
    }

    pub async fn get(&self, session_id: Uuid) -> ApplicationResult<AgentSession> {
        self.sessions
            .get(session_id)
            .await?
            .ok_or(ApplicationError::SessionNotFound(session_id))
    }

    /// A task's sessions, most recently started first.
    pub async fn list(&self, task_id: Uuid) -> ApplicationResult<Vec<AgentSession>> {
        self.task(task_id).await?;
        Ok(self.sessions.list_by_task(task_id).await?)
    }

    /// Snapshot the session's working directory now and persist the result
    /// as a new change set, with its patch copied out as evidence.
    ///
    /// The snapshot tree is unreferenced in the repository, so Git may prune
    /// it one day; the stored patch is what keeps the change set readable.
    /// If the patch cannot be stored, nothing is recorded.
    pub async fn capture_changes(&self, session_id: Uuid) -> ApplicationResult<ChangeSet> {
        let session = self.get(session_id).await?;
        let task = self.task(session.task_id).await?;
        let baseline = task.baseline.as_ref().ok_or(DomainError::NoBaseline)?;
        // The folder may have been replaced since the session started.
        let root = self.locate(&task, &session.working_directory).await?.root;

        let base = baseline.commit.as_deref();
        let snapshot = self.git.snapshot(&root, base).await?;
        let patch = self.git.diff(&root, base, &snapshot.tree).await?;
        let files = snapshot.files.into_iter().map(changed_file).collect();
        let change_set = ChangeSet::capture(&task, &session, snapshot.tree, files)?;
        let evidence = self
            .evidence
            .write_change_set_patch(task.id, &change_set, &patch)
            .await?;
        self.change_sets.insert(&change_set).await?;
        self.evidence.save(&evidence).await?;
        Ok(change_set)
    }

    /// A session's change sets, most recent first.
    pub async fn change_sets(&self, session_id: Uuid) -> ApplicationResult<Vec<ChangeSet>> {
        self.get(session_id).await?;
        Ok(self.change_sets.list_by_session(session_id).await?)
    }

    /// The unified patch a change set recorded: its stored copy while that
    /// is unchanged since capture, otherwise rebuilt from the snapshot tree
    /// (which fails once Git has pruned the tree).
    pub async fn diff(&self, change_set_id: Uuid) -> ApplicationResult<String> {
        let change_set = self
            .change_sets
            .get(change_set_id)
            .await?
            .ok_or(ApplicationError::ChangeSetNotFound(change_set_id))?;
        for stored in self.evidence.list_for_change_set(change_set_id).await? {
            let e = stored.evidence;
            match self.evidence.read(&e).await? {
                (Some(bytes), integrity) if integrity.is_intact() => {
                    if let Ok(patch) = String::from_utf8(bytes) {
                        return Ok(patch);
                    }
                }
                (_, integrity) => tracing::warn!(
                    evidence = %e.id,
                    change_set = %change_set_id,
                    "stored patch not used: {}",
                    integrity.describe()
                ),
            }
        }
        let session = self.get(change_set.session_id).await?;
        Ok(self
            .git
            .diff(
                &session.working_directory,
                change_set.base_commit.as_deref(),
                &change_set.snapshot_tree,
            )
            .await?)
    }

    pub(crate) async fn task(&self, id: Uuid) -> ApplicationResult<Task> {
        self.tasks
            .get(id)
            .await?
            .ok_or(ApplicationError::TaskNotFound(id))
    }

    async fn project(&self, id: Uuid) -> ApplicationResult<Project> {
        self.projects
            .get(id)
            .await?
            .ok_or(ApplicationError::ProjectNotFound(id))
    }

    /// The work-tree root containing `dir`, if it is the task's project
    /// repository or the task's own worktree.
    pub(crate) async fn locate(&self, task: &Task, dir: &Path) -> ApplicationResult<Location> {
        let project = self.project(task.project_id).await?;
        let info = self.git.inspect(dir).await?;
        if same_path(&info.root, &project.root_path) {
            return Ok(Location {
                root: info.root,
                in_task_worktree: false,
            });
        }
        if let Some(wt) = self.worktrees.get(task.id).await?
            && same_path(&info.root, &wt.path)
        {
            return Ok(Location {
                root: info.root,
                in_task_worktree: true,
            });
        }
        Err(ApplicationError::OutsideProject(dir.to_path_buf()))
    }
}

/// A directory resolved against a task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Location {
    /// Top level of the work tree containing it.
    pub root: PathBuf,
    /// It is the task's own worktree, not the project's main checkout.
    pub in_task_worktree: bool,
}

fn changed_file(f: FileChange) -> ChangedFile {
    ChangedFile {
        path: f.path,
        old_path: f.old_path,
        kind: match f.kind {
            FileChangeKind::Added => ChangeKind::Added,
            FileChangeKind::Modified => ChangeKind::Modified,
            FileChangeKind::Deleted => ChangeKind::Deleted,
            FileChangeKind::Renamed => ChangeKind::Renamed,
            FileChangeKind::Copied => ChangeKind::Copied,
            FileChangeKind::TypeChanged => ChangeKind::TypeChanged,
        },
        additions: f.additions,
        deletions: f.deletions,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs;
    use std::process::Command;

    use tempfile::TempDir;
    use verity_domain::{CriterionDraft, TaskStatus, VerificationMethod};
    use verity_evidence::EvidenceStore;
    use verity_git::{GitCli, GitError};
    use verity_storage::{Database, EvidenceRepository};

    use super::*;
    use crate::{ProjectService, TaskService, WorktreeService};

    pub(crate) struct Fixture {
        pub(crate) _db_dir: TempDir,
        pub(crate) _repo_dir: TempDir,
        pub(crate) root: PathBuf,
        pub(crate) project: Project,
        pub(crate) tasks: TaskService<GitCli>,
        pub(crate) sessions: SessionService<GitCli>,
        pub(crate) worktrees: WorktreeService<GitCli>,
        pub(crate) evidence: EvidenceService,
    }

    pub(crate) fn git(cwd: &Path, args: &[&str]) {
        let out = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
            .args(args)
            .current_dir(cwd)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {out:?}");
    }

    pub(crate) fn new_repo(parent: &Path, name: &str) -> PathBuf {
        let root = parent.join(name);
        fs::create_dir_all(&root).unwrap();
        git(&root, &["init", "-q", "-b", "main"]);
        fs::write(root.join("a.txt"), "one\n").unwrap();
        git(&root, &["add", "--all"]);
        git(&root, &["commit", "-q", "-m", "base"]);
        root
    }

    pub(crate) async fn fixture() -> Fixture {
        let db_dir = tempfile::tempdir().unwrap();
        let db = Database::open(&db_dir.path().join("app.db")).await.unwrap();
        let repo_dir = tempfile::tempdir().unwrap();
        let root = new_repo(repo_dir.path(), "my repo ü");

        let projects = ProjectRepository::new(&db);
        let project = ProjectService::new(projects.clone(), GitCli::new())
            .register(&root, None)
            .await
            .unwrap();
        let evidence = EvidenceService::new(
            EvidenceRepository::new(&db),
            EvidenceStore::new(db_dir.path().join("evidence")),
        );
        Fixture {
            tasks: TaskService::new(TaskRepository::new(&db), projects.clone(), GitCli::new()),
            sessions: SessionService::new(
                SessionRepository::new(&db),
                ChangeSetRepository::new(&db),
                TaskRepository::new(&db),
                projects.clone(),
                WorktreeRepository::new(&db),
                GitCli::new(),
                evidence.clone(),
            ),
            evidence,
            worktrees: WorktreeService::new(
                WorktreeRepository::new(&db),
                TaskRepository::new(&db),
                projects,
                GitCli::new(),
                db_dir.path().join("worktrees"),
            ),
            _db_dir: db_dir,
            _repo_dir: repo_dir,
            root,
            project,
        }
    }

    pub(crate) async fn active_task(f: &Fixture) -> Task {
        let task = f
            .tasks
            .create(
                f.project.id,
                "t".into(),
                "".into(),
                vec![CriterionDraft::new("a", VerificationMethod::Automated)],
            )
            .await
            .unwrap();
        f.tasks.start(task.id).await.unwrap()
    }

    #[tokio::test]
    async fn capture_records_changes_since_the_task_started() {
        let f = fixture().await;
        // Committed before the task starts: part of the baseline, not a change.
        fs::write(f.root.join("before.txt"), "x\n").unwrap();
        git(&f.root, &["add", "--all"]);
        git(&f.root, &["commit", "-q", "-m", "before"]);
        let task = active_task(&f).await;
        let session = f
            .sessions
            .start(task.id, AgentType::ClaudeCode, &f.root.join("."), None)
            .await
            .unwrap();

        // The agent commits one change and leaves another uncommitted.
        fs::write(f.root.join("committed.txt"), "c\n").unwrap();
        git(&f.root, &["add", "--all"]);
        git(&f.root, &["commit", "-q", "-m", "agent"]);
        fs::write(f.root.join("a.txt"), "one\ntwo\n").unwrap();
        fs::write(f.root.join("untracked.txt"), "u\n").unwrap();

        let cs = f.sessions.capture_changes(session.id).await.unwrap();

        assert_eq!(cs.base_commit, task.baseline.unwrap().commit);
        let paths: Vec<_> = cs.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["a.txt", "committed.txt", "untracked.txt"]);
        assert_eq!(
            f.sessions.change_sets(session.id).await.unwrap(),
            vec![cs.clone()]
        );

        let patch = f.sessions.diff(cs.id).await.unwrap();
        assert!(patch.contains("+two"), "{patch}");
    }

    #[tokio::test]
    async fn the_patch_is_stored_as_evidence_and_outlives_git_gc() {
        let f = fixture().await;
        let task = active_task(&f).await;
        let session = f
            .sessions
            .start(task.id, AgentType::Other, &f.root, None)
            .await
            .unwrap();
        fs::write(f.root.join("untracked ü.txt"), "agent work\n").unwrap();
        let cs = f.sessions.capture_changes(session.id).await.unwrap();

        let stored = f.evidence.list_for_change_set(cs.id).await.unwrap();
        assert_eq!(stored.len(), 1);
        let e = &stored[0].evidence;
        assert_eq!(e.kind, verity_domain::EvidenceKind::ChangeSetPatch);
        assert_eq!(e.task_id, task.id);
        assert_eq!(e.metadata["snapshotTree"], cs.snapshot_tree);
        assert!(stored[0].integrity.is_intact());
        let live = GitCli::new()
            .diff(&f.root, cs.base_commit.as_deref(), &cs.snapshot_tree)
            .await
            .unwrap();
        assert_eq!(
            f.evidence.read(e).await.unwrap().0.unwrap(),
            live.as_bytes()
        );

        // The snapshot tree is referenced by nothing, so gc removes it.
        git(
            &f.root,
            &["-c", "gc.reflogExpire=now", "gc", "-q", "--prune=now"],
        );
        assert!(
            GitCli::new()
                .diff(&f.root, cs.base_commit.as_deref(), &cs.snapshot_tree)
                .await
                .is_err(),
            "gc was expected to prune the snapshot tree"
        );
        assert_eq!(f.sessions.diff(cs.id).await.unwrap(), live);
    }

    #[tokio::test]
    async fn a_tampered_patch_is_not_served() {
        let f = fixture().await;
        let task = active_task(&f).await;
        let session = f
            .sessions
            .start(task.id, AgentType::Other, &f.root, None)
            .await
            .unwrap();
        fs::write(f.root.join("a.txt"), "one\ntwo\n").unwrap();
        let cs = f.sessions.capture_changes(session.id).await.unwrap();
        let e = f.evidence.list_for_change_set(cs.id).await.unwrap()[0]
            .evidence
            .clone();
        let file = f
            ._db_dir
            .path()
            .join("evidence")
            .join(e.storage_path.split('/').collect::<PathBuf>());
        fs::write(&file, "+forged\n").unwrap();

        let stored = f.evidence.get(e.id).await.unwrap().unwrap();
        assert!(matches!(
            stored.integrity,
            verity_domain::Integrity::Changed { .. }
        ));
        // Rebuilt from Git instead.
        let patch = f.sessions.diff(cs.id).await.unwrap();
        assert!(patch.contains("+two") && !patch.contains("forged"));
    }

    #[tokio::test]
    async fn each_capture_is_a_new_immutable_change_set() {
        let f = fixture().await;
        let task = active_task(&f).await;
        let session = f
            .sessions
            .start(task.id, AgentType::Other, &f.root, None)
            .await
            .unwrap();

        let first = f.sessions.capture_changes(session.id).await.unwrap();
        fs::write(f.root.join("later.txt"), "l\n").unwrap();
        let second = f.sessions.capture_changes(session.id).await.unwrap();

        assert!(first.files.is_empty());
        assert_eq!(second.files.len(), 1);
        let listed = f.sessions.change_sets(session.id).await.unwrap();
        assert_eq!(listed.len(), 2);
        assert!(listed.contains(&first) && listed.contains(&second));
    }

    #[tokio::test]
    async fn session_in_a_subfolder_stores_the_repository_root() {
        let f = fixture().await;
        let task = active_task(&f).await;
        let sub = f.root.join("src");
        fs::create_dir(&sub).unwrap();

        let session = f
            .sessions
            .start(task.id, AgentType::OpenCode, &sub, None)
            .await
            .unwrap();

        assert!(same_path(&session.working_directory, &f.project.root_path));
        assert_eq!(session.attribution, AttributionConfidence::Low);
        assert_eq!(session.origin, SessionOrigin::Manual);
        assert!(same_path(
            &f.sessions.default_directory(task.id).await.unwrap(),
            &f.project.root_path
        ));
        assert_eq!(f.sessions.list(task.id).await.unwrap(), vec![session]);
    }

    #[tokio::test]
    async fn working_directory_in_another_repository_is_rejected() {
        let f = fixture().await;
        let task = active_task(&f).await;
        let other_dir = tempfile::tempdir().unwrap();
        let other = new_repo(other_dir.path(), "other");

        let err = f
            .sessions
            .start(task.id, AgentType::Other, &other, None)
            .await
            .unwrap_err();

        assert!(matches!(err, ApplicationError::OutsideProject(_)), "{err}");
        assert!(f.sessions.list(task.id).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn sessions_need_an_active_task() {
        let f = fixture().await;
        let draft = f
            .tasks
            .create(f.project.id, "t".into(), "".into(), vec![])
            .await
            .unwrap();
        assert!(matches!(
            f.sessions
                .start(draft.id, AgentType::Other, &f.root, None)
                .await
                .unwrap_err(),
            ApplicationError::Domain(DomainError::TaskNotActive(TaskStatus::Draft))
        ));
        assert!(matches!(
            f.sessions
                .start(Uuid::new_v4(), AgentType::Other, &f.root, None)
                .await
                .unwrap_err(),
            ApplicationError::TaskNotFound(_)
        ));
    }

    #[tokio::test]
    async fn finish_is_persisted_and_one_way() {
        let f = fixture().await;
        let task = active_task(&f).await;
        let session = f
            .sessions
            .start(task.id, AgentType::Other, &f.root, None)
            .await
            .unwrap();

        let done = f
            .sessions
            .finish(session.id, SessionStatus::Completed)
            .await
            .unwrap();
        assert_eq!(f.sessions.get(session.id).await.unwrap(), done);
        assert!(matches!(
            f.sessions
                .finish(session.id, SessionStatus::Failed)
                .await
                .unwrap_err(),
            ApplicationError::Domain(DomainError::InvalidSessionTransition { .. })
        ));
        // A finished session can still be captured: the final diff.
        f.sessions.capture_changes(session.id).await.unwrap();
    }

    #[tokio::test]
    async fn capture_fails_cleanly_when_the_folder_is_gone() {
        let f = fixture().await;
        let task = active_task(&f).await;
        let session = f
            .sessions
            .start(task.id, AgentType::Other, &f.root, None)
            .await
            .unwrap();
        fs::remove_dir_all(&f.root).unwrap();

        assert!(matches!(
            f.sessions.capture_changes(session.id).await.unwrap_err(),
            ApplicationError::Git(GitError::PathNotFound(_))
        ));
        assert!(f.sessions.change_sets(session.id).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn the_tasks_worktree_is_a_valid_working_directory_and_others_are_not() {
        let f = fixture().await;
        let task = active_task(&f).await;
        let other = active_task(&f).await;
        let wt = f.worktrees.create(task.id).await.unwrap();
        let other_wt = f.worktrees.create(other.id).await.unwrap();

        let session = f
            .sessions
            .start(task.id, AgentType::ClaudeCode, &wt.path, None)
            .await
            .unwrap();
        assert!(same_path(&session.working_directory, &wt.path));
        assert_eq!(session.attribution, AttributionConfidence::High);
        assert_eq!(
            f.sessions.default_directory(task.id).await.unwrap(),
            wt.path
        );

        // Changes in the worktree are captured; the user's checkout is not.
        fs::write(wt.path.join("agent.txt"), "a\n").unwrap();
        fs::write(f.root.join("user.txt"), "u\n").unwrap();
        let cs = f.sessions.capture_changes(session.id).await.unwrap();
        let paths: Vec<_> = cs.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["agent.txt"]);

        // Another task's worktree belongs to that task only.
        assert!(matches!(
            f.sessions
                .start(task.id, AgentType::Other, &other_wt.path, None)
                .await
                .unwrap_err(),
            ApplicationError::OutsideProject(_)
        ));
    }

    #[tokio::test]
    async fn unknown_ids_are_not_found() {
        let f = fixture().await;
        let id = Uuid::new_v4();
        assert!(matches!(
            f.sessions.capture_changes(id).await.unwrap_err(),
            ApplicationError::SessionNotFound(_)
        ));
        assert!(matches!(
            f.sessions.diff(id).await.unwrap_err(),
            ApplicationError::ChangeSetNotFound(_)
        ));
        assert!(matches!(
            f.sessions.list(id).await.unwrap_err(),
            ApplicationError::TaskNotFound(_)
        ));
    }
}
