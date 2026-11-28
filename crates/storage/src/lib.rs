//! SQLite connection, migrations, repositories and persistence.

mod database;
mod error;
mod projects;
mod tasks;

pub use database::Database;
pub use error::{StorageError, StorageResult};
pub use projects::ProjectRepository;
pub use tasks::TaskRepository;
