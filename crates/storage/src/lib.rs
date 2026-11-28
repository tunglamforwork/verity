//! SQLite connection, migrations, repositories and persistence.

mod database;
mod error;
mod projects;

pub use database::Database;
pub use error::{StorageError, StorageResult};
pub use projects::ProjectRepository;
