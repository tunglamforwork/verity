//! Change capture against real throwaway repositories.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::TempDir;
use verity_git::{ChangeSnapshot, FileChange, FileChangeKind, GitCli, GitError, GitInspector};

fn git_output(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .env_remove("GIT_DIR") // one test sets it for this process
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

fn git(dir: &Path, args: &[&str]) {
    git_output(dir, args);
}

/// A repository with one commit holding `a.txt` (3 lines) and `b.txt`.
/// Returns the temp dir, the repository root and the commit id.
fn repo_named(name: &str) -> (TempDir, PathBuf, String) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join(name);
    fs::create_dir_all(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "core.autocrlf", "false"]);
    fs::write(root.join("a.txt"), "one\ntwo\nthree\n").unwrap();
    fs::write(root.join("b.txt"), "bee\n").unwrap();
    git(&root, &["add", "--all"]);
    git(&root, &["commit", "-q", "-m", "base"]);
    let head = git_output(&root, &["rev-parse", "HEAD"]);
    (dir, root, head)
}

fn repo() -> (TempDir, PathBuf, String) {
    repo_named("repo")
}

fn file<'a>(snap: &'a ChangeSnapshot, path: &str) -> &'a FileChange {
    snap.files
        .iter()
        .find(|f| f.path == path)
        .unwrap_or_else(|| panic!("{path} not in {:?}", snap.files))
}

#[tokio::test]
async fn clean_tree_has_no_changes_and_snapshots_the_head_tree() {
    let (_dir, root, head) = repo();

    let snap = GitCli::new().snapshot(&root, Some(&head)).await.unwrap();

    assert_eq!(snap.base_commit.as_deref(), Some(head.as_str()));
    assert!(snap.files.is_empty(), "{:?}", snap.files);
    assert_eq!(snap.tree, git_output(&root, &["rev-parse", "HEAD^{tree}"]));
}

#[tokio::test]
async fn committed_staged_unstaged_and_untracked_changes_are_all_captured() {
    let (_dir, root, base) = repo();
    // Committed after the baseline.
    fs::write(root.join("committed.txt"), "c\n").unwrap();
    git(&root, &["add", "committed.txt"]);
    git(&root, &["commit", "-q", "-m", "later"]);
    // Staged, not committed.
    fs::write(root.join("staged.txt"), "s\n").unwrap();
    git(&root, &["add", "staged.txt"]);
    // Unstaged edit and deletion of tracked files.
    fs::write(root.join("a.txt"), "one\n2\nthree\nfour\n").unwrap();
    fs::remove_file(root.join("b.txt")).unwrap();
    // Untracked, in a new folder.
    fs::create_dir(root.join("new dir")).unwrap();
    fs::write(root.join("new dir").join("untracked.txt"), "u\nu\n").unwrap();

    let snap = GitCli::new().snapshot(&root, Some(&base)).await.unwrap();

    let paths: Vec<_> = snap.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "a.txt",
            "b.txt",
            "committed.txt",
            "new dir/untracked.txt",
            "staged.txt"
        ]
    );
    let a = file(&snap, "a.txt");
    assert_eq!(a.kind, FileChangeKind::Modified);
    assert_eq!((a.additions, a.deletions), (Some(2), Some(1)));
    assert_eq!(file(&snap, "b.txt").kind, FileChangeKind::Deleted);
    for added in ["committed.txt", "staged.txt", "new dir/untracked.txt"] {
        assert_eq!(file(&snap, added).kind, FileChangeKind::Added, "{added}");
    }
    assert_eq!(file(&snap, "new dir/untracked.txt").additions, Some(2));
}

#[tokio::test]
async fn the_users_index_is_left_exactly_as_it_was() {
    let (_dir, root, base) = repo();
    fs::write(root.join("staged.txt"), "s\n").unwrap();
    git(&root, &["add", "staged.txt"]);
    fs::write(root.join("untracked.txt"), "u\n").unwrap();
    fs::write(root.join("a.txt"), "edited\n").unwrap();
    let index = root.join(".git").join("index");
    let before = fs::read(&index).unwrap();
    let status_before = git_output(&root, &["status", "--porcelain"]);

    GitCli::new().snapshot(&root, Some(&base)).await.unwrap();

    assert_eq!(fs::read(&index).unwrap(), before, "index bytes changed");
    assert_eq!(git_output(&root, &["status", "--porcelain"]), status_before);
}

#[tokio::test]
async fn ignored_files_are_not_changes() {
    let (_dir, root, base) = repo();
    fs::write(root.join(".gitignore"), "*.log\ntarget/\n").unwrap();
    fs::write(root.join("debug.log"), "x").unwrap();
    fs::create_dir(root.join("target")).unwrap();
    fs::write(root.join("target").join("out.bin"), "x").unwrap();

    let snap = GitCli::new().snapshot(&root, Some(&base)).await.unwrap();

    let paths: Vec<_> = snap.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, [".gitignore"]);
}

#[tokio::test]
async fn renames_and_binary_files_are_reported() {
    let (_dir, root, base) = repo();
    fs::rename(root.join("a.txt"), root.join("renamed.txt")).unwrap();
    fs::write(root.join("image.bin"), [0u8, 159, 146, 150, 0, 1]).unwrap();

    let snap = GitCli::new().snapshot(&root, Some(&base)).await.unwrap();

    let renamed = file(&snap, "renamed.txt");
    assert_eq!(renamed.kind, FileChangeKind::Renamed);
    assert_eq!(renamed.old_path.as_deref(), Some("a.txt"));
    let binary = file(&snap, "image.bin");
    assert_eq!(binary.kind, FileChangeKind::Added);
    assert_eq!((binary.additions, binary.deletions), (None, None));
    assert_eq!(snap.files.len(), 2);
}

#[tokio::test]
async fn repository_without_commits_compares_with_an_empty_tree() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("fresh");
    fs::create_dir_all(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    fs::write(root.join("first.txt"), "hello\n").unwrap();

    let snap = GitCli::new().snapshot(&root, None).await.unwrap();

    assert_eq!(snap.base_commit, None);
    assert_eq!(snap.files.len(), 1);
    assert_eq!(file(&snap, "first.txt").kind, FileChangeKind::Added);
    // Still no index: capture used its own.
    assert!(!root.join(".git").join("index").exists());
}

#[tokio::test]
async fn diff_rebuilds_the_patch_from_the_snapshot_after_the_tree_moves_on() {
    let (_dir, root, base) = repo();
    fs::write(root.join("a.txt"), "one\nTWO\nthree\n").unwrap();
    let cli = GitCli::new();
    let snap = cli.snapshot(&root, Some(&base)).await.unwrap();
    // Later edits must not leak into the captured change set.
    fs::write(root.join("a.txt"), "something else entirely\n").unwrap();

    let patch = cli.diff(&root, Some(&base), &snap.tree).await.unwrap();

    assert!(patch.contains("diff --git a/a.txt b/a.txt"), "{patch}");
    assert!(patch.contains("-two\n+TWO\n"), "{patch}");
    assert!(!patch.contains("something else"), "{patch}");
}

#[tokio::test]
async fn non_ascii_paths_and_spaces_survive() {
    let (_dir, root, base) = repo_named("my répo 日本");
    fs::write(root.join("naïve file ü.txt"), "x\n").unwrap();

    let snap = GitCli::new().snapshot(&root, Some(&base)).await.unwrap();

    assert_eq!(snap.files.len(), 1);
    assert_eq!(snap.files[0].path, "naïve file ü.txt");
}

#[tokio::test]
async fn ids_that_are_not_full_hex_never_reach_git() {
    let (_dir, root, head) = repo();
    let marker = root.join("written-by-git");
    let option = format!("--output={}", marker.display());
    let cli = GitCli::new();

    for bad in [option.as_str(), "HEAD", "HEAD~1", &head[..12]] {
        assert!(
            matches!(
                cli.snapshot(&root, Some(bad)).await,
                Err(GitError::InvalidObjectId(_))
            ),
            "{bad}"
        );
        assert!(
            matches!(
                cli.diff(&root, Some(&head), bad).await,
                Err(GitError::InvalidObjectId(_))
            ),
            "{bad}"
        );
    }
    assert!(!marker.exists());
}

#[tokio::test]
async fn unknown_base_commit_is_a_command_failure() {
    let (_dir, root, _) = repo();
    let missing = "0123456789abcdef0123456789abcdef01234567";
    assert!(matches!(
        GitCli::new().snapshot(&root, Some(missing)).await,
        Err(GitError::CommandFailed { .. })
    ));
}

/// A repository's config can name programs for diffs to run. Capturing and
/// diffing an untrusted repository must never execute them. `diff-tree` (the
/// plumbing Verity uses) ignores them today, and `DIFF_ARGS` also passes
/// `--no-ext-diff --no-textconv`; this test guards the behaviour if either
/// changes, for example a switch to porcelain `git diff`.
#[tokio::test]
async fn repository_diff_programs_are_never_executed() {
    let (dir, root, base) = repo();
    let marker = dir.path().join("marker-ran");
    let hook = format!("touch '{}'", marker.to_string_lossy().replace('\\', "/"));
    git(&root, &["config", "diff.external", &hook]);
    git(&root, &["config", "diff.evil.textconv", &hook]);
    git(&root, &["config", "core.fsmonitor", &hook]);
    fs::write(root.join(".gitattributes"), "*.txt diff=evil\n").unwrap();
    fs::write(root.join("a.txt"), "changed\n").unwrap();

    let cli = GitCli::new();
    let snap = cli.snapshot(&root, Some(&base)).await.unwrap();
    cli.diff(&root, Some(&base), &snap.tree).await.unwrap();

    assert!(!marker.exists(), "repository config executed a command");
}

/// Verity's own environment must not redirect Git to another repository.
#[tokio::test]
async fn inherited_git_environment_is_ignored() {
    let (_dir, root, base) = repo();
    let (_other_dir, other, _) = repo_named("other");
    fs::write(root.join("mine.txt"), "x\n").unwrap();

    // SAFETY: this test binary sets no other environment concurrently that
    // Git reads; the variable only ever points at a valid repository.
    unsafe { std::env::set_var("GIT_DIR", other.join(".git")) };
    let result = GitCli::new().snapshot(&root, Some(&base)).await;
    unsafe { std::env::remove_var("GIT_DIR") };

    let snap = result.unwrap();
    assert_eq!(snap.files.len(), 1);
    assert_eq!(snap.files[0].path, "mine.txt");
}
