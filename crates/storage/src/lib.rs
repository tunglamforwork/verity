//! SQLite connection, migrations, repositories and persistence.

mod change_sets;
mod codec;
mod criteria;
mod database;
mod error;
mod evidence;
mod profiles;
mod projects;
mod runs;
mod sessions;
mod tasks;
mod worktrees;

pub use change_sets::ChangeSetRepository;
pub use criteria::CriterionRepository;
pub use database::Database;
pub use error::{StorageError, StorageResult};
pub use evidence::EvidenceRepository;
pub use profiles::ProfileRepository;
pub use projects::ProjectRepository;
pub use runs::RunRepository;
pub use sessions::SessionRepository;
pub use tasks::TaskRepository;
pub use worktrees::WorktreeRepository;
