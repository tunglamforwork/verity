//! Worktree lifecycle against real throwaway repositories.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::TempDir;
use verity_git::{GitCli, GitError, GitInspector, GitWorktrees, same_path};

fn git_output(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git must be installed to run these tests");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// A repository named with a space and non-ASCII, with one commit.
fn repo() -> (TempDir, PathBuf, String) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("my repo ü");
    fs::create_dir_all(&root).unwrap();
    git_output(&root, &["init", "-q", "-b", "main"]);
    fs::write(root.join("a.txt"), "one\n").unwrap();
    git_output(&root, &["add", "--all"]);
    git_output(&root, &["commit", "-q", "-m", "base"]);
    let head = git_output(&root, &["rev-parse", "HEAD"]);
    (dir, root, head)
}

fn canon(p: &Path) -> PathBuf {
    fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

#[tokio::test]
async fn add_list_and_remove_a_task_worktree() {
    let (dir, root, head) = repo();
    let git = GitCli::new();
    let wt_path = dir.path().join("worktrees").join("task ü 1");
    fs::create_dir_all(wt_path.parent().unwrap()).unwrap();

    let wt = git
        .worktree_add(&root, &wt_path, "verity/task-1", &head)
        .await
        .unwrap();
    assert!(same_path(&canon(&wt.path), &canon(&wt_path)));
    assert_eq!(wt.branch.as_deref(), Some("verity/task-1"));
    assert_eq!(wt.head.as_deref(), Some(head.as_str()));
    assert!(!wt.is_main);
    assert!(wt_path.join("a.txt").exists());

    // The worktree is its own work tree of the same repository.
    let info = git.inspect(&wt_path).await.unwrap();
    assert!(same_path(&canon(&info.root), &canon(&wt_path)));
    assert_eq!(info.current_branch.as_deref(), Some("verity/task-1"));

    let list = git.worktree_list(&root).await.unwrap();
    assert_eq!(list.len(), 2);
    assert!(list[0].is_main);
    assert!(same_path(&canon(&list[0].path), &canon(&root)));

    git.worktree_remove(&root, &wt_path, false).await.unwrap();
    assert!(!wt_path.exists());
    assert_eq!(git.worktree_list(&root).await.unwrap().len(), 1);
    // The branch, and so any commits made in the worktree, survive.
    assert_eq!(
        git_output(&root, &["branch", "--list", "verity/task-1"]),
        "verity/task-1"
    );
}

#[tokio::test]
async fn dirty_worktree_is_kept_unless_forced() {
    let (dir, root, head) = repo();
    let git = GitCli::new();
    let wt_path = dir.path().join("wt");
    git.worktree_add(&root, &wt_path, "verity/t", &head)
        .await
        .unwrap();

    fs::write(wt_path.join("untracked.txt"), "work\n").unwrap();
    let err = git
        .worktree_remove(&root, &wt_path, false)
        .await
        .unwrap_err();
    assert!(matches!(err, GitError::WorktreeDirty(_)), "{err}");
    assert!(wt_path.join("untracked.txt").exists());

    fs::remove_file(wt_path.join("untracked.txt")).unwrap();
    fs::write(wt_path.join("a.txt"), "changed\n").unwrap();
    assert!(matches!(
        git.worktree_remove(&root, &wt_path, false).await,
        Err(GitError::WorktreeDirty(_))
    ));

    git.worktree_remove(&root, &wt_path, true).await.unwrap();
    assert!(!wt_path.exists());
}

#[tokio::test]
async fn committed_work_in_a_worktree_does_not_block_removal() {
    let (dir, root, head) = repo();
    let git = GitCli::new();
    let wt_path = dir.path().join("wt");
    git.worktree_add(&root, &wt_path, "verity/t", &head)
        .await
        .unwrap();
    fs::write(wt_path.join("new.txt"), "n\n").unwrap();
    git_output(&wt_path, &["add", "--all"]);
    git_output(&wt_path, &["commit", "-q", "-m", "agent work"]);

    git.worktree_remove(&root, &wt_path, false).await.unwrap();
    assert_ne!(git_output(&root, &["rev-parse", "verity/t"]), head);
}

#[tokio::test]
async fn deleted_directory_is_pruned() {
    let (dir, root, head) = repo();
    let git = GitCli::new();
    let wt_path = dir.path().join("wt");
    git.worktree_add(&root, &wt_path, "verity/t", &head)
        .await
        .unwrap();
    fs::remove_dir_all(&wt_path).unwrap();

    let list = git.worktree_list(&root).await.unwrap();
    assert!(list[1].prunable);
    git.worktree_prune(&root).await.unwrap();
    assert_eq!(git.worktree_list(&root).await.unwrap().len(), 1);

    // Removing one whose directory vanished also just prunes.
    let wt2 = dir.path().join("wt2");
    git.worktree_add(&root, &wt2, "verity/t2", &head)
        .await
        .unwrap();
    fs::remove_dir_all(&wt2).unwrap();
    git.worktree_remove(&root, &wt2, false).await.unwrap();
    assert_eq!(git.worktree_list(&root).await.unwrap().len(), 1);
}

#[tokio::test]
async fn the_main_work_tree_is_never_removed() {
    let (_dir, root, _head) = repo();
    let git = GitCli::new();
    let err = git.worktree_remove(&root, &root, true).await.unwrap_err();
    assert!(matches!(err, GitError::WorktreeNotFound(_)), "{err}");
    assert!(root.join("a.txt").exists());
}

#[tokio::test]
async fn add_refuses_bad_input_before_running_git() {
    let (dir, root, head) = repo();
    let git = GitCli::new();
    let wt = dir.path().join("wt");

    assert!(matches!(
        git.worktree_add(&root, &wt, "--orphan", &head).await,
        Err(GitError::InvalidBranchName(_))
    ));
    assert!(matches!(
        git.worktree_add(&root, &wt, "verity/t", "HEAD").await,
        Err(GitError::InvalidObjectId(_))
    ));
    fs::create_dir(&wt).unwrap();
    assert!(matches!(
        git.worktree_add(&root, &wt, "verity/t", &head).await,
        Err(GitError::WorktreePathExists(_))
    ));
    assert_eq!(git.worktree_list(&root).await.unwrap().len(), 1);
}

#[tokio::test]
async fn existing_branch_name_fails_cleanly() {
    let (dir, root, head) = repo();
    let git = GitCli::new();
    git_output(&root, &["branch", "verity/taken"]);
    let err = git
        .worktree_add(&root, &dir.path().join("wt"), "verity/taken", &head)
        .await
        .unwrap_err();
    assert!(matches!(err, GitError::CommandFailed { .. }), "{err}");
}

#[tokio::test]
async fn failed_add_leaves_nothing_behind() {
    let (dir, root, head) = repo();
    // A zero time limit makes the add time out the way a huge checkout does.
    let git = GitCli::new().with_checkout_timeout(std::time::Duration::ZERO);
    let wt = dir.path().join("wt");

    let err = git
        .worktree_add(&root, &wt, "verity/t", &head)
        .await
        .unwrap_err();
    assert!(matches!(err, GitError::Timeout { .. }), "{err}");

    assert!(!wt.exists(), "partial folder must be removed");
    assert_eq!(git.worktree_list(&root).await.unwrap().len(), 1);
    assert_eq!(git_output(&root, &["branch", "--list", "verity/t"]), "");

    // So a retry with the normal limit works.
    GitCli::new()
        .worktree_add(&root, &wt, "verity/t", &head)
        .await
        .unwrap();
}

#[tokio::test]
async fn failed_add_keeps_a_branch_that_was_already_there() {
    let (dir, root, head) = repo();
    let git = GitCli::new();
    git_output(&root, &["branch", "verity/taken"]);
    let wt = dir.path().join("wt");

    assert!(
        git.worktree_add(&root, &wt, "verity/taken", &head)
            .await
            .is_err()
    );
    assert_eq!(
        git_output(&root, &["branch", "--list", "verity/taken"]),
        "verity/taken"
    );
}

#[tokio::test]
async fn unknown_path_is_not_found() {
    let (dir, root, _head) = repo();
    let git = GitCli::new();
    assert!(matches!(
        git.worktree_remove(&root, &dir.path().join("nope"), false)
            .await,
        Err(GitError::WorktreeNotFound(_))
    ));
}
