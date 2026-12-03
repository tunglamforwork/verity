//! Entities, value objects, enums and domain rules. No infrastructure dependencies.

mod change_set;
mod criterion;
mod error;
mod evidence;
mod profile;
mod project;
mod run;
mod session;
mod task;
mod worktree;

pub use change_set::{Baseline, ChangeKind, ChangeSet, ChangedFile, validate_object_id};
pub use criterion::{AcceptanceCriterion, CriterionDraft, CriterionStatus, VerificationMethod};
pub use error::{DomainError, DomainResult};
pub use evidence::{
    Evidence, EvidenceKind, EvidenceSource, Integrity, validate_sha256, validate_storage_path,
};
pub use profile::{
    Approval, CheckKind, CommandDraft, MAX_TIMEOUT_SECS, MIN_TIMEOUT_SECS, ProfileCommand,
    VerificationProfile, command_hash,
};
pub use project::Project;
pub use run::{
    BUILTIN_ONLY, CheckCommand, CheckOutput, CheckResult, CheckStatus, IsolationMode, PlannedCheck,
    RunStatus, VerificationCheck, VerificationRun,
};
pub use session::{AgentSession, AgentType, AttributionConfidence, SessionOrigin, SessionStatus};
pub use task::{Task, TaskStatus};
pub use worktree::TaskWorktree;
