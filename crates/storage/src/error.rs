use thiserror::Error;
use verity_domain::DomainError;

pub type StorageResult<T> = Result<T, StorageError>;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),

    #[error("migration failed: {0}")]
    Migration(#[from] sqlx::migrate::MigrateError),

    #[error("could not prepare database directory: {0}")]
    Io(#[from] std::io::Error),

    #[error("a project is already registered for {0}")]
    DuplicateProject(String),

    #[error("task not found: {0}")]
    TaskNotFound(uuid::Uuid),

    #[error("agent session not found: {0}")]
    SessionNotFound(uuid::Uuid),

    /// A stored row no longer satisfies domain invariants or has a malformed column.
    #[error("corrupt stored data: {0}")]
    CorruptData(String),

    #[error(transparent)]
    Domain(#[from] DomainError),
}
