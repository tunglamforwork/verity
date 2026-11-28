//! Entities, value objects, enums and domain rules. No infrastructure dependencies.

mod criterion;
mod error;
mod project;
mod task;

pub use criterion::{AcceptanceCriterion, CriterionDraft, CriterionStatus, VerificationMethod};
pub use error::{DomainError, DomainResult};
pub use project::Project;
pub use task::{Task, TaskStatus};
