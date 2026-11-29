//! File watching, change detection, debouncing and metadata snapshots.
//!
//! A [`Watcher`] observes one directory tree (a project root or a task
//! worktree), drops paths nobody cares about ([`PathFilter`]), and coalesces
//! bursts of events into one [`ChangeSummary`] per quiet period. A summary is
//! a hint that something changed and roughly where. It is not evidence: the
//! authoritative record of a change is the Git change set.

mod filter;
mod registry;
mod watcher;

pub use filter::{ALWAYS_IGNORED, PathFilter};
pub use registry::WatcherRegistry;
pub use watcher::{ChangeSummary, WatchOptions, Watcher};

use std::path::PathBuf;

use thiserror::Error;

pub type FsResult<T> = Result<T, FsError>;

#[derive(Debug, Error)]
pub enum FsError {
    #[error("not a directory: {}", .0.display())]
    NotADirectory(PathBuf),

    #[error("could not watch {}: {source}", .path.display())]
    Watch {
        path: PathBuf,
        #[source]
        source: notify::Error,
    },
}
