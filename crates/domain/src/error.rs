use thiserror::Error;

pub type DomainResult<T> = Result<T, DomainError>;

/// Violations of domain rules. Infrastructure failures live in their own crates.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DomainError {
    #[error("project name must not be empty")]
    EmptyProjectName,

    #[error("project name must be at most {max} characters")]
    ProjectNameTooLong { max: usize },

    #[error("project root path must be absolute: {0}")]
    RootPathNotAbsolute(String),

    #[error("project root path must not contain `..` segments: {0}")]
    RootPathTraversal(String),
}
