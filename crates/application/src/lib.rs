//! Use cases and orchestration across domain and infrastructure.

mod error;
mod projects;
mod tasks;

pub use error::{ApplicationError, ApplicationResult};
pub use projects::ProjectService;
pub use tasks::TaskService;
