//! Verification profiles and runs: DTOs and commands.

use serde::{Deserialize, Serialize};
use tauri::State;
use uuid::Uuid;
use verity_application::{ProfileService, VerificationService};
use verity_domain::{
    CheckCommand, CheckKind, CheckOutput, CheckStatus, CommandDraft, IsolationMode, ProfileCommand,
    RunStatus, VerificationCheck, VerificationProfile, VerificationRun,
};
use verity_git::GitCli;
use verity_verification::Suggestion;

use super::IpcError;

pub type Profiles = ProfileService;
pub type Verifications = VerificationService<GitCli>;

// ---------------------------------------------------------------------------
// Profiles
// ---------------------------------------------------------------------------

/// A command as the UI edits it. `id` names an existing command when
/// editing, so an unchanged command keeps its approval.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandInput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Uuid>,
    pub name: String,
    pub kind: CheckKind,
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub working_dir: Option<String>,
    pub timeout_secs: u32,
}

impl From<CommandInput> for CommandDraft {
    fn from(c: CommandInput) -> Self {
        Self {
            id: c.id,
            name: c.name,
            kind: c.kind,
            program: c.program,
            args: c.args,
            working_dir: c.working_dir,
            timeout_secs: c.timeout_secs,
        }
    }
}

impl From<CommandDraft> for CommandInput {
    fn from(c: CommandDraft) -> Self {
        Self {
            id: c.id,
            name: c.name,
            kind: c.kind,
            program: c.program,
            args: c.args,
            working_dir: c.working_dir,
            timeout_secs: c.timeout_secs,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileCommandDto {
    pub id: Uuid,
    pub name: String,
    pub kind: CheckKind,
    pub program: String,
    pub args: Vec<String>,
    pub working_dir: Option<String>,
    pub timeout_secs: u32,
    /// What approval binds to. Send it back with `profile_approve`.
    pub hash: String,
    /// Approved as it stands now.
    pub approved: bool,
    pub approved_at: Option<String>,
}

impl From<ProfileCommand> for ProfileCommandDto {
    fn from(c: ProfileCommand) -> Self {
        let approved = c.is_approved();
        Self {
            hash: c.hash(),
            approved_at: approved
                .then(|| c.approval.as_ref().map(|a| a.approved_at.to_rfc3339()))
                .flatten(),
            approved,
            id: c.id,
            name: c.name,
            kind: c.kind,
            program: c.program,
            args: c.args,
            working_dir: c.working_dir,
            timeout_secs: c.timeout_secs,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileDto {
    pub id: Uuid,
    pub project_id: Uuid,
    pub name: String,
    pub commands: Vec<ProfileCommandDto>,
    pub created_at: String,
    pub updated_at: String,
}

impl From<VerificationProfile> for ProfileDto {
    fn from(p: VerificationProfile) -> Self {
        Self {
            id: p.id,
            project_id: p.project_id,
            name: p.name,
            commands: p.commands.into_iter().map(Into::into).collect(),
            created_at: p.created_at.to_rfc3339(),
            updated_at: p.updated_at.to_rfc3339(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateProfileRequest {
    pub project_id: Uuid,
    pub name: String,
    #[serde(default)]
    pub commands: Vec<CommandInput>,
}

/// Full replacement of a profile's name and commands, in display order.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProfileRequest {
    pub profile_id: Uuid,
    pub name: String,
    pub commands: Vec<CommandInput>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandApproval {
    pub command_id: Uuid,
    /// The hash shown to the user next to the exact program and arguments.
    pub hash: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApproveProfileRequest {
    pub profile_id: Uuid,
    pub approvals: Vec<CommandApproval>,
}

/// Commands proposed from the repository's manifests. Unsaved; nothing was
/// run to find them.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestionDto {
    pub name: String,
    pub sources: Vec<String>,
    pub commands: Vec<CommandInput>,
}

impl From<Suggestion> for SuggestionDto {
    fn from(s: Suggestion) -> Self {
        Self {
            name: s.name,
            sources: s.sources,
            commands: s.commands.into_iter().map(Into::into).collect(),
        }
    }
}

fn drafts(inputs: Vec<CommandInput>) -> Vec<CommandDraft> {
    inputs.into_iter().map(Into::into).collect()
}

#[tauri::command]
pub async fn profile_list(
    profiles: State<'_, Profiles>,
    project_id: Uuid,
) -> Result<Vec<ProfileDto>, IpcError> {
    Ok(profiles
        .list(project_id)
        .await?
        .into_iter()
        .map(Into::into)
        .collect())
}

/// A new profile. Its commands start unapproved.
#[tauri::command]
pub async fn profile_create(
    profiles: State<'_, Profiles>,
    payload: CreateProfileRequest,
) -> Result<ProfileDto, IpcError> {
    let p = profiles
        .create(payload.project_id, payload.name, drafts(payload.commands))
        .await?;
    Ok(p.into())
}

#[tauri::command]
pub async fn profile_update(
    profiles: State<'_, Profiles>,
    payload: UpdateProfileRequest,
) -> Result<ProfileDto, IpcError> {
    let p = profiles
        .update(payload.profile_id, payload.name, drafts(payload.commands))
        .await?;
    Ok(p.into())
}

#[tauri::command]
pub async fn profile_delete(
    profiles: State<'_, Profiles>,
    profile_id: Uuid,
) -> Result<(), IpcError> {
    Ok(profiles.delete(profile_id).await?)
}

/// Approve commands as the user reviewed them. Fails with
/// `approval_outdated`, approving none, if any changed since.
#[tauri::command]
pub async fn profile_approve(
    profiles: State<'_, Profiles>,
    payload: ApproveProfileRequest,
) -> Result<ProfileDto, IpcError> {
    let approvals: Vec<(Uuid, String)> = payload
        .approvals
        .into_iter()
        .map(|a| (a.command_id, a.hash))
        .collect();
    Ok(profiles
        .approve(payload.profile_id, &approvals)
        .await?
        .into())
}

/// Read the project's `package.json` and `Cargo.toml` and propose commands.
#[tauri::command]
pub async fn profile_suggest(
    profiles: State<'_, Profiles>,
    project_id: Uuid,
) -> Result<SuggestionDto, IpcError> {
    Ok(profiles.suggest(project_id).await?.into())
}

// ---------------------------------------------------------------------------
// Runs
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartVerificationRequest {
    pub task_id: Uuid,
    /// Without one, only the built-in Git checks run.
    #[serde(default)]
    pub profile_id: Option<Uuid>,
    pub isolation_mode: IsolationMode,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartVerificationResponse {
    pub verification_run_id: Uuid,
    pub status: RunStatus,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckCommandDto {
    pub program: String,
    pub args: Vec<String>,
    pub working_dir: String,
    pub timeout_secs: u32,
    pub hash: String,
}

impl From<CheckCommand> for CheckCommandDto {
    fn from(c: CheckCommand) -> Self {
        Self {
            program: c.program,
            args: c.args,
            working_dir: c.working_dir.display().to_string(),
            timeout_secs: c.timeout_secs,
            hash: c.hash,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckOutputDto {
    pub stdout: String,
    pub stderr: String,
    pub stdout_bytes: u64,
    pub stderr_bytes: u64,
    /// Bytes were dropped from the middle of a stream; a marker line says
    /// where.
    pub truncated: bool,
}

impl From<CheckOutput> for CheckOutputDto {
    fn from(o: CheckOutput) -> Self {
        Self {
            stdout: o.stdout,
            stderr: o.stderr,
            stdout_bytes: o.stdout_bytes,
            stderr_bytes: o.stderr_bytes,
            truncated: o.truncated,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckDto {
    pub id: Uuid,
    pub position: u32,
    pub name: String,
    pub kind: CheckKind,
    /// `None` for the built-in Git checks.
    pub command: Option<CheckCommandDto>,
    pub status: CheckStatus,
    pub exit_code: Option<i32>,
    pub message: Option<String>,
    /// Retained output; `None` in run lists (`verification_list`).
    pub output: Option<CheckOutputDto>,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
}

impl From<VerificationCheck> for CheckDto {
    fn from(c: VerificationCheck) -> Self {
        Self {
            id: c.id,
            position: c.position,
            name: c.name,
            kind: c.kind,
            command: c.command.map(Into::into),
            status: c.status,
            exit_code: c.exit_code,
            message: c.message,
            output: c.output.map(Into::into),
            started_at: c.started_at.map(|d| d.to_rfc3339()),
            finished_at: c.finished_at.map(|d| d.to_rfc3339()),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunDto {
    pub id: Uuid,
    pub task_id: Uuid,
    pub profile_id: Option<Uuid>,
    pub profile_name: String,
    pub isolation_mode: IsolationMode,
    pub working_directory: String,
    pub status: RunStatus,
    pub error: Option<String>,
    pub created_at: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub checks: Vec<CheckDto>,
}

impl From<VerificationRun> for RunDto {
    fn from(r: VerificationRun) -> Self {
        Self {
            id: r.id,
            task_id: r.task_id,
            profile_id: r.profile_id,
            profile_name: r.profile_name,
            isolation_mode: r.isolation_mode,
            working_directory: r.working_directory.display().to_string(),
            status: r.status,
            error: r.error,
            created_at: r.created_at.to_rfc3339(),
            started_at: r.started_at.map(|d| d.to_rfc3339()),
            finished_at: r.finished_at.map(|d| d.to_rfc3339()),
            checks: r.checks.into_iter().map(Into::into).collect(),
        }
    }
}

/// Validate and queue a run; it executes in the background and reports
/// through `verification:*` events. Fails with `approval_required` (details
/// list the commands) when a profile command is not approved as it stands.
#[tauri::command]
pub async fn verification_start(
    runs: State<'_, Verifications>,
    payload: StartVerificationRequest,
) -> Result<StartVerificationResponse, IpcError> {
    let run = runs
        .start(payload.task_id, payload.profile_id, payload.isolation_mode)
        .await?;
    Ok(StartVerificationResponse {
        verification_run_id: run.id,
        status: run.status,
    })
}

/// Stop a queued or running run; the running check's process tree is ended.
#[tauri::command]
pub async fn verification_cancel(
    runs: State<'_, Verifications>,
    run_id: Uuid,
) -> Result<(), IpcError> {
    Ok(runs.cancel(run_id).await?)
}

/// A run with every check and its retained output, as persisted so far.
#[tauri::command]
pub async fn verification_get(
    runs: State<'_, Verifications>,
    run_id: Uuid,
) -> Result<RunDto, IpcError> {
    Ok(runs.get(run_id).await?.into())
}

/// A task's runs, newest first, without check output.
#[tauri::command]
pub async fn verification_list(
    runs: State<'_, Verifications>,
    task_id: Uuid,
) -> Result<Vec<RunDto>, IpcError> {
    Ok(runs
        .list(task_id)
        .await?
        .into_iter()
        .map(Into::into)
        .collect())
}
