//! Integration tests against real throwaway repositories.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use tempfile::TempDir;
use verity_git::{GitCli, GitError, GitInspector};

/// Run git synchronously with an identity and no dependence on user config.
fn git(dir: &Path, args: &[&str]) {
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
}

fn init_repo(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "-q", "-b", "main"]);
}

fn commit_file(dir: &Path, name: &str) {
    fs::write(dir.join(name), "content").unwrap();
    git(dir, &["add", "--all"]);
    git(dir, &["commit", "-q", "-m", "commit"]);
}

/// Compare paths as the filesystem sees them. Both sides are canonicalized
/// first, because `%TEMP%` can be an 8.3 short path (`C:\Users\RUNNER~1\...` on
/// GitHub's Windows runners) while Git reports the long form. Then case,
/// separator style and the `\\?\` verbatim prefix are ignored.
fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        let p = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let s = p.to_string_lossy().to_lowercase().replace('\\', "/");
        s.strip_prefix("//?/").map(str::to_owned).unwrap_or(s)
    };
    norm(a) == norm(b)
}

fn tmp() -> TempDir {
    tempfile::tempdir().unwrap()
}

#[tokio::test]
async fn reports_git_version() {
    let version = GitCli::new().version().await.unwrap();
    assert!(
        version.chars().next().unwrap().is_ascii_digit(),
        "{version}"
    );
}

#[tokio::test]
async fn missing_git_executable_is_not_installed() {
    let cli = GitCli::new().with_executable("verity-no-such-git-binary");
    assert!(matches!(cli.version().await, Err(GitError::NotInstalled)));

    let dir = tmp();
    assert!(matches!(
        cli.inspect(dir.path()).await,
        Err(GitError::NotInstalled)
    ));
}

#[tokio::test]
async fn nonexistent_path_is_reported_as_path_not_found() {
    let dir = tmp();
    let missing = dir.path().join("nope");
    assert!(matches!(
        GitCli::new().inspect(&missing).await,
        Err(GitError::PathNotFound(_))
    ));
}

#[tokio::test]
async fn file_path_is_reported_as_path_not_found() {
    let dir = tmp();
    let file = dir.path().join("a.txt");
    fs::write(&file, "x").unwrap();
    assert!(matches!(
        GitCli::new().inspect(&file).await,
        Err(GitError::PathNotFound(_))
    ));
}

#[tokio::test]
async fn plain_directory_is_not_a_repository() {
    let dir = tmp();
    // The temp dir could sit inside some repo on odd setups; isolate it.
    let isolated = dir.path().join("plain");
    fs::create_dir_all(&isolated).unwrap();

    let err = GitCli::new().inspect(&isolated).await.unwrap_err();
    assert!(matches!(err, GitError::NotARepository(_)), "{err}");
}

#[tokio::test]
async fn bare_repository_is_not_a_repository() {
    let dir = tmp();
    git(dir.path(), &["init", "-q", "--bare", "bare.git"]);
    let err = GitCli::new()
        .inspect(&dir.path().join("bare.git"))
        .await
        .unwrap_err();
    assert!(matches!(err, GitError::NotARepository(_)), "{err}");
}

#[tokio::test]
async fn fresh_repository_has_branch_but_no_commit() {
    let dir = tmp();
    let repo = dir.path().join("repo");
    init_repo(&repo);

    let info = GitCli::new().inspect(&repo).await.unwrap();
    assert_eq!(info.current_branch.as_deref(), Some("main"));
    assert_eq!(info.default_branch.as_deref(), Some("main"));
    assert_eq!(info.head_commit, None);
    assert!(!info.is_dirty);
    assert!(
        same_path(&info.root, &repo),
        "{:?} vs {:?}",
        info.root,
        repo
    );
}

#[tokio::test]
async fn committed_repository_is_clean_with_head_commit() {
    let dir = tmp();
    let repo = dir.path().join("repo");
    init_repo(&repo);
    commit_file(&repo, "a.txt");

    let info = GitCli::new().inspect(&repo).await.unwrap();
    let head = info.head_commit.expect("has a commit");
    assert_eq!(head.len(), 40);
    assert!(head.chars().all(|c| c.is_ascii_hexdigit()));
    assert!(!info.is_dirty);
}

#[tokio::test]
async fn untracked_file_makes_repository_dirty() {
    let dir = tmp();
    let repo = dir.path().join("repo");
    init_repo(&repo);
    commit_file(&repo, "a.txt");
    fs::write(repo.join("new.txt"), "x").unwrap();

    assert!(GitCli::new().inspect(&repo).await.unwrap().is_dirty);
}

#[tokio::test]
async fn modified_tracked_file_makes_repository_dirty() {
    let dir = tmp();
    let repo = dir.path().join("repo");
    init_repo(&repo);
    commit_file(&repo, "a.txt");
    fs::write(repo.join("a.txt"), "changed").unwrap();

    assert!(GitCli::new().inspect(&repo).await.unwrap().is_dirty);
}

#[tokio::test]
async fn ignored_files_do_not_make_repository_dirty() {
    let dir = tmp();
    let repo = dir.path().join("repo");
    init_repo(&repo);
    fs::write(repo.join(".gitignore"), "*.log\n").unwrap();
    commit_file(&repo, "a.txt");
    fs::write(repo.join("debug.log"), "x").unwrap();

    assert!(!GitCli::new().inspect(&repo).await.unwrap().is_dirty);
}

#[tokio::test]
async fn subdirectory_resolves_to_repository_root() {
    let dir = tmp();
    let repo = dir.path().join("repo");
    init_repo(&repo);
    commit_file(&repo, "a.txt");
    let sub = repo.join("src").join("deep");
    fs::create_dir_all(&sub).unwrap();

    let info = GitCli::new().inspect(&sub).await.unwrap();
    assert!(
        same_path(&info.root, &repo),
        "{:?} vs {:?}",
        info.root,
        repo
    );
}

#[tokio::test]
async fn detached_head_has_no_current_branch() {
    let dir = tmp();
    let repo = dir.path().join("repo");
    init_repo(&repo);
    commit_file(&repo, "a.txt");
    git(&repo, &["checkout", "-q", "--detach"]);

    let info = GitCli::new().inspect(&repo).await.unwrap();
    assert_eq!(info.current_branch, None);
    assert!(info.head_commit.is_some());
    // Falls back to the local `main` branch even though HEAD is detached.
    assert_eq!(info.default_branch.as_deref(), Some("main"));
}

#[tokio::test]
async fn default_branch_prefers_master_when_main_is_absent() {
    let dir = tmp();
    let repo = dir.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "master"]);
    commit_file(&repo, "a.txt");
    git(&repo, &["checkout", "-q", "-b", "topic"]);

    let info = GitCli::new().inspect(&repo).await.unwrap();
    assert_eq!(info.current_branch.as_deref(), Some("topic"));
    assert_eq!(info.default_branch.as_deref(), Some("master"));
}

#[tokio::test]
async fn default_branch_follows_remote_head() {
    let dir = tmp();
    let origin = dir.path().join("origin");
    init_repo(&origin);
    git(&origin, &["checkout", "-q", "-b", "trunk"]);
    commit_file(&origin, "a.txt");

    let clone = dir.path().join("clone");
    git(
        dir.path(),
        &[
            "clone",
            "-q",
            origin.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );
    // A local `main` must not outrank the remote's HEAD.
    git(&clone, &["branch", "main"]);

    let info = GitCli::new().inspect(&clone).await.unwrap();
    assert_eq!(info.current_branch.as_deref(), Some("trunk"));
    assert_eq!(info.default_branch.as_deref(), Some("trunk"));
}

#[tokio::test]
async fn paths_with_spaces_and_non_ascii_characters_work() {
    let dir = tmp();
    let repo: PathBuf = dir.path().join("my répo ü 日本");
    init_repo(&repo);
    commit_file(&repo, "naïve file.txt");
    fs::write(repo.join("untracked ü.txt"), "x").unwrap();

    let info = GitCli::new().inspect(&repo).await.unwrap();
    assert!(info.is_dirty);
    assert!(
        same_path(&info.root, &repo),
        "{:?} vs {:?}",
        info.root,
        repo
    );
}

#[tokio::test]
async fn slow_git_times_out() {
    let dir = tmp();
    let repo = dir.path().join("repo");
    init_repo(&repo);

    let cli = GitCli::new().with_timeout(Duration::from_nanos(1));
    assert!(matches!(
        cli.inspect(&repo).await,
        Err(GitError::Timeout { .. })
    ));
}

/// A repository's own config can name a program for `git status` to run
/// (`core.fsmonitor`). Inspecting an untrusted repo must never execute it.
#[tokio::test]
async fn repository_fsmonitor_config_is_never_executed() {
    let dir = tmp();
    let repo = dir.path().join("repo");
    init_repo(&repo);
    commit_file(&repo, "a.txt");
    let marker = dir.path().join("marker-ran");
    // Git runs this through its bundled `sh`; forward slashes work on Windows too.
    let hook = format!("touch '{}'", marker.to_string_lossy().replace('\\', "/"));
    git(&repo, &["config", "core.fsmonitor", &hook]);

    GitCli::new().inspect(&repo).await.unwrap();

    assert!(!marker.exists(), "repository config executed a command");
}
