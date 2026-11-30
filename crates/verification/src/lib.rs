//! Verification plans, check scheduling and result evaluation.
//!
//! - [`suggest`] proposes a profile from a repository's manifests, running
//!   nothing.
//! - [`build_plan`] turns an approved profile into ordered checks, keeping
//!   every working directory and program inside the checkout.
//! - [`execute`] runs those checks one by one through the safe process
//!   runner, with a status machine per check.
//! - [`LogBatcher`] batches live output for the UI.

mod detect;
mod engine;
mod logs;
mod paths;
mod plan;

pub use detect::{Suggestion, suggest};
pub use engine::{BuiltinOutcome, RunHooks, execute};
pub use logs::{DEFAULT_BATCH_BYTES, DEFAULT_LIVE_LIMIT, LogBatcher, LogChunk};
pub use paths::{PathError, check_program, resolve_working_dir};
pub use plan::{PlanError, build_plan};
pub use verity_process_runner::Stream;
