//! Acceptance criteria against runs: check mappings, reviews and run
//! evaluations. DTOs and commands.

use serde::{Deserialize, Serialize};
use tauri::State;
use uuid::Uuid;
use verity_application::{CriteriaService, RunEvaluation};
use verity_domain::{
    CheckKind, CheckStatus, CheckSupport, CheckTarget, CriterionEvaluation, CriterionReview,
    CriterionStatus, Reason, ReviewOutcome, Verdict, VerificationMethod,
};

use super::IpcError;

pub type Criteria = CriteriaService;

/// A check that supports a criterion: a profile command, or a built-in Git
/// check (`git_diff`, `changed_files`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum CheckTargetDto {
    Command { command_id: Uuid },
    Builtin { kind: CheckKind },
}

impl From<CheckTarget> for CheckTargetDto {
    fn from(t: CheckTarget) -> Self {
        match t {
            CheckTarget::Command(command_id) => Self::Command { command_id },
            CheckTarget::Builtin(kind) => Self::Builtin { kind },
        }
    }
}

impl From<CheckTargetDto> for CheckTarget {
    /// Whether a built-in kind really is built in is checked in the domain.
    fn from(t: CheckTargetDto) -> Self {
        match t {
            CheckTargetDto::Command { command_id } => Self::Command(command_id),
            CheckTargetDto::Builtin { kind } => Self::Builtin(kind),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CriterionChecksDto {
    pub criterion_id: Uuid,
    pub targets: Vec<CheckTargetDto>,
}

/// Replace one criterion's mapped checks.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetCriterionChecksRequest {
    pub task_id: Uuid,
    pub criterion_id: Uuid,
    pub targets: Vec<CheckTargetDto>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewCriterionRequest {
    pub run_id: Uuid,
    pub criterion_id: Uuid,
    pub outcome: ReviewOutcome,
    /// Required: what the reviewer looked at.
    pub note: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewDto {
    pub id: Uuid,
    pub run_id: Uuid,
    pub criterion_id: Uuid,
    pub outcome: ReviewOutcome,
    pub note: String,
    /// The criterion as it read when reviewed.
    pub criterion_description: String,
    pub verification_method: VerificationMethod,
    pub reviewed_at: String,
}

impl From<CriterionReview> for ReviewDto {
    fn from(r: CriterionReview) -> Self {
        Self {
            id: r.id,
            run_id: r.run_id,
            criterion_id: r.criterion_id,
            outcome: r.outcome,
            note: r.note,
            criterion_description: r.criterion_description,
            verification_method: r.verification_method,
            reviewed_at: r.reviewed_at.to_rfc3339(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReasonDto {
    /// Stable, for the UI to branch on.
    pub code: &'static str,
    pub message: String,
}

impl From<Reason> for ReasonDto {
    fn from(r: Reason) -> Self {
        Self {
            code: r.code(),
            message: r.describe(),
        }
    }
}

/// A mapped check and what the run has for it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckSupportDto {
    pub target: CheckTargetDto,
    pub label: String,
    /// `None` when the run has no such check.
    pub check_id: Option<Uuid>,
    pub status: Option<CheckStatus>,
    /// Whether its stored evidence still hashes as captured.
    pub evidence_intact: Option<bool>,
}

impl From<CheckSupport> for CheckSupportDto {
    fn from(s: CheckSupport) -> Self {
        Self {
            target: s.target.into(),
            label: s.label,
            check_id: s.found.as_ref().map(|f| f.check_id),
            status: s.found.as_ref().map(|f| f.status),
            evidence_intact: s.found.as_ref().map(|f| f.evidence_intact),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CriterionEvaluationDto {
    pub criterion_id: Uuid,
    pub status: CriterionStatus,
    pub reasons: Vec<ReasonDto>,
    pub checks: Vec<CheckSupportDto>,
    /// The latest review in this run; a reason says when it no longer counts.
    pub review: Option<ReviewDto>,
}

impl From<CriterionEvaluation> for CriterionEvaluationDto {
    fn from(e: CriterionEvaluation) -> Self {
        Self {
            criterion_id: e.criterion_id,
            status: e.status,
            reasons: e.reasons.into_iter().map(Into::into).collect(),
            checks: e.checks.into_iter().map(Into::into).collect(),
            review: e.review.map(Into::into),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunEvaluationDto {
    pub run_id: Uuid,
    pub task_id: Uuid,
    pub verdict: Verdict,
    /// In the task's criterion order.
    pub criteria: Vec<CriterionEvaluationDto>,
}

impl From<RunEvaluation> for RunEvaluationDto {
    fn from(e: RunEvaluation) -> Self {
        Self {
            run_id: e.run_id,
            task_id: e.task_id,
            verdict: e.verdict,
            criteria: e.criteria.into_iter().map(Into::into).collect(),
        }
    }
}

fn checks_dto(criterion_id: Uuid, targets: Vec<CheckTarget>) -> CriterionChecksDto {
    CriterionChecksDto {
        criterion_id,
        targets: targets.into_iter().map(Into::into).collect(),
    }
}

/// The checks mapped to each of a task's criteria, in criterion order.
#[tauri::command]
pub async fn criterion_checks_list(
    criteria: State<'_, Criteria>,
    task_id: Uuid,
) -> Result<Vec<CriterionChecksDto>, IpcError> {
    Ok(criteria
        .list_checks(task_id)
        .await?
        .into_iter()
        .map(|(id, targets)| checks_dto(id, targets))
        .collect())
}

/// Replace a criterion's mapped checks. Commands must belong to a profile
/// of the task's project.
#[tauri::command]
pub async fn criterion_checks_set(
    criteria: State<'_, Criteria>,
    payload: SetCriterionChecksRequest,
) -> Result<CriterionChecksDto, IpcError> {
    let targets = payload.targets.into_iter().map(Into::into).collect();
    let saved = criteria
        .set_checks(payload.task_id, payload.criterion_id, targets)
        .await?;
    Ok(checks_dto(payload.criterion_id, saved))
}

/// Record a reviewer's decision on a criterion for a finished run.
#[tauri::command]
pub async fn criterion_review(
    criteria: State<'_, Criteria>,
    payload: ReviewCriterionRequest,
) -> Result<ReviewDto, IpcError> {
    Ok(criteria
        .review(
            payload.run_id,
            payload.criterion_id,
            payload.outcome,
            payload.note,
        )
        .await?
        .into())
}

/// Every criterion of the run's task evaluated against the run, and the
/// verdict. Re-hashes the run's stored evidence.
#[tauri::command]
pub async fn verification_evaluate(
    criteria: State<'_, Criteria>,
    run_id: Uuid,
) -> Result<RunEvaluationDto, IpcError> {
    Ok(criteria.evaluate(run_id).await?.into())
}
