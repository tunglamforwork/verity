//! Linked worktrees: one checkout per task, next to the user's own.

use std::path::{Path, PathBuf};

use crate::cli::{GitCli, check_object_id, normalize_path};
use crate::error::{GitError, GitResult};
use crate::{GitWorktrees, same_path};

/// One entry of `git worktree list`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeInfo {
    /// The worktree's directory, with platform-native separators.
    pub path: PathBuf,
    /// Full commit id checked out, or `None` on an unborn branch.
    pub head: Option<String>,
    /// Short branch name (`verity/x`, not `refs/heads/verity/x`), or `None`
    /// when HEAD is detached.
    pub branch: Option<String>,
    /// The repository's main work tree (always listed first by Git).
    pub is_main: bool,
    pub locked: bool,
    /// Git no longer finds the directory; `prune` would drop this entry.
    pub prunable: bool,
}

/// The same directory, even when one side is spelled differently (8.3 short
/// names, `\\?\` prefixes): Git prints paths in its own form. Works for a
/// directory that no longer exists, as long as one of its parents does.
fn same_location(a: &Path, b: &Path) -> bool {
    same_path(a, b) || same_path(&resolve(a), &resolve(b))
}

/// Canonicalize the deepest part of `path` that exists and append the rest.
/// A deleted worktree folder (`C:\Users\RUNNER~1\..\wt`) then still resolves
/// to the long form Git prints, because its parent exists.
fn resolve(path: &Path) -> PathBuf {
    let mut missing = Vec::new();
    let mut existing = path;
    loop {
        if let Ok(real) = std::fs::canonicalize(existing) {
            return missing.iter().rev().fold(real, |p, name| p.join(name));
        }
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                missing.push(name.to_owned());
                existing = parent;
            }
            _ => return path.to_path_buf(),
        }
    }
}

/// Longest branch name accepted for a new worktree.
const MAX_BRANCH_LEN: usize = 200;

/// A conservative subset of what `git check-ref-format --branch` allows.
///
/// The name ends up on Git's command line, so anything that could be read as
/// an option or a revision expression is refused before Git sees it.
pub(crate) fn check_branch_name(name: &str) -> GitResult<()> {
    let bad = name.is_empty()
        || name.len() > MAX_BRANCH_LEN
        || name.starts_with(['-', '/', '.'])
        || name.ends_with(['/', '.'])
        || name.ends_with(".lock")
        || name.contains("..")
        || name.contains("//")
        || name.contains("/.")
        || name == "HEAD"
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/'));
    if bad {
        Err(GitError::InvalidBranchName(name.to_owned()))
    } else {
        Ok(())
    }
}

/// Parse `git worktree list --porcelain -z`.
///
/// Each attribute is NUL-terminated and each worktree ends with an extra NUL:
/// `worktree <path>\0HEAD <oid>\0branch refs/heads/x\0\0`.
pub(crate) fn parse_worktree_list(output: &str) -> Result<Vec<WorktreeInfo>, String> {
    let mut list: Vec<WorktreeInfo> = Vec::new();
    let mut current: Option<WorktreeInfo> = None;
    for attr in output.split('\0') {
        if attr.is_empty() {
            list.extend(current.take());
            continue;
        }
        if let Some(path) = attr.strip_prefix("worktree ") {
            list.extend(current.take());
            current = Some(WorktreeInfo {
                path: normalize_path(path),
                head: None,
                branch: None,
                is_main: list.is_empty(),
                locked: false,
                prunable: false,
            });
            continue;
        }
        let Some(wt) = current.as_mut() else {
            return Err(format!("attribute before any worktree: {attr:?}"));
        };
        let (key, value) = attr.split_once(' ').unwrap_or((attr, ""));
        match key {
            "HEAD" => wt.head = Some(value.to_owned()).filter(|v| !v.bytes().all(|b| b == b'0')),
            "branch" => {
                wt.branch = Some(
                    value
                        .strip_prefix("refs/heads/")
                        .unwrap_or(value)
                        .to_owned(),
                );
            }
            "detached" => wt.branch = None,
            "locked" => wt.locked = true,
            "prunable" => wt.prunable = true,
            // `bare` and anything newer Git adds are not needed.
            _ => {}
        }
    }
    list.extend(current);
    Ok(list)
}

impl GitWorktrees for GitCli {
    async fn worktree_add(
        &self,
        repo: &Path,
        path: &Path,
        branch: &str,
        base: &str,
    ) -> GitResult<WorktreeInfo> {
        check_branch_name(branch)?;
        check_object_id(base)?;
        if tokio::fs::try_exists(path).await? {
            return Err(GitError::WorktreePathExists(path.to_path_buf()));
        }
        let path_str = path
            .to_str()
            .ok_or_else(|| GitError::PathNotFound(path.to_path_buf()))?;
        // A branch that exists already is not ours to delete if the add fails.
        let branch_ref = format!("refs/heads/{branch}");
        let branch_existed = self
            .run(
                Some(repo),
                &["rev-parse", "--verify", "--quiet", &branch_ref],
            )
            .await?
            .code
            == Some(0);

        let added = match self
            .run_timeout(
                Some(repo),
                &["worktree", "add", "-q", "-b", branch, "--", path_str, base],
                self.checkout_timeout(),
            )
            .await
        {
            Ok(out) => out.into_success().map(drop),
            Err(err) => Err(err),
        };
        if let Err(err) = added {
            // A timeout kills Git mid-checkout. Without this the half-written
            // folder, its locked Git record and the new branch stay behind:
            // Git lists a worktree the caller never learned about, and a retry
            // fails because the folder is taken.
            self.discard_partial_worktree(repo, path, branch, !branch_existed)
                .await;
            return Err(err);
        }

        self.worktree_list(repo)
            .await?
            .into_iter()
            .find(|wt| same_location(&wt.path, path))
            .ok_or_else(|| GitError::WorktreeNotFound(path.to_path_buf()))
    }

    async fn worktree_list(&self, repo: &Path) -> GitResult<Vec<WorktreeInfo>> {
        let out = self
            .run(Some(repo), &["worktree", "list", "--porcelain", "-z"])
            .await?
            .into_success()?;
        parse_worktree_list(&out.stdout_text_raw()?).map_err(|detail| GitError::InvalidOutput {
            command: out.command.clone(),
            detail,
        })
    }

    async fn worktree_remove(&self, repo: &Path, path: &Path, force: bool) -> GitResult<()> {
        let worktree = self
            .worktree_list(repo)
            .await?
            .into_iter()
            .find(|wt| same_location(&wt.path, path))
            .filter(|wt| !wt.is_main)
            .ok_or_else(|| GitError::WorktreeNotFound(path.to_path_buf()))?;

        // The directory is already gone: only Git's bookkeeping is left.
        if !tokio::fs::try_exists(&worktree.path).await? {
            return self.worktree_prune(repo).await;
        }

        if !force && self.has_unsaved_changes(&worktree.path).await? {
            return Err(GitError::WorktreeDirty(worktree.path));
        }

        let path_str = worktree
            .path
            .to_str()
            .ok_or_else(|| GitError::PathNotFound(worktree.path.clone()))?;
        let mut args = vec!["worktree", "remove"];
        if force {
            args.push("--force");
        }
        args.extend(["--", path_str]);
        self.run(Some(repo), &args).await?.into_success()?;
        Ok(())
    }

    async fn worktree_prune(&self, repo: &Path) -> GitResult<()> {
        self.run(Some(repo), &["worktree", "prune"])
            .await?
            .into_success()?;
        Ok(())
    }
}

impl GitCli {
    /// Undo a failed `worktree add`, best effort. The caller has checked that
    /// `path` did not exist beforehand, so whatever is there now is ours.
    async fn discard_partial_worktree(
        &self,
        repo: &Path,
        path: &Path,
        branch: &str,
        delete_branch: bool,
    ) {
        // Every step may fail (nothing to remove, already gone); the caller
        // reports the original error, so these results are deliberately ignored.
        if let Some(path_str) = path.to_str() {
            // Git locks a worktree while it is being created, and a killed
            // `git` leaves the lock: removing a locked worktree takes `-f -f`.
            let _ = self
                .run(
                    Some(repo),
                    &["worktree", "remove", "--force", "--force", "--", path_str],
                )
                .await;
        }
        let _ = tokio::fs::remove_dir_all(path).await;
        let _ = self.worktree_prune(repo).await;
        if delete_branch {
            let _ = self.run(Some(repo), &["branch", "-D", "--", branch]).await;
        }
    }

    /// Modified, staged or untracked (non-ignored) files in the work tree at
    /// `dir`. Commits on the worktree's branch are not "unsaved": the branch
    /// outlives the worktree.
    async fn has_unsaved_changes(&self, dir: &Path) -> GitResult<bool> {
        let out = self
            .run(
                Some(dir),
                &["status", "--porcelain=v1", "-z", "--untracked-files=normal"],
            )
            .await?
            .into_success()?;
        Ok(!out.stdout.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OID: &str = "0123456789abcdef0123456789abcdef01234567";

    #[test]
    fn list_parses_main_linked_detached_and_prunable_entries() {
        let out = format!(
            "worktree C:/r\0HEAD {OID}\0branch refs/heads/main\0\0\
             worktree C:/w t ü\0HEAD {OID}\0branch refs/heads/verity/abc\0locked\0\0\
             worktree C:/gone\0HEAD {OID}\0detached\0prunable gitdir file points to non-existent location\0\0"
        );
        let list = parse_worktree_list(&out).unwrap();
        assert_eq!(list.len(), 3);
        assert!(list[0].is_main);
        assert_eq!(list[0].branch.as_deref(), Some("main"));
        assert!(!list[1].is_main);
        assert_eq!(list[1].path, normalize_path("C:/w t ü"));
        assert_eq!(list[1].branch.as_deref(), Some("verity/abc"));
        assert!(list[1].locked && !list[1].prunable);
        assert_eq!(list[2].branch, None);
        assert!(list[2].prunable);
        assert_eq!(list[2].head.as_deref(), Some(OID));
    }

    #[test]
    fn unborn_head_is_none_and_empty_output_is_empty() {
        let zero = "0".repeat(40);
        let list = parse_worktree_list(&format!(
            "worktree /r\0HEAD {zero}\0branch refs/heads/main\0\0"
        ))
        .unwrap();
        assert_eq!(list[0].head, None);
        assert_eq!(parse_worktree_list(""), Ok(vec![]));
    }

    #[test]
    fn attributes_without_a_worktree_are_errors() {
        assert!(parse_worktree_list("HEAD abc\0\0").is_err());
    }

    #[test]
    fn branch_names_are_checked_before_reaching_git() {
        for ok in ["verity/task-1a2b", "feat_x", "a.b/c-d"] {
            assert!(check_branch_name(ok).is_ok(), "{ok}");
        }
        let long = "a".repeat(201);
        for bad in [
            "", "-b", "--force", "/x", "x/", ".x", "x.", "x.lock", "a..b", "a//b", "a/.b", "HEAD",
            "a b", "a~1", "a^", "a:b", "ü", &long,
        ] {
            assert!(
                matches!(check_branch_name(bad), Err(GitError::InvalidBranchName(_))),
                "{bad:?}"
            );
        }
    }
}
