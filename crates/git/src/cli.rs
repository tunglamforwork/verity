use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::process::Command;

use crate::GitInspector;
use crate::error::{GitError, GitResult};
use crate::info::RepoInfo;

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

/// Flags passed to every invocation.
///
/// - `core.quotepath=off`: print non-ASCII paths verbatim instead of escaping.
/// - `core.fsmonitor=false`: a repository's own config can name a program for
///   Git to run; repositories are untrusted input, so never honour it.
const BASE_ARGS: [&str; 4] = ["-c", "core.quotepath=off", "-c", "core.fsmonitor=false"];

/// [`GitInspector`] implemented by spawning the `git` executable.
///
/// Arguments are always passed as an array, never through a shell.
#[derive(Debug, Clone)]
pub struct GitCli {
    executable: OsString,
    timeout: Duration,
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

    async fn run(&self, cwd: Option<&Path>, args: &[&str]) -> GitResult<Output> {
        let mut cmd = Command::new(&self.executable);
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
        let output = match tokio::time::timeout(self.timeout, cmd.output()).await {
            Err(_) => {
                return Err(GitError::Timeout {
                    command,
                    timeout: self.timeout,
                });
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
}

struct Output {
    command: String,
    code: Option<i32>,
    stdout: Vec<u8>,
    stderr: String,
}

impl Output {
    fn stdout_lossy(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }

    /// Stdout as trimmed UTF-8; paths and names must not be silently mangled.
    fn stdout_text(&self) -> GitResult<String> {
        std::str::from_utf8(&self.stdout)
            .map(|s| s.trim().to_owned())
            .map_err(|e| GitError::InvalidOutput {
                command: self.command.clone(),
                detail: e.to_string(),
            })
    }

    fn into_failure(self) -> GitError {
        GitError::CommandFailed {
            command: self.command,
            code: self.code,
            stderr: self.stderr,
        }
    }

    fn into_success(self) -> GitResult<Self> {
        if self.code == Some(0) {
            Ok(self)
        } else {
            Err(self.into_failure())
        }
    }
}

/// Git prints `C:/Users/me/repo` on Windows; rebuild it with native separators.
fn normalize_path(raw: &str) -> PathBuf {
    Path::new(raw).components().collect()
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
    fn branch_names_with_spaces_or_unicode_survive() {
        let parsed = parse_status("# branch.oid (initial)\0# branch.head feat/é\0");
        assert_eq!(parsed.branch.as_deref(), Some("feat/é"));
    }
}
