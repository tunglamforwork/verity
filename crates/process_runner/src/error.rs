use std::ffi::OsString;
use std::io;

use thiserror::Error;

pub type RunnerResult<T> = Result<T, RunnerError>;

/// Why a process could not be started. A process that started and then
/// failed, timed out or was cancelled is an [`Outcome`](crate::Outcome),
/// not an error.
#[derive(Debug, Error)]
pub enum RunnerError {
    #[error("program not found: {} (bare names are looked up on PATH only, never in the project folder)", .0.to_string_lossy())]
    ProgramNotFound(OsString),

    #[error(
        "argument {index} contains {character:?}, which cmd.exe would interpret; \
         batch-file shims cannot receive it safely. Call the underlying program directly"
    )]
    UnsafeBatchArgument { index: usize, character: char },

    #[error(
        "Verity is running as administrator. Checks never run elevated: \
         restart Verity without \"Run as administrator\""
    )]
    Elevated,

    #[error("working directory does not exist: {0}")]
    WorkingDirectoryMissing(String),

    #[error("could not start the process: {0}")]
    Spawn(#[source] io::Error),

    #[error("could not contain the process in a job object: {0}")]
    Job(#[source] io::Error),
}
