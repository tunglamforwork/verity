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
use verity_application::{
    ApplicationError, ProjectService, TaskService, WorktreeService, WorktreeStatus,
};
use verity_domain::{
    AcceptanceCriterion, Baseline, CriterionDraft, CriterionStatus, DomainError, Project, Task,
    TaskStatus, TaskWorktree, VerificationMethod,
};
use verity_git::{GitCli, GitError, RepoInfo};
use verity_storage::StorageError;

use crate::watch;

pub type Projects = ProjectService<GitCli>;
pub type Tasks = TaskService<GitCli>;
pub type Worktrees = WorktreeService<GitCli>;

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
            ApplicationError::WorktreeNotFound(_)
            | ApplicationError::Git(GitError::WorktreeNotFound(_)) => "worktree_not_found",
            ApplicationError::Git(GitError::WorktreeDirty(_)) => "worktree_dirty",
            ApplicationError::WorktreeExists(_)
            | ApplicationError::Git(GitError::WorktreePathExists(_)) => "invalid_state",
            ApplicationError::Git(GitError::InvalidBranchName(_)) => "invalid_input",
            // The request was well-formed, but the current status forbids it.
            ApplicationError::Domain(
                DomainError::TaskNotEditable(_)
                | DomainError::InvalidTaskTransition { .. }
                | DomainError::TaskNotActive(_)
                | DomainError::InvalidSessionTransition { .. }
                | DomainError::NoBaseline,
            ) => "invalid_state",
            ApplicationError::Domain(_) | ApplicationError::OutsideProject(_) => "invalid_input",
            ApplicationError::Storage(StorageError::DuplicateProject(_)) => "duplicate_project",
            ApplicationError::Storage(_) => "storage_error",
            ApplicationError::Git(GitError::NotInstalled) => "git_not_installed",
            ApplicationError::Git(GitError::PathNotFound(_)) => "path_not_found",
            ApplicationError::Git(GitError::NotARepository(_)) => "not_a_repository",
            ApplicationError::Git(_) => "git_error",
        };
        if code == "storage_error" || code == "git_error" {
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
