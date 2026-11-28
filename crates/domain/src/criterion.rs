use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// How a criterion is expected to be evaluated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationMethod {
    /// Evaluated by running configured checks.
    Automated,
    /// Reviewed and signed off by a person.
    Manual,
    /// Needs a supporting artifact (log, diff, screenshot) to count as met.
    EvidenceRequired,
}

impl VerificationMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Automated => "automated",
            Self::Manual => "manual",
            Self::EvidenceRequired => "evidence_required",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "automated" => Some(Self::Automated),
            "manual" => Some(Self::Manual),
            "evidence_required" => Some(Self::EvidenceRequired),
            _ => None,
        }
    }
}

/// Outcome of evaluating a criterion. `Failed`, `Unverified` and
/// `Inconclusive` are deliberately distinct: only `Passed` counts as met.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CriterionStatus {
    Passed,
    Failed,
    /// Not evaluated yet. Every new or edited criterion starts here.
    Unverified,
    /// Evaluated, but the evidence does not settle the question.
    Inconclusive,
}

impl CriterionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Unverified => "unverified",
            Self::Inconclusive => "inconclusive",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "passed" => Some(Self::Passed),
            "failed" => Some(Self::Failed),
            "unverified" => Some(Self::Unverified),
            "inconclusive" => Some(Self::Inconclusive),
            _ => None,
        }
    }
}

/// A specific, checkable outcome a task must achieve.
///
/// Order within a task is meaningful and is owned by [`crate::Task`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcceptanceCriterion {
    pub id: Uuid,
    pub task_id: Uuid,
    pub description: String,
    pub verification_method: VerificationMethod,
    pub status: CriterionStatus,
}

/// Caller-supplied criterion content. `id` is `None` for a new criterion and
/// names an existing one when editing a task, so ids stay stable across edits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CriterionDraft {
    pub id: Option<Uuid>,
    pub description: String,
    pub verification_method: VerificationMethod,
}

impl CriterionDraft {
    pub fn new(description: impl Into<String>, verification_method: VerificationMethod) -> Self {
        Self {
            id: None,
            description: description.into(),
            verification_method,
        }
    }
}
