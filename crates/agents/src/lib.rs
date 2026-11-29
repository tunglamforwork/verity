//! Agent detection and adapters for supported coding agents.
//!
//! Each adapter finds running sessions of one agent on this machine:
//!
//! - [`ClaudeCodeAdapter`] reads the session registry Claude Code keeps
//!   (`<config dir>/sessions/<pid>.json`) and confirms each process is still
//!   the one that wrote it.
//! - [`OpenCodeAdapter`] scans running `opencode` processes for their working
//!   directory, and looks up the session id in OpenCode's own database when it
//!   can.
//!
//! Detection is a convenience for linking a session to a task. It is not
//! evidence of what the agent did, and the application layer decides whether
//! a detected session's directory belongs to a task.
//!
//! Adapters are dispatched through the [`Adapter`] enum rather than
//! `dyn AgentAdapter`: native `async fn` in traits is not object safe, the
//! set of agents is closed and small, and an enum needs no extra crate.

mod claude;
mod opencode;
mod process;

use std::future::Future;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use thiserror::Error;
use verity_domain::AgentType;

pub use claude::ClaudeCodeAdapter;
pub use opencode::OpenCodeAdapter;

pub type AgentResult<T> = Result<T, AgentError>;

#[derive(Debug, Error)]
pub enum AgentError {
    #[error("could not list processes: {0}")]
    Processes(String),

    #[error("agent detection task failed: {0}")]
    Join(#[from] tokio::task::JoinError),
}

/// A running agent session found on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedSession {
    pub agent_type: AgentType,
    /// The agent's process, from Verity's own scan.
    pub pid: u32,
    /// Where the agent works, as the agent or the OS reports it.
    pub working_directory: PathBuf,
    /// The agent's own session id, when it exposes one.
    pub external_id: Option<String>,
    /// When the session (or, failing that, the process) started.
    pub started_at: Option<DateTime<Utc>>,
}

/// One supported coding agent.
pub trait AgentAdapter: Send + Sync {
    fn agent_type(&self) -> AgentType;

    /// Every running session of this agent on the machine, in any directory.
    fn detect(&self) -> impl Future<Output = AgentResult<Vec<DetectedSession>>> + Send;
}

/// The supported adapters, dispatched by `match` (see the crate docs).
#[derive(Debug, Clone)]
pub enum Adapter {
    ClaudeCode(ClaudeCodeAdapter),
    OpenCode(OpenCodeAdapter),
}

impl AgentAdapter for Adapter {
    fn agent_type(&self) -> AgentType {
        match self {
            Self::ClaudeCode(a) => a.agent_type(),
            Self::OpenCode(a) => a.agent_type(),
        }
    }

    async fn detect(&self) -> AgentResult<Vec<DetectedSession>> {
        match self {
            Self::ClaudeCode(a) => a.detect().await,
            Self::OpenCode(a) => a.detect().await,
        }
    }
}

/// Something that can list running agent sessions. The application layer
/// depends on this, so tests can substitute a fixed list.
pub trait SessionDetector: Send + Sync {
    /// Sessions of every agent. An adapter that fails is logged and skipped,
    /// so one broken agent install cannot hide the others.
    fn detect(&self) -> impl Future<Output = Vec<DetectedSession>> + Send;
}

/// Every supported adapter, configured for the current user.
#[derive(Debug, Clone)]
pub struct Agents {
    adapters: Vec<Adapter>,
}

impl Agents {
    pub fn new(adapters: Vec<Adapter>) -> Self {
        Self { adapters }
    }

    /// Claude Code and OpenCode in their default locations for this user.
    pub fn for_current_user() -> Self {
        Self::new(vec![
            Adapter::ClaudeCode(ClaudeCodeAdapter::for_current_user()),
            Adapter::OpenCode(OpenCodeAdapter::for_current_user()),
        ])
    }
}

impl SessionDetector for Agents {
    async fn detect(&self) -> Vec<DetectedSession> {
        let mut found = Vec::new();
        for adapter in &self.adapters {
            match adapter.detect().await {
                Ok(sessions) => found.extend(sessions),
                Err(err) => {
                    tracing::warn!(%err, agent = adapter.agent_type().as_str(), "detection failed");
                }
            }
        }
        found
    }
}

/// The user's home folder: `%USERPROFILE%` on Windows, `$HOME` elsewhere.
pub(crate) fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// Compare directories as Windows does: case-insensitively, with either
/// separator, ignoring a trailing one.
pub(crate) fn same_dir(a: &Path, b: &Path) -> bool {
    fn norm(p: &Path) -> String {
        let s = p.to_string_lossy().replace('/', "\\");
        let s = s.trim_end_matches('\\');
        if cfg!(windows) {
            s.to_lowercase()
        } else {
            s.replace('\\', "/")
        }
    }
    norm(a) == norm(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_dir_ignores_separator_style_and_trailing_separator() {
        if cfg!(windows) {
            assert!(same_dir(
                Path::new("D:/Work/Repo/"),
                Path::new(r"d:\work\repo")
            ));
            assert!(!same_dir(
                Path::new(r"d:\work\repo2"),
                Path::new(r"d:\work\repo")
            ));
        } else {
            assert!(same_dir(Path::new("/work/repo/"), Path::new("/work/repo")));
        }
    }
}
