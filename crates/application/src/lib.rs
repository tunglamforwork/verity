//! Use cases and orchestration across domain and infrastructure.

mod agents;
mod error;
mod projects;
mod sessions;
mod tasks;
mod worktrees;

pub use agents::{AgentService, SessionCandidate, StoppedSession};
pub use error::{ApplicationError, ApplicationResult};
pub use projects::ProjectService;
pub use sessions::SessionService;
pub use tasks::TaskService;
pub use worktrees::{WorktreeService, WorktreeStatus};
