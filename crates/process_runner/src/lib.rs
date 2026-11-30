//! Safe process execution, cancellation, timeouts and output streaming.
//!
//! Every check Verity runs goes through [`ProcessRunner`]:
//!
//! - the program is resolved to a full path by Verity, never searched for in
//!   the folder it runs in ([`resolve_program`]);
//! - arguments are an array handed to the OS; nothing is joined into a
//!   `cmd.exe` or PowerShell command line. `.bat`/`.cmd` shims (`npm`,
//!   `pnpm`) run through `cmd.exe` by necessity, so arguments `cmd.exe`
//!   would interpret are refused ([`check_batch_args`]);
//! - stdout and stderr are read separately, streamed as decoded text, and
//!   kept up to a bound with a truncation marker;
//! - a time limit and a [`CancellationToken`](tokio_util::sync::CancellationToken)
//!   end the run, and a Windows Job Object makes that end the whole process
//!   tree;
//! - nothing runs while Verity is elevated.

mod error;
mod job;
mod output;
mod resolve;
mod runner;

pub use error::{RunnerError, RunnerResult};
pub use job::current_process_is_elevated;
pub use output::RetainedOutput;
pub use resolve::{ResolvedProgram, check_batch_args, resolve_program};
pub use runner::{
    DEFAULT_RETAINED_BYTES, ElevationPolicy, Outcome, ProcessRunner, ProcessSpec, Stream,
    Termination, resolve_spec_program,
};
