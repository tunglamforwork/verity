//! Entities, value objects, enums and domain rules. No infrastructure dependencies.

mod change_set;
mod criterion;
mod error;
mod project;
mod session;
mod task;
mod worktree;

pub use change_set::{Baseline, ChangeKind, ChangeSet, ChangedFile, validate_object_id};
pub use criterion::{AcceptanceCriterion, CriterionDraft, CriterionStatus, VerificationMethod};
pub use error::{DomainError, DomainResult};
pub use project::Project;
pub use session::{AgentSession, AgentType, AttributionConfidence, SessionOrigin, SessionStatus};
pub use task::{Task, TaskStatus};
pub use worktree::TaskWorktree;
