//! Entities, value objects, enums and domain rules. No infrastructure dependencies.

mod error;
mod project;

pub use error::{DomainError, DomainResult};
pub use project::Project;
