use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::process::Command;

use crate::GitInspector;
use crate::changes::{ChangeSnapshot, FileChange, FileChangeKind};
use crate::error::{GitError, GitResult};
use crate::info::RepoInfo;

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

/// Writing a whole work tree to disk can take minutes in a large repository
/// (Windows Defender scans every file), so `worktree add` gets its own limit.
const DEFAULT_CHECKOUT_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// Flags passed to every invocation.
///
/// - `core.quotepath=off`: print non-ASCII paths verbatim instead of escaping.
/// - `core.fsmonitor=false`: a repository's own config can name a program for
///   Git to run; repositories are untrusted input, so never honour it.
const BASE_ARGS: [&str; 4] = ["-c", "core.quotepath=off", "-c", "core.fsmonitor=false"];

/// Variables that would point Git at another repository or index. Verity's
/// own environment must never decide which repository a command touches.
const SCRUBBED_ENV: [&str; 6] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
];

/// Options for every comparison: never run a repository-configured external
/// diff or text-conversion program, and detect renames.
const DIFF_ARGS: [&str; 4] = ["--no-ext-diff", "--no-textconv", "--no-color", "-M"];

/// [`GitInspector`] implemented by spawning the `git` executable.
///
/// Arguments are always passed as an array, never through a shell.
#[derive(Debug, Clone)]
pub struct GitCli {
    executable: OsString,
    timeout: Duration,
    checkout_timeout: Duration,
}

impl Default for GitCli {
    fn default() -> Self {
        Self::new()
    }
}

impl GitCli {
    /// Use `git` from `PATH` with a 30 second timeout per command.
    pub fn new() -> Self {
        Self {
            executable: "git".into(),
            timeout: DEFAULT_TIMEOUT,
            checkout_timeout: DEFAULT_CHECKOUT_TIMEOUT,
        }
    }

    /// Use a specific Git executable.
    pub fn with_executable(mut self, executable: impl Into<OsString>) -> Self {
        self.executable = executable.into();
        self
    }

    /// Maximum run time for each Git command.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Maximum run time for a command that writes a whole work tree
    /// (`worktree add`).
    pub fn with_checkout_timeout(mut self, timeout: Duration) -> Self {
        self.checkout_timeout = timeout;
        self
    }

    pub(crate) fn checkout_timeout(&self) -> Duration {
        self.checkout_timeout
    }

    pub(crate) async fn run(&self, cwd: Option<&Path>, args: &[&str]) -> GitResult<Output> {
        self.run_with_env(cwd, args, &[], self.timeout).await
    }

    /// Like [`run`](Self::run) with its own time limit.
    pub(crate) async fn run_timeout(
        &self,
        cwd: Option<&Path>,
        args: &[&str],
        timeout: Duration,
    ) -> GitResult<Output> {
        self.run_with_env(cwd, args, &[], timeout).await
    }

    async fn run_with_env(
        &self,
        cwd: Option<&Path>,
        args: &[&str],
        env: &[(&str, &OsStr)],
        timeout: Duration,
    ) -> GitResult<Output> {
        let mut cmd = Command::new(&self.executable);
        for key in SCRUBBED_ENV {
            cmd.env_remove(key);
        }
        cmd.envs(env.iter().copied());
        cmd.args(BASE_ARGS)
            .args(args)
            .stdin(Stdio::null())
            .kill_on_drop(true)
            // Never prompt, never wait on an index lock, keep messages in English
            // so stderr can be matched reliably.
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("LC_ALL", "C")
            .env("LANGUAGE", "C");
        if let Some(cwd) = cwd {
            cmd.current_dir(cwd);
        }
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console flash

        let command = args.join(" ");
        let output = match tokio::time::timeout(timeout, cmd.output()).await {
            Err(_) => {
                return Err(GitError::Timeout { command, timeout });
            }
            Ok(Err(e)) if e.kind() == io::ErrorKind::NotFound => {
                return Err(GitError::NotInstalled);
            }
            Ok(Err(e)) => return Err(e.into()),
            Ok(Ok(output)) => output,
        };

        Ok(Output {
            command,
            code: output.status.code(),
            stdout: output.stdout,
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        })
    }

    /// Run a command whose non-zero exit means "no" rather than failure.
    async fn probe(&self, cwd: &Path, args: &[&str]) -> GitResult<Option<String>> {
        let out = self.run(Some(cwd), args).await?;
        if out.code != Some(0) {
            return Ok(None);
        }
        let text = out.stdout_text()?;
        Ok((!text.is_empty()).then_some(text))
    }

    async fn default_branch(
        &self,
        root: &Path,
        current: Option<&str>,
    ) -> GitResult<Option<String>> {
        if let Some(remote_head) = self
            .probe(
                root,
                &["symbolic-ref", "--short", "-q", "refs/remotes/origin/HEAD"],
            )
            .await?
        {
            let name = remote_head.strip_prefix("origin/").unwrap_or(&remote_head);
            return Ok(Some(name.to_owned()));
        }

        for candidate in ["main", "master"] {
            let reference = format!("refs/heads/{candidate}");
            let out = self
                .run(Some(root), &["show-ref", "--verify", "--quiet", &reference])
                .await?;
            if out.code == Some(0) {
                return Ok(Some(candidate.to_owned()));
            }
        }

        Ok(current.map(str::to_owned))
    }

    /// The object to compare against: `base`, or the empty tree.
    async fn base_tree_ish(&self, root: &Path, base: Option<&str>) -> GitResult<String> {
        match base {
            Some(id) => Ok(id.to_owned()),
            // Hashing it (rather than hard-coding the id) works for SHA-1 and
            // SHA-256 repositories alike.
            None => self
                .run(Some(root), &["hash-object", "-w", "-t", "tree", "--stdin"])
                .await?
                .into_success()?
                .stdout_text(),
        }
    }

    /// Stage the whole work tree into a throwaway copy of the index and write
    /// it as a tree object. Returns the tree id.
    async fn write_work_tree(&self, root: &Path) -> GitResult<String> {
        let index = self
            .run(Some(root), &["rev-parse", "--git-path", "index"])
            .await?
            .into_success()?
            .stdout_text()?;
        // Relative to `root` unless Git printed an absolute path (worktrees).
        let index = root.join(normalize_path(&index));

        let scratch = tempfile::tempdir()?;
        let temp_index = scratch.path().join("index");
        // Starting from the real index lets `git add` skip unchanged files.
        // A repository with nothing staged yet has no index; Git creates one.
        if tokio::fs::try_exists(&index).await? {
            tokio::fs::copy(&index, &temp_index).await?;
        }
        let env = [("GIT_INDEX_FILE", temp_index.as_os_str())];

        self.run_with_env(Some(root), &["add", "--all", "--", "."], &env, self.timeout)
            .await?
            .into_success()?;
        self.run_with_env(Some(root), &["write-tree"], &env, self.timeout)
            .await?
            .into_success()?
            .stdout_text()
    }

    async fn diff_tree(
        &self,
        root: &Path,
        format: &[&str],
        from: &str,
        to: &str,
    ) -> GitResult<Output> {
        let mut args = vec!["diff-tree", "-r"];
        args.extend(format);
        args.extend(DIFF_ARGS);
        args.extend([from, to]);
        self.run(Some(root), &args).await?.into_success()
    }
}

impl GitInspector for GitCli {
    async fn version(&self) -> GitResult<String> {
        let out = self.run(None, &["--version"]).await?.into_success()?;
        let text = out.stdout_text()?;
        Ok(text
            .strip_prefix("git version ")
            .unwrap_or(&text)
            .to_owned())
    }

    async fn inspect(&self, path: &Path) -> GitResult<RepoInfo> {
        match tokio::fs::metadata(path).await {
            Ok(meta) if meta.is_dir() => {}
            _ => return Err(GitError::PathNotFound(path.to_path_buf())),
        }

        let top = self
            .run(Some(path), &["rev-parse", "--show-toplevel"])
            .await?;
        if top.code != Some(0) {
            // Exit 128 with this message is Git's "no repository here" answer.
            // Bare repositories also land here ("must be run in a work tree").
            if top.stderr.contains("not a git repository")
                || top.stderr.contains("must be run in a work tree")
            {
                return Err(GitError::NotARepository(path.to_path_buf()));
            }
            return Err(top.into_failure());
        }
        let root = normalize_path(&top.stdout_text()?);

        let status = self
            .run(
                Some(&root),
                &[
                    "status",
                    "--porcelain=v2",
                    "--branch",
                    "-z",
                    "--untracked-files=normal",
                ],
            )
            .await?
            .into_success()?;
        let parsed = parse_status(&status.stdout_lossy());

        let default_branch = self.default_branch(&root, parsed.branch.as_deref()).await?;

        Ok(RepoInfo {
            root,
            current_branch: parsed.branch,
            default_branch,
            head_commit: parsed.head_commit,
            is_dirty: parsed.is_dirty,
        })
    }

    async fn snapshot(&self, root: &Path, base: Option<&str>) -> GitResult<ChangeSnapshot> {
        if let Some(id) = base {
            check_object_id(id)?;
        }
        let tree = self.write_work_tree(root).await?;
        let from = self.base_tree_ish(root, base).await?;

        let names = self
            .diff_tree(root, &["-z", "--name-status"], &from, &tree)
            .await?;
        let numbers = self
            .diff_tree(root, &["-z", "--numstat"], &from, &tree)
            .await?;
        let files = parse_changes(&names.stdout_text_raw()?, &numbers.stdout_text_raw()?).map_err(
            |detail| GitError::InvalidOutput {
                command: names.command.clone(),
                detail,
            },
        )?;

        Ok(ChangeSnapshot {
            base_commit: base.map(str::to_owned),
            tree,
            files,
        })
    }

    async fn diff(&self, root: &Path, base: Option<&str>, tree: &str) -> GitResult<String> {
        if let Some(id) = base {
            check_object_id(id)?;
        }
        check_object_id(tree)?;
        let from = self.base_tree_ish(root, base).await?;
        let out = self
            .diff_tree(root, &["-p", "--full-index"], &from, tree)
            .await?;
        // A patch carries file contents, which need not be UTF-8.
        Ok(out.stdout_lossy())
    }
}

pub(crate) struct Output {
    pub(crate) command: String,
    pub(crate) code: Option<i32>,
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr: String,
}

impl Output {
    pub(crate) fn stdout_lossy(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }

    /// Stdout as trimmed UTF-8; paths and names must not be silently mangled.
    pub(crate) fn stdout_text(&self) -> GitResult<String> {
        std::str::from_utf8(&self.stdout)
            .map(|s| s.trim().to_owned())
            .map_err(|e| GitError::InvalidOutput {
                command: self.command.clone(),
                detail: e.to_string(),
            })
    }

    /// Stdout as UTF-8, untrimmed: NUL-separated output must keep its exact
    /// separators.
    pub(crate) fn stdout_text_raw(&self) -> GitResult<String> {
        String::from_utf8(self.stdout.clone()).map_err(|e| GitError::InvalidOutput {
            command: self.command.clone(),
            detail: e.to_string(),
        })
    }

    pub(crate) fn into_failure(self) -> GitError {
        GitError::CommandFailed {
            command: self.command,
            code: self.code,
            stderr: self.stderr,
        }
    }

    pub(crate) fn into_success(self) -> GitResult<Self> {
        if self.code == Some(0) {
            Ok(self)
        } else {
            Err(self.into_failure())
        }
    }
}

/// Git prints `C:/Users/me/repo` on Windows; rebuild it with native separators.
pub(crate) fn normalize_path(raw: &str) -> PathBuf {
    Path::new(raw).components().collect()
}

/// Accept only a full SHA-1 or SHA-256 object id in hexadecimal.
pub(crate) fn check_object_id(id: &str) -> GitResult<()> {
    if matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(GitError::InvalidObjectId(id.to_owned()))
    }
}

/// Join `diff-tree -z --name-status` and `diff-tree -z --numstat` output.
///
/// Name-status entries are `STATUS\0PATH\0`, or `R<score>\0OLD\0NEW\0` for
/// renames and copies. Numstat entries are `ADD\tDEL\tPATH\0`, or
/// `ADD\tDEL\t\0OLD\0NEW\0` for renames and copies; binary files count `-`.
fn parse_changes(name_status: &str, numstat: &str) -> Result<Vec<FileChange>, String> {
    let mut counts: HashMap<&str, (Option<u64>, Option<u64>)> = HashMap::new();
    let mut tokens = numstat.split('\0');
    while let Some(entry) = tokens.next() {
        if entry.is_empty() {
            continue;
        }
        let mut fields = entry.splitn(3, '\t');
        let (Some(add), Some(del), Some(path)) = (fields.next(), fields.next(), fields.next())
        else {
            return Err(format!("malformed numstat entry {entry:?}"));
        };
        let path = if path.is_empty() {
            let _old = tokens.next();
            tokens
                .next()
                .filter(|p| !p.is_empty())
                .ok_or_else(|| format!("numstat rename without paths: {entry:?}"))?
        } else {
            path
        };
        counts.insert(path, (add.parse().ok(), del.parse().ok()));
    }

    let mut files = Vec::new();
    let mut tokens = name_status.split('\0');
    while let Some(status) = tokens.next() {
        if status.is_empty() {
            continue;
        }
        let mut next_path = || {
            tokens
                .next()
                .filter(|p| !p.is_empty())
                .map(str::to_owned)
                .ok_or_else(|| format!("status {status:?} without a path"))
        };
        let (kind, old_path, path) = match status.as_bytes()[0] {
            b'A' => (FileChangeKind::Added, None, next_path()?),
            b'M' => (FileChangeKind::Modified, None, next_path()?),
            b'D' => (FileChangeKind::Deleted, None, next_path()?),
            b'T' => (FileChangeKind::TypeChanged, None, next_path()?),
            b'R' | b'C' => {
                let old = next_path()?;
                let kind = if status.starts_with('R') {
                    FileChangeKind::Renamed
                } else {
                    FileChangeKind::Copied
                };
                (kind, Some(old), next_path()?)
            }
            _ => return Err(format!("unknown change status {status:?}")),
        };
        let (additions, deletions) = counts.get(path.as_str()).copied().unwrap_or((None, None));
        files.push(FileChange {
            path,
            old_path,
            kind,
            additions,
            deletions,
        });
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

#[derive(Debug, Default, PartialEq, Eq)]
struct ParsedStatus {
    branch: Option<String>,
    head_commit: Option<String>,
    is_dirty: bool,
}

/// Parse `git status --porcelain=v2 --branch -z`.
///
/// Entries are NUL-separated. Header entries start with `# `; every other
/// non-empty entry describes a changed, renamed, unmerged or untracked path.
fn parse_status(output: &str) -> ParsedStatus {
    let mut parsed = ParsedStatus::default();
    for entry in output.split('\0').filter(|e| !e.is_empty()) {
        if let Some(oid) = entry.strip_prefix("# branch.oid ") {
            parsed.head_commit = (oid != "(initial)").then(|| oid.to_owned());
        } else if let Some(head) = entry.strip_prefix("# branch.head ") {
            parsed.branch = (head != "(detached)").then(|| head.to_owned());
        } else if !entry.starts_with("# ") {
            parsed.is_dirty = true;
        }
    }
    parsed
}

#[cfg(test)]
mod parse_tests {
    use super::*;

    const OID: &str = "0123456789abcdef0123456789abcdef01234567";

    #[test]
    fn clean_branch() {
        let out = format!("# branch.oid {OID}\0# branch.head main\0");
        assert_eq!(
            parse_status(&out),
            ParsedStatus {
                branch: Some("main".into()),
                head_commit: Some(OID.into()),
                is_dirty: false,
            }
        );
    }

    #[test]
    fn unborn_branch_has_no_commit() {
        let parsed = parse_status("# branch.oid (initial)\0# branch.head main\0");
        assert_eq!(parsed.branch.as_deref(), Some("main"));
        assert_eq!(parsed.head_commit, None);
    }

    #[test]
    fn detached_head_has_no_branch() {
        let parsed = parse_status(&format!("# branch.oid {OID}\0# branch.head (detached)\0"));
        assert_eq!(parsed.branch, None);
        assert_eq!(parsed.head_commit.as_deref(), Some(OID));
    }

    #[test]
    fn any_entry_marks_dirty() {
        let out = format!("# branch.oid {OID}\0# branch.head main\0? new file.txt\0");
        assert!(parse_status(&out).is_dirty);
    }

    #[test]
    fn upstream_headers_are_not_changes() {
        let out = format!(
            "# branch.oid {OID}\0# branch.head main\0# branch.upstream origin/main\0# branch.ab +1 -0\0"
        );
        assert!(!parse_status(&out).is_dirty);
    }

    #[test]
    fn object_ids_must_be_full_hex() {
        assert!(check_object_id(OID).is_ok());
        assert!(check_object_id(&"a".repeat(64)).is_ok());
        let too_short = &OID[..39];
        let too_long = format!("{OID}0");
        let not_hex = OID.replace('0', "g");
        for bad in ["", "HEAD", "--output=x", too_short, &too_long, &not_hex] {
            assert!(
                matches!(check_object_id(bad), Err(GitError::InvalidObjectId(_))),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn changes_join_status_and_counts() {
        let names = "M\0src/a.rs\0A\0new ü.txt\0D\0gone.txt\0R087\0old.rs\0moved.rs\0T\0link\0";
        let numbers = "3\t1\tsrc/a.rs\0-\t-\tnew ü.txt\x000\t9\tgone.txt\x001\t1\t\0old.rs\0moved.rs\x000\t0\tlink\0";
        let files = parse_changes(names, numbers).unwrap();
        let by_path = |p: &str| files.iter().find(|f| f.path == p).unwrap().clone();

        assert_eq!(files.len(), 5);
        assert_eq!(files[0].path, "gone.txt", "sorted by path");
        assert_eq!(
            by_path("src/a.rs"),
            FileChange {
                path: "src/a.rs".into(),
                old_path: None,
                kind: FileChangeKind::Modified,
                additions: Some(3),
                deletions: Some(1),
            }
        );
        let binary = by_path("new ü.txt");
        assert_eq!(binary.kind, FileChangeKind::Added);
        assert_eq!((binary.additions, binary.deletions), (None, None));
        let moved = by_path("moved.rs");
        assert_eq!(moved.kind, FileChangeKind::Renamed);
        assert_eq!(moved.old_path.as_deref(), Some("old.rs"));
        assert_eq!((moved.additions, moved.deletions), (Some(1), Some(1)));
        assert_eq!(by_path("link").kind, FileChangeKind::TypeChanged);
    }

    #[test]
    fn copies_keep_their_source() {
        let files = parse_changes("C100\0a.txt\0b.txt\0", "0\t0\t\0a.txt\0b.txt\0").unwrap();
        assert_eq!(files[0].kind, FileChangeKind::Copied);
        assert_eq!(files[0].old_path.as_deref(), Some("a.txt"));
        assert_eq!(files[0].additions, Some(0));
    }

    #[test]
    fn empty_diff_has_no_changes() {
        assert_eq!(parse_changes("", ""), Ok(vec![]));
    }

    #[test]
    fn malformed_changes_are_errors_not_panics() {
        assert!(parse_changes("M\0", "").is_err());
        assert!(parse_changes("Z\0x\0", "").is_err());
        assert!(parse_changes("R100\0only-old\0", "").is_err());
        assert!(parse_changes("", "garbage\0").is_err());
        assert!(parse_changes("", "1\t1\t\0old-only\0").is_err());
    }

    #[test]
    fn branch_names_with_spaces_or_unicode_survive() {
        let parsed = parse_status("# branch.oid (initial)\0# branch.head feat/é\0");
        assert_eq!(parsed.branch.as_deref(), Some("feat/é"));
    }
}
