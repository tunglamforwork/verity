use std::path::{Component, Path};

use ignore::gitignore::{Gitignore, GitignoreBuilder};

/// Directory names skipped wherever they appear: Git's own data, dependency
/// folders and common build output. They churn constantly and never hold
/// the change a person is looking for.
pub const ALWAYS_IGNORED: [&str; 8] = [
    ".git",
    "node_modules",
    "target",
    ".venv",
    "__pycache__",
    ".next",
    ".turbo",
    ".vs",
];

/// Decides which paths under a root are worth reporting.
///
/// Applies [`ALWAYS_IGNORED`] to every path component, then the root's own
/// `.gitignore`. Nested `.gitignore` files are not read: the filter only
/// keeps noise out of change hints, and the Git change set applies the full
/// rules anyway.
#[derive(Debug, Clone)]
pub struct PathFilter {
    gitignore: Gitignore,
}

impl PathFilter {
    /// Build the filter for `root`, reading `root/.gitignore` if present. A
    /// malformed `.gitignore` line is skipped, as Git does.
    pub fn new(root: &Path) -> Self {
        let mut builder = GitignoreBuilder::new(root);
        let file = root.join(".gitignore");
        if file.is_file() {
            // Partial errors leave the valid lines in place.
            let _ = builder.add(file);
        }
        Self {
            gitignore: builder.build().unwrap_or_else(|_| Gitignore::empty()),
        }
    }

    /// Whether `rel` (relative to the root) should be left out. `is_dir` is
    /// whether it is (or was) a directory.
    pub fn is_ignored(&self, rel: &Path, is_dir: bool) -> bool {
        if rel.as_os_str().is_empty() {
            return true;
        }
        let always = rel.components().any(|c| match c {
            Component::Normal(name) => ALWAYS_IGNORED.iter().any(|i| name.eq_ignore_ascii_case(i)),
            // Not a plain relative path: refuse rather than guess.
            _ => true,
        });
        always
            || self
                .gitignore
                .matched_path_or_any_parents(rel, is_dir)
                .is_ignore()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn always_ignored_directories_match_at_any_depth() {
        let dir = tempfile::tempdir().unwrap();
        let f = PathFilter::new(dir.path());
        for p in [
            ".git/index",
            "node_modules/x/y.js",
            "packages/app/node_modules/z",
            "target/debug/a.exe",
            "Node_Modules/x",
        ] {
            assert!(f.is_ignored(Path::new(p), false), "{p}");
        }
        for p in ["src/main.rs", "targets.txt", "docs/git.md", ".gitignore"] {
            assert!(!f.is_ignored(Path::new(p), false), "{p}");
        }
    }

    #[test]
    fn root_gitignore_is_applied_including_directory_patterns() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(".gitignore"), "*.log\ndist/\n!keep.log\n").unwrap();
        let f = PathFilter::new(dir.path());
        assert!(f.is_ignored(Path::new("app.log"), false));
        assert!(f.is_ignored(Path::new("dist/bundle.js"), false));
        assert!(!f.is_ignored(Path::new("keep.log"), false));
        assert!(!f.is_ignored(Path::new("src/dist.rs"), false));
    }

    #[test]
    fn non_relative_paths_are_ignored_rather_than_guessed() {
        let dir = tempfile::tempdir().unwrap();
        let f = PathFilter::new(dir.path());
        assert!(f.is_ignored(Path::new(""), false));
        assert!(f.is_ignored(Path::new("../outside.txt"), false));
        assert!(f.is_ignored(&dir.path().join("abs.txt"), false));
    }
}
