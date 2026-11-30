//! Use cases and orchestration across domain and infrastructure.

mod agents;
mod error;
mod profiles;
mod projects;
mod sessions;
mod tasks;
mod verification;
mod worktrees;

pub use agents::{AgentService, SessionCandidate, StoppedSession};
pub use error::{ApplicationError, ApplicationResult};
pub use profiles::ProfileService;
pub use projects::ProjectService;
pub use sessions::SessionService;
pub use tasks::TaskService;
pub use verification::{VerificationEvents, VerificationService};
pub use worktrees::{WorktreeService, WorktreeStatus};
