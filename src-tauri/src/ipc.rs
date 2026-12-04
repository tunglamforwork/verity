//! Typed IPC surface: DTOs, error mapping and the project commands.
//!
//! DTOs are separate from domain entities so the wire format can evolve
//! without touching the domain.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;
use uuid::Uuid;
use verity_agents::Agents;
use verity_application::{
    AgentService, ApplicationError, ProjectService, SessionCandidate, SessionService,
    StoppedSession, TaskService, WorktreeService, WorktreeStatus,
};
use verity_domain::{
    AcceptanceCriterion, AgentSession, AgentType, AttributionConfidence, Baseline, ChangeKind,
    ChangeSet, ChangedFile, CriterionDraft, CriterionStatus, DomainError, Project, SessionOrigin,
    SessionStatus, Task, TaskStatus, TaskWorktree, VerificationMethod,
};
use verity_git::{GitCli, GitError, RepoInfo};
use verity_storage::StorageError;

use crate::{events, watch};

pub mod criteria;
pub mod verification;
pub use criteria::Criteria;
pub use verification::{Profiles, Verifications};

pub type Projects = ProjectService<GitCli>;
pub type Tasks = TaskService<GitCli>;
pub type Worktrees = WorktreeService<GitCli>;
pub type Sessions = SessionService<GitCli>;
pub type AgentSessions = AgentService<GitCli, Agents>;

/// The error every failing command returns: `{ code, message, details? }`.
///
/// `code` is stable and meant for the UI to branch on; `message` is for people.
#[derive(Debug, Serialize)]
pub struct IpcError {
    pub code: &'static str,
    pub message: String,
    /// Structured context for the code, such as the offending path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
}

impl IpcError {
    /// A failure with no domain meaning to the caller (a dialog that could not
    /// open, a path that is not valid UTF-8). The cause is logged, not hidden.
    pub(crate) fn internal(message: impl Into<String>) -> Self {
        let message = message.into();
        tracing::error!(%message, "command failed");
        Self {
            code: "internal",
            message,
            details: None,
        }
    }
}

impl From<ApplicationError> for IpcError {
    fn from(err: ApplicationError) -> Self {
        let code = match &err {
            ApplicationError::ProjectNotFound(_) => "project_not_found",
            ApplicationError::TaskNotFound(_)
            | ApplicationError::Storage(StorageError::TaskNotFound(_)) => "task_not_found",
            ApplicationError::SessionNotFound(_)
            | ApplicationError::Storage(StorageError::SessionNotFound(_)) => "session_not_found",
            ApplicationError::ChangeSetNotFound(_) => "change_set_not_found",
            ApplicationError::ProfileNotFound(_)
            | ApplicationError::Storage(StorageError::ProfileNotFound(_)) => "profile_not_found",
            ApplicationError::Storage(StorageError::DuplicateProfile(_)) => "duplicate_profile",
            ApplicationError::Domain(DomainError::ApprovalOutdated(_)) => "approval_outdated",
            ApplicationError::RunNotFound(_)
            | ApplicationError::Storage(StorageError::RunNotFound(_)) => "run_not_found",
            ApplicationError::ApprovalRequired { .. } => "approval_required",
            ApplicationError::Elevated => "elevated",
            ApplicationError::RunInProgress(_) | ApplicationError::RunFinished(_) => {
                "invalid_state"
            }
            ApplicationError::Path(_) | ApplicationError::CheckTargetNotFound(_) => "invalid_input",
            ApplicationError::WorktreeNotFound(_)
            | ApplicationError::Git(GitError::WorktreeNotFound(_)) => "worktree_not_found",
            ApplicationError::Git(GitError::WorktreeDirty(_)) => "worktree_dirty",
            ApplicationError::WorktreeExists(_)
            | ApplicationError::Git(GitError::WorktreePathExists(_)) => "invalid_state",
            ApplicationError::Git(GitError::InvalidBranchName(_)) => "invalid_input",
            ApplicationError::AgentNotDetected { .. } => "agent_not_detected",
            ApplicationError::AlreadyLinked(_) => "invalid_state",
            // The request was well-formed, but the current status forbids it.
            ApplicationError::Domain(
                DomainError::TaskNotEditable(_)
                | DomainError::InvalidTaskTransition { .. }
                | DomainError::TaskNotActive(_)
                | DomainError::InvalidSessionTransition { .. }
                | DomainError::TaskNotVerifiable(_)
                | DomainError::InvalidRunTransition { .. }
                | DomainError::InvalidCheckTransition { .. }
                | DomainError::RunNotFinished(_)
                | DomainError::NoBaseline,
            ) => "invalid_state",
            ApplicationError::Domain(_) | ApplicationError::OutsideProject(_) => "invalid_input",
            ApplicationError::Storage(StorageError::DuplicateProject(_)) => "duplicate_project",
            ApplicationError::Storage(_) | ApplicationError::Evidence(_) => "storage_error",
            ApplicationError::Git(GitError::NotInstalled) => "git_not_installed",
            ApplicationError::Git(GitError::PathNotFound(_)) => "path_not_found",
            ApplicationError::Git(GitError::NotARepository(_)) => "not_a_repository",
            ApplicationError::Git(_) => "git_error",
            ApplicationError::Internal(_) => "internal",
        };
        if matches!(code, "storage_error" | "git_error" | "internal") {
            tracing::error!(%err, "command failed");
        }
        let details = match &err {
            ApplicationError::Git(
                GitError::PathNotFound(path)
                | GitError::NotARepository(path)
                | GitError::WorktreeDirty(path)
                | GitError::WorktreePathExists(path),
            )
            | ApplicationError::OutsideProject(path) => {
                Some(json!({ "path": path.display().to_string() }))
            }
            ApplicationError::ApprovalRequired {
                profile_id,
                commands,
            } => Some(json!({ "profileId": profile_id, "commandIds": commands })),
            ApplicationError::RunInProgress(run_id) => Some(json!({ "runId": run_id })),
            _ => None,
        };
        Self {
            code,
            message: err.to_string(),
            details,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateProjectRequest {
    pub path: PathBuf,
    pub name: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDto {
    pub id: Uuid,
    pub name: String,
    pub root_path: String,
    pub default_branch: Option<String>,
    pub created_at: String,
}

impl From<Project> for ProjectDto {
    fn from(p: Project) -> Self {
        Self {
            id: p.id,
            name: p.name,
            root_path: p.root_path.display().to_string(),
            default_branch: p.default_branch,
            created_at: p.created_at.to_rfc3339(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoStatusDto {
    pub current_branch: Option<String>,
    pub head_commit: Option<String>,
    pub is_dirty: bool,
}

impl From<RepoInfo> for RepoStatusDto {
    fn from(i: RepoInfo) -> Self {
        Self {
            current_branch: i.current_branch,
            head_commit: i.head_commit,
            is_dirty: i.is_dirty,
        }
    }
}

/// A project plus its live Git state. When the folder has moved or is no
/// longer a repository the project is still returned, with `statusError` set.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDetailsDto {
    pub project: ProjectDto,
    pub status: Option<RepoStatusDto>,
    pub status_error: Option<String>,
}

#[tauri::command]
pub async fn project_create(
    app: AppHandle,
    projects: State<'_, Projects>,
    payload: CreateProjectRequest,
) -> Result<ProjectDto, IpcError> {
    let project = projects.register(&payload.path, payload.name).await?;
    watch::watch(&app, project.id, &project.root_path).await;
    Ok(project.into())
}

/// Ask the user for a folder with the native dialog.
///
/// The dialog is opened here, not from the frontend, so the webview needs no
/// dialog or filesystem permission. Returns `None` when the user cancels.
#[tauri::command]
pub async fn project_pick_folder(app: AppHandle) -> Result<Option<String>, IpcError> {
    let picked = tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_title("Select a Git repository")
            .blocking_pick_folder()
    })
    .await
    .map_err(|e| IpcError::internal(format!("folder dialog failed: {e}")))?;

    picked
        .map(|p| {
            p.into_path()
                .map(|path| path.display().to_string())
                .map_err(|e| IpcError::internal(format!("unusable folder path: {e}")))
        })
        .transpose()
}

#[tauri::command]
pub async fn project_list(projects: State<'_, Projects>) -> Result<Vec<ProjectDto>, IpcError> {
    Ok(projects.list().await?.into_iter().map(Into::into).collect())
}

#[tauri::command]
pub async fn project_get(
    projects: State<'_, Projects>,
    project_id: Uuid,
) -> Result<ProjectDetailsDto, IpcError> {
    match projects.status(project_id).await {
        Ok((project, info)) => Ok(ProjectDetailsDto {
            project: project.into(),
            status: Some(info.into()),
            status_error: None,
        }),
        Err(ApplicationError::Git(err)) => {
            let project = projects.get(project_id).await?;
            Ok(ProjectDetailsDto {
                project: project.into(),
                status: None,
                status_error: Some(err.to_string()),
            })
        }
        Err(err) => Err(err.into()),
    }
}

// ---------------------------------------------------------------------------
// Tasks
// ---------------------------------------------------------------------------

/// Criterion content from the UI. `id` is omitted for a new criterion and
/// names an existing one when editing, so criterion identity survives edits.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CriterionInput {
    #[serde(default)]
    pub id: Option<Uuid>,
    pub description: String,
    pub verification_method: VerificationMethod,
}

impl From<CriterionInput> for CriterionDraft {
    fn from(c: CriterionInput) -> Self {
        Self {
            id: c.id,
            description: c.description,
            verification_method: c.verification_method,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateTaskRequest {
    pub project_id: Uuid,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub criteria: Vec<CriterionInput>,
}

/// Full replacement of a task's editable content; `criteria` is the complete
/// desired list in display order.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateTaskRequest {
    pub task_id: Uuid,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub criteria: Vec<CriterionInput>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CriterionDto {
    pub id: Uuid,
    pub description: String,
    pub verification_method: VerificationMethod,
    pub status: CriterionStatus,
}

impl From<AcceptanceCriterion> for CriterionDto {
    fn from(c: AcceptanceCriterion) -> Self {
        Self {
            id: c.id,
            description: c.description,
            verification_method: c.verification_method,
            status: c.status,
        }
    }
}

/// The repository state a task's changes are measured against.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BaselineDto {
    /// `None` when the repository had no commits.
    pub commit: Option<String>,
    /// Uncommitted changes already existed when the task started, so change
    /// sets may include work that predates the agent.
    pub was_dirty: bool,
}

impl From<Baseline> for BaselineDto {
    fn from(b: Baseline) -> Self {
        Self {
            commit: b.commit,
            was_dirty: b.was_dirty,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskDto {
    pub id: Uuid,
    pub project_id: Uuid,
    pub title: String,
    pub description: String,
    pub status: TaskStatus,
    pub criteria: Vec<CriterionDto>,
    pub created_at: String,
    pub updated_at: String,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
    /// Recorded when the task starts; `None` for drafts and for tasks started
    /// before baselines were recorded.
    pub baseline: Option<BaselineDto>,
}

impl From<Task> for TaskDto {
    fn from(t: Task) -> Self {
        Self {
            id: t.id,
            project_id: t.project_id,
            title: t.title,
            description: t.description,
            status: t.status,
            criteria: t.criteria.into_iter().map(Into::into).collect(),
            created_at: t.created_at.to_rfc3339(),
            updated_at: t.updated_at.to_rfc3339(),
            started_at: t.started_at.map(|d| d.to_rfc3339()),
            completed_at: t.completed_at.map(|d| d.to_rfc3339()),
            baseline: t.baseline.map(Into::into),
        }
    }
}

fn drafts(inputs: Vec<CriterionInput>) -> Vec<CriterionDraft> {
    inputs.into_iter().map(Into::into).collect()
}

#[tauri::command]
pub async fn task_create(
    tasks: State<'_, Tasks>,
    payload: CreateTaskRequest,
) -> Result<TaskDto, IpcError> {
    let task = tasks
        .create(
            payload.project_id,
            payload.title,
            payload.description,
            drafts(payload.criteria),
        )
        .await?;
    Ok(task.into())
}

#[tauri::command]
pub async fn task_list(
    tasks: State<'_, Tasks>,
    project_id: Uuid,
) -> Result<Vec<TaskDto>, IpcError> {
    Ok(tasks
        .list(project_id)
        .await?
        .into_iter()
        .map(Into::into)
        .collect())
}

#[tauri::command]
pub async fn task_get(tasks: State<'_, Tasks>, task_id: Uuid) -> Result<TaskDto, IpcError> {
    Ok(tasks.get(task_id).await?.into())
}

#[tauri::command]
pub async fn task_update(
    tasks: State<'_, Tasks>,
    payload: UpdateTaskRequest,
) -> Result<TaskDto, IpcError> {
    let task = tasks
        .update(
            payload.task_id,
            payload.title,
            payload.description,
            drafts(payload.criteria),
        )
        .await?;
    Ok(task.into())
}

#[tauri::command]
pub async fn task_start(tasks: State<'_, Tasks>, task_id: Uuid) -> Result<TaskDto, IpcError> {
    Ok(tasks.start(task_id).await?.into())
}

#[tauri::command]
pub async fn task_complete(tasks: State<'_, Tasks>, task_id: Uuid) -> Result<TaskDto, IpcError> {
    Ok(tasks.complete(task_id).await?.into())
}

#[tauri::command]
pub async fn task_archive(tasks: State<'_, Tasks>, task_id: Uuid) -> Result<TaskDto, IpcError> {
    Ok(tasks.archive(task_id).await?.into())
}

// ---------------------------------------------------------------------------
// Worktrees
// ---------------------------------------------------------------------------

/// The Git worktree Verity created for a task.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeDto {
    pub task_id: Uuid,
    pub path: String,
    pub branch: String,
    pub created_at: String,
    /// The folder or Git's record of it is gone; remove it to clean up.
    pub missing: bool,
}

impl From<WorktreeStatus> for WorktreeDto {
    fn from(s: WorktreeStatus) -> Self {
        Self {
            task_id: s.worktree.task_id,
            path: s.worktree.path.display().to_string(),
            branch: s.worktree.branch,
            created_at: s.worktree.created_at.to_rfc3339(),
            missing: s.missing,
        }
    }
}

impl From<TaskWorktree> for WorktreeDto {
    fn from(worktree: TaskWorktree) -> Self {
        WorktreeStatus {
            worktree,
            missing: false,
        }
        .into()
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoveWorktreeRequest {
    pub task_id: Uuid,
    /// Delete even with uncommitted or untracked changes. The UI must ask
    /// first; without it the command fails with `worktree_dirty`.
    #[serde(default)]
    pub force: bool,
}

/// Create the task's worktree from its baseline commit.
#[tauri::command]
pub async fn worktree_create(
    app: AppHandle,
    worktrees: State<'_, Worktrees>,
    tasks: State<'_, Tasks>,
    task_id: Uuid,
) -> Result<WorktreeDto, IpcError> {
    let worktree = worktrees.create(task_id).await?;
    let project_id = tasks.get(task_id).await?.project_id;
    watch::watch(&app, project_id, &worktree.path).await;
    Ok(worktree.into())
}

/// Worktrees of a project's tasks, newest first.
#[tauri::command]
pub async fn worktree_list(
    worktrees: State<'_, Worktrees>,
    project_id: Uuid,
) -> Result<Vec<WorktreeDto>, IpcError> {
    Ok(worktrees
        .list(project_id)
        .await?
        .into_iter()
        .map(Into::into)
        .collect())
}

/// Delete the task's worktree folder; its branch is kept.
#[tauri::command]
pub async fn worktree_remove(
    app: AppHandle,
    worktrees: State<'_, Worktrees>,
    tasks: State<'_, Tasks>,
    payload: RemoveWorktreeRequest,
) -> Result<WorktreeDto, IpcError> {
    let project_id = tasks.get(payload.task_id).await?.project_id;
    let Some(existing) = worktrees.get(payload.task_id).await? else {
        return Err(ApplicationError::WorktreeNotFound(payload.task_id).into());
    };
    // Release the watcher's handle on the folder before deleting it.
    watch::unwatch(&app, project_id, &existing.path).await;
    match worktrees.remove(payload.task_id, payload.force).await {
        Ok(removed) => Ok(removed.into()),
        Err(err) => {
            watch::watch(&app, project_id, &existing.path).await;
            Err(err.into())
        }
    }
}

// ---------------------------------------------------------------------------
// Agent sessions and change sets
// ---------------------------------------------------------------------------

/// How a session was linked: by Verity finding the agent's process, or by
/// hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionOriginDto {
    Detected,
    Manual,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionDto {
    pub id: Uuid,
    pub task_id: Uuid,
    pub agent_type: AgentType,
    pub working_directory: String,
    pub external_id: Option<String>,
    pub status: SessionStatus,
    /// `high` only in the task's own worktree. Show it; never imply more.
    pub attribution: AttributionConfidence,
    pub origin: SessionOriginDto,
    /// The agent process, for detected sessions. Informational only: no
    /// command accepts it back as an instruction.
    pub pid: Option<u32>,
    pub started_at: String,
    pub ended_at: Option<String>,
}

impl From<AgentSession> for SessionDto {
    fn from(s: AgentSession) -> Self {
        Self {
            id: s.id,
            task_id: s.task_id,
            agent_type: s.agent_type,
            working_directory: s.working_directory.display().to_string(),
            external_id: s.external_id,
            status: s.status,
            attribution: s.attribution,
            origin: match s.origin {
                SessionOrigin::Detected { .. } => SessionOriginDto::Detected,
                SessionOrigin::Manual => SessionOriginDto::Manual,
            },
            pid: s.origin.pid(),
            started_at: s.started_at.to_rfc3339(),
            ended_at: s.ended_at.map(|d| d.to_rfc3339()),
        }
    }
}

/// A running agent that could be linked to the task.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionCandidateDto {
    pub agent_type: AgentType,
    pub pid: u32,
    pub working_directory: String,
    pub external_id: Option<String>,
    pub started_at: Option<String>,
    /// What linking it would record.
    pub attribution: AttributionConfidence,
}

impl From<SessionCandidate> for SessionCandidateDto {
    fn from(c: SessionCandidate) -> Self {
        Self {
            agent_type: c.detected.agent_type,
            pid: c.detected.pid,
            working_directory: c.detected.working_directory.display().to_string(),
            external_id: c.detected.external_id,
            started_at: c.detected.started_at.map(|d| d.to_rfc3339()),
            attribution: c.attribution,
        }
    }
}

/// Link a session to a task. Either name a detected agent by `pid` (from
/// `agent_session_detect`; it is looked up again, not trusted), or link by
/// hand with an optional `workingDirectory` (default: the task's worktree,
/// else the project root) and `externalId`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartSessionRequest {
    pub task_id: Uuid,
    pub agent_type: AgentType,
    #[serde(default)]
    pub pid: Option<u32>,
    #[serde(default)]
    pub working_directory: Option<PathBuf>,
    #[serde(default)]
    pub external_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StopSessionRequest {
    pub session_id: Uuid,
    /// Defaults to `completed`.
    #[serde(default)]
    pub status: Option<SessionStatus>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangedFileDto {
    pub path: String,
    pub old_path: Option<String>,
    pub kind: ChangeKind,
    /// `None` for binary files.
    pub additions: Option<u64>,
    pub deletions: Option<u64>,
}

impl From<ChangedFile> for ChangedFileDto {
    fn from(f: ChangedFile) -> Self {
        Self {
            path: f.path,
            old_path: f.old_path,
            kind: f.kind,
            additions: f.additions,
            deletions: f.deletions,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeSetDto {
    pub id: Uuid,
    pub session_id: Uuid,
    pub base_commit: Option<String>,
    pub snapshot_tree: String,
    pub captured_at: String,
    pub files: Vec<ChangedFileDto>,
}

impl From<ChangeSet> for ChangeSetDto {
    fn from(c: ChangeSet) -> Self {
        Self {
            id: c.id,
            session_id: c.session_id,
            base_commit: c.base_commit,
            snapshot_tree: c.snapshot_tree,
            captured_at: c.captured_at.to_rfc3339(),
            files: c.files.into_iter().map(Into::into).collect(),
        }
    }
}

/// A stopped session and its final change set. The stop stands even when
/// the capture fails; `captureError` then says why.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoppedSessionDto {
    pub session: SessionDto,
    pub final_change_set: Option<ChangeSetDto>,
    pub capture_error: Option<String>,
}

impl From<StoppedSession> for StoppedSessionDto {
    fn from(s: StoppedSession) -> Self {
        let (final_change_set, capture_error) = match s.final_capture {
            Ok(cs) => (Some(cs.into()), None),
            Err(err) => {
                tracing::warn!(%err, session = %s.session.id, "final capture failed");
                (None, Some(IpcError::from(err).message))
            }
        };
        Self {
            session: s.session.into(),
            final_change_set,
            capture_error,
        }
    }
}

/// Running Claude Code and OpenCode sessions in the task's repository or
/// worktree that are not linked yet.
#[tauri::command]
pub async fn agent_session_detect(
    agents: State<'_, AgentSessions>,
    task_id: Uuid,
) -> Result<Vec<SessionCandidateDto>, IpcError> {
    Ok(agents
        .detect(task_id)
        .await?
        .into_iter()
        .map(Into::into)
        .collect())
}

#[tauri::command]
pub async fn agent_session_start(
    app: AppHandle,
    agents: State<'_, AgentSessions>,
    sessions: State<'_, Sessions>,
    payload: StartSessionRequest,
) -> Result<SessionDto, IpcError> {
    let session = match payload.pid {
        Some(pid) => {
            if payload.working_directory.is_some() || payload.external_id.is_some() {
                return Err(IpcError {
                    code: "invalid_input",
                    message: "a detected session takes its folder and id from the agent; \
                              send only the pid"
                        .into(),
                    details: None,
                });
            }
            agents
                .link(payload.task_id, payload.agent_type, pid)
                .await?
        }
        None => {
            let dir = match payload.working_directory {
                Some(dir) => dir,
                None => sessions.default_directory(payload.task_id).await?,
            };
            sessions
                .start(
                    payload.task_id,
                    payload.agent_type,
                    &dir,
                    payload.external_id,
                )
                .await?
        }
    };
    events::session_updated(&app, &session);
    Ok(session.into())
}

/// End a session and capture its final change set.
#[tauri::command]
pub async fn agent_session_stop(
    app: AppHandle,
    agents: State<'_, AgentSessions>,
    payload: StopSessionRequest,
) -> Result<StoppedSessionDto, IpcError> {
    let status = payload.status.unwrap_or(SessionStatus::Completed);
    let stopped = agents.stop(payload.session_id, status).await?;
    events::session_updated(&app, &stopped.session);
    Ok(stopped.into())
}

/// A task's sessions, most recently started first.
#[tauri::command]
pub async fn agent_session_list(
    sessions: State<'_, Sessions>,
    task_id: Uuid,
) -> Result<Vec<SessionDto>, IpcError> {
    Ok(sessions
        .list(task_id)
        .await?
        .into_iter()
        .map(Into::into)
        .collect())
}

/// Snapshot the session's working directory now, against the task baseline.
#[tauri::command]
pub async fn change_set_capture(
    sessions: State<'_, Sessions>,
    session_id: Uuid,
) -> Result<ChangeSetDto, IpcError> {
    Ok(sessions.capture_changes(session_id).await?.into())
}

/// A session's change sets, most recent first.
#[tauri::command]
pub async fn change_set_list(
    sessions: State<'_, Sessions>,
    session_id: Uuid,
) -> Result<Vec<ChangeSetDto>, IpcError> {
    Ok(sessions
        .change_sets(session_id)
        .await?
        .into_iter()
        .map(Into::into)
        .collect())
}

/// The unified patch a change set recorded.
#[tauri::command]
pub async fn change_set_diff(
    sessions: State<'_, Sessions>,
    change_set_id: Uuid,
) -> Result<String, IpcError> {
    Ok(sessions.diff(change_set_id).await?)
}

/// Every few seconds, end detected sessions whose agent process exited and
/// tell the UI. Runs for the life of the app.
pub async fn reconcile_sessions(app: AppHandle) {
    use tauri::Manager;
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(5));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tick.tick().await;
        match app.state::<AgentSessions>().reconcile().await {
            Ok(ended) => {
                for stopped in ended {
                    tracing::info!(session = %stopped.session.id, "agent process exited");
                    events::session_updated(&app, &stopped.session);
                    if let Err(err) = &stopped.final_capture {
                        tracing::warn!(%err, session = %stopped.session.id, "final capture failed");
                    }
                }
            }
            Err(err) => tracing::warn!(%err, "session reconcile failed"),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn create_request_uses_camel_case_and_snake_case_enums() {
        let req: CreateTaskRequest = serde_json::from_value(json!({
            "projectId": "5b0f4d3e-7a53-4f0a-9d54-0c6d6a0f7c11",
            "title": "Add login",
            "criteria": [
                { "description": "Users can sign in", "verificationMethod": "evidence_required" },
                { "description": "Lint passes", "verificationMethod": "automated" },
            ],
        }))
        .unwrap();

        assert_eq!(req.description, "");
        assert_eq!(req.criteria.len(), 2);
        assert_eq!(req.criteria[0].id, None);
        assert_eq!(
            req.criteria[0].verification_method,
            VerificationMethod::EvidenceRequired
        );
    }

    #[test]
    fn unknown_verification_method_is_rejected() {
        let bad = serde_json::from_value::<CriterionInput>(
            json!({ "description": "x", "verificationMethod": "telepathy" }),
        );
        assert!(bad.is_err());
    }

    #[test]
    fn task_dto_serializes_the_documented_shape() {
        let project_id = Uuid::new_v4();
        let task = Task::new(
            project_id,
            "Add login",
            "",
            vec![CriterionDraft::new("works", VerificationMethod::Manual)],
        )
        .unwrap();

        let v = serde_json::to_value(TaskDto::from(task)).unwrap();

        assert_eq!(v["projectId"], json!(project_id));
        assert_eq!(v["status"], "draft");
        assert_eq!(v["startedAt"], json!(null));
        assert_eq!(v["baseline"], json!(null));
        assert_eq!(v["criteria"][0]["verificationMethod"], "manual");
        assert_eq!(v["criteria"][0]["status"], "unverified");
    }

    #[test]
    fn git_path_errors_carry_the_path_as_details() {
        let err = IpcError::from(ApplicationError::Git(GitError::NotARepository(
            PathBuf::from(r"C:\x"),
        )));
        assert_eq!(err.code, "not_a_repository");
        assert_eq!(err.details, Some(json!({ "path": r"C:\x" })));
    }

    #[test]
    fn details_are_omitted_from_the_wire_when_absent() {
        let err = IpcError::from(ApplicationError::TaskNotFound(Uuid::nil()));
        let wire = serde_json::to_value(err).unwrap();
        assert!(wire.get("details").is_none());
    }

    #[test]
    fn errors_map_to_stable_codes() {
        let code = |e: ApplicationError| IpcError::from(e).code;

        assert_eq!(
            code(ApplicationError::TaskNotFound(Uuid::nil())),
            "task_not_found"
        );
        assert_eq!(
            code(ApplicationError::Storage(StorageError::TaskNotFound(
                Uuid::nil()
            ))),
            "task_not_found"
        );
        assert_eq!(code(DomainError::EmptyTaskTitle.into()), "invalid_input");
        assert_eq!(code(DomainError::NoBaseline.into()), "invalid_state");
        assert_eq!(
            code(DomainError::TaskNotActive(TaskStatus::Draft).into()),
            "invalid_state"
        );
        assert_eq!(
            code(DomainError::InvalidObjectId("x".into()).into()),
            "invalid_input"
        );
        let outside = IpcError::from(ApplicationError::OutsideProject(PathBuf::from(r"C:\y")));
        assert_eq!(outside.code, "invalid_input");
        assert_eq!(outside.details, Some(json!({ "path": r"C:\y" })));
        assert_eq!(code(DomainError::NoCriteria.into()), "invalid_input");
        assert_eq!(
            code(DomainError::TaskNotEditable(TaskStatus::Completed).into()),
            "invalid_state"
        );
        assert_eq!(
            code(
                DomainError::InvalidTaskTransition {
                    from: TaskStatus::Draft,
                    to: TaskStatus::Completed
                }
                .into()
            ),
            "invalid_state"
        );
    }
}
