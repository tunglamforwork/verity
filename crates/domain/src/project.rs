use std::path::{Component, Path, PathBuf};

use chrono::{DateTime, SubsecRound, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{DomainError, DomainResult};

const MAX_NAME_LEN: usize = 120;

/// A registered local Git repository.
///
/// Validation here is purely lexical. Resolving symlinks and confirming the
/// path is a Git repository requires the filesystem, so the application layer
/// canonicalizes and checks before constructing a `Project`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: Uuid,
    pub name: String,
    pub root_path: PathBuf,
    pub default_branch: Option<String>,
    pub created_at: DateTime<Utc>,
}

impl Project {
    /// Create a new project with a fresh id and the current timestamp.
    pub fn new(
        name: impl Into<String>,
        root_path: impl Into<PathBuf>,
        default_branch: Option<String>,
    ) -> DomainResult<Self> {
        Self::from_parts(
            Uuid::new_v4(),
            name.into(),
            root_path.into(),
            default_branch,
            // Storage keeps microseconds; truncate so a new project equals its stored copy.
            Utc::now().trunc_subsecs(6),
        )
    }

    /// Rebuild a project from persisted values, re-checking the invariants.
    pub fn from_parts(
        id: Uuid,
        name: String,
        root_path: PathBuf,
        default_branch: Option<String>,
        created_at: DateTime<Utc>,
    ) -> DomainResult<Self> {
        let name = validate_name(name)?;
        validate_root_path(&root_path)?;
        let default_branch = default_branch
            .map(|b| b.trim().to_owned())
            .filter(|b| !b.is_empty());

        Ok(Self {
            id,
            name,
            root_path,
            default_branch,
            created_at,
        })
    }
}

fn validate_name(name: String) -> DomainResult<String> {
    let name = name.trim().to_owned();
    if name.is_empty() {
        return Err(DomainError::EmptyProjectName);
    }
    if name.chars().count() > MAX_NAME_LEN {
        return Err(DomainError::ProjectNameTooLong { max: MAX_NAME_LEN });
    }
    Ok(name)
}

fn validate_root_path(path: &Path) -> DomainResult<()> {
    let display = || path.display().to_string();
    if !path.is_absolute() {
        return Err(DomainError::RootPathNotAbsolute(display()));
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(DomainError::RootPathTraversal(display()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn abs(p: &str) -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(format!("C:\\{p}"))
        } else {
            PathBuf::from(format!("/{p}"))
        }
    }

    #[test]
    fn creates_project_and_trims_fields() {
        let p = Project::new("  verity  ", abs("repos\\verity"), Some(" main ".into())).unwrap();
        assert_eq!(p.name, "verity");
        assert_eq!(p.default_branch.as_deref(), Some("main"));
    }

    #[test]
    fn blank_default_branch_becomes_none() {
        let p = Project::new("verity", abs("repos"), Some("  ".into())).unwrap();
        assert_eq!(p.default_branch, None);
    }

    #[test]
    fn rejects_empty_name() {
        assert_eq!(
            Project::new("   ", abs("repos"), None).unwrap_err(),
            DomainError::EmptyProjectName
        );
    }

    #[test]
    fn rejects_overlong_name() {
        let name = "x".repeat(MAX_NAME_LEN + 1);
        assert_eq!(
            Project::new(name, abs("repos"), None).unwrap_err(),
            DomainError::ProjectNameTooLong { max: MAX_NAME_LEN }
        );
    }

    #[test]
    fn rejects_relative_path() {
        assert!(matches!(
            Project::new("verity", "repos/verity", None).unwrap_err(),
            DomainError::RootPathNotAbsolute(_)
        ));
    }

    #[test]
    fn rejects_parent_dir_segments() {
        let path = abs("repos").join("..").join("other");
        assert!(matches!(
            Project::new("verity", path, None).unwrap_err(),
            DomainError::RootPathTraversal(_)
        ));
    }
}
