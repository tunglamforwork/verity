//! Typed IPC surface: DTOs, error mapping and the project commands.
//!
//! DTOs are separate from domain entities so the wire format can evolve
//! without touching the domain.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::State;
use uuid::Uuid;
use verity_application::{ApplicationError, ProjectService, TaskService};
use verity_domain::{
    AcceptanceCriterion, CriterionDraft, CriterionStatus, DomainError, Project, Task, TaskStatus,
    VerificationMethod,
};
use verity_git::{GitCli, GitError, RepoInfo};
use verity_storage::StorageError;

pub type Projects = ProjectService<GitCli>;
pub type Tasks = TaskService;

#[derive(Debug, Serialize)]
pub struct IpcError {
    pub code: &'static str,
    pub message: String,
}

impl From<ApplicationError> for IpcError {
    fn from(err: ApplicationError) -> Self {
        let code = match &err {
            ApplicationError::ProjectNotFound(_) => "project_not_found",
            ApplicationError::TaskNotFound(_)
            | ApplicationError::Storage(StorageError::TaskNotFound(_)) => "task_not_found",
            // The request was well-formed, but the task's current status forbids it.
            ApplicationError::Domain(
                DomainError::TaskNotEditable(_) | DomainError::InvalidTaskTransition { .. },
            ) => "invalid_state",
            ApplicationError::Domain(_) => "invalid_input",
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
        Self {
            code,
            message: err.to_string(),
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
    projects: State<'_, Projects>,
    payload: CreateProjectRequest,
) -> Result<ProjectDto, IpcError> {
    Ok(projects.register(&payload.path, payload.name).await?.into())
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
        assert_eq!(v["criteria"][0]["verificationMethod"], "manual");
        assert_eq!(v["criteria"][0]["status"], "unverified");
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
